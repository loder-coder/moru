//! 지켜보기: 지나온 플레이에서 무슨 일이, 어느 줄 때문에 일어났는지 말해 준다.
//!
//! 아무것도 저장하지 않는다. 물을 때마다 지나온 입력을 다시 돌리며 VM 이 적는 것(vm::Seen)을 읽으므로
//! AI가 고칠 수 있는 기록이 없고, 게임 코드에 적을 것도 없고, 지켜보아도 플레이는 달라지지 않는다.
//!
//! 엔진이 아는 것과 이름 붙인 것을 섞지 않는다. 엔진이 아는 것은 "foes[2] 가 사라졌다" 까지이고,
//! "적을 잡았다" 는 프로젝트의 qa.json 이 붙인 이름이다. 검수(verify)는 이 파일의 어떤 것도 읽지 않는다.

use crate::code::{Code, Wrap, KEYS_NOW, PREV, STATE};
use crate::diag::Loc;
use crate::fence::Fence;
use crate::ir::{self, Blend, Draw, Kind, Program, St, K, S};
use crate::render::{Canvas, Style};
use crate::scene::Paint;
use crate::session::Session;
use crate::sim;
use crate::vm::{Input, Seen, Vm, What};
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::Path;

/// 한 번에 다시 돌리는 틱
pub const WINDOW: u32 = 100_000;

/// 일어난 일 하나. 이어지는 같은 일(걷기, 줄어드는 시계)은 하나로 묶는다
#[derive(Clone, Debug)]
struct Event {
    tick: u32,
    until: u32,
    times: u32,
    /// 첨자를 뺀 이름: hp, foes, foes.x, board, sound, key A
    of: String,
    /// hp, foes[2], foes[2].x, board[7]
    what: String,
    kind: &'static str,
    from: Value,
    to: Value,
    by: String,
    line: Option<u32>,
    lines: Vec<u32>,
    near: Vec<String>,
}

enum Place {
    State(usize),
    Cell(usize, usize),
    Field(usize, usize),
    /// 풀에 살아 있는 수처럼 다른 일을 따라가는 것
    Other,
}

struct Names<'a> {
    s: &'a Session,
    p: &'a Program,
    c: &'a Code,
}

impl<'a> Names<'a> {
    fn new(s: &'a Session) -> Names<'a> {
        Names { s, p: &s.pr.p, c: &s.c }
    }

    fn place(&self, at: u32) -> Place {
        let mut i = (at - STATE) as usize;
        if i < self.p.states.len() {
            return Place::State(i);
        }
        i -= self.p.states.len();
        for (n, a) in self.p.arrays.iter().enumerate().filter(|a| !a.1.konst) {
            if i < a.init.len() {
                return Place::Cell(n, i);
            }
            i -= a.init.len();
        }
        let field = |(q, _): (usize, u32)| ((at - self.c.pools[q].base) % self.c.pools[q].stride).checked_sub(1).map(|f| Place::Field(q, f as usize));
        self.entity(at).and_then(field).unwrap_or(Place::Other)
    }
    /// 이 자리가 들어 있는 풀의 원소
    fn entity(&self, at: u32) -> Option<(usize, u32)> {
        let q = self.c.pools.iter().position(|l| (l.base..l.base + l.cap * l.stride).contains(&at))?;
        Some((q, (at - self.c.pools[q].base) / self.c.pools[q].stride))
    }
    fn entity_name(&self, at: u32) -> String {
        self.entity(at).map_or(String::new(), |(q, id)| format!("{}[{id}]", self.p.pools[q].name))
    }
    fn fields(&self, q: usize, v: &[i64]) -> Value {
        self.p.pools[q].fields.iter().zip(v).filter(|(f, _)| ir::shown(&f.0)).map(|(f, v)| (f.0.clone(), self.p.show(f.1.kind, *v))).collect::<Map<_, _>>().into()
    }
    fn alive(&self, mem: &[i64], q: usize) -> Vec<u32> {
        let l = &self.c.pools[q];
        (0..l.cap).filter(|i| mem[(l.base + i * l.stride) as usize] != 0).collect()
    }
    /// `src/game.moru:73`
    /// 이 그리기가 애니메이션을 가진 state 를 그린 것이면 그 번호
    fn figure(&self, all: &[(Loc, usize)], x: &Stroke) -> Option<usize> {
        let loc = self.c.lines[x.line? as usize].loc;
        all.iter().find(|f| f.0 == loc).map(|f| f.1)
    }
    fn at(&self, line: Option<u32>) -> String {
        line.map_or(String::new(), |l| self.row(self.c.lines[l as usize].loc))
    }
    fn row(&self, l: Loc) -> String {
        self.s.pr.src.at(l).rsplit_once(':').map_or(String::new(), |x| x.0.into())
    }
    fn source(&self, l: Loc) -> String {
        let t = self.s.pr.src.texts.get(l.file as usize).and_then(|t| t.lines().nth((l.line as usize).max(1) - 1)).unwrap_or("").trim();
        if t.chars().count() > 120 {
            t.chars().take(120).chain(['…']).collect()
        } else {
            t.into()
        }
    }
    /// 그 문장에 이르게 한 조건의 줄들. 가까운 것부터. 거짓이라서 이른 것에는 `아님` 이 붙는다.
    /// 줄의 내용은 `book` 에 한 번만 적는다
    fn because(&self, e: &Event, book: &mut Map<String, Value>) -> Vec<String> {
        let head = self.c.system_names.iter().find(|s| s.0 == e.by).map(|s| s.1.line);
        let mut out: Vec<(String, Loc)> = vec![];
        for l in &e.lines {
            let mut up = self.c.lines[*l as usize].up;
            while let Some(i) = up {
                let l = &self.c.lines[i as usize];
                let s = if l.kind == Wrap::Else { format!("{} 아님", self.row(l.loc)) } else { self.row(l.loc) };
                if matches!(l.kind, Wrap::When | Wrap::Else) && !out.iter().any(|x| x.0 == s) {
                    out.push((s, l.loc));
                }
                up = l.up;
            }
        }
        // system 의 when 은 by 로 알 수 있으므로 다른 까닭이 있으면 뺀다
        if out.len() > 1 && out.last().is_some_and(|x| Some(x.1.line) == head) {
            out.pop();
        }
        out.truncate(4);
        for x in out.iter().map(|x| x.1).chain(e.line.map(|l| self.c.lines[l as usize].loc)) {
            book.entry(self.row(x)).or_insert_with(|| self.source(x).into());
        }
        out.into_iter().map(|x| x.0).collect()
    }

    /// 한 틱에 일어난 일들. 순서대로
    fn facts(&self, t: u32, vm: &Vm, seen: &[Seen]) -> Vec<Event> {
        let mut out: Vec<Event> = vec![];
        let mut unit = "start";
        let plain = |of: String, what: String, kind: &'static str| Event {
            tick: t,
            until: t,
            times: 1,
            of,
            what,
            kind,
            from: Value::Null,
            to: Value::Null,
            by: String::new(),
            line: None,
            lines: vec![],
            near: vec![],
        };
        let new = vm.mem[KEYS_NOW] & !vm.mem[PREV];
        for k in (0..ir::KEYS.len()).filter(|k| new >> k & 1 == 1) {
            out.push(plain(format!("key {}", ir::KEYS[k]), format!("key {}", ir::KEYS[k]), "press"));
        }
        for s in seen {
            let line = s.lines.first().copied();
            let mut e = match &s.what {
                What::Unit(n) => {
                    unit = &self.c.system_names[*n as usize].0;
                    continue;
                }
                What::Draw(..) | What::Clear(_) => continue,
                What::Sound(i, at) => {
                    let n = format!("sound {}", self.c.sounds[*i as usize].name);
                    Event { to: at.map_or(Value::Null, |at| json!({ "pan": at })), ..plain(n.clone(), n, "play") }
                }
                What::Music(m) => {
                    let n = m.map_or("off".to_string(), |i| self.c.musics[i as usize].name.clone());
                    plain(format!("music {n}"), format!("music {n}"), "play")
                }
                What::Full(q) => plain(self.p.pools[*q as usize].name.clone(), self.p.pools[*q as usize].name.clone(), "full"),
                What::Spawn(at) => Event { to: json!({}), ..plain(self.p.pools[self.entity(*at).unwrap().0].name.clone(), self.entity_name(*at), "spawn") },
                What::Kill(at, last) => {
                    let q = self.entity(*at).unwrap().0;
                    Event { from: self.fields(q, last), ..plain(self.p.pools[q].name.clone(), self.entity_name(*at), "kill") }
                }
                What::Set(at, a, b) => {
                    let (of, what, ty) = match self.place(*at) {
                        Place::Other => continue,
                        Place::State(i) if self.p.states[i].name.starts_with("mixer.") => {
                            let n = format!("volume {}", &self.p.states[i].name[6..]);
                            (n.clone(), n, self.p.states[i].ty)
                        }
                        Place::State(i) if ir::made(&self.p.states[i].name) => continue,
                        Place::State(i) => (self.p.states[i].name.clone(), self.p.states[i].name.clone(), self.p.states[i].ty),
                        Place::Cell(n, i) => (self.p.arrays[n].name.clone(), format!("{}[{i}]", self.p.arrays[n].name), self.p.arrays[n].ty),
                        Place::Field(q, f) => {
                            let (name, ty) = &self.p.pools[q].fields[f];
                            if ir::made(name) {
                                continue;
                            }
                            // 태어나면서 받은 값은 태어난 일에 넣는다
                            if let Some(born) = out.last_mut().filter(|e| e.kind == "spawn" && e.line == line && e.what == self.entity_name(*at)) {
                                born.to[name] = self.p.show(ty.kind, *b);
                                continue;
                            }
                            (format!("{}.{name}", self.p.pools[q].name), format!("{}.{name}", self.entity_name(*at)), *ty)
                        }
                    };
                    let kind = if ty.kind != Kind::Int {
                        "change"
                    } else if b > a {
                        "up"
                    } else {
                        "down"
                    };
                    Event { from: self.p.show(ty.kind, *a), to: self.p.show(ty.kind, *b), ..plain(of, what, kind) }
                }
            };
            let mut near: Vec<String> = s.near.iter().map(|a| self.entity_name(*a)).filter(|n| !n.is_empty() && !e.what.starts_with(n.as_str())).collect();
            near.dedup();
            (e.by, e.line, e.lines, e.near) = (unit.into(), line, s.lines.clone(), near);
            out.push(e);
        }
        for (g, _) in self.p.goals.iter().zip(self.s.goals()).filter(|g| *g.1 == Some(t)) {
            out.push(plain(format!("goal {}", g.name), format!("goal {}", g.name), "goal"));
        }
        out
    }

    fn json(&self, e: &Event, book: &mut Map<String, Value>) -> Value {
        let mut o = Map::new();
        o.insert("tick".into(), if e.times > 1 { json!([e.tick, e.until]) } else { e.tick.into() });
        o.insert("what".into(), e.what.clone().into());
        o.insert("kind".into(), e.kind.into());
        if e.times > 1 {
            o.insert("times".into(), e.times.into());
        }
        for (k, v) in [("from", &e.from), ("to", &e.to)] {
            if !v.is_null() {
                o.insert(k.into(), v.clone());
            }
        }
        if e.line.is_some() {
            o.insert("by".into(), e.by.clone().into());
            o.insert("at".into(), self.at(e.line).into());
        }
        for (k, v) in [("because", self.because(e, book)), ("near", e.near.clone())] {
            if !v.is_empty() {
                o.insert(k.into(), v.into());
            }
        }
        o.into()
    }

