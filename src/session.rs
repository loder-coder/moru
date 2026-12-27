//! 켜 둔 게임: 입력을 주고, 들여다보고, 아무 틱으로나 돌아간다.
//!
//! 게임은 결정적이므로 진실은 입력뿐이고, 되감기는 다시 돌리기다. 처음부터가 아니라 가까운 디딤돌부터
//! 돌려서 빠르게 하지만, 디딤돌은 잃거나 깨져도 느려질 뿐 답은 같다 (docs/SESSION_PERFORMANCE.md).
//! `moru sim`, MCP 서버, 앞으로의 Studio 미리보기가 모두 이것을 쓴다.

use crate::code::{compile, Code, STATE};
use crate::ir::{self, Program};
use crate::project::{self, Project};
use crate::render::Canvas;
use crate::sim::{self, Trace};
use crate::vm::{Input, Violation, Vm};
use serde_json::{json, Map, Value};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// 어떻게 켜는가. save 는 켤 때 저장되어 있던 값, set 은 켠 뒤 바꿔 넣는 값: "score=40, mode=Over, board[3]=1"
#[derive(Clone, Debug, PartialEq)]
pub struct Setup {
    pub seed: i64,
    pub save: String,
    pub set: String,
}

impl Default for Setup {
    fn default() -> Setup {
        Setup { seed: 1, save: String::new(), set: String::new() }
    }
}

impl Setup {
    /// 씨앗만 골라 처음 켠 것인가. 그래야 입력만으로 다시 돌릴 수 있다
    pub fn plain(&self) -> bool {
        self.save.is_empty() && self.set.is_empty()
    }
}

/// 멈춘 순간. 여기서 이어 돌리면 멈춘 적이 없는 것과 같다
#[derive(Clone)]
struct Moment {
    mem: Vec<i64>,
    music: Option<u16>,
}

impl Moment {
    fn of(vm: &Vm) -> Moment {
        Moment { mem: vm.mem.clone(), music: vm.music }
    }
    fn wake<'c>(&self, c: &'c Code) -> Vm<'c> {
        let mut vm = Vm::new(c, 0, true);
        vm.mem.clone_from(&self.mem);
        vm.music = self.music;
        vm
    }
}

/// 디딤돌: 되감을 때 처음 대신 출발하는 자리
struct Mark {
    now: Moment,
    goals: Vec<Option<u32>>,
    sum: u64,
}

/// 디딤돌은 이만큼까지. 넘치면 하나씩 걸러 버리고 간격을 두 배로 한다. 그래서 아무리 오래 해도
/// 메모리는 늘지 않고, 다시 돌릴 틱은 전체의 1/128 을 넘지 않는다
const MARKS: usize = 256;
/// 상태가 큰 게임에서는 이 크기까지
const MARK_BYTES: usize = 8 << 20;
/// 처음의 간격
const EVERY: u32 = 64;

impl Mark {
    fn new(t: u32, now: Moment, goals: Vec<Option<u32>>) -> Mark {
        Mark { sum: Mark::sum(t, &now, &goals), now, goals }
    }
    fn good(&self, t: u32) -> bool {
        self.sum == Mark::sum(t, &self.now, &self.goals)
    }
    /// 바뀐 것이 있는지 알아보는 수 (FNV-1a 를 낱말 단위로)
    fn sum(t: u32, m: &Moment, goals: &[Option<u32>]) -> u64 {
        let head = [t as u64, m.music.map_or(0, |x| x as u64 + 1), m.mem.len() as u64];
        let goals = goals.iter().map(|g| g.map_or(0, |x| x as u64 + 1));
        head.into_iter().chain(goals).chain(m.mem.iter().map(|v| *v as u64)).fold(0xcbf2_9ce4_8422_2325, |h, v| (h ^ v).wrapping_mul(0x100_0000_01b3).rotate_left(23))
    }
}

struct Marks {
    all: BTreeMap<u32, Mark>,
    every: u32,
}

