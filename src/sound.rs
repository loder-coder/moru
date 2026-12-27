//! 소리: 효과음과 음악의 합성, 준비된 효과음(preset), 여럿을 섞는 믹서.
//!
//! 소리 장치도 시계도 모른다. 같은 선언이면 같은 파형이, 같은 틱들이면 같은 소리가 나온다.
//! 그래서 장치가 없는 컴퓨터에서도 표본 하나하나까지 시험할 수 있다. 장치에 내보내는 일은 play.rs 가 한다.

use crate::ir::{Beat, MusicD, Shape, SoundD, Voice, Wave};
use serde_json::{json, Value};

pub const RATE: i64 = 44100;

/// 준비된 효과음. 이름은 게임에서 하는 일이고, 모든 값은 sound 안에서 바꿀 수 있다
pub const PRESETS: [(&str, Shape); 10] = {
    use Wave::*;
    const fn base(wave: Wave, freq: i64, slide: i64, ms: i64, volume: i64) -> Shape {
        Shape { freq, slide, ms, volume, wave, attack: 2, ..Shape::PLAIN }
    }
    [
        // 짧게 솟는 한 번
        ("Pickup", Shape { sustain: 25, ..base(Square, 620, 560, 120, 30) }),
        // 두 음: 시(B5)에서 미(E6)로
        ("Coin", Shape { jump: 331, jump_at: 70, sustain: 110, ..base(Square, 988, 0, 420, 28) }),
        ("Jump", Shape { duty: 35, sustain: 40, low_pass: 5000, ..base(Square, 240, 430, 190, 32) }),
        // 짧고 거친 한 방
        ("Hit", Shape { noise: 65, sustain: 15, low_pass: 6000, ..base(Saw, 480, -400, 140, 60) }),
        // 큰 소리로 시작해 낮게 깔리며 사라진다
        ("Explosion", Shape { noise: 100, sustain: 90, low_pass: 2600, attack: 4, priority: 7, ..base(Saw, 2400, -2250, 800, 85) }),
        ("Laser", Shape { duty: 25, sustain: 20, high_pass: 200, ..base(Square, 1700, -1450, 210, 40) }),
        ("Powerup", Shape { sustain: 260, vibrato: 45, vibrato_rate: 14, priority: 6, ..base(Square, 360, 720, 620, 28) }),
        // 떨리며 내려앉는다
        ("Death", Shape { sustain: 160, noise: 12, vibrato: 35, vibrato_rate: 9, low_pass: 3500, priority: 8, ..base(Saw, 560, -490, 900, 42) }),
        ("Confirm", Shape { jump: 330, jump_at: 55, sustain: 60, priority: 6, ..base(Triangle, 660, 0, 190, 42) }),
        ("Cancel", Shape { jump: -170, jump_at: 55, sustain: 60, priority: 6, ..base(Triangle, 520, 0, 200, 42) }),
    ]
};

/// 파형을 고른 소리는 이만큼 촘촘히 셈해 평균을 낸다. 높은 음에서 생기는 엉뚱한 울림이 준다
const FINE: i64 = 8;
/// 소리의 끝을 이만큼의 표본에 걸쳐 조용하게 한다. 갑자기 끊기면 딱 소리가 난다
const EDGE: i64 = 132;
/// 음량 100 인 효과음의 가장 큰 표본
const LOUD: f64 = 9000.0;

/// 효과음 하나. 덧셈과 곱셈과 나눗셈만 쓰므로 어느 컴퓨터에서나 같다
pub fn sound(s: &Shape) -> Vec<i16> {
    let n = length(s) as i64;
    let at = |ms: i64| ms * RATE / 1000;
    let fine = if s.wave == Wave::Rough { 1 } else { FINE };
    let (attack, hold) = (at(s.attack).min(n), at(s.sustain));
    // 다 울린 뒤에는 언제나 줄어들 시간이 있다
    let flat = (attack + hold).min(n - EDGE).max(0);
    let (noise_part, duty) = (s.noise as f64 / 100.0, s.duty as f64 / 100.0);
    let (mut phase, mut wobble, mut hiss, mut seed) = (0.0f64, 0.0f64, 0.0, 1u32);
    let mut raw: Vec<f64> = (0..n)
        .map(|i| {
            let t = i as f64 / n as f64;
            let mut f = s.freq as f64 + s.slide as f64 * t;
            if s.jump != 0 && i >= at(s.jump_at) {
                f += s.jump as f64;
            }
            if s.vibrato != 0 {
                f += s.vibrato as f64 * curve(Wave::Triangle, wobble, 0.5);
                wobble = (wobble + s.vibrato_rate as f64 / RATE as f64).fract();
            }
            let f = f.clamp(20.0, 16000.0);
            let mut sum = 0.0;
            for _ in 0..fine {
                let before = phase;
                phase = (phase + f / (RATE * fine) as f64).fract();
                if phase < before {
                    hiss = noise(&mut seed);
                }
                sum += curve(s.wave, phase, duty) * (1.0 - noise_part) + hiss * noise_part;
            }
            if fine > 1 {
                sum / fine as f64
            } else {
                sum
            }
        })
        .collect();
    filter(&mut raw, s.low_pass, s.high_pass);
    // 거른 뒤에 넘친 만큼만 줄인다. 자르면 찌그러진다
    let most = raw.iter().fold(1.0f64, |m, v| m.max(v.abs()));
    raw.iter()
        .enumerate()
        .map(|(i, v)| {
            let i = i as i64;
            let up = if i < attack { i as f64 / attack as f64 } else { 1.0 };
            let down = if i < flat { 1.0 } else { 1.0 - (i - flat) as f64 / (n - flat) as f64 };
            (v / most * (up * down) * s.volume as f64 / 100.0 * LOUD) as i16
        })
        .collect()
}

