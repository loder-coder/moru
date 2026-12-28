//! 검증 조건 생성기: IR을 기호로 실행하면서 "반드시 참이어야 하는 것"(의무)을 만들고 증명을 맡긴다.
//!
//! 이 파일은 신뢰 대상이다 (IR의 의미를 옳게 옮긴다고 믿는다). 그 믿음은 `moru check` 가
//! 같은 의무를 VM에서 실제로도 검사하는 것으로 계속 시험된다 (sim.rs).
//!
//! 귀납: 모든 always/each 규칙은 start 뒤에 성립하고, 규칙이 성립하는 임의의 상태에서
//! 어떤 system을 어떤 입력으로 실행해도 다시 성립한다. 그러므로 영원히 성립한다.

use crate::diag::{Diag, Loc};
use crate::ir::*;
use crate::kernel::{self, negate_le, Lin, Var, F};
use crate::solver::{self, Outcome};
use serde_json::{Map as JMap, Value};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::time::Instant;

const LIMIT: i128 = 1 << 62;

#[derive(Clone, Debug, PartialEq)]
enum V {
    I(Lin),
    B(F),
}

/// 풀 원소 하나의 기호 상태
#[derive(Clone, Debug)]
struct El {
    pool: usize,
    id: Lin,
    alive: F,
    f: Vec<V>,
}

#[derive(Clone, Debug)]
enum Slot {
    None,
    V(V),
    E(El),
}

/// 전역 상태
#[derive(Clone, Debug, PartialEq)]
struct G {
    st: Vec<V>,
    cnt: Vec<Lin>,
    /// 따라가는 합(`Vc::sums`)들의 지금 값
    sum: Vec<Lin>,
}

/// 배열 하나에 대해 아는 것
#[derive(Clone, Debug, Default, PartialEq)]
struct Cells {
    /// 글자가 다른 첨자들이 실제로는 같을 수도 있다
    known: Vec<Known>,
    /// 쓴 적 없는 칸들
    rest: Rest,
}

#[derive(Clone, Debug, PartialEq)]
struct Known {
    at: Lin,
    /// 지금 값
    v: V,
    /// 이 칸에 썼는가. 읽기만 한 칸의 값은 rest에서 다시 얻을 수 있다
    wrote: bool,
}

/// 배열에서 따로 쓴 적 없는 칸들에 대해 아는 것
#[derive(Clone, Debug, Default, PartialEq)]
enum Rest {
    #[default]
    Unknown,
    /// 모두 이 값이다
    All(V),
    /// system이 시작할 때의 값 그대로다
    Old,
}

/// 따라가는 합 하나. 프로그램에 나오는 집계 `count/any/all/sum(... : 본문)` 은 모두 "본문 값의 합"으로 옮긴다
/// (참은 1, 거짓은 0). 본문은 한 자리와 전역 값만 읽으므로(`Program::trackable`), 한 자리가 바뀌면
/// 합은 그 자리의 새 값과 옛 값의 차이만큼 바뀐다.
///
/// 본문을 계산할 수 없는 자리(범위 밖 첨자)가 있어도 "그 자리에서는 어떤 값"으로 본다. 그래서 `term` 은
/// 본문을 계산하며 얻은 전제를 남기지 않는다. 실제로 계산되는 곳에서는 의무(`gather_ok`)로 따로 증명한다.
struct Sum<'a> {
    over: Over,
    slot: usize,
    body: &'a E,
    names: &'a [Local],
    /// 본문 값의 범위
    lo: i128,
    hi: i128,
    reads: Reads,
    text: &'a str,
}

/// 한 실행 경로의 상태
#[derive(Clone)]
struct W {
    g: G,
    cells: Vec<Cells>,
    frames: Vec<Vec<Slot>>,
    facts: Vec<F>,
    /// each 규칙별: 열려 있지 않은 모든 원소가 규칙을 만족한다고 알려진 때의 전역 상태
    snap: Vec<G>,
}

struct VarI {
    lo: i128,
    hi: i128,
    /// 이 변수를 정의하는, 언제나 참인 사실
    defs: Vec<F>,
    /// 표에서 읽은 값이면 표의 내용
    table: Vec<F>,
}

fn yes() -> F {
    F::And(vec![])
}
fn no() -> F {
    F::Or(vec![])
}
fn con(c: i128) -> Lin {
    Lin { t: vec![], c }
}
fn add(a: &Lin, b: &Lin, k: i128) -> Lin {
    let mut t = Vec::with_capacity(a.t.len() + b.t.len());
    let (mut i, mut j) = (0, 0);
    while i < a.t.len() || j < b.t.len() {
        let take_a = j >= b.t.len() || (i < a.t.len() && a.t[i].0 <= b.t[j].0);
        let take_b = i >= a.t.len() || (j < b.t.len() && b.t[j].0 <= a.t[i].0);
        let v = if take_a { a.t[i].0 } else { b.t[j].0 };
        let c = if take_a { a.t[i].1 } else { 0 } + if take_b { k * b.t[j].1 } else { 0 };
        i += take_a as usize;
        j += take_b as usize;
        if c != 0 {
            t.push((v, c));
        }
    }
    Lin { t, c: a.c + k * b.c }
}
fn scale(a: &Lin, k: i128) -> Lin {
    add(&con(0), a, k)
}
fn le(l: Lin) -> F {
    match (l.t.is_empty(), l.c <= 0) {
        (true, true) => yes(),
        (true, false) => no(),
        _ => F::Le(l),
    }
}
/// a <= b
fn leq(a: &Lin, b: &Lin) -> F {
    le(add(a, b, -1))
}
/// a < b
fn lt(a: &Lin, b: &Lin) -> F {
    let mut l = add(a, b, -1);
    l.c += 1;
    le(l)
}
fn and(fs: Vec<F>) -> F {
    let mut v = vec![];
    for f in fs {
        match f {
            F::And(g) => v.extend(g),
            F::Or(ref g) if g.is_empty() => return no(),
            f => v.push(f),
        }
    }
    if v.len() == 1 {
        v.pop().unwrap()
    } else {
        F::And(v)
    }
}
fn or(fs: Vec<F>) -> F {
    let mut v = vec![];
    for f in fs {
        match f {
            F::Or(g) => v.extend(g),
            F::And(ref g) if g.is_empty() => return yes(),
            f => v.push(f),
        }
    }
    if v.len() == 1 {
        v.pop().unwrap()
    } else {
        F::Or(v)
    }
}
fn not(f: &F) -> F {
    match f {
        F::Le(l) => F::Le(negate_le(l)),
        F::And(v) => or(v.iter().map(not).collect()),
        F::Or(v) => and(v.iter().map(not).collect()),
    }
}
fn eq(a: &Lin, b: &Lin) -> F {
    and(vec![leq(a, b), leq(b, a)])
}
fn iff(a: &F, b: &F) -> F {
    if a == b {
        return yes();
    }
    or(vec![and(vec![a.clone(), b.clone()]), and(vec![not(a), not(b)])])
}
fn same(a: &V, b: &V) -> F {
    match (a, b) {
        (V::I(a), V::I(b)) => eq(a, b),
        (V::B(a), V::B(b)) => iff(a, b),
        _ => no(),
    }
}
fn is_true(f: &F) -> bool {
    matches!(f, F::And(v) if v.is_empty())
}
fn is_false(f: &F) -> bool {
    matches!(f, F::Or(v) if v.is_empty())
}
fn vars_of(f: &F, out: &mut HashSet<Var>) {
    match f {
        F::Le(l) => out.extend(l.t.iter().map(|x| x.0)),
        F::And(v) | F::Or(v) => v.iter().for_each(|g| vars_of(g, out)),
    }
}
fn touches(f: &F, set: &HashSet<Var>) -> bool {
    match f {
        F::Le(l) => l.t.iter().any(|x| set.contains(&x.0)),
        F::And(v) | F::Or(v) => v.iter().any(|g| touches(g, set)),
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Status {
    Proved { nodes: usize },
    Failed,
    Unknown(String),
}

#[derive(Clone, Debug)]
pub struct Obl {
    pub code: &'static str,
    pub loc: Loc,
    pub what: String,
    pub unit: String,
    /// 이 의무가 지키는 규칙
    pub rule: Option<String>,
    pub status: Status,
    pub counterexample: Option<Value>,
}

impl Obl {
    pub fn ok(&self) -> bool {
        matches!(self.status, Status::Proved { .. })
    }
    pub fn diag(&self) -> Diag {
        let m = match &self.status {
            Status::Unknown(w) => format!("{} — 증명을 끝내지 못함 ({w})", self.what),
            _ => self.what.clone(),
        };
        let mut d = Diag::new(self.code, self.loc, m).hint(crate::help::hint(if let Status::Unknown(_) = self.status { "V00" } else { self.code }));
        d.context = Some(self.unit.clone());
        d.counterexample = self.counterexample.clone();
        d
    }
}

enum Pr {
    Proved(usize),
    Fail(HashMap<Var, i128>, HashSet<Var>),
    Unknown(String),
}

#[derive(Default)]
struct Mods {
    states: BTreeSet<usize>,
    locals: BTreeSet<usize>,
    fields: BTreeSet<(usize, usize)>,
    kills: BTreeSet<usize>,
    cnts: BTreeSet<usize>,
    arrays: BTreeSet<usize>,
}

impl Mods {
    /// 이것들이 바뀔 때 합 s가 달라질 수 있는가
    fn moves(&self, s: &Sum) -> bool {
        let meet = |a: &BTreeSet<usize>, b: &BTreeSet<usize>| !a.is_disjoint(b);
        meet(&self.states, &s.reads.states)
            || meet(&self.cnts, &s.reads.cnts)
            || meet(&self.arrays, &s.reads.arrays)
            || matches!(s.over, Over::Pool(q) if self.cnts.contains(&q) || self.fields.iter().any(|f| f.0 == q))
    }
}

/// 루프 불변식 후보
#[derive(Clone, Debug)]
enum Cand {
    Rule(usize),
    /// 바깥에서 열린 원소가 each 규칙을 지킨다: (규칙, 프레임, 슬롯)
    Open(usize, usize, usize),
    /// 전역 상태가 루프 전보다 작지 않다(true) / 크지 않다(false)
    State(usize, bool),
    Local(usize, bool),
    Count(usize, bool),
    Sum(usize, bool),
    Field(usize, usize, usize, bool),
    /// 반복 전에 알던 칸 하나의 값이 그대로다: (배열, 첨자)
    Cell(usize, Lin),
}

enum Head<'a> {
    Pool(usize, usize),
    Range(usize, &'a E, &'a E),
}

/// 표의 창(x0, y0, x1, y1 포함)을 같은 값의 사각형들로 덮는다. 겹쳐도 된다.
fn tiles(cells: &[i64], w: usize, win: (usize, usize, usize, usize)) -> Vec<(i64, (usize, usize, usize, usize))> {
    let (x0, y0, x1, y1) = win;
    let mut done = vec![false; cells.len()];
    let mut out = vec![];
    for y in y0..=y1 {
        for x in x0..=x1 {
            if done[y * w + x] {
                continue;
            }
            let c = cells[y * w + x];
            let all = |a: usize, b: usize, p: usize, q: usize| (b..=q).all(|j| (a..=p).all(|i| cells[j * w + i] == c));
            let grow = |wide: bool| {
                let (mut a, mut b, mut p, mut q) = (x, y, x, y);
                for across in [wide, !wide] {
                    if across {
                        while a > x0 && all(a - 1, b, a - 1, q) {
                            a -= 1;
                        }
                        while p < x1 && all(p + 1, b, p + 1, q) {
                            p += 1;
                        }
                    } else {
                        while b > y0 && all(a, b - 1, p, b - 1) {
                            b -= 1;
                        }
                        while q < y1 && all(a, q + 1, p, q + 1) {
                            q += 1;
                        }
                    }
                }
                (a, b, p, q)
            };
            let area = |r: &(usize, usize, usize, usize)| (r.2 - r.0 + 1) * (r.3 - r.1 + 1);
            let (r, s) = (grow(true), grow(false));
            let r = if area(&r) >= area(&s) { r } else { s };
            for j in r.1..=r.3 {
                done[j * w + r.0..=j * w + r.2].fill(true);
            }
            out.push((c, r));
        }
    }
    out
}

/// 의무 하나에 들일 계산량. 시간으로 끊으면 바쁜 컴퓨터에서 판정이 달라진다.
const WORK: u64 = 200_000_000;

struct Vc<'a> {
    p: &'a Program,
    vars: Vec<VarI>,
    // 순서가 있는 표여야 한다. 도는 순서가 실행마다 다르면 판정도 실행마다 달라진다
    products: BTreeMap<(Lin, Lin), Lin>,
    quotients: BTreeMap<(Lin, Lin), Lin>,
    reads: Vec<(usize, Lin, Lin, V)>,
    inputs: Vec<(String, V)>,
    old: G,
    in_old: bool,
    unit: String,
    via: Vec<String>,
    names: Vec<&'a [Local]>,
    out: Vec<Obl>,
    /// 0보다 크면 의무를 기록하지 않는다 (불변식 추론, 이미 검증된 fn 안)
    dry: usize,
    each: Vec<usize>,
    sums: Vec<Sum<'a>>,
    /// 식 속의 집계(주소) → 합의 번호
    sum_of: HashMap<*const Agg, usize>,
    bits: Vec<(F, Lin)>,
    use_step: bool,
    stop: bool,
    halted: bool,
}