    /// 이름으로 고를 수 있는 것들
    fn known(&self) -> Vec<String> {
        let mut v: Vec<String> = self.p.states.iter().map(|s| s.name.clone()).filter(|n| !ir::made(n)).collect();
        v.extend(self.p.arrays.iter().filter(|a| !a.konst).map(|a| a.name.clone()));
        for q in &self.p.pools {
            v.push(q.name.clone());
            v.extend(q.fields.iter().filter(|f| !ir::made(&f.0)).map(|f| format!("{}.{}", q.name, f.0)));
        }
        v
    }
}

/// 구간: (from, to]. 빼면 지금까지의 마지막 `most` 틱
fn window(s: &Session, from: Option<u32>, to: Option<u32>, most: u32) -> Result<(u32, u32), String> {
    let to = to.unwrap_or(s.tick());
    if to > s.tick() {
        return Err(format!("지금은 {}틱이다. 그 뒤를 보려면 game_goto 나 game_step 으로 먼저 간다", s.tick()));
    }
    let from = from.unwrap_or(to.saturating_sub(most));
    if from >= to && !(from == 0 && to == 0) {
        return Err(format!("from({from}) 은 to({to}) 보다 앞이어야 함"));
    }
    if to - from > WINDOW {
        return Err(format!("한 번에 {WINDOW}틱까지. from 과 to 로 나누어 본다"));
    }
    Ok((from, to))
}

/// 이어지는 같은 일을 묶는다
fn merge(all: &mut Vec<Event>, last: &mut HashMap<String, usize>, e: Event) {
    if let Some(i) = last.get(&e.what).copied() {
        let o = &mut all[i];
        if o.kind == e.kind && matches!(e.kind, "up" | "down") && o.line == e.line && e.tick - o.until <= 1 {
            (o.until, o.to) = (e.tick, e.to);
            o.times += 1;
            return;
        }
    }
    last.insert(e.what.clone(), all.len());
    all.push(e);
}

/// 구간에서 일어난 일들. `only` 는 이름들(hp, foes, foes.x, foes[2], "sound hit", "key A")
pub fn events(s: &Session, from: Option<u32>, to: Option<u32>, only: &[String], limit: usize) -> Result<Value, String> {
    /// 이보다 자주 바뀐 값은 수만 알려 준다. 이름을 대고 물으면 모두 보인다
    const NOISY: usize = 8;
    let n = Names::new(s);
    let (from, to) = window(s, from, to, 600)?;
    let known = n.known();
    for o in only {
        let base = o.split('[').next().unwrap();
        let field = o.split_once("].").map_or(base.to_string(), |x| format!("{base}.{}", x.1));
        if !known.contains(&field) && !["key ", "sound ", "music ", "volume ", "goal "].iter().any(|k| o.starts_with(k)) {
            return Err(format!("`{o}`: 그런 이름이 없음 (있는 것: {}, 그리고 \"key A\", \"sound 이름\", \"music 이름\", \"volume music\", \"goal 이름\")", known.join(" ")));
        }
    }
    let wanted = |e: &Event| only.is_empty() || only.iter().any(|o| e.of == *o || e.what == *o || e.what.strip_prefix(o.as_str()).is_some_and(|r| r.starts_with(['.', '['])));
    let (mut all, mut last) = (vec![], HashMap::new());
    s.retell(from, to, &mut |t, vm| {
        let seen = vm.watch.take().unwrap_or_default();
        n.facts(t, vm, &seen).into_iter().filter(wanted).for_each(|e| merge(&mut all, &mut last, e));
    });
    let mut count: BTreeMap<String, usize> = BTreeMap::new();
    all.iter().filter(|e| matches!(e.kind, "up" | "down" | "change")).for_each(|e| *count.entry(e.of.clone()).or_default() += 1);
    count.retain(|_, n| only.is_empty() && *n > NOISY);
    all.retain(|e| !matches!(e.kind, "up" | "down" | "change") || !count.contains_key(&e.of));
    let mut book = Map::new();
    let mut o = json!({ "from": from, "to": to, "events": all.iter().take(limit).map(|e| n.json(e, &mut book)).collect::<Vec<_>>() });
    o["lines"] = book.into();
    if all.len() > limit {
        o["more"] = (all.len() - limit).into();
        o["next_from"] = (all[limit].tick - 1).into();
    }
    if !count.is_empty() {
        o["often"] = json!({ "note": "너무 자주 바뀌어 뺀 것과 그 수. only 에 이름을 대면 보인다", "changes": count });
    }
    if let Some(v) = s.violation().filter(|_| to == s.tick()) {
        o["violation"] = v;
    }
    Ok(o)
}

// ── 이름 붙이기 (qa.json) ──

/// 일의 꼴: `hp down`, `mode -> Over`, `foes kill`, `foes.hp down`, `sound hit`, `press A`, `goal can_win`
#[derive(Clone, Debug)]
struct Pattern {
    of: String,
    kind: Option<&'static str>,
    to: Option<Value>,
}

impl Pattern {
    fn parse(n: &Names, s: &str) -> Result<Pattern, String> {
        let no = |why: String| Err(format!("`{s}`: {why}. 꼴: `hp down`, `score up`, `mode -> Over`, `foes kill`, `foes spawn`, `foes.hp down`, `sound hit`, `press A`, `goal 이름`"));
        let p = n.p;
        if let Some((name, v)) = s.split_once("->") {
            let (name, v) = (name.trim(), v.trim().rsplit('.').next().unwrap());
            let Some(d) = p.states.iter().find(|d| d.name == name) else { return no(format!("`{name}` 은(는) state 가 아님")) };
            let to = match d.ty.kind {
                Kind::Enum(e) => p.enums[e].variants.iter().find(|x| *x == v).map(|x| x.clone().into()),
                Kind::Bool => v.parse::<bool>().ok().map(Value::from),
                _ => v.parse::<i64>().ok().filter(|x| (d.ty.lo..=d.ty.hi).contains(x)).map(Value::from),
            };
            return match to {
                Some(to) => Ok(Pattern { of: name.into(), kind: None, to: Some(to) }),
                None => no(format!("`{name}` 에 `{v}` 은(는) 없는 값")),
            };
        }
        let w: Vec<&str> = s.split_whitespace().collect();
        let [a, b] = w[..] else { return no("낱말 둘이어야 함".into()) };
        let has = |ok: bool, of: String, kind| if ok { Ok(Pattern { of, kind: Some(kind), to: None }) } else { no(format!("`{of}` 이(가) 없음")) };
        match (a, b) {
            ("press", k) => has(ir::KEYS.contains(&k), format!("key {k}"), "press"),
            ("sound", x) => has(p.sounds.iter().any(|s| s.name == x), format!("sound {x}"), "play"),
            ("goal", x) => has(p.goals.iter().any(|g| g.name == x), format!("goal {x}"), "goal"),
            (q, "spawn" | "kill" | "full") => has(p.pools.iter().any(|x| x.name == q), q.into(), ["spawn", "kill", "full"].into_iter().find(|k| *k == b).unwrap()),
            (x, "up" | "down") => has(n.known().iter().any(|k| k == x) && !p.pools.iter().any(|q| q.name == x), x.into(), if b == "up" { "up" } else { "down" }),
            _ => no("모르는 꼴".into()),
        }
    }
    fn fits(&self, e: &Event) -> bool {
        e.of == self.of && self.kind.is_none_or(|k| k == e.kind) && self.to.as_ref().is_none_or(|t| *t == e.to)
    }
}

/// 프로젝트가 붙인 이름과 기대. 장르마다 다른 것은 모두 여기에 있고 엔진에는 없다
#[derive(Default)]
pub struct Qa {
    names: Vec<(String, String)>,
    /// (먼저 일어난 일, 따라야 하는 일, 몇 틱 안에)
    pairs: Vec<(String, String, u32)>,
}

impl Qa {
    /// 프로젝트의 qa.json. 없으면 비었다
    pub fn read(dir: &Path) -> Result<Qa, String> {
        if std::fs::symlink_metadata(dir.join("qa.json")).is_err() {
            return Ok(Qa::default());
        }
        let v: Value = serde_json::from_str(&Fence::new(dir)?.text("qa.json", 1 << 20)?).map_err(|e| format!("qa.json 을 읽을 수 없음: {e}"))?;
        Qa::of(&v).map_err(|e| format!("qa.json: {e}"))
    }
    fn of(v: &Value) -> Result<Qa, String> {
        const SHAPE: &str = "꼴: {\"names\": {\"맞음\": \"hp down\"}, \"pairs\": [{\"after\": \"hp down\", \"expect\": \"sound hurt\", \"within\": 1}]}";
        let o = v.as_object().filter(|o| o.keys().all(|k| k == "names" || k == "pairs")).ok_or(SHAPE)?;
        let text = |v: &Value| v.as_str().map(String::from).ok_or(SHAPE);
        let mut q = Qa::default();
        for (k, v) in o.get("names").map_or(Ok(&Map::new()), |n| n.as_object().ok_or(SHAPE))? {
            q.names.push((k.clone(), text(v)?));
        }
        for p in o.get("pairs").map_or(Ok(&vec![]), |n| n.as_array().ok_or(SHAPE))? {
            q.pairs.push((text(&p["after"])?, text(&p["expect"])?, p["within"].as_u64().filter(|n| *n <= 36_000).ok_or(SHAPE)? as u32));
        }
        Ok(q)
    }
    /// `이름: 꼴` 로 준 것을 보탠다
    pub fn add(&mut self, more: &[String]) -> Result<(), String> {
        for m in more {
            let (k, v) = m.split_once(':').ok_or(format!("`{m}`: `이름: 꼴` 이어야 함 (맞음: hp down)"))?;
            self.names.push((k.trim().into(), v.trim().into()));
        }
        Ok(())
    }
}

// ── 지표 ──

/// 화면을 그리며 적은 것 하나
struct Stroke {
    line: Option<u32>,
    near: Vec<u32>,
    paint: Paint,
    /// 화면 안에 칠한 점과, 다 그린 뒤에도 보이는 점
    wrote: u32,
    visible: u32,
    /// 보이는 점들의 네모: x, y, 폭, 높이
    area: Option<[i64; 4]>,
}

/// 지금 화면을 그리며 부른 그리기들. 아래에 칠한 것부터
fn drawn(vm: &mut Vm) -> Vec<Stroke> {
    let before = vm.watch.replace(vec![]);
    let _ = vm.draw(&mut Canvas::blind(vm.c.w, vm.c.h));
    let seen = std::mem::replace(&mut vm.watch, before).unwrap();
    let stroke = |s: Seen| if let What::Draw(p) = s.what { Some(Stroke { line: s.lines.first().copied(), near: s.near, paint: *p, wrote: 0, visible: 0, area: None }) } else { None };
    seen.into_iter().filter_map(stroke).collect()
}

/// 지금 화면을 이루는 그리기들과, 저마다 화면에 남긴 것
fn strokes(vm: &mut Vm) -> Vec<Stroke> {
    let mut out = drawn(vm);
    // 위의 것부터 거꾸로 칠하면, 새로 칠한 점이 곧 보이는 점이다. 비치는 것은 아래를 덮지 않는다
    let mut cv = Canvas::traced(vm.c.w, vm.c.h);
    for (i, s) in out.iter_mut().enumerate().rev() {
        let p = &s.paint;
        let m = cv.mark(i as u32 + 1, p.draw, &p.args, &p.text, &p.style, &vm.c.sprites);
        (s.wrote, s.visible) = (m.wrote, m.visible);
        s.area = m.area.map(|a| [a[0], a[1], a[2] - a[0] + 1, a[3] - a[1] + 1]);
    }
    out
}