/// 효과음의 표본 수
fn length(s: &Shape) -> usize {
    (s.ms * RATE / 1000).max(1) as usize
}

/// 파형의 한 점. p 는 한 바퀴의 어디인가 (0~1)
fn curve(w: Wave, p: f64, duty: f64) -> f64 {
    match w {
        Wave::Rough | Wave::Square => {
            if p < duty {
                1.0
            } else {
                -1.0
            }
        }
        Wave::Saw => 1.0 - 2.0 * p,
        Wave::Triangle => 1.0 - 4.0 * ((p + 0.75).fract() - 0.5).abs(),
        Wave::Sine => {
            // 포물선 둘을 다듬은 사인. sin() 은 운영체제마다 끝자리가 다르다
            let x = 2.0 * p - (p >= 0.5) as i32 as f64;
            let y = 4.0 * x * (1.0 - x);
            let y = 0.225 * (y * y - y) + y;
            if p < 0.5 {
                y
            } else {
                -y
            }
        }
    }
}

/// 높은 소리(low_pass 위)와 낮은 소리(high_pass 아래)를 깎는다. 0 이면 그대로
fn filter(v: &mut [f64], low_pass: i64, high_pass: i64) {
    let turn = |hz: i64| 2.0 * std::f64::consts::PI * hz as f64 / RATE as f64;
    if low_pass > 0 {
        let k = turn(low_pass) / (turn(low_pass) + 1.0);
        let mut y = 0.0;
        for x in v.iter_mut() {
            y += k * (*x - y);
            *x = y;
        }
    }
    if high_pass > 0 {
        let k = 1.0 / (turn(high_pass) + 1.0);
        let (mut y, mut last) = (0.0, 0.0);
        for x in v.iter_mut() {
            y = k * (y + *x - last);
            last = *x;
            *x = y;
        }
    }
}

fn noise(seed: &mut u32) -> f64 {
    *seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
    (*seed >> 16) as f64 / 32768.0 - 1.0
}

/// 한 바퀴 분량의 음악. 짧은 줄은 가장 긴 줄에 맞춰 되풀이한다.
pub fn music(m: &MusicD) -> Vec<i16> {
    let step = (RATE * 60 / m.tempo / 4) as usize;
    let steps = m.voices.iter().map(|v| v.1.len()).max().unwrap_or(1);
    let mut mix = vec![0f64; steps * step];
    for (kind, beats) in &m.voices {
        let mut at = 0;
        while at < steps {
            let beat = beats[at % beats.len()];
            let mut len = 1;
            while at + len < steps && beats[(at + len) % beats.len()] == Beat::Hold {
                len += 1;
            }
            let out = &mut mix[at * step..(at + len) * step];
            match beat {
                Beat::Note(n) => tone(out, *kind, 440.0 * 2f64.powf((n as f64 - 69.0) / 12.0)),
                Beat::Hit(c) => hit(out, c),
                Beat::Rest | Beat::Hold => {}
            }
            at += len;
        }
    }
    let k = m.volume as f64 / 100.0 * 7000.0;
    mix.iter().map(|v| (v * k).clamp(-32000.0, 32000.0) as i16).collect()
}