impl Marks {
    /// 이 틱보다 늦지 않은 디딤돌 가운데 멀쩡하고 가장 가까운 것
    fn near(&self, t: u32) -> Option<(u32, &Mark)> {
        self.all.range(..=t).rev().map(|(k, m)| (*k, m)).find(|(k, m)| m.good(*k))
    }
    fn add(&mut self, t: u32, vm: &Vm, goals: &[Option<u32>]) {
        if !t.is_multiple_of(self.every) || self.all.get(&t).is_some_and(|m| m.good(t)) {
            return;
        }
        self.all.insert(t, Mark::new(t, Moment::of(vm), goals.to_vec()));
        let most = (MARK_BYTES / (vm.mem.len() * 8)).clamp(8, MARKS);
        while self.all.len() > most {
            self.every *= 2;
            self.all.retain(|k, _| k.is_multiple_of(self.every));
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Stop {
    /// 준 입력을 다 썼다
    End,
    /// 조건이 참이 되었다
    Until,
    /// 규칙이나 안전 검사가 깨졌다
    Violation,
    /// 조건식을 계산할 수 없었다 (범위 밖의 칸 등)
    Condition(String),
}

/// 검사 코드에 끼워 넣은 조건식 하나
pub struct Condition {
    code: Code,
    f: usize,
}

type Files = Vec<(PathBuf, u64, Option<SystemTime>)>;

pub struct Session {
    pub pr: Project,
    pub c: Code,
    pub setup: Setup,
    /// 켠 직후와 그때 이미 닿아 있던 목표. 이미 깨졌으면 그것도
    first: (Moment, Vec<Option<u32>>, Option<Violation>),
    marks: Marks,
    now: Moment,
    /// 지금까지 준 입력. 되감아도 남아서 다시 앞으로 갈 수 있다
    inputs: Vec<Input>,
    at: usize,
    pub broken: Option<Violation>,
    /// 목표마다 처음 닿은 틱
    goals: Vec<Option<u32>>,
    files: Files,
}

/// 소스 파일의 크기와 시각. 켠 뒤에 바뀌었는지 본다
fn stamp(dir: &Path) -> Files {
    let list = |d: &str| std::fs::read_dir(dir.join(d)).into_iter().flatten().filter_map(|e| e.ok());
    let mut v: Files = ["src", "spec", "art"].iter().flat_map(|d| list(d)).filter_map(|e| e.metadata().ok().map(|m| (e.path(), m.len(), m.modified().ok()))).collect();
    v.sort();
    v
}

impl Session {
    /// 바깥 Err 는 켤 수 없는 까닭. 소스의 오류는 AI가 읽는 JSON 이다
    pub fn open(dir: &Path, setup: Setup) -> Result<Session, Value> {
        let files = stamp(dir);
        match project::open(dir) {
            Err(e) => Err(e.into()),
            Ok(Err(ds)) => Err(json!({ "status": "INVALID", "errors": ds })),
            Ok(Ok(pr)) => Session::new(pr, setup, files).map_err(Value::from),
        }
    }

    pub fn of(pr: Project, setup: Setup) -> Result<Session, String> {
        let files = stamp(&pr.dir);
        Session::new(pr, setup, files)
    }

    fn new(pr: Project, setup: Setup, files: Files) -> Result<Session, String> {
        let c = compile(&pr.p, true);
        let mut vm = Vm::new(&c, setup.seed, true);
        for (_, v, name) in places(&pr.p, &setup.save)? {
            if !pr.p.states.iter().any(|d| d.saved && d.name == name) {
                return Err(format!("`{name}` 은(는) save 에 있는 값이 아님"));
            }
            vm.load(&[(name, v)]);
        }
        let broken = vm.begin().err();
        let set = places(&pr.p, &setup.set)?;
        set.iter().for_each(|(at, v, _)| vm.mem[*at] = *v);
        if !set.is_empty() && broken.is_none() {
            vm.settle().map_err(|v| format!("그 값으로는 카메라의 자리나 음량을 정할 수 없음: {}", v.what))?;
        }
        let now = Moment::of(&vm);
        let mut vm = now.wake(&c);
        let met = |g: &(usize, Option<usize>)| (broken.is_none() && vm.eval(g.0).is_ok_and(|v| v != 0)).then_some(0);
        let goals: Vec<_> = c.goals.iter().map(met).collect();
        Ok(Session { first: (now.clone(), goals.clone(), broken.clone()), goals, now, broken, pr, c, setup, inputs: vec![], at: 0, marks: Marks { all: BTreeMap::new(), every: EVERY }, files })
    }

    pub fn tick(&self) -> u32 {
        self.at as u32
    }
    /// 되감기 전에 가장 멀리 갔던 틱
    pub fn last(&self) -> u32 {
        self.inputs.len() as u32
    }
    /// 켠 뒤에 소스나 그림이 바뀌었는가. 바뀌었어도 이 게임은 옛 코드로 돈다
    pub fn stale(&self) -> bool {
        stamp(&self.pr.dir) != self.files
    }
    pub fn mem(&self) -> &[i64] {
        &self.now.mem
    }
    pub fn music(&self) -> Option<&str> {
        self.now.music.map(|i| self.c.musics[i as usize].name.as_str())
    }
    pub fn trace(&self) -> Trace {
        let mut t = Trace { seed: self.setup.seed, ..Default::default() };
        self.inputs[..self.at].iter().for_each(|i| t.push(*i, 1));
        t
    }

    fn advance(&mut self, inputs: &[Input], until: Option<&Condition>, see: &mut dyn FnMut(u32, &Vm)) -> Stop {
        let c = until.map_or(&self.c, |u| &u.code);
        let mut vm = self.now.wake(c);
        let mut stop = if self.broken.is_some() { Stop::Violation } else { Stop::End };
        for i in inputs {
            if stop != Stop::End {
                break;
            }
            self.broken = vm.tick(*i).err();
            self.at += 1;
            let t = self.at as u32;
            see(t, &vm);
            if self.broken.is_some() {
                stop = Stop::Violation;
                break;
            }
            for (g, met) in c.goals.iter().zip(&mut self.goals) {
                if met.is_none() && vm.eval(g.0).is_ok_and(|v| v != 0) {
                    *met = Some(t);
                }
            }
            match until.map(|u| vm.eval(u.f)) {
                Some(Ok(0)) | None => {}
                Some(Ok(_)) => stop = Stop::Until,
                Some(Err(v)) => stop = Stop::Condition(v.what),
            }
            self.marks.add(t, &vm, &self.goals);
        }
        self.now = Moment::of(&vm);
        stop
    }

    /// 입력을 주며 간다. 조건은 한 틱을 간 뒤마다 본다. 되감은 자리에서 가면 그 뒤의 옛 입력은 버린다.
    pub fn step(&mut self, inputs: &[Input], until: Option<&Condition>, see: &mut dyn FnMut(u32, &Vm)) -> Stop {
        let from = self.at;
        // 뒤의 입력이 바뀌므로 거기서 나온 디딤돌도 버린다
        drop(self.marks.all.split_off(&(from as u32 + 1)));
        let stop = self.advance(inputs, until, see);
        self.inputs.truncate(from);
        self.inputs.extend(&inputs[..self.at - from]);
        stop
    }

    /// 지나온 아무 틱으로 간다
    pub fn goto(&mut self, t: u32) -> Result<(), String> {
        if t > self.last() {
            return Err(format!("{t}틱은 아직 가지 않은 곳 (지금까지 {}틱). game_step 으로 간다", self.last()));
        }
        // 앞으로 가는 것이면 지금 자리가 더 가까울 수 있다
        let near = self.marks.near(t).map(|(k, m)| (k, m.now.clone(), m.goals.clone()));
        let here = self.tick() <= t && near.as_ref().is_none_or(|n| n.0 <= self.tick());
        if !here {
            (self.at, self.now, self.goals, self.broken) = match near {
                Some((k, now, goals)) => (k as usize, now, goals, None),
                None => (0, self.first.0.clone(), self.first.1.clone(), self.first.2.clone()),
            };
        }
        let inputs = std::mem::take(&mut self.inputs);
        if self.at < t as usize {
            self.advance(&inputs[self.at..t as usize], None, &mut |_, _| {});
        }
        self.inputs = inputs;
        Ok(())
    }

    pub fn inputs(&self) -> &[Input] {
        &self.inputs
    }
    /// 목표마다 처음 닿은 틱
    pub fn goals(&self) -> &[Option<u32>] {
        &self.goals
    }
    /// 지금 이 순간의 복사본. 무엇을 해도 켜 둔 게임은 그대로다
    pub fn wake(&self) -> Vm<'_> {
        self.now.wake(&self.c)
    }
    pub fn at_start(&self) -> Vm<'_> {
        self.first.0.wake(&self.c)
    }

    /// 그 틱의 순간
    pub fn then(&self, t: u32) -> Vm<'_> {
        let (at, mut vm) = self.marks.near(t).map_or_else(|| (0, self.at_start()), |(k, m)| (k, m.now.wake(&self.c)));
        self.inputs[at as usize..t as usize].iter().for_each(|i| drop(vm.tick(*i)));
        vm
    }

    /// 지나온 구간 (from, to] 을 지켜보며 다시 돌린다. 틱마다 `vm.watch` 에 그 틱에 일어난 일이 있다.
    /// 켜 둔 게임에는 아무 일도 없다
    pub fn retell(&self, from: u32, to: u32, f: &mut dyn FnMut(u32, &mut Vm)) {
        let mut vm = self.then(from);
        for t in from + 1..=to.min(self.last()) {
            vm.watch = Some(vec![]);
            let ok = vm.tick(self.inputs[t as usize - 1]).is_ok();
            f(t, &mut vm);
            if !ok {
                break;
            }
        }
    }

    /// 지나온 틱들의 화면. `want` 는 커지는 순서
    pub fn frames(&self, want: &[u32]) -> Vec<Canvas> {
        let shot = |vm: &mut Vm| {
            let mut cv = Canvas::new(self.c.w, self.c.h);
            let _ = vm.draw(&mut cv);
            cv
        };
        if want == [self.tick()] {
            return vec![shot(&mut self.now.wake(&self.c))];
        }
        let mut vm = self.first.0.wake(&self.c);
        let mut at = 0;
        let mut out = vec![];
        for t in want.iter().filter(|t| **t <= self.last()) {
            if let Some((k, m)) = self.marks.near(*t).filter(|n| n.0 > at) {
                (vm, at) = (m.now.wake(&self.c), k);
            }
            self.inputs[at as usize..*t as usize].iter().for_each(|i| drop(vm.tick(*i)));
            at = *t;
            out.push(shot(&mut vm));
        }
        out
    }