/// 화면이 통째로 그림 하나인가 (또는 아무것도 없는가)
fn blank(c: &Code, all: &[Stroke]) -> bool {
    let mut seen = all.iter().filter(|s| s.visible > 0);
    match (seen.next(), seen.next()) {
        (None, _) => true,
        (Some(s), None) => s.visible as i64 == c.w * c.h,
        _ => false,
    }
}

fn screen(vm: &mut Vm) -> Vec<u32> {
    let mut cv = Canvas::new(vm.c.w, vm.c.h);
    let _ = vm.draw(&mut cv);
    cv.px
}

/// 애니메이션을 가진 state 를 그리는 문장들: (문장의 자리, state 번호)
fn figures(p: &Program) -> Vec<(Loc, usize)> {
    fn walk(p: &Program, v: &[St], out: &mut Vec<(Loc, usize)>) {
        for s in v {
            match &s.k {
                S::Draw(Draw::Pick, es, _) => {
                    let mut of = None;
                    // 마지막 값이 그림의 번호이고, 거기에 무엇의 재생인지가 있다
                    es[es.len() - 1].walk(&mut |e| {
                        if let K::State(i) = e.k {
                            of = of.or(p.anim(p.states[i].ty.kind).map(|_| i));
                        }
                    });
                    out.extend(of.map(|i| (s.loc, i)));
                }
                S::If(_, a, b) => [a, b].iter().for_each(|v| walk(p, v, out)),
                S::Match(_, v) => v.iter().for_each(|v| walk(p, &v.1, out)),
                S::ForPool { body, .. } | S::ForRange { body, .. } | S::Scope(_, _, body) => walk(p, body, out),
                _ => {}
            }
        }
    }
    let mut out = vec![];
    walk(p, &p.draw.stmts, &mut out);
    out
}

#[derive(Default)]
struct Unseen {
    frames: u32,
    /// 까닭마다 본 수와 가장 오래 이어진 것 (원소, 시작 틱, 마지막 틱).
    /// 흔한 까닭이 드문 까닭을 가리지 않게 따로 둔다
    why: [(u32, (u32, u32, u32)); 3],
    /// 지금 이어지고 있는 것 (시작 틱, 까닭)
    now: HashMap<u32, (u32, usize)>,
}

const WHY: [&str; 3] = ["outside", "covered", "not_drawn"];

impl Unseen {
    /// t 틱의 화면에서 id 를 보았다. sum: 그것이 칠한 점과 그 가운데 보이는 점. 그리지 않았으면 None
    fn note(&mut self, t: u32, id: u32, sum: Option<&(u32, u32)>) {
        self.frames += 1;
        let why = match sum {
            Some((_, seen)) if *seen > 0 => {
                self.now.remove(&id);
                return;
            }
            Some((0, _)) => 0,
            Some(_) => 1,
            None => 2,
        };
        let x = self.now.entry(id).or_insert((t, why));
        if x.1 != why {
            *x = (t, why);
        }
        let (times, most) = &mut self.why[why];
        *times += 1;
        if *times == 1 || t - x.0 > most.2 - most.1 {
            *most = (id, x.0, t);
        }
    }
    /// name: 자리 번호로 부르는 이름
    fn json(&self, name: &dyn Fn(u32) -> String) -> Option<Value> {
        let one = |(k, (times, l)): (&&str, (u32, (u32, u32, u32)))| (k.to_string(), json!({ "times": times, "longest": name(l.0), "ticks": [l.1, l.2] }));
        let why: Map<String, Value> = WHY.iter().zip(self.why).filter(|x| x.1 .0 > 0).map(one).collect();
        (!why.is_empty()).then(|| json!({ "looked": self.frames, "unseen": why }))
    }
}

/// 누른 틱과, 상태와 화면이 달라지기까지
type Press = (u32, [Option<u32>; 2]);

/// 키 하나를 눌렀을 때와 누르지 않았을 때를 견준다: 상태와 화면이 처음 달라진 것은 몇 틱 뒤인가 (1이면 누른 그 틱)
fn answer(s: &Session, before: &(Vec<i64>, Option<u16>), t: u32, key: usize) -> [Option<u32>; 2] {
    const LONG: usize = 30;
    let inputs = &s.inputs()[t as usize - 1..];
    let mut a = Vm::new(&s.c, 0, true);
    a.mem.clone_from(&before.0);
    a.music = before.1;
    let mut b = Vm::new(&s.c, 0, true);
    b.mem.clone_from(&before.0);
    b.music = before.1;
    let mut held = true;
    let mut out = [None, None];
    for (n, i) in inputs.iter().take(LONG).enumerate() {
        held &= i.keys >> key & 1 == 1;
        let without = Input { keys: if held { i.keys & !(1 << key) } else { i.keys }, ..*i };
        if a.tick(*i).is_err() || b.tick(without).is_err() {
            break;
        }
        let n = Some(n as u32 + 1);
        if out[0].is_none() && (a.mem[STATE as usize..] != b.mem[STATE as usize..] || a.sounds != b.sounds || a.pans != b.pans || a.music != b.music) {
            out[0] = n;
        }
        if out[0].is_some() && screen(&mut a) != screen(&mut b) {
            out[1] = n;
            break;
        }
    }
    out
}