fn tone(out: &mut [f64], kind: Voice, f: f64) {
    let (n, d) = (out.len() as f64, f / RATE as f64);
    let duty = if kind == Voice::Pulse { 0.25 } else { 0.5 };
    // 네모파의 꺾이는 자리를 부드럽게 해서 귀에 거슬리는 잡음을 줄인다
    let blep = |p: f64| {
        if p < d {
            let t = p / d;
            2.0 * t - t * t - 1.0
        } else if p > 1.0 - d {
            let t = (p - 1.0) / d;
            t * t + 2.0 * t + 1.0
        } else {
            0.0
        }
    };
    let mut p = 0.0f64;
    for (i, o) in out.iter_mut().enumerate() {
        let t = i as f64;
        let v = match kind {
            Voice::Triangle => 1.0 - 4.0 * ((p + 0.75).fract() - 0.5).abs(),
            _ => 0.45 * ((if p < duty { 1.0 } else { -1.0 }) + blep(p) - blep((p + 1.0 - duty).fract())),
        };
        let fall = 0.6 + 0.4 * (-t / (0.12 * RATE as f64)).exp();
        let edge = (t / 130.0).min((n - t) / 700.0).min(1.0); // 시작과 끝의 딱 소리를 막는다
        *o += v * fall * edge;
        p = (p + d).fract();
    }
}

fn hit(out: &mut [f64], kind: char) {
    let (mut seed, mut p, mut last) = (7u32, 0.0f64, 0.0);
    let ms = RATE as f64 / 1000.0;
    let n = out.len() as f64;
    for (i, o) in out.iter_mut().enumerate() {
        let t = i as f64 / ms;
        let x = noise(&mut seed);
        let v = match kind {
            'k' => {
                p += (45.0 + 110.0 * (-t / 25.0).exp()) / RATE as f64;
                1.2 * (p * std::f64::consts::TAU).sin() * (-t / 70.0).exp()
            }
            's' => {
                p += 185.0 / RATE as f64;
                (0.6 * x + 0.4 * (p * std::f64::consts::TAU).sin()) * (-t / 45.0).exp()
            }
            _ => 0.35 * (x - last) * (-t / 14.0).exp(),
        };
        last = x;
        *o += v * ((n - i as f64) / 300.0).min(1.0);
    }
}

// ── 섞기 ──

/// 함께 울리는 효과음의 수
pub const VOICES: usize = 8;
/// 같은 효과음이 함께 울리는 수
pub const SAME: usize = 3;
/// 뺏긴 소리와 그친 음악이 사라지는 데 걸리는 표본 (3밀리초)
const FADE: i64 = 132;
/// 음량이 끝에서 끝까지 옮겨 가는 데 걸리는 표본 (5밀리초). 갑자기 바뀌면 딱 소리가 난다
const GLIDE: i64 = 220;
/// 음량 100 x 100
const FULL: i64 = 10_000;
/// 합이 이보다 크면 부드럽게 눌러 담는다
const KNEE: i64 = 24_000;

#[derive(Clone, Debug, PartialEq)]
struct Playing {
    of: u16,
    at: usize,
    /// 사라지는 중이면 남은 표본
    fade: Option<i64>,
    /// 몇 번째로 울리기 시작했는가
    born: u64,
}

/// 틀라고 한 효과음들이 어떻게 되었는가
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Tally {
    /// 울리기 시작한 것
    pub started: u32,
    /// 같은 틱에 같은 소리라서 하나로 친 것
    pub merged: u32,
    /// 다른 소리에 자리를 내주고 도중에 끊긴 것
    pub cut: u32,
    /// 더 중요한 소리들로 가득 차서 울리지 못한 것
    pub refused: u32,
    /// 가장 많이 함께 울린 수
    pub most: u32,
}

/// 효과음과 음악을 섞는다. 정수로만 셈하고, 몇 표본씩 꺼내든 결과가 같다.
///
/// 자리가 모자랄 때의 약속:
/// 1. 같은 틱에 같은 효과음을 여러 번 틀면 한 번만 울린다.
/// 2. 같은 효과음은 셋까지. 넷째는 그 소리의 가장 오래된 것을 뺏는다.
/// 3. 모두 합해 여덟까지. 넘치면 priority 가 가장 낮은 것, 같으면 가장 오래된 것을 뺏는다.
///    남은 것이 모두 더 중요하면 새 소리는 울리지 않는다.
///
/// 음악은 효과음의 자리를 쓰지 않는다.
#[derive(Default)]
pub struct Mixer {
    waves: Vec<Vec<i16>>,
    songs: Vec<Vec<i16>>,
    /// 효과음마다: 표본 수, 중요한 정도
    rank: Vec<(usize, i64)>,
    on: Vec<Playing>,
    /// 마지막이 지금 음악이고, 앞은 사라지는 것들
    band: Vec<Playing>,
    tune: Option<u16>,
    /// 효과음과 음악의 음량: 지금 값 x GLIDE, 가야 할 값 x GLIDE
    gain: Option<[(i64, i64); 2]>,
    born: u64,
    pub tally: Tally,
}

