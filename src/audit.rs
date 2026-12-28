//! 명세 감사: 코드를 일부러 망가뜨려 보고(변이), 명세가 그것을 알아채는지 본다.
//!
//! 약한 계약도 증명은 통과한다. 살아남은 변이는 "이 줄이 틀려도 아무 규칙도 모른다"는 뜻이다.

use crate::code::compile;
use crate::diag::Loc;
use crate::ir::*;
use crate::sim::{self, Trace};
use crate::vc;
use crate::vm::Violation;
use std::collections::BTreeSet;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;
use std::time::Duration;

/// 변이가 들어간 곳
#[derive(Clone, Copy, PartialEq, Debug)]
enum At {
    Start,
    Fn(usize),
    Action(usize),
    System(usize),
}

struct Mutator {
    left: usize,
    count: usize,
    done: Option<(Loc, String)>,
    /// 지금 보는 곳. 바꾼 뒤에는 바꾼 곳에 머문다
    at: At,
}

impl Mutator {
    /// 이번 자리가 바꿀 자리인가
    fn hit(&mut self, loc: Loc, what: impl FnOnce() -> String) -> bool {
        self.count += 1;
        if self.done.is_none() && self.count - 1 == self.left {
            self.done = Some((loc, what()));
            return true;
        }
        false
    }

    fn block(&mut self, b: &mut Vec<St>) {
        let mut i = 0;
        while i < b.len() {
            let loc = b[i].loc;
            // 소리는 명세가 보지 못한다. 자리를 적은 play 는 엔진이 두 문장으로 풀어 쓴 것이다
            let play = matches!(&b[i].k, S::Scope(Scope::Made, _, v) if matches!(v.last(), Some(St { k: S::Play(..), .. })));
            let removable = !play && !matches!(b[i].k, S::Let(..) | S::Assert(_) | S::Assume(..) | S::Play(..) | S::If(..) | S::Match(..) | S::ForPool { .. } | S::ForRange { .. });
            if removable && self.hit(loc, || "문장을 지움".into()) {
                b.remove(i);
                return;
            }
            self.stmt(&mut b[i]);
            i += 1;
        }
    }

    fn stmt(&mut self, s: &mut St) {
        match &mut s.k {
            S::Let(_, _, e) | S::SetLocal(_, e) | S::SetState(_, e) | S::SetField(_, _, e) | S::Fill(_, e) => self.expr(e),
            S::SetArr(_, a, b) => {
                self.expr(a);
                self.expr(b);
            }
            S::If(c, a, b) => {
                if self.hit(c.loc, || "조건을 항상 참으로".into()) {
                    c.k = K::Lit(1);
                    return;
                }
                if self.hit(c.loc, || "조건을 항상 거짓으로".into()) {
                    c.k = K::Lit(0);
                    return;
                }
                self.expr(c);
                self.block(a);
                self.block(b);
            }
            S::Match(_, arms) => arms.iter_mut().for_each(|a| self.block(&mut a.1)),
            S::ForPool { body, .. } => self.block(body),
            S::ForRange { lo, hi, body, .. } => {
                self.expr(lo);
                self.expr(hi);
                self.block(body);
            }
            S::Spawn(_, es, els) => {
                es.iter_mut().for_each(|e| self.expr(e));
                self.block(els);
            }
            S::Do(_, es) => es.iter_mut().for_each(|e| self.expr(e)),
            _ => {}
        }
    }

    fn expr(&mut self, e: &mut E) {
        let loc = e.loc;
        match &mut e.k {
            K::Lit(n) if e.kind == Kind::Int => {
                let old = *n;
                if self.hit(loc, || format!("{old} → {}", old + 1)) {
                    *n += 1;
                }
            }
            K::Bin(op, a, b) => {
                let new = match op {
                    Op::Lt => Some((Op::Le, "< → <=")),
                    Op::Le => Some((Op::Lt, "<= → <")),
                    Op::Gt => Some((Op::Ge, "> → >=")),
                    Op::Ge => Some((Op::Gt, ">= → >")),
                    Op::Eq => Some((Op::Ne, "== → !=")),
                    Op::Ne => Some((Op::Eq, "!= → ==")),
                    Op::Add => Some((Op::Sub, "+ → -")),
                    Op::Sub => Some((Op::Add, "- → +")),
                    Op::And => Some((Op::Or, "and → or")),
                    Op::Or => Some((Op::And, "or → and")),
                    _ => None,
                };
                if let Some((o, s)) = new {
                    if self.hit(loc, || s.into()) {
                        *op = o;
                        return;
                    }
                }
                self.expr(a);
                self.expr(b);
            }
            K::Not(a) | K::Neg(a) | K::Abs(a) | K::Arr(_, a) => self.expr(a),
            K::Min(a, b) | K::Max(a, b) | K::Rand(a, b) | K::Map(_, a, b) => {
                self.expr(a);
                self.expr(b);
            }
            K::If(c, a, b) => {
                self.expr(c);
                self.expr(a);
                self.expr(b);
            }
            K::Agg(a) => self.expr(&mut a.body),
            K::Call(_, v) => v.iter_mut().for_each(|a| self.expr(a)),
            _ => {}
        }
    }