/// 구간의 지표. `engine` 은 어느 게임에나 있는 사실, `named` 는 qa.json 이 이름 붙인 것
pub fn metrics(s: &Session, from: Option<u32>, to: Option<u32>, qa: &Qa) -> Result<Value, String> {
    /// 이만큼의 장면을 골라 화면을 본다. 키마다 이만큼의 누름을 견준다
    const FRAMES: u32 = 600;
    const PRESSES: usize = 20;
    let n = Names::new(s);
    let p = n.p;
    let (from, to) = window(s, from, to, WINDOW)?;
    let names: Vec<(String, Pattern)> = qa.names.iter().map(|(k, v)| Ok((k.clone(), Pattern::parse(&n, v)?))).collect::<Result<_, String>>()?;
    let pairs: Vec<(Pattern, Pattern, u32)> = qa.pairs.iter().map(|(a, b, w)| Ok((Pattern::parse(&n, a)?, Pattern::parse(&n, b)?, *w))).collect::<Result<_, String>>()?;

    let mut time_in: Vec<BTreeMap<i64, u32>> = vec![BTreeMap::new(); p.states.len()];
    let mut sounds: BTreeMap<String, u32> = BTreeMap::new();
    let mut hit: Vec<(u32, Vec<u32>)> = vec![(0, vec![]); names.len()];
    let mut pair: Vec<(Vec<u32>, Vec<u32>)> = vec![Default::default(); pairs.len()];
    let mut presses: BTreeMap<usize, (u32, Vec<Press>)> = BTreeMap::new();
    let mut toward: Vec<Option<[i64; 4]>> = vec![None; p.goals.len()]; // 처음, 가장 높은, 그 틱, 지금
    let mut unseen: Vec<Unseen> = p.pools.iter().map(|_| Unseen::default()).collect();
    let mut drawn: BTreeSet<usize> = BTreeSet::new();
    // 애니메이션을 가진 state (주인공 같은 것) 도 풀의 원소처럼 본다
    let figures = figures(p);
    let mut held: BTreeMap<usize, (Unseen, bool)> = figures.iter().map(|x| (x.1, Default::default())).collect();
    let mut quiet: BTreeMap<String, (u32, Vec<u32>)> = BTreeMap::new();
    let (mut empty, mut looked, mut still, mut last_change) = (vec![], 0u32, (0u32, 0u32), from);
    let every = (to - from).div_ceil(FRAMES).max(1);

    let start = s.then(from);
    // 처음, 끝, 가장 작은, 가장 큰, 는 횟수, 준 횟수
    let mut states: Vec<[i64; 6]> = start.mem[STATE as usize..].iter().take(p.states.len()).map(|v| [*v, *v, *v, *v, 0, 0]).collect();
    // 처음, 태어남, 사라짐, 자리 없음, 가장 많이
    let mut pools: Vec<[u32; 5]> = (0..p.pools.len()).map(|q| n.alive(&start.mem, q).len() as u32).map(|k| [k, 0, 0, 0, k]).collect();
    let mut before = (start.mem.clone(), start.music);
    // 소리를 내지 않고 자리만 셈한다: 몇이 겹치고 몇이 잘렸는가
    let mut mixer = crate::sound::Mixer::plan(&p.sounds);
    let samples = |t: u32| t as i64 * crate::sound::RATE / n.c.fps;

    s.retell(from, to, &mut |t, vm| {
        mixer.tick(&vm.sounds, None, [100; 3]);
        mixer.skip((samples(t) - samples(t - 1)) as usize);
        let seen = vm.watch.take().unwrap_or_default();
        let facts = n.facts(t, vm, &seen);
        for e in &facts {
            match e.kind {
                "spawn" | "kill" | "full" => {
                    let q = p.pools.iter().position(|q| q.name == e.of).unwrap();
                    pools[q][match e.kind {
                        "spawn" => 1,
                        "kill" => 2,
                        _ => 3,
                    }] += 1;
                }
                "play" if e.of.starts_with("sound ") => *sounds.entry(e.of[6..].into()).or_default() += 1,
                _ => {}
            }
            for ((_, w), h) in names.iter().zip(&mut hit).filter(|x| x.0 .1.fits(e)) {
                let _ = w;
                h.0 += 1;
                if h.1.len() < 20 {
                    h.1.push(t);
                }
            }
            for ((a, b, _), h) in pairs.iter().zip(&mut pair) {
                if a.fits(e) {
                    h.0.push(t);
                }
                if b.fits(e) {
                    h.1.push(t);
                }
            }
            if e.kind == "press" {
                let k = ir::KEYS.iter().position(|k| *k == &e.of[4..]).unwrap();
                let x = presses.entry(k).or_default();
                x.0 += 1;
                if x.1.len() < PRESSES {
                    x.1.push((t, answer(s, &before, t, k)));
                }
            }
        }
        if facts.iter().any(|e| !matches!(e.kind, "press" | "goal")) {
            if t - 1 - last_change > still.0 {
                still = (t - 1 - last_change, last_change);
            }
            last_change = t;
        }
        for (i, x) in states.iter_mut().enumerate() {
            let v = vm.mem[STATE as usize + i];
            (x[4], x[5]) = (x[4] + (v > x[1]) as i64, x[5] + (v < x[1]) as i64);
            (x[1], x[2], x[3]) = (v, x[2].min(v), x[3].max(v));
            if matches!(p.states[i].ty.kind, Kind::Enum(_)) {
                *time_in[i].entry(v).or_default() += 1;
            }
        }
        for (q, x) in pools.iter_mut().enumerate() {
            x[4] = x[4].max(n.alive(&vm.mem, q).len() as u32);
        }
        for (g, x) in n.c.goals.iter().zip(&mut toward) {
            if let Some(v) = g.1.and_then(|f| vm.eval(f).ok()) {
                let x = x.get_or_insert([v, v, t as i64, v]);
                x[3] = v;
                if v > x[1] {
                    (x[1], x[2]) = (v, t as i64);
                }
            }
        }
        // 화면이 바뀌어야 할 것 같은 순간: enum 이 바뀐 틱
        for e in facts.iter().filter(|e| p.states.iter().any(|d| d.name == e.what && matches!(d.ty.kind, Kind::Enum(_)) && p.anim(d.ty.kind).is_none())) {
            let x = quiet.entry(e.what.clone()).or_default();
            x.0 += 1;
            if x.0 <= 300 {
                let mut old = Vm::new(n.c, 0, true);
                old.mem.clone_from(&before.0);
                if screen(&mut old) == screen(vm) {
                    x.1.push(t);
                }
            }
        }
        if (t - from).is_multiple_of(every) || t == to {
            looked += 1;
            let all = strokes(vm);
            if blank(n.c, &all) {
                empty.push(t);
            }
            let mut of: HashMap<u32, (u32, u32)> = HashMap::new();
            let mut sum: HashMap<usize, (u32, u32)> = HashMap::new();
            for x in &all {
                if let Some(i) = n.figure(&figures, x) {
                    let o = sum.entry(i).or_default();
                    *o = (o.0 + x.wrote, o.1 + x.visible);
                }
                if let Some(e) = x.near.first() {
                    drawn.insert(n.entity(*e).unwrap().0);
                    let o = of.entry(*e).or_default();
                    *o = (o.0 + x.wrote, o.1 + x.visible);
                }
            }
            for (q, u) in unseen.iter_mut().enumerate() {
                let l = &n.c.pools[q];
                let alive = n.alive(&vm.mem, q);
                u.now.retain(|id, _| alive.contains(id));
                for id in alive {
                    u.note(t, id, of.get(&(l.base + id * l.stride)));
                }
            }
            for (i, (u, once)) in &mut held {
                *once |= sum.contains_key(i);
                u.note(t, 0, sum.get(i));
            }
        }
        before.0.clone_from(&vm.mem);
        before.1 = vm.music;
    });
    if to - last_change > still.0 {
        still = (to - last_change, last_change);
    }

    let mut st = Map::new();
    let mut same = vec![];
    for (i, d) in p.states.iter().enumerate().filter(|d| !ir::made(&d.1.name)) {
        let x = &states[i];
        if x[4] + x[5] == 0 && !matches!(d.ty.kind, Kind::Enum(_)) {
            same.push(d.name.as_str());
            continue;
        }
        let show = |v: i64| p.show(d.ty.kind, v);
        st.insert(d.name.clone(), match d.ty.kind {
            Kind::Enum(_) => json!({ "from": show(x[0]), "to": show(x[1]), "changes": x[4] + x[5], "ticks_in": time_in[i].iter().map(|(v, n)| (show(*v).as_str().unwrap_or("?").to_string(), Value::from(*n))).collect::<Map<_, _>>() }),
            Kind::Int => json!({ "from": x[0], "to": x[1], "lowest": x[2], "highest": x[3], "ups": x[4], "downs": x[5] }),
            _ => json!({ "from": show(x[0]), "to": show(x[1]), "changes": x[4] + x[5] }),
        });
    }
    let goals: Map<String, Value> = p
        .goals
        .iter()
        .enumerate()
        .map(|(i, g)| {
            let mut o = json!({ "reached_at": s.goals()[i].filter(|t| *t <= to) });
            if let Some(x) = toward[i] {
                o["toward"] = json!({ "from": x[0], "best": x[1], "best_at": x[2], "now": x[3], "ticks_since_best": to as i64 - x[2] });
            }
            (g.name.clone(), o)
        })
        .collect();
    let keys: Map<String, Value> = presses
        .iter()
        .map(|(k, (times, v))| {
            let most = |i: usize| v.iter().filter_map(|x| x.1[i]).max();
            // 함께 누른 다른 키가 같은 일을 하고 있었을 수 있으므로 함께 적는다
            let odd = |x: &Press| {
                let keys = s.inputs()[x.0 as usize - 1].keys;
                let with: Vec<&str> = (0..ir::KEYS.len()).filter(|i| i != k && keys >> i & 1 == 1).map(|i| ir::KEYS[i]).collect();
                json!({ "at": x.0, "state_change": x.1[0], "screen_change": x.1[1], "held_with": with })
            };
            let slow: Vec<Value> = v.iter().filter(|x| x.1 != [Some(1), Some(1)]).take(6).map(odd).collect();
            let none = v.iter().filter(|x| x.1[0].is_none()).count();
            let mut o = json!({ "pressed": times, "slowest_state_change": most(0), "slowest_screen_change": most(1), "no_effect": none });
            if !slow.is_empty() {
                o["not_at_once"] = slow.into();
            }
            if v.len() < *times as usize {
                o["compared_first"] = v.len().into();
            }
            (ir::KEYS[*k].to_string(), o)
        })
        .collect();
    let pool = |(q, u): (usize, &Unseen)| Some((p.pools[q].name.clone(), u.json(&|id| format!("{}[{id}]", p.pools[q].name))?));
    let state = |(i, (u, _)): (&usize, &(Unseen, bool))| Some((p.states[*i].name.clone(), u.json(&|_| p.states[*i].name.clone())?));
    let hidden: Map<String, Value> = unseen.iter().enumerate().filter(|x| drawn.contains(&x.0)).filter_map(pool).chain(held.iter().filter(|x| x.1 .1).filter_map(state)).collect();
    let never: Vec<&str> = p.pools.iter().enumerate().filter(|(q, _)| !drawn.contains(q) && unseen[*q].frames > 0).map(|(_, q)| q.name.as_str()).collect();
    let mut look = json!({ "frames_looked": looked, "alive_but_unseen": hidden });
    if !never.is_empty() {
        look["pools_not_drawn_in_a_loop"] = never.into();
    }
    if !empty.is_empty() {
        look["one_color_frames"] = json!({ "count": empty.len(), "first": empty[0] });
    }
    look["changed_but_screen_same"] =
        quiet.into_iter().filter(|x| !x.1 .1.is_empty()).map(|(k, (all, v))| (k, json!({ "changes": all, "same": v.len(), "at": &v[..v.len().min(8)] }))).collect::<Map<_, _>>().into();
    let mut o = json!({
        "from": from, "to": to, "seconds": ((to - from) as f64 / n.c.fps as f64 * 10.0).round() / 10.0,
        "engine": {
            "goals": goals,
            "states": st,
            "pools": p.pools.iter().zip(&pools).map(|(q, x)| (q.name.clone(), json!({ "at_first": x[0], "spawned": x[1], "killed": x[2], "no_room": x[3], "most_alive": x[4] }))).collect::<Map<_, _>>(),
            "sounds": sounds,
            "keys": keys,
            "longest_without_change": { "ticks": still.0, "from": still.1 },
            "screen": look,
        },
    });
    if !same.is_empty() {
        o["engine"]["states_never_changed"] = same.into();
    }
    if mixer.tally.started > 0 {
        let t = mixer.tally;
        o["engine"]["mixing"] = json!({ "started": t.started, "most_at_once": t.most, "same_tick_merged": t.merged, "cut_short": t.cut, "had_no_room": t.refused, "room": crate::sound::VOICES });
    }
    if let Some(v) = s.violation().filter(|_| to == s.tick()) {
        o["engine"]["violation"] = v;
    }
    if !names.is_empty() || !pairs.is_empty() {
        let named: Map<String, Value> = qa.names.iter().zip(&hit).map(|((k, pat), (times, at))| (k.clone(), json!({ "is": pat, "times": times, "at": at }))).collect();
        let pairs: Vec<Value> = qa
            .pairs
            .iter()
            .zip(&pair)
            .map(|((a, b, w), (first, then))| {
                // 구간의 끝에 걸려 아직 알 수 없는 것은 세지 않는다
                let due: Vec<u32> = first.iter().copied().filter(|t| t + w <= to).collect();
                let missed: Vec<u32> = due.iter().copied().filter(|t| !then.iter().any(|x| (*t..=t + w).contains(x))).collect();
                json!({ "after": a, "expect": b, "within": w, "times": due.len(), "missed": missed.len(), "missed_at": &missed[..missed.len().min(10)] })
            })
            .collect();
        o["named"] = json!({ "note": "이름과 기대는 이 프로젝트의 qa.json 이나 부르는 쪽이 붙인 것이고, 센 것은 엔진이다", "names": named, "pairs": pairs });
    }
    let used: Vec<String> = sim::used_inputs(p).0.iter().map(|k| ir::KEYS[*k as usize].to_string()).collect();
    o["look_here"] = doubts(&o, &used).into();
    Ok(o)
}

/// 지표 가운데 사람이 놓치기 쉽고 멀쩡한 게임에서는 드문 것만 뽑는다. 결함이라는 뜻은 아니다
/// used: 게임이 읽는 키. 읽지 않는 키에 반응이 없는 것은 당연하다
fn doubts(v: &Value, used: &[String]) -> Vec<Value> {
    /// 이보다 짧게 그리지 않은 것은 깜빡임으로 본다
    const BLINK: u64 = 15;
    let each = |v: &Value| v.as_object().cloned().unwrap_or_default();
    let e = &v["engine"];
    let mut out = vec![];
    // 가려지는 것(기둥 뒤)과 state 를 그리지 않는 것(제목 화면)은 멀쩡한 게임에서도 흔하다
    for (_, x) in each(&e["screen"]["alive_but_unseen"]).into_iter().filter(|x| e["pools"].get(&x.0).is_some()) {
        let x = &x["unseen"]["not_drawn"];
        if x["ticks"][1].as_u64().zip(x["ticks"][0].as_u64()).is_some_and(|(b, a)| b - a >= BLINK) {
            out.push(json!({ "what": x["longest"], "ticks": x["ticks"], "why": "살아 있는데 화면에 그리지 않았다" }));
        }
    }
    let of = |k: &str| e["mixing"][k].as_u64().unwrap_or(0);
    if (of("cut_short") + of("had_no_room")) * 5 > of("started") {
        let why = format!(
            "효과음 {}번 가운데 {}번이 도중에 잘리고 {}번은 자리가 없어 울리지 못했다. 너무 자주 트는 소리를 줄이거나 짧게, 중요한 소리는 priority 를 높인다",
            of("started") + of("had_no_room"),
            of("cut_short"),
            of("had_no_room")
        );
        out.push(json!({ "what": "sounds", "why": why }));
    }
    for q in e["screen"]["pools_not_drawn_in_a_loop"].as_array().into_iter().flatten() {
        out.push(json!({ "what": q, "why": "살아 있는 동안 자기 반복문에서 한 번도 그려지지 않았다" }));
    }
    for (k, x) in each(&e["screen"]["changed_but_screen_same"]) {
        out.push(json!({ "what": k, "at": x["at"], "why": "바뀐 틱에 화면이 그대로였다" }));
    }
    for (k, x) in each(&e["keys"]).into_iter().filter(|x| used.contains(&x.0)) {
        let looked = x["compared_first"].as_u64().or(x["pressed"].as_u64());
        if looked.is_some() && x["no_effect"].as_u64() == looked {
            out.push(json!({ "what": format!("key {k}"), "pressed": x["pressed"], "why": "누를 때마다 아무 반응이 없었다" }));
        }
    }
    for x in v["named"]["pairs"].as_array().into_iter().flatten().filter(|x| x["missed"] != 0) {
        out.push(json!({ "what": x["after"], "at": x["missed_at"], "why": format!("뒤에 {} 이(가) 따르지 않았다", x["expect"].as_str().unwrap_or("?")) }));
    }
    out
}

// ── 들여다보기 ──

fn draw_name(c: &Code, s: &Stroke) -> String {
    if let Some((l, x, y)) = s.paint.tile {
        let pic = if let Draw::Image(i) = s.paint.draw { format!(" image {}", c.sprites[i].name) } else { String::new() };
        return format!("tile {}[{x}, {y}]{pic}", c.layers[l as usize].name);
    }
    match s.paint.draw {
        Draw::Background => "background".into(),
        Draw::Rect => "rect".into(),
        Draw::Frame => "frame".into(),
        Draw::Circle => "circle".into(),
        Draw::Line => "line".into(),
        Draw::Image(i) => format!("image {}", c.sprites[i].name),
        Draw::Text | Draw::Centered => format!("text \"{}\"", s.paint.text.chars().take(60).collect::<String>()),
        Draw::Tiles(_) | Draw::Pick => String::new(),
    }
}