impl<'a> Vc<'a> {
    /// body, own: 이 단위가 실행하는 문장과 식 (그 지역 이름과 함께)
    fn new(p: &'a Program, unit: String, stop: bool, body: Option<&'a Body>, own: &[(&'a [Local], &'a E)]) -> Vc<'a> {
        let mut v = Vc::empty(p, unit, stop);
        p.rules.iter().for_each(|r| v.collect(&r.locals, &r.e));
        for f in &p.fns {
            [&f.body].into_iter().chain(&f.requires).chain(&f.ensures).for_each(|e| v.collect(&f.locals, e));
        }
        for a in &p.actions {
            a.requires.iter().for_each(|e| v.collect(&a.body.locals, e));
        }
        for b in p.actions.iter().map(|a| &a.body).chain(body) {
            exprs(&b.stmts, &mut |e| v.collect(&b.locals, e));
        }
        own.iter().for_each(|(l, e)| v.collect(l, e));
        v
    }

    /// 식 속의 집계 가운데 따라갈 수 있는 것을 등록한다. 본문이 같은 것은 번호도 같다.
    fn collect(&mut self, names: &'a [Local], e: &'a E) {
        e.walk(&mut |x| {
            let K::Agg(a) = &x.k else { return };
            if self.p.trackable(a).is_err() {
                return;
            }
            let k = self.sums.iter().position(|s| s.over == a.over && same_body(s.body, s.slot, &a.body, a.slot));
            let k = k.unwrap_or_else(|| {
                let mut at = vec![(0, 0); names.len()];
                if let Over::Range(lo, hi) = a.over {
                    at[a.slot] = (lo as i128, hi as i128);
                }
                let (lo, hi) = if a.how == How::Sum { bounds(self.p, &a.body, &at, names) } else { (0, 1) };
                self.sums.push(Sum { over: a.over, slot: a.slot, body: &a.body, names, lo, hi, reads: self.p.reads(&a.body), text: &a.text });
                self.sums.len() - 1
            });
            self.sum_of.insert(&**a, k);
        });
    }

    fn empty(p: &'a Program, unit: String, stop: bool) -> Vc<'a> {
        let each = (0..p.rules.len()).filter(|i| matches!(p.rules[*i].kind, RuleKind::Each(_))).collect();
        Vc {
            p,
            vars: vec![],
            products: BTreeMap::new(),
            quotients: BTreeMap::new(),
            reads: vec![],
            inputs: vec![],
            old: G { st: vec![], cnt: vec![], sum: vec![] },
            in_old: false,
            unit,
            via: vec![],
            names: vec![],
            out: vec![],
            dry: 0,
            each,
            sums: vec![],
            sum_of: HashMap::new(),
            bits: vec![],
            use_step: false,
            stop,
            halted: false,
        }
    }

    // ── 변수 ──
    fn fresh(&mut self, lo: i128, hi: i128) -> Lin {
        if lo >= hi {
            return con(lo);
        }
        self.vars.push(VarI { lo, hi, defs: vec![], table: vec![] });
        Lin { t: vec![(self.vars.len() as Var - 1, 1)], c: 0 }
    }
    fn define(&mut self, v: &Lin, f: F) {
        if let [(x, 1)] = v.t[..] {
            self.vars[x as usize].defs.push(f);
        }
    }
    fn flag(&mut self) -> F {
        let v = self.fresh(0, 1);
        F::Le(Lin { t: vec![(v.t[0].0, -1)], c: 1 })
    }
    fn typed(&mut self, t: &Ty) -> V {
        match t.kind {
            Kind::Bool => V::B(self.flag()),
            _ => V::I(self.fresh(t.lo as i128, t.hi as i128)),
        }
    }
    fn range(&self, l: &Lin) -> (i128, i128) {
        let (mut lo, mut hi) = (l.c, l.c);
        for (v, a) in &l.t {
            let x = &self.vars[*v as usize];
            let (p, q) = (a * x.lo, a * x.hi);
            lo += p.min(q);
            hi += p.max(q);
        }
        (lo, hi)
    }
    fn world(&mut self) -> W {
        let st = self.p.states.iter().map(|s| s.ty).collect::<Vec<_>>().iter().map(|t| self.typed(t)).collect();
        let caps: Vec<i128> = self.p.pools.iter().map(|p| p.cap as i128).collect();
        let cnt = caps.into_iter().map(|c| self.fresh(0, c)).collect();
        let mut w = self.world_at(G { st, cnt, sum: vec![con(0); self.sums.len()] });
        for k in 0..self.sums.len() {
            w.g.sum[k] = self.any_sum(&mut w, k);
        }
        self.old = w.g.clone();
        w.snap.fill(w.g.clone());
        w
    }
    fn world_at(&mut self, g: G) -> W {
        self.old = g.clone();
        W { snap: vec![g.clone(); self.each.len()], g, cells: vec![Cells::default(); self.p.arrays.len()], frames: vec![], facts: vec![] }
    }
    fn enter(&mut self, w: &mut W, locals: &'a [Local]) {
        w.frames.push(vec![Slot::None; locals.len()]);
        self.names.push(locals);
    }
    fn leave(&mut self, w: &mut W) {
        w.frames.pop();
        self.names.pop();
    }

    // ── 증명 ──
    fn prove(&self, facts: &[F], goal: &F) -> Pr {
        let neg = not(goal);
        let mut work = WORK;
        let mut near = HashSet::new();
        let mut unknown = None;
        let mut last = (usize::MAX, false);
        // 표의 내용은 절이 많으므로, 먼저 "같은 칸은 같은 값"만으로 풀어 본다
        for (round, tables) in [(0, false), (1, false), (2, false), (0, true), (1, true), (2, true), (3, true)] {
            let hops = [1, 3, usize::MAX, usize::MAX][round];
            let everything = round == 3;
            let mut set = HashSet::new();
            vars_of(&neg, &mut set);
            let mut chosen = vec![everything; facts.len()];
            if everything {
                facts.iter().for_each(|f| vars_of(f, &mut set));
            }
            self.close_defs(&mut set);
            for _ in 0..if everything { 0 } else { hops } {
                let before = (set.len(), chosen.iter().filter(|c| **c).count());
                let picks: Vec<usize> = (0..facts.len()).filter(|i| !chosen[*i] && touches(&facts[*i], &set)).collect();
                for i in picks {
                    chosen[i] = true;
                    vars_of(&facts[i], &mut set);
                }
                self.close_defs(&mut set);
                if before == (set.len(), chosen.iter().filter(|c| **c).count()) {
                    break;
                }
            }
            if round <= 1 {
                near = set.clone();
            }
            let count = chosen.iter().filter(|c| **c).count();
            let whole = tables || set.iter().all(|v| self.vars[*v as usize].table.is_empty());
            if (count, whole) == last {
                continue; // 지난 단계와 같은 문제
            }
            last = (count, whole);
            let mut hyps = vec![neg.clone()];
            hyps.extend(facts.iter().zip(&chosen).filter(|x| *x.1).map(|x| x.0.clone()));
            hyps.extend(self.congruence(&set));
            let mut order: Vec<Var> = set.into_iter().collect();
            order.sort_unstable();
            for v in order {
                let x = &self.vars[v as usize];
                hyps.push(F::Le(Lin { t: vec![(v, 1)], c: -x.hi }));
                hyps.push(F::Le(Lin { t: vec![(v, -1)], c: x.lo }));
                hyps.extend(x.defs.iter().cloned());
                if tables {
                    hyps.extend(x.table.iter().cloned());
                }
            }
            let began = Instant::now();
            let got = solver::refute(&hyps, [300, 2000, 20_000, 20_000][round], &mut work);
            if std::env::var("MORU_SLOW").is_ok() && began.elapsed().as_millis() > 200 {
                let r = match &got {
                    Outcome::Proved(_) => "증명",
                    Outcome::Counter(_) => "반례",
                    Outcome::Unknown(w) => w,
                };
                eprintln!("{:?} 계산량 {} {} dry={} round={round} tables={tables} hyps={} {r}", began.elapsed(), WORK - work, self.unit, self.dry, hyps.len());
            }
            match got {
                Outcome::Proved(proof) => match kernel::check(&hyps, &proof) {
                    Ok(()) => return Pr::Proved(proof.size()),
                    Err(e) => return Pr::Unknown(format!("커널이 증명서를 거부: {e}")),
                },
                Outcome::Counter(m) => {
                    unknown = None;
                    if whole && (count == facts.len() || round == 3) {
                        return Pr::Fail(m, near);
                    }
                    let _ = m;
                }
                Outcome::Unknown(why) => unknown = Some(why.to_string()),
            }
        }
        match unknown {
            Some(w) => Pr::Unknown(w),
            None => Pr::Fail(HashMap::new(), near),
        }
    }

    /// 같은 수로 나눈 몫은 나뉘는 수의 순서를 따르고, 같은 표의 같은 칸은 값이 같다.
    fn congruence(&self, set: &HashSet<Var>) -> Vec<F> {
        let has = |v: &V| match v {
            V::I(l) => l.t.iter().any(|t| set.contains(&t.0)),
            V::B(f) => touches(f, set),
        };
        let mut out = vec![];
        let q: Vec<_> = self.quotients.iter().filter(|q| q.0 .1.t.is_empty() && has(&V::I(q.1.clone()))).collect();
        for (i, ((a, k), p)) in q.iter().enumerate() {
            for ((b, m), r) in &q[..i] {
                if k == m {
                    out.push(or(vec![lt(b, a), leq(p, r)]));
                    out.push(or(vec![lt(a, b), leq(r, p)]));
                }
            }
        }
        let t: Vec<_> = self.reads.iter().filter(|r| has(&r.3)).collect();
        for (i, a) in t.iter().enumerate() {
            for b in t[..i].iter().filter(|b| a.0 == b.0) {
                out.push(or(vec![lt(&a.1, &b.1), lt(&b.1, &a.1), lt(&a.2, &b.2), lt(&b.2, &a.2), same(&a.3, &b.3)]));
            }
        }
        out.retain(|f| !is_true(f));
        out
    }

    fn close_defs(&self, set: &mut HashSet<Var>) {
        let mut todo: Vec<Var> = set.iter().copied().collect();
        while let Some(v) = todo.pop() {
            for d in self.vars[v as usize].defs.iter().chain(&self.vars[v as usize].table) {
                let mut s = HashSet::new();
                vars_of(d, &mut s);
                for x in s {
                    if set.insert(x) {
                        todo.push(x);
                    }
                }
            }
        }
    }

    fn holds(&self, w: &W, goal: &F) -> bool {
        is_true(goal) || matches!(self.prove(&w.facts, goal), Pr::Proved(_))
    }

    /// 의무: goal을 증명하고, 그 뒤로는 사실로 쓴다.
    fn oblige(&mut self, w: &mut W, goal: F, code: &'static str, loc: Loc, what: impl FnOnce() -> String, rule: Option<usize>) {
        if self.dry == 0 && !self.halted {
            let (status, model) = if is_true(&goal) {
                (Status::Proved { nodes: 0 }, None)
            } else {
                match self.prove(&w.facts, &goal) {
                    Pr::Proved(nodes) => (Status::Proved { nodes }, None),
                    Pr::Fail(m, near) => (Status::Failed, Some((m, near))),
                    Pr::Unknown(why) => (Status::Unknown(why), None),
                }
            };
            let ok = matches!(status, Status::Proved { .. });
            let unit = if self.via.is_empty() { self.unit.clone() } else { format!("{} → {}", self.unit, self.via.join(" → ")) };
            let counterexample = model.map(|(m, near)| self.explain(w, &m, &near));
            self.out.push(Obl { code, loc, what: what(), unit, rule: rule.map(|r| self.p.rules[r].name.clone()), status, counterexample });
            if !ok && self.stop {
                self.halted = true;
            }
        }
        if !is_true(&goal) {
            w.facts.push(goal);
        }
    }

    /// 반례를 이름으로 옮긴다.
    fn explain(&self, w: &W, m: &HashMap<Var, i128>, near: &HashSet<Var>) -> Value {
        let val = |v: Var| {
            let x = &self.vars[v as usize];
            m.get(&v).copied().unwrap_or(if x.lo <= 0 && x.hi >= 0 { 0 } else { x.lo })
        };
        let lin = |l: &Lin| l.t.iter().map(|(v, a)| a * val(*v)).sum::<i128>() + l.c;
        fn truth(f: &F, lin: &dyn Fn(&Lin) -> i128) -> bool {
            match f {
                F::Le(l) => lin(l) <= 0,
                F::And(v) => v.iter().all(|g| truth(g, lin)),
                F::Or(v) => v.iter().any(|g| truth(g, lin)),
            }
        }
        let relevant = |v: &V| match v {
            V::I(l) => l.t.iter().any(|x| near.contains(&x.0)),
            V::B(f) => touches(f, near),
        };
        let show = |k: Kind, v: &V| match v {
            V::I(l) => self.p.show(k, lin(l) as i64),
            V::B(f) => truth(f, &lin).into(),
        };
        let (mut before, mut now, mut local, mut input) = (JMap::new(), JMap::new(), JMap::new(), JMap::new());
        for (i, s) in self.p.states.iter().enumerate().filter(|s| !made(&s.1.name)) {
            let (a, b) = (&self.old.st[i], &w.g.st[i]);
            if relevant(a) || relevant(b) || a != b {
                before.insert(s.name.clone(), show(s.ty.kind, a));
                if a != b {
                    now.insert(s.name.clone(), show(s.ty.kind, b));
                }
            }
        }
        for (i, s) in self.p.pools.iter().enumerate() {
            let (a, b) = (&self.old.cnt[i], &w.g.cnt[i]);
            if relevant(&V::I(a.clone())) || a != b {
                before.insert(format!("count({})", s.name), (lin(a) as i64).into());
                if a != b {
                    now.insert(format!("count({})", s.name), (lin(b) as i64).into());
                }
            }
        }
        for (i, s) in self.sums.iter().enumerate() {
            let (a, b) = (&self.old.sum[i], &w.g.sum[i]);
            if relevant(&V::I(a.clone())) || relevant(&V::I(b.clone())) {
                // any/all/count는 모두 "본문이 참인 자리의 수"로 보여 준다
                let name = match s.text.find('(') {
                    Some(at) if s.lo == 0 && s.hi == 1 => format!("count{}", &s.text[at..]),
                    _ => s.text.to_string(),
                };
                before.insert(name.clone(), (lin(a) as i64).into());
                if a != b {
                    now.insert(name, (lin(b) as i64).into());
                }
            }
        }
        for (d, c) in self.p.arrays.iter().zip(&w.cells) {
            for Known { at: i, v, .. } in c.known.iter().filter(|x| relevant(&x.v)) {
                local.insert(format!("{}[{}]", d.name, lin(i)), show(d.ty.kind, v));
            }
        }
        for (frame, names) in w.frames.iter().zip(&self.names) {
            for (slot, l) in frame.iter().zip(names.iter()) {
                match slot {
                    Slot::V(v) => {
                        local.insert(l.name.clone(), show(l.ty.map_or(Kind::Int, |t| t.kind), v));
                    }
                    Slot::E(e) => {
                        let mut o = JMap::new();
                        o.insert("alive".into(), truth(&e.alive, &lin).into());
                        for (v, d) in e.f.iter().zip(&self.p.pools[e.pool].fields).filter(|x| !made(&x.1 .0)) {
                            o.insert(d.0.clone(), show(d.1.kind, v));
                        }
                        local.insert(l.name.clone(), o.into());
                    }
                    Slot::None => {}
                }
            }
        }
        for (n, v) in &self.inputs {
            if relevant(v) && *v != V::B(no()) {
                input.insert(n.clone(), show(if matches!(v, V::B(_)) { Kind::Bool } else { Kind::Int }, v));
            }
        }
        let mut o = JMap::new();
        for (n, m) in [("before", before), ("changed_to", now), ("locals", local), ("input", input)] {
            if !m.is_empty() {
                o.insert(n.into(), m.into());
            }
        }
        o.into()
    }

    // ── 식 ──
    fn int(&mut self, w: &mut W, e: &'a E) -> Lin {
        match self.ev(w, e) {
            V::I(l) => l,
            V::B(_) => con(0),
        }
    }
    fn bool(&mut self, w: &mut W, e: &'a E) -> F {
        match self.ev(w, e) {
            V::B(f) => f,
            V::I(_) => no(),
        }
    }
    /// 조건 c가 참일 때만 계산되는 식. 새로 생긴 사실을 따로 돌려준다.
    fn guarded(&mut self, w: &mut W, c: &F, e: &'a E) -> (V, Vec<F>) {
        let n = w.facts.len();
        w.facts.push(c.clone());
        let v = self.ev(w, e);
        let mut extra = w.facts.split_off(n);
        extra.remove(0);
        (v, extra)
    }

    fn input(&mut self, name: String, make: impl FnOnce(&mut Self) -> V) -> V {
        if let Some(x) = self.inputs.iter().find(|x| x.0 == name) {
            return x.1.clone();
        }
        let v = make(self);
        self.inputs.push((name, v.clone()));
        v
    }

    fn big(&mut self, w: &mut W, l: Lin, loc: Loc) -> V {
        let (lo, hi) = self.range(&l);
        if lo < -LIMIT || hi > LIMIT {
            let g = and(vec![leq(&con(-LIMIT), &l), leq(&l, &con(LIMIT))]);
            self.oblige(w, g, "V04", loc, || "계산 중간값이 64비트를 넘을 수 있음".into(), None);
        }
        V::I(l)
    }

    fn product(&mut self, a: &Lin, b: &Lin) -> Lin {
        if a.t.is_empty() {
            return scale(b, a.c);
        }
        if b.t.is_empty() {
            return scale(a, b.c);
        }
        let key = if a <= b { (a.clone(), b.clone()) } else { (b.clone(), a.clone()) };
        if let Some(v) = self.products.get(&key) {
            return v.clone();
        }
        let ((al, ah), (bl, bh)) = (self.range(a), self.range(b));
        let (mut lo, hi) = mul_range((al, ah), (bl, bh));
        if a == b {
            lo = lo.max(0);
        }
        let v = self.fresh(lo, hi);
        // 곱을 감싸는 네 평면: (a-al)(b-bl) >= 0 등
        let plane = |x: i128, y: i128| add(&add(&scale(a, y), b, x), &con(x * y), -1); // y·a + x·b - x·y
        let fs = and(vec![leq(&plane(al, bl), &v), leq(&plane(ah, bh), &v), leq(&v, &plane(al, bh)), leq(&v, &plane(ah, bl))]);
        self.define(&v, fs);
        self.products.insert(key, v.clone());
        v
    }

    /// 바닥 나눗셈. b >= 1 은 이미 의무로 확인했다.
    fn quotient(&mut self, a: &Lin, b: &Lin) -> Lin {
        let key = (a.clone(), b.clone());
        if let Some(q) = self.quotients.get(&key) {
            return q.clone();
        }
        let (ra, rb) = (self.range(a), self.range(b));
        let (lo, hi) = div_range(ra, rb);
        let q = self.fresh(lo, hi);
        if b.t.is_empty() && b.c >= 1 {
            // b·q <= a <= b·q + b-1
            let bq = scale(&q, b.c);
            let f = and(vec![leq(&bq, a), leq(a, &add(&bq, &con(b.c - 1), 1))]);
            self.define(&q, f);
        } else {
            let f = or(vec![lt(a, &con(0)), and(vec![leq(&con(0), &q), leq(&q, a)])]);
            self.define(&q, f);
        }
        self.quotients.insert(key, q.clone());
        q
    }

    /// 바뀌지 않는 표의 (x, y) 칸. 첨자가 표 안이라는 것은 이미 의무로 확인했다.
    fn table(&mut self, x: &Lin, y: &Lin, w: usize, cells: &[i64]) -> Lin {
        let h = cells.len() / w;
        let clip = |r: (i128, i128), n: usize| (r.0.max(0) as usize, r.1.min(n as i128 - 1));
        let ((x0, x1), (y0, y1)) = (clip(self.range(x), w), clip(self.range(y), h));
        // 범위가 표와 만나지 않으면(의무가 이미 실패한 경우) 표 전체를 본다
        let (x0, x1) = if x0 as i128 <= x1 { (x0, x1 as usize) } else { (0, w - 1) };
        let (y0, y1) = if y0 as i128 <= y1 { (y0, y1 as usize) } else { (0, h - 1) };
        let rects = tiles(cells, w, (x0, y0, x1, y1));
        let lo = rects.iter().map(|r| r.0).min().unwrap() as i128;
        let hi = rects.iter().map(|r| r.0).max().unwrap() as i128;
        let v = self.fresh(lo, hi);
        for (c, (a, b, p, q)) in rects {
            let mut f = vec![];
            for (l, from, to, min, max) in [(x, a, p, x0, x1), (y, b, q, y0, y1)] {
                if from > min {
                    f.push(lt(l, &con(from as i128)));
                }
                if to < max {
                    f.push(lt(&con(to as i128), l));
                }
            }
            f.push(eq(&v, &con(c as i128)));
            if let [(n, 1)] = v.t[..] {
                self.vars[n as usize].table.push(or(f));
            }
        }
        v
    }

    fn extreme(&mut self, a: Lin, b: Lin, max: bool) -> Lin {
        let (ra, rb) = (self.range(&a), self.range(&b));
        if ra.0 >= rb.1 {
            return if max { a } else { b };
        }
        if rb.0 >= ra.1 {
            return if max { b } else { a };
        }
        let v = if max { self.fresh(ra.0.max(rb.0), ra.1.max(rb.1)) } else { self.fresh(ra.0.min(rb.0), ra.1.min(rb.1)) };
        let f = if max { and(vec![leq(&a, &v), leq(&b, &v), or(vec![leq(&v, &a), leq(&v, &b)])]) } else { and(vec![leq(&v, &a), leq(&v, &b), or(vec![leq(&a, &v), leq(&b, &v)])]) };
        self.define(&v, f);
        v
    }

    fn in_type(&self, v: &V, t: &Ty) -> F {
        match v {
            V::I(l) if t.kind == Kind::Int => and(vec![leq(&con(t.lo as i128), l), leq(l, &con(t.hi as i128))]),
            _ => yes(),
        }
    }

    /// 타입 범위 의무를 지고, 범위가 좁혀진 값을 돌려준다.
    fn fit(&mut self, w: &mut W, v: V, t: &Ty, loc: Loc, name: &str) -> V {
        if t.kind != Kind::Int {
            return v;
        }
        let g = self.in_type(&v, t);
        self.oblige(w, g, "V01", loc, || format!("`{name}` 이(가) 범위 {} to {} 을(를) 벗어날 수 있음", t.lo, t.hi), None);
        let V::I(l) = &v else { return v };
        let (lo, hi) = self.range(l);
        if l.t.is_empty() || (lo >= t.lo as i128 && hi <= t.hi as i128) {
            return v;
        }
        let x = self.fresh(lo.max(t.lo as i128), hi.min(t.hi as i128));
        w.facts.push(eq(&x, l));
        V::I(x)
    }

    fn ev(&mut self, w: &mut W, e: &'a E) -> V {
        let loc = e.loc;
        let elem = |w: &W, s: usize| match &w.frames.last().unwrap()[s] {
            Slot::E(e) => e.clone(),
            _ => unreachable!("원소 슬롯"),
        };
        match &e.k {
            K::Lit(n) => match e.kind {
                Kind::Bool => V::B(if *n != 0 { yes() } else { no() }),
                _ => V::I(con(*n as i128)),
            },
            K::State(i) => if self.in_old { &self.old } else { &w.g }.st[*i].clone(),
            K::Count(i) => V::I(if self.in_old { &self.old } else { &w.g }.cnt[*i].clone()),
            K::Local(i) => match &w.frames.last().unwrap()[*i] {
                Slot::V(v) => v.clone(),
                _ => unreachable!("지역 슬롯"),
            },
            K::Field(s, f) => elem(w, *s).f[*f].clone(),
            K::Alive(s) => V::B(elem(w, *s).alive),
            K::Id(s) => V::I(elem(w, *s).id),
            K::Arr(a, i) => {
                let i = self.int(w, i);
                let d = &self.p.arrays[*a];
                let n = d.init.len() as i128;
                let g = and(vec![leq(&con(0), &i), lt(&i, &con(n))]);
                self.oblige(w, g, "V02", loc, || format!("`{}` 의 첨자가 0 to {} 을(를) 벗어날 수 있음", d.name, n - 1), None);
                if d.konst && i.t.is_empty() && (0..n).contains(&i.c) {
                    let v = d.init[i.c as usize];
                    return if d.ty.kind == Kind::Bool { V::B(if v != 0 { yes() } else { no() }) } else { V::I(con(v as i128)) };
                }
                if d.konst {
                    if let Some(x) = self.reads.iter().find(|x| x.0 == *a && x.1 == i) {
                        return x.3.clone();
                    }
                    let l = self.table(&i, &con(0), d.init.len(), &d.init);
                    let v = if d.ty.kind == Kind::Bool { V::B(leq(&con(1), &l)) } else { V::I(l) };
                    self.reads.push((*a, i, con(0), v.clone()));
                    return v;
                }
                if self.in_old {
                    self.old_cell(*a, &i)
                } else {
                    self.cell(w, *a, &i)
                }
            }
            K::Map(m, x, y) => {
                let (x, y) = (self.int(w, x), self.int(w, y));
                let d = &self.p.maps[*m];
                let g = and(vec![leq(&con(0), &x), lt(&x, &con(d.w as i128)), leq(&con(0), &y), lt(&y, &con(d.h as i128))]);
                self.oblige(w, g, "V02", loc, || format!("`{}` 의 좌표가 {}x{} 밖일 수 있음", d.name, d.w, d.h), None);
                if x.t.is_empty() && y.t.is_empty() {
                    if let Some(c) = d.cells.get((y.c * d.w as i128 + x.c) as usize) {
                        return V::I(con(*c as i128));
                    }
                }
                let key = self.p.arrays.len() + m;
                if let Some(r) = self.reads.iter().find(|r| r.0 == key && r.1 == x && r.2 == y) {
                    return r.3.clone();
                }
                let v = V::I(self.table(&x, &y, d.w as usize, &d.cells));
                self.reads.push((key, x, y, v.clone()));
                v
            }
            K::Playing(_) => V::B(self.flag()),
            K::Held(k) => self.input(format!("held(Key.{})", KEYS[*k as usize]), |s| V::B(s.flag())),
            K::Pressed(k) => {
                let held = self.input(format!("held(Key.{})", KEYS[*k as usize]), |s| V::B(s.flag()));
                let edge = self.input(format!("새로 누름(Key.{})", KEYS[*k as usize]), |s| V::B(s.flag()));
                match (held, edge) {
                    (V::B(a), V::B(b)) => V::B(and(vec![a, b])),
                    _ => unreachable!(),
                }
            }
            K::MouseX => {
                let n = self.p.w as i128 - 1;
                self.input("mouse_x".into(), |s| V::I(s.fresh(0, n)))
            }
            K::MouseY => {
                let n = self.p.h as i128 - 1;
                self.input("mouse_y".into(), |s| V::I(s.fresh(0, n)))
            }
            K::Not(a) => {
                let f = self.bool(w, a);
                V::B(not(&f))
            }
            K::Neg(a) => {
                let a = self.int(w, a);
                V::I(scale(&a, -1))
            }
            K::Abs(a) => {
                let a = self.int(w, a);
                let n = scale(&a, -1);
                V::I(self.extreme(a, n, true))
            }
            K::Min(a, b) | K::Max(a, b) => {
                let (a, b) = (self.int(w, a), self.int(w, b));
                V::I(self.extreme(a, b, matches!(e.k, K::Max(..))))
            }
            K::If(c, a, b) => {
                let c = self.bool(w, c);
                if is_true(&c) {
                    return self.ev(w, a);
                }
                if is_false(&c) {
                    return self.ev(w, b);
                }
                let nc = not(&c);
                let (x, mut fx) = self.guarded(w, &c, a);
                let (y, mut fy) = self.guarded(w, &nc, b);
                if x == y && fx.is_empty() && fy.is_empty() {
                    return x;
                }
                let plain = fx.is_empty() && fy.is_empty();
                fx.insert(0, c);
                fy.insert(0, nc);
                match (x, y) {
                    (V::I(x), V::I(y)) => {
                        let (rx, ry) = (self.range(&x), self.range(&y));
                        let v = self.fresh(rx.0.min(ry.0), rx.1.max(ry.1));
                        fx.push(eq(&v, &x));
                        fy.push(eq(&v, &y));
                        let f = or(vec![and(fx), and(fy)]);
                        if plain {
                            self.define(&v, f);
                        } else {
                            w.facts.push(f);
                        }
                        V::I(v)
                    }
                    (V::B(x), V::B(y)) => {
                        if !plain {
                            w.facts.push(or(vec![and(fx.clone()), and(fy.clone())]));
                        }
                        V::B(or(vec![and(vec![fx[0].clone(), x]), and(vec![fy[0].clone(), y])]))
                    }
                    _ => unreachable!("타입 검사됨"),
                }
            }
            K::Bin(op @ (Op::And | Op::Or | Op::Implies), a, b) => {
                let a = self.bool(w, a);
                // 왼쪽이 결과를 정하지 못할 때만 오른쪽을 계산한다
                let c = if *op == Op::Or { not(&a) } else { a.clone() };
                if is_false(&c) {
                    return V::B(if *op == Op::And { no() } else { yes() });
                }
                let (b, extra) = self.guarded(w, &c, b);
                if !extra.is_empty() {
                    w.facts.push(or(vec![not(&c), and(extra)]));
                }
                let V::B(b) = b else { unreachable!() };
                V::B(match op {
                    Op::And => and(vec![a, b]),
                    Op::Or => or(vec![a, b]),
                    _ => or(vec![not(&a), b]),
                })
            }
            K::Bin(op, a, b) => {
                let (a, b) = (self.ev(w, a), self.ev(w, b));
                if let (Op::Eq | Op::Ne, V::B(_), V::B(_)) = (op, &a, &b) {
                    let f = same(&a, &b);
                    return V::B(if *op == Op::Eq { f } else { not(&f) });
                }
                let (V::I(a), V::I(b)) = (a, b) else { unreachable!("타입 검사됨") };
                match op {
                    Op::Add => self.big(w, add(&a, &b, 1), loc),
                    Op::Sub => self.big(w, add(&a, &b, -1), loc),
                    Op::Mul => {
                        let l = self.product(&a, &b);
                        self.big(w, l, loc)
                    }
                    Op::Div | Op::Mod => {
                        let g = leq(&con(1), &b);
                        self.oblige(w, g, "V03", loc, || "나누는 수가 1보다 작을 수 있음".into(), None);
                        let b = if b.t.is_empty() && b.c < 1 { con(1) } else { b };
                        let q = self.quotient(&a, &b);
                        if *op == Op::Div {
                            return V::I(q);
                        }
                        if b.t.is_empty() {
                            return V::I(add(&a, &q, -b.c));
                        }
                        let r = self.fresh(0, (self.range(&b).1 - 1).max(0));
                        let f = and(vec![or(vec![lt(&b, &con(1)), lt(&r, &b)]), or(vec![lt(&a, &con(0)), leq(&r, &a)])]);
                        self.define(&r, f);
                        V::I(r)
                    }
                    Op::Eq => V::B(eq(&a, &b)),
                    Op::Ne => V::B(or(vec![lt(&a, &b), lt(&b, &a)])),
                    Op::Lt => V::B(lt(&a, &b)),
                    Op::Le => V::B(leq(&a, &b)),
                    Op::Gt => V::B(lt(&b, &a)),
                    _ => V::B(leq(&b, &a)),
                }
            }
            K::Rand(a, b) => {
                let (a, b) = (self.int(w, a), self.int(w, b));
                self.oblige(w, leq(&a, &b), "V05", loc, || "rand 의 범위가 비어 있을 수 있음".into(), None);
                let (lo, hi) = (self.range(&a).0, self.range(&b).1);
                let v = self.fresh(lo, hi.max(lo));
                w.facts.push(and(vec![leq(&a, &v), leq(&v, &b)]));
                V::I(v)
            }
            K::Call(f, args) => {
                let d = &self.p.fns[*f];
                let vals: Vec<V> = args.iter().map(|a| self.ev(w, a)).collect();
                let vals: Vec<V> = vals.into_iter().zip(&d.params).map(|(v, p)| self.fit(w, v, &p.1, loc, &format!("{}({})", d.name, p.0))).collect();
                self.enter(w, &d.locals);
                for (i, v) in vals.into_iter().enumerate() {
                    w.frames.last_mut().unwrap()[i] = Slot::V(v);
                }
                for r in &d.requires {
                    self.dry += 1;
                    let g = self.bool(w, r);
                    self.dry -= 1;
                    self.oblige(w, g, "V07", loc, || format!("fn {} 의 requires 를 만족하지 않을 수 있음", d.name), None);
                }
                // 본문과 ensures는 따로 검증되었으므로 여기서는 사실로만 쓴다
                self.dry += 1;
                let v = self.ev(w, &d.body);
                let g = self.in_type(&v, &d.ret);
                if !is_true(&g) {
                    w.facts.push(g);
                }
                w.frames.last_mut().unwrap()[d.params.len()] = Slot::V(v.clone());
                for r in &d.ensures {
                    let g = self.bool(w, r);
                    w.facts.push(g);
                }
                self.dry -= 1;
                self.leave(w);
                v
            }
            K::Agg(a) => {
                let known = self.sum_of.get(&(&**a as *const Agg)).copied();
                let (lo, hi) = if self.dry == 0 || known.is_none() { self.gather_ok(w, a) } else { (0, 0) };
                let g = if self.in_old { &self.old } else { &w.g };
                let size = match a.over {
                    Over::Pool(q) => g.cnt[q].clone(),
                    Over::Range(x, y) => con((y - x + 1) as i128),
                };
                let total = match known {
                    Some(k) => g.sum[k].clone(),
                    None => self.free_sum(w, &size, lo, hi),
                };
                match a.how {
                    How::Any => V::B(leq(&con(1), &total)),
                    How::All => V::B(leq(&size, &total)),
                    How::Count | How::Sum => V::I(total),
                }
            }
            K::Old(a) => {
                let keep = std::mem::replace(&mut self.in_old, true);
                let v = self.ev(w, a);
                self.in_old = keep;
                v
            }
        }
    }

    // ── 배열과 합 ──

    /// system이 시작할 때 배열 a의 i번 칸. 그때의 배열은 바뀌지 않으므로 내용을 모르는 표와 같다:
    /// 같은 칸은 같은 값이라는 것(congruence)만 안다.
    fn old_cell(&mut self, a: usize, i: &Lin) -> V {
        if let Some(r) = self.reads.iter().find(|r| r.0 == a && r.1 == *i) {
            return r.3.clone();
        }
        let v = self.typed(&self.p.arrays[a].ty);
        self.reads.push((a, i.clone(), con(0), v.clone()));
        v
    }

    /// 쓴 칸들과 나머지에 대해 아는 것으로 i번 칸의 값을 말한다. 나머지를 모르면 None
    fn derive(&mut self, w: &mut W, a: usize, i: &Lin) -> Option<V> {
        let mut v = match &w.cells[a].rest {
            Rest::Unknown => return None,
            Rest::All(v) => v.clone(),
            Rest::Old => self.old_cell(a, i),
        };
        for k in w.cells[a].known.clone().iter().filter(|k| k.wrote) {
            v = self.choose(w, eq(&k.at, i), &k.v, &v);
        }
        Some(v)
    }

    /// 지금 배열 a의 i번 칸. 첨자가 범위 안이라는 것은 이미 의무로 확인했다.
    fn cell(&mut self, w: &mut W, a: usize, i: &Lin) -> V {
        if let Some(x) = w.cells[a].known.iter().find(|x| x.at == *i) {
            return x.v.clone();
        }
        let v = match self.derive(w, a, i) {
            Some(v) => v,
            None => {
                let v = self.typed(&self.p.arrays[a].ty);
                for x in w.cells[a].known.iter().rev().take(8) {
                    let f = or(vec![not(&eq(&x.at, i)), same(&x.v, &v)]);
                    if !is_true(&f) {
                        w.facts.push(f);
                    }
                }
                v
            }
        };
        w.cells[a].known.push(Known { at: i.clone(), v: v.clone(), wrote: false });
        for k in 0..self.sums.len() {
            if self.sums[k].reads.arrays.contains(&a) {
                self.share(w, k, &Slot::V(V::I(i.clone())));
            }
        }
        v
    }

    /// 참이면 1, 거짓이면 0
    fn bit(&mut self, f: &F) -> Lin {
        if is_true(f) || is_false(f) {
            return con(is_true(f) as i128);
        }
        if let F::Le(l) = f {
            if let [(v, a)] = l.t[..] {
                if (self.vars[v as usize].lo, self.vars[v as usize].hi) == (0, 1) {
                    let (x, y) = ((l.c <= 0) as i128, (l.c + a <= 0) as i128);
                    return add(&con(x), &Lin { t: vec![(v, 1)], c: 0 }, y - x);
                }
            }
        }
        if let Some(x) = self.bits.iter().find(|x| x.0 == *f) {
            return x.1.clone();
        }
        let z = self.fresh(0, 1);
        let on = leq(&con(1), &z);
        self.define(&z, iff(&on, f));
        self.bits.push((f.clone(), z.clone()));
        z
    }

    /// 자리가 합 k의 범위 안이고 (원소라면) 살아 있는가
    fn inside(&self, k: usize, at: &Slot) -> F {
        match (self.sums[k].over, at) {
            (Over::Range(lo, hi), Slot::V(V::I(i))) => and(vec![leq(&con(lo as i128), i), leq(i, &con(hi as i128))]),
            (Over::Pool(_), Slot::E(e)) => e.alive.clone(),
            _ => unreachable!("자리의 종류"),
        }
    }

    /// 합 k의 본문을 한 자리에서 계산한 값
    fn term(&mut self, w: &mut W, k: usize, at: &Slot) -> Lin {
        let (names, slot, body) = (self.sums[k].names, self.sums[k].slot, self.sums[k].body);
        let mut at = at.clone();
        match &mut at {
            // 배열의 칸은 먼저 읽어 둔다: 거기서 얻는 사실은 남아야 한다
            Slot::V(V::I(i)) => {
                for a in self.sums[k].reads.arrays.clone() {
                    self.cell(w, a, i);
                }
            }
            Slot::E(e) => e.alive = yes(),
            _ => {}
        }
        let n = w.facts.len();
        self.enter(w, names);
        w.frames.last_mut().unwrap()[slot] = at;
        self.dry += 1;
        let v = self.ev(w, body);
        self.dry -= 1;
        self.leave(w);
        w.facts.truncate(n);
        match v {
            V::I(l) => l,
            V::B(f) => self.bit(&f),
        }
    }

    /// 한 자리의 값과 합의 관계: 합에서 그 자리를 뺀 나머지는 자리마다 lo..hi 이다.
    /// 합 k가 지금 상태의 값일 때만 부른다.
    fn share(&mut self, w: &mut W, k: usize, at: &Slot) {
        let v = self.term(w, k, at);
        let (lo, hi) = (self.sums[k].lo, self.sums[k].hi);
        let others = add(&self.size(&w.g, k), &con(1), -1);
        let rest = add(&w.g.sum[k], &v, -1);
        let f = or(vec![not(&self.inside(k, at)), and(vec![leq(&scale(&others, lo), &rest), leq(&rest, &scale(&others, hi))])]);
        if !is_true(&f) {
            w.facts.push(f);
        }
    }

    /// 합들이 바뀐 뒤, 이미 아는 칸과 열린 원소들의 관계를 새 합으로 다시 적는다.
    /// 칸을 읽다가 다른 합의 관계도 적을 수 있으므로, 바뀐 합을 모두 새 값으로 바꾼 다음에 부른다.
    fn reshare(&mut self, w: &mut W, ks: &[usize]) {
        for k in ks {
            let mut at: Vec<Slot> = vec![];
            match self.sums[*k].over {
                Over::Pool(q) => at.extend(self.open(w).into_iter().filter(|x| x.2.pool == q).map(|x| Slot::E(x.2))),
                Over::Range(..) => {
                    for a in &self.sums[*k].reads.arrays {
                        for k in w.cells[*a].known.iter().rev().take(8) {
                            if !at.iter().any(|x| matches!(x, Slot::V(V::I(j)) if *j == k.at)) {
                                at.push(Slot::V(V::I(k.at.clone())));
                            }
                        }
                    }
                }
            }
            at.iter().for_each(|x| self.share(w, *k, x));
        }
    }

    fn size(&self, g: &G, k: usize) -> Lin {
        match self.sums[k].over {
            Over::Pool(q) => g.cnt[q].clone(),
            Over::Range(lo, hi) => con((hi - lo + 1) as i128),
        }
    }

    /// size개의 lo..hi 를 더한, 그 밖에는 모르는 값
    fn free_sum(&mut self, w: &mut W, size: &Lin, lo: i128, hi: i128) -> Lin {
        let n = self.range(size);
        let v = self.fresh((n.0 * lo).min(n.1 * lo), (n.0 * hi).max(n.1 * hi));
        let f = and(vec![leq(&scale(size, lo), &v), leq(&v, &scale(size, hi))]);
        if !size.t.is_empty() && !is_true(&f) {
            w.facts.push(f);
        }
        v
    }
    fn any_sum(&mut self, w: &mut W, k: usize) -> Lin {
        let (size, lo, hi) = (self.size(&w.g, k), self.sums[k].lo, self.sums[k].hi);
        self.free_sum(w, &size, lo, hi)
    }

    /// 임의의 자리 하나 (범위의 첨자, 또는 지금 살아 있는 원소)
    fn anywhere(&mut self, w: &mut W, over: Over) -> Slot {
        match over {
            Over::Range(lo, hi) => Slot::V(V::I(self.fresh(lo as i128, hi as i128))),
            Over::Pool(q) => Slot::E(self.element(w, q)),
        }
    }

    /// 집계의 본문이 모든 자리에서 계산 가능한가. 본문 값의 범위를 돌려준다.
    fn gather_ok(&mut self, w: &mut W, a: &'a Agg) -> (i128, i128) {
        let (n, cells) = (w.facts.len(), w.cells.clone());
        let at = match a.over {
            // system이 시작할 때의 원소에 대해서는 타입밖에 모른다고 본다
            Over::Pool(pool) if self.in_old => {
                let d = &self.p.pools[pool];
                let f = d.fields.iter().map(|f| self.typed(&f.1)).collect();
                Slot::E(El { pool, id: self.fresh(0, d.cap as i128 - 1), alive: yes(), f })
            }
            over => self.anywhere(w, over),
        };
        w.frames.last_mut().unwrap()[a.slot] = at;
        let v = self.ev(w, &a.body);
        w.facts.truncate(n);
        w.cells = cells;
        w.frames.last_mut().unwrap()[a.slot] = Slot::None;
        match v {
            V::I(l) => self.range(&l),
            V::B(_) => (0, 1),
        }
    }

    /// 한 자리의 값이 a에서 b로 바뀐 만큼 합을 옮긴다
    fn nudge(&mut self, w: &mut W, k: usize, on: F, a: &Lin, b: &Lin) {
        let d = add(b, a, -1);
        if let V::I(d) = self.choose(w, on, &V::I(d), &V::I(con(0))) {
            w.g.sum[k] = add(&w.g.sum[k], &d, 1);
        }
    }

    /// a[i] = v
    fn put(&mut self, w: &mut W, a: usize, i: Lin, v: V) {
        let at = Slot::V(V::I(i.clone()));
        let ks: Vec<usize> = (0..self.sums.len()).filter(|k| self.sums[*k].reads.arrays.contains(&a)).collect();
        if !ks.is_empty() {
            self.cell(w, a, &i);
        }
        let before: Vec<Lin> = ks.iter().map(|k| self.term(w, *k, &at)).collect();
        let mut known = vec![];
        let old = std::mem::take(&mut w.cells[a].known);
        let n = old.len();
        for (at, k) in old.into_iter().enumerate() {
            let hit = eq(&k.at, &i);
            if is_true(&hit) {
                continue;
            }
            // 같은 칸인지 모르는 것이 너무 많으면 오래된 것은 잊는다
            if !is_false(&hit) && at + 8 < n {
                if k.wrote {
                    w.cells[a].rest = Rest::Unknown;
                }
                continue;
            }
            let x = self.choose(w, hit, &v, &k.v);
            known.push(Known { v: x, ..k });
        }
        known.push(Known { at: i, v, wrote: true });
        w.cells[a].known = known;
        for (k, b) in ks.iter().zip(&before) {
            let after = self.term(w, *k, &at);
            let on = self.inside(*k, &at);
            self.nudge(w, *k, on, b, &after);
        }
        self.reshare(w, &ks);
    }

    /// 배열 a의 모든 칸이 v가 된다
    fn fill(&mut self, w: &mut W, a: usize, v: V) {
        w.cells[a] = Cells { known: vec![], rest: Rest::All(v) };
        // 합들이 아직 옛 값이므로 계산은 사본에서만 하고 거기서 생긴 사실은 버린다
        let ks: Vec<usize> = (0..self.sums.len()).filter(|k| self.sums[*k].reads.arrays.contains(&a)).collect();
        let mut next = vec![];
        for k in ks.iter().copied() {
            let Over::Range(lo, hi) = self.sums[k].over else { unreachable!() };
            let n = (hi - lo + 1) as i128;
            let mut t = w.clone();
            let at = self.anywhere(&mut t, self.sums[k].over);
            let v = self.term(&mut t, k, &at);
            let r = self.range(&v);
            next.push(if r.0 == r.1 {
                Some(con(n * r.0))
            } else if self.sums[k].reads.arrays.len() == 1 && only_index(self.sums[k].body, self.sums[k].slot, self.p) {
                Some(scale(&v, n)) // 자리마다 같은 값
            } else if n <= 4096 {
                let mut sum = con(0);
                for i in lo..=hi {
                    let i = con(i as i128);
                    for (b, c) in t.cells.iter_mut().enumerate() {
                        let c0 = &w.cells[b];
                        let rest = if c0.known.iter().any(|k| k.wrote) { Rest::Unknown } else { c0.rest.clone() };
                        *c = Cells { known: c0.known.iter().filter(|x| x.at == i).cloned().collect(), rest };
                    }
                    t.facts.truncate(w.facts.len());
                    let v = self.term(&mut t, k, &Slot::V(V::I(i)));
                    sum = add(&sum, &v, 1);
                    if sum.t.len() > 32 {
                        break;
                    }
                }
                (sum.t.len() <= 32).then_some(sum)
            } else {
                None
            });
        }
        for (k, sum) in ks.iter().zip(next) {
            w.g.sum[*k] = match sum {
                Some(l) => l,
                None => self.any_sum(w, *k),
            };
        }
        self.reshare(w, &ks);
    }

    /// 전역 상태 하나를 바꾼다. 본문이 그것을 읽는 합은 자리마다 어떻게 바뀌는지 보고 새 값을 정한다.
    fn set_state(&mut self, w: &mut W, i: usize, v: V) {
        let mut next = vec![];
        for k in 0..self.sums.len() {
            if w.g.st[i] == v || !self.sums[k].reads.states.contains(&i) {
                continue;
            }
            let mut t = w.clone();
            let at = self.anywhere(&mut t, self.sums[k].over);
            let a = self.term(&mut t, k, &at);
            t.g.st[i] = v.clone();
            let b = self.term(&mut t, k, &at);
            let (old, size, r) = (w.g.sum[k].clone(), self.size(&w.g, k), self.range(&b));
            let (lo, hi) = (self.sums[k].lo, self.sums[k].hi);
            let up = a == b || self.holds(&t, &leq(&a, &b));
            let down = a == b || self.holds(&t, &leq(&b, &a));
            next.push((
                k,
                if up && down {
                    old
                } else if r.0 == r.1 {
                    scale(&size, r.0)
                } else if self.holds(&t, &leq(&con(hi), &b)) {
                    scale(&size, hi)
                } else if self.holds(&t, &leq(&b, &con(lo))) {
                    scale(&size, lo)
                } else {
                    let x = self.any_sum(w, k);
                    if up {
                        w.facts.push(leq(&old, &x));
                    }
                    if down {
                        w.facts.push(leq(&x, &old));
                    }
                    x
                },
            ));
        }
        w.g.st[i] = v;
        let ks: Vec<usize> = next.iter().map(|x| x.0).collect();
        for (k, x) in next {
            w.g.sum[k] = x;
        }
        self.reshare(w, &ks);
    }

    /// 풀 q의 원소 하나가 a에서 b로 바뀐다 (생겨나면 a가, 사라지면 b가 없다). change는 그 변화를 상태에 적용한다.
    fn set_element(&mut self, w: &mut W, q: usize, a: Option<&El>, b: Option<&El>, change: impl FnOnce(&mut Self, &mut W)) {
        let ks: Vec<usize> = (0..self.sums.len()).filter(|k| self.sums[*k].over == Over::Pool(q)).collect();
        let mut before = vec![];
        for k in &ks {
            before.push(match a {
                Some(e) => {
                    self.share(w, *k, &Slot::E(e.clone()));
                    self.term(w, *k, &Slot::E(e.clone()))
                }
                None => con(0),
            });
        }
        let counts = w.g.cnt.clone();
        change(self, w);
        let on = a.or(b).map_or(yes(), |e| e.alive.clone());
        for (k, x) in ks.iter().zip(&before) {
            let after = match b {
                Some(e) => self.term(w, *k, &Slot::E(e.clone())),
                None => con(0),
            };
            self.nudge(w, *k, on.clone(), x, &after);
        }
        // 본문이 개수를 읽으면 다른 자리의 값도 바뀐다
        let shaken: Vec<usize> = (0..self.sums.len()).filter(|k| self.sums[*k].reads.cnts.iter().any(|c| counts[*c] != w.g.cnt[*c])).collect();
        for k in &shaken {
            w.g.sum[*k] = self.any_sum(w, *k);
        }
        self.reshare(w, &ks);
        self.reshare(w, &shaken);
    }

    // ── 풀 ──

    /// 풀에서 살아 있는 임의의 원소. each 규칙을 만족한다.
    fn element(&mut self, w: &mut W, pool: usize) -> El {
        let d = &self.p.pools[pool];
        let el = El { pool, id: self.fresh(0, d.cap as i128 - 1), alive: yes(), f: d.fields.iter().map(|f| self.typed(&f.1)).collect() };
        for j in 0..self.each.len() {
            let r = self.each[j];
            if self.p.rules[r].kind == RuleKind::Each(pool) {
                let now = std::mem::replace(&mut w.g, w.snap[j].clone());
                let f = self.rule(w, r, Some(el.clone()));
                w.g = now;
                w.facts.push(f);
            }
        }
        w.facts.push(leq(&con(1), &w.g.cnt[pool]));
        for k in 0..self.sums.len() {
            if self.sums[k].over == Over::Pool(pool) {
                self.share(w, k, &Slot::E(el.clone()));
            }
        }
        el
    }

    /// 지금 상태에서 규칙의 내용. each 규칙이면 원소를 준다.
    fn rule(&mut self, w: &mut W, r: usize, el: Option<El>) -> F {
        let d = &self.p.rules[r];
        self.enter(w, &d.locals);
        if let Some(e) = el {
            w.frames.last_mut().unwrap()[0] = Slot::E(e);
        }
        self.dry += 1;
        let f = self.bool(w, &d.e);
        self.dry -= 1;
        self.leave(w);
        f
    }

    fn rule_text(&self, r: usize) -> String {
        format!("규칙 `{}`", self.p.rules[r].name)
    }

    /// 전역 상태가 바뀌었어도 모든 원소가 each 규칙을 지키는가
    fn sync(&mut self, w: &mut W, loc: Loc) {
        for j in 0..self.each.len() {
            let r = self.each[j];
            let RuleKind::Each(pool) = self.p.rules[r].kind else { unreachable!() };
            let (rs, sums) = self.reads(&self.p.rules[r].e);
            let old = &w.snap[j];
            let moved = rs.states.iter().any(|i| old.st[*i] != w.g.st[*i]) || rs.cnts.iter().any(|i| old.cnt[*i] != w.g.cnt[*i]) || sums.iter().any(|i| old.sum[*i] != w.g.sum[*i]);
            if moved && self.dry == 0 {
                let mut t = w.clone();
                let el = self.element(&mut t, pool);
                let goal = self.rule(&mut t, r, Some(el.clone()));
                let what = format!("{} 이(가) {} 의 원소에서 깨질 수 있음 (전역 상태가 바뀜)", self.rule_text(r), self.p.pools[pool].name);
                self.enter(&mut t, &self.p.rules[r].locals);
                t.frames.last_mut().unwrap()[0] = Slot::E(el);
                self.oblige(&mut t, goal, "V12", loc, || what, Some(r));
                self.leave(&mut t);
            }
            w.snap[j] = w.g.clone();
        }
    }

    /// 원소 하나가 자기 풀의 each 규칙을 지키는가 (살아 있다면)
    fn element_ok(&mut self, w: &mut W, el: &El, loc: Loc) {
        for j in 0..self.each.len() {
            let r = self.each[j];
            if self.p.rules[r].kind == RuleKind::Each(el.pool) {
                let f = self.rule(w, r, Some(el.clone()));
                let goal = or(vec![not(&el.alive), f]);
                let what = format!("{} 이(가) {} 의 원소에서 깨질 수 있음", self.rule_text(r), self.p.pools[el.pool].name);
                self.oblige(w, goal, "V12", loc, || what, Some(r));
            }
        }
    }

    /// 식이 읽는 전역 값과 합 (fn 안까지)
    fn reads(&self, e: &E) -> (Reads, BTreeSet<usize>) {
        fn go(v: &Vc, e: &E, out: &mut BTreeSet<usize>) {
            e.walk(&mut |x| match &x.k {
                K::Agg(a) => out.extend(v.sum_of.get(&(&**a as *const Agg))),
                K::Call(f, _) => go(v, &v.p.fns[*f].body, out),
                _ => {}
            });
        }
        let mut sums = BTreeSet::new();
        go(self, e, &mut sums);
        (self.p.reads(e), sums)
    }

    fn open(&self, w: &W) -> Vec<(usize, usize, El)> {
        let mut v = vec![];
        for (i, f) in w.frames.iter().enumerate() {
            for (j, s) in f.iter().enumerate() {
                if let Slot::E(e) = s {
                    v.push((i, j, e.clone()));
                }
            }
        }
        v
    }

    // ── 문장 ──
    fn block(&mut self, w: &mut W, b: &'a [St]) {
        for s in b {
            if self.halted {
                return;
            }
            self.stmt(w, s);
        }
    }

    fn stmt(&mut self, w: &mut W, s: &'a St) {
        let loc = s.loc;
        let top = w.frames.len() - 1;
        match &s.k {
            S::Let(slot, ty, e) => {
                let mut v = self.ev(w, e);
                if let Some(t) = ty {
                    let name = &self.names[top][*slot].name;
                    v = self.fit(w, v, t, loc, name);
                }
                w.frames[top][*slot] = Slot::V(v);
            }
            S::SetLocal(slot, e) => {
                let v = self.ev(w, e);
                let l = &self.names[top][*slot];
                let v = self.fit(w, v, &l.ty.unwrap(), loc, &l.name);
                w.frames[top][*slot] = Slot::V(v);
            }
            S::SetState(i, e) => {
                let v = self.ev(w, e);
                let d = &self.p.states[*i];
                let v = self.fit(w, v, &d.ty, loc, &d.name);
                self.set_state(w, *i, v);
            }
            S::SetField(slot, f, e) => {
                let v = self.ev(w, e);
                let Slot::E(me) = w.frames[top][*slot].clone() else { unreachable!() };
                let d = &self.p.pools[me.pool].fields[*f];
                let v = self.fit(w, v, &d.1, loc, &format!("{}.{}", self.names[top][*slot].name, d.0));
                let mut new = me.clone();
                new.f[*f] = v.clone();
                self.set_element(w, me.pool, Some(&me), Some(&new), |vc, w| {
                    // 바깥 반복의 원소가 같은 원소일 수 있다
                    for (i, j, other) in vc.open(w) {
                        if other.pool == me.pool && (i, j) != (top, *slot) {
                            let new = vc.choose(w, eq(&other.id, &me.id), &v, &other.f[*f]);
                            if let Slot::E(x) = &mut w.frames[i][j] {
                                x.f[*f] = new;
                            }
                        }
                    }
                    if let Slot::E(x) = &mut w.frames[top][*slot] {
                        x.f[*f] = v.clone();
                    }
                });
            }
            S::SetArr(a, i, e) => {
                let i = self.int(w, i);
                let d = &self.p.arrays[*a];
                let n = d.init.len() as i128;
                let g = and(vec![leq(&con(0), &i), lt(&i, &con(n))]);
                self.oblige(w, g, "V02", loc, || format!("`{}` 의 첨자가 0 to {} 을(를) 벗어날 수 있음", d.name, n - 1), None);
                let v = self.ev(w, e);
                let v = self.fit(w, v, &d.ty, loc, &d.name);
                self.put(w, *a, i, v);
            }
            S::Fill(a, e) => {
                let v = self.ev(w, e);
                let d = &self.p.arrays[*a];
                let v = self.fit(w, v, &d.ty, loc, &d.name);
                self.fill(w, *a, v);
            }
            S::If(c, a, b) => {
                let c = self.bool(w, c);
                self.fork(w, vec![(c.clone(), a), (not(&c), b)]);
            }
            S::Match(e, arms) => {
                let x = self.int(w, e);
                let bs = arms.iter().map(|(vs, b)| (or(vs.iter().map(|v| eq(&x, &con(*v as i128))).collect()), b)).collect();
                self.fork(w, bs);
            }
            S::ForPool { slot, pool, keep, body } => self.repeat(w, Head::Pool(*slot, *pool), keep, body, loc),
            S::ForRange { slot, lo, hi, keep, body } => self.repeat(w, Head::Range(*slot, lo, hi), keep, body, loc),
            S::Spawn(pool, vals, els) => {
                let d = &self.p.pools[*pool];
                let vs: Vec<V> = vals.iter().map(|e| self.ev(w, e)).collect();
                let vs: Vec<V> = vs.into_iter().zip(&d.fields).zip(vals).map(|((v, f), e)| self.fit(w, v, &f.1, e.loc, &format!("{}.{}", d.name, f.0))).collect();
                let cap = con(d.cap as i128);
                let room = lt(&w.g.cnt[*pool], &cap);
                let mut outs = vec![];
                if !is_false(&room) {
                    let mut a = w.clone();
                    a.facts.push(room.clone());
                    self.sync(&mut a, loc);
                    let el = El { pool: *pool, id: self.fresh(0, d.cap as i128 - 1), alive: yes(), f: vs };
                    self.set_element(&mut a, *pool, None, Some(&el), |_, w| w.g.cnt[*pool] = add(&w.g.cnt[*pool], &con(1), 1));
                    self.element_ok(&mut a, &el, loc);
                    outs.push(a);
                }
                if !is_true(&room) {
                    let mut b = w.clone();
                    b.facts.push(not(&room));
                    self.block(&mut b, els);
                    outs.push(b);
                }
                self.join(w, outs);
            }
            S::Kill(slot) => {
                let Slot::E(me) = w.frames[top][*slot].clone() else { unreachable!() };
                let n = &self.names[top][*slot].name;
                self.oblige(w, me.alive.clone(), "V06", loc, || format!("`{n}` 이(가) 이미 죽었을 수 있음"), None);
                w.facts.push(leq(&con(1), &w.g.cnt[me.pool]));
                self.set_element(w, me.pool, Some(&me), None, |vc, w| {
                    for (i, j, other) in vc.open(w) {
                        if other.pool != me.pool {
                            continue;
                        }
                        let alive = if (i, j) == (top, *slot) { no() } else { and(vec![other.alive.clone(), not(&eq(&other.id, &me.id))]) };
                        if let Slot::E(x) = &mut w.frames[i][j] {
                            x.alive = alive;
                        }
                    }
                    w.g.cnt[me.pool] = add(&w.g.cnt[me.pool], &con(1), -1);
                });
            }
            S::Clear(pool) => {
                w.g.cnt[*pool] = con(0);
                let shaken: Vec<usize> = (0..self.sums.len()).filter(|k| self.sums[*k].reads.cnts.contains(pool)).collect();
                for k in 0..self.sums.len() {
                    if self.sums[k].over == Over::Pool(*pool) {
                        w.g.sum[k] = con(0);
                    } else if shaken.contains(&k) {
                        w.g.sum[k] = self.any_sum(w, k);
                    }
                }
                self.reshare(w, &shaken);
                for j in 0..self.each.len() {
                    if self.p.rules[self.each[j]].kind == RuleKind::Each(*pool) {
                        w.snap[j] = w.g.clone(); // 원소가 없으므로 공허하게 성립
                    }
                }
            }
            S::Assert(e) => {
                let g = self.bool(w, e);
                self.oblige(w, g, "V09", loc, || "assert 가 거짓일 수 있음".into(), None);
            }
            S::Assume(e, _) => {
                let g = self.bool(w, e);
                w.facts.push(g);
            }
            S::Do(a, args) => {
                let d = &self.p.actions[*a];
                let vals: Vec<V> = args.iter().map(|a| self.ev(w, a)).collect();
                let vals: Vec<V> = vals.into_iter().zip(&d.params).map(|(v, p)| self.fit(w, v, &p.1, loc, &format!("{}({})", d.name, p.0))).collect();
                self.enter(w, &d.body.locals);
                for (i, v) in vals.into_iter().enumerate() {
                    w.frames.last_mut().unwrap()[i] = Slot::V(v);
                }
                for r in &d.requires {
                    let g = self.bool(w, r);
                    self.oblige(w, g, "V07", loc, || format!("action {} 의 requires 를 만족하지 않을 수 있음", d.name), None);
                }
                self.via.push(d.name.clone());
                self.block(w, &d.body.stmts);
                self.via.pop();
                self.leave(w);
            }
            S::Play(_, at) => at.iter().for_each(|e| drop(self.ev(w, e))),
            S::Music(_) => {}
            // 묶음은 어떻게 그리는가만 바꾼다. 안의 문장은 바깥에 있을 때와 똑같이 돈다
            S::Scope(_, es, body) => {
                for e in es {
                    self.ev(w, e);
                }
                self.block(w, body);
            }
            S::Draw(_, es, parts) => {
                for e in es {
                    self.ev(w, e);
                }
                for p in parts {
                    if let Part::Num(e) = p {
                        self.ev(w, e);
                    }
                }
            }
        }
    }

    /// c이면 a, 아니면 b
    fn choose(&mut self, w: &mut W, c: F, a: &V, b: &V) -> V {
        if a == b || is_true(&c) {
            return a.clone();
        }
        if is_false(&c) {
            return b.clone();
        }
        match (a, b) {
            (V::I(x), V::I(y)) => {
                let (rx, ry) = (self.range(x), self.range(y));
                let v = self.fresh(rx.0.min(ry.0), rx.1.max(ry.1));
                w.facts.push(or(vec![and(vec![c.clone(), eq(&v, x)]), and(vec![not(&c), eq(&v, y)])]));
                V::I(v)
            }
            (V::B(x), V::B(y)) => V::B(or(vec![and(vec![c.clone(), x.clone()]), and(vec![not(&c), y.clone()])])),
            _ => unreachable!(),
        }
    }

    fn fork(&mut self, w: &mut W, bs: Vec<(F, &'a Vec<St>)>) {
        let mut outs = vec![];
        for (c, b) in bs {
            if is_false(&c) {
                continue;
            }
            let mut x = w.clone();
            let certain = is_true(&c);
            if !certain {
                x.facts.push(c);
            }
            self.block(&mut x, b);
            outs.push(x);
            if certain {
                break;
            }
        }
        self.join(w, outs);
    }

    /// 갈라진 경로들을 합친다. 값이 다르면 새 변수를 두고, 어느 경로인지에 따라 값을 정한다.
    /// 한 갈래에서라도 쓴 칸은 모든 갈래에서 값을 말하게 한다. 그래야 합친 뒤에도 나머지에 대해 안다.
    fn align(&mut self, outs: &mut [W], a: usize) {
        let mut keys: Vec<Lin> = vec![];
        for k in outs.iter().flat_map(|o| &o.cells[a].known) {
            if k.wrote && !keys.contains(&k.at) {
                keys.push(k.at.clone());
            }
        }
        if keys.len() > 8 {
            return;
        }
        for o in outs {
            let mut more = vec![];
            for i in &keys {
                if !o.cells[a].known.iter().any(|x| x.at == *i) {
                    if let Some(v) = self.derive(o, a, i) {
                        more.push(Known { at: i.clone(), v, wrote: true });
                    }
                }
            }
            o.cells[a].known.extend(more);
        }
    }

    fn join(&mut self, w: &mut W, mut outs: Vec<W>) {
        if outs.len() == 1 {
            *w = outs.pop().unwrap();
            return;
        }
        if outs.is_empty() {
            w.facts.push(no());
            return;
        }
        for a in 0..w.cells.len() {
            self.align(&mut outs, a);
        }
        let n = w.facts.len();
        let mut extra: Vec<Vec<F>> = outs.iter_mut().map(|o| o.facts.split_off(n)).collect();
        let mut memo: Vec<(Vec<V>, V)> = vec![];
        let mut m = |vc: &mut Self, vs: Vec<V>| -> V {
            if vs.iter().all(|v| *v == vs[0]) {
                return vs.into_iter().next().unwrap();
            }
            if let Some(x) = memo.iter().find(|x| x.0 == vs) {
                return x.1.clone();
            }
            let out = match &vs[0] {
                V::I(_) => {
                    let rs: Vec<_> = vs.iter().map(|v| if let V::I(l) = v { vc.range(l) } else { (0, 0) }).collect();
                    V::I(vc.fresh(rs.iter().map(|r| r.0).min().unwrap(), rs.iter().map(|r| r.1).max().unwrap()))
                }
                V::B(_) => V::B(vc.flag()),
            };
            for (x, v) in extra.iter_mut().zip(&vs) {
                x.push(same(&out, v));
            }
            memo.push((vs, out.clone()));
            out
        };
        let num = |v: V| if let V::I(l) = v { l } else { unreachable!() };
        let tru = |v: V| if let V::B(f) = v { f } else { unreachable!() };
        let merge_g = |vc: &mut Self, gs: Vec<&G>, m: &mut dyn FnMut(&mut Self, Vec<V>) -> V| G {
            st: (0..gs[0].st.len()).map(|i| m(vc, gs.iter().map(|g| g.st[i].clone()).collect())).collect(),
            cnt: (0..gs[0].cnt.len()).map(|i| num(m(vc, gs.iter().map(|g| V::I(g.cnt[i].clone())).collect()))).collect(),
            sum: (0..gs[0].sum.len()).map(|i| num(m(vc, gs.iter().map(|g| V::I(g.sum[i].clone())).collect()))).collect(),
        };
        w.g = merge_g(self, outs.iter().map(|o| &o.g).collect(), &mut m);
        for j in 0..w.snap.len() {
            w.snap[j] = merge_g(self, outs.iter().map(|o| &o.snap[j]).collect(), &mut m);
        }
        for i in 0..w.frames.len() {
            for j in 0..w.frames[i].len() {
                let slot = match &w.frames[i][j] {
                    Slot::None => Slot::None, // 갈래 안에서 생긴 이름은 사라진다
                    Slot::V(_) => {
                        let vs = outs.iter().map(|o| if let Slot::V(v) = &o.frames[i][j] { v.clone() } else { unreachable!() }).collect();
                        Slot::V(m(self, vs))
                    }
                    Slot::E(e) => {
                        let es: Vec<&El> = outs.iter().map(|o| if let Slot::E(e) = &o.frames[i][j] { e } else { unreachable!() }).collect();
                        let alive = tru(m(self, es.iter().map(|e| V::B(e.alive.clone())).collect()));
                        let f = (0..e.f.len()).map(|k| m(self, es.iter().map(|e| e.f[k].clone()).collect())).collect();
                        Slot::E(El { pool: e.pool, id: e.id.clone(), alive, f })
                    }
                };
                w.frames[i][j] = slot;
            }
        }
        for a in 0..w.cells.len() {
            // 모든 갈래가 아는 칸만 남긴다. 한 갈래만 아는 칸이 있으면 나머지 칸에 대해서는 모른다
            let find = |o: &W, i: &Lin| o.cells[a].known.iter().find(|x| x.at == *i).map(|x| x.v.clone());
            let mut c = Cells::default();
            for k in &outs[0].cells[a].known {
                if let Some(vs) = outs.iter().map(|o| find(o, &k.at)).collect::<Option<Vec<V>>>() {
                    let wrote = outs.iter().any(|o| o.cells[a].known.iter().any(|x| x.at == k.at && x.wrote));
                    c.known.push(Known { at: k.at.clone(), v: m(self, vs), wrote });
                }
            }
            let lost = outs.iter().flat_map(|o| &o.cells[a].known).any(|x| x.wrote && !c.known.iter().any(|k| k.at == x.at));
            if !lost && outs.iter().all(|o| o.cells[a].rest == Rest::Old) {
                c.rest = Rest::Old;
            } else if !lost {
                let all: Option<Vec<V>> = outs.iter().map(|o| if let Rest::All(v) = &o.cells[a].rest { Some(v.clone()) } else { None }).collect();
                c.rest = all.map_or(Rest::Unknown, |v| Rest::All(m(self, v)));
            }
            w.cells[a] = c;
        }
        w.facts.push(or(extra.into_iter().map(and).collect()));
    }

    // ── 반복 ──
    fn mods(&self, b: &[St], locals: &[Local], m: &mut Mods, inner: bool) {
        for s in b {
            match &s.k {
                S::SetLocal(i, _) => {
                    if !inner {
                        m.locals.insert(*i);
                    }
                }
                S::SetState(i, _) => drop(m.states.insert(*i)),
                S::SetField(s, f, _) => drop(m.fields.insert((locals[*s].pool.unwrap(), *f))),
                S::SetArr(a, ..) | S::Fill(a, _) => drop(m.arrays.insert(*a)),
                S::If(_, a, b) => {
                    self.mods(a, locals, m, inner);
                    self.mods(b, locals, m, inner);
                }
                S::Match(_, arms) => arms.iter().for_each(|a| self.mods(&a.1, locals, m, inner)),
                S::ForPool { body, .. } | S::ForRange { body, .. } | S::Scope(_, _, body) => self.mods(body, locals, m, inner),
                S::Spawn(p, _, els) => {
                    m.cnts.insert(*p);
                    self.mods(els, locals, m, inner);
                }
                S::Kill(s) => {
                    let p = locals[*s].pool.unwrap();
                    m.cnts.insert(p);
                    m.kills.insert(p);
                }
                S::Clear(p) => drop(m.cnts.insert(*p)),
                S::Do(a, _) => {
                    let d = &self.p.actions[*a];
                    self.mods(&d.body.stmts, &d.body.locals, m, true);
                }
                _ => {}
            }
        }
    }

    /// 반복이 바꿀 수 있는 것을 모두 모르는 값으로 만든다.
    fn havoc(&mut self, entry: &W, m: &Mods) -> W {
        let mut w = entry.clone();
        let p = self.p;
        for i in &m.states {
            w.g.st[*i] = self.typed(&p.states[*i].ty);
        }
        for i in &m.cnts {
            w.g.cnt[*i] = self.fresh(0, p.pools[*i].cap as i128);
        }
        let top = w.frames.len() - 1;
        for i in &m.locals {
            if let Slot::V(_) = w.frames[top][*i] {
                w.frames[top][*i] = Slot::V(self.typed(&self.names[top][*i].ty.unwrap()));
            }
        }
        for i in 0..w.frames.len() {
            for j in 0..w.frames[i].len() {
                if let Slot::E(mut e) = w.frames[i][j].clone() {
                    for (pool, f) in &m.fields {
                        if *pool == e.pool {
                            e.f[*f] = self.typed(&p.pools[*pool].fields[*f].1);
                        }
                    }
                    if m.kills.contains(&e.pool) {
                        e.alive = and(vec![e.alive, self.flag()]); // 죽은 원소는 되살아나지 않는다
                    }
                    w.frames[i][j] = Slot::E(e);
                }
            }
        }
        for a in &m.arrays {
            w.cells[*a] = Cells::default();
        }
        let moved: Vec<usize> = (0..self.sums.len()).filter(|k| m.moves(&self.sums[*k])).collect();
        for k in &moved {
            w.g.sum[*k] = self.any_sum(&mut w, *k);
        }
        self.reshare(&mut w, &moved);
        for s in &mut w.snap {
            *s = w.g.clone();
        }
        w
    }

    fn candidates(&self, w: &W, m: &Mods, head: &Head) -> Vec<Cand> {
        let mut v = vec![];
        for (r, d) in self.p.rules.iter().enumerate() {
            let (rs, sums) = self.reads(&d.e);
            let hit = !rs.states.is_disjoint(&m.states) || !rs.cnts.is_disjoint(&m.cnts) || !rs.arrays.is_disjoint(&m.arrays) || sums.iter().any(|k| m.moves(&self.sums[*k]));
            match d.kind {
                RuleKind::Always if hit => v.push(Cand::Rule(r)),
                RuleKind::Step if hit && self.use_step => v.push(Cand::Rule(r)),
                RuleKind::Each(q) => {
                    for (i, j, e) in self.open(w) {
                        let wrote = hit || m.fields.iter().any(|f| f.0 == q);
                        let same_pool = matches!(head, Head::Pool(_, p) if *p == q);
                        if e.pool == q && wrote && !same_pool {
                            v.push(Cand::Open(r, i, j));
                        }
                    }
                }
                _ => {}
            }
        }
        for a in &m.arrays {
            v.extend(w.cells[*a].known.iter().rev().take(6).map(|k| Cand::Cell(*a, k.at.clone())));
        }
        let top = w.frames.len() - 1;
        for up in [true, false] {
            v.extend(m.states.iter().filter(|i| self.p.states[**i].ty.kind == Kind::Int).map(|i| Cand::State(*i, up)));
            v.extend(m.cnts.iter().map(|i| Cand::Count(*i, up)));
            v.extend((0..self.sums.len()).filter(|k| m.moves(&self.sums[*k])).map(|k| Cand::Sum(k, up)));
            v.extend(m.locals.iter().filter(|i| matches!(w.frames[top][**i], Slot::V(V::I(_)))).map(|i| Cand::Local(*i, up)));
            for (i, j, e) in self.open(w) {
                for (q, f) in &m.fields {
                    if *q == e.pool && matches!(e.f[*f], V::I(_)) {
                        v.push(Cand::Field(i, j, *f, up));
                    }
                }
            }
        }
        v
    }

    fn cand(&mut self, w: &mut W, entry: &W, c: &Cand) -> F {
        let order = |a: &V, b: &V, up: bool| match (a, b) {
            (V::I(a), V::I(b)) => {
                if up {
                    leq(a, b)
                } else {
                    leq(b, a)
                }
            }
            _ => yes(),
        };
        match c {
            Cand::Rule(r) => self.rule(w, *r, None),
            Cand::Cell(a, i) => {
                let before = entry.cells[*a].known.iter().find(|k| k.at == *i).map(|k| k.v.clone());
                let now = self.cell(w, *a, i);
                before.map_or(yes(), |b| same(&b, &now))
            }
            Cand::Open(r, i, j) => {
                let Slot::E(e) = w.frames[*i][*j].clone() else { unreachable!() };
                let f = self.rule(w, *r, Some(e.clone()));
                or(vec![not(&e.alive), f])
            }
            Cand::State(i, up) => order(&entry.g.st[*i], &w.g.st[*i], *up),
            Cand::Count(i, up) => order(&V::I(entry.g.cnt[*i].clone()), &V::I(w.g.cnt[*i].clone()), *up),
            Cand::Sum(i, up) => order(&V::I(entry.g.sum[*i].clone()), &V::I(w.g.sum[*i].clone()), *up),
            Cand::Local(i, up) => {
                let top = w.frames.len() - 1;
                match (&entry.frames[top][*i], &w.frames[top][*i]) {
                    (Slot::V(a), Slot::V(b)) => order(a, b, *up),
                    _ => yes(),
                }
            }
            Cand::Field(i, j, f, up) => match (&entry.frames[*i][*j], &w.frames[*i][*j]) {
                (Slot::E(a), Slot::E(b)) => order(&a.f[*f], &b.f[*f], *up),
                _ => yes(),
            },
        }
    }

    fn repeat(&mut self, w: &mut W, head: Head<'a>, keep: &'a [E], body: &'a [St], loc: Loc) {
        let top = w.frames.len() - 1;
        let mut m = Mods::default();
        let locals = self.names[top];
        self.mods(body, locals, &mut m, false);
        let bounds = match &head {
            Head::Range(_, lo, hi) => Some((self.int(w, lo), self.int(w, hi))),
            _ => None,
        };
        self.sync(w, loc);
        // 같은 풀을 도는 바깥 원소는 이 반복에서 다시 만날 수 있으므로 지금 규칙을 지켜야 한다
        let outer: Vec<(usize, usize)> = match &head {
            Head::Pool(_, p) => self.open(w).into_iter().filter(|x| x.2.pool == *p).map(|x| (x.0, x.1)).collect(),
            _ => vec![],
        };
        let outer_ok = |vc: &mut Self, w: &mut W| {
            for (i, j) in &outer {
                if let Slot::E(e) = w.frames[*i][*j].clone() {
                    vc.element_ok(w, &e, loc);
                }
            }
        };
        outer_ok(self, w);
        let keep_ok = |vc: &mut Self, w: &mut W| {
            for k in keep {
                let g = vc.bool(w, k);
                vc.oblige(w, g, "V13", k.loc, || "keep 조건이 반복에서 유지되지 않을 수 있음".into(), None);
            }
        };
        keep_ok(self, w);
        let entry = w.clone();
        let mut cands = vec![];
        for c in self.candidates(w, &m, &head) {
            let mut t = w.clone();
            let f = self.cand(&mut t, &entry, &c);
            if self.holds(&t, &f) {
                cands.push(c);
            }
        }
        // 한 바퀴의 시작: 불변식을 만족하는 임의의 상태
        let start = |vc: &mut Self, cands: &[Cand]| -> W {
            let mut h = vc.havoc(&entry, &m);
            for c in cands {
                let f = vc.cand(&mut h, &entry, c);
                h.facts.push(f);
            }
            for k in keep {
                vc.dry += 1;
                let f = vc.bool(&mut h, k);
                vc.dry -= 1;
                h.facts.push(f);
            }
            if !outer.is_empty() {
                vc.dry += 1;
                outer_ok(vc, &mut h);
                vc.dry -= 1;
            }
            h
        };
        let one = |vc: &mut Self, h: &mut W| {
            match &head {
                Head::Pool(slot, pool) => {
                    let el = vc.element(h, *pool);
                    for (i, j) in &outer {
                        let Slot::E(o) = &h.frames[*i][*j] else { continue };
                        let mut eqs = vec![eq(&o.id, &el.id), o.alive.clone()];
                        eqs.extend(o.f.iter().zip(&el.f).map(|(a, b)| same(a, b)));
                        let f = or(vec![not(&eq(&o.id, &el.id)), and(eqs)]);
                        h.facts.push(f);
                    }
                    h.frames[top][*slot] = Slot::E(el);
                }
                Head::Range(slot, ..) => {
                    let (lo, hi) = bounds.as_ref().unwrap();
                    let (a, b) = (vc.range(lo).0, vc.range(hi).1);
                    let i = vc.fresh(a, b.max(a));
                    h.facts.push(and(vec![leq(lo, &i), leq(&i, hi)]));
                    h.frames[top][*slot] = Slot::V(V::I(i));
                }
            }
            vc.block(h, body);
            vc.sync(h, loc);
            if let Head::Pool(slot, _) = &head {
                if let Slot::E(e) = h.frames[top][*slot].clone() {
                    vc.element_ok(h, &e, loc);
                }
            }
            outer_ok(vc, h);
            keep_ok(vc, h);
        };
        // 귀납적이지 않은 후보를 버린다
        loop {
            self.dry += 1;
            let mut h = start(self, &cands);
            one(self, &mut h);
            let before = cands.len();
            let mut kept = vec![];
            for c in cands {
                let mut t = h.clone();
                let f = self.cand(&mut t, &entry, &c);
                if self.holds(&t, &f) {
                    kept.push(c);
                }
            }
            cands = kept;
            self.dry -= 1;
            if cands.len() == before {
                break;
            }
        }
        if self.dry == 0 {
            let mut h = start(self, &cands);
            one(self, &mut h);
            // 추론한 불변식도 정식 의무로 다시 증명한다
            for c in &cands {
                let f = self.cand(&mut h, &entry, c);
                self.oblige(&mut h, f, "V13", loc, || format!("추론한 반복 불변식 {c:?}"), None);
            }
        }
        *w = start(self, &cands);
        match &head {
            Head::Pool(slot, _) | Head::Range(slot, ..) => w.frames[top][*slot] = Slot::None,
        }
    }

    // ── 단위 ──
    fn assume_rules(&mut self, w: &mut W) {
        for r in 0..self.p.rules.len() {
            if self.p.rules[r].kind == RuleKind::Always {
                let f = self.rule(w, r, None);
                w.facts.push(f);
            }
        }
    }

    fn finish(&mut self, w: &mut W, loc: Loc, steps: bool) {
        if self.halted {
            return;
        }
        self.sync(w, loc);
        for r in 0..self.p.rules.len() {
            let (code, verb) = match self.p.rules[r].kind {
                RuleKind::Always => ("V10", "깨질 수 있음"),
                RuleKind::Step if steps => ("V11", "어기는 변화가 가능함"),
                _ => continue,
            };
            let f = self.rule(w, r, None);
            let what = format!("{} {verb}: {}", self.rule_text(r), self.p.rules[r].text);
            self.oblige(w, f, code, loc, || what, Some(r));
        }
    }

    /// 블록을 실행하고 finish 한다. 마지막 문장이 갈라지면 합치지 않고 갈래마다 따로 끝낸다.
    fn run(&mut self, w: &mut W, b: &'a [St], loc: Loc, steps: bool) {
        let bs: Vec<(F, &'a Vec<St>)> = match b.last().map(|s| &s.k) {
            Some(S::If(c, x, y)) => {
                self.block(w, &b[..b.len() - 1]);
                if self.halted {
                    return; // 앞에서 멈췄으면 조건이 읽을 이름이 아직 없을 수 있다
                }
                let c = self.bool(w, c);
                vec![(c.clone(), x), (not(&c), y)]
            }
            Some(S::Match(e, arms)) => {
                self.block(w, &b[..b.len() - 1]);
                if self.halted {
                    return; // 앞에서 멈췄으면 조건이 읽을 이름이 아직 없을 수 있다
                }
                let x = self.int(w, e);
                arms.iter().map(|(vs, b)| (or(vs.iter().map(|v| eq(&x, &con(*v as i128))).collect()), b)).collect()
            }
            _ => {
                self.block(w, b);
                return self.finish(w, loc, steps);
            }
        };
        for (c, b) in bs {
            if !is_false(&c) {
                let mut x = w.clone();
                x.facts.push(c);
                self.run(&mut x, b, loc, steps);
            }
        }
    }

    /// 갈래마다 따로 증명한 같은 의무를 하나로 묶는다. 하나라도 실패면 실패다.
    fn gather(&mut self) {
        let mut out: Vec<Obl> = vec![];
        for o in std::mem::take(&mut self.out) {
            match out.iter_mut().find(|x| (x.code, x.loc, &x.what, &x.unit) == (o.code, o.loc, &o.what, &o.unit)) {
                Some(x) => match (&mut x.status, &o.status) {
                    (Status::Proved { nodes: a }, Status::Proved { nodes: b }) => *a += b,
                    (Status::Proved { .. }, _) | (Status::Unknown(_), Status::Failed) => *x = o,
                    _ => {}
                },
                None => out.push(o),
            }
        }
        self.out = out;
    }

    fn system(&mut self, s: &'a SysD) {
        let mut w = self.world();
        w.cells.iter_mut().for_each(|c| c.rest = Rest::Old);
        self.use_step = true;
        self.assume_rules(&mut w);
        self.enter(&mut w, &s.body.locals);
        self.run(&mut w, &s.body.stmts, s.loc, true);
        self.gather();
    }

    fn start(&mut self) {
        let g = G {
            st: (0..self.p.states.len())
                .map(|i| match &self.p.states[i] {
                    // 저장 파일에는 범위 안의 무엇이든 들어 있을 수 있다 (범위 밖이면 초깃값을 쓴다)
                    s if s.saved => self.typed(&s.ty),
                    s if s.ty.kind == Kind::Bool => V::B(if s.init != 0 { yes() } else { no() }),
                    s => V::I(con(s.init as i128)),
                })
                .collect(),
            cnt: self.p.pools.iter().map(|_| con(0)).collect(),
            sum: vec![con(0); self.sums.len()],
        };
        let mut w = self.world_at(g);
        for k in 0..self.sums.len() {
            w.g.sum[k] = self.initial(&w, k);
        }
        self.old = w.g.clone();
        w.snap.fill(w.g.clone());
        for (d, c) in self.p.arrays.iter().zip(&mut w.cells) {
            if d.init.iter().all(|x| *x == d.init[0]) {
                c.rest = Rest::All(constant(d, 0));
            } else if d.init.len() <= 16 {
                c.known = (0..d.init.len()).map(|i| Known { at: con(i as i128), v: constant(d, i), wrote: true }).collect();
            }
        }
        self.enter(&mut w, &self.p.start.locals);
        let loc = self.p.start.stmts.first().map_or(Loc::default(), |s| s.loc);
        self.run(&mut w, &self.p.start.stmts, loc, false);
        self.gather();
    }

    /// 처음 상태에서의 합. 모든 값이 상수이므로 정확히 계산된다.
    fn initial(&mut self, w: &W, k: usize) -> Lin {
        let Over::Range(lo, hi) = self.sums[k].over else { return con(0) }; // 풀은 비어 있다
        let (mut sum, mut t) = (con(0), w.clone());
        for i in lo..=hi {
            t.cells.fill(Cells::default());
            for a in &self.sums[k].reads.arrays {
                if (0..self.p.arrays[*a].init.len() as i64).contains(&i) {
                    t.cells[*a].known = vec![Known { at: con(i as i128), v: constant(&self.p.arrays[*a], i as usize), wrote: true }];
                }
            }
            let v = self.term(&mut t, k, &Slot::V(V::I(con(i as i128))));
            if !v.t.is_empty() {
                return self.any_sum(&mut t, k);
            }
            sum.c += v.c;
        }
        sum
    }

    fn draw(&mut self) {
        let mut w = self.world();
        self.assume_rules(&mut w);
        self.enter(&mut w, &self.p.draw.locals);
        self.block(&mut w, &self.p.draw.stmts);
    }

    fn function(&mut self, f: &'a FnD) {
        let mut w = self.world();
        self.enter(&mut w, &f.locals);
        for (i, p) in f.params.iter().enumerate() {
            let v = self.typed(&p.1);
            w.frames[0][i] = Slot::V(v);
        }
        for r in &f.requires {
            let g = self.bool(&mut w, r);
            w.facts.push(g);
        }
        let v = self.ev(&mut w, &f.body);
        let v = self.fit(&mut w, v, &f.ret, f.loc, &format!("{} 의 결과", f.name));
        w.frames[0][f.params.len()] = Slot::V(v);
        for e in &f.ensures {
            let g = self.bool(&mut w, e);
            self.oblige(&mut w, g, "V08", e.loc, || format!("fn {} 의 ensures 가 거짓일 수 있음", f.name), None);
        }
    }

    /// 명세 식 자체가 언제나 계산 가능한가 (첨자, 나눗셈)
    fn spec(&mut self, locals: &'a [Local], es: &[&'a E], elem: Option<usize>) {
        let mut w = self.world();
        self.enter(&mut w, locals);
        if let Some(pool) = elem {
            let keep = std::mem::take(&mut self.each); // 규칙을 자기 자신으로 정당화하지 않는다
            let el = self.element(&mut w, pool);
            self.each = keep;
            w.frames[0][0] = Slot::E(el);
        }
        for e in es {
            self.ev(&mut w, e);
        }
    }
}

