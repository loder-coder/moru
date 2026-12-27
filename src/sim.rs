//! 시뮬레이션: 시나리오, 도달 목표의 증거(입력 기록) 찾기, 퍼징.
//!
//! 정적 증명은 "나쁜 일이 결코 없다"를, 여기서는 "좋은 일이 실제로 일어난다"를 확인한다.
//! 퍼징은 증명기를 시험하기도 한다: 증명된 의무가 실행에서 깨지면 검증기의 결함이다.

use crate::code::*;
use crate::diag::Diag;
use crate::ir::*;
use crate::vm::*;
use serde_json::{json, Map, Value};
use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

pub struct Rng(pub u64);
impl Rng {
    #[allow(clippy::should_implement_trait)]
    pub fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E3779B97F4A7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58476D1CE4E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D049BB133111EB);
        z ^ (z >> 31)
    }
    pub fn below(&mut self, n: u64) -> u64 {
        self.next() % n.max(1)
    }
}

/// 입력 기록: 같은 입력이 이어지는 구간들
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Trace {
    pub seed: i64,
    /// 켤 때 저장되어 있던 값들. 비었으면 처음 켜는 것이다
    pub saves: Vec<(String, i64)>,
    pub runs: Vec<(Input, u32)>,
}

impl Trace {
    pub fn push(&mut self, i: Input, n: u32) {
        match self.runs.last_mut() {
            Some(r) if r.0 == i => r.1 += n,
            _ => self.runs.push((i, n)),
        }
    }
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
    pub fn len(&self) -> u32 {
        self.runs.iter().map(|r| r.1).sum()
    }
    pub fn inputs(&self) -> impl Iterator<Item = Input> + '_ {
        self.runs.iter().flat_map(|r| std::iter::repeat_n(r.0, r.1 as usize))
    }
    /// 딱 n틱이 되게 자르거나, 키를 뗀 채로 늘린다
    pub fn fit(&mut self, n: u32) {
        let mut left = n;
        self.runs.retain_mut(|r| {
            r.1 = r.1.min(left);
            left -= r.1;
            r.1 > 0
        });
        let last = self.runs.last().map_or(Input::default(), |r| Input { keys: 0, ..r.0 });
        if left > 0 {
            self.push(last, left);
        }
    }
    /// `Right+A*30, _*5, Click@100:50*1` 꼴
    pub fn show(&self) -> String {
        let one = |(i, n): &(Input, u32)| {
            let ks: Vec<&str> = (0..KEYS.len()).filter(|k| i.keys >> k & 1 == 1).map(|k| KEYS[k]).collect();
            let mut s = if ks.is_empty() { "_".to_string() } else { ks.join("+") };
            if i.mx != 0 || i.my != 0 {
                s += &format!("@{}:{}", i.mx, i.my);
            }
            format!("{s}*{n}")
        };
        self.runs.iter().map(one).collect::<Vec<_>>().join(", ")
    }
    pub fn parse(seed: i64, s: &str) -> Result<Trace, String> {
        let mut t = Trace { seed, ..Default::default() };
        for part in s.split(',').map(str::trim).filter(|p| !p.is_empty()) {
            let (head, n) = part.split_once('*').unwrap_or((part, "1"));
            let n: u32 = n.trim().parse().map_err(|_| format!("반복 수가 잘못됨: {part}"))?;
            let (keys, pos) = head.split_once('@').map_or((head, None), |(a, b)| (a, Some(b)));
            let mut i = Input::default();
            for k in keys.split('+').map(str::trim).filter(|k| !k.is_empty() && *k != "_") {
                let b = KEYS.iter().position(|x| x.eq_ignore_ascii_case(k)).ok_or(format!("모르는 키 {k} (가능: {}, _)", KEYS.join(" ")))?;
                i.keys |= 1 << b;
            }
            if let Some((x, y)) = pos.and_then(|p| p.split_once(':')) {
                i.mx = x.trim().parse().map_err(|_| "마우스 좌표가 잘못됨")?;
                i.my = y.trim().parse().map_err(|_| "마우스 좌표가 잘못됨")?;
            }
            t.runs.push((i, n));
        }
        Ok(t)
    }
}

/// 음량 셋을 이름 붙여서
pub fn volumes(v: &[i64]) -> Value {
    json!({ "master": v[0], "music": v[1], "sfx": v[2] })
}