impl Mixer {
    pub fn new(sounds: &[SoundD], musics: &[MusicD]) -> Mixer {
        Mixer { waves: sounds.iter().map(|s| sound(&s.shape)).collect(), songs: musics.iter().map(music).collect(), ..Mixer::plan(sounds) }
    }
    /// 소리는 내지 않고, 어느 소리가 울리고 어느 소리가 잘리는지만 셈한다
    pub fn plan(sounds: &[SoundD]) -> Mixer {
        Mixer { rank: sounds.iter().map(|s| (length(&s.shape), s.shape.priority)).collect(), ..Mixer::default() }
    }

    /// 한 틱에 일어난 일: 튼 효과음들, 지금의 음악, 음량 (전체, 음악, 효과음. 0~100)
    pub fn tick(&mut self, sounds: &[u16], tune: Option<u16>, volume: [i64; 3]) {
        let [all, music, effects] = volume.map(|v| v.clamp(0, 100));
        let want = [all * effects * GLIDE, all * music * GLIDE];
        let old = self.gain.unwrap_or(want.map(|w| (w, w)));
        self.gain = Some([0, 1].map(|i| (old[i].0, want[i])));
        for (i, n) in sounds.iter().enumerate() {
            if sounds[..i].contains(n) {
                self.tally.merged += 1;
            } else {
                self.start(*n);
            }
        }
        if tune != self.tune {
            self.tune = tune;
            self.band.iter_mut().for_each(|p| p.fade = p.fade.or(Some(FADE)));
            self.band.extend(tune.map(|of| Playing { of, at: 0, fade: None, born: 0 }));
        }
    }

    fn start(&mut self, n: u16) {
        let live = |p: &&mut Playing| p.fade.is_none();
        let mine = self.rank[n as usize].1;
        let same = self.on.iter().filter(|p| p.of == n && p.fade.is_none()).count();
        let all = self.on.iter().filter(|p| p.fade.is_none()).count();
        let rank = &self.rank;
        let loser = if same >= SAME {
            self.on.iter_mut().filter(live).filter(|p| p.of == n).min_by_key(|p| p.born)
        } else if all >= VOICES {
            self.on.iter_mut().filter(live).min_by_key(|p| (rank[p.of as usize].1, p.born))
        } else {
            None
        };
        if let Some(p) = loser {
            if self.rank[p.of as usize].1 > mine {
                self.tally.refused += 1;
                return;
            }
            p.fade = Some(FADE);
            self.tally.cut += 1;
        }
        self.born += 1;
        self.on.push(Playing { of: n, at: 0, fade: None, born: self.born });
        self.tally.started += 1;
        self.tally.most = self.tally.most.max(self.on.iter().filter(|p| p.fade.is_none()).count() as u32);
    }

    /// 다음 표본들
    pub fn fill(&mut self, out: &mut [i16]) {
        let mut sums = vec![[0i64; 2]; out.len()];
        for (bus, list, waves) in [(0, &mut self.on, &self.waves), (1, &mut self.band, &self.songs)] {
            for p in list.iter_mut() {
                let wave = &waves[p.of as usize];
                for s in sums.iter_mut() {
                    // 음악은 처음으로 돌아가고 효과음은 거기서 끝난다
                    if p.at >= wave.len() && bus == 1 {
                        p.at = 0;
                    }
                    let Some(v) = wave.get(p.at) else { break };
                    s[bus] += match &mut p.fade {
                        None => *v as i64,
                        Some(0) => break,
                        Some(left) => {
                            *left -= 1;
                            *v as i64 * *left / FADE
                        }
                    };
                    p.at += 1;
                }
            }
        }
        self.sweep();
        let gain = self.gain.get_or_insert([(FULL * GLIDE, FULL * GLIDE); 2]);
        for (o, s) in out.iter_mut().zip(&sums) {
            let mut v = 0;
            for (g, s) in gain.iter_mut().zip(s) {
                g.0 += (g.1 - g.0).clamp(-FULL, FULL);
                v += s * (g.0 / GLIDE);
            }
            *o = press(v / FULL);
        }
    }

    /// 소리를 만들지 않고 그만큼 지나간다
    pub fn skip(&mut self, n: usize) {
        for p in &mut self.on {
            p.at += n;
            p.fade = p.fade.map(|f| (f - n as i64).max(0));
        }
        for p in &mut self.band {
            p.at = self.songs.get(p.of as usize).map_or(0, |w| (p.at + n) % w.len());
            p.fade = p.fade.map(|f| (f - n as i64).max(0));
        }
        self.sweep();
    }
    fn sweep(&mut self) {
        let rank = &self.rank;
        self.on.retain(|p| p.at < rank[p.of as usize].0 && p.fade != Some(0));
        self.band.retain(|p| p.fade != Some(0));
    }

