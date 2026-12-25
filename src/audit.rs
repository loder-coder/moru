//! 명세 감사: 코드를 일부러 망가뜨려 보고(변이), 명세가 그것을 알아채는지 본다.
//!
//! 약한 계약도 증명은 통과한다. 살아남은 변이는 "이 줄이 틀려도 아무 규칙도 모른다"는 뜻이다.

use crate::code::compile;
use crate::diag::Loc;
use crate::ir::*;
use crate::sim::{self, Trace};
use crate::vc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;
use std::time::Duration;

struct Mutator {
    left: usize,
    count: usize,
    done: Option<(Loc, String)>,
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
            let removable = !matches!(b[i].k, S::Let(..) | S::Assert(_) | S::Assume(..) | S::Play(_) | S::If(..) | S::Match(..) | S::ForPool { .. } | S::ForRange { .. });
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
        self.block(&mut p.start.stmts);
        p.fns.iter_mut().for_each(|f| self.expr(&mut f.body));
        p.actions.iter_mut().for_each(|a| self.block(&mut a.body.stmts));
        p.systems.iter_mut().for_each(|s| self.block(&mut s.body.stmts));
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

fn kill(p: &Program, witness: &[Option<Trace>], seconds: u64) -> Option<String> {
    for u in vc::units(p) {
        if u == vc::Unit::Draw || u == vc::Unit::Specs {
            continue;
        }
        if let Some(o) = vc::verify(p, u, true).into_iter().find(|o| !o.ok()) {
            return Some(match o.rule {
                Some(r) => format!("rule {r}"),
                None => format!("{} {}", o.code, o.unit),
            });
        }
    }
    let c = compile(p, true);
    let mut seen = vec![false; p.rules.len()];
    for i in 0..p.scenarios.len() {
        if sim::scenario(p, &c, i, &mut seen).error.is_some() {
            return Some(format!("scenario {}", p.scenarios[i].name));
        }
    }
    for (g, d) in p.goals.iter().enumerate() {
        let again = witness[g].as_ref().is_some_and(|t| sim::replay(&c, g, d.within, t, &mut seen).is_some());
        if !again && sim::search(p, &c, g, Duration::from_secs(seconds)).0.is_none() {
            return Some(format!("goal {}", d.name));
        }
    }
    None
}

pub fn audit(p: &Program, witness: &[Option<Trace>], max: usize, progress: impl Fn(usize, usize) + Sync) -> (Vec<Mutant>, usize) {
    let mut m = Mutator { left: usize::MAX, count: 0, done: None };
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
                    let mut m = Mutator { left: *k, count: 0, done: None };
                    m.program(&mut q);
                    let (loc, what) = m.done.unwrap();
                    let killed = kill(&q, witness, 2);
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