/// 상태를 이름 붙은 JSON으로. AI가 화면 대신 읽는다.
pub fn dump(p: &Program, c: &Code, mem: &[i64]) -> Value {
    let mut o = Map::new();
    let mut at = 5;
    for s in &p.states {
        if shown(&s.name) {
            o.insert(s.name.clone(), p.show(s.ty.kind, mem[at]));
        }
        at += 1;
    }
    // 화면의 점과 세계의 자리를 잇는 데 필요하다: 세계 = 화면 + 이 값
    for d in &p.cameras {
        o.insert(d.name.clone(), json!({ "x": mem[STATE as usize + d.at], "y": mem[STATE as usize + d.at + 1] }));
    }
    if let Some(i) = p.mixer {
        o.insert("mixer".into(), volumes(&mem[STATE as usize + i..]));
    }
    for a in p.arrays.iter().filter(|a| !a.konst) {
        let v = &mem[at..at + a.init.len()];
        at += a.init.len();
        let show = |x: &i64| p.show(a.ty.kind, *x);
        let shown = if v.len() <= 24 {
            v.iter().map(show).collect()
        } else {
            // 긴 배열은 가장 흔한 값과 다른 칸만
            let mut n: HashMap<i64, usize> = HashMap::new();
            v.iter().for_each(|x| *n.entry(*x).or_default() += 1);
            let most = *n.iter().max_by_key(|x| (*x.1, *x.0)).unwrap().0;
            let rest: Map<String, Value> = v.iter().enumerate().filter(|x| *x.1 != most).map(|(i, x)| (i.to_string(), show(x))).collect();
            json!({ "len": v.len(), "mostly": show(&most), "except": rest })
        };
        o.insert(a.name.clone(), shown);
    }
    for (d, l) in p.pools.iter().zip(&c.pools) {
        let mut v = vec![];
        for i in 0..l.cap {
            let b = (l.base + i * l.stride) as usize;
            if mem[b] != 0 {
                let mut e = Map::new();
                e.insert("id".into(), i.into());
                for (j, f) in d.fields.iter().enumerate().filter(|f| shown(&f.1 .0)) {
                    e.insert(f.0.clone(), p.show(f.1.kind, mem[b + 1 + j]));
                }
                v.push(Value::from(e));
            }
        }
        o.insert(d.name.clone(), v.into());
    }
    o.into()
}

/// 프로그램이 읽는 키와 마우스
pub fn used_inputs(p: &Program) -> (Vec<u8>, bool) {
    let mut keys = vec![];
    let mut mouse = false;
    each_expr(p, &mut |e| {
        e.walk(&mut |x| match x.k {
            K::Held(k) | K::Pressed(k) if !keys.contains(&k) => keys.push(k),
            K::MouseX | K::MouseY => mouse = true,
            _ => {}
        })
    });
    (keys, mouse)
}

/// system, action, start의 모든 식
fn each_expr(p: &Program, f: &mut dyn FnMut(&E)) {
    p.systems.iter().for_each(|s| exprs(&s.body.stmts, f));
    p.actions.iter().for_each(|a| exprs(&a.body.stmts, f));
    exprs(&p.start.stmts, f);
}

struct Bot<'a> {
    rng: Rng,
    keys: &'a [u8],
    mouse: bool,
    w: i64,
    h: i64,
}

impl Bot<'_> {
    /// 사람처럼: 몇 개의 키를 잠깐 또는 한참 누른다
    fn segment(&mut self) -> (Input, u32) {
        let mut i = Input::default();
        for _ in 0..self.rng.below(3) {
            if !self.keys.is_empty() {
                i.keys |= 1 << self.keys[self.rng.below(self.keys.len() as u64) as usize];
            }
        }
        if self.mouse {
            i.mx = self.rng.below(self.w as u64) as i32;
            i.my = self.rng.below(self.h as u64) as i32;
        }
        let n = match self.rng.below(3) {
            0 => 1 + self.rng.below(3),
            1 => 4 + self.rng.below(12),
            _ => 10 + self.rng.below(40),
        };
        (i, n as u32)
    }
}

