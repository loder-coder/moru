//! 창에서 플레이: 고정 틱, 키보드·마우스·게임패드, 소리와 음악, 저장.
//! 저장 파일, 게임패드, 소리 장치는 Studio 의 미리보기도 함께 쓴다.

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
        sound.tick_at(&vm.sounds, &vm.pans, vm.music, vm.volume());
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

/// 저장 파일의 크기
const SAVE: u64 = 1 << 20;

/// 꺼도 남는 값의 파일: { "이름": 수 또는 enum 값의 이름 }
pub struct Store<'c> {
    c: &'c Code,
    file: PathBuf,
    pub kept: Vec<(String, i64)>,
    /// 파일에 아직 쓰지 않은 변화가 있는가
    dirty: bool,
    wrote: Instant,
}

impl Store<'_> {
    pub fn open(c: &Code, file: PathBuf) -> Store<'_> {
        let text = crate::fence::load(&file, "", SAVE).ok().and_then(|b| String::from_utf8(b).ok()).unwrap_or_default();
        Store { c, file, kept: read_save(c, &text), dirty: false, wrote: Instant::now() }
    }

    /// 바뀐 값을 적어도 1초에 한 번은 파일에 옮긴다
    pub fn keep(&mut self, now: Vec<(String, i64)>) -> std::io::Result<()> {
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

/// 만드는 동안의 저장 파일 자리. `moru run` 과 Studio 가 함께 쓴다. 프로젝트 밖을 가리키는 링크이면 쓰지 않는다
pub fn save_in(f: &crate::fence::Fence) -> Result<PathBuf, String> {
    let file = f.folder("proof")?.join("play.save.json");
    if std::fs::symlink_metadata(&file).is_ok() && !f.holds(&file) {
        return Err("proof/play.save.json: 프로젝트 밖을 가리키는 링크".into());
    }
    Ok(file)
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
pub mod pad {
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
pub mod pad {
    #[derive(Default)]
    pub struct Pads;
    impl Pads {
        pub fn read(&mut self) -> u16 {
            0
        }
    }
}

/// 소리 만들기: 파형을 미리 계산해 둔다.
/// 소리를 장치로 보낸다. 섞기는 sound::Mixer 가 하고, 여기서는 따로 도는 줄기 하나가 장치의 빈 조각을 채운다.
/// 창이 멈칫해도 소리는 끊기지 않고, 장치가 없거나 도중에 사라져도 게임은 그대로 간다.
pub mod audio {
    use crate::ir::{MusicD, SoundD};
    use crate::sound::Mixer;
    use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::Relaxed};
    use std::sync::{Arc, Mutex, MutexGuard};
    use std::thread::JoinHandle;
    use std::time::Duration;

    /// 장치에 한 번에 건네는 표본 (11.6밀리초)
    pub const BLOCK: usize = 512;

    /// 소리를 받는 곳. 진짜는 Speaker 이고, 시험에서는 마음대로 고장 나는 가짜를 쓴다
    pub trait Sink {
        /// 빈 조각을 모두 채우고, 다음 조각이 빌 때까지 기다린다.
        /// 돌려주는 것은 채우기 전에 장치가 굶었는가. 장치가 사라졌으면 None
        fn feed(&mut self, fill: &mut dyn FnMut(&mut [i16])) -> Option<bool>;
        /// 표본을 왼쪽과 오른쪽으로 번갈아 받는가. 아니면 스피커 하나로 듣는 한 줄이다
        fn wide(&self) -> bool {
            false
        }
    }

    /// 장치의 지금 모습. 소리가 정말 나갔는지는 게임의 상태가 아니라 여기에만 있다
    #[derive(Default)]
    pub struct Health {
        pub on: AtomicBool,
        /// 좌우를 따로 내보내고 있는가
        pub wide: AtomicBool,
        /// 장치에 건넨 표본. 좌우는 함께 하나로 센다
        pub sent: AtomicU64,
        /// 제때 채우지 못해 끊긴 수
        pub dry: AtomicU32,
        /// 쓰던 장치가 사라진 수
        pub lost: AtomicU32,
        stop: AtomicBool,
    }

    pub struct Audio {
        mixer: Arc<Mutex<Mixer>>,
        pub health: Arc<Health>,
        thread: Option<JoinHandle<()>>,
    }

    fn lock(m: &Mutex<Mixer>) -> MutexGuard<'_, Mixer> {
        m.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// 장치를 열고, 사라지면 `rest` 마다 다시 찾는다. 장치가 없는 동안에도 소리의 시간은 흐른다
    fn serve<S: Sink>(mixer: &Mutex<Mixer>, health: &Health, open: impl Fn() -> Option<S>, rest: Duration) {
        while !health.stop.load(Relaxed) {
            let Some(mut to) = open() else {
                std::thread::sleep(rest);
                lock(mixer).skip((rest.as_micros() as i64 * crate::sound::RATE / 1_000_000) as usize);
                continue;
            };
            let wide = to.wide();
            health.wide.store(wide, Relaxed);
            health.on.store(true, Relaxed);
            while !health.stop.load(Relaxed) {
                let mut fill = |out: &mut [i16]| {
                    if wide {
                        lock(mixer).wide(out);
                    } else {
                        lock(mixer).fill(out);
                    }
                    health.sent.fetch_add(out.len() as u64 / if wide { 2 } else { 1 }, Relaxed);
                };
                match to.feed(&mut fill) {
                    Some(dry) => drop(health.dry.fetch_add(dry as u32, Relaxed)),
                    None => {
                        health.lost.fetch_add(1, Relaxed);
                        break;
                    }
                }
            }
            health.on.store(false, Relaxed);
        }
    }

    impl Audio {
        pub fn new(sounds: &[SoundD], musics: &[MusicD]) -> Audio {
            // 소리가 없는 게임은 장치를 열지 않는다
            let silent = sounds.is_empty() && musics.is_empty();
            Audio::to(Mixer::new(sounds, musics), (cfg!(windows) && !silent).then_some(speaker::Speaker::open), Duration::from_millis(250))
        }

        fn to<S: Sink + 'static>(mixer: Mixer, open: Option<impl Fn() -> Option<S> + Send + 'static>, rest: Duration) -> Audio {
            let (mixer, health) = (Arc::new(Mutex::new(mixer)), Arc::new(Health::default()));
            let thread = open.map(|open| {
                let (m, h) = (mixer.clone(), health.clone());
                std::thread::spawn(move || serve(&m, &h, open, rest))
            });
            Audio { mixer, health, thread }
        }

        /// 한 틱의 소리들. 무엇이 울리는지는 게임이 정하고 여기서는 옮기기만 한다
        pub fn tick(&mut self, sounds: &[u16], music: Option<u16>, volume: [i64; 3]) {
            self.tick_at(sounds, &[], music, volume);
        }
        /// 효과음마다 들리는 자리까지
        pub fn tick_at(&mut self, sounds: &[u16], pans: &[i64], music: Option<u16>, volume: [i64; 3]) {
            if self.thread.is_some() {
                lock(&self.mixer).tick_at(sounds, pans, music, volume);
            }
        }
    }

    impl Drop for Audio {
        fn drop(&mut self) {
            self.health.stop.store(true, Relaxed);
            if let Some(t) = self.thread.take() {
                let _ = t.join();
            }
        }
    }

    #[cfg(windows)]
    mod speaker {
        //! winmm: 윈도우에 늘 있는 것이라 딸려 오는 것이 없다. 작은 조각들을 돌려 가며 이어 붙인다.
        use super::{Sink, BLOCK};
        use crate::sound::RATE;

        /// 돌려 쓰는 조각의 수. 소리는 이만큼 늦게 나온다 (BLOCK x COUNT = 46밀리초)
        const COUNT: usize = 4;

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
        #[link(name = "kernel32")]
        extern "system" {
            fn CreateEventW(security: usize, manual: i32, on: i32, name: usize) -> isize;
            fn WaitForSingleObject(h: isize, ms: u32) -> u32;
            fn CloseHandle(h: isize) -> i32;
            fn GetCurrentThread() -> isize;
            fn SetThreadPriority(h: isize, n: i32) -> i32;
        }

        const SIZE: u32 = std::mem::size_of::<Header>() as u32;
        /// 장치가 조각을 다 썼다
        const DONE: u32 = 1;
        /// 조각이 이만큼(밀리초) 돌아오지 않으면 사라진 장치로 본다
        const STUCK: u32 = 1000;

        /// 조각과 표본의 주소는 장치가 붙들고 있으므로 옮기지 않는다
        pub struct Speaker {
            h: isize,
            bell: isize,
            parts: Box<[(Header, [i16; BLOCK * 2]); COUNT]>,
            next: usize,
            started: bool,
            /// 한 때에 건네는 표본의 수: 좌우이면 2
            sides: usize,
        }

        impl Speaker {
            /// 소리 장치가 없으면 None. 좌우를 받지 않는 장치이면 한 줄로 연다
            pub fn open() -> Option<Speaker> {
                Speaker::with(2).or_else(|| Speaker::with(1))
            }
            fn with(sides: usize) -> Option<Speaker> {
                let each = sides as u32 * 2;
                let f = Format { tag: 1, channels: sides as u16, rate: RATE as u32, bytes: RATE as u32 * each, align: each as u16, bits: 16, extra: 0 };
                let part = |_| (Header { data: std::ptr::null(), len: BLOCK as u32 * each, recorded: 0, user: 0, flags: 0, loops: 0, next: std::ptr::null_mut(), reserved: 0 }, [0; BLOCK * 2]);
                let mut s = Speaker { h: 0, bell: unsafe { CreateEventW(0, 0, 0, 0) }, parts: Box::new(std::array::from_fn(part)), next: 0, started: false, sides };
                // 0x50000: 조각을 다 쓰면 종을 울린다
                if s.bell == 0 || unsafe { waveOutOpen(&mut s.h, u32::MAX, &f, s.bell as usize, 0, 0x50000) } != 0 {
                    s.h = 0;
                    return None;
                }
                for (hdr, data) in s.parts.iter_mut() {
                    hdr.data = data.as_ptr();
                    if unsafe { waveOutPrepareHeader(s.h, hdr, SIZE) } != 0 {
                        return None;
                    }
                    hdr.flags |= DONE;
                }
                unsafe { SetThreadPriority(GetCurrentThread(), 2) };
                Some(s)
            }
            /// 장치가 다른 줄기에서 고쳐 쓰는 값이라 늘 새로 읽는다
            fn free(&self, i: usize) -> bool {
                unsafe { std::ptr::read_volatile(&self.parts[i].0.flags) & DONE != 0 }
            }
        }

        impl Sink for Speaker {
            fn feed(&mut self, fill: &mut dyn FnMut(&mut [i16])) -> Option<bool> {
                let dry = self.started && (0..COUNT).all(|i| self.free(i));
                for _ in 0..COUNT {
                    if !self.free(self.next) {
                        break;
                    }
                    let (hdr, data) = &mut self.parts[self.next];
                    fill(&mut data[..BLOCK * self.sides]);
                    if unsafe { waveOutWrite(self.h, hdr, SIZE) } != 0 {
                        return None;
                    }
                    self.next = (self.next + 1) % COUNT;
                }
                self.started = true;
                let mut waited = 0;
                while !self.free(self.next) {
                    // 종은 여러 번 울려도 한 번으로 남을 수 있어 가끔 직접 본다
                    unsafe { WaitForSingleObject(self.bell, 50) };
                    waited += 50;
                    if waited > STUCK {
                        return None;
                    }
                }
                Some(dry)
            }
            fn wide(&self) -> bool {
                self.sides == 2
            }
        }

        impl Drop for Speaker {
            fn drop(&mut self) {
                unsafe {
                    if self.h != 0 {
                        waveOutReset(self.h);
                        for (hdr, _) in self.parts.iter_mut() {
                            waveOutUnprepareHeader(self.h, hdr, SIZE);
                        }
                        waveOutClose(self.h);
                    }
                    if self.bell != 0 {
                        CloseHandle(self.bell);
                    }
                }
            }
        }
    }

    #[cfg(not(windows))]
    mod speaker {
        pub struct Speaker;
        impl Speaker {
            pub fn open() -> Option<Speaker> {
                None
            }
        }
        impl super::Sink for Speaker {
            fn feed(&mut self, _: &mut dyn FnMut(&mut [i16])) -> Option<bool> {
                None
            }
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use crate::ir::{Beat, Shape, Voice};
        use std::time::Instant;

        /// 받은 표본을 적고, 정한 만큼 받으면 고장 난다
        struct Fake(Arc<Mutex<Vec<i16>>>, usize);
        impl Sink for Fake {
            fn feed(&mut self, fill: &mut dyn FnMut(&mut [i16])) -> Option<bool> {
                self.1 = self.1.checked_sub(1)?;
                let mut b = [0; BLOCK];
                fill(&mut b);
                self.0.lock().unwrap().extend(b);
                std::thread::sleep(Duration::from_micros(200));
                Some(false)
            }
        }
        fn mixer() -> Mixer {
            let song = MusicD { name: "m".into(), tempo: 300, volume: 50, voices: vec![(Voice::Square, vec![Beat::Note(60); 4])] };
            Mixer::new(&[SoundD { name: "s".into(), shape: Shape::PLAIN }], &[song])
        }
        fn wait(what: &str, f: impl Fn() -> bool) {
            let t = Instant::now();
            while !f() {
                assert!(t.elapsed() < Duration::from_secs(20), "{what}");
                std::thread::sleep(Duration::from_millis(1));
            }
        }

        /// 처음에는 장치가 없고, 생겼다가, 도중에 고장 나고, 다시 생긴다. 게임은 아무것도 모른다
        #[test]
        fn devices_may_be_missing_break_and_come_back() {
            let heard = Arc::new(Mutex::new(vec![]));
            let tries = Arc::new(AtomicU32::new(0));
            // 고장 난 장치는 시험이 다 본 뒤에 돌아온다. 저절로 돌아오면 바쁜 컴퓨터에서 보기 전에 돌아온다
            let back = Arc::new(AtomicBool::new(false));
            let (h, t, b) = (heard.clone(), tries.clone(), back.clone());
            let open = move || match t.fetch_add(1, Relaxed) {
                0..=2 => None,
                3 => Some(Fake(h.clone(), 40)),
                _ => b.load(Relaxed).then(|| Fake(h.clone(), usize::MAX)),
            };
            let mut a = Audio::to(mixer(), Some(open), Duration::from_millis(5));
            a.tick(&[0], Some(0), [100; 3]);
            wait("고장", || a.health.lost.load(Relaxed) == 1);
            assert!(heard.lock().unwrap().len() == 40 * BLOCK && heard.lock().unwrap().iter().any(|x| *x != 0));
            for _ in 0..50 {
                a.tick(&[0], Some(0), [100; 3]);
            }
            wait("꺼짐", || !a.health.on.load(Relaxed));
            back.store(true, Relaxed);
            wait("돌아옴", || a.health.sent.load(Relaxed) > 60 * BLOCK as u64);
            // 돌아온 뒤에도 음악이 이어진다
            assert!(a.health.on.load(Relaxed) && heard.lock().unwrap()[41 * BLOCK..].iter().any(|x| *x != 0));
            let t = Instant::now();
            drop(a);
            assert!(t.elapsed() < Duration::from_secs(5));
        }

        /// 좌우를 받는 장치에는 번갈아, 아니면 한 줄로 준다. 센 표본의 수는 같다
        #[test]
        fn wide_devices_get_both_ears() {
            struct Ears(Fake);
            impl Sink for Ears {
                fn feed(&mut self, fill: &mut dyn FnMut(&mut [i16])) -> Option<bool> {
                    self.0.feed(fill)
                }
                fn wide(&self) -> bool {
                    true
                }
            }
            let heard = Arc::new(Mutex::new(vec![]));
            let h = heard.clone();
            let mut a = Audio::to(mixer(), Some(move || Some(Ears(Fake(h.clone(), usize::MAX)))), Duration::from_millis(5));
            a.tick_at(&[0], &[-100], None, [100; 3]);
            wait("소리", || heard.lock().unwrap().iter().any(|x| *x != 0) && a.health.sent.load(Relaxed) > 20 * BLOCK as u64 / 2);
            let health = a.health.clone();
            drop(a);
            let v = heard.lock().unwrap();
            assert!(health.wide.load(Relaxed) && v.iter().step_by(2).any(|x| *x != 0) && v.iter().skip(1).step_by(2).all(|x| *x == 0), "왼쪽 끝에서만 난다");
            assert_eq!(health.sent.load(Relaxed) * 2, v.len() as u64);
        }

        /// 장치가 끝내 없어도 아무 일이 없고, 소리가 쌓이지도 않는다
        #[test]
        fn games_run_without_any_device() {
            let mut a = Audio::to(mixer(), Some(|| None::<Fake>), Duration::from_millis(1));
            for _ in 0..200 {
                a.tick(&[0, 0], Some(0), [100, 50, 50]);
            }
            wait("소리의 시간", || lock(&a.mixer).busy() == 0);
            assert!(!a.health.on.load(Relaxed) && a.health.sent.load(Relaxed) == 0);
            // 소리가 없는 게임은 장치도 줄기도 만들지 않는다
            assert!(Audio::new(&[], &[]).thread.is_none());
        }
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