    fn program(&mut self, p: &mut Program) {
        // 엔진이 만든 것은 게임의 흠이 아니다. start 의 끝에는 카메라마다 자리를 잡는 문장이, 그 뒤에 음량을 정하는 문장이 붙어 있다
        let mut own = std::mem::take(&mut p.start.stmts);
        let settle = own.split_off(own.len() - p.cameras.len() - p.mixer.is_some() as usize);
        self.block(&mut own);
        own.extend(settle);
        p.start.stmts = own;
        for i in 0..p.fns.len() {
            if self.enter(At::Fn(i)) {
                self.expr(&mut p.fns[i].body);
            }
        }
        for i in 0..p.actions.len() {
            if self.enter(At::Action(i)) {
                self.block(&mut p.actions[i].body.stmts);
            }
        }
        for i in 0..p.systems.len() {
            if !made(&p.systems[i].name) && self.enter(At::System(i)) {
                self.block(&mut p.systems[i].body.stmts);
            }
        }
    }
    fn enter(&mut self, at: At) -> bool {
        if self.done.is_none() {
            self.at = at;
        }
        self.done.is_none()
    }
}

pub struct Mutant {
    pub loc: Loc,
    pub what: String,
    /// 속한 system, action, fn
    pub unit: String,
    /// 알아챈 것. None이면 살아남았다.
    pub killed: Option<String>,
}

impl Mutant {
    /// 문장이나 조건이 통째로 사라진 변이. 살아남았다면 대개 빠진 규칙을 가리킨다.
    pub fn big(&self) -> bool {
        self.what.contains("문장") || self.what.contains("조건")
    }
}

fn unit_at(p: &Program, at: Loc) -> String {
    let all = p.systems.iter().map(|x| ("system", &x.name, x.loc));
    let all = all.chain(p.actions.iter().map(|x| ("action", &x.name, x.loc))).chain(p.fns.iter().map(|x| ("fn", &x.name, x.loc)));
    all.filter(|x| x.2.file == at.file && x.2 <= at).max_by_key(|x| x.2).map_or("start".into(), |x| format!("{} {}", x.0, x.1))
}

/// 문장들이 (건너건너라도) 부르는 fn과 action
#[derive(Default)]
struct Calls {
    fns: BTreeSet<usize>,
    actions: BTreeSet<usize>,
}

impl Calls {
    fn expr(&mut self, p: &Program, e: &E) {
        let mut found = vec![];
        e.walk(&mut |x| {
            if let K::Call(f, _) = x.k {
                found.push(f);
            }
        });
        for f in found {
            if self.fns.insert(f) {
                let d = &p.fns[f];
                d.requires.iter().chain(&d.ensures).chain([&d.body]).for_each(|e| self.expr(p, e));
            }
        }
    }
    fn block(&mut self, p: &Program, b: &[St]) {
        exprs(b, &mut |e| self.expr(p, e));
        stmts(b, &mut |s| {
            if let S::Do(a, _) = s.k {
                if self.actions.insert(a) {
                    p.actions[a].requires.iter().for_each(|e| self.expr(p, e));
                    self.block(p, &p.actions[a].body.stmts);
                }
            }
        });
    }
}

/// 변이의 영향을 받는 단위들. 나머지는 원본에서 이미 증명했고, 증명은 단위마다 따로이므로 다시 보지 않는다.
fn affected(p: &Program, at: At) -> Vec<vc::Unit> {
    let mut rules = Calls::default();
    p.rules.iter().for_each(|r| rules.expr(p, &r.e));
    let hit = |u: &vc::Unit| {
        let mut c = Calls::default();
        match *u {
            vc::Unit::Start => c.block(p, &p.start.stmts),
            vc::Unit::System(i) => c.block(p, &p.systems[i].body.stmts),
            vc::Unit::Fn(i) => {
                let d = &p.fns[i];
                d.requires.iter().chain(&d.ensures).chain([&d.body]).for_each(|e| c.expr(p, e));
            }
            vc::Unit::Draw | vc::Unit::Specs => return false,
        }
        match at {
            At::Start => *u == vc::Unit::Start,
            At::System(i) => *u == vc::Unit::System(i),
            At::Action(a) => c.actions.contains(&a),
            At::Fn(f) => *u == vc::Unit::Fn(f) || c.fns.contains(&f) || rules.fns.contains(&f),
        }
    };
    vc::units(p).into_iter().filter(hit).collect()
}

/// 목표 하나를 다시 찾는 데 들이는 틱. 시간이 아니라 양으로 정해 두면 감사 결과가 늘 같다.
const TICKS: u64 = 300_000;