    /// 지금 울리는 효과음들의 번호. 오래된 것부터
    pub fn playing(&self) -> Vec<u16> {
        self.on.iter().filter(|p| p.fade.is_none()).map(|p| p.of).collect()
    }
    /// 지금 울리는 효과음의 수
    pub fn busy(&self) -> usize {
        self.on.iter().filter(|p| p.fade.is_none()).count()
    }
}

/// 넘치는 합을 자르지 않고 눌러 담는다. KNEE 까지는 그대로이고, 아무리 커도 32767 에 닿지 않는다
fn press(v: i64) -> i16 {
    let over = v.abs() - KNEE;
    if over <= 0 {
        return v as i16;
    }
    let room = 32_767 - KNEE;
    (v.signum() * (KNEE + over * room / (over + room))) as i16
}

// ── 재기 ──

/// 파형에서 잰 사실. 듣기 좋은지는 여기서 알 수 없다
pub fn facts(v: &[i16]) -> Value {
    let ms = |n: usize| n as i64 * 1000 / RATE;
    let peak = v.iter().map(|x| x.unsigned_abs() as i64).max().unwrap_or(0);
    let mean = (v.iter().map(|x| (*x as f64).powi(2)).sum::<f64>() / v.len().max(1) as f64).sqrt();
    let mut o = json!({ "samples": v.len(), "ms": ms(v.len()), "peak_percent": peak * 100 / 32767, "rms_percent": (mean / 32767.0 * 1000.0).round() / 10.0 });
    let loud = |x: &i16| x.unsigned_abs() as i64 * 10 > peak;
    let (Some(a), Some(z)) = (v.iter().position(loud), v.iter().rposition(loud)) else {
        o["silent"] = true.into();
        return o;
    };
    o["loud_ms"] = json!([ms(a), ms(z)]);
    for (k, end) in [("starts_hz", false), ("ends_hz", true)] {
        // 높이가 빨리 바뀌는 소리는 짧게, 낮은 소리는 길게 보아야 되풀이가 보인다: 12, 25, 50밀리초
        let part = [529, 1102, 2205].map(|n| n.min(z - a + 1)).map(|n| if end { &v[z + 1 - n..=z] } else { &v[a..a + n] });
        o[k] = part.iter().find_map(|p| pitch(p)).map_or("찾지 못함 (잡음)".into(), Value::from);
    }
    o
}

/// 되풀이되는 간격에서 찾은 음높이 (Hz). 되풀이되지 않으면 None
pub fn pitch(v: &[i16]) -> Option<i64> {
    let x: Vec<f64> = v.iter().map(|s| *s as f64).collect();
    let like = |lag: usize| {
        let (a, b) = (&x[..x.len() - lag], &x[lag..]);
        let dot = |a: &[f64], b: &[f64]| a.iter().zip(b).map(|(p, q)| p * q).sum::<f64>();
        dot(a, b) / (dot(a, a) * dot(b, b)).sqrt().max(1.0)
    };
    let all: Vec<f64> = (0..x.len() / 2).map(|lag| if lag < 8 { 0.0 } else { like(lag) }).collect();
    let best = all.iter().copied().fold(0.0, f64::max);
    // 두 배, 세 배의 간격도 닮았으므로 거의 가장 닮은 것 가운데 가장 짧은 봉우리
    let lag = (9..all.len().saturating_sub(1)).find(|i| all[*i] > best * 0.93 && all[*i] >= all[i - 1] && all[*i] >= all[i + 1])?;
    (best > 0.7).then(|| (RATE as f64 / lag as f64).round() as i64)
}

/// 들어 볼 파일의 앞에 두는 빈 시간 (표본). 이것이 없을 때 PotPlayer 로는 0.42초 이하의 효과음이 하나도 들리지 않았다
const LEAD: usize = (RATE * 3 / 2) as usize;

/// 사람이 들어 볼 수 있는 파일
pub fn wav(v: &[i16]) -> Vec<u8> {
    let n = (LEAD + v.len()) as u32 * 2;
    let mut b = b"RIFF".to_vec();
    b.extend((36 + n).to_le_bytes());
    b.extend(b"WAVEfmt \x10\0\0\0\x01\0\x01\0");
    b.extend((RATE as u32).to_le_bytes());
    b.extend((RATE as u32 * 2).to_le_bytes());
    b.extend(b"\x02\0\x10\0data");
    b.extend(n.to_le_bytes());
    [0; LEAD].iter().chain(v).for_each(|x| b.extend(x.to_le_bytes()));
    b
}

