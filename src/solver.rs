//! 증명기: 증명서 또는 반례를 찾는다. 신뢰하지 않는다 (결과는 kernel.rs가 검사).
//!
//! 방식: 유리수 심플렉스 + 모델이 어기는 Or만 골라 나누기 + 안 쓰인 갈래 건너뛰기.

use crate::kernel::{negate_le, tighten, Lin, Proof, Var, F};
use std::cmp::Ordering;
use std::collections::HashMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Rat {
    n: i128,
    d: i128,
}

struct Overflow;
type R<T> = Result<T, Overflow>;

const ZERO: Rat = Rat { n: 0, d: 1 };

fn gcd(a: i128, b: i128) -> i128 {
    let (mut a, mut b) = (a.unsigned_abs(), b.unsigned_abs());
    while b != 0 {
        (a, b) = (b, a % b);
    }
    a as i128
}

impl Rat {
    fn int(n: i128) -> Rat {
        Rat { n, d: 1 }
    }
    fn new(n: i128, d: i128) -> Rat {
        if d == 1 {
            return Rat { n, d };
        }
        let g = gcd(n, d).max(1);
        let s = if d < 0 { -1 } else { 1 };
        Rat { n: s * n / g, d: s * d / g }
    }
    fn add(self, o: Rat) -> R<Rat> {
        if self.d == 1 && o.d == 1 {
            return Ok(Rat::int(self.n.checked_add(o.n).ok_or(Overflow)?));
        }
        let a = self.n.checked_mul(o.d).ok_or(Overflow)?;
        let b = o.n.checked_mul(self.d).ok_or(Overflow)?;
        Ok(Rat::new(a.checked_add(b).ok_or(Overflow)?, self.d.checked_mul(o.d).ok_or(Overflow)?))
    }
    fn neg(self) -> Rat {
        Rat { n: -self.n, d: self.d }
    }
    fn sub(self, o: Rat) -> R<Rat> {
        self.add(o.neg())
    }
    fn mul(self, o: Rat) -> R<Rat> {
        Ok(Rat::new(self.n.checked_mul(o.n).ok_or(Overflow)?, self.d.checked_mul(o.d).ok_or(Overflow)?))
    }
    fn div(self, o: Rat) -> R<Rat> {
        Ok(Rat::new(self.n.checked_mul(o.d).ok_or(Overflow)?, self.d.checked_mul(o.n).ok_or(Overflow)?))
    }
    fn cmp(self, o: Rat) -> R<Ordering> {
        if self.d == o.d {
            return Ok(self.n.cmp(&o.n));
        }
        let a = self.n.checked_mul(o.d).ok_or(Overflow)?;
        let b = o.n.checked_mul(self.d).ok_or(Overflow)?;
        Ok(a.cmp(&b))
    }
    fn zero(self) -> bool {
        self.n == 0
    }
}

#[derive(Clone, Copy)]
struct Bound {
    v: i128,
    why: u32,
}

#[derive(Clone, Copy)]
enum Pos {
    Row(usize),
    Col(usize),
}

/// 모순을 이루는 (가정 번호, 계수) 목록
type Farkas = Vec<(u32, Rat)>;

#[derive(Default)]
struct Simplex {
    names: HashMap<Var, usize>,
    vars: Vec<Var>,
    forms: HashMap<Vec<(Var, i128)>, usize>,
    pos: Vec<Pos>,
    val: Vec<Rat>,
    lo: Vec<Option<Bound>>,
    hi: Vec<Option<Bound>>,
    rows: Vec<Vec<Rat>>,
    row_var: Vec<usize>,
    col_var: Vec<usize>,
    /// 구조 변수면 Some(이름)
    origin: Vec<Option<Var>>,
    trail: Vec<(usize, bool, Option<Bound>)>,
    /// 지금까지 계산한 칸의 수
    work: u64,
}

impl Simplex {
    fn fresh(&mut self, origin: Option<Var>, pos: Pos, val: Rat) -> usize {
        self.pos.push(pos);
        self.val.push(val);
        self.lo.push(None);
        self.hi.push(None);
        self.origin.push(origin);
        self.pos.len() - 1
    }