    /// 명세에 몇 줄을 보탠 같은 게임. 상태의 배치는 그대로여야 한다
    fn with_spec(&self, extra: &str) -> Result<(Program, Code), String> {
        const NAME: &str = "조건";
        let s = &self.pr.src;
        let mut files: Vec<_> = s.names.iter().zip(&s.texts).map(|(n, t)| (n.clone(), t.clone(), n.starts_with("spec/"))).collect();
        files.push((NAME.into(), format!("intent MORU__ \"켜 둔 게임이 잠깐 보탠 것\" manual\n{extra}\n"), true));
        let p = crate::check::load(&files, &self.pr.art).1.map_err(|ds| {
            let one = |d: &crate::diag::Diag| format!("{} {}{}", d.code, d.message, if d.hint.is_empty() { String::new() } else { format!(" ({})", d.hint) });
            ds.iter().map(one).collect::<Vec<_>>().join("; ")
        })?;
        let old = &self.pr.p;
        let count = |p: &Program| [p.rules.len(), p.goals.len(), p.intents.len(), p.scenarios.len()];
        let mut want = count(old);
        want[2] += 1;
        want[3] += 1;
        let c = compile(&p, true);
        if count(&p) != want || c.init != self.c.init {
            return Err("식 하나만 적는다".into());
        }
        Ok((p, c))
    }

    /// `gems == 5 or mode == Mode.Over` 꼴의 조건. scenario 의 expect 에 쓸 수 있는 식이면 된다
    pub fn condition(&self, text: &str) -> Result<Condition, String> {
        let (p, code) = self.with_spec(&format!("scenario moru__ for MORU__ {{\n  expect {text}\n}}")).map_err(|e| format!("조건 `{text}`: {e}"))?;
        if p.scenarios.last().unwrap().steps.len() != 1 {
            return Err(format!("조건 `{text}`: 식 하나만 적는다"));
        }
        let f = code.expects.last().unwrap()[0];
        Ok(Condition { code, f })
    }

    /// 여기까지의 입력을 scenario 로. expect 는 지금 참이어야 하고, 만든 시나리오를 실제로 돌려 확인한다.
    pub fn scenario(&self, name: &str, intent: &str, expect: &str) -> Result<String, String> {
        if !self.setup.plain() {
            return Err("save 나 set 으로 바꿔서 켠 게임은 시나리오로 적을 수 없다".into());
        }
        let mut body = String::new();
        if self.setup.seed != 1 {
            body += &format!("  seed {}\n", self.setup.seed);
        }
        let mut mouse = (0, 0);
        for (i, n) in &self.trace().runs {
            if (i.mx, i.my) != mouse {
                mouse = (i.mx, i.my);
                body += &format!("  mouse ({}, {})\n", i.mx, i.my);
            }
            let keys: Vec<String> = (0..ir::KEYS.len()).filter(|k| i.keys >> k & 1 == 1).map(|k| format!("Key.{}", ir::KEYS[k])).collect();
            body += &if keys.is_empty() { format!("  wait {n}\n") } else { format!("  hold {} for {n}\n", keys.join(", ")) };
        }
        body += &format!("  expect {expect}\n");
        let (p, c) = self.with_spec(&format!("scenario moru__ for MORU__ {{\n{body}}}"))?;
        let r = sim::scenario(&p, &c, p.scenarios.len() - 1, &mut vec![false; p.rules.len()]);
        match r.error {
            Some(e) => Err(format!("만든 시나리오가 통과하지 못함: {}", e.message)),
            None => Ok(format!("scenario {name} for {intent} {{\n{body}}}\n")),
        }
    }

    /// 여기까지의 입력을 proof/play/ 에 남긴다. `moru run --replay play/이름` 으로 사람이 볼 수 있다.
    /// 같은 이름의 기록은 `replace` 일 때만 바꾼다.
    pub fn keep(&self, name: &str, replace: bool) -> Result<String, String> {
        if !name.chars().all(|c| c.is_alphanumeric() || c == '_' || c == '-') {
            return Err(format!("`{name}`: 이름은 글자, 수, _, - 만"));
        }
        crate::fence::name(name)?;
        if !self.setup.plain() {
            return Err("save 나 set 으로 바꿔서 켠 게임은 기록 파일로 남길 수 없다".into());
        }
        let name = format!("play/{name}");
        // 읽을 수 없는 기록도 남의 것일 수 있다
        let there = std::fs::symlink_metadata(self.pr.dir.join(format!("proof/{name}.trace"))).is_ok();
        if !replace && there && self.pr.trace(&name) != Some(self.trace()) {
            return Err(format!("proof/{name}.trace 이(가) 이미 있고 다른 플레이다. 다른 이름을 쓰거나 replace 를 준다"));
        }
        self.pr.save_trace(&name, &self.trace())?;
        Ok(name)
    }

    // ── AI가 읽는 보고 ──

    /// 상태를 이름 붙여서. `look` 이 비었으면 전부
    pub fn look(&self, look: &[String]) -> Result<Value, String> {
        let all = sim::dump(&self.pr.p, &self.c, &self.now.mem);
        if look.is_empty() {
            return Ok(all);
        }
        let mut o = Map::new();
        for n in look {
            let have = || {
                all.as_object()
                    .unwrap()
                    .keys()
                    .chain(self.pr.p.maps.iter().map(|m| &m.name).filter(|n| !ir::made(n)))
                    .chain(self.pr.p.layers.iter().map(|l| &l.name))
                    .cloned()
                    .collect::<Vec<_>>()
                    .join(" ")
            };
            let v = all.get(n).cloned().or_else(|| self.map(n)).or_else(|| self.tiles(n)).ok_or_else(|| format!("`{n}`: 그런 state, array, pool, map 이 없음 (있는 것: {})", have()))?;
            o.insert(n.clone(), v);
        }
        Ok(o.into())
    }

    /// 맵은 바뀌지 않으므로 이름을 대고 물을 때만 보인다. 소스에 적힌 모양 그대로
    fn map(&self, name: &str) -> Option<Value> {
        let m = self.pr.p.maps.iter().find(|m| m.name == name && !ir::made(name))?;
        let row = |r: &[i64]| r.iter().map(|c| char::from_u32(*c as u32).unwrap_or('?')).collect::<String>();
        Some(m.cells.chunks(m.w as usize).map(row).collect())
    }

