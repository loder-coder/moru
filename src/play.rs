//! 창에서 플레이: 고정 틱, 키보드/마우스, 소리.

use crate::code::Code;
use crate::render::Canvas;
use crate::sim::Trace;
use crate::vm::{Input, Vm};
use minifb::{Key, MouseButton, MouseMode, Window, WindowOptions};

const MAP: &[(Key, u8)] = &[
    (Key::Left, 0),
    (Key::Right, 1),
    (Key::Up, 2),
    (Key::Down, 3),
    (Key::Z, 4),
    (Key::Space, 4),
    (Key::X, 5),
    (Key::Enter, 6),
    (Key::LeftShift, 7),
    (Key::RightShift, 7),
];

/// 기록이 있으면 그대로 재생하고, 끝나면 사람이 이어서 한다.
pub fn play(c: &Code, badge: &str, trace: Option<Trace>) -> Result<(), String> {
    let s = c.scale as usize;
    let (w, h) = (c.w as usize, c.h as usize);
    let title = format!("{}{badge}", c.title);
    let mut win = Window::new(&title, w * s, h * s, WindowOptions::default()).map_err(|e| e.to_string())?;
    win.set_target_fps(c.fps as usize);
    let seed = match &trace {
        Some(t) => t.seed,
        None => std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(1, |d| d.as_nanos() as i64),
    };
    let mut script = trace.map(|t| t.inputs().collect::<Vec<_>>().into_iter());
    let mut vm = Vm::new(c, seed, false);
    let fail = |v: crate::vm::Violation| format!("{} ({})", v.what, v.unit);
    vm.begin().map_err(fail)?;
    let mut canvas = Canvas::new(c.w, c.h);
    let mut big = vec![0u32; w * s * h * s];
    let mut sound = audio::Audio::new(&c.sounds);
    while win.is_open() && !win.is_key_down(Key::Escape) {
        let mut i = Input::default();
        for (k, b) in MAP {
            if win.is_key_down(*k) {
                i.keys |= 1 << b;
            }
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

#[cfg(windows)]
mod audio {
    //! winmm: 목소리마다 장치를 하나씩 열면 윈도우가 섞어 준다.
    use crate::ir::SoundD;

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

    const RATE: i64 = 22050;
    const SIZE: u32 = std::mem::size_of::<Header>() as u32;

    pub struct Audio {
        voices: Vec<(isize, Box<Header>)>,
        waves: Vec<Vec<i16>>,
        next: usize,
    }

    fn synth(s: &SoundD) -> Vec<i16> {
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
                    seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                    hiss = (seed >> 16) as f64 / 32768.0 - 1.0;
                }
                let square = if phase < 0.5 { 1.0 } else { -1.0 };
                let k = s.noise as f64 / 100.0;
                let v = square * (1.0 - k) + hiss * k;
                (v * (1.0 - t) * s.volume as f64 / 100.0 * 9000.0) as i16
            })
            .collect()
    }

    impl Audio {
        pub fn new(sounds: &[SoundD]) -> Audio {
            let mut voices = vec![];
            if !sounds.is_empty() {
                let f = Format { tag: 1, channels: 1, rate: RATE as u32, bytes: RATE as u32 * 2, align: 2, bits: 16, extra: 0 };
                for _ in 0..6 {
                    let mut h = 0;
                    // 소리 장치가 없으면 조용히 진행한다
                    if unsafe { waveOutOpen(&mut h, u32::MAX, &f, 0, 0, 0) } == 0 {
                        let hdr = Header { data: std::ptr::null(), len: 0, recorded: 0, user: 0, flags: 0, loops: 0, next: std::ptr::null_mut(), reserved: 0 };
                        voices.push((h, Box::new(hdr)));
                    }
                }
            }
            Audio { voices, waves: sounds.iter().map(synth).collect(), next: 0 }
        }

        pub fn play(&mut self, i: usize) {
            if self.voices.is_empty() {
                return;
            }
            self.next = (self.next + 1) % self.voices.len();
            let w = &self.waves[i];
            let (h, hdr) = &mut self.voices[self.next];
            // hdr는 Box라서 주소가 고정이고, waves는 Audio가 사는 동안 바뀌지 않는다
            unsafe {
                waveOutReset(*h);
                if hdr.flags != 0 {
                    waveOutUnprepareHeader(*h, &mut **hdr, SIZE);
                }
                hdr.data = w.as_ptr();
                hdr.len = w.len() as u32 * 2;
                hdr.flags = 0;
                waveOutPrepareHeader(*h, &mut **hdr, SIZE);
                waveOutWrite(*h, &mut **hdr, SIZE);
            }
        }
    }

    impl Drop for Audio {
        fn drop(&mut self) {
            for (h, hdr) in &mut self.voices {
                unsafe {
                    waveOutReset(*h);
                    if hdr.flags != 0 {
                        waveOutUnprepareHeader(*h, &mut **hdr, SIZE);
                    }
                    waveOutClose(*h);
                }
            }
        }
    }
}

#[cfg(not(windows))]
mod audio {
    use crate::ir::SoundD;
    pub struct Audio;
    impl Audio {
        pub fn new(_: &[SoundD]) -> Audio {
            Audio
        }
        pub fn play(&mut self, _: usize) {}
    }
}