/// 상자(x, y, 폭, 높이) 안을 칠한 그리기 모두, 위에서부터. 비치는 것의 아래도, 다 가려진 것도 적는다.
/// 같은 줄이 그린 같은 타일은 하나로 센다. `sprite` 는 그림을 그린 것이면 그 그림의 이름이다
pub fn region(s: &Session, [x, y, w, h]: [i64; 4]) -> Result<Vec<Value>, String> {
    const MOST: usize = 40;
    let n = Names::new(s);
    let r = [x.max(0), y.max(0), x.saturating_add(w).min(n.c.w), y.saturating_add(h).min(n.c.h)];
    if r[0] >= r[2] || r[1] >= r[3] {
        return Err(format!("화면(0..{} x 0..{}) 안의 상자가 아님", n.c.w - 1, n.c.h - 1));
    }
    let all = drawn(&mut s.wake());
    let mut cv = Canvas::traced(n.c.w, n.c.h);
    // 타일은 화면에 수천 개일 수 있으므로 글을 만들기 전에 층과 줄로 묶는다
    type Tile = Option<(u16, Option<u32>)>;
    let mut out: Vec<(Tile, Value)> = vec![];
    for (i, d) in all.iter().enumerate().rev() {
        // 상자 밖은 칠하지 않는다. 그래서 남긴 점의 수가 곧 상자 안의 수다
        let (p, c) = (&d.paint, d.paint.style.clip);
        let clip = [c[0].max(r[0]), c[1].max(r[1]), c[2].min(r[2]), c[3].min(r[3])];
        if clip[0] >= clip[2] || clip[1] >= clip[3] {
            continue;
        }
        let m = cv.mark(i as u32 + 1, p.draw, &p.args, &p.text, &Style { clip, ..p.style }, &n.c.sprites);
        if m.wrote == 0 {
            continue;
        }
        let key = p.tile.map(|t| (t.0, d.line));
        if let Some((_, o)) = out.iter_mut().find(|o| key.is_some() && o.0 == key) {
            for (k, v) in [("times", 1), ("pixels", m.wrote), ("visible", m.visible)] {
                o[k] = (o[k].as_u64().unwrap_or(1) + v as u64).into();
            }
            continue;
        }
        let name = match p.tile {
            Some((l, ..)) => format!("tile {}", n.c.layers[l as usize].name),
            None => draw_name(n.c, d),
        };
        let mut o = json!({ "draw": name, "at": n.at(d.line), "source": d.line.map(|l| n.source(n.c.lines[l as usize].loc)), "pixels": m.wrote, "visible": m.visible });
        if let Some(e) = d.near.first() {
            o["of"] = n.entity_name(*e).into();
        }
        if let Draw::Image(i) = p.draw {
            o["sprite"] = n.c.sprites[i].name.clone().into();
        }
        if (p.style.blend, p.style.alpha) != (Blend::Alpha, 255) {
            o["blend"] = json!({ "mode": format!("{:?}", p.style.blend), "strength": p.style.alpha as u32 * 100 / 255 });
        }
        out.push((key, o));
    }
    out.truncate(MOST);
    Ok(out.into_iter().map(|o| o.1).collect())
}

/// 지금 순간을 들여다본다. what: foes[2], foes, hp. at: 화면의 한 점. 둘 다 없으면 화면을 이루는 것들
pub fn inspect(s: &Session, what: Option<&str>, at: Option<(i64, i64)>) -> Result<Value, String> {
    const MOST: usize = 60;
    let n = Names::new(s);
    let mut vm = s.wake();
    let all = strokes(&mut vm);
    let one = |x: &Stroke| {
        let mut o = json!({ "draw": draw_name(n.c, x), "at": n.at(x.line) });
        if let Some(e) = x.near.first() {
            o["of"] = n.entity_name(*e).into();
        }
        match x.area {
            Some(a) => o["box"] = json!(a),
            None => {
                o["unseen"] = match x.wrote {
                    0 if x.paint.style.alpha == 0 => "blend 의 세기가 0 이라 보이지 않음".into(),
                    0 => format!("화면 밖이거나 크기가 없음 (자리 {}, {})", x.paint.args[0], x.paint.args[1]),
                    _ => "다른 그림에 모두 가려짐".into(),
                }
                .into()
            }
        }
        if let Some([layer, depth]) = x.paint.rank {
            o["sorted"] = json!({ "layer": layer, "depth": depth });
        }
        if let Some(c) = x.paint.style.ink {
            o["flash"] = format!("#{c:06x}").into();
        }
        let style = &x.paint.style;
        if (style.blend, style.alpha) != (Blend::Alpha, 255) {
            o["blend"] = json!({ "mode": format!("{:?}", style.blend), "strength": style.alpha as u32 * 100 / 255 });
        }
        if x.visible > 0 && x.wrote > x.visible {
            o["covered_part"] = format!("{}%", (x.wrote - x.visible) * 100 / x.wrote).into();
        }
        o
    };
    if let Some((x, y)) = at {
        if !(0..n.c.w).contains(&x) || !(0..n.c.h).contains(&y) {
            return Err(format!("화면은 0..{} x 0..{}", n.c.w - 1, n.c.h - 1));
        }
        // 그린 순서대로 다시 칠하며 그 점이 바뀔 때마다 적는다
        let i = (y * n.c.w + x) as usize;
        let (mut real, mut ids) = (Canvas::new(n.c.w, n.c.h), Canvas::traced(n.c.w, n.c.h));
        let mut layers = vec![];
        for (k, d) in all.iter().enumerate() {
            let (p, under) = (&d.paint, real.px[i]);
            real.paint(p.draw, &p.args, &p.text, &p.style, &n.c.sprites);
            ids.mark(k as u32 + 1, p.draw, &p.args, &p.text, &p.style, &n.c.sprites);
            let (last, strength) = ids.touched(i);
            if last == k as u32 + 1 {
                let mut o = one(d);
                o["color"] = format!("#{:06x}", real.px[i]).into();
                // 섞인 점이면 무엇 위에 얹혔는지도
                if (p.style.blend, strength) != (Blend::Alpha, 255) {
                    o["mixed"] = json!({ "over": format!("#{under:06x}"), "strength_here": (strength as u32 * 100 / 255).max(1) });
                }
                layers.push(o);
            }
        }
        layers.reverse();
        let count = layers.len();
        layers.truncate(8);
        let mut o = json!({ "tick": s.tick(), "point": [x, y], "color": format!("#{:06x}", real.px[i]), "painted_by_top_first": layers, "layers": count });
        // 카메라가 보여 주는 곳이면 세계의 자리도 (시차와 흔들림은 뺀 값)
        for d in &n.p.cameras {
            let [l, t, w, h] = d.window.map(i64::from);
            if (l..l + w).contains(&x) && (t..t + h).contains(&y) {
                let from = |a: usize| s.mem()[STATE as usize + d.at + a];
                o["world"][&d.name] = json!([x - l + from(0), y - t + from(1)]);
            }
        }
        return Ok(o);
    }
    if let Some(what) = what {
        if let Some(o) = heard(s, &n, what)? {
            return Ok(o);
        }
        let base = what.split(['[', '.']).next().unwrap();
        let state = s.look(&[base.to_string()])?;
        let q = n.p.pools.iter().position(|q| q.name == base);
        let id = what.split_once('[').and_then(|x| x.1.trim_end_matches(']').parse::<u32>().ok());
        let mut o = json!({ "tick": s.tick(), "what": what });
        if let Some(q) = q {
            let alive = n.alive(s.mem(), q);
            let l = &n.c.pools[q];
            let of = |i: u32| {
                let b = l.base + i * l.stride;
                let mut v = n.fields(q, &s.mem()[b as usize + 1..(b + l.stride) as usize]);
                v["id"] = i.into();
                v["drawn"] = all.iter().filter(|x| x.near.first() == Some(&b)).take(6).map(&one).collect();
                v
            };
            match id {
                Some(i) if i >= l.cap => return Err(format!("{base} 의 자리는 0..{}", l.cap - 1)),
                Some(i) if !alive.contains(&i) => o["now"] = "살아 있지 않음".into(),
                Some(i) => o["now"] = of(i),
                None => o["now"] = json!({ "alive": alive.len(), "room": l.cap, "all": alive.iter().take(20).map(|i| of(*i)).collect::<Vec<_>>() }),
            }
        } else {
            o["now"] = state[base].clone();
            let used = |d: &&ir::LayerD| matches!(d.grid, ir::Grid::Map(i) if n.p.maps[i].name == base) || matches!(d.grid, ir::Grid::Array(i) if n.p.arrays[i].name == base);
            let tiles: Map<String, Value> = n.p.layers.iter().filter(used).filter_map(|d| Some((d.name.clone(), s.tiles(&d.name)?))).collect();
            if !tiles.is_empty() {
                o["tiles"] = tiles.into();
            }
            // 재생이면 몇 번째 장인지, 언제 끝나는지
            if let Some((i, a)) = n.p.states.iter().position(|d| d.name == base).and_then(|i| Some((i, n.p.anim(n.p.states[i].ty.kind)?))) {
                let m = &s.mem()[STATE as usize + i..];
                let frames = n.p.arrays[a.last].init[m[0] as usize] + 1;
                let ticks: Vec<i64> = (0..frames).map(|k| n.p.arrays[a.len].init[(m[0] * a.frames + k) as usize]).collect();
                let once = n.p.arrays[a.once].init[m[0] as usize] == 1;
                o["playing"] = json!({ "frame": m[1], "ticks_per_frame": ticks, "loops": !once, "done": once && m[3] >= 3 });
                let of = figures(n.p);
                o["drawn"] = all.iter().filter(|x| n.figure(&of, x) == Some(i)).take(6).map(&one).collect();
            }
        }
        // 최근에 무슨 일이 있었는지
        if s.tick() > 0 && !n.p.maps.iter().any(|m| m.name == base) && !n.p.cameras.iter().any(|m| m.name == base) && !n.p.layers.iter().any(|m| m.name == base) {
            let mut e = events(s, None, None, &[what.to_string()], usize::MAX)?;
            let v = e["events"].as_array_mut().unwrap();
            o["events_in_last_600_ticks"] = v.len().into();
            o["latest"] = v.split_off(v.len().saturating_sub(8)).into();
            let used = o["latest"].to_string();
            o["lines"] = e["lines"].as_object().unwrap().iter().filter(|x| used.contains(x.0.as_str())).map(|(k, v)| (k.clone(), v.clone())).collect::<Map<_, _>>().into();
        }
        return Ok(o);
    }
    // 같은 줄이 같은 것을 여러 번 그렸으면 하나로
    struct Row {
        line: Option<u32>,
        of: Option<u32>,
        shown: Value,
        times: usize,
        area: Option<[i64; 4]>,
        tile: Option<u16>,
    }
    let mut rows: Vec<Row> = vec![];
    for x in &all {
        let of = x.near.first().copied();
        match rows.iter_mut().find(|r| r.line == x.line && r.of == of) {
            Some(r) => {
                r.times += 1;
                r.area = match (r.area, x.area) {
                    (Some(a), Some(b)) => {
                        let (x0, y0) = (a[0].min(b[0]), a[1].min(b[1]));
                        Some([x0, y0, (a[0] + a[2]).max(b[0] + b[2]) - x0, (a[1] + a[3]).max(b[1] + b[3]) - y0])
                    }
                    (a, b) => a.or(b),
                };
            }
            None => rows.push(Row { line: x.line, of, shown: one(x), times: 1, area: x.area, tile: x.paint.tile.map(|t| t.0) }),
        }
    }
    let count = rows.len();
    let shown: Vec<Value> = rows
        .into_iter()
        .take(MOST)
        .map(|Row { shown: mut o, times, area, tile, .. }| {
            if times > 1 {
                o["times"] = times.into();
                if let Some(l) = tile {
                    o["draw"] = format!("tiles {}", n.c.layers[l as usize].name).into();
                }
                o.as_object_mut().unwrap().remove("covered_part");
                if let Some(a) = area {
                    o.as_object_mut().unwrap().remove("unseen");
                    o["box"] = json!(a);
                }
            }
            o
        })
        .collect();
    let mut o = json!({ "tick": s.tick(), "screen": [n.c.w, n.c.h], "drawn_in_order": shown, "note": "box 는 [x, y, 폭, 높이], 화면의 점 단위. 뒤에 있는 것이 위에 칠해졌다. sorted 는 그 순서를 정한 층과 깊이" });
    if count > MOST {
        o["more"] = (count - MOST).into();
    }
    if blank(n.c, &all) {
        o["one_color"] = true.into();
    }
    Ok(o)
}

