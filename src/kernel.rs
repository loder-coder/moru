//! 신뢰 커널: 증명서를 검사하는 유일한 코드.
//!
//! 증명기(solver.rs)는 신뢰하지 않는다. 증명기가 무엇을 주장하든, 여기서 증명서가
//! 통과하지 못하면 증명된 것이 아니다. 그래서 이 파일은 작고, 다른 모듈에 의존하지 않는다.
//!
//! 논리: 정수 변수에 대한 선형 부등식(`lin <= 0`)과 그 And/Or.
//! 증명서는 "가정들이 동시에 참일 수 없다"를 보인다. 목표 G의 증명은 가정에 ¬G를 넣어 만든다.

use std::collections::HashMap;

pub type Var = u32;

/// Σ aᵢ·xᵢ + c. 항은 변수 번호순이고 계수는 0이 아니다.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct Lin {
    pub t: Vec<(Var, i128)>,
    pub c: i128,
}

/// `Le(l)`은 l <= 0. `And([])`은 참, `Or([])`은 거짓.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum F {
    Le(Lin),
    And(Vec<F>),
    Or(Vec<F>),
}

#[derive(Clone, Debug)]
pub enum Proof {
    /// 음이 아닌 계수로 가정들을 더하면 `양수 <= 0`이 된다.
    Farkas(Vec<(u32, i128)>),
    /// Or 가정을 갈래별로 나눈다. 각 갈래의 (시작 번호, 증명).
    Split(u32, Vec<(u32, Proof)>),
    /// 정수이므로 l <= 0 이거나 l >= 1 이다.
    Cut(Lin, Box<[(u32, Proof); 2]>),
}

impl Proof {
    pub fn size(&self) -> usize {
        match self {
            Proof::Farkas(_) => 1,
            Proof::Split(_, bs) => 1 + bs.iter().map(|b| b.1.size()).sum::<usize>(),
            Proof::Cut(_, bs) => 1 + bs[0].1.size() + bs[1].1.size(),
        }
    }
}

fn gcd(a: i128, b: i128) -> i128 {
    let (mut a, mut b) = (a.abs(), b.abs());
    while b != 0 {
        (a, b) = (b, a % b);
    }
    a
}

/// 계수의 최대공약수로 나누고 상수를 정수로 조인다. 정수해 집합은 그대로다.
pub fn tighten(l: &Lin) -> Lin {
    let g = l.t.iter().fold(0, |g, x| gcd(g, x.1));
    if g <= 1 {
        return l.clone();
    }
    // Σ g·aᵢxᵢ + c <= 0  ⇔  Σ aᵢxᵢ + ceil(c/g) <= 0
    let c = -((-l.c).div_euclid(g));
    Lin { t: l.t.iter().map(|x| (x.0, x.1 / g)).collect(), c }
}

/// l >= 1, 곧 (l <= 0)의 부정.
pub fn negate_le(l: &Lin) -> Lin {
    Lin { t: l.t.iter().map(|x| (x.0, -x.1)).collect(), c: 1 - l.c }
}

/// 가정을 번호와 함께 넣는다. And는 풀어서 연속된 번호를 준다.
fn insert(ctx: &mut HashMap<u32, F>, f: &F, next: &mut u32, added: &mut Vec<u32>) -> Result<(), String> {
    match f {
        F::And(fs) => {
            for g in fs {
                insert(ctx, g, next, added)?;
            }
            Ok(())
        }
        _ => {
            let v = match f {
                F::Le(l) => F::Le(tighten(l)),
                other => other.clone(),
            };
            if ctx.insert(*next, v).is_some() {
                return Err(format!("가정 번호 {} 중복", next));
            }
            added.push(*next);
            *next = next.checked_add(1).ok_or("번호 초과")?;
            Ok(())
        }
    }
}