    /// 타일 층: 어느 표로 그리는지, 칸의 크기, 무엇이 막혔는지
    pub fn tiles(&self, name: &str) -> Option<Value> {
        let p = &self.pr.p;
        let d = p.layers.iter().find(|d| d.name == name)?;
        let (from, map) = match d.grid {
            ir::Grid::Map(i) => (&p.maps[i].name, true),
            ir::Grid::Array(i) => (&p.arrays[i].name, false),
        };
        let key = |id: i64| if map { char::from_u32(id as u32).unwrap_or('?').to_string() } else { id.to_string() };
        let pic = |x: &ir::Pic| match x {
            ir::Pic::Sprite(i) => p.sprites[*i].name.clone(),
            ir::Pic::Color(c) => format!("#{c:06x}"),
            ir::Pic::Flow(f) => p.flows[*f].name.clone(),
        };
        let look = |k: &ir::TileD| -> Value {
            let all = || k.pics.iter().map(pic).collect::<Vec<_>>().join(", ");
            match &k.pick {
                ir::Pick::Around => all().into(),
                ir::Pick::Seed(s) => json!({ "one_of": all(), "seed": s }),
                ir::Pick::Join(j) => json!({
                    "join": j.of.join(", "),
                    "connects_with": j.with.iter().map(|k| key(*k)).collect::<Vec<_>>(),
                    "map_edge": if j.bounded { "끊김" } else { "이어짐" },
                    "looks_at": if j.corners { "네 변과 네 모서리" } else { "네 변" },
                }),
            }
        };
        let kinds: Map<String, Value> = d.kinds.iter().filter(|k| !k.pics.is_empty()).map(|k| (key(k.id), look(k))).collect();
        let mut o = json!({ "from": from, "cells": [d.w, d.h], "pictures": kinds });
        // 도는 칸들이 지금 몇 번째 장인지. 같은 클립이면 모든 칸이 같은 장이다
        let mut moving = Map::new();
        for (k, f) in d.kinds.iter().flat_map(|k| k.pics.iter().map(move |x| (k, x))).filter_map(|(k, x)| if let ir::Pic::Flow(f) = x { Some((k, &p.flows[*f])) } else { None }) {
            let (m, name) = (&self.mem()[crate::code::STATE as usize + f.state..], &p.states[f.state].name);
            let stays = p.anims.iter().find(|a| name.split('.').next() == Some(&a.name)).map(|a| p.arrays[a.len].init[(m[0] * a.frames + m[1]) as usize]);
            let v = moving.entry(name.clone()).or_insert_with(|| json!({ "frame": m[1], "frames": f.pics.len(), "ticks_in_frame": m[2], "this_frame_stays": stays, "tiles": [] }));
            let all = v["tiles"].as_array_mut().unwrap();
            if !all.contains(&key(k.id).into()) {
                all.push(key(k.id).into());
            }
        }
        if d.kinds.iter().any(|k| matches!(k.pick, ir::Pick::Join(_))) {
            o["drawn_names"] = "그림 이름 L[E S].2 는 글자 L, 이어진 쪽(N E S W 와 모서리), 움직이면 지금 장(0부터)".into();
        }
        if !moving.is_empty() {
            o["moving"] = moving.into();
        }
        // 막힘을 게임이 직접 셈하는 층도 있다. 빈 목록은 막힌 칸이 없다는 말로 읽힌다
        let solid: Vec<String> = d.kinds.iter().filter(|k| k.solid).map(|k| key(k.id)).collect();
        if !solid.is_empty() {
            o["solid"] = solid.into();
        }
        if d.square() {
            o["cell_size"] = json!([d.right[0], d.down[1]]);
        } else {
            o["one_right"] = json!(d.right);
            o["one_down"] = json!(d.down);
        }
        Some(o)
    }

    pub fn reached(&self) -> Map<String, Value> {
        self.pr.p.goals.iter().zip(&self.goals).filter_map(|(g, t)| Some((g.name.clone(), (*t)?.into()))).collect()
    }

    pub fn violation(&self) -> Option<Value> {
        let v = self.broken.as_ref()?;
        Some(json!({ "code": v.code, "what": v.what, "unit": v.unit, "at": self.pr.src.at(v.loc) }))
    }

    /// 입력대로 가고, 그사이에 바뀐 것만 알려 준다. `log` 의 값은 바뀔 때마다 적는다.
    pub fn play(&mut self, t: &Trace, until: Option<&str>, look: &[String], log: &[String]) -> Result<Value, String> {
        const LOG: usize = 60;
        let until = until.map(|u| self.condition(u)).transpose()?;
        self.look(look)?;
        let p = &self.pr.p;
        let slot = |n: &String| p.states.iter().position(|s| s.name == *n).ok_or(format!("`{n}`: log 에는 state 와 save 의 값만"));
        let slots: Vec<usize> = log.iter().map(slot).collect::<Result<_, _>>()?;
        let kinds: Vec<_> = p.states.iter().map(|s| s.ty.kind).collect();
        let (before, from, met) = (self.now.mem.clone(), self.at, self.goals.clone());
        let mut last: Vec<i64> = slots.iter().map(|s| before[STATE as usize + s]).collect();
        let mut raw: Vec<(u32, usize, i64)> = vec![];
        let mut sounds: BTreeMap<u16, Vec<u32>> = BTreeMap::new();
        let inputs: Vec<Input> = t.inputs().collect();
        let stop = self.step(&inputs, until.as_ref(), &mut |t, vm| {
            vm.sounds.iter().for_each(|s| sounds.entry(*s).or_default().push(t));
            for (i, s) in slots.iter().enumerate() {
                let v = vm.mem[STATE as usize + s];
                if v != last[i] {
                    last[i] = v;
                    raw.push((t, i, v));
                }
            }
        });
        let mut o = Map::new();
        o.insert("tick".into(), self.at.into());
        o.insert("ran".into(), (self.at - from).into());
        o.insert(
            "stopped".into(),
            match &stop {
                Stop::End => "end".into(),
                Stop::Until => "until".into(),
                Stop::Violation => "violation".into(),
                Stop::Condition(why) => format!("조건을 계산할 수 없음: {why}").into(),
            },
        );
        o.insert("changed".into(), self.diff(&before).into());
        if !look.is_empty() {
            o.insert("look".into(), self.look(look)?);
        }
        if !log.is_empty() {
            let mut rows: Vec<Value> = vec![];
            for (t, i, v) in &raw {
                let v = self.pr.p.show(kinds[slots[*i]], *v);
                let full = rows.len() == LOG;
                match rows.last_mut().filter(|r| r["tick"] == *t) {
                    Some(r) => r[&log[*i]] = v,
                    None if full => break,
                    None => {
                        rows.push(json!({ "tick": t }));
                        rows.last_mut().unwrap()[&log[*i]] = v;
                    }
                }
            }
            if raw.last().is_some_and(|r| rows.last().is_some_and(|x| x["tick"] != r.0)) {
                o.insert("log_cut".into(), format!("너무 많아 처음 {LOG}번만. 짧게 나누어 간다").into());
            }
            o.insert("log".into(), rows.into());
        }
        if !sounds.is_empty() {
            let one = |(s, t): (&u16, &Vec<u32>)| (self.c.sounds[*s as usize].name.clone(), json!({ "times": t.len(), "at": &t[..t.len().min(5)] }));
            o.insert("sounds".into(), sounds.iter().map(one).collect::<Map<_, _>>().into());
        }
        o.insert("music".into(), self.music().into());
        let new: Map<String, Value> = self.reached().into_iter().filter(|(n, _)| self.pr.p.goals.iter().zip(&met).any(|(g, m)| g.name == *n && m.is_none())).collect();
        if !new.is_empty() {
            o.insert("goals_reached".into(), new.into());
        }
        if let Some(mut v) = self.violation() {
            v["input"] = self.trace().show().into();
            o.insert("violation".into(), v);
        }
        Ok(o.into())
    }