/// 싼 확인부터 한다: 시나리오, 짧은 무작위 실행, 목표, 증명.
fn kill(p: &Program, at: At, witness: &[Option<Trace>]) -> Option<String> {
    let c = compile(p, true);
    let mut seen = vec![false; p.rules.len()];
    let broken = |v: &Violation| match &v.rule {
        Some(r) => format!("rule {r}"),
        None if p.systems.iter().any(|s| s.name == v.unit) => format!("{} system {}", v.code, v.unit),
        None => format!("{} {}", v.code, v.unit),
    };
    for i in 0..p.scenarios.len() {
        let r = sim::scenario(p, &c, i, &mut seen);
        if r.error.is_some() {
            return Some(r.found.map_or_else(|| format!("scenario {}", p.scenarios[i].name), |f| broken(&f.v)));
        }
    }
    if let Some(f) = sim::fuzz(p, &c, 12, 600, &mut seen).0.first() {
        return Some(broken(&f.v));
    }
    for (g, d) in p.goals.iter().enumerate() {
        let known = witness[g].as_ref();
        if known.is_some_and(|t| sim::replay(&c, g, d.within, t, &mut seen).is_some()) {
            continue;
        }
        let effort = sim::Effort { time: Duration::from_secs(300), ticks: TICKS, threads: 1 };
        let r = sim::search(p, &c, g, effort, known);
        if let Some(f) = r.broken {
            return Some(broken(&f.v));
        }
        if r.trace.is_none() {
            return Some(format!("goal {}", d.name));
        }
    }
    let bad = |u| vc::verify(p, u, true).into_iter().find(|o| !o.ok());
    affected(p, at).into_iter().find_map(bad).map(|o| match o.rule {
        Some(r) => format!("rule {r}"),
        None => format!("{} {}", o.code, o.unit),
    })
}

pub fn audit(p: &Program, witness: &[Option<Trace>], max: usize, progress: impl Fn(usize, usize) + Sync) -> (Vec<Mutant>, usize) {
    let mut m = Mutator { left: usize::MAX, count: 0, done: None, at: At::Start };
    m.program(&mut p.clone());
    let total = m.count;
    // 너무 많으면 고르게 뽑는다
    let pick: Vec<usize> = if total <= max { (0..total).collect() } else { (0..max).map(|i| i * total / max).collect() };
    let next = AtomicUsize::new(0);
    let out = Mutex::new(vec![]);
    let n = std::thread::available_parallelism().map_or(4, |n| n.get());
    std::thread::scope(|s| {
        for _ in 0..n {
            std::thread::Builder::new()
                .stack_size(256 << 20)
                .spawn_scoped(s, || loop {
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    let Some(k) = pick.get(i) else { return };
                    let mut q = p.clone();
                    let mut m = Mutator { left: *k, count: 0, done: None, at: At::Start };
                    m.program(&mut q);
                    let (loc, what) = m.done.unwrap();
                    let killed = kill(&q, m.at, witness);
                    out.lock().unwrap().push(Mutant { loc, what, unit: unit_at(p, loc), killed });
                    progress(i + 1, pick.len());
                })
                .unwrap();
        }
    });
    let mut v = out.into_inner().unwrap();
    v.sort_by_key(|m| m.loc);
    (v, total)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 건너뛴 단위는 정말로 변이의 영향을 받지 않는다
    #[test]
    fn unaffected_units_stay_proved() {
        let own = "game \"t\" { screen 64 64 } state { a: int[0 to 9] = 0  b: int[0 to 9] = 0 }
          fn small(x: int[0 to 9]) -> bool = x < 5
          fn tiny(x: int[0 to 9]) -> bool = small(x) and x < 3
          action down() { if a > 0 { a -= 1 } }
          action twice() { do down()  do down() }
          system s writes a { if tiny(a) { a += 1 } }
          system t writes a, b { do twice()  if small(b) { b += 1 } }
          system u writes b { b = 0 }
          start { b = 2 } tick { s t u } draw { }";
        let rules = "intent I \"i\" rule r for I: always tiny(a) or a == 3 rule q for I: always b <= 5";
        let games = [
            (own, rules),
            (include_str!("../template/src/game.moru"), include_str!("../template/spec/spec.moru")),
            (include_str!("../examples/bricks/src/game.moru"), include_str!("../examples/bricks/spec/spec.moru")),
        ];
        let mut skipped = 0;
        for (src, spec) in games {
            let p = crate::check::load(&[("src".into(), src.into(), false), ("spec".into(), spec.into(), true)], &Default::default()).1.ok().unwrap();
            assert!(vc::verify_all(&p).iter().all(|o| o.ok()));
            let mut m = Mutator { left: usize::MAX, count: 0, done: None, at: At::Start };
            m.program(&mut p.clone());
            for left in (0..m.count).step_by(1 + m.count / 150) {
                let mut q = p.clone();
                let mut m = Mutator { left, count: 0, done: None, at: At::Start };
                m.program(&mut q);
                let near = affected(&q, m.at);
                assert!(!near.is_empty() || matches!(m.at, At::Fn(_) | At::Action(_)));
                for u in vc::units(&q) {
                    let ok = vc::verify(&q, u, true).iter().all(|o| o.ok()); // 어떤 변이에도 멈추지 않는다
                    if !near.contains(&u) && !matches!(u, vc::Unit::Draw | vc::Unit::Specs) {
                        skipped += 1;
                        assert!(ok, "{:?} → {u:?}", m.done);
                    }
                }
            }
        }
        assert!(skipped > 200);
    }
}