/// 실행 중 발견한 위반과 그것을 다시 일으키는 입력
#[derive(Clone, Debug)]
pub struct Found {
    pub v: Violation,
    pub trace: Trace,
}

impl Found {
    pub fn json(&self) -> Value {
        let mut v = json!({ "what": self.v.what, "unit": self.v.unit, "tick": self.trace.len(), "seed": self.trace.seed, "input": self.trace.show() });
        if !self.trace.saves.is_empty() {
            v["save"] = self.trace.saves.iter().map(|x| format!("{}={}", x.0, x.1)).collect::<Vec<_>>().join(",").into();
        }
        v
    }
}

pub struct Scenario {
    pub ticks: u32,
    pub error: Option<Diag>,
    pub found: Option<Found>,
}

pub fn scenario(p: &Program, c: &Code, i: usize, seen: &mut [bool]) -> Scenario {
    let s = &p.scenarios[i];
    let seed = s.steps.iter().find_map(|x| if let Act::Seed(n) = x.0 { Some(n) } else { None }).unwrap_or(1);
    let mut vm = Vm::new(c, seed, true);
    let mut t = Trace { seed, ..Default::default() };
    let mut mouse = (0, 0);
    let mut k = 0;
    let mut before = 0; // restart 전까지의 틱
    let mut error = None;
    let result = (|| -> Result<(), Violation> {
        vm.begin()?;
        for (a, loc) in &s.steps {
            let go = |vm: &mut Vm, t: &mut Trace, keys: u16, n: i64| {
                for _ in 0..n {
                    let i = Input { keys, mx: mouse.0, my: mouse.1 };
                    t.push(i, 1);
                    vm.tick(i)?;
                }
                Ok(())
            };
            match a {
                Act::Seed(_) => {}
                Act::Press(k) => {
                    go(&mut vm, &mut t, *k, 1)?;
                    go(&mut vm, &mut t, 0, 1)?;
                }
                Act::Hold(k, n) => go(&mut vm, &mut t, *k, *n)?,
                Act::Wait(n) => go(&mut vm, &mut t, 0, *n)?,
                Act::Mouse(x, y) => mouse = (*x as i32, *y as i32),
                Act::Restart => {
                    let saves = vm.saved();
                    let mut again = Vm::new(c, seed, true);
                    again.load(&saves);
                    again.seen.clone_from(&vm.seen);
                    vm = again;
                    before += t.len();
                    t = Trace { seed, saves, runs: vec![] };
                    vm.begin()?;
                }
                Act::Expect(_) => {
                    let ok = vm.eval(c.expects[i][k])? != 0;
                    k += 1;
                    if !ok {
                        let mut d = Diag::new("S01", *loc, format!("scenario `{}`: expect 가 거짓", s.name)).hint(crate::help::hint("S01"));
                        d.counterexample = Some(json!({ "tick": t.len(), "state": dump(p, c, &vm.mem) }));
                        error = Some(d);
                        return Ok(());
                    }
                }
            }
        }
        Ok(())
    })();
    seen.iter_mut().zip(&vm.seen).for_each(|(a, b)| *a |= b);
    let ticks = before + t.len();
    let found = result.err().map(|v| Found { v, trace: t });
    if let Some(f) = &found {
        let mut d = Diag::new("S02", s.loc, format!("scenario `{}` 도중 {}", s.name, f.v.what));
        d.reproduced = Some(f.json());
        error = Some(d);
    }
    Scenario { ticks, error, found }
}

/// 기록을 다시 돌려 목표에 닿는 틱을 찾는다. 이것이 도달 증거의 검사기다.
pub fn replay(c: &Code, g: usize, within: i64, t: &Trace, seen: &mut [bool]) -> Option<u32> {
    let mut vm = Vm::new(c, t.seed, true);
    vm.begin().ok()?;
    let f = c.goals[g].0;
    let mut n = 0;
    let mut inputs = t.inputs().take(within as usize);
    while vm.eval(f).ok()? == 0 {
        vm.tick(inputs.next()?).ok()?;
        n += 1;
    }
    seen.iter_mut().zip(&vm.seen).for_each(|(a, b)| *a |= b);
    Some(n)
}

/// 목표를 찾는 데 들일 힘. 스레드가 하나이고 시간이 넉넉하면 결과가 언제나 같다.
#[derive(Clone, Copy)]
pub struct Effort {
    pub time: Duration,
    pub ticks: u64,
    pub threads: u64,
}