    fn var(&mut self, v: Var) -> usize {
        if let Some(i) = self.names.get(&v) {
            return *i;
        }
        let col = self.col_var.len();
        let i = self.fresh(Some(v), Pos::Col(col), ZERO);
        self.col_var.push(i);
        for r in &mut self.rows {
            r.push(ZERO);
        }
        self.names.insert(v, i);
        self.vars.push(v);
        i
    }

    fn form(&mut self, t: &[(Var, i128)]) -> R<usize> {
        if t.len() == 1 && t[0].1 == 1 {
            return Ok(self.var(t[0].0));
        }
        if let Some(i) = self.forms.get(t) {
            return Ok(*i);
        }
        let ids: Vec<(usize, i128)> = t.iter().map(|x| (self.var(x.0), x.1)).collect();
        let mut row = vec![ZERO; self.col_var.len()];
        let mut val = ZERO;
        for (i, a) in ids {
            let a = Rat::int(a);
            val = val.add(self.val[i].mul(a)?)?;
            match self.pos[i] {
                Pos::Col(c) => row[c] = row[c].add(a)?,
                Pos::Row(r) => {
                    for c in 0..row.len() {
                        let x = self.rows[r][c];
                        if !x.zero() {
                            row[c] = row[c].add(x.mul(a)?)?;
                        }
                    }
                }
            }
        }
        let r = self.rows.len();
        let i = self.fresh(None, Pos::Row(r), val);
        self.rows.push(row);
        self.row_var.push(i);
        self.forms.insert(t.to_vec(), i);
        Ok(i)
    }

    /// 조여진 부등식 `l <= 0`을 넣는다. 곧바로 모순이면 그 이유를 준다.
    fn assert(&mut self, l: &Lin, why: u32) -> R<Option<Farkas>> {
        if l.t.is_empty() {
            return Ok(if l.c > 0 { Some(vec![(why, Rat::int(1))]) } else { None });
        }
        let (x, upper, b) = if l.t[0].1 > 0 {
            (self.form(&l.t)?, true, -l.c)
        } else {
            let t: Vec<_> = l.t.iter().map(|x| (x.0, -x.1)).collect();
            (self.form(&t)?, false, l.c)
        };
        let bound = Bound { v: b, why };
        if upper {
            if self.hi[x].is_some_and(|h| h.v <= b) {
                return Ok(None);
            }
            if let Some(lo) = self.lo[x] {
                if lo.v > b {
                    return Ok(Some(vec![(why, Rat::int(1)), (lo.why, Rat::int(1))]));
                }
            }
            self.trail.push((x, true, self.hi[x]));
            self.hi[x] = Some(bound);
        } else {
            if self.lo[x].is_some_and(|h| h.v >= b) {
                return Ok(None);
            }
            if let Some(hi) = self.hi[x] {
                if hi.v < b {
                    return Ok(Some(vec![(why, Rat::int(1)), (hi.why, Rat::int(1))]));
                }
            }
            self.trail.push((x, false, self.lo[x]));
            self.lo[x] = Some(bound);
        }
        if let Pos::Col(c) = self.pos[x] {
            let b = Rat::int(b);
            let out = self.val[x].cmp(b)? == if upper { Ordering::Greater } else { Ordering::Less };
            if out {
                self.shift(c, b.sub(self.val[x])?)?;
            }
        }
        Ok(None)
    }

    /// 비기저 변수를 delta만큼 움직인다.
    fn shift(&mut self, col: usize, delta: Rat) -> R<()> {
        let x = self.col_var[col];
        self.val[x] = self.val[x].add(delta)?;
        for r in 0..self.rows.len() {
            let a = self.rows[r][col];
            if !a.zero() {
                let b = self.row_var[r];
                self.val[b] = self.val[b].add(a.mul(delta)?)?;
            }
        }
        Ok(())
    }

    fn undo(&mut self, mark: usize) {
        while self.trail.len() > mark {
            let (x, upper, old) = self.trail.pop().unwrap();
            if upper {
                self.hi[x] = old;
            } else {
                self.lo[x] = old;
            }
        }
    }

