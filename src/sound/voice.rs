//! 넓힌 합성기: 층 하나를 정수로만 만든다.
//!
//! 층은 파형 → 거르개 → 크기의 변화를 차례로 지나고, 가장 큰 표본이 `volume` 이 되게 맞춰 바탕에 겹친다.
//! 위상, 거르개, 잡음의 씨앗은 모두 이 층 안에만 있다. 앞에 무엇이 울렸든 같은 층은 같은 표본이다.
//! 옛 열쇠만 쓴 소리는 여기로 오지 않고 sound.rs 의 옛 합성기가 만든다.

use super::{roll, span, EDGE, RATE};
use crate::ir::{Tone, Wave, Whole};

/// 크기 1
pub(super) const ONE: i64 = 1 << 24;
/// 파형의 한 바퀴
const TURN: i64 = 1 << 32;
/// 높이와 거르개는 이만큼의 표본마다 다시 셈한다 (0.36밀리초)
const STEP: i64 = 16;
/// attack 을 0 으로 적어도 이만큼의 표본에 걸쳐 커진다 (0.7밀리초). 갑자기 시작하면 딱 소리가 난다
const RISE: i64 = 32;
/// 원주율 x ONE
const PI: i64 = 52_707_179;

/// 곱한다. 0 쪽으로 버리므로 되먹임이 있는 거르개도 언젠가 0 이 된다
pub(super) fn mul(a: i64, b: i64) -> i64 {
    a * b / ONE
}
/// x 를 k 번 곱한 것 (x 는 0~ONE)
fn power(x: i64, k: i64) -> i64 {
    (1..k).fold(x, |y, _| mul(y, x))
}
/// 1 에서 0 으로. 굽은 정도 k 가 클수록 처음에 빨리 준다
fn fall(i: i64, n: i64, k: i64) -> i64 {
    power(ONE - i.clamp(0, n) * ONE / n.max(1), k)
}

/// 씨앗에서 뽑은 수 (-ONE ~ ONE)
fn draw(seed: &mut u32) -> i64 {
    roll(seed) * (ONE / 32768)
}

/// 세모파의 한 점. 떨림에 쓴다. 옛 떨림처럼 0 에서 시작해 내려간다
fn triangle(p: i64) -> i64 {
    let q = (p + TURN * 3 / 4) % TURN;
    ONE - (q - TURN / 2).abs() / (TURN / 4 / ONE)
}
/// 포물선 둘을 다듬은 사인. sin() 은 운영체제마다 끝자리가 다르다
fn sine(p: i64) -> i64 {
    let half = p % TURN / (TURN / 2 / ONE);
    let (x, sign) = if half < ONE { (half, 1) } else { (half - ONE, -1) };
    let y = 4 * mul(x, ONE - x);
    sign * (y + (mul(y, y) - y) * 225 / 1000)
}

/// 위상이 p 에서 d 만큼 가는 동안의 평균. 점이 아니라 넓이를 재므로 높은 음에서도 엉뚱한 울림이 적다.
/// 한 바퀴의 넓이는 어느 파형이나 0 이다 (네모파는 폭 때문에 치우치는 만큼을 뺀다)
fn average(w: Wave, p: i64, d: i64, duty: i64) -> i64 {
    let square = |q: i64| ((q as u64 * q as u64) >> 32) as i64;
    let area = |q: i64| match w {
        Wave::Saw => q - square(q),
        Wave::Triangle if q < TURN / 4 => 2 * square(q),
        Wave::Triangle if q < TURN / 4 * 3 => 2 * q - 2 * square(q) - TURN / 4,
        Wave::Triangle => 2 * square(TURN - q),
        _ => (if q < TURN / 100 * duty { q } else { TURN / 100 * duty * 2 - q }) - q / 100 * (2 * duty - 100),
    };
    (area((p + d) % TURN) - area(p)) * ONE / d
}

/// i 번째 표본에서의 높이 (Hz x 65536). root 는 바뀌기 전의 높이, n 은 그 소리나 층의 길이
fn height(t: &Tone, root: i64, i: i64, n: i64) -> i64 {
    let mut f = root;
    if t.slide != 0 {
        let over = if t.slide_ms > 0 { span(t.slide_ms) } else { n };
        f += t.slide * (ONE - fall(i, over, t.slide_curve)) / 256;
    }
    if t.jump != 0 && i >= span(t.jump_at) {
        f += t.jump << 16;
    }
    if t.vibrato != 0 {
        f += t.vibrato * triangle(i * t.vibrato_rate * TURN / RATE % TURN) / 256;
    }
    f
}