    /// 바뀐 것만: 값은 [전, 뒤], 배열은 칸마다, 풀은 살아 있는 수
    fn diff(&self, old: &[i64]) -> Map<String, Value> {
        const CELLS: usize = 8;
        let (p, new) = (&self.pr.p, &self.now.mem);
        let mut o = Map::new();
        let mut at = STATE as usize;
        for s in &p.states {
            if old[at] != new[at] && !ir::made(&s.name) {
                o.insert(s.name.clone(), json!([p.show(s.ty.kind, old[at]), p.show(s.ty.kind, new[at])]));
            }
            at += 1;
        }
        for d in &p.cameras {
            let [a, b] = [old, new].map(|m| [0, 1].map(|k| m[STATE as usize + d.at + k]));
            if a != b {
                o.insert(d.name.clone(), json!([{ "x": a[0], "y": a[1] }, { "x": b[0], "y": b[1] }]));
            }
        }
        if let Some(i) = p.mixer {
            let [a, b] = [old, new].map(|m| sim::volumes(&m[STATE as usize + i..]));
            if a != b {
                o.insert("mixer".into(), json!([a, b]));
            }
        }
        for a in p.arrays.iter().filter(|a| !a.konst) {
            let n = a.init.len();
            let hit: Vec<usize> = (0..n).filter(|i| old[at + i] != new[at + i]).collect();
            if !hit.is_empty() {
                let mut cells: Map<String, Value> = hit.iter().take(CELLS).map(|i| (i.to_string(), json!([p.show(a.ty.kind, old[at + i]), p.show(a.ty.kind, new[at + i])]))).collect();
                if hit.len() > CELLS {
                    cells.insert("more".into(), (hit.len() - CELLS).into());
                }
                o.insert(a.name.clone(), cells.into());
            }
            at += n;
        }
        for (d, l) in p.pools.iter().zip(&self.c.pools) {
            let alive = |m: &[i64]| (0..l.cap).filter(|i| m[(l.base + i * l.stride) as usize] != 0).count();
            if alive(old) != alive(new) {
                o.insert(d.name.clone(), json!({ "count": [alive(old), alive(new)] }));
            }
        }
        o
    }
}