    fn pivot(&mut self, r: usize, c: usize) -> R<()> {
        // x_r = Σ a_j x_j  →  x_c = x_r/a_c - Σ_{j≠c} (a_j/a_c) x_j
        let mut row = std::mem::take(&mut self.rows[r]);
        let a = row[c];
        self.work += row.len() as u64;
        for (j, x) in row.iter_mut().enumerate() {
            if j == c {
                *x = Rat::int(1).div(a)?;
            } else if !x.zero() {
                *x = x.div(a)?.neg();
            }
        }
        for i in 0..self.rows.len() {
            if i == r {
                continue;
            }
            let k = self.rows[i][c];
            if k.zero() {
                continue;
            }
            self.work += row.len() as u64;
            for j in 0..row.len() {
                if j == c {
                    self.rows[i][j] = k.mul(row[j])?;
                } else if !row[j].zero() {
                    self.rows[i][j] = self.rows[i][j].add(k.mul(row[j])?)?;
                }
            }
        }
        self.rows[r] = row;
        let (xb, xn) = (self.row_var[r], self.col_var[c]);
        self.row_var[r] = xn;
        self.col_var[c] = xb;
        self.pos[xn] = Pos::Row(r);
        self.pos[xb] = Pos::Col(c);
        Ok(())
    }

    fn check(&mut self) -> R<Option<Farkas>> {
        loop {
            // 블랜드 규칙: 가장 작은 번호부터 (무한 반복 방지)
            let mut worst: Option<(usize, usize, bool)> = None;
            self.work += self.rows.len() as u64;
            for r in 0..self.rows.len() {
                let x = self.row_var[r];
                if worst.is_some_and(|w| w.0 < x) {
                    continue;
                }
                if let Some(b) = self.lo[x] {
                    if self.val[x].cmp(Rat::int(b.v))? == Ordering::Less {
                        worst = Some((x, r, true));
                        continue;
                    }
                }
                if let Some(b) = self.hi[x] {
                    if self.val[x].cmp(Rat::int(b.v))? == Ordering::Greater {
                        worst = Some((x, r, false));
                    }
                }
            }
            let Some((x, r, below)) = worst else { return Ok(None) };
            let mut pick: Option<(usize, usize)> = None;
            for c in 0..self.col_var.len() {
                let a = self.rows[r][c];
                if a.zero() {
                    continue;
                }
                let y = self.col_var[c];
                let up = (a.n > 0) == below;
                let room = if up {
                    match self.hi[y] {
                        Some(b) => self.val[y].cmp(Rat::int(b.v))? == Ordering::Less,
                        None => true,
                    }
                } else {
                    match self.lo[y] {
                        Some(b) => self.val[y].cmp(Rat::int(b.v))? == Ordering::Greater,
                        None => true,
                    }
                };
                if room && pick.is_none_or(|p| y < p.0) {
                    pick = Some((y, c));
                }
            }
            let own = if below { self.lo[x] } else { self.hi[x] }.unwrap();
            let Some((_, c)) = pick else {
                let mut why = vec![(own.why, Rat::int(1))];
                for c in 0..self.col_var.len() {
                    let a = self.rows[r][c];
                    if a.zero() {
                        continue;
                    }
                    let y = self.col_var[c];
                    let b = if (a.n > 0) == below { self.hi[y] } else { self.lo[y] }.unwrap();
                    why.push((b.why, Rat { n: a.n.abs(), d: a.d }));
                }
                return Ok(Some(why));
            };
            let theta = Rat::int(own.v).sub(self.val[x])?.div(self.rows[r][c])?;
            self.shift(c, theta)?;
            self.pivot(r, c)?;
        }
    }
}

