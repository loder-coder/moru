//! 창에서 플레이: 고정 틱, 키보드·마우스·게임패드, 소리와 음악, 저장.

use crate::code::Code;
use crate::render::Canvas;
use crate::sim::Trace;
use crate::vm::{Input, Vm};
use minifb::{Key, MouseButton, MouseMode, Window, WindowOptions};
use std::path::PathBuf;
use std::time::{Duration, Instant};

const MAP: &[(Key, u8)] = &[(Key::Left, 0), (Key::Right, 1), (Key::Up, 2), (Key::Down, 3), (Key::Z, 4), (Key::Space, 4), (Key::X, 5), (Key::Enter, 6), (Key::LeftShift, 7), (Key::RightShift, 7)];

/// 기록이 있으면 그대로 재생하고, 끝나면 사람이 이어서 한다. 그때는 저장하지 않는다.
pub fn play(c: &Code, badge: &str, trace: Option<Trace>, save: PathBuf) -> Result<(), String> {
    let s = c.scale as usize;
    let (w, h) = (c.w as usize, c.h as usize);
    let title = format!("{}{badge}", c.title);
    let mut win = Window::new(&title, w * s, h * s, WindowOptions::default()).map_err(|e| e.to_string())?;
    win.set_target_fps(c.fps as usize);
    let seed = match &trace {
        Some(t) => t.seed,
        None => std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(1, |d| d.as_nanos() as i64),
    };
    let mut store = (trace.is_none() && !c.saves.is_empty()).then(|| Store::open(c, save));
    let mut script = trace.map(|t| t.inputs().collect::<Vec<_>>().into_iter());
    let mut vm = Vm::new(c, seed, false);
    if let Some(s) = &store {
        vm.load(&s.kept);
    }
    let fail = |v: crate::vm::Violation| format!("{} ({})", v.what, v.unit);
    vm.begin().map_err(fail)?;
    let mut canvas = Canvas::new(c.w, c.h);
    let mut big = vec![0u32; w * s * h * s];
    let mut sound = audio::Audio::new(&c.sounds, &c.musics);
    let mut pads = pad::Pads::default();
    while win.is_open() && !win.is_key_down(Key::Escape) {
        let mut i = Input::default();
        for (k, b) in MAP {
            if win.is_key_down(*k) {
                i.keys |= 1 << b;
            }
        }
        if win.is_active() {
            i.keys |= pads.read();
        }
        if win.get_mouse_down(MouseButton::Left) {
            i.keys |= 1 << 8;
        }
        if let Some((x, y)) = win.get_mouse_pos(MouseMode::Clamp) {
            (i.mx, i.my) = (x as i32 / s as i32, y as i32 / s as i32);
        }
        if let Some(t) = &mut script {
            match t.next() {
                Some(x) => i = x,
                None => script = None,
            }
        }
        vm.tick(i).map_err(fail)?;
        for n in &vm.sounds {
            sound.play(*n as usize);
        }
        sound.tune(vm.music);
        if let Some(s) = &mut store {
            if s.keep(vm.saved()).is_err() {
                win.set_title(&format!("{title} — 저장할 수 없음"));
            }
        }
        vm.draw(&mut canvas).map_err(fail)?;
        for y in 0..h {
            let row = &canvas.px[y * w..(y + 1) * w];
            let at = y * s * w * s;
            for (x, p) in row.iter().enumerate() {
                big[at + x * s..at + (x + 1) * s].fill(*p);
            }
            for k in 1..s {
                big.copy_within(at..at + w * s, at + k * w * s);
            }
        }
        win.update_with_buffer(&big, w * s, h * s).map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// 꺼도 남는 값의 파일: { "이름": 수 또는 enum 값의 이름 }
struct Store<'c> {
    c: &'c Code,
    file: PathBuf,
    kept: Vec<(String, i64)>,
    /// 파일에 아직 쓰지 않은 변화가 있는가
    dirty: bool,
    wrote: Instant,
}

impl Store<'_> {
    fn open(c: &Code, file: PathBuf) -> Store<'_> {
        let text = std::fs::read_to_string(&file).unwrap_or_default();
        Store { c, file, kept: read_save(c, &text), dirty: false, wrote: Instant::now() }
    }

    /// 바뀐 값을 적어도 1초에 한 번은 파일에 옮긴다
    fn keep(&mut self, now: Vec<(String, i64)>) -> std::io::Result<()> {
        if now != self.kept {
            self.kept = now;
            self.dirty = true;
        }
        if self.dirty && self.wrote.elapsed() > Duration::from_secs(1) {
            self.write()
        } else {
            Ok(())
        }
    }

    fn write(&mut self) -> std::io::Result<()> {
        self.wrote = Instant::now();
        if let Some(d) = self.file.parent() {
            std::fs::create_dir_all(d)?;
        }
        // 쓰다가 꺼져도 옛 파일이 남고, 같은 게임을 둘 켜도 서로의 쓰다 만 파일을 끼우지 않는다
        crate::fence::replace(&self.file, write_save(self.c, &self.kept).as_bytes())?;
        self.dirty = false;
        Ok(())
    }
}

