//! 되울림: 효과음이 울리는 곳. 방, 큰 홀, 동굴, 메아리.
//!
//! 진짜 공간을 흉내 내는 것이 아니라 네 곳이 귀에 서로 다르게 들리는 것이 목표다. 믹서가 곳마다 하나씩만 두고,
//! 울리는 효과음들이 저마다의 `wet` 만큼 흘려 넣는다. 그래서 소리가 몇이든 드는 힘과 기억은 곳의 수로 정해진다.
//! 정수로만 셈하고 언제나 0 쪽으로 버리므로, 되돌던 소리는 반드시 완전한 0 이 되어 멈춘다.

use crate::ir::Space;

/// 안에서는 표본보다 이만큼 잘게 셈한다. 사라지는 소리의 끝이 거칠어지지 않는다
const FINE: i64 = 64;
/// 비율의 1
const UNIT: i64 = 4096;
/// 한 칸에 담는 가장 큰 값. 효과음 여덟이 가장 크게 울려도 이것의 1% 에 못 미친다
const MOST: i64 = 1 << 30;
/// 곳에 들어가기 전에 이보다 낮은 소리(120Hz)를 덜어 낸다. 낮은 소리가 되돌면 웅웅거리기만 한다
const LOW_CUT: i64 = 4026;

/// 곳 하나의 모양. 길이는 표본의 수이고, 서로 나누어떨어지지 않아야 한 높이만 울리지 않는다
struct Plan {
    /// 첫 되울림까지 더 기다리는 시간
    wait: usize,
    /// 되울림을 촘촘하게 흩는 두 단계
    smear: [usize; 2],
    /// 되도는 줄들의 길이와, 한 바퀴를 돌고 남는 크기 (10^(-3 x 길이 / 60dB 줄어드는 시간)).
    /// 여덟이면 서로 고루 섞이고, 둘이면 왼쪽과 오른쪽을 번갈아 오가는 메아리다
    lines: &'static [(usize, i64)],
    /// 한 바퀴를 돌 때 높은 소리가 남는 정도. 작을수록 어둡다
    bright: i64,
    /// 들리는 크기. wet 100 이면 짧은 잡음의 되울림이 본디 소리와 비슷한 힘이 되게 맞췄다
    loud: i64,
}
const ROOM: Plan = Plan { wait: 41, smear: [113, 37], lines: &[(401, 3366), (487, 3227), (563, 3109), (641, 2993), (719, 2881), (797, 2773), (877, 2666), (967, 2551)], bright: 2600, loud: 2400 };
const HALL: Plan =
    Plan { wait: 331, smear: [347, 127], lines: &[(1361, 3553), (1601, 3465), (1847, 3378), (2069, 3300), (2297, 3222), (2539, 3142), (2777, 3065), (3019, 2988)], bright: 2400, loud: 2300 };
const CAVE: Plan =
    Plan { wait: 881, smear: [89, 31], lines: &[(2423, 3540), (2903, 3439), (3331, 3351), (3767, 3264), (4139, 3192), (4583, 3108), (4999, 3031), (5407, 2957)], bright: 1200, loud: 3800 };
const ECHO: Plan = Plan { wait: 1, smear: [1, 1], lines: &[(6301, 1900), (6301, 1900)], bright: 2200, loud: 6000 };

/// 지나간 표본들
struct Line {
    v: Vec<i32>,
    at: usize,
}
impl Line {
    fn new(n: usize) -> Line {
        Line { v: vec![0; n], at: 0 }
    }
    fn old(&self) -> i64 {
        self.v[self.at] as i64
    }
    /// 하나를 넣고, 이 줄의 길이만큼 전에 넣은 것을 꺼낸다
    fn turn(&mut self, x: i64) -> i64 {
        let old = self.old();
        self.v[self.at] = x.clamp(-MOST, MOST) as i32;
        self.at = if self.at + 1 == self.v.len() { 0 } else { self.at + 1 };
        old
    }
}

pub(super) struct Place {
    plan: &'static Plan,
    wait: Line,
    smear: [Line; 2],
    lines: Vec<Line>,
    /// 줄마다 높은 소리를 덜어 낸 결과이자 그 기억
    dull: [i64; 8],
    /// 낮은 소리를 덜어 내는 기억: 지난 입력과 결과
    cut: [i64; 2],
    /// 이만큼 더 0 만 적으면 안이 모두 0 이다
    left: usize,
}
impl Place {
    /// `Dry` 이면 없다
    pub(super) fn new(s: Space) -> Option<Place> {
        let plan = match s {
            Space::Dry => return None,
            Space::Room => &ROOM,
            Space::Hall => &HALL,
            Space::Cave => &CAVE,
            Space::Echo => &ECHO,
        };
        let lines = plan.lines.iter().map(|l| Line::new(l.0)).collect();
        Some(Place { plan, wait: Line::new(plan.wait), smear: plan.smear.map(Line::new), lines, dull: [0; 8], cut: [0; 2], left: 0 })
    }

    /// 아직 되울리는가
    pub(super) fn busy(&self) -> bool {
        self.left > 0
    }

    /// 쓰는 기억 (바이트)
    pub(super) fn bytes(&self) -> usize {
        [&self.wait].into_iter().chain(&self.smear).chain(&self.lines).map(|l| l.v.len() * size_of::<i32>()).sum()
    }