pub enum Outcome {
    Proved(Proof),
    /// 모든 가정을 만족하면서 목표를 어기는 정수 값
    Counter(HashMap<Var, i128>),
    Unknown(&'static str),
}

enum Res {
    Closed(Proof, Vec<u32>),
    Sat,
    Unknown(&'static str),
}

struct Search {
    sx: Simplex,
    /// (번호, 갈래들, 이미 나눴는가)
    ors: Vec<(u32, Vec<F>, bool)>,
    next: u32,
    nodes: usize,
    limit: usize,
    /// 더 써도 되는 계산량
    work: u64,
    /// ors의 자리마다, 나눈 것이 모순에 실제로 쓰인 정도. 자주 쓰인 것부터 나누면 헛된 갈래가 준다
    heat: Vec<f64>,
    step: f64,
}

fn to_farkas(why: Farkas) -> R<(Proof, Vec<u32>)> {
    let mut m = 1i128;
    for (_, k) in &why {
        m = (m / gcd(m, k.d)).checked_mul(k.d).ok_or(Overflow)?;
    }
    let mut parts: Vec<(u32, i128)> = vec![];
    for (id, k) in why {
        let v = k.n.checked_mul(m / k.d).ok_or(Overflow)?;
        match parts.iter_mut().find(|p| p.0 == id) {
            Some(p) => p.1 = p.1.checked_add(v).ok_or(Overflow)?,
            None => parts.push((id, v)),
        }
    }
    let mut used: Vec<u32> = parts.iter().map(|p| p.0).collect();
    used.sort_unstable();
    Ok((Proof::Farkas(parts), used))
}

impl Search {
    fn add(&mut self, f: &F) -> R<Option<(Proof, Vec<u32>)>> {
        // 모순을 찾아도 번호는 커널과 똑같이 끝까지 매긴다.
        let mut found = None;
        self.add_rec(f, &mut found)?;
        Ok(found)
    }

    fn add_rec(&mut self, f: &F, found: &mut Option<(Proof, Vec<u32>)>) -> R<()> {
        match f {
            F::And(fs) => {
                for g in fs {
                    self.add_rec(g, found)?;
                }
            }
            F::Or(fs) => {
                self.ors.push((self.next, fs.clone(), false));
                self.next += 1;
            }
            F::Le(l) => {
                let id = self.next;
                self.next += 1;
                if found.is_none() {
                    if let Some(w) = self.sx.assert(&tighten(l), id)? {
                        *found = Some(to_farkas(w)?);
                    }
                }
            }
        }
        Ok(())
    }

    fn value(&self, l: &Lin) -> R<Rat> {
        let mut s = Rat::int(l.c);
        for (v, a) in &l.t {
            if let Some(i) = self.sx.names.get(v) {
                s = s.add(self.sx.val[*i].mul(Rat::int(*a))?)?;
            }
        }
        Ok(s)
    }

    fn holds(&self, f: &F) -> R<bool> {
        Ok(match f {
            F::Le(l) => self.value(l)?.n <= 0,
            F::And(fs) => {
                for g in fs {
                    if !self.holds(g)? {
                        return Ok(false);
                    }
                }
                true
            }
            F::Or(fs) => {
                for g in fs {
                    if self.holds(g)? {
                        return Ok(true);
                    }
                }
                false
            }
        })
    }

    /// 변수와 이미 나온 식의 범위만 보고도 거짓인가 (빠른 어림)
    fn hopeless(&self, f: &F) -> bool {
        match f {
            F::Le(l) => {
                if l.t.len() > 1 {
                    let up = l.t[0].1 > 0;
                    let known = if up { self.sx.forms.get(&l.t[..]) } else { self.sx.forms.get(&l.t.iter().map(|x| (x.0, -x.1)).collect::<Vec<_>>()) };
                    if let Some(i) = known {
                        let b = if up { self.sx.lo[*i].map(|b| b.v) } else { self.sx.hi[*i].map(|b| -b.v) };
                        if b.is_some_and(|b| b.saturating_add(l.c) > 0) {
                            return true;
                        }
                    }
                }
                let mut min = l.c;
                for (v, a) in &l.t {
                    let Some(i) = self.sx.names.get(v) else { return false };
                    let b = if *a > 0 { self.sx.lo[*i] } else { self.sx.hi[*i] };
                    let Some(b) = b else { return false };
                    min = min.saturating_add(a.saturating_mul(b.v));
                }
                min > 0
            }
            F::And(fs) => fs.iter().any(|g| self.hopeless(g)),
            F::Or(fs) => fs.iter().all(|g| self.hopeless(g)),
        }
    }