pub struct Search {
    pub trace: Option<Trace>,
    pub ticks: u64,
    pub broken: Option<Found>,
    /// toward 의 (처음 값, 가장 컸던 값)
    pub near: Option<(i64, i64)>,
}

struct Node {
    /// 후보에서 모두 빠지면 비운다 (경로만 남는다)
    mem: Vec<i64>,
    uses: u8,
    score: i64,
    tick: u32,
    parent: usize,
    seg: (Input, u32),
}

impl Node {
    fn drop_use(&mut self) {
        self.uses -= 1;
        if self.uses == 0 {
            self.mem = vec![];
        }
    }
}

struct Cell {
    key: u64,
    node: usize,
    visits: u32,
}

const CELLS: usize = 6000;

/// 상태를 거칠게 나눈 칸. 큰 수는 16칸, 작은 수는 4칸으로 본다.
fn cell(p: &Program, mem: &[i64], score: i64) -> u64 {
    let mut h = score as u64 ^ 0x9E37_79B9;
    for (i, s) in p.states.iter().enumerate().filter(|s| !made(&s.1.name) && p.anim(s.1.ty.kind).is_none()) {
        let (v, n) = (mem[STATE as usize + i], s.ty.hi - s.ty.lo + 1);
        let b = match s.ty.kind {
            Kind::Int if n > 256 => (v - s.ty.lo) * 16 / n,
            Kind::Int if n > 4 => (v - s.ty.lo) * 4 / n,
            _ => v,
        };
        h = (h ^ b as u64).wrapping_mul(0x100_0000_01B3).rotate_left(23);
    }
    h
}