impl Drop for Store<'_> {
    fn drop(&mut self) {
        if self.dirty {
            let _ = self.write();
        }
    }
}

/// 모르는 이름, 범위 밖의 값, 깨진 파일은 무시한다 (그 값은 초깃값이 된다)
pub fn read_save(c: &Code, text: &str) -> Vec<(String, i64)> {
    let old: serde_json::Map<String, serde_json::Value> = serde_json::from_str(text).unwrap_or_default();
    let one = |s: &crate::code::SaveL| {
        let v = old.get(&s.name)?;
        let n = if s.names.is_empty() { v.as_i64()? } else { s.names.iter().position(|n| Some(n.as_str()) == v.as_str())? as i64 };
        (s.lo..=s.hi).contains(&n).then(|| (s.name.clone(), n))
    };
    c.saves.iter().filter_map(one).collect()
}

pub fn write_save(c: &Code, v: &[(String, i64)]) -> String {
    let one = |s: &crate::code::SaveL| {
        let n = v.iter().find(|x| x.0 == s.name)?.1;
        Some((s.name.clone(), s.names.get(n as usize).map_or(n.into(), |x| x.clone().into())))
    };
    let m: serde_json::Map<String, serde_json::Value> = c.saves.iter().filter_map(one).collect();
    serde_json::to_string_pretty(&m).unwrap() + "\n"
}

/// 배포판의 저장 파일 자리: 사용자별 응용 프로그램 폴더
pub fn save_path(title: &str) -> PathBuf {
    let base = std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    let name: String = title.chars().map(|c| if c.is_alphanumeric() || " -_".contains(c) { c } else { '_' }).collect();
    let name = crate::fence::name(name.trim()).map_or_else(|_| format!("game {}", name.trim()), String::from);
    base.join("moru").join(name).join("save.json")
}

/// 게임패드 버튼과 왼쪽 스틱 → 키. A는 Key.A, B와 X는 Key.B, Back은 Key.Select.
fn pad_keys(buttons: u16, lx: i16, ly: i16) -> u16 {
    const FAR: i16 = 12000;
    let on = |mask: u16| buttons & mask != 0;
    let keys = [on(4) || lx < -FAR, on(8) || lx > FAR, on(1) || ly > FAR, on(2) || ly < -FAR, on(0x1000), on(0x2000 | 0x4000), on(0x10), on(0x20)];
    keys.iter().enumerate().map(|(i, k)| (*k as u16) << i).sum()
}

#[cfg(windows)]
mod pad {
    #[repr(C)]
    #[derive(Default)]
    struct State {
        packet: u32,
        buttons: u16,
        triggers: [u8; 2],
        left: [i16; 2],
        right: [i16; 2],
    }
    #[link(name = "xinput9_1_0", kind = "raw-dylib")]
    extern "system" {
        fn XInputGetState(user: u32, state: *mut State) -> u32;
    }