    fn solve(&mut self) -> R<Res> {
        self.nodes += 1;
        if self.nodes > self.limit {
            return Ok(Res::Unknown("탐색 한도 초과"));
        }
        if self.sx.work > self.work {
            return Ok(Res::Unknown("계산량 한도 초과"));
        }
        if let Some(w) = self.sx.check()? {
            let (p, used) = to_farkas(w)?;
            return Ok(Res::Closed(p, used));
        }
        let mut best: Option<(usize, usize)> = None;
        self.heat.resize(self.ors.len().max(self.heat.len()), 0.0);
        for i in 0..self.ors.len() {
            // 나눈 Or는 갈래의 가정들이 대신한다
            let mut sat = self.ors[i].2;
            for b in &self.ors[i].1 {
                if sat || self.holds(b)? {
                    sat = true;
                    break;
                }
            }
            if sat {
                continue;
            }
            let open = self.ors[i].1.iter().filter(|b| !self.hopeless(b)).count();
            let better = |b: (usize, usize)| open <= 1 || (self.heat[i] / open as f64, b.0) > (self.heat[b.1] / b.0 as f64, open);
            if best.is_none_or(better) {
                best = Some((open, i));
                if open <= 1 {
                    break;
                }
            }
        }
        if let Some((_, i)) = best {
            let (id, fs, _) = self.ors[i].clone();
            self.ors[i].2 = true;
            let mut proofs = vec![];
            let mut used = vec![id];
            for f in &fs {
                match self.branch(f)? {
                    (base, end, Res::Closed(p, u)) => {
                        if !u.iter().any(|x| (base..end).contains(x)) {
                            self.ors[i].2 = false;
                            return Ok(Res::Closed(p, u)); // 이 갈래와 무관한 모순
                        }
                        self.heat[i] += self.step;
                        self.step *= 1.02;
                        if self.step > 1e100 {
                            self.heat.iter_mut().for_each(|h| *h *= 1e-100);
                            self.step *= 1e-100;
                        }
                        used.extend(u.into_iter().filter(|x| !(base..end).contains(x)));
                        proofs.push((base, p));
                    }
                    (_, _, other) => return Ok(other),
                }
            }
            self.ors[i].2 = false;
            used.sort_unstable();
            used.dedup();
            return Ok(Res::Closed(Proof::Split(id, proofs), used));
        }
        // 모든 가정이 유리수로는 성립. 정수가 아닌 변수를 나눈다.
        let mut frac = None;
        for v in &self.sx.vars {
            let x = self.sx.val[self.sx.names[v]];
            if x.d != 1 {
                frac = Some((*v, x.n.div_euclid(x.d)));
                break;
            }
        }
        let Some((v, k)) = frac else { return Ok(Res::Sat) };
        let l = Lin { t: vec![(v, 1)], c: -k };
        let mut used = vec![];
        let mut ps = vec![];
        for f in [F::Le(l.clone()), F::Le(negate_le(&l))] {
            match self.branch(&f)? {
                (base, end, Res::Closed(p, u)) => {
                    if !u.iter().any(|x| (base..end).contains(x)) {
                        return Ok(Res::Closed(p, u));
                    }
                    used.extend(u.into_iter().filter(|x| !(base..end).contains(x)));
                    ps.push((base, p));
                }
                (_, _, other) => return Ok(other),
            }
        }
        used.sort_unstable();
        used.dedup();
        let b = ps.pop().unwrap();
        let a = ps.pop().unwrap();
        Ok(Res::Closed(Proof::Cut(l, Box::new([a, b])), used))
    }