/// 목표에 닿는 입력을 찾는다. 유망한 상태와 새로운 상태를 저장해 두고 거기서 이어서 시도한다.
/// known가 있으면 (예전 코드에서 통하던 기록) 그 길을 먼저 따라가며 갈림길을 잡는다.
pub fn search(p: &Program, c: &Code, g: usize, effort: Effort, known: Option<&Trace>) -> Search {
    let (keys, mouse) = used_inputs(p);
    let within = p.goals[g].within as u32;
    let (reach, toward) = c.goals[g];
    let stop = AtomicBool::new(false);
    let total = AtomicU64::new(0);
    let best: Mutex<Option<Trace>> = Mutex::new(None);
    let bad: Mutex<Option<Found>> = Mutex::new(None);
    let high = Mutex::new((i64::MIN, i64::MIN));
    let end = Instant::now() + effort.time;
    let work = |id: u64| {
        let known = known.filter(|_| id == 0);
        let seed = known.map_or(1 + id as i64 / 2, |t| t.seed); // 게임 씨앗도 몇 가지 시도한다
        let mut path: VecDeque<(Input, u32)> = VecDeque::new();
        for (i, n) in known.iter().flat_map(|t| &t.runs) {
            (0..*n).step_by(15).for_each(|k| path.push_back((*i, (*n - k).min(15))));
        }
        let mut bot = Bot { rng: Rng(id * 7919 + 13), keys: &keys, mouse, w: p.w, h: p.h };
        let mut vm = Vm::new(c, seed, true);
        let trace_to = |nodes: &[Node], mut i: usize, last: Option<(Input, u32)>| {
            let mut segs: Vec<(Input, u32)> = last.into_iter().collect();
            while i != 0 {
                segs.push(nodes[i].seg);
                i = nodes[i].parent;
            }
            let mut t = Trace { seed, ..Default::default() };
            segs.iter().rev().for_each(|s| t.push(s.0, s.1));
            t
        };
        if vm.begin().is_err() {
            return;
        }
        if vm.eval(reach) == Ok(1) {
            *best.lock().unwrap() = Some(Trace { seed, ..Default::default() });
            stop.store(true, Ordering::Relaxed);
            return;
        }
        let score = |vm: &mut Vm| toward.map_or(0, |f| vm.eval(f).unwrap_or(i64::MIN));
        let s0 = score(&mut vm);
        high.lock().unwrap().0 = s0;
        // 처음 상태(0번)는 top, cells에 더해 하나를 더 세어 언제나 남긴다
        let mut nodes = vec![Node { mem: vm.mem.clone(), uses: 3, score: s0, tick: 0, parent: 0, seg: (Input::default(), 0) }];
        // 점수가 높은 순으로 유지하는 후보들
        let mut top: Vec<usize> = vec![0];
        // 서로 다른 상황들. 덜 가 본 곳부터 고른다
        let mut cells = vec![Cell { key: cell(p, &vm.mem, s0), node: 0, visits: 0 }];
        let mut index: HashMap<u64, usize> = HashMap::from([(cells[0].key, 0)]);
        // 점수가 가장 높은 칸들
        let mut front: Vec<usize> = vec![0];
        let mut top_score = i64::MIN;
        while !stop.load(Ordering::Relaxed) && Instant::now() < end && total.load(Ordering::Relaxed) < effort.ticks {
            let from = match bot.rng.below(10) {
                _ if !path.is_empty() => 0,
                0..=2 => top[bot.rng.below(top.len().min(12) as u64) as usize],
                3 => top[bot.rng.below(top.len() as u64) as usize],
                4 => 0,
                n => {
                    let mut pick = 0;
                    for k in 0..6 {
                        let i = if n < 8 { front[bot.rng.below(front.len() as u64) as usize] } else { bot.rng.below(cells.len() as u64) as usize };
                        if k == 0 || cells[i].visits < cells[pick].visits {
                            pick = i;
                        }
                    }
                    cells[pick].visits += 1;
                    cells[pick].node
                }
            };
            let hops = if path.is_empty() { 1 + bot.rng.below(4) as usize } else { path.len() };
            let mut cur = from;
            vm.mem.clone_from(&nodes[from].mem);
            for _ in 0..hops {
                let (i, n) = path.pop_front().unwrap_or_else(|| bot.segment());
                let tick = nodes[cur].tick;
                let n = n.min(within - tick.min(within));
                if n == 0 {
                    break;
                }
                for j in 0..n {
                    if let Err(v) = vm.tick(i) {
                        *bad.lock().unwrap() = Some(Found { v, trace: trace_to(&nodes, cur, Some((i, j + 1))) });
                        stop.store(true, Ordering::Relaxed);
                        return;
                    }
                    if vm.eval(reach) == Ok(1) {
                        let t = trace_to(&nodes, cur, Some((i, j + 1)));
                        let mut b = best.lock().unwrap();
                        if b.as_ref().is_none_or(|x| x.len() > t.len()) {
                            *b = Some(t);
                        }
                        stop.store(true, Ordering::Relaxed);
                        return;
                    }
                }
                total.fetch_add(n as u64, Ordering::Relaxed);
                let sc = score(&mut vm);
                if sc > top_score {
                    top_score = sc;
                    let mut h = high.lock().unwrap();
                    h.1 = h.1.max(sc);
                }
                nodes.push(Node { mem: vm.mem.clone(), uses: 1, score: sc, tick: tick + n, parent: cur, seg: (i, n) });
                cur = nodes.len() - 1;
                if toward.is_some() {
                    let key = |i: usize| (nodes[i].score, -(nodes[i].tick as i64));
                    let at = top.partition_point(|x| key(*x) >= key(cur));
                    if at < 200 {
                        top.insert(at, cur);
                        nodes[cur].uses += 1;
                        if top.len() > 200 {
                            nodes[top.pop().unwrap()].drop_use();
                        }
                    }
                }
                let key = cell(p, &vm.mem, sc);
                let slot = match index.get(&key) {
                    Some(i) => (nodes[cells[*i].node].tick > tick + n).then_some(*i),
                    None if cells.len() < CELLS => {
                        cells.push(Cell { key, node: 0, visits: 0 });
                        nodes[0].uses += 1;
                        Some(cells.len() - 1)
                    }
                    // 가득 찼으면 점수가 낮고 많이 가 본 칸을 내보낸다
                    None => (0..8)
                        .map(|_| bot.rng.below(cells.len() as u64) as usize)
                        .min_by_key(|i| (nodes[cells[*i].node].score, u32::MAX - cells[*i].visits))
                        .filter(|i| nodes[cells[*i].node].score <= sc),
                };
                if let Some(i) = slot {
                    let old = cells[i].node;
                    let high = nodes[front.first().map_or(0, |f| cells[*f].node)].score;
                    if cells[i].key != key {
                        index.remove(&cells[i].key);
                        cells[i] = Cell { key, node: 0, visits: 0 };
                        front.retain(|f| *f != i);
                    }
                    index.insert(key, i);
                    cells[i].node = cur;
                    nodes[cur].uses += 1;
                    nodes[old].drop_use();
                    if sc > high || front.is_empty() {
                        front.clear();
                    }
                    if (sc >= high || front.is_empty()) && !front.contains(&i) {
                        front.push(i);
                    }
                }
                nodes[cur].drop_use();
            }
            if nodes.len() > 2_000_000 {
                return;
            }
        }
    };
    std::thread::scope(|s| {
        for id in 0..effort.threads {
            let work = &work;
            s.spawn(move || work(id));
        }
    });
    let near = toward.map(|_| high.into_inner().unwrap());
    Search { trace: best.into_inner().unwrap(), ticks: total.into_inner(), broken: bad.into_inner().unwrap(), near }
}