#[cfg(test)]
mod tests {
    use super::*;

    const PINNED: [(&str, u64); 10] = [
        ("Pickup", 7095797199933387906),
        ("Coin", 208939652713471751),
        ("Jump", 12042410896250495830),
        ("Hit", 17437154559426669166),
        ("Explosion", 13963930467205138269),
        ("Laser", 494755027512423752),
        ("Powerup", 18029684670255650506),
        ("Death", 12286357672220248900),
        ("Confirm", 14474325872844768967),
        ("Cancel", 9058109247944688404),
    ];

    /// 주파수 f의 세기 (괴르첼)
    fn power(v: &[i16], f: f64) -> f64 {
        let w = f / RATE as f64 * std::f64::consts::TAU;
        let (a, b) = v.iter().enumerate().fold((0.0, 0.0), |(a, b), (i, x)| (a + *x as f64 * (w * i as f64).cos(), b + *x as f64 * (w * i as f64).sin()));
        (a * a + b * b).sqrt() / v.len() as f64
    }

    #[test]
    fn music_plays_the_written_notes() {
        use Beat::*;
        let m = |kind, beats: Vec<Beat>| MusicD { name: "m".into(), tempo: 120, volume: 50, voices: vec![(kind, beats)] };
        for kind in [Voice::Square, Voice::Pulse, Voice::Triangle] {
            // A4(440Hz) 네 칸, 쉼 네 칸, C5(523Hz) 네 칸, 쉼 네 칸
            let v = music(&m(kind, vec![Note(69), Hold, Hold, Hold, Rest, Rest, Rest, Rest, Note(72), Hold, Hold, Hold, Rest, Rest, Rest, Rest]));
            assert_eq!(v.len(), 16 * 5512);
            let part = |i: usize| &v[i * 4 * 5512..(i + 1) * 4 * 5512];
            assert!(power(part(0), 440.0) > 8.0 * power(part(0), 523.25), "{kind:?}");
            assert!(power(part(2), 523.25) > 8.0 * power(part(2), 440.0), "{kind:?}");
            assert!(part(1).iter().chain(part(3)).all(|x| *x == 0));
            assert!(v.iter().all(|x| x.unsigned_abs() < 20000));
            // 끊김 없이 되풀이되도록 양 끝은 조용하다
            assert!(v[0].abs() < 200 && v[v.len() - 1].abs() < 200);
        }
        // 짧은 줄은 되풀이된다
        let mut two = m(Voice::Drum, vec![Hit('k'), Rest]);
        two.voices.push((Voice::Triangle, vec![Rest; 8]));
        let v = music(&two);
        assert_eq!(v[..2 * 5512], v[6 * 5512..]);
        assert!(v.iter().any(|x| *x != 0));
    }

    fn preset(name: &str) -> Shape {
        PRESETS.iter().find(|p| p.0 == name).unwrap().1
    }
    fn hash(v: &[i16]) -> u64 {
        v.iter().fold(0xcbf29ce484222325, |h, x| (h ^ *x as u16 as u64).wrapping_mul(0x100000001b3))
    }

    /// 예전 열쇠만 쓴 소리는 예전 합성기와 표본 하나까지 같다
    #[test]
    fn old_sounds_do_not_change() {
        let old = |s: &Shape| -> Vec<i16> {
            let n = (s.ms * RATE / 1000).max(1);
            let (mut phase, mut seed, mut hiss) = (0.0f64, 1u32, 0.0);
            (0..n)
                .map(|i| {
                    let t = i as f64 / n as f64;
                    let f = (s.freq as f64 + s.slide as f64 * t).max(20.0);
                    let before = phase;
                    phase = (phase + f / RATE as f64).fract();
                    if phase < before {
                        hiss = noise(&mut seed);
                    }
                    let square = if phase < 0.5 { 1.0 } else { -1.0 };
                    let k = s.noise as f64 / 100.0;
                    let v = square * (1.0 - k) + hiss * k;
                    (v * (1.0 - t) * s.volume as f64 / 100.0 * 9000.0) as i16
                })
                .collect()
        };
        let mut r = crate::sim::Rng(3);
        let mut pick = |lo: i64, hi: i64| lo + r.below((hi - lo + 1) as u64) as i64;
        for i in 0..300 {
            let s = Shape { freq: pick(20, 8000), slide: pick(-8000, 8000), ms: if i % 9 == 0 { 5 } else { pick(5, 400) }, volume: pick(0, 100), noise: pick(0, 100), ..Shape::PLAIN };
            assert!(sound(&s) == old(&s), "{s:?}");
        }
    }