    /// 꽂히지 않은 자리를 묻는 것은 느리므로 2초쯤에 한 번만 다시 본다
    #[derive(Default)]
    pub struct Pads {
        skip: [u32; 4],
    }
    impl Pads {
        pub fn read(&mut self) -> u16 {
            let mut keys = 0;
            for (i, skip) in self.skip.iter_mut().enumerate() {
                if *skip > 0 {
                    *skip -= 1;
                    continue;
                }
                let mut s = State::default();
                if unsafe { XInputGetState(i as u32, &mut s) } == 0 {
                    keys |= super::pad_keys(s.buttons, s.left[0], s.left[1]);
                } else {
                    *skip = 120 + i as u32 * 7;
                }
            }
            keys
        }
    }
}

#[cfg(not(windows))]
mod pad {
    #[derive(Default)]
    pub struct Pads;
    impl Pads {
        pub fn read(&mut self) -> u16 {
            0
        }
    }
}

/// 소리 만들기: 파형을 미리 계산해 둔다.
mod synth {
    use crate::ir::{Beat, MusicD, SoundD, Voice};

    pub const RATE: i64 = 44100;

    /// 짧은 효과음 하나
    pub fn sound(s: &SoundD) -> Vec<i16> {
        let n = (s.ms * RATE / 1000).max(1);
        let mut phase = 0.0f64;
        let mut seed = 1u32;
        let mut hiss = 0.0;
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

    #[cfg(test)]
    mod tests {
        use super::*;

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
    }
}

#[cfg(windows)]
mod audio {
    //! winmm: 목소리마다 장치를 하나씩 열면 윈도우가 섞어 준다.
    use super::synth::{self, RATE};
    use crate::ir::{MusicD, SoundD};

    #[repr(C)]
    struct Format {
        tag: u16,
        channels: u16,
        rate: u32,
        bytes: u32,
        align: u16,
        bits: u16,
        extra: u16,
    }
    #[repr(C)]
    struct Header {
        data: *const i16,
        len: u32,
        recorded: u32,
        user: usize,
        flags: u32,
        loops: u32,
        next: *mut Header,
        reserved: usize,
    }
    #[link(name = "winmm")]
    extern "system" {
        fn waveOutOpen(h: *mut isize, id: u32, f: *const Format, cb: usize, inst: usize, flags: u32) -> u32;
        fn waveOutPrepareHeader(h: isize, hdr: *mut Header, size: u32) -> u32;
        fn waveOutUnprepareHeader(h: isize, hdr: *mut Header, size: u32) -> u32;
        fn waveOutWrite(h: isize, hdr: *mut Header, size: u32) -> u32;
        fn waveOutReset(h: isize) -> u32;
        fn waveOutClose(h: isize) -> u32;
    }

    const SIZE: u32 = std::mem::size_of::<Header>() as u32;
    /// 처음과 끝이 같은 조각이면 장치가 알아서 되풀이한다
    const LOOP: u32 = 4 | 8;

    struct Out {
        h: isize,
        hdr: Box<Header>,
    }

    impl Out {
        /// 소리 장치가 없으면 None. 그때는 조용히 진행한다.
        fn open() -> Option<Out> {
            let f = Format { tag: 1, channels: 1, rate: RATE as u32, bytes: RATE as u32 * 2, align: 2, bits: 16, extra: 0 };
            let mut h = 0;
            let hdr = Header { data: std::ptr::null(), len: 0, recorded: 0, user: 0, flags: 0, loops: 0, next: std::ptr::null_mut(), reserved: 0 };
            (unsafe { waveOutOpen(&mut h, u32::MAX, &f, 0, 0, 0) } == 0).then(|| Out { h, hdr: Box::new(hdr) })
        }
        fn stop(&mut self) {
            unsafe {
                waveOutReset(self.h);
                if self.hdr.flags != 0 {
                    waveOutUnprepareHeader(self.h, &mut *self.hdr, SIZE);
                }
            }
            self.hdr.flags = 0;
        }
        /// wave는 멈추거나 닫을 때까지 살아 있어야 한다. hdr는 Box라서 주소가 바뀌지 않는다.
        unsafe fn start(&mut self, wave: &[i16], repeat: bool) {
            self.stop();
            self.hdr.data = wave.as_ptr();
            self.hdr.len = wave.len() as u32 * 2;
            waveOutPrepareHeader(self.h, &mut *self.hdr, SIZE);
            if repeat {
                self.hdr.flags |= LOOP;
                self.hdr.loops = u32::MAX;
            }
            waveOutWrite(self.h, &mut *self.hdr, SIZE);
        }
    }