/// 무작위 입력으로 모든 검사를 실제로 돌려 본다.
pub fn fuzz(p: &Program, c: &Code, runs: u64, ticks: u32, seen: &mut [bool]) -> (Vec<Found>, u64) {
    let (keys, mouse) = used_inputs(p);
    let next = AtomicU64::new(0);
    let total = AtomicU64::new(0);
    let found: Mutex<Vec<Found>> = Mutex::new(vec![]);
    let all_seen = Mutex::new(seen);
    let n = std::thread::available_parallelism().map_or(4, |n| n.get());
    std::thread::scope(|s| {
        for _ in 0..n {
            s.spawn(|| loop {
                let id = next.fetch_add(1, Ordering::Relaxed);
                if id >= runs {
                    return;
                }
                let mut bot = Bot { rng: Rng(id * 104_729 + 5), keys: &keys, mouse, w: p.w, h: p.h };
                let mut vm = Vm::new(c, id as i64 + 1, true);
                // 저장 파일에는 무엇이든 들어 있을 수 있다. 셋 중 한 판은 처음 켠 것으로 한다
                let saves = if id.is_multiple_of(3) { vec![] } else { c.saves.iter().map(|s| (s.name.clone(), s.lo + bot.rng.below((s.hi - s.lo + 1) as u64) as i64)).collect() };
                vm.load(&saves);
                let mut t = Trace { seed: id as i64 + 1, saves, runs: vec![] };
                let mut r = vm.begin();
                while r.is_ok() && t.len() < ticks {
                    let (i, n) = bot.segment();
                    for _ in 0..n {
                        t.push(i, 1);
                        r = vm.tick(i);
                        if r.is_err() {
                            break;
                        }
                    }
                    if r.is_ok() {
                        r = vm.eval(c.draw).map(|_| ());
                    }
                }
                total.fetch_add(t.len() as u64, Ordering::Relaxed);
                all_seen.lock().unwrap().iter_mut().zip(&vm.seen).for_each(|(a, b)| *a |= b);
                if let Err(v) = r {
                    let mut f = found.lock().unwrap();
                    let same = |x: &Found| x.v.code == v.code && x.v.loc == v.loc && x.v.rule == v.rule;
                    match f.iter_mut().find(|x| same(x)) {
                        Some(x) if (x.trace.len(), x.trace.seed) > (t.len(), t.seed) => *x = Found { v, trace: t },
                        Some(_) => {}
                        None => f.push(Found { v, trace: t }),
                    }
                }
            });
        }
    });
    // 스레드가 끝난 순서와 상관없이 같은 결과를 낸다
    let mut found = found.into_inner().unwrap();
    found.sort_by(|a, b| (a.v.loc, &a.v.code, &a.v.rule).cmp(&(b.v.loc, &b.v.code, &b.v.rule)));
    (found, total.into_inner())
}

/// 두 위치가 같은 곳인가 (정적 의무와 실행 위반을 잇는다)
pub fn same_place(o: &crate::vc::Obl, v: &Violation) -> bool {
    match (&o.rule, &v.rule) {
        (Some(a), Some(b)) => a == b,
        (None, None) => o.code == v.code && (o.loc == v.loc || (o.loc.file, o.loc.line) == (v.loc.file, v.loc.line)),
        _ => false,
    }
}
