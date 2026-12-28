//! 소리: 효과음과 음악의 합성, 준비된 효과음(preset), 여럿을 섞는 믹서.
//!
//! 소리 장치도 시계도 모른다. 같은 선언이면 같은 파형이, 같은 틱들이면 같은 소리가 나온다.
//! 그래서 장치가 없는 컴퓨터에서도 표본 하나하나까지 시험할 수 있다. 장치에 내보내는 일은 play.rs 가 한다.

use crate::ir::{Beat, MusicD, Shape, SoundD, Space, Tone, Voice, Wave};
use serde_json::{json, Value};

mod audition;
mod presets;
mod space;
mod voice;
pub use audition::{audition, GUIDE};
pub use presets::{CLASSIC, PRESETS};
use space::Place;
use voice::ONE;

pub const RATE: i64 = 44100;

/// 파형을 고른 소리는 이만큼 촘촘히 셈해 평균을 낸다. 높은 음에서 생기는 엉뚱한 울림이 준다
const FINE: i64 = 8;
/// 소리의 끝을 이만큼의 표본에 걸쳐 조용하게 한다. 갑자기 끊기면 딱 소리가 난다
const EDGE: i64 = 132;
/// 음량 100 인 효과음의 가장 큰 표본
const LOUD: f64 = 9000.0;

/// 효과음 하나의 파형
pub struct Take {
    /// 두 귀에 같이 들리는 소리. 스피커가 하나이면 이것뿐이다
    pub mid: Vec<i16>,
    /// 오른쪽으로 치우친 만큼 (왼쪽 = mid - side, 오른쪽 = mid + side). 가운데에서만 나면 비었다
    pub side: Vec<i16>,
}

/// 효과음 하나. 스피커 하나로 듣는 파형이고, 어느 컴퓨터에서나 표본 하나까지 같다
pub fn sound(s: &Shape) -> Vec<i16> {
    render(s).mid
}

/// 효과음 하나를 좌우까지 만든다. 옛 열쇠만 쓴 소리는 옛 합성기로, 나머지는 층마다 따로 만들어 하나로 합친다.
/// 미리 합쳐 두므로 울릴 때는 층이 몇이든 파형 하나이고 자리 하나다
pub fn render(s: &Shape) -> Take {
    if s.old() {
        let mid = plain(s);
        let side = if s.pan == 0 { vec![] } else { mid.iter().map(|v| (*v as i64 * s.pan / 100) as i16).collect() };
        return Take { mid, side };
    }
    let (n, base) = (length(s) as i64, s.base());
    let mut sum = vec![[0i64; 2]; n as usize];
    for (i, t) in std::iter::once(base).chain(s.layers.iter().flatten().map(|t| fit(t, s))).enumerate() {
        let from = span(t.at).min(n) as usize;
        for (o, v) in sum[from..].iter_mut().zip(voice::layer(&t, &base, n, i)) {
            *o = [o[0] + v, o[1] + v * t.pan / 100];
        }
    }
    voice::finish(&mut sum, &s.whole);
    let loudest = s.layers.iter().flatten().map(|t| t.volume).fold(100, i64::max);
    calm(&mut sum, ONE * loudest / 100);
    // 가장 큰 표본이 음량대로다
    let full = LOUD as i64 * s.volume / 100;
    let top = sum.iter().map(|v| v[0].abs()).max().unwrap_or(0).max(1);
    let out = |k: usize| sum.iter().map(|v| (v[k] * full / top).clamp(-32_767, 32_767) as i16).collect::<Vec<_>>();
    Take { mid: out(0), side: if sum.iter().any(|v| v[1] != 0) { out(1) } else { vec![] } }
}

/// 층이 겹쳐 가장 큰 층(top)보다 커지는 동안만 그만큼 줄인다. 모두를 똑같이 줄이면 잠깐 겹친 곳 때문에 나머지가
/// 작아지고, 넘친 곳을 깎으면 찌그러진다. 10밀리초 조각의 이음매마다 양쪽이 다 견디는 크기를 정하고 그 사이를 곧게 잇는다
fn calm(sum: &mut [[i64; 2]], top: i64) {
    const PART: usize = 441;
    let mut fits: Vec<i64> = sum.chunks(PART).map(|p| ONE * top / p.iter().map(|v| v[0].abs()).max().unwrap_or(0).max(top)).collect();
    // 줄 때는 바로, 돌아올 때는 천천히. 낮은 소리는 한 바퀴가 조각보다 길어서, 바로 돌아오면 출렁인다
    (1..fits.len()).for_each(|k| fits[k] = fits[k].min(fits[k - 1] + ONE / 12));
    for (k, part) in sum.chunks_mut(PART).enumerate() {
        let from = fits[k].min(fits[k.saturating_sub(1)]);
        let to = fits[k].min(fits[(k + 1).min(fits.len() - 1)]);
        for (i, v) in part.iter_mut().enumerate() {
            let gain = from + (to - from) * i as i64 / PART as i64;
            *v = v.map(|x| voice::mul(x, gain));
        }
    }
}

/// 층의 때를 소리의 길이에 맞춘다: 적을 때와 길이가 달라졌으면 같은 비율로 늘고 준다. 자리는 소리의 자리에 더한다
fn fit(t: &Tone, s: &Shape) -> Tone {
    let ms = |v: i64| if t.of > 0 && v > 0 { (v * s.ms / t.of).max(1) } else { v };
    let pan = (t.pan + s.pan).clamp(-100, 100);
    Tone { at: ms(t.at), ms: ms(t.ms), slide_ms: ms(t.slide_ms), jump_at: ms(t.jump_at), attack: ms(t.attack), decay: ms(t.decay), sustain: ms(t.sustain), pan, ..*t }
}