/// "score=40, mode=Over, board[3]=1" → (메모리 자리, 값, 이름)
fn places(p: &Program, s: &str) -> Result<Vec<(usize, i64, String)>, String> {
    let one = |x: &str| -> Result<(usize, i64, String), String> {
        let (k, v) = x.split_once('=').ok_or(format!("`{x}`: `이름=값` 꼴이어야 함"))?;
        let (k, v) = (k.trim(), v.trim());
        let (name, i) = match k.strip_suffix(']').and_then(|k| k.split_once('[')) {
            Some((n, i)) => (n.trim(), Some(i.trim().parse::<usize>().map_err(|_| format!("`{k}`: 첨자는 수여야 함"))?)),
            None => (k, None),
        };
        let (at, ty) = match (p.states.iter().position(|d| d.name == name && !ir::made(name)), p.arrays.iter().position(|d| !d.konst && d.name == name), i) {
            (Some(n), _, None) => (STATE as usize + n, p.states[n].ty),
            (_, Some(n), Some(i)) if i < p.arrays[n].init.len() => {
                let before: usize = p.arrays[..n].iter().filter(|d| !d.konst).map(|d| d.init.len()).sum();
                (STATE as usize + p.states.len() + before + i, p.arrays[n].ty)
            }
            _ => return Err(format!("`{k}`: 그런 state 나 array 의 칸이 없음")),
        };
        let n = match ty.kind {
            ir::Kind::Bool => ["false", "true"].iter().position(|x| *x == v).map(|x| x as i64),
            ir::Kind::Enum(e) => p.enums[e].variants.iter().position(|x| x == v.rsplit('.').next().unwrap()).map(|x| x as i64),
            _ => v.parse().ok().filter(|n| (ty.lo..=ty.hi).contains(n)),
        };
        Ok((at, n.ok_or(format!("`{k}` 에 `{v}` 을(를) 넣을 수 없음 (범위나 이름이 맞지 않음)"))?, name.to_string()))
    };
    s.split(',').filter(|x| !x.trim().is_empty()).map(one).collect()
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::sim::Rng;

    /// 시험용 프로젝트 폴더. 끝나면 지운다
    pub struct Temp(pub PathBuf);
    impl Temp {
        pub fn new(tag: &str, src: &str, spec: &str) -> Temp {
            let t = Temp(std::env::temp_dir().join(format!("moru-{tag}-{}", std::process::id())));
            t.put("src/game.moru", src);
            t.put("spec/spec.moru", spec);
            t
        }
        pub fn put(&self, f: &str, text: &str) {
            let p = self.0.join(f);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, text).unwrap();
        }
        pub fn open(&self) -> Session {
            Session::open(&self.0, Setup::default()).unwrap_or_else(|e| panic!("{e}"))
        }
    }
    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    const GAMES: [(&str, &str, &str); 3] = [
        ("start", include_str!("../template/src/game.moru"), include_str!("../template/spec/spec.moru")),
        ("cave", include_str!("../examples/cave/src/game.moru"), include_str!("../examples/cave/spec/spec.moru")),
        ("bricks", include_str!("../examples/bricks/src/game.moru"), include_str!("../examples/bricks/spec/spec.moru")),
    ];

    fn random(s: &Session, r: &mut Rng, n: usize) -> Vec<Input> {
        let mut v = vec![];
        while v.len() < n {
            let i = Input { keys: r.below(512) as _, mx: r.below(s.c.w as u64) as _, my: r.below(s.c.h as u64) as _ };
            v.extend(std::iter::repeat_n(i, 1 + r.below(25) as usize));
        }
        v.truncate(n);
        v
    }

    /// 되감은 상태는 처음 지나갈 때와 같고, 나누어 가도, 조건을 걸고 가도 한 번에 간 것과 같다.
    #[test]
    fn rewinding_is_the_same_as_having_been_there() {
        for (tag, src, spec) in GAMES {
            let t = Temp::new(&format!("rewind-{tag}"), src, spec);
            let mut s = t.open();
            let mut r = Rng(11);
            let inputs = random(&s, &mut r, 3000);
            let mut was = vec![(s.now.mem.clone(), s.now.music, s.reached())];
            for i in &inputs {
                assert_eq!(s.step(&[*i], None, &mut |_, _| {}), Stop::End);
                was.push((s.now.mem.clone(), s.now.music, s.reached()));
            }
            let end = s.frames(&[3000])[0].px.clone();
            for _ in 0..60 {
                let to = r.below(3001) as u32;
                s.goto(to).unwrap();
                assert!((s.now.mem.clone(), s.now.music, s.reached()) == was[to as usize], "{tag} {to}틱");
            }
            // 앞으로도 갈 수 있고, 지나온 화면은 지금 자리와 상관없이 같다
            s.goto(10).unwrap();
            assert!(s.frames(&[0, 5, 3000])[2].px == end);
            s.goto(3000).unwrap();
            assert!(s.frames(&[3000])[0].px == end);
            assert!(s.goto(3001).is_err() && s.tick() == 3000);
            // 거짓인 조건을 걸면 검사 코드가 달라도 결과는 같다
            s.goto(0).unwrap();
            let never = s.condition("1 == 2").unwrap();
            assert_eq!(s.step(&inputs, Some(&never), &mut |_, _| {}), Stop::End);
            assert!(s.now.mem == was[3000].0 && s.now.music == was[3000].1 && s.reached() == was[3000].2);
            // 되감은 자리에서 가면 옛 앞날은 버린다
            s.goto(100).unwrap();
            s.step(&inputs[..5], None, &mut |_, _| {});
            assert!(s.last() == 105 && s.goto(106).is_err());
        }
    }

    const COUNTER: &str = "game \"t\" { screen 64 64 } state { n: int[0 to 50] = 0 hits: int[0 to 9] = 0 }
        array a[4]: int[0 to 50] = 0
        sound tick_tock { freq: 300, slide: 0, ms: 50, volume: 40, noise: 0 }
        system s writes n, hits, a { n += 1  if held(Key.A) { hits = min(hits + 1, 9)  play tick_tock }  a[n % 4] = n }
        tick { s } draw { rect(n, 0, 1, 1, #ffffff) }";

    /// 조건은 정확히 그 틱에 멈추고, 식이 아닌 것은 게임을 건드리지 않고 거절한다.
    /// 디딤돌은 빠르게 할 뿐이다: 처음부터 다시 돌린 것과 언제나 같고, 깨져도 답이 같고, 수가 늘지 않는다.
    #[test]
    fn marks_only_make_rewinding_faster() {
        // 한 번 튼 음악이 이어지고, 입력에 따라 바뀌는 게임
        let song = "game \"노래\" { screen 64 64 }
state { n: int[0 to 1000000] = 0 }
music one { tempo: 120, volume: 30, square: \"C4 E4\" }
music two { tempo: 120, volume: 30, square: \"G4 E4\" }
system go writes n {
  n = min(n + 1, 1000000)
  if pressed(Key.Start) and n % 3 == 0 { play one } else if pressed(Key.Start) { play two }
}
tick { go }
draw { background(#000000)  rect(n % 64, 0, 2, 2, #ffffff) }";
        for (tag, src, spec) in GAMES.into_iter().chain([("song", song, "intent I \"i\" manual goal g for I: reach n == 700 within 900")]) {
            let t = Temp::new(&format!("marks-{tag}"), src, spec);
            let mut r = Rng(5);
            let mut s = t.open();
            let input = random(&s, &mut r, 30_000);
            // 진실: 디딤돌 없이 처음부터 돌린 것
            let mut vm = s.first.0.wake(&s.c);
            let mut truth = vec![(vm.mem.clone(), vm.music)];
            for i in &input {
                vm.tick(*i).unwrap_or_else(|v| panic!("{tag}: {v:?}"));
                truth.push((vm.mem.clone(), vm.music));
            }
            for part in input.chunks(777) {
                s.step(part, None, &mut |_, _| {});
                assert!(s.marks.all.len() <= MARKS);
            }
            assert!(s.marks.every > EVERY && s.marks.all.len() > MARKS / 4, "{tag}: 걸러 내는 일이 일어나야 함");
            let goals = s.goals.clone();
            let known = |t: u32| goals.iter().map(|g| g.filter(|g| *g <= t)).collect::<Vec<_>>();
            let same =
                |s: &Session, t: u32| assert!((&s.now.mem, s.now.music) == (&truth[t as usize].0, truth[t as usize].1) && s.goals == known(t) && s.tick() == t && s.last() == 30_000, "{tag} {t}틱");
            let edge = s.marks.every;
            let mut places = vec![0, 1, edge - 1, edge, edge + 1, 29_999, 30_000, 15_000, 15_001, 0];
            places.extend((0..40).map(|_| r.below(30_001) as u32));
            for t in &places {
                s.goto(*t).unwrap();
                same(&s, *t);
            }
            assert!(s.goto(30_001).is_err());
            // 디딤돌을 갖가지로 망가뜨린다
            for (n, m) in s.marks.all.values_mut().enumerate() {
                match n % 5 {
                    0 => {
                        let i = n % m.now.mem.len();
                        m.now.mem[i] ^= 1;
                    }
                    1 => m.now.music = Some(9),
                    2 => m.sum ^= 1 << (n % 64),
                    3 => m.now.mem.truncate(3),
                    _ => {}
                }
            }
            for t in &places {
                s.goto(*t).unwrap();
                same(&s, *t);
            }
            // 지난 화면도 처음부터 돌려 그린 것과 같다
            let want = [3, 64, 65, 9_000, 29_000, 29_990];
            let slow: Vec<_> = want
                .iter()
                .map(|t| {
                    let mut cv = Canvas::new(s.c.w, s.c.h);
                    let _ = Moment { mem: truth[*t as usize].0.clone(), music: None }.wake(&s.c).draw(&mut cv);
                    cv.px
                })
                .collect();
            assert!(s.frames(&want).into_iter().map(|c| c.px).eq(slow), "{tag}");
            s.marks.all.clear();
            s.goto(12_345).unwrap();
            same(&s, 12_345);
            // 되감아 다른 길로 가면 옛 길의 디딤돌을 쓰지 않는다. 옛 길의 디딤돌이 끝까지 있는 채로 갈라진다
            s.goto(30_000).unwrap();
            s.goto(10_000).unwrap();
            let other = random(&s, &mut r, 9_000);
            s.step(&other, None, &mut |_, _| {});
            let (end, met) = (s.now.mem.clone(), s.goals.clone());
            let mut fresh = t.open();
            fresh.step(&[&input[..10_000], &other].concat(), None, &mut |_, _| {});
            assert!(fresh.now.mem == end && fresh.goals == met, "{tag}");
            for t in [10_001, 12_000, 15_555, 19_000] {
                let mut vm = fresh.first.0.wake(&fresh.c);
                [&input[..10_000], &other].concat()[..t].iter().for_each(|i| drop(vm.tick(*i)));
                s.goto(100).unwrap();
                s.goto(t as u32).unwrap();
                assert!((&s.now.mem, s.now.music) == (&vm.mem, vm.music) && s.last() == 19_000, "{tag} {t}틱");
            }
            assert!(s.now.mem == end && s.goals == met, "{tag}");
        }
    }

    /// 100,000틱을 놀아도 디딤돌은 늘지 않고, 상태가 큰 게임에서는 수를 줄인다. 되감은 자리는 언제나 맞다.
    #[test]
    fn long_plays_stay_bounded() {
        let big = "game \"큼\" { screen 16 16 }
state { n: int[0 to 1000000] = 0 }
array a[16000]: int[0 to 9] = 0
system go writes n, a { n = min(n + 1, 1000000)  a[n % 16000] = n % 10 }
tick { go }
draw { background(#000000) }";
        let small = big.replace("16000", "16");
        for (tag, src, ticks) in [("small", small.as_str(), 100_000u32), ("big", big, 20_000)] {
            let t = Temp::new(&format!("long-{tag}"), src, "");
            let mut s = t.open();
            for _ in 0..ticks / 1000 {
                s.step(&[Input::default(); 1000], None, &mut |_, _| {});
            }
            let bytes = s.marks.all.len() * s.now.mem.len() * 8;
            assert!(s.marks.all.len() <= MARKS && bytes <= MARK_BYTES + s.now.mem.len() * 8 && s.marks.all.len() >= 8, "{tag}: 디딤돌 {}개 {bytes}B", s.marks.all.len());
            // 다시 돌릴 틱은 언제나 간격보다 적다
            assert!(ticks / s.marks.every <= s.marks.all.len() as u32, "{tag}: 빈 곳이 있음");
            for to in [ticks - 1, 1, ticks / 2 + 1, 0, ticks] {
                s.goto(to).unwrap();
                assert!(s.now.mem[STATE as usize] == to as i64 && s.last() == ticks, "{tag} {to}");
            }
        }
    }

    /// 여러 게임을 번갈아 해도 서로 건드리지 않고, 하나만 할 때와 같다.
    #[test]
    fn games_do_not_touch_each_other() {
        let t: Vec<Temp> = GAMES.iter().map(|(tag, src, spec)| Temp::new(&format!("many-{tag}"), src, spec)).collect();
        let mut all: Vec<Session> = (0..12).map(|i| t[i % 3].open()).collect();
        let play: Vec<Vec<Input>> = all.iter().enumerate().map(|(i, s)| random(s, &mut Rng(100 + i as u64 / 6), 4_000)).collect();
        for part in 0..40 {
            for (s, p) in all.iter_mut().zip(&play) {
                s.step(&p[part * 100..][..100], None, &mut |_, _| {});
                if part % 7 == 3 {
                    s.goto(part as u32 * 50).unwrap();
                    s.goto(s.last()).unwrap();
                }
            }
        }
        for (i, (s, p)) in all.iter().zip(&play).enumerate() {
            let mut alone = t[i % 3].open();
            alone.step(p, None, &mut |_, _| {});
            assert!(alone.now.mem == s.now.mem && alone.goals == s.goals && alone.now.music == s.now.music, "{i}");
        }
    }

    #[test]
    fn conditions_stop_on_the_exact_tick() {
        let t = Temp::new("until", COUNTER, "intent I \"i\" manual goal g for I: reach n == 7 within 60");
        let mut s = t.open();
        let go = |s: &mut Session, input: &str, until: Option<&str>| s.play(&Trace::parse(1, input).unwrap(), until, &[], &["hits".into()]);
        let v = go(&mut s, "_*3, A*2, _*30", Some("n == 9 or hits > 5")).unwrap();
        assert_eq!((v["tick"].clone(), v["ran"].clone(), v["stopped"].clone()), (9.into(), 9.into(), "until".into()));
        assert_eq!(v["changed"], json!({ "n": [0, 9], "hits": [0, 2], "a": { "0": [0, 8], "1": [0, 9], "2": [0, 6], "3": [0, 7] } }));
        assert_eq!(v["log"], json!([{ "tick": 4, "hits": 1 }, { "tick": 5, "hits": 2 }]));
        assert_eq!(v["sounds"], json!({ "tick_tock": { "times": 2, "at": [4, 5] } }));
        assert_eq!(v["goals_reached"], json!({ "g": 7 }));
        for bad in [
            "",
            "n ==",
            "n",
            "zzz == 1",
            "held(Key.A)",
            "n == 1 expect n == 1",
            "n == 1 } scenario x for I { expect true",
            "n == 1 } rule q for I: always n >= 0 scenario x for I { expect true",
            "n == 1 restart",
        ] {
            assert!(go(&mut s, "_*3", Some(bad)).is_err(), "{bad}");
            assert_eq!(s.tick(), 9);
        }
        // 계산할 수 없는 조건은 그렇다고 말한다
        let v = go(&mut s, "_*3", Some("a[n - 5] == 1000")).unwrap();
        assert!(v["stopped"].as_str().unwrap().contains("조건을 계산할 수 없음"), "{v}");
        // 규칙이 깨지면 그 틱에 멈추고, 다시 일으킬 입력을 준다
        let v = go(&mut s, "_*60", None).unwrap();
        assert_eq!((v["stopped"].clone(), v["tick"].clone(), v["violation"]["input"].clone()), ("violation".into(), 51.into(), "_*3, A*2, _*46".into()));
        assert_eq!(go(&mut s, "_*5", None).unwrap()["ran"], 0);
        s.goto(50).unwrap();
        assert!(s.broken.is_none());
        s.goto(51).unwrap();
        assert!(s.broken.is_some());
    }

    /// 플레이한 것은 시나리오와 기록 파일로 남고, 둘 다 같은 곳에 닿는다.
    #[test]
    fn play_becomes_a_scenario_and_a_recording() {
        let (_, src, spec) = GAMES[2];
        let t = Temp::new("export", src, spec);
        let mut s = t.open();
        let inputs = random(&s, &mut Rng(4), 200);
        s.step(&inputs, None, &mut |_, _| {});
        let id = s.pr.p.intents[0].id.clone();
        let lives = s.look(&[]).unwrap().as_object().unwrap().iter().find(|x| x.1.is_i64()).map(|x| format!("{} == {}", x.0, x.1)).unwrap();
        let text = s.scenario("as_played", &id, &lives).unwrap();
        assert!(s.scenario("no", &id, &format!("not ({lives})")).is_err());
        t.put("spec/more.moru", &text);
        assert!(s.stale());
        let p = project::open(&t.0).unwrap().unwrap_or_else(|e| panic!("{}", project::diags(&e)));
        let c = compile(&p.p, true);
        let i = p.p.scenarios.iter().position(|x| x.name == "as_played").unwrap();
        assert!(sim::scenario(&p.p, &c, i, &mut vec![false; p.p.rules.len()]).error.is_none());
        assert_eq!(s.keep("one", false).unwrap(), "play/one");
        assert_eq!(p.trace("play/one").unwrap(), s.trace());
        for bad in ["", "../x", "a/b", "a b", "c:x"] {
            assert!(s.keep(bad, false).is_err(), "{bad}");
        }
        let odd = Session::open(&t.0, Setup { set: "zzz=1".into(), ..Setup::default() });
        assert!(odd.is_err());
    }

    /// 승인된 명세이면 배포판이 만들어지고, 그 안의 게임은 원래와 같다. 아니면 만들지 않는다.
    #[test]
    fn building_needs_approval() {
        let t = Temp::new("build", COUNTER.replace("n += 1", "n = min(n + 1, 50)").as_str(), "intent I \"i\" rule r for I: step n >= old(n)");
        t.put("runner", "not an exe");
        let p = project::open(&t.0).unwrap().ok().unwrap();
        let go = |p: &Project| crate::bundle::build(p, &t.0.join("runner"), &t.0.join("out")).map_err(|e| e.1);
        assert!(go(&p).err().unwrap().contains("미승인") && !t.0.join("out").exists());
        p.accept().unwrap();
        assert!(go(&p).unwrap().ok());
        let c = crate::bundle::unpack(&std::fs::read(t.0.join("out")).unwrap()).unwrap();
        assert_eq!(serde_json::to_value(&c).unwrap(), serde_json::to_value(compile(&p.p, false)).unwrap());
    }

    // ── MCP ──

    use crate::mcp::Server;

    fn call(s: &mut Server, name: &str, args: Value) -> (bool, Value) {
        let q = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": { "name": name, "arguments": args } });
        let v = s.answer(&q.to_string()).unwrap();
        assert!(!v.to_string().contains('\n'), "한 줄이어야 함");
        let r = &v["result"];
        (r["isError"] == false, r["content"].clone())
    }
    fn said(c: &Value) -> Value {
        serde_json::from_str(c[0]["text"].as_str().unwrap()).unwrap()
    }

    /// 규격의 두 시대에 모두 답하고, 이상한 말에도 죽지 않는다.
    #[test]
    fn the_server_speaks_both_protocols_and_survives_nonsense() {
        let mut s = Server::new("없는 폴더".into());
        let mut ask = |q: Value| s.answer(&q.to_string());
        let meta = json!({ "io.modelcontextprotocol/protocolVersion": "2026-07-28", "io.modelcontextprotocol/clientCapabilities": {} });
        let v = ask(json!({ "jsonrpc": "2.0", "id": "d", "method": "server/discover", "params": { "_meta": meta } })).unwrap();
        assert!(v["id"] == "d" && v["result"]["supportedVersions"] == json!(["2026-07-28"]) && v["result"]["resultType"] == "complete");
        let v = ask(json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list", "params": { "_meta": meta } })).unwrap();
        assert!(v["result"]["ttlMs"].is_i64() && v["result"]["resultType"] == "complete");
        let v = ask(json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list", "params": { "_meta": { "io.modelcontextprotocol/protocolVersion": "1900-01-01" } } })).unwrap();
        assert!(v["error"]["code"] == -32022 && v["error"]["data"]["supported"] == json!(["2026-07-28"]));
        let v = ask(json!({ "jsonrpc": "2.0", "id": 0, "method": "initialize", "params": { "protocolVersion": "2025-06-18" } })).unwrap();
        assert!(v["id"] == 0 && v["result"]["protocolVersion"] == "2025-06-18" && v["result"].get("resultType").is_none());
        assert!(ask(json!({ "jsonrpc": "2.0", "method": "notifications/initialized" })).is_none());
        let v = ask(json!({ "jsonrpc": "2.0", "id": 3, "method": "tools/list" })).unwrap();
        let tools: Vec<&str> = v["result"]["tools"].as_array().unwrap().iter().map(|t| t["name"].as_str().unwrap()).collect();
        assert!(tools.contains(&"game_step") && !tools.iter().any(|t| t.contains("accept") || t.contains("approve") || t.contains("build")), "승인은 사람만: {tools:?}");
        for (line, code) in [
            ("{", -32700),
            ("[]", -32600),
            ("3", -32600),
            ("{\"id\":1}", -32600),
            ("{\"id\":1,\"method\":\"ping\"}", -32600),
            ("{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"nope\"}", -32601),
            ("{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"tools/call\"}", -32602),
        ] {
            assert_eq!(s.answer(line).unwrap()["error"]["code"], code, "{line}");
        }
        for (t, a) in [
            ("game_step", json!({ "input": "_*1" })),
            ("game_start", json!({})),
            ("game_step", json!({})),
            ("game_step", json!([1])),
            ("game_shot", json!({ "last": "x" })),
            ("check", json!({ "nope": 1 })),
            ("art_import", json!({ "file": "x", "name": "y" })),
        ] {
            assert!(!call(&mut s, t, a.clone()).0, "{t} {a}");
        }
    }

    /// AI가 쓰는 차례대로: 켜고, 가고, 보고, 되감고, 고치고, 같은 입력으로 다시.
    #[test]
    fn a_game_can_be_played_and_fixed_over_mcp() {
        let t = Temp::new("mcp", COUNTER, "intent I \"i\" manual goal g for I: reach n == 7 within 60");
        let mut s = Server::new(t.0.clone());
        let v = said(&call(&mut s, "game_start", json!({})).1);
        assert!(v["game"] == "g1" && v["keys"] == json!({ "A": "Z / Space" }) && v["goals"]["g"].as_str().unwrap().contains("n == 7") && v["state"]["n"] == 0, "{v}");
        let v = said(&call(&mut s, "game_step", json!({ "input": "_*60", "look": ["n"] })).1);
        assert!(v["stopped"] == "violation" && v["look"]["n"] == 50, "{v}");
        assert!(!call(&mut s, "game_step", json!({ "input": "_*1" })).0);
        assert_eq!(said(&call(&mut s, "game_goto", json!({ "tick": 20, "look": ["n"] })).1)["state"], json!({ "n": 20 }));
        let (ok, c) = call(&mut s, "game_shot", json!({ "last": 3, "every": 5 }));
        assert!(ok && c[1]["text"].as_str().unwrap().contains("[10, 15, 20]"));
        // 그림은 진짜 PNG 이고 세 장면이 들어 있다: n 번째 칸의 점이 틱마다 옮겨 간다
        let b64 = c[0]["data"].as_str().unwrap();
        let val = |c: u8| b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/".iter().position(|x| *x == c).unwrap_or(0) as u32;
        let raw: Vec<u8> = b64.as_bytes().chunks(4).flat_map(|q| (q.iter().fold(0, |n, c| n << 6 | val(*c)) << 8).to_be_bytes()[..3].to_vec()).collect();
        let i = crate::picture::read(&raw, 4096).unwrap();
        let by = i.w / (64 * 3 + 8);
        assert!([10, 15, 20].iter().enumerate().all(|(k, n)| i.px[(k * 68 + n) * by] == [255, 255, 255, 255]));
        // 고친 코드에서 같은 입력을 다시. 옛 게임은 비교하도록 남는다
        call(&mut s, "game_goto", json!({ "tick": 51 }));
        t.put("src/game.moru", &COUNTER.replace("n += 1", "n = min(n + 1, 50)"));
        let v = said(&call(&mut s, "game_start", json!({ "again": "g1", "input": "A*2" })).1);
        assert!(v["game"] == "g2" && v["tick"] == 53 && v["state"]["hits"] == 2 && v.get("violation").is_none(), "{v}");
        assert!(!call(&mut s, "game_state", json!({})).0, "둘이면 골라야 한다");
        assert!(call(&mut s, "game_state", json!({ "game": "g1" })).0);
        call(&mut s, "game_goto", json!({ "game": "g1", "tick": 3 }));
        assert!(said(&call(&mut s, "game_step", json!({ "game": "g1", "input": "_" })).1)["stale"].is_string());
        for n in 3..=5 {
            assert_eq!(said(&call(&mut s, "game_start", json!({})).1)["closed"], if n == 5 { json!("g1") } else { Value::Null });
        }
        // 너무 긴 것은 돌리기 전에 막는다
        for input in ["_*4000000000", "_*4000000000, _*4000000000", "", "_*0"] {
            assert!(!call(&mut s, "game_step", json!({ "game": "g5", "input": input })).0, "{input}");
        }
        let v = said(&call(&mut s, "check", json!({ "fast": true })).1);
        assert!(v["status"] == "PARTIAL" && v.get("trusted").is_none(), "{v}");
        assert!(call(&mut s, "guide", json!({ "topic": "language" })).1[0]["text"].as_str().unwrap().contains("# Moru 언어"));
    }
}