/// 배열 초깃값의 한 칸
fn constant(d: &ArrD, i: usize) -> V {
    match d.ty.kind {
        Kind::Bool => V::B(if d.init[i] != 0 { yes() } else { no() }),
        _ => V::I(con(d.init[i] as i128)),
    }
}

/// 두 집계의 본문이 (도는 이름의 자리만 빼고) 같은 식인가. 따라갈 수 있는 본문에만 쓴다.
fn same_body(a: &E, i: usize, b: &E, j: usize) -> bool {
    let two = |x: &E, y: &E| same_body(x, i, y, j);
    a.kind == b.kind
        && match (&a.k, &b.k) {
            (K::Lit(x), K::Lit(y)) => x == y,
            (K::State(x), K::State(y)) | (K::Count(x), K::Count(y)) => x == y,
            (K::Local(x), K::Local(y)) | (K::Alive(x), K::Alive(y)) | (K::Id(x), K::Id(y)) => *x == i && *y == j,
            (K::Field(x, f), K::Field(y, g)) => *x == i && *y == j && f == g,
            (K::Arr(x, p), K::Arr(y, q)) => x == y && two(p, q),
            (K::Map(x, p, r), K::Map(y, q, s)) => x == y && two(p, q) && two(r, s),
            (K::Bin(x, p, r), K::Bin(y, q, s)) => x == y && two(p, q) && two(r, s),
            (K::Min(p, r), K::Min(q, s)) | (K::Max(p, r), K::Max(q, s)) => two(p, q) && two(r, s),
            (K::Not(p), K::Not(q)) | (K::Neg(p), K::Neg(q)) | (K::Abs(p), K::Abs(q)) => two(p, q),
            (K::If(p, r, t), K::If(q, s, u)) => two(p, q) && two(r, s) && two(t, u),
            (K::Call(x, p), K::Call(y, q)) => x == y && p.len() == q.len() && p.iter().zip(q).all(|(p, q)| two(p, q)),
            _ => false,
        }
}