    impl Drop for Out {
        fn drop(&mut self) {
            self.stop();
            unsafe { waveOutClose(self.h) };
        }
    }

    pub struct Audio {
        // 필드는 적힌 순서로 사라진다: 장치를 닫은 뒤에 파형을 버린다
        voices: Vec<Out>,
        band: Option<Out>,
        waves: Vec<Vec<i16>>,
        songs: Vec<Vec<i16>>,
        next: usize,
        now: Option<u16>,
    }

    impl Audio {
        pub fn new(sounds: &[SoundD], musics: &[MusicD]) -> Audio {
            Audio {
                voices: if sounds.is_empty() { vec![] } else { (0..6).filter_map(|_| Out::open()).collect() },
                band: if musics.is_empty() { None } else { Out::open() },
                waves: sounds.iter().map(synth::sound).collect(),
                songs: musics.iter().map(synth::music).collect(),
                next: 0,
                now: None,
            }
        }

        pub fn play(&mut self, i: usize) {
            if !self.voices.is_empty() {
                self.next = (self.next + 1) % self.voices.len();
                // waves는 Audio가 사는 동안 바뀌지 않는다
                unsafe { self.voices[self.next].start(&self.waves[i], false) };
            }
        }

        /// 배경 음악을 m으로. 이미 그것이면 그대로 둔다.
        pub fn tune(&mut self, m: Option<u16>) {
            if m == self.now {
                return;
            }
            self.now = m;
            match (&mut self.band, m) {
                (Some(b), Some(i)) => unsafe { b.start(&self.songs[i as usize], true) },
                (Some(b), None) => b.stop(),
                _ => {}
            }
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use crate::ir::{Beat, Voice};

        #[link(name = "winmm")]
        extern "system" {
            fn waveOutGetPosition(h: isize, t: *mut [u32; 3], size: u32) -> u32;
        }

        /// 음량 0인 음악을 실제 장치에 걸어, 한 바퀴가 끝난 뒤에도 이어지는지 본다
        #[test]
        fn music_keeps_looping_on_the_real_device() {
            // 16분음표 넷: 0.2초
            let song = |n| MusicD { name: "m".into(), tempo: 300, volume: 0, voices: vec![(Voice::Square, vec![Beat::Note(n); 4])] };
            let mut a = Audio::new(&[], &[song(60), song(64)]);
            if a.band.is_none() {
                return; // 소리 장치가 없는 컴퓨터
            }
            let played = |a: &Audio| {
                let mut t = [2u32, 0, 0]; // TIME_SAMPLES
                assert_eq!(unsafe { waveOutGetPosition(a.band.as_ref().unwrap().h, &mut t, 12) }, 0);
                (t[0], t[1])
            };
            let wait = |ms| std::thread::sleep(std::time::Duration::from_millis(ms));
            a.tune(Some(0));
            wait(900);
            a.tune(Some(0)); // 같은 음악이면 처음부터 다시 틀지 않는다
            let (kind, n) = played(&a);
            let one = a.songs[0].len() as u32;
            assert!(kind == 2 && n > 2 * one, "{n} / {one}");
            a.tune(Some(1));
            wait(100);
            assert!(played(&a).1 < n);
            a.tune(None);
            assert_eq!(played(&a).1, 0);
        }
    }
}

#[cfg(not(windows))]
mod audio {
    use crate::ir::{MusicD, SoundD};
    pub struct Audio;
    impl Audio {
        pub fn new(_: &[SoundD], _: &[MusicD]) -> Audio {
            Audio
        }
        pub fn play(&mut self, _: usize) {}
        pub fn tune(&mut self, _: Option<u16>) {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pad_buttons_become_keys() {
        assert_eq!(pad_keys(0, 0, 0), 0);
        assert_eq!(pad_keys(4, 0, 0), 1); // 십자 왼쪽 → Left
        assert_eq!(pad_keys(0, 20000, 20000), 1 << 1 | 1 << 2); // 스틱 오른쪽 위
        assert_eq!(pad_keys(0, -5000, -5000), 0); // 살짝 기운 것은 무시
        assert_eq!(pad_keys(0x1000 | 0x4000 | 0x10, 0, 0), 1 << 4 | 1 << 5 | 1 << 6);
        // 꽂혀 있지 않아도 안전하게 부를 수 있다
        let mut p = pad::Pads::default();
        (0..200).for_each(|_| assert!(p.read() < 1 << 8));
    }

    #[test]
    fn saves_survive_and_bad_files_do_not_matter() {
        let src = "game \"t\" { screen 64 64 } enum M { A, B } save { best: int[0 to 9] = 1  last: M = M.A } tick { } draw { }";
        let p = crate::check::load(&[("s".into(), src.into(), false)], &Default::default()).1.unwrap();
        let c = crate::code::compile(&p, false);
        let v = vec![("best".to_string(), 7), ("last".to_string(), 1)];
        assert_eq!(read_save(&c, &write_save(&c, &v)), v);
        assert!(write_save(&c, &v).contains("\"B\"")); // enum은 이름으로 남긴다
        for bad in ["", "{", "[1]", "{\"best\": 10, \"last\": \"C\", \"other\": 3}", "{\"best\": \"x\"}"] {
            assert!(read_save(&c, bad).is_empty(), "{bad}");
        }
        let mut vm = Vm::new(&c, 1, false);
        vm.load(&[("best".into(), 99), ("last".into(), 1)]);
        assert_eq!(vm.saved(), [("best".to_string(), 1), ("last".to_string(), 1)]);

        let file = std::env::temp_dir().join(format!("moru-test-{}", std::process::id())).join("save.json");
        let mut s = Store::open(&c, file.clone());
        s.keep(v.clone()).unwrap();
        drop(s); // 끌 때 남은 것을 쓴다
        assert_eq!(Store::open(&c, file.clone()).kept, v);
        std::fs::remove_dir_all(file.parent().unwrap()).unwrap();
    }

    /// 같은 게임을 둘 켜서 함께 저장해도 파일은 언제나 한쪽이 온전히 쓴 것이다
    #[test]
    fn two_players_never_mix_their_saves() {
        let src = "game \"t\" { screen 64 64 } save { a: int[0 to 9] = 0  b: int[0 to 99999999] = 0 } tick { } draw { }";
        let p = crate::check::load(&[("s".into(), src.into(), false)], &Default::default()).1.unwrap();
        let c = crate::code::compile(&p, false);
        let file = std::env::temp_dir().join(format!("moru-test-two-{}", std::process::id())).join("save.json");
        let v = |i: i64| vec![("a".to_string(), i), ("b".to_string(), if i == 1 { 7 } else { 22222222 })];
        Store { c: &c, file: file.clone(), kept: v(1), dirty: true, wrote: Instant::now() }.write().unwrap();
        std::thread::scope(|t| {
            let all: Vec<_> = [1, 2]
                .map(|i| {
                    let mut s = Store { c: &c, file: file.clone(), kept: v(i), dirty: true, wrote: Instant::now() };
                    // Windows 는 남이 읽는 순간의 바꿔 끼우기를 거절할 수 있다. 그때는 다음에 다시 쓴다
                    t.spawn(move || (0..200).filter(|_| s.write().is_ok()).count())
                })
                .into_iter()
                .collect();
            while all.iter().any(|h| !h.is_finished()) {
                if let Ok(s) = std::fs::read_to_string(&file) {
                    let now = read_save(&c, &s);
                    assert!(now == v(1) || now == v(2), "{s:?}");
                }
            }
            assert!(all.into_iter().all(|h| h.join().unwrap() > 0));
        });
        std::fs::remove_dir_all(file.parent().unwrap()).unwrap();
    }
}