fn verify(ctx: &mut HashMap<u32, F>, p: &Proof) -> Result<(), String> {
    match p {
        Proof::Farkas(parts) => {
            let mut sum: HashMap<Var, i128> = HashMap::new();
            let mut c: i128 = 0;
            for (id, k) in parts {
                if *k < 0 {
                    return Err("음수 계수".into());
                }
                let Some(F::Le(l)) = ctx.get(id) else {
                    return Err(format!("가정 {} 은(는) 부등식이 아님", id));
                };
                for (v, a) in &l.t {
                    let e = sum.entry(*v).or_insert(0);
                    let m = a.checked_mul(*k).ok_or("넘침")?;
                    *e = e.checked_add(m).ok_or("넘침")?;
                }
                c = c.checked_add(l.c.checked_mul(*k).ok_or("넘침")?).ok_or("넘침")?;
            }
            if sum.values().any(|a| *a != 0) {
                return Err("변수가 소거되지 않음".into());
            }
            if c <= 0 {
                return Err("모순이 아님".into());
            }
            Ok(())
        }
        Proof::Split(id, branches) => {
            let Some(F::Or(fs)) = ctx.get(id) else {
                return Err(format!("가정 {} 은(는) Or가 아님", id));
            };
            let fs = fs.clone();
            if fs.len() != branches.len() {
                return Err("갈래 수 불일치".into());
            }
            for (f, b) in fs.iter().zip(branches) {
                branch(ctx, f, b)?;
            }
            Ok(())
        }
        Proof::Cut(l, bs) => {
            branch(ctx, &F::Le(l.clone()), &bs[0])?;
            branch(ctx, &F::Le(negate_le(l)), &bs[1])
        }
    }
}

fn branch(ctx: &mut HashMap<u32, F>, f: &F, b: &(u32, Proof)) -> Result<(), String> {
    let mut next = b.0;
    let mut added = vec![];
    insert(ctx, f, &mut next, &mut added)?;
    verify(ctx, &b.1)?;
    for id in added {
        ctx.remove(&id);
    }
    Ok(())
}

/// 가정들이 모순임을 증명서가 정말로 보이는지 검사한다.
pub fn check(hyps: &[F], proof: &Proof) -> Result<(), String> {
    let mut ctx = HashMap::new();
    let mut next = 0;
    let mut added = vec![];
    for h in hyps {
        insert(&mut ctx, h, &mut next, &mut added)?;
    }
    verify(&mut ctx, proof)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn le(t: &[(Var, i128)], c: i128) -> F {
        F::Le(Lin { t: t.to_vec(), c })
    }

    #[test]
    fn accepts_a_real_contradiction() {
        // x <= 3, x >= 4
        let h = [le(&[(0, 1)], -3), le(&[(0, -1)], 4)];
        assert!(check(&h, &Proof::Farkas(vec![(0, 1), (1, 1)])).is_ok());
    }

    #[test]
    fn rejects_forged_proofs() {
        let h = [le(&[(0, 1)], -4), le(&[(0, -1)], 4)]; // x = 4 가능
        assert!(check(&h, &Proof::Farkas(vec![(0, 1), (1, 1)])).is_err());
        assert!(check(&h, &Proof::Farkas(vec![(0, 1), (1, -1)])).is_err());
        assert!(check(&h, &Proof::Farkas(vec![(0, 1)])).is_err());
        assert!(check(&h, &Proof::Farkas(vec![(9, 1)])).is_err());
        assert!(check(&h, &Proof::Split(0, vec![])).is_err());
        // 갈래 하나를 빼먹은 증명
        let h = [F::Or(vec![le(&[], 1), le(&[], 0)])];
        assert!(check(&h, &Proof::Split(0, vec![(10, Proof::Farkas(vec![(10, 1)]))])).is_err());
        // 이미 쓰인 번호를 덮어쓰려는 증명
        let h = [F::Or(vec![le(&[], 1)]), le(&[], 0)];
        assert!(check(&h, &Proof::Split(0, vec![(1, Proof::Farkas(vec![(1, 1)]))])).is_err());
    }

    #[test]
    fn a_branch_fact_does_not_leak() {
        // 첫 갈래의 가정을 두 번째 갈래에서 쓰면 거부
        let h = [F::Or(vec![le(&[], 1), le(&[], 0)])];
        let p = Proof::Split(0, vec![(5, Proof::Farkas(vec![(5, 1)])), (6, Proof::Farkas(vec![(5, 1)]))]);
        assert!(check(&h, &p).is_err());
    }

    #[test]
    fn integer_tightening() {
        // 2x <= 1, 2x >= 1  → 정수에서는 모순
        let h = [le(&[(0, 2)], -1), le(&[(0, -2)], 1)];
        assert!(check(&h, &Proof::Farkas(vec![(0, 1), (1, 1)])).is_ok());
    }
}