/// 본문이 첨자를 바뀌는 배열을 읽는 데만 쓰는가 (그러면 칸의 값이 같을 때 본문의 값도 같다)
fn only_index(e: &E, slot: usize, p: &Program) -> bool {
    match &e.k {
        K::Local(i) => *i != slot,
        K::Arr(a, i) if !p.arrays[*a].konst && matches!(i.k, K::Local(j) if j == slot) => true,
        _ => {
            let mut ok = true;
            e.each(&mut |x| ok &= only_index(x, slot, p));
            ok
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Unit {
    Start,
    System(usize),
    Fn(usize),
    Draw,
    Specs,
}

pub fn units(p: &Program) -> Vec<Unit> {
    let mut v = vec![Unit::Start];
    v.extend((0..p.fns.len()).map(Unit::Fn));
    v.extend((0..p.systems.len()).map(Unit::System));
    v.push(Unit::Draw);
    v.push(Unit::Specs);
    v
}

/// 한 단위의 모든 의무. stop이면 첫 실패에서 멈춘다.
pub fn verify(p: &Program, u: Unit, stop: bool) -> Vec<Obl> {
    let mut out = vec![];
    match u {
        Unit::Start => {
            let mut v = Vc::new(p, "start".into(), stop, Some(&p.start), &[]);
            v.start();
            out = v.out;
        }
        Unit::System(i) => {
            let s = &p.systems[i];
            let mut v = Vc::new(p, format!("system {}", s.name), stop, Some(&s.body), &[]);
            v.system(s);
            out = v.out;
        }
        Unit::Fn(i) => {
            let f = &p.fns[i];
            let mut v = Vc::new(p, format!("fn {}", f.name), stop, None, &[]);
            v.function(f);
            out = v.out;
        }
        Unit::Draw => {
            let mut v = Vc::new(p, "draw".into(), stop, Some(&p.draw), &[]);
            v.draw();
            out = v.out;
        }
        Unit::Specs => {
            for r in &p.rules {
                let mut v = Vc::new(p, format!("rule {}", r.name), stop, None, &[]);
                v.spec(&r.locals, &[&r.e], if let RuleKind::Each(q) = r.kind { Some(q) } else { None });
                out.extend(v.out);
            }
            for g in &p.goals {
                let es: Vec<&E> = std::iter::once(&g.reach).chain(&g.toward).collect();
                let own: Vec<_> = es.iter().map(|e| (&g.locals[..], *e)).collect();
                let mut v = Vc::new(p, format!("goal {}", g.name), stop, None, &own);
                v.spec(&g.locals, &es, None);
                out.extend(v.out);
            }
            for s in &p.scenarios {
                let es: Vec<&E> = s.steps.iter().filter_map(|x| if let Act::Expect(e) = &x.0 { Some(e) } else { None }).collect();
                let own: Vec<_> = es.iter().map(|e| (&s.locals[..], *e)).collect();
                let mut v = Vc::new(p, format!("scenario {}", s.name), stop, None, &own);
                v.spec(&s.locals, &es, None);
                out.extend(v.out);
            }
        }
    }
    let mut seen = HashSet::new();
    out.retain(|o| o.ok() || seen.insert((o.code, o.loc, o.what.clone())));
    out
}

/// 모든 단위를 여러 스레드로 검증한다.
pub fn verify_all(p: &Program) -> Vec<Obl> {
    let us = units(p);
    let next = std::sync::atomic::AtomicUsize::new(0);
    let done = std::sync::Mutex::new(vec![vec![]; us.len()]);
    let n = std::thread::available_parallelism().map_or(4, |n| n.get()).min(us.len());
    std::thread::scope(|s| {
        for _ in 0..n {
            std::thread::Builder::new()
                .stack_size(256 << 20)
                .spawn_scoped(s, || loop {
                    let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    let Some(u) = us.get(i) else { return };
                    let r = verify(p, *u, false);
                    done.lock().unwrap()[i] = r;
                })
                .unwrap();
        }
    });
    done.into_inner().unwrap().into_iter().flatten().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn eval(f: &F, x: &dyn Fn(Var) -> i128) -> bool {
        match f {
            F::Le(l) => l.t.iter().map(|(v, a)| a * x(*v)).sum::<i128>() + l.c <= 0,
            F::And(fs) => fs.iter().all(|g| eval(g, x)),
            F::Or(fs) => fs.iter().any(|g| eval(g, x)),
        }
    }

    /// 증명에 끼워 넣는 정의와 보조정리는 실제 값에서 언제나 참이어야 한다.
    /// 하나라도 거짓이면 무엇이든 증명될 수 있다.
    #[test]
    fn definitions_hold_on_real_values() {
        let p = crate::check::load(&[("s".into(), "game \"t\" { screen 64 64 } tick { } draw { }".into(), false)], &Default::default()).1.ok().unwrap();
        let mut r = crate::sim::Rng(11);
        for _ in 0..400 {
            let mut vc = Vc::new(&p, "t".into(), false, None, &[]);
            let (x, y) = (vc.fresh(-9, 14), vc.fresh(-4, 6));
            let cells: Vec<i64> = (0..12).map(|_| r.below(3) as i64).collect();
            // 앞에서 나온 식을 재료로 식을 쌓는다: (종류, 재료 둘, 결과)
            let mut made = vec![(9, 0, 0, 0, x), (9, 0, 0, 0, y)];
            for _ in 0..7 {
                let (i, j) = (r.below(made.len() as u64) as usize, r.below(made.len() as u64) as usize);
                let (a, b, k) = (made[i].4.clone(), made[j].4.clone(), 1 + r.below(4) as i128);
                let kind = r.below(6);
                let out = match kind {
                    0 => add(&a, &b, k - 2),
                    1 => vc.product(&a, &b),
                    2 | 3 => vc.quotient(&a, &con(k)),
                    4 => vc.extreme(a, b, k > 2),
                    _ => {
                        let l = vc.table(&a, &b, 4, &cells);
                        vc.reads.push((0, a, b, V::I(l.clone())));
                        l
                    }
                };
                made.push((kind, i, j, k, out));
            }
            for _ in 0..40 {
                let mut val: HashMap<Var, i128> = HashMap::new();
                let mut got: Vec<i128> = vec![];
                for (kind, i, j, k, out) in &made {
                    let n = got.len();
                    let v = match kind {
                        9 if n == 0 => r.below(24) as i128 - 9,
                        9 => r.below(11) as i128 - 4,
                        0 => got[*i] + got[*j] * (k - 2),
                        1 => got[*i] * got[*j],
                        2 | 3 => got[*i].div_euclid(*k),
                        4 if *k > 2 => got[*i].max(got[*j]),
                        4 => got[*i].min(got[*j]),
                        _ => cells[(got[*j].clamp(0, 2) * 4 + got[*i].clamp(0, 3)) as usize] as i128,
                    };
                    got.push(v);
                    // 새 변수면 값을 주고, 아니면 식의 값이 맞는지 본다
                    if let [(q, 1)] = out.t[..] {
                        val.entry(q).or_insert(v - out.c);
                    }
                    assert_eq!(out.t.iter().map(|(q, a)| a * val[q]).sum::<i128>() + out.c, v);
                }
                let at = |q: Var| val[&q];
                for (q, v) in &val {
                    let d = &vc.vars[*q as usize];
                    assert!((d.lo..=d.hi).contains(v), "범위 밖");
                    assert!(d.defs.iter().chain(&d.table).all(|f| eval(f, &at)), "거짓 정의");
                }
                let set = val.keys().copied().collect();
                assert!(vc.congruence(&set).iter().all(|f| eval(f, &at)), "거짓 보조정리");
            }
        }
    }

    /// 표의 정의를 전수 비교한다: 칸마다 정확히 그 칸의 값 하나만 허용해야 한다.
    #[test]
    fn tables_are_exact() {
        let p = crate::check::load(&[("s".into(), "game \"t\" { screen 64 64 } tick { } draw { }".into(), false)], &Default::default()).1.ok().unwrap();
        let mut r = crate::sim::Rng(3);
        for _ in 0..400 {
            let (w, h) = (1 + r.below(7) as usize, 1 + r.below(6) as usize);
            let kinds = 1 + r.below(4);
            let cells: Vec<i64> = (0..w * h).map(|_| r.below(kinds) as i64 * 3 - 2).collect();
            let mut vc = Vc::new(&p, "t".into(), false, None, &[]);
            // 첨자의 범위는 표보다 좁을 수도 넓을 수도 있다
            let (a, b) = (r.below(w as u64) as i128, r.below(h as u64) as i128);
            let x = vc.fresh(a - r.below(3) as i128, w as i128 - 1 + r.below(2) as i128);
            let y = vc.fresh(b, h as i128 - 1 + r.below(2) as i128);
            let v = vc.table(&x, &y, w, &cells);
            let ((xl, xh), (yl, yh), (vl, vh)) = (vc.range(&x), vc.range(&y), vc.range(&v));
            // 표 밖의 첨자(이미 실패한 의무)는 가장 가까운 칸으로 읽힌다: 모순을 만들면 안 된다
            for i in xl..=xh {
                for j in yl..=yh {
                    let is = cells[j.clamp(0, h as i128 - 1) as usize * w + i.clamp(0, w as i128 - 1) as usize] as i128;
                    assert!((vl..=vh).contains(&is));
                    let Some(name) = v.t.first().map(|t| t.0) else {
                        assert_eq!(v.c, is);
                        continue;
                    };
                    for n in vl..=vh {
                        let at = |q: Var| {
                            if q == name {
                                n
                            } else if x.t.first().is_some_and(|t| t.0 == q) {
                                i
                            } else {
                                j
                            }
                        };
                        let ok = vc.vars[name as usize].table.iter().all(|f| eval(f, &at));
                        assert_eq!(ok, n == is, "({i},{j}) 에서 {n}, 실제 {is}");
                    }
                }
            }
        }
    }
}