/// 층의 거르개. low_pass 는 resonance 가 0 이면 한 번, 아니면 두 번 깎고 그 자리를 세운다. high_pass 는 한 번 깎는다
#[derive(Default)]
struct Filter {
    /// 두 번 깎는 것: 셈에 쓰는 계수 셋과 기억 둘 (Zavalishin 의 꼴. 어떤 값에서도 발산하지 않는다)
    a: [i64; 3],
    s: [i64; 2],
    /// 한 번 깎는 것들: 계수, 지난 결과, 지난 입력
    low: (i64, i64),
    high: (i64, i64, i64),
}
impl Filter {
    /// hz 는 0 이면 깎지 않는다
    fn tune(&mut self, low: i64, resonance: i64, high: i64) {
        let turn = |hz: i64| 2 * PI / RATE * hz;
        self.high.0 = ONE * ONE / (turn(high) + ONE);
        if low > 0 && resonance == 0 {
            self.low.0 = turn(low) * ONE / (turn(low) + ONE);
        } else if low > 0 {
            // tan 을 분수로 어림한다. 20kHz 까지 5% 안에서 맞고, 어느 컴퓨터에서나 같다
            let y = PI / RATE * low.min(20_000);
            let g = mul(y, 15 * ONE - mul(y, y)) * ONE / (15 * ONE - 6 * mul(y, y));
            let k = (1414 - 13 * resonance.min(100)) * ONE / 1000;
            self.a[0] = ONE * ONE / (ONE + mul(g, g + k));
            self.a[1] = mul(g, self.a[0]);
            self.a[2] = mul(g, self.a[1]);
        }
    }
    fn pass(&mut self, mut x: i64, low: bool, resonant: bool) -> i64 {
        if low && resonant {
            let d = x - self.s[1];
            let band = mul(self.a[0], self.s[0]) + mul(self.a[1], d);
            x = self.s[1] + mul(self.a[1], self.s[0]) + mul(self.a[2], d);
            self.s = [2 * band - self.s[0], 2 * x - self.s[1]];
        } else if low {
            self.low.1 += mul(self.low.0, x - self.low.1);
            x = self.low.1;
        }
        let y = mul(self.high.0, self.high.1 + x - self.high.2);
        self.high = (self.high.0, y, x);
        y
    }
}

/// 튀는 알갱이: 길이와 크기가 제각각인 짧은 소리들로 나눈다. 파편, 불티, 자갈
struct Grain {
    every: i64,
    long: i64,
    left: i64,
    loud: i64,
}
impl Grain {
    fn next(&mut self, seed: &mut u32) -> i64 {
        if self.left == 0 {
            // 평균의 절반에서 한 배 반까지. 큰 알갱이는 드물다
            self.long = (self.every * (ONE + draw(seed) / 2) / ONE).max(RISE);
            self.left = self.long;
            self.loud = power(draw(seed).abs(), 2);
        }
        self.left -= 1;
        let age = self.long - self.left;
        mul(self.loud, power(self.left * ONE / self.long, 2)) * age.min(RISE) / RISE
    }
}

/// 층 하나의 표본들. 가장 큰 것이 volume % 이다. `whole` 은 소리 전체의 표본 수, `nth` 는 층의 차례 (바탕이 0)
pub(super) fn layer(t: &Tone, base: &Tone, whole: i64, nth: usize) -> Vec<i64> {
    let start = span(t.at);
    // 소리보다 늦게 끝나는 층도 제 끝에서는 조용해진다
    let n = span(t.ms).min(whole - start).max(1);
    let wave = if t.wave == Wave::Same { base.wave } else { t.wave };
    let duty = if t.duty == 0 { base.duty } else { t.duty }.clamp(1, 99);
    let mut seed = if t.seed > 0 { t.seed as u32 } else { nth as u32 + 1 };
    let mut grain = Grain { every: RATE / t.grain.max(1), long: 1, left: 0, loud: 0 };

    // 크기: 커지고(attack), level 로 내려가고(decay), 머물고(sustain), 남은 동안 사라진다. 끝은 언제나 조용하다
    let level = t.level.clamp(0, 100) * ONE / 100;
    let rise = span(t.attack).max(RISE).min(n);
    let decay = if level < ONE { span(t.decay).max(EDGE) } else { 0 };
    let flat = (rise + decay + span(t.sustain)).min(n - EDGE).max(0);
    let loud = |i: i64| {
        let held = if i < rise { i * ONE / rise } else { level + mul(ONE - level, fall(i - rise, decay, t.curve)) * (i < rise + decay) as i64 };
        mul(held, fall(i - flat, n - flat, t.curve))
    };

    let (mut phase, mut hiss) = (0, 0);
    let mut filter = Filter::default();
    let mut d = 0;
    let mut out: Vec<i64> = Vec::with_capacity(n as usize);
    for i in 0..n {
        if i % STEP == 0 {
            let root = if t.freq > 0 { t.freq << 16 } else { height(base, base.freq << 16, start + i, whole) * t.pitch / 100 };
            d = height(t, root, i, n).clamp(20 << 16, 16_000 << 16) * (TURN >> 16) / RATE;
            let low = if t.low_pass > 0 { (t.low_pass + mul(t.sweep, ONE - fall(i, n, t.curve))).clamp(20, 20_000) } else { 0 };
            // 치우침(0Hz)은 언제나 깎는다
            filter.tune(low, t.resonance, t.high_pass.max(20));
        }
        let end = phase + d;
        let mut v = match wave {
            Wave::Noise => draw(&mut seed),
            Wave::Rough => ONE - 2 * ONE * (end % TURN >= TURN / 100 * duty) as i64,
            Wave::Sine => sine(phase + d / 2),
            _ => average(wave, phase, d, duty),
        };
        if t.noise > 0 {
            // 한 바퀴를 돌 때마다 새 값을 뽑는다. 표본 도중에 바뀌면 그만큼 섞는다
            let before = hiss;
            let after = (end - TURN).max(0);
            if end >= TURN {
                hiss = draw(&mut seed);
            }
            let mean = before + (hiss - before) * (after * 256 / d) / 256;
            v = (v * (100 - t.noise) + mean * t.noise) / 100;
        }
        phase = end % TURN;
        if t.grain > 0 {
            v = mul(v, grain.next(&mut seed));
        }
        out.push(mul(filter.pass(v, t.low_pass > 0, t.resonance > 0), loud(i)));
    }
    let top = out.iter().map(|v| v.abs()).max().unwrap_or(0).max(1);
    let full = ONE * t.volume.max(0) / 100;
    out.iter_mut().for_each(|v| *v = *v * full / top);
    out
}