/// 효과음의 선언. 옛 열쇠는 모두 보이고, 넓힌 합성기의 값과 층은 기본과 다른 것만 보인다
fn declared(s: &ir::Shape) -> Value {
    let map = |v: Value| if let Value::Object(m) = v { m } else { Map::new() };
    let (mut all, plain) = (map(json!(s)), json!(ir::Shape::PLAIN));
    let mut new = false;
    all.retain(|k, v| {
        let keep = !new || plain[k] != *v;
        new |= k == "priority";
        keep
    });
    if let Some(layers) = all.get_mut("layers") {
        let plain = json!(ir::Tone::PLAIN);
        let written = |t: &ir::Tone| {
            let mut m = map(json!(t));
            m.retain(|k, v| k != "of" && plain[k] != *v);
            m
        };
        *layers = s.layers.iter().flatten().map(written).collect();
    }
    all.into()
}

/// 효과음, 음악, 음량에 대해 물은 것이면 답한다. 기계가 아는 것은 선언과 파형과 "틀었다" 까지다
fn heard(s: &Session, n: &Names, what: &str) -> Result<Option<Value>, String> {
    const NOTE: &str = "선언에서 만든 파형을 잰 것이다. 장치에서 실제로 들렸는지, 어떻게 들리는지는 알 수 없다. 사람이 `moru sound -o 폴더` 로 듣고 정한다";
    let name = what.strip_prefix("sound ").or(what.strip_prefix("music ")).unwrap_or(what);
    let sound = n.p.sounds.iter().find(|d| d.name == name).filter(|_| !what.starts_with("music "));
    let music = n.p.musics.iter().find(|d| d.name == name).filter(|_| !what.starts_with("sound "));
    let volume = what == "mixer" || what.starts_with("volume");
    let mut o = json!({ "tick": s.tick(), "what": what });
    let [all, tunes, effects] = n.p.mixer.map_or([100; 3], |i| [0, 1, 2].map(|k| s.mem()[STATE as usize + i + k]));
    let latest = |of: &str| -> Result<Value, String> { Ok(if s.tick() == 0 { json!([]) } else { events(s, None, None, &[of.into()], usize::MAX)?["events"].take() }) };
    if let Some(d) = sound {
        o["declared"] = declared(&d.shape);
        o["waveform"] = crate::sound::measure(&d.shape);
        o["volume_now"] = json!({ "master": all, "sfx": effects, "percent": all * effects / 100 });
        let v = latest(&format!("sound {name}"))?;
        let v = v.as_array().unwrap();
        o["played_in_last_600_ticks"] = v.len().into();
        o["latest"] = v[v.len().saturating_sub(5)..].into();
        o["note"] = NOTE.into();
    } else if let Some(d) = music {
        o["declared"] = json!({ "tempo": d.tempo, "volume": d.volume, "voices": d.voices.iter().map(|v| format!("{:?}", v.0).to_lowercase()).collect::<Vec<_>>() });
        o["waveform"] = crate::sound::facts(&crate::sound::music(d));
        o["volume_now"] = json!({ "master": all, "music": tunes, "percent": all * tunes / 100 });
        o["playing_now"] = (s.music() == Some(name)).into();
        o["note"] = NOTE.into();
    } else if volume && n.p.mixer.is_some() {
        o["now"] = json!({ "master": all, "music": tunes, "sfx": effects });
        o["heard_percent"] = json!({ "music": all * tunes / 100, "sfx": all * effects / 100 });
        let mut v = vec![];
        for k in ["volume master", "volume music", "volume sfx"] {
            v.extend(latest(k)?.as_array().unwrap().iter().rev().take(5).cloned());
        }
        v.sort_by_key(|e| e["tick"].as_u64());
        o["latest"] = v.into();
    } else {
        return Ok(None);
    }
    Ok(Some(o))
}

// ── 견주기 ──

/// 두 플레이가 어디서부터 어떻게 달라지는가. 소스가 달라도 이름이 같은 것끼리 견준다
pub fn compare(a: &Session, b: &Session) -> Result<Value, String> {
    const SCREENS: u32 = 300;
    let (na, nb) = (Names::new(a), Names::new(b));
    let end = a.tick().min(b.tick());
    if end > WINDOW {
        return Err(format!("{WINDOW}틱까지만 견준다"));
    }
    // 이름마다 메모리의 자리. 모양이 같아야 견줄 수 있다
    let ranges = |n: &Names| {
        let mut at = STATE as usize;
        let mut v: BTreeMap<String, (usize, usize, String)> = BTreeMap::new();
        let ty = |t: &ir::Ty| if let Kind::Enum(e) = t.kind { format!("{:?}", n.p.enums[e].variants) } else { format!("{:?}", t.kind) };
        for s in &n.p.states {
            if !ir::made(&s.name) {
                v.insert(s.name.clone(), (at, 1, ty(&s.ty)));
            }
            at += 1;
        }
        for x in n.p.arrays.iter().filter(|x| !x.konst) {
            v.insert(x.name.clone(), (at, x.init.len(), ty(&x.ty)));
            at += x.init.len();
        }
        for (q, l) in n.p.pools.iter().zip(&n.c.pools) {
            v.insert(q.name.clone(), (l.count as usize, (1 + l.cap * l.stride) as usize, q.fields.iter().map(|f| f.0.clone() + &ty(&f.1)).collect()));
        }
        v
    };
    let (ra, rb) = (ranges(&na), ranges(&nb));
    let both: Vec<(&String, usize, usize, usize)> = ra.iter().filter_map(|(k, x)| rb.get(k).filter(|y| (y.1, &y.2) == (x.1, &x.2)).map(|y| (k, x.0, y.0, x.1))).collect();
    let apart: Vec<&String> = ra.keys().chain(rb.keys()).filter(|k| !both.iter().any(|x| x.0 == *k)).collect::<BTreeSet<_>>().into_iter().collect();
    let mut first: BTreeMap<&String, u32> = BTreeMap::new();
    let every = end.div_ceil(SCREENS).max(1);
    let sized = (na.c.w, na.c.h) == (nb.c.w, nb.c.h);
    let mut shown = None;
    let mut x = a.at_start();
    let mut y = b.at_start();
    for t in 0..=end {
        for (k, i, j, len) in &both {
            // 죽은 원소의 옛 값은 게임이 볼 수 없다
            let same = x.mem[*i..i + len] == y.mem[*j..j + len] || alive_same(&na, &x.mem, &y.mem, *i, *j);
            if !same {
                first.entry(k).or_insert(t);
            }
        }
        if sized && shown.is_none() && (t.is_multiple_of(every) || t == end) && screen(&mut x) != screen(&mut y) {
            shown = Some(t);
        }
        if t < end && (x.tick(a.inputs()[t as usize]).is_err() | y.tick(b.inputs()[t as usize]).is_err()) {
            break;
        }
    }
    let input = (0..end as usize).find(|t| a.inputs()[*t] != b.inputs()[*t]);
    let mut o = json!({
        "ticks": [a.tick(), b.tick()],
        "seeds": [a.setup.seed, b.setup.seed],
        "same_code": a.pr.src.texts == b.pr.src.texts,
        "input_first_differs": input.map(|t| t + 1),
        "state_first_differs": first.values().min(),
        "screen_first_differs": shown,
    });
    if every > 1 && shown.is_some() {
        o["screen_note"] = format!("화면은 {every}틱마다 보았으므로 그 앞의 {every}틱 안에서 달라졌다").into();
    }
    let mut order: Vec<(&&String, &u32)> = first.iter().collect();
    order.sort_by_key(|x| x.1);
    o["differs_from"] = order.iter().take(20).map(|(k, t)| (k.to_string(), Value::from(**t))).collect::<Map<_, _>>().into();
    if !apart.is_empty() {
        o["cannot_compare"] = json!(apart);
    }
    let ends: Map<String, Value> =
        na.p.states
            .iter()
            .filter_map(|d| {
                let (_, i, j, _) = both.iter().find(|x| *x.0 == d.name)?;
                let (u, v) = (a.mem()[*i], b.mem()[*j]);
                (u != v).then(|| (d.name.clone(), json!([na.p.show(d.ty.kind, u), na.p.show(d.ty.kind, v)])))
            })
            .collect();
    o["at_the_end"] = ends.into();
    o["goals_reached"] = json!([a.reached(), b.reached()]);
    if a.violation().is_some() || b.violation().is_some() {
        o["violation"] = json!([a.violation(), b.violation()]);
    }
    Ok(o)
}