    fn branch(&mut self, f: &F) -> R<(u32, u32, Res)> {
        let (mark, ors, base) = (self.sx.trail.len(), self.ors.len(), self.next);
        let hit = self.add(f)?;
        let end = self.next;
        let res = match hit {
            Some((p, u)) => Res::Closed(p, u),
            None => self.solve()?,
        };
        if !matches!(res, Res::Sat) {
            self.sx.undo(mark);
            self.ors.truncate(ors);
        }
        Ok((base, end, res))
    }
}

/// 가정들이 모순임을 보이거나, 모두 만족하는 정수 값을 찾는다. 쓴 계산량만큼 work를 줄인다.
pub fn refute(hyps: &[F], limit: usize, work: &mut u64) -> Outcome {
    let mut s = Search { sx: Simplex::default(), ors: vec![], next: 0, nodes: 0, limit, work: *work, heat: vec![], step: 1.0 };
    let out = s.run(hyps);
    *work = work.saturating_sub(s.sx.work);
    out
}

impl Search {
    fn run(&mut self, hyps: &[F]) -> Outcome {
        let mut hit = None;
        for h in hyps {
            match self.add(h) {
                Ok(Some(p)) if hit.is_none() => hit = Some(p),
                Ok(_) => {}
                Err(_) => return Outcome::Unknown("수가 너무 커짐"),
            }
        }
        if let Some((p, _)) = hit {
            return Outcome::Proved(p);
        }
        match self.solve() {
            Ok(Res::Closed(p, _)) => Outcome::Proved(p),
            Ok(Res::Sat) => Outcome::Counter(self.sx.vars.iter().map(|v| (*v, self.sx.val[self.sx.names[v]].n)).collect()),
            Ok(Res::Unknown(w)) => Outcome::Unknown(w),
            Err(_) => Outcome::Unknown("수가 너무 커짐"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kernel;

    struct Rng(u64);
    impl Rng {
        fn below(&mut self, n: u64) -> u64 {
            self.0 = self.0.wrapping_add(0x9E3779B97F4A7C15);
            let mut z = self.0;
            z = (z ^ (z >> 30)).wrapping_mul(0xBF58476D1CE4E5B9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94D049BB133111EB);
            (z ^ (z >> 31)) % n
        }
    }

    fn random(r: &mut Rng, depth: u32) -> F {
        if depth == 0 || r.below(3) == 0 {
            let mut t: Vec<(Var, i128)> = vec![];
            for v in 0..4 {
                let a = r.below(7) as i128 - 3;
                if a != 0 && r.below(2) == 0 {
                    t.push((v, a));
                }
            }
            return F::Le(Lin { t, c: r.below(13) as i128 - 6 });
        }
        let fs = (0..2 + r.below(2)).map(|_| random(r, depth - 1)).collect();
        if r.below(2) == 0 {
            F::And(fs)
        } else {
            F::Or(fs)
        }
    }

    fn eval(f: &F, x: &[i128]) -> bool {
        match f {
            F::Le(l) => l.t.iter().map(|(v, a)| a * x[*v as usize]).sum::<i128>() + l.c <= 0,
            F::And(fs) => fs.iter().all(|g| eval(g, x)),
            F::Or(fs) => fs.iter().any(|g| eval(g, x)),
        }
    }

    /// 무작위 문제를 전수 탐색과 비교한다: 틀린 증명도, 틀린 반례도 없어야 한다.
    #[test]
    fn agrees_with_brute_force() {
        let mut r = Rng(7);
        let (mut proved, mut refuted) = (0, 0);
        for _ in 0..6000 {
            let mut hyps: Vec<F> = (0..2 + r.below(5)).map(|_| random(&mut r, 2)).collect();
            for v in 0..4 {
                hyps.push(F::Le(Lin { t: vec![(v, 1)], c: -3 }));
                hyps.push(F::Le(Lin { t: vec![(v, -1)], c: -3 }));
            }
            let mut sat = false;
            for n in 0..7i128.pow(4) {
                let x = [n % 7 - 3, n / 7 % 7 - 3, n / 49 % 7 - 3, n / 343 - 3];
                if hyps.iter().all(|h| eval(h, &x)) {
                    sat = true;
                    break;
                }
            }
            match refute(&hyps, 100_000, &mut 1_000_000_000) {
                Outcome::Proved(p) => {
                    assert!(!sat, "거짓 증명");
                    kernel::check(&hyps, &p).expect("커널이 증명서를 거부");
                    proved += 1;
                }
                Outcome::Counter(m) => {
                    let x: Vec<i128> = (0..4).map(|v| m.get(&v).copied().unwrap_or(0)).collect();
                    assert!(hyps.iter().all(|h| eval(h, &x)), "거짓 반례");
                    refuted += 1;
                }
                Outcome::Unknown(w) => panic!("{w}"),
            }
        }
        assert!(proved > 500 && refuted > 500, "{proved} {refuted}");
    }
}