    #[test]
    fn presets_are_whole_quiet_at_the_ends_and_never_clip() {
        for (name, s) in PRESETS {
            let v = sound(&s);
            assert_eq!(v.len() as i64, s.ms * RATE / 1000, "{name}");
            let peak = v.iter().map(|x| x.unsigned_abs()).max().unwrap() as i64;
            // 음량이 정한 크기를 넘지 않고, 그렇다고 안 들릴 만큼 작지도 않다
            assert!(peak <= 90 * s.volume && peak > 40 * s.volume, "{name} {peak}");
            // 시작과 끝의 딱 소리: 처음 표본과 마지막 표본이 거의 0 이고, 커지는 동안의 걸음이 본디 파형의 걸음보다 크지 않다
            assert!(v[0] == 0 && v[v.len() - 1].abs() < 60, "{name} {} {}", v[0], v[v.len() - 1]);
            let step = |v: &[i16]| v.windows(2).map(|w| (w[1] as i64 - w[0] as i64).abs()).max().unwrap();
            let body = step(&v[200..v.len() - 200]);
            assert!(step(&v[..60]) <= body && step(&v[v.len() - 60..]) <= body / 8, "{name}");
            // 도중에 끊긴 곳이 없다: 끝에서 줄어드는 자리 앞에는 5밀리초 넘게 0 인 곳이 없다
            let zeros = v[1..v.len() * 9 / 10].split(|x| *x != 0).map(|z| z.len()).max().unwrap();
            assert!(zeros < 220, "{name} {zeros}");
            assert!(sound(&s) == v, "{name}: 같은 입력에서 다른 파형");
        }
    }

    /// 파형이 컴퓨터나 판이 바뀌어도 그대로인가. 일부러 바꾸었으면 사람이 다시 듣고 이 표를 고친다
    #[test]
    fn preset_waveforms_are_pinned() {
        let now: Vec<(&str, u64)> = PRESETS.iter().map(|(n, s)| (*n, hash(&sound(s)))).collect();
        assert_eq!(now, PINNED);
    }

    /// 이름이 약속하는 모양: 오르내림, 두 음, 잡음
    #[test]
    fn presets_have_their_shape() {
        let ends = |n: &str| {
            let v = sound(&preset(n));
            let f = facts(&v);
            (f["starts_hz"].as_i64(), f["ends_hz"].as_i64())
        };
        for up in ["Pickup", "Jump", "Powerup", "Coin", "Confirm"] {
            let (a, b) = ends(up);
            assert!(b.unwrap() * 10 > a.unwrap() * 12, "{up} {a:?} {b:?}");
        }
        for down in ["Laser", "Cancel"] {
            let (a, b) = ends(down);
            assert!(b.unwrap() * 12 < a.unwrap() * 10, "{down} {a:?} {b:?}");
        }
        // 끝은 잡음에 묻힐 만큼 낮으므로 가운데에서 본다
        let v = sound(&preset("Death"));
        assert!(pitch(&v[20000..22205]).unwrap() * 12 < pitch(&v[..1102]).unwrap() * 10);
        assert_eq!(ends("Explosion"), (None, None), "폭발은 음높이가 없는 잡음이다");
        // 동전: 앞은 시, 뒤는 미
        let v = sound(&preset("Coin"));
        let (a, b) = (&v[..3000], &v[3200..9000]);
        assert!(power(a, 988.0) > 6.0 * power(a, 1319.0) && power(b, 1319.0) > 6.0 * power(b, 988.0));
        // 열 가지가 서로 다르다: 길이도 파형도
        for (i, a) in PRESETS.iter().enumerate() {
            for b in &PRESETS[..i] {
                let (x, y) = (sound(&a.1), sound(&b.1));
                let n = x.len().min(y.len());
                let dot = |p: &[i16], q: &[i16]| p[..n].iter().zip(&q[..n]).map(|(p, q)| *p as f64 * *q as f64).sum::<f64>();
                let like = dot(&x, &y) / (dot(&x, &x) * dot(&y, &y)).sqrt();
                assert!(like.abs() < 0.5, "{} {} {like}", a.0, b.0);
            }
        }
    }