fn span(ms: i64) -> i64 {
    ms * RATE / 1000
}

/// 옛 합성기. 덧셈과 곱셈과 나눗셈만 쓰므로 어느 컴퓨터에서나 같다
fn plain(s: &Shape) -> Vec<i16> {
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
        // 넓힌 합성기에만 있다
        Wave::Noise | Wave::Same => 0.0,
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

/// 씨앗에서 다음 수를 뽑는다 (-32768 ~ 32767)
fn roll(seed: &mut u32) -> i64 {
    *seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
    (*seed >> 16) as i64 - 32768
}
fn noise(seed: &mut u32) -> f64 {
    roll(seed) as f64 / 32768.0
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
    /// 들리는 자리 (왼쪽 -100 ~ 오른쪽 100)
    pan: i64,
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
    waves: Vec<Take>,
    songs: Vec<Vec<i16>>,
    /// 되울리는 곳들. 이 게임의 효과음이 쓰는 곳만 있고, 효과음의 자리를 쓰지 않는다
    places: Vec<(Space, Place)>,
    /// 효과음마다: places 의 번호와 흘려 넣는 정도 (%)
    wet: Vec<Option<(usize, i64)>>,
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
        let mut places: Vec<(Space, Place)> = vec![];
        let send = |s: &SoundD| {
            let Shape { reverb, wet: 1.., .. } = s.shape else { return None };
            if !places.iter().any(|p| p.0 == reverb) {
                places.push((reverb, Place::new(reverb)?));
            }
            Some((places.iter().position(|p| p.0 == reverb)?, s.shape.wet))
        };
        let wet = sounds.iter().map(send).collect();
        Mixer { waves: sounds.iter().map(|s| render(&s.shape)).collect(), songs: musics.iter().map(music).collect(), places, wet, ..Mixer::plan(sounds) }
    }
    /// 소리는 내지 않고, 어느 소리가 울리고 어느 소리가 잘리는지만 셈한다
    pub fn plan(sounds: &[SoundD]) -> Mixer {
        Mixer { rank: sounds.iter().map(|s| (length(&s.shape), s.shape.priority)).collect(), ..Mixer::default() }
    }

    /// 한 틱에 일어난 일: 튼 효과음들, 지금의 음악, 음량 (전체, 음악, 효과음. 0~100)
    pub fn tick(&mut self, sounds: &[u16], tune: Option<u16>, volume: [i64; 3]) {
        self.tick_at(sounds, &[], tune, volume);
    }
    /// 효과음마다 들리는 자리도 함께. 모자라면 가운데다. 하나로 친 소리들은 그 자리들의 가운데에서 난다
    pub fn tick_at(&mut self, sounds: &[u16], pans: &[i64], tune: Option<u16>, volume: [i64; 3]) {
        let [all, music, effects] = volume.map(|v| v.clamp(0, 100));
        let want = [all * effects * GLIDE, all * music * GLIDE];
        let old = self.gain.unwrap_or(want.map(|w| (w, w)));
        self.gain = Some([0, 1].map(|i| (old[i].0, want[i])));
        for (i, n) in sounds.iter().enumerate() {
            if sounds[..i].contains(n) {
                self.tally.merged += 1;
            } else {
                let at = |i: usize| pans.get(i).map_or(0, |p| *p.clamp(&-100, &100));
                let same = (i..sounds.len()).filter(|k| sounds[*k] == *n);
                let (sum, count) = same.fold((0, 0), |s, k| (s.0 + at(k), s.1 + 1));
                self.start(*n, sum / count);
            }
        }
        if tune != self.tune {
            self.tune = tune;
            self.band.iter_mut().for_each(|p| p.fade = p.fade.or(Some(FADE)));
            self.band.extend(tune.map(|of| Playing { of, at: 0, fade: None, born: 0, pan: 0 }));
        }
    }

    fn start(&mut self, n: u16, pan: i64) {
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
        self.on.push(Playing { of: n, at: 0, fade: None, born: self.born, pan });
        self.tally.started += 1;
        self.tally.most = self.tally.most.max(self.on.iter().filter(|p| p.fade.is_none()).count() as u32);
    }

    /// 다음 표본들. 스피커 하나로 듣는다
    pub fn fill(&mut self, out: &mut [i16]) {
        let sums = self.sums(out.len());
        for (o, s) in out.iter_mut().zip(sums) {
            *o = press(self.loud(s)[0]);
        }
    }
    /// 다음 표본들. 왼쪽과 오른쪽을 번갈아 적는다
    pub fn wide(&mut self, out: &mut [i16]) {
        let sums = self.sums(out.len() / 2);
        for (o, s) in out.as_chunks_mut().0.iter_mut().zip(sums) {
            let [mid, side] = self.loud(s);
            *o = [press(mid - side), press(mid + side)];
        }
    }

    /// 음량을 곱한다. 음량은 표본마다 정해진 만큼만 옮겨 간다
    fn loud(&mut self, [mid, side, song]: [i64; 3]) -> [i64; 2] {
        let gain = self.gain.get_or_insert([(FULL * GLIDE, FULL * GLIDE); 2]);
        gain.iter_mut().for_each(|g| g.0 += (g.1 - g.0).clamp(-FULL, FULL));
        let [effects, music] = gain.map(|g| g.0 / GLIDE);
        [(mid * effects + song * music) / FULL, side * effects / FULL]
    }

    /// 다음 표본 n 개를 저마다 더한 것: 효과음의 가운데와 오른쪽으로 치우친 만큼, 음악
    fn sums(&mut self, n: usize) -> Vec<[i64; 3]> {
        let mut sums = vec![[0i64; 3]; n];
        let mut wet = vec![vec![0i64; n]; self.places.len()];
        for p in &mut self.on {
            let wave = &self.waves[p.of as usize];
            let mut to = self.wet[p.of as usize].map(|(i, k)| (&mut wet[i], k));
            for (i, s) in sums.iter_mut().enumerate() {
                let Some(v) = wave.mid.get(p.at) else { break };
                let Some(k) = fade(&mut p.fade) else { break };
                let v = *v as i64 * k / FADE;
                s[0] += v;
                // 끝으로 갈수록 소리 안의 좌우는 좁아진다. 가운데(mid)는 그대로라 스피커가 하나이면 자리와 상관없이 같다
                let side = wave.side.get(p.at).map_or(0, |v| *v as i64 * k / FADE);
                s[1] += (side * (100 - p.pan.abs()) + v * p.pan) / 100;
                if let Some((to, k)) = &mut to {
                    to[i] += v * *k / 100;
                }
                p.at += 1;
            }
        }
        for (wet, (_, place)) in wet.iter().zip(&mut self.places) {
            for (s, x) in sums.iter_mut().zip(wet) {
                let [mid, side] = place.step(*x);
                s[0] += mid;
                s[1] += side;
            }
        }
        for p in &mut self.band {
            let wave = &self.songs[p.of as usize];
            for s in &mut sums {
                // 음악은 처음으로 돌아가고 효과음은 거기서 끝난다
                if p.at >= wave.len() {
                    p.at = 0;
                }
                let (Some(v), Some(k)) = (wave.get(p.at), fade(&mut p.fade)) else { break };
                s[2] += *v as i64 * k / FADE;
                p.at += 1;
            }
        }
        self.sweep();
        sums
    }

    /// 소리를 내보내지 않고 그만큼 지나간다
    pub fn skip(&mut self, mut n: usize) {
        // 되울리는 동안은 흘러든 것까지 셈해야 그 뒤가 같다
        while n > 0 && (self.places.iter().any(|p| p.1.busy()) || self.on.iter().any(|p| matches!(self.wet.get(p.of as usize), Some(Some(_))))) {
            let part = n.min(4096);
            self.sums(part);
            n -= part;
        }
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
    /// 효과음이 모두 끝나고 되울림까지 사라졌는가. 음악은 보지 않는다
    pub fn still(&self) -> bool {
        self.on.is_empty() && !self.places.iter().any(|p| p.1.busy())
    }
    /// 파형과 되울리는 곳이 쓰는 기억 (바이트)
    pub fn bytes(&self) -> [usize; 2] {
        let waves = self.waves.iter().map(|w| w.mid.len() + w.side.len()).chain(self.songs.iter().map(|w| w.len())).sum::<usize>();
        [waves * size_of::<i16>(), self.places.iter().map(|p| p.1.bytes()).sum()]
    }
}

/// 사라지는 중이면 한 걸음 줄인다. 남은 크기 (/ FADE), 다 사라졌으면 None
fn fade(left: &mut Option<i64>) -> Option<i64> {
    match left {
        None => Some(FADE),
        Some(0) => None,
        Some(left) => {
            *left -= 1;
            Some(*left)
        }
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
    // 한쪽으로 치우친 만큼 (0 이어야 한다) 과, 끝에 닿아 잘린 표본의 수
    let sum = v.iter().map(|x| *x as i64).sum::<i64>();
    o["dc_percent"] = ((sum as f64 / v.len().max(1) as f64 / 32767.0 * 10_000.0).round() / 100.0 + 0.0).into();
    o["clipped"] = v.iter().filter(|x| x.unsigned_abs() >= 32_767).count().into();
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

/// 효과음 하나를 잰 사실: 스피커 하나로 듣는 파형에, 게임에서 들리는 그대로의 좌우와 되울림을 더한다
pub fn measure(s: &Shape) -> Value {
    let (mut o, both) = (facts(&sound(s)), listen(s));
    let peak = |ear: usize| both.iter().skip(ear).step_by(2).map(|x| x.unsigned_abs() as i64).max().unwrap_or(0) * 100 / 32767;
    o["left_right_peak_percent"] = json!([peak(0), peak(1)]);
    o["tail_ms"] = ((both.len() / 2 - length(s)) as i64 * 1000 / RATE).into();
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

/// 사람이 들어 볼 수 있는 파일. 스피커 하나로 듣는 소리다
pub fn wav(v: &[i16]) -> Vec<u8> {
    file(v, 1)
}
/// 왼쪽과 오른쪽을 번갈아 적은 소리의 파일
pub fn wav_wide(v: &[i16]) -> Vec<u8> {
    file(v, 2)
}
fn file(v: &[i16], sides: u16) -> Vec<u8> {
    let lead = LEAD * sides as usize;
    let n = (lead + v.len()) as u32 * 2;
    let mut b = b"RIFF".to_vec();
    b.extend((36 + n).to_le_bytes());
    b.extend(b"WAVEfmt \x10\0\0\0\x01\0");
    b.extend(sides.to_le_bytes());
    b.extend((RATE as u32).to_le_bytes());
    b.extend((RATE as u32 * 2 * sides as u32).to_le_bytes());
    b.extend((2 * sides).to_le_bytes());
    b.extend(b"\x10\0data");
    b.extend(n.to_le_bytes());
    b.resize(b.len() + lead * 2, 0);
    v.iter().for_each(|x| b.extend(x.to_le_bytes()));
    b
}

/// 되울림은 저절로 멎는다(space.rs). 잘못 고쳐 멎지 않게 되더라도 소리가 끝나고 이만큼(표본)에서 자른다
const LAST: usize = (RATE * 15) as usize;

/// 게임에서 음량 100 으로 한 번 튼 그대로. 좌우가 있고, 되울림이 다 사라질 때까지다
pub fn listen(s: &Shape) -> Vec<i16> {
    let mut m = Mixer::new(&[SoundD { name: String::new(), shape: *s }], &[]);
    m.tick(&[0], None, [100; 3]);
    let mut out = vec![];
    while !m.still() && out.len() / 2 < length(s) + LAST {
        let from = out.len();
        out.resize(from + 2048, 0);
        m.wide(&mut out[from..]);
    }
    let end = out.chunks(2).rposition(|v| v != [0, 0]).map_or(0, |i| i + 1).max(length(s));
    out.truncate(end * 2);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ir;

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
    /// 층으로 다시 지은 준비된 소리: 가운데 파형, 좌우와 되울림까지 (listen)
    const LAYERED: [(&str, u64, u64); 10] = [
        ("Pickup", 2678151553470539923, 13799280399042656253),
        ("Coin", 12965240407934488984, 10571887409687701905),
        ("Jump", 7226058635910289308, 12221213113449203839),
        ("Hit", 13606640207878711436, 16227324768001216139),
        ("Explosion", 9224361192708966768, 6456509044878754699),
        ("Laser", 15484480245241595766, 17019990199837609667),
        ("Powerup", 1370214712239796353, 12896943988324590653),
        ("Death", 13424558713158943197, 1072538244988998099),
        ("Confirm", 857026426367838930, 17817387603469067119),
        ("Cancel", 3300309963951694375, 14608451736423474145),
    ];
    /// songs_are_pinned 의 여덟 곡
    const SONGS: [u64; 8] = [9326922437033866472, 511829888044128277, 7215435518205693611, 7118367534641642677, 13549105173266771753, 14769548747861423860, 849275581039971195, 14591006542957547825];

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

    /// 모든 음과 북. 음악은 효과음과 달리 운영체제의 pow, exp, sin 을 쓰므로 같은 것이 당연하지 않다.
    /// 이 수는 음악을 처음 만든 판에서 잰 것이다. 다른 운영체제에서 이 시험을 돌리면 거기서도 같은지 알 수 있다
    #[test]
    fn songs_are_pinned() {
        use Beat::*;
        let of = |tempo: i64, volume: i64, voices: Vec<(Voice, Vec<Beat>)>| hash(&music(&MusicD { name: "m".into(), tempo, volume, voices }));
        let every: Vec<Beat> = (24..=119).flat_map(|n| [Note(n), Hold]).collect();
        let mut now: Vec<u64> = [Voice::Square, Voice::Pulse, Voice::Triangle].map(|v| of(300, 100, vec![(v, every.clone())])).into();
        now.extend(['k', 's', 'h'].map(|c| of(30, 100, vec![(Voice::Drum, vec![Hit(c), Rest])])));
        // 길게 끄는 음과, 네 줄이 함께 울리는 것
        now.push(of(30, 77, vec![(Voice::Triangle, [vec![Note(33)], vec![Hold; 31]].concat()), (Voice::Pulse, [vec![Note(57)], vec![Hold; 15]].concat())]));
        now.push(of(
            133,
            30,
            vec![
                (Voice::Square, every.iter().rev().map(|b| if *b == Hold { Rest } else { *b }).collect()),
                (Voice::Triangle, every),
                (Voice::Drum, "k.hhs.h.".chars().map(|c| if c == '.' { Rest } else { Hit(c) }).collect()),
            ],
        ));
        assert_eq!(now, SONGS);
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
        for (name, s) in PRESETS.into_iter().chain(CLASSIC) {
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

    /// 파형이 컴퓨터나 판이 바뀌어도 그대로인가. 일부러 바꾸었으면 사람이 다시 듣고 이 표를 고친다.
    /// 옛 준비된 소리의 표는 그대로다: 옛 합성기도, 옛 숫자를 적은 게임도 한 표본 달라지지 않았다
    #[test]
    fn preset_waveforms_are_pinned() {
        let now: Vec<(&str, u64)> = CLASSIC.iter().map(|(n, s)| (*n, hash(&sound(s)))).collect();
        assert_eq!(now, PINNED);
        let now: Vec<(&str, u64, u64)> = PRESETS.iter().map(|(n, s)| (*n, hash(&sound(s)), hash(&listen(s)))).collect();
        assert_eq!(now, LAYERED);
    }

    /// 이름이 약속하는 모양: 오르내림, 두 음, 잡음
    #[test]
    fn presets_have_their_shape() {
        shapes(&PRESETS);
        shapes(&CLASSIC);
    }
    fn shapes(all: &[(&str, Shape); 10]) {
        let preset = |n: &str| all.iter().find(|p| p.0 == n).unwrap().1;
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
        for (i, a) in all.iter().enumerate() {
            for b in &all[..i] {
                let (x, y) = (sound(&a.1), sound(&b.1));
                let n = x.len().min(y.len());
                let dot = |p: &[i16], q: &[i16]| p[..n].iter().zip(&q[..n]).map(|(p, q)| *p as f64 * *q as f64).sum::<f64>();
                let like = dot(&x, &y) / (dot(&x, &x) * dot(&y, &y)).sqrt();
                assert!(like.abs() < 0.5, "{} {} {like}", a.0, b.0);
            }
        }
    }

    /// 이 높이 아래에 있는 힘의 몫 (%). 완만한 거르개로 두 번 깎아 견주는 어림이라, 모두 아래에 있어도 90 에 못 미치곤 한다
    fn below(v: &[i16], hz: i64) -> i64 {
        let mut x: Vec<f64> = v.iter().map(|v| *v as f64).collect();
        let power = |x: &[f64]| x.iter().map(|v| v * v).sum::<f64>();
        let all = power(&x);
        (0..2).for_each(|_| filter(&mut x, hz, 0));
        (power(&x) * 100.0 / all.max(1.0)) as i64
    }
    fn part(v: &[i16], from: i64, to: i64) -> &[i16] {
        &v[span(from) as usize..span(to) as usize]
    }

    /// 다시 지은 열 가지가 저마다 노린 모양인가 (docs/SOUND_DESIGN_GUIDE.md). 그렇게 들리는지는 이 시험이 말하지 못한다
    #[test]
    fn presets_keep_their_promise() {
        let [pickup, coin, jump, hit, explosion, laser, powerup, death, confirm, cancel] = std::array::from_fn(|i| sound(&PRESETS[i].1));
        let tail = |n: &str| listen(&preset(n)).len() as i64 / 2 * 1000 / RATE - preset(n).ms;
        let hz = |v: &[i16], from: i64, to: i64| pitch(part(v, from, to)).unwrap();

        // 줍기는 솟은 뒤 높은 점이 반짝여 끝으로 갈수록 밝고, 되울리지 않는다
        assert!(below(part(&pickup, 0, 25), 3000) > 60 && below(part(&pickup, 60, 100), 3000) < 35 && tail("Pickup") == 0);
        // 동전은 세 배 길고, 치는 순간 배음과 어긋난 쇳소리(2.76배)가 섞이고, 곧 맑아지고, 짧게 되울린다
        let metal = |v: &[i16]| power(v, 1319.0 * 2.76) / power(v, 1319.0);
        assert!(metal(part(&coin, 72, 130)) > 0.3 && metal(part(&coin, 250, 400)) < 0.05);
        assert!(coin.len() > 3 * pickup.len() && metal(part(&pickup, 60, 110)) < 0.05 && (50..400).contains(&tail("Coin")));

        // 뛰기는 처음 절반에 다 솟고, 마르고 가볍다 (낮은 소리가 없다)
        assert!(hz(&jump, 85, 110) - 240 > 430 * 6 / 10 && below(&jump, 100) < 5 && tail("Jump") == 0);
        // 맞기는 딱 소리로 시작해 낮은 몸통만 남는다. 폭발은 그 다섯 배 길고, 배에 오는 소리와 파편과 긴 되울림이 있다
        assert!(below(part(&hit, 0, 12), 1000) < 65 && below(part(&hit, 60, 130), 300) > 75);
        assert!(explosion.len() > 5 * hit.len() && below(part(&explosion, 0, 300), 200) > 30 && tail("Hit") == 0 && tail("Explosion") > 900);

        // 레이저는 길이의 절반 안에 거의 다 떨어진다
        assert!(hz(&laser, 0, 12) > 1400 && below(part(&laser, 0, 20), 700) < 15 && below(part(&laser, 105, 150), 700) > 35);
        // 강화는 도 미 솔 높은 도를 차례로 밟는다: 그때마다 그 음이 가장 크다
        let steps = [(8, 80), (95, 165), (180, 250), (300, 420)].map(|(a, b)| {
            let v = part(&powerup, a, b);
            let loud = [523.0, 659.0, 784.5, 1046.0].map(|f| power(v, f));
            (0..4).max_by(|a, b| loud[*a].total_cmp(&loud[*b])).unwrap()
        });
        assert_eq!(steps, [0, 1, 2, 3]);
        // 죽음은 내려앉다가 끝에 쿵 한다. 길게 되울린다
        assert!(hz(&death, 0, 50) > hz(&death, 300, 350) * 12 / 10 && below(part(&death, 0, 400), 100) < 10 && below(part(&death, 570, 750), 100) > 40 && tail("Death") > 900);

        // 확인은 위로, 취소는 아래로. 확인에는 귀를 찌르는 높은 소리가 거의 없고, 취소는 확인보다 어둡다
        assert!(below(&confirm, 4000) > 80 && below(&confirm, 500) < 15 && below(&cancel, 500) > 35);
        assert!(confirm.len().max(cancel.len()) <= span(200) as usize && tail("Cancel") == 0 && tail("Confirm") < 300);

        // 옛것에 덮어쓰던 게임이 오류 없이 그대로 되는 까닭
        for ((name, new), (_, old)) in PRESETS.iter().zip(&CLASSIC) {
            assert!((new.ms, new.priority, new.jump, new.jump_at) == (old.ms, old.priority, old.jump, old.jump_at) && (new.wave == Wave::Square) == (old.wave == Wave::Square), "{name}");
            assert!(new.attack <= old.attack && new.sustain <= old.sustain && new.decay == 0, "{name}");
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

    /// 넓힌 합성기로 만든 소리 하나와 그 층들
    fn layered(base: Shape, layers: &[Tone]) -> Shape {
        let mut s = base;
        s.layers.iter_mut().zip(layers).for_each(|(to, t)| *to = Some(*t));
        s
    }
    fn peak(v: &[i16]) -> i64 {
        v.iter().map(|x| x.unsigned_abs()).max().unwrap() as i64
    }

    /// 층은 저마다 제 때에 제 높이로 울리고, 합쳐도 파형 하나다
    #[test]
    fn layers_sound_at_their_own_time_and_pitch() {
        let base = Shape { wave: Wave::Sine, freq: 500, ms: 300, volume: 100, sustain: 280, curve: 2, ..Shape::PLAIN };
        let ms = |v: &[i16], a: i64, b: i64| v[span(a) as usize..span(b) as usize].to_vec();
        let late = Tone { at: 100, ms: 100, pitch: 300, sustain: 90, ..Tone::PLAIN };
        let v = sound(&layered(base, &[late]));
        assert_eq!(v.len(), sound(&base).len());
        let third = |a, b| power(&ms(&v, a, b), 1500.0) / power(&ms(&v, a, b), 500.0);
        assert!(third(5, 95) < 0.02 && third(110, 190) > 0.7 && third(205, 275) < 0.02, "{} {} {}", third(5, 95), third(110, 190), third(205, 275));
        // 높이를 적지 않은 층은 바탕과 함께 뛰고, 제 높이를 적은 층은 그대로 있다
        let leap = Shape { jump: 250, jump_at: 150, ..base };
        let v = sound(&layered(leap, &[Tone { ms: 300, sustain: 280, pitch: 200, ..Tone::PLAIN }, Tone { ms: 300, sustain: 280, freq: 3300, ..Tone::PLAIN }]));
        let (a, b) = (ms(&v, 20, 140), ms(&v, 160, 280));
        for (hz, x, y) in [(1000.0, &a, &b), (1500.0, &b, &a)] {
            assert!(power(x, hz) > 20.0 * power(y, hz), "{hz}");
        }
        assert!((power(&a, 3300.0) / power(&b, 3300.0) - 1.0).abs() < 0.1);
        // 크기는 바탕에 견준 것이고, 몇을 겹쳐도 가장 큰 표본은 음량을 넘지 않는다
        let soft = sound(&layered(base, &[Tone { ms: 300, sustain: 280, pitch: 300, volume: 20, ..Tone::PLAIN }]));
        assert!((power(&ms(&soft, 50, 250), 1500.0) / power(&ms(&soft, 50, 250), 500.0) - 0.2).abs() < 0.03);
        let many = layered(base, &[Tone { ms: 300, volume: 200, sustain: 200, pitch: 130, ..Tone::PLAIN }; ir::LAYERS]);
        assert!([v, soft, sound(&many)].iter().all(|v| (8950..=9000).contains(&peak(v))));
        // 소리의 길이를 바꾸면 적은 때도 같은 비율로 는다
        let twice = sound(&Shape { ms: 600, ..layered(Shape { sustain: 560, ..base }, &[Tone { of: 300, ..late }]) });
        let third = |a, b| power(&ms(&twice, a, b), 1500.0) / power(&ms(&twice, a, b), 500.0);
        assert!(third(5, 195) < 0.02 && third(220, 380) > 0.7 && third(410, 550) < 0.02);
    }

    /// 씨앗이 잡음을 정한다. 씨앗을 적으면 층의 차례를 바꿔도 같은 파형이다
    #[test]
    fn seeds_decide_the_noise() {
        let base = Shape { wave: Wave::Noise, ms: 200, volume: 80, curve: 2, seed: 9, ..Shape::PLAIN };
        let a = Tone { wave: Wave::Noise, ms: 150, seed: 4, high_pass: 2000, ..Tone::PLAIN };
        let b = Tone { wave: Wave::Saw, at: 20, ms: 100, seed: 5, noise: 50, low_pass: 900, resonance: 60, ..Tone::PLAIN };
        let c = Tone { wave: Wave::Noise, at: 60, ms: 120, seed: 6, grain: 60, pan: 40, ..Tone::PLAIN };
        let one = render(&layered(base, &[a, b, c]));
        for other in [[c, b, a], [b, a, c], [a, b, c]] {
            let other = render(&layered(base, &other));
            assert!(one.mid == other.mid && one.side == other.side);
        }
        assert!(sound(&Shape { seed: 10, ..base }) != sound(&base));
        // 적지 않으면 층마다 다른 잡음이다. 같은 잡음이 겹치면 커지기만 한다
        let hiss = Tone { wave: Wave::Noise, ms: 200, curve: 2, ..Tone::PLAIN };
        let [x, y] = [1, 2].map(|i| voice::layer(&hiss, &base.base(), 8820, i));
        let dot = |p: &[i64], q: &[i64]| p.iter().zip(q).map(|(p, q)| *p as f64 * *q as f64).sum::<f64>();
        assert!((dot(&x, &y) / (dot(&x, &x) * dot(&y, &y)).sqrt()).abs() < 0.05);
    }

    /// 알갱이: 1초에 적은 수만큼 튀고, 길이와 크기가 제각각이다
    #[test]
    fn grains_scatter_a_sound() {
        let of = |grain: i64| {
            let v = sound(&Shape { wave: Wave::Square, freq: 6000, ms: 3000, volume: 100, sustain: 2990, curve: 2, grain, ..Shape::PLAIN });
            // 1밀리초마다의 크기에서, 앞보다 갑자기 커진 때와 그 크기
            let loud: Vec<i64> = v.chunks(44).map(peak).collect();
            let starts: Vec<usize> = (2..loud.len() - 1).filter(|i| loud[*i] > 90 && loud[*i] > 2 * loud[*i - 2] && loud[*i - 1] <= 2 * loud[*i - 2].max(45)).collect();
            (starts.windows(2).map(|w| w[1] - w[0]).collect::<Vec<_>>(), starts.iter().map(|i| loud[*i + 1]).collect::<Vec<_>>())
        };
        assert!(of(0).0.is_empty());
        for (grain, every) in [(10, 100), (40, 25)] {
            let ((gaps, loud), all) = (of(grain), 3000 / every);
            // 아주 작은 것은 세지 못한다
            assert!(gaps.len() * 100 > all * 80 && gaps.len() <= all * 11 / 10, "{grain} {}", gaps.len());
            assert!(gaps.iter().all(|g| g * 100 >= every * 45) && gaps.iter().any(|g| g * 100 < every * 70) && gaps.iter().any(|g| g * 100 > every * 130), "{gaps:?}");
            assert!(*loud.iter().max().unwrap() > 20 * loud.iter().min().unwrap(), "{loud:?}");
        }
    }

    /// 커지고, level 까지 내려가 머물고, 굽어 사라진다. 적은 때와 크기 그대로다
    #[test]
    fn envelopes_follow_the_written_numbers() {
        let s = Shape { wave: Wave::Sine, freq: 4000, ms: 400, volume: 100, attack: 40, decay: 60, level: 50, sustain: 100, curve: 2, ..Shape::PLAIN };
        let v = sound(&s);
        let loud = |v: &[i16], ms: i64| peak(&v[span(ms) as usize - 12..span(ms) as usize + 12]) * 100 / 9000;
        for (ms, want) in [(20, 50), (41, 99), (70, 62), (110, 50), (199, 50), (300, 12), (390, 0)] {
            assert!((loud(&v, ms) - want).abs() <= 3, "{ms}ms {} {want}", loud(&v, ms));
        }
        // 굽을수록 처음에 빨리 준다
        let half = [1, 2, 4, 8].map(|curve| loud(&sound(&Shape { curve, attack: 0, decay: 0, level: 100, sustain: 0, ..s }), 200));
        assert!(half.windows(2).all(|w| w[1] < w[0]) && (half[0] - 50).abs() <= 2 && (half[1] - 25).abs() <= 2, "{half:?}");
        // 높이: 정한 때까지만 바뀌고 머문다. 굽으면 처음에 거의 다 간다
        let hz = |s: &Shape, ms: i64| pitch(&sound(s)[span(ms) as usize..span(ms) as usize + 900]).unwrap();
        let fall = Shape { freq: 1600, slide: -1200, slide_ms: 200, attack: 0, decay: 0, level: 100, sustain: 390, ..s };
        assert!((hz(&fall, 90) - 1000).abs() < 40 && (hz(&fall, 250) - 400).abs() < 8 && (hz(&fall, 350) - 400).abs() < 8);
        assert!(hz(&Shape { slide_curve: 4, ..fall }, 90) < 500);
    }

    /// 거르개: 세울수록 그 자리가 커지고, 미끄러지면 밝기가 따라간다
    #[test]
    fn filters_can_ring_and_move() {
        let hiss = Shape { wave: Wave::Noise, ms: 900, volume: 100, sustain: 880, low_pass: 1000, resonance: 1, ..Shape::PLAIN };
        // 이웃한 여러 높이를 더해 본다. 잡음은 한 높이만 보면 들쭉날쭉하다
        let band = |v: &[i16], hz: f64| (0..40).map(|i| power(v, hz * (0.9 + i as f64 * 0.005))).sum::<f64>();
        let ring = |r: i64| {
            let v = sound(&Shape { resonance: r, ..hiss });
            band(&v, 1000.0) / band(&v, 300.0)
        };
        let all = [1, 40, 70, 95].map(ring);
        assert!(all.windows(2).all(|w| w[1] > 1.2 * w[0]) && all[3] > 4.0 * all[0], "{all:?}");
        // 두 번 깎는 거르개는 한 번 깎는 옛 거르개보다 가파르다
        let steep = |r: i64| {
            let v = sound(&Shape { resonance: r, ..hiss });
            band(&v, 8000.0) / band(&v, 300.0)
        };
        assert!(steep(1) < 0.3 * steep(0), "{} {}", steep(1), steep(0));
        let v = sound(&Shape { low_pass: 9000, sweep: -8700, resonance: 30, ..hiss });
        let bright = |v: &[i16]| band(v, 4000.0) / band(v, 200.0);
        assert!(bright(&v[..5000]) > 10.0 * bright(&v[v.len() - 5000..]), "{} {}", bright(&v[..5000]), bright(&v[v.len() - 5000..]));
    }

    /// 모든 열쇠를 아무렇게나 섞은 150가지
    fn mixtures() -> Vec<Shape> {
        let mut r = crate::sim::Rng(11);
        let mut pick = |lo: i64, hi: i64| match r.below(6) {
            0 => lo,
            1 => hi,
            _ => lo + r.below((hi - lo + 1) as u64) as i64,
        };
        const WAVES: [Wave; 6] = [Wave::Rough, Wave::Square, Wave::Triangle, Wave::Saw, Wave::Sine, Wave::Noise];
        let one = |_| {
            let ms = pick(5, 300);
            let mut tone = |ms: i64, own: bool| Tone {
                at: if own { pick(0, 300) } else { 0 },
                ms: if own { pick(1, 3000) } else { ms },
                volume: pick(0, 200),
                freq: if own { [0, pick(20, 8000)][pick(0, 1) as usize] } else { pick(20, 8000) },
                pitch: pick(10, 1000),
                slide: pick(-8000, 8000),
                slide_ms: pick(0, 3000),
                slide_curve: pick(1, 8),
                jump: pick(-8000, 8000),
                jump_at: pick(0, 3000),
                vibrato: pick(0, 2000),
                vibrato_rate: pick(1, 50),
                wave: if own && pick(0, 3) == 0 { Wave::Same } else { WAVES[pick(0, 5) as usize] },
                duty: pick(5, 95),
                noise: pick(0, 100),
                seed: pick(0, 65535),
                grain: pick(0, 400),
                attack: pick(0, 3000),
                decay: pick(0, 3000),
                level: pick(0, 100),
                sustain: pick(0, 3000),
                curve: pick(1, 8),
                low_pass: pick(0, 20000),
                sweep: pick(-20000, 20000),
                resonance: pick(0, 100),
                high_pass: pick(0, 20000),
                pan: pick(-100, 100),
                of: if own { pick(0, 3000) } else { 0 },
            };
            let base = tone(ms, false);
            let layers: Vec<Tone> = (0..ir::LAYERS).map(|_| tone(ms, true)).collect();
            let volume = base.volume / 2;
            layered(Shape { volume, ..Shape::PLAIN.with(&base) }, &layers[..layers.len() - volume as usize % 8])
        };
        (0..150).map(one).collect()
    }

    /// 어떤 값을 섞어도 넘치지 않고, 앞뒤는 조용하고, 다시 만들어도 같다
    #[test]
    fn any_mixture_of_values_is_safe() {
        for s in mixtures() {
            let v = render(&s);
            assert!(v.mid.len() == length(&s) && peak(&v.mid) <= 90 * s.volume && (v.side.is_empty() || v.side.len() == v.mid.len()), "{s:?}");
            assert!(v.mid[0] == 0 && v.mid[v.mid.len() - 1].abs() <= 200, "{} {s:?}", v.mid[v.mid.len() - 1]);
            let again = render(&s);
            assert!(again.mid == v.mid && again.side == v.side);
        }
    }

    /// 어느 컴퓨터에서나, 어느 판에서나 표본까지 같다
    #[test]
    fn mixtures_are_pinned() {
        let one = |s: &Shape| {
            let v = render(s);
            hash(&[v.mid, v.side].concat())
        };
        assert_eq!(mixtures().iter().fold(0u64, |all, s| one(s) ^ all.rotate_left(1)), 11520382272453753538);
    }

    /// 가장 짧은 것과 언어가 받아 주는 것(3초)보다 열 배 긴 것, 텅 빈 것, 시작하기 전에 끝나는 층
    #[test]
    fn extreme_lengths_are_safe() {
        let loud = Tone { wave: Wave::Noise, ms: 30_000, volume: 200, freq: 8000, grain: 400, sustain: 30_000, low_pass: 20_000, sweep: -20_000, resonance: 100, pan: 100, ..Tone::PLAIN };
        let old = Shape { volume: 100, freq: 20, slide: 8000, vibrato: 2000, vibrato_rate: 50, sustain: 30_000, ..Shape::PLAIN };
        let new = layered(Shape { reverb: Space::Cave, wet: 100, curve: 8, ..old }, &[loud; ir::LAYERS]);
        for ms in [-5, 0, 1, 2, 3, 5, 3000, 30_000] {
            for s in [old, Shape { decay: 1, level: 50, ..old }, new].map(|s| Shape { ms, ..s }) {
                let v = render(&s);
                assert!(v.mid.len() as i64 == span(ms).max(1) && peak(&v.mid) <= 9000 && [0, v.mid.len()].contains(&v.side.len()), "{ms}");
                // 마지막 EDGE 표본에 걸쳐 고르게 사라지므로, 끝의 셋은 가장 큰 것의 3 / EDGE 를 넘지 못한다
                assert!(ms < 3000 || peak(&v.mid[v.mid.len() - 3..]) <= 9000 * 3 / EDGE && peak(&v.mid) > 8900, "{ms}");
                assert!(ms > 5 || listen(&s).len() < LAST, "{ms}: 되울림은 자르기 전에 멎는다");
            }
        }
        // 음량이 0 이면 되울림도 없고, 소리보다 늦게 시작하는 층은 없는 것과 같다
        assert!(listen(&Shape { ms: 100, volume: 0, ..new }).iter().all(|v| *v == 0));
        let one = Shape { ms: 100, decay: 1, level: 50, ..old };
        assert!(sound(&layered(one, &[Tone { at: 100, ..loud }, Tone { at: 3000, ..loud }])) == sound(&one));
    }

    /// 새 준비된 소리의 잰 수: 치우치지도 잘리지도 않고, 양쪽에서 들린다. 듣기 좋은가와는 다른 이야기다
    #[test]
    fn presets_measure_as_designed() {
        for (name, s) in PRESETS {
            let m = measure(&s);
            let of = |k: &str| m[k].as_f64().unwrap_or_else(|| panic!("{name} {k}: {m}"));
            assert!(of("ms") as i64 == s.ms && of("dc_percent").abs() <= 0.05 && of("clipped") == 0.0 && m.get("silent").is_none(), "{name} {m}");
            // 소리는 바로 시작하고(5밀리초), 길이의 절반을 넘게 들린다
            let (from, to) = (m["loud_ms"][0].as_i64().unwrap(), m["loud_ms"][1].as_i64().unwrap());
            assert!(from <= 5 && to > s.ms / 2, "{name} {m}");
            // 한 점만 뾰족하지도, 납작하게 눌리지도 않았다
            let crest = of("peak_percent") / of("rms_percent");
            assert!((1.8..8.0).contains(&crest), "{name} {crest}");
            let [l, r] = [0, 1].map(|i| m["left_right_peak_percent"][i].as_i64().unwrap());
            assert!(l.min(r) * 10 >= l.max(r) * 8 && l.max(r) < 40, "{name} {l} {r}");
        }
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