/// 층까지 합친 소리 전체를 깎고 천천히 커지게 한다. 깎아서 작아진 층을 도로 키우지 않는다
pub(super) fn finish(sum: &mut [[i64; 2]], w: &Whole) {
    if *w == Whole::default() {
        return;
    }
    let mut ears = [Filter::default(), Filter::default()];
    ears.iter_mut().for_each(|f| f.tune(w.low_pass, 0, w.high_pass));
    let rise = span(w.attack);
    for (i, v) in sum.iter_mut().enumerate() {
        let up = (i as i64).min(rise) * ONE / rise.max(1);
        for (x, f) in v.iter_mut().zip(&mut ears) {
            *x = f.pass(*x, w.low_pass > 0, false);
            if rise > 0 {
                *x = mul(*x, up);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 어림한 것들이 진짜와 얼마나 가까운가
    #[test]
    fn integer_curves_are_close_to_the_real_ones() {
        for i in 0..4000 {
            let p = TURN / 4000 * i;
            let x = i as f64 / 4000.0;
            let real = (x * std::f64::consts::TAU).sin();
            assert!((sine(p) as f64 / ONE as f64 - real).abs() < 0.002, "{x}");
            let real = 1.0 - 4.0 * ((x + 0.75).fract() - 0.5).abs();
            assert!((triangle(p) as f64 / ONE as f64 - real).abs() < 1e-5, "{x}");
        }
        // 깎는 자리: 그 높이의 사인이 0.707 배가 된다 (resonance 가 거의 없을 때)
        for hz in [200, 1000, 5000, 12_000] {
            let mut f = Filter::default();
            f.tune(hz, 1, 0);
            let mut phase = 0;
            let out: Vec<i64> = (0..20_000)
                .map(|_| {
                    phase = (phase + hz * TURN / RATE) % TURN;
                    f.pass(sine(phase), true, true)
                })
                .collect();
            let top = out[10_000..].iter().map(|v| v.abs()).max().unwrap() as f64 / ONE as f64;
            assert!((top - 0.71).abs() < 0.04, "{hz} {top}");
        }
    }

    /// 파형의 평균은 촘촘히 재서 평균 낸 것과 같고, 치우치지 않는다
    #[test]
    fn averages_match_fine_sampling() {
        let point = |w: Wave, x: f64, duty: f64| match w {
            Wave::Saw => 1.0 - 2.0 * x,
            Wave::Triangle => 1.0 - 4.0 * ((x + 0.25).fract() - 0.5).abs(),
            _ => (if x < duty { 1.0 } else { -1.0 }) - (2.0 * duty - 1.0),
        };
        for (w, duty) in [(Wave::Saw, 50), (Wave::Triangle, 50), (Wave::Square, 50), (Wave::Square, 20), (Wave::Square, 85)] {
            for hz in [20i64, 441, 3000, 15_999] {
                let d = hz * TURN / RATE;
                let (mut p, mut sum) = (0, 0i64);
                for _ in 0..500 {
                    let v = average(w, p, d, duty) as f64 / ONE as f64;
                    let fine = (0..400).map(|i| point(w, ((p as f64 + d as f64 * (i as f64 + 0.5) / 400.0) / TURN as f64).fract(), duty as f64 / 100.0)).sum::<f64>() / 400.0;
                    assert!((v - fine).abs() < 0.006, "{w:?} {duty} {hz}: {v} {fine}");
                    p = (p + d) % TURN;
                    sum += average(w, p, d, duty);
                }
                assert!(hz < 441 || (sum / 500).abs() < ONE / 50, "{w:?} {duty} {hz} {sum}");
            }
        }
    }
}