/// 풀이면 살아 있는 원소만 견준다. 풀이 아니면 언제나 거짓
fn alive_same(n: &Names, x: &[i64], y: &[i64], i: usize, j: usize) -> bool {
    let Some(l) = n.c.pools.iter().find(|l| l.count as usize == i) else { return false };
    let s = l.stride as usize;
    x[i] == y[j]
        && (0..l.cap as usize).all(|k| {
            let (p, q) = (i + 1 + k * s, j + 1 + k * s);
            x[p] == y[q] && (x[p] == 0 || x[p..p + s] == y[q..q + s])
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::tests::Temp;
    use crate::sim::{Rng, Trace};

    const GAMES: [(&str, &str); 6] = [
        ("template", include_str!("../template/src/game.moru")),
        ("cave", include_str!("../examples/cave/src/game.moru")),
        ("bricks", include_str!("../examples/bricks/src/game.moru")),
        ("topdown", include_str!("../genres/topdown/src/game.moru")),
        ("platformer", include_str!("../genres/platformer/src/game.moru")),
        ("quarter", include_str!("../genres/quarter/src/game.moru")),
    ];

    fn go(s: &mut Session, input: &str) {
        let t = Trace::parse(1, input).unwrap();
        s.step(&t.inputs().collect::<Vec<_>>(), None, &mut |_, _| {});
        assert_eq!(s.tick(), t.len(), "{:?}", s.violation());
    }
    fn random(r: &mut Rng, s: &Session, n: usize) -> Vec<Input> {
        let mut v = vec![];
        while v.len() < n {
            let i = Input { keys: r.below(512) as _, mx: r.below(s.c.w as u64) as _, my: r.below(s.c.h as u64) as _ };
            v.extend(std::iter::repeat_n(i, 1 + r.below(12) as usize));
        }
        v.truncate(n);
        v
    }

    /// 지켜보아도 플레이는 똑같고, 적은 일만으로 메모리를 그대로 되살릴 수 있다: 빠뜨린 일이 없다.
    #[test]
    fn watching_changes_nothing_and_misses_nothing() {
        for (tag, src) in GAMES {
            let t = Temp::new(&format!("watch-{tag}"), src, "");
            let s = t.open();
            assert!(!s.c.lines.is_empty() && serde_json::to_value(&s.c).unwrap().get("lines").is_none(), "배포 파일에는 들어가지 않는다");
            let (mut a, mut b) = (s.at_start(), s.at_start());
            let mut made = 0;
            for (n, i) in random(&mut Rng(11), &s, 6_000).into_iter().enumerate() {
                let mut mem = a.mem.clone();
                a.watch = Some(vec![]);
                let (x, y) = (a.tick(i), b.tick(i));
                assert!(x == y && a.mem == b.mem && a.music == b.music && a.sounds == b.sounds, "{tag} {n}");
                let seen = a.watch.take().unwrap();
                made += seen.len();
                // 입력과 난수는 게임이 한 일이 아니다
                mem[..STATE as usize].copy_from_slice(&a.mem[..STATE as usize]);
                for e in &seen {
                    match &e.what {
                        What::Set(at, old, new) => {
                            assert_eq!(mem[*at as usize], *old);
                            mem[*at as usize] = *new;
                        }
                        What::Spawn(at) => {
                            mem[*at as usize] = 1;
                            let l = s.c.pools.iter().find(|l| (l.base..l.base + l.cap * l.stride).contains(at)).unwrap();
                            mem[l.count as usize] += 1;
                        }
                        What::Kill(at, _) => mem[*at as usize] = 0,
                        What::Clear(q) => {
                            let l = &s.c.pools[*q as usize];
                            mem[l.count as usize..(l.base + l.cap * l.stride) as usize].fill(0);
                        }
                        _ => {}
                    }
                    assert!(matches!(e.what, What::Unit(_)) || !e.lines.is_empty(), "어느 줄인지 모르는 일: {e:?}");
                }
                assert!(mem == a.mem, "{tag} {n}틱: 적은 일로 되살린 것과 다름");
                // 그리는 것을 지켜보아도 화면은 같다
                if n % 500 == 0 {
                    let all = strokes(&mut a);
                    let real = screen(&mut b);
                    // 아래에서 위로 칠하며 점마다 마지막에 남은 것을 세어도 보이는 점의 수가 같다 (비치는 것이 없는 게임들이다)
                    let (mut again, mut ids) = (Canvas::new(s.c.w, s.c.h), Canvas::traced(s.c.w, s.c.h));
                    for (k, x) in all.iter().enumerate() {
                        again.paint(x.paint.draw, &x.paint.args, &x.paint.text, &x.paint.style, &s.c.sprites);
                        ids.mark(k as u32 + 1, x.paint.draw, &x.paint.args, &x.paint.text, &x.paint.style, &s.c.sprites);
                    }
                    let mut left = vec![0; all.len() + 1];
                    (0..real.len()).for_each(|i| left[ids.touched(i).0 as usize] += 1);
                    assert!(all.iter().zip(&left[1..]).all(|(x, n)| x.visible == *n), "{tag}");
                    assert!(again.px == real && a.mem == b.mem, "{tag}");
                }
            }
            assert!(made > 6_000, "{tag}: {made}");
        }
    }

    const FIGHT: &str = r#"game "싸움" { screen 64 32 }
enum Mode { Play, Over }
state { mode: Mode = Mode.Play  hp: int[0 to 3] = 2  score: int[0 to 9] = 0 }
pool foes[3] { x: int[0 to 63]  hp: int[1 to 2] }
sound ouch { freq: 300, slide: 0, ms: 50, volume: 40, noise: 0 }
start { spawn foes { x: 40, hp: 1 } else { } }
action hurt() {
  play ouch
  hp = max(hp - 1, 0)
  if hp == 0 { mode = Mode.Over }
}
system walk when mode == Mode.Play writes foes, hp, mode {
  for f in foes {
    if f.x > 0 { f.x -= 1 } else {
      kill f
      do hurt()
    }
  }
}
system more when mode == Mode.Play writes foes, score {
  if pressed(Key.A) { spawn foes { x: 5, hp: 2 } else { score = min(score + 1, 9) } }
}
tick { walk more }
draw { background(#000000)  for f in foes { rect(f.x, 10, 4, 4, #ff0000) }  text(2, 20, #ffffff, "{hp}") }
"#;

    /// 일마다 무엇이, 어느 줄에서, 왜 일어났는지.
    #[test]
    fn events_say_what_where_and_why() {
        let t = Temp::new("events", FIGHT, "intent I \"i\" manual goal over for I: reach mode == Mode.Over within 200 toward 0 - hp");
        let mut s = t.open();
        go(&mut s, "_*9, A*1, _*50");
        let v = events(&s, None, None, &[], 100).unwrap();
        let all = v["events"].as_array().unwrap();
        let find = |what: &str, kind: &str| all.iter().filter(|e| e["what"] == what && e["kind"] == kind).collect::<Vec<_>>();
        // 40칸을 걸어와서 사라진다. 이어지는 걸음은 하나로 묶인다
        let walk = find("foes[0].x", "down");
        assert!(walk.len() == 1 && walk[0]["tick"] == json!([1, 40]) && walk[0]["times"] == 40 && walk[0]["to"] == 0, "{v}");
        let born = find("foes[1]", "spawn");
        assert!(born.len() == 1 && born[0]["tick"] == 10 && born[0]["to"] == json!({ "x": 5, "hp": 2 }) && born[0]["because"] == json!(["src/game.moru:21"]), "{v}");
        assert!(find("foes[1]", "kill")[0]["tick"] == 16 && find("foes[1]", "kill")[0]["from"] == json!({ "x": 0, "hp": 2 }));
        // 호출을 거슬러 올라가 부른 쪽의 조건과, 그때 보고 있던 원소까지 안다
        let hurt = find("hp", "down");
        assert_eq!(hurt.len(), 2, "{v}");
        assert!(hurt[0]["tick"] == 16 && hurt[0]["from"] == 2 && hurt[0]["to"] == 1 && hurt[0]["by"] == "walk" && hurt[0]["at"] == "src/game.moru:9", "{v}");
        assert!(hurt[0]["because"] == json!(["src/game.moru:14 아님"]) && hurt[0]["near"] == json!(["foes[1]"]), "{v}");
        assert!(v["lines"]["src/game.moru:14"].as_str().unwrap().starts_with("if f.x > 0"));
        let over = find("mode", "change");
        assert!(over[0]["tick"] == 41 && over[0]["to"] == "Over" && over[0]["because"][0] == "src/game.moru:10", "{v}");
        assert!(find("sound ouch", "play").len() == 2 && find("key A", "press")[0]["tick"] == 10 && find("goal over", "goal")[0]["tick"] == 41);
        // 명령 하나짜리 문장(play, kill)도 제 줄을 가리킨다
        assert!(find("sound ouch", "play").iter().all(|e| e["at"] == "src/game.moru:8" && e["by"] == "walk") && find("foes[1]", "kill")[0]["at"] == "src/game.moru:15", "{v}");
        // 고르기, 구간, 잘라 내기
        let only = |o: &str| events(&s, None, None, &[o.to_string()], 100).unwrap()["events"].as_array().unwrap().len();
        assert_eq!([only("hp"), only("foes[1]"), only("foes.hp"), only("sound ouch"), only("mode")], [2, 3, 0, 2, 1]);
        let v = events(&s, Some(16), Some(41), &["hp".into()], 100).unwrap();
        assert!(v["events"].as_array().unwrap().len() == 1 && v["events"][0]["tick"] == 41);
        let v = events(&s, None, None, &[], 2).unwrap();
        assert!(v["events"].as_array().unwrap().len() == 2 && v["more"].as_u64().unwrap() > 5 && v["next_from"].is_u64());
        for (from, to) in [(Some(5), Some(5)), (Some(9), Some(3)), (None, Some(61))] {
            assert!(events(&s, from, to, &[], 10).is_err());
        }
        assert!(events(&s, None, None, &["enemies".into()], 10).unwrap_err().contains("foes"));
        // 가운데부터 보아도 처음부터 볼 때와 같다
        let part = events(&s, Some(30), None, &["mode".into()], 9).unwrap();
        assert_eq!(part["events"][0], json!(over[0]));
    }

    /// 풀을 한꺼번에 비워도 사라진 원소를 하나씩, 마지막 값과 함께 말한다.
    #[test]
    fn clearing_a_pool_names_each_one() {
        let src = r#"game "비움" { screen 16 16 }
state { n: int[0 to 9] = 0 }
pool foes[4] { x: int[0 to 63] }
start { spawn foes { x: 40 } else { }  spawn foes { x: 50 } else { }  spawn foes { x: 60 } else { } }
system go writes foes, n {
  if pressed(Key.B) { for f in foes { if f.x == 50 { kill f } } }
  if pressed(Key.A) { clear foes  n = 1 }
}
tick { go }
draw { background(#000000)  for f in foes { rect(f.x, 1, 2, 2, #ff0000) } }"#;
        let t = Temp::new("clear", src, "");
        let mut s = t.open();
        go(&mut s, "_*3, B*1, _*3, A*1, _*2");
        let v = events(&s, None, None, &["foes".into()], 20).unwrap();
        let gone: Vec<Value> = v["events"].as_array().unwrap().iter().map(|e| json!([e["tick"], e["what"], e["kind"], e["from"]["x"], e["at"]])).collect();
        let at = |t: u32, id: u32, x: u32, line: u32| json!([t, format!("foes[{id}]"), "kill", x, format!("src/game.moru:{line}")]);
        assert_eq!(gone, [at(4, 1, 50, 6), at(8, 0, 40, 7), at(8, 2, 60, 7)], "{v}");
        let pool = metrics(&s, None, None, &Qa::default()).unwrap()["engine"]["pools"]["foes"].clone();
        assert_eq!(pool, json!({ "at_first": 3, "spawned": 0, "killed": 3, "no_room": 0, "most_alive": 3 }));
    }

    /// 지표는 손으로 센 것과 같고, 이름 붙인 것은 따로 있다.
    #[test]
    fn metrics_count_what_happened() {
        let t = Temp::new("metrics", FIGHT, "intent I \"i\" manual goal over for I: reach mode == Mode.Over within 200 toward 0 - hp");
        let mut s = t.open();
        go(&mut s, "_*9, A*1, _*1, A*1, _*1, A*1, _*50");
        let mut qa = Qa::of(&json!({ "names": { "맞음": "hp down", "끝남": "mode -> Over" }, "pairs": [{ "after": "hp down", "expect": "sound ouch", "within": 0 }, { "after": "press A", "expect": "foes spawn", "within": 1 }] })).unwrap();
        qa.add(&["잡음: foes kill".into()]).unwrap();
        let v = metrics(&s, None, None, &qa).unwrap();
        let e = &v["engine"];
        assert!(e["pools"]["foes"] == json!({ "at_first": 1, "spawned": 2, "killed": 2, "no_room": 1, "most_alive": 3 }), "{v}");
        assert!(e["states"]["hp"] == json!({ "from": 2, "to": 0, "lowest": 0, "highest": 2, "ups": 0, "downs": 2 }), "{v}");
        assert!(e["states"]["mode"]["changes"] == 1 && e["states"]["mode"]["ticks_in"] == json!({ "Play": 17, "Over": 47 }), "{v}");
        assert!(e["goals"]["over"] == json!({ "reached_at": 18, "toward": { "from": -2, "best": 0, "best_at": 18, "now": 0, "ticks_since_best": 46 } }), "{v}");
        assert!(e["sounds"]["ouch"] == 2 && e["keys"]["A"]["pressed"] == 3 && e["keys"]["A"]["slowest_state_change"] == 1, "{v}");
        assert!(e["longest_without_change"] == json!({ "ticks": 46, "from": 18 }), "{v}");
        let n = &v["named"];
        assert!(n["names"]["맞음"]["times"] == 2 && n["names"]["끝남"]["at"] == json!([18]) && n["names"]["잡음"]["times"] == 2, "{v}");
        assert!(n["pairs"][0]["missed"] == 0 && n["pairs"][1] == json!({ "after": "press A", "expect": "foes spawn", "within": 1, "times": 3, "missed": 1, "missed_at": [14] }), "{v}");
        // 14틱의 A 가 어긋났는지는 15틱까지 보아야 안다
        let upto = |t: u32| metrics(&s, None, Some(t), &qa).unwrap()["named"]["pairs"][1].clone();
        assert!((&upto(14)["times"], &upto(14)["missed"]) == (&json!(2), &json!(0)) && (&upto(15)["times"], &upto(15)["missed"]) == (&json!(3), &json!(1)), "{}", upto(14));
        assert_eq!(v["look_here"], json!([{ "what": "press A", "at": [14], "why": "뒤에 foes spawn 이(가) 따르지 않았다" }]), "{v}");
        assert!(metrics(&s, None, None, &Qa::default()).unwrap().get("named").is_none());
        // 구간을 나누어 세어 더하면 한 번에 센 것과 같다
        let half = |a, b| metrics(&s, a, b, &Qa::default()).unwrap()["engine"]["pools"]["foes"]["killed"].as_u64().unwrap();
        assert_eq!(half(None, Some(17)) + half(Some(17), None), 2);
        for bad in ["hp", "hp sideways", "enemies kill", "mode -> Win", "hp -> 9", "sound boom", "press X", "goal x", "foes up", "hp down now", ""] {
            assert!(Qa::of(&json!({ "names": { "x": bad } })).and_then(|q| metrics(&s, None, None, &q)).is_err(), "{bad}");
        }
        for bad in [json!([]), json!({ "name": {} }), json!({ "names": [] }), json!({ "names": { "a": 1 } }), json!({ "pairs": [{ "after": "hp down" }] })] {
            assert!(Qa::of(&bad).is_err(), "{bad}");
        }
    }

    /// 늦은 반응, 반응 없는 키, 보이지 않는 원소, 바뀌었는데 그대로인 화면을 알아챈다. 멀쩡하면 말하지 않는다.
    #[test]
    fn mismatches_between_state_and_screen_are_seen() {
        let bad = r#"game "어긋남" { screen 64 32 }
enum Phase { One, Two }
state { phase: Phase = Phase.One  wait: int[0 to 9] = 0  n: int[0 to 60] = 0 }
pool ghosts[4] { x: int[0 to 200]  shown: bool }
start {
  spawn ghosts { x: 10, shown: true } else { }
  spawn ghosts { x: 150, shown: true } else { }
  spawn ghosts { x: 30, shown: false } else { }
  spawn ghosts { x: 50, shown: true } else { }
}
system go writes wait, n, phase {
  if wait > 0 { wait -= 1  if wait == 1 { n = min(n + 1, 60) } } else if pressed(Key.A) { wait = 5 }
  if pressed(Key.B) and n > 50 { n = 0 }
  if pressed(Key.Start) { phase = Phase.Two }
}
tick { go }
draw {
  background(#000000)
  for g in ghosts { if g.shown { rect(g.x, 10, 4, 4, #ff0000) } }
  rect(48, 8, 8, 8, #00ff00)
  rect(0, 30, n, 1, #ffffff)
}"#;
        let t = Temp::new("mismatch", bad, "");
        let mut s = t.open();
        go(&mut s, "_*5, A*1, _*20, B*1, _*3, Start*1, _*3, Select*1, _*5");
        let v = metrics(&s, None, None, &Qa::default()).unwrap();
        let (keys, look) = (&v["engine"]["keys"], &v["engine"]["screen"]);
        assert!(keys["A"]["slowest_state_change"] == 1 && keys["A"]["slowest_screen_change"] == 5, "{v}");
        assert!(
            keys["B"]["no_effect"] == 1
                && keys["B"]["not_at_once"] == json!([{ "at": 27, "state_change": null, "screen_change": null, "held_with": [] }])
                && keys["B"]["slowest_state_change"].is_null(),
            "{v}"
        );
        assert!(look["changed_but_screen_same"]["phase"] == json!({ "changes": 1, "same": 1, "at": [31] }), "{v}");
        let u = &look["alive_but_unseen"]["ghosts"];
        // 까닭마다 어느 원소가 언제부터 언제까지였는지 따로 말한다
        let all = |id: u32| json!({ "times": 40, "longest": format!("ghosts[{id}]"), "ticks": [1, 40] });
        assert!(u["looked"] == 160 && u["unseen"] == json!({ "outside": all(1), "covered": all(3), "not_drawn": all(2) }), "{v}");
        let why = |id: u32| inspect(&s, Some(&format!("ghosts[{id}]")), None).unwrap()["now"]["drawn"].clone();
        assert!(why(0)[0]["box"] == json!([10, 10, 4, 4]) && why(1)[0]["unseen"].as_str().unwrap().contains("밖") && why(2) == json!([]) && why(3)[0]["unseen"].as_str().unwrap().contains("가려짐"));
        // 살펴볼 곳만 짧게: 화면 밖이나 가려진 것은 흔하므로 넣지 않는다. 게임이 읽지 않는 키(Select)도 마찬가지다
        let brief: Vec<Value> = v["look_here"].as_array().unwrap().iter().map(|x| x["what"].clone()).collect();
        assert_eq!(brief, ["ghosts[2]", "phase", "key B"], "{v}");
        // 화면 밖에 있다가(20틱까지) 들어와서도 그리지 않으면 다른 까닭으로 나눈다
        let turn = r#"game "들어옴" { screen 64 32 }
state { n: int[0 to 60] = 0 }
pool ghosts[1] { x: int[0 to 200] }
start { spawn ghosts { x: 150 } else { } }
system go writes n, ghosts { n = min(n + 1, 60)  if n == 21 { for g in ghosts { g.x = 10 } } }
tick { go }
draw { background(#000000)  rect(0, 30, n, 1, #ffffff)  for g in ghosts { if g.x > 64 or n > 50 { rect(g.x, 10, 4, 4, #ff0000) } } }"#;
        let t = Temp::new("turn", turn, "");
        let mut s = t.open();
        go(&mut s, "_*60");
        let u = metrics(&s, None, None, &Qa::default()).unwrap()["engine"]["screen"]["alive_but_unseen"]["ghosts"]["unseen"].clone();
        let one = |times: u32, from: u32, to: u32| json!({ "times": times, "longest": "ghosts[0]", "ticks": [from, to] });
        assert!(u == json!({ "outside": one(20, 1, 20), "not_drawn": one(30, 21, 50) }), "{u}");
        // 깜빡임은 말하지 않는다: 15틱을 이어서 그리지 않으면 깜빡임이고, 16틱이면 말한다
        for (off, says) in [(15, 0), (16, 1)] {
            let blink = format!(
                "game \"깜빡임\" {{ screen 64 32 }} state {{ n: int[0 to 60] = 0 }} pool ghosts[1] {{ x: int[0 to 9] }} start {{ spawn ghosts {{ x: 5 }} else {{ }} }}
                 system go writes n {{ n = min(n + 1, 60) }} tick {{ go }}
                 draw {{ background(#000000)  rect(0, 30, n, 1, #ffffff)  for g in ghosts {{ if n < 10 or n >= 10 + {off} {{ rect(g.x, 10, 4, 4, #ff0000) }} }} }}"
            );
            let t = Temp::new("blink", &blink, "");
            let mut s = t.open();
            go(&mut s, "_*50");
            let v = metrics(&s, None, None, &Qa::default()).unwrap();
            assert_eq!(v["look_here"].as_array().unwrap().len(), says, "{off} {v}");
        }
        // 멀쩡한 게임
        let t = Temp::new("match", FIGHT, "");
        let mut s = t.open();
        go(&mut s, "_*30");
        let v = metrics(&s, None, None, &Qa::default()).unwrap();
        assert_eq!(v["look_here"], json!([]));
        let look = v["engine"]["screen"].clone();
        assert!(look["alive_but_unseen"] == json!({}) && look["changed_but_screen_same"] == json!({}) && look.get("one_color_frames").is_none(), "{look}");
    }

    /// 점을 물으면 진짜 화면의 색과, 그 점을 칠한 것들을 위에서부터 말한다.
    #[test]
    fn a_point_on_the_screen_can_be_explained() {
        let t = Temp::new("point", GAMES[3].1, "");
        let mut s = t.open();
        go(&mut s, "Up*20, Right*30, A*1, _*5");
        let real = s.frames(&[s.tick()]).pop().unwrap();
        let mut r = Rng(3);
        for _ in 0..60 {
            let (x, y) = (r.below(160) as i64, r.below(120) as i64);
            let v = inspect(&s, None, Some((x, y))).unwrap();
            let color = format!("#{:06x}", real.px[(y * 160 + x) as usize]);
            assert!(v["color"] == color && v["painted_by_top_first"][0]["color"] == color, "{x},{y}: {v}");
        }
        assert!(inspect(&s, None, Some((160, 0))).is_err());
        let v = inspect(&s, None, None).unwrap();
        assert!(v["drawn_in_order"].as_array().unwrap().len() < 20, "같은 줄은 묶는다: {v}");
        assert!(inspect(&s, Some("foes[9]"), None).is_err() && inspect(&s, Some("nope"), None).is_err());
        assert!(inspect(&s, Some("hp"), None).unwrap()["now"] == 5);
    }

    /// 고친 게임과 견주면 달라지기 시작한 틱을 안다. 같은 것은 같다고 한다.
    #[test]
    fn two_plays_are_compared() {
        let input = "_*9, A*1, _*50";
        let t = Temp::new("compare", FIGHT, "");
        let mut a = t.open();
        go(&mut a, input);
        let mut b = t.open();
        go(&mut b, input);
        let v = compare(&a, &b).unwrap();
        assert!(v["state_first_differs"].is_null() && v["screen_first_differs"].is_null() && v["same_code"] == true && v["at_the_end"] == json!({}), "{v}");
        // 죽기 직전의 값만 다르면 게임은 그것을 볼 수 없으므로 같은 것이다
        t.put("src/game.moru", &FIGHT.replace("kill f\n", "f.x = 3  kill f\n"));
        let mut b = t.open();
        go(&mut b, input);
        let v = compare(&a, &b).unwrap();
        assert!(a.mem() != b.mem() && v["same_code"] == false && v["state_first_differs"].is_null() && v["differs_from"] == json!({}), "{v}");
        // 맞았을 때 둘씩 닳게, 색도 바꾼다
        t.put("src/game.moru", &FIGHT.replace("hp - 1, 0", "hp - 2, 0"));
        let mut b = t.open();
        go(&mut b, input);
        let v = compare(&a, &b).unwrap();
        assert!(
            v["same_code"] == false
                && v["input_first_differs"].is_null()
                && v["state_first_differs"] == 16
                && v["differs_from"]["hp"] == 16
                && v["differs_from"]["mode"] == 16
                && v["screen_first_differs"] == 16,
            "{v}"
        );
        t.put("src/game.moru", &FIGHT.replace("#ff0000", "#0000ff").replace("score: int[0 to 9]", "points: int[0 to 9]").replace("score", "points"));
        let mut b = t.open();
        go(&mut b, input);
        let v = compare(&a, &b).unwrap();
        assert!(v["state_first_differs"].is_null() && v["screen_first_differs"] == 0 && v["cannot_compare"] == json!(["points", "score"]), "{v}");
    }
}