    /// 표본 하나를 흘려 넣고, 되울린 소리의 가운데와 오른쪽으로 치우친 만큼을 받는다
    pub(super) fn step(&mut self, x: i64) -> [i64; 2] {
        if x == 0 && self.left == 0 {
            return [0; 2];
        }
        let x = x * FINE;
        self.cut = [x, (self.cut[1] + x - self.cut[0]) * LOW_CUT / UNIT];
        let mut any = self.cut[1];
        let mut x = self.wait.turn(self.cut[1]);
        for s in &mut self.smear {
            let y = s.old() - x * 5 / 8;
            let back = x + y * 5 / 8;
            s.turn(back);
            any |= back;
            x = y;
        }
        let mut sides = [0; 2];
        for (i, (d, l)) in self.dull.iter_mut().zip(&self.lines).enumerate() {
            *d = (l.old() * self.plan.bright + *d * (UNIT - self.plan.bright)) / UNIT;
            sides[i.count_ones() as usize % 2] += *d;
            any |= *d;
        }
        let [l, r] = sides;
        let pong = self.lines.len() == 2;
        // 모두의 합의 넷째를 저마다에서 빼면 힘은 그대로이면서 여덟 줄이 고루 섞인다 (Householder)
        let share = (l + r) / 4;
        for (i, (line, (_, keep))) in self.lines.iter_mut().zip(self.plan.lines).enumerate() {
            let back = match (pong, i) {
                (true, 0) => x + self.dull[1] * keep / UNIT,
                (true, _) => self.dull[0] * keep / UNIT,
                (false, _) => x + (self.dull[i] - share) * keep / UNIT,
            };
            line.turn(back);
            any |= back;
        }
        let longest = self.lines.iter().chain(&self.smear).map(|l| l.v.len()).fold(self.plan.wait, usize::max);
        self.left = if any != 0 { longest } else { self.left.saturating_sub(1) };
        // 메아리는 한쪽 귀에만 들리지 않게 좌우로 조금만 벌린다
        let side = if pong { (r - l) * 2 / 5 } else { r - l };
        [l + r, side].map(|v| v * self.plan.loud / UNIT / (2 * FINE))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: [Space; 4] = [Space::Room, Space::Hall, Space::Cave, Space::Echo];

    /// 네 곳이 서로 다르다: 첫 되울림이 오는 때, 사라지는 데 걸리는 시간
    #[test]
    fn places_differ_and_end_in_silence() {
        let mut all = vec![];
        for s in ALL {
            let mut p = Place::new(s).unwrap();
            // 짧은 잡음 한 번
            let mut seed = 5;
            let v: Vec<i64> = (0..300_000).map(|i| p.step(if i < 1000 { crate::sound::roll(&mut seed) / 8 } else { 0 })).map(|[m, s]| m * m + s * s).collect();
            let first = v.iter().position(|e| *e > 100).unwrap() as i64 * 1000 / 44100;
            // 남은 힘이 60dB 줄어드는 때
            let all_left: i64 = v.iter().sum();
            let mut left = all_left;
            let gone = v.iter().position(|e| {
                left -= e;
                left < all_left / 1_000_000
            });
            all.push((first, gone.unwrap() as i64 * 1000 / 44100));
            // 끝에는 0 이 아니라 정말 아무것도 없다. 그래서 쉬는 곳은 셈하지 않는다
            assert!(!p.busy() && p.lines.iter().chain(&p.smear).chain([&p.wait]).all(|l| l.v.iter().all(|x| *x == 0)) && p.dull == [0; 8], "{s:?}");
            assert_eq!(p.step(0), [0; 2]);
        }
        let near = |a: (i64, i64), b: (i64, i64)| (a.0 - b.0).abs() <= 8 && (a.1 - b.1).abs() * 10 <= b.1;
        for (got, want) in all.iter().zip([(10, 300), (38, 1260), (74, 2070), (142, 1160)]) {
            assert!(near(*got, want), "{all:?}");
        }
    }

    /// 가장 큰 소리가 끝없이 들어와도 넘치지 않고, 그치면 멈춘다
    #[test]
    fn places_never_run_away() {
        // 효과음 여덟과 사라지는 것 여덟이 모두 가장 크게, wet 100 으로
        const LOUD: i64 = 9000 * 16;
        for s in ALL {
            for hz in [0i64, 30, 137, 441, 2000, 11025] {
                let mut p = Place::new(s).unwrap();
                let mut most = 0;
                for i in 0..200_000i64 {
                    let x = if hz == 0 || i * hz * 2 / 44100 % 2 == 0 { LOUD } else { -LOUD };
                    let [m, s] = p.step(x);
                    most = most.max(m.abs() + s.abs());
                }
                let full = p.lines.iter().flat_map(|l| &l.v).map(|x| x.unsigned_abs()).max().unwrap() as i64;
                assert!(most < LOUD * 20 && full < MOST / 4, "{s:?} {hz} {most} {full}");
                for _ in 0..400_000 {
                    p.step(0);
                }
                assert!(!p.busy(), "{s:?} {hz}");
            }
        }
        // 넷을 다 두어도 쓰는 기억은 정해져 있다
        let bytes: usize = ALL.iter().map(|s| Place::new(*s).unwrap().bytes()).sum();
        assert!(bytes < 300_000 && Place::new(Space::Dry).is_none(), "{bytes}");
    }
}