    /// 열쇠 하나하나가 파형을 말한 대로 바꾼다
    #[test]
    fn every_key_does_what_it_says() {
        let base = Shape { wave: Wave::Square, freq: 500, ms: 200, volume: 100, sustain: 150, ..Shape::PLAIN };
        let of = |s: Shape| sound(&s);
        let v = of(base);
        let hz = |v: &[i16]| pitch(v).unwrap();
        let near = |a: i64, b: i64| (a - b).abs() * 100 <= b * 3;
        assert!(near(hz(&v[..2000]), 500));
        assert!(near(hz(&of(Shape { jump: 300, jump_at: 100, ..base })[4600..6600]), 800));
        assert!(near(hz(&of(Shape { jump: 300, jump_at: 100, ..base })[2000..4000]), 500));
        // 커지기, 울리기, 줄어들기
        let peak = |v: &[i16]| v.iter().map(|x| x.unsigned_abs()).max().unwrap() as i64;
        let slow = of(Shape { attack: 50, sustain: 50, ..base });
        assert!((peak(&slow[1000..1100]) - 9000 * 1100 / 2205).abs() < 300);
        assert!(peak(&slow[2205..4400]) >= 8990 && (peak(&slow[6500..6700]) - 9000 * (8820 - 6500) / 4410).abs() < 300);
        // 떨림: 높이가 위아래로 오간다
        let shaky = of(Shape { vibrato: 200, vibrato_rate: 10, ms: 400, sustain: 390, ..base });
        let part: Vec<i64> = (0..16).map(|i| hz(&shaky[i * 1000..i * 1000 + 700])).collect();
        assert!(part.iter().max().unwrap() > &640 && part.iter().min().unwrap() < &360, "{part:?}");
        // 폭: 높은 쪽에 머무는 비율
        let high = |d: i64| of(Shape { duty: d, ..base })[..4410].iter().filter(|x| **x > 0).count() as i64 * 100 / 4410;
        assert!((high(20) - 20).abs() <= 2 && (high(70) - 70).abs() <= 2);
        // 거르개: 배음이 준다 / 바탕음이 준다
        let bright = |v: &[i16]| power(&v[..6000], 3500.0) / power(&v[..6000], 500.0);
        assert!(bright(&of(Shape { low_pass: 800, ..base })) < 0.4 * bright(&v));
        assert!(power(&of(Shape { high_pass: 3000, ..base })[..6000], 500.0) < 0.3 * power(&v[..6000], 500.0));
        // 거른 소리가 넘쳐도 자르지 않는다
        for s in [Shape { high_pass: 60, freq: 60, ..base }, Shape { high_pass: 20000, ..base }, Shape { low_pass: 1, ..base }] {
            assert!(peak(&of(s)) <= 9000);
        }
        // 파형들은 서로 다르고 모두 -1~1 안이다. 사인에는 배음이 없다
        for w in [Wave::Square, Wave::Triangle, Wave::Saw, Wave::Sine] {
            assert!((0..1000).all(|i| curve(w, i as f64 / 1000.0, 0.5).abs() <= 1.0));
            let v = of(Shape { wave: w, ..base });
            assert!(near(hz(&v[..2000]), 500), "{w:?}");
            let third = power(&v[..4410], 1500.0) / power(&v[..4410], 500.0);
            assert!((third < 0.01) == (w == Wave::Sine), "{w:?} {third}");
        }
        for i in 0..1000 {
            let p = i as f64 / 1000.0;
            assert!((curve(Wave::Sine, p, 0.5) - (p * std::f64::consts::TAU).sin()).abs() < 0.002);
        }
        // 끝없이 울리라고 해도 끝은 조용하다
        let v = of(Shape { sustain: 200, ..base });
        assert!(v[v.len() - 1].abs() < 100 && v[v.len() - 200].abs() > 8000);
    }

    #[test]
    fn facts_tell_silence_from_sound() {
        let quiet = facts(&sound(&Shape { volume: 0, ..Shape::PLAIN }));
        assert!(quiet["silent"] == true && quiet["peak_percent"] == 0);
        let f = facts(&sound(&preset("Coin")));
        assert!(f["ms"] == 420 && f["loud_ms"][0].as_i64().unwrap() < 3 && f["loud_ms"][1].as_i64().unwrap() > 350, "{f}");
        let w = wav(&[1, -2, 300]);
        // 1.5초를 비우고 시작한다. 그 뒤는 표본 그대로다
        let (head, body) = w.split_at(44);
        assert!(&head[..4] == b"RIFF" && &head[8..16] == b"WAVEfmt " && &head[36..40] == b"data" && body.len() == 66150 * 2 + 6);
        assert!(body[..66150 * 2].iter().all(|x| *x == 0) && body[66150 * 2..] == [1, 0, 0xfe, 0xff, 0x2c, 1]);
        let number = |at: usize| u32::from_le_bytes(head[at..at + 4].try_into().unwrap()) as usize;
        assert_eq!((number(4), number(24), number(40)), (36 + body.len(), 44100, body.len()));
    }
}
