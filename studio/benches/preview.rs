//! 480x270 화면을 창에 띄우는 방법들을 견준다: `cargo bench --bench preview` (5분쯤).
//! 몇 가지만, 또는 다른 시간(초)으로 재려면 `-- invoke shared 60`. 건너뛴 때까지 보려면 환경 변수 MORU_SEE 를 준다.
//!
//! 방법마다 새 프로세스를 띄워, 같은 게임(benches/stage)을 같은 엔진으로 돌리며 진짜 창에서 잰다.
//!  - 어느 틱이 언제 바탕 화면에 나왔는가: 게임이 틱을 이진수로 그리고, Windows 가 창들을 합칠 때마다 그 점들을 읽는다
//!  - 키를 누른 때부터 바탕 화면이 바뀔 때까지. 모니터 자체의 지연은 들어 있지 않다
//!  - Studio 쪽과 딸린 WebView2 프로세스들이 쓴 CPU 와 메모리. 화면을 읽는 쪽은 다른 프로세스라 섞이지 않는다
//!
//! 한 방법을 21초 잰다: 화면 갱신(59.95번)과 게임의 박자(60번)는 조금 달라서, 장이 갱신의 어디쯤에 닿는지가 21초에 한 바퀴 돈다.
//! 재는 동안 작은 창이 맨 위에 뜬다. 가려지면 브라우저가 그리기를 늦추므로 그 결과는 쓸 수 없다.
//! 결과는 docs/STUDIO_ARCHITECTURE.md 에 옮긴다. 시간은 컴퓨터마다 다르므로 CI 에서는 돌지 않는다.

#[cfg(not(windows))]
fn main() {
    println!("Windows 에서만 잰다");
}

#[cfg(windows)]
fn main() {
    bench::main()
}

#[cfg(windows)]
mod bench {
    use moru::session::{Session, Setup};
    use moru::vm::Input;
    use serde_json::{json, Value};
    use std::borrow::Cow;
    use std::io::{BufRead, BufReader};
    use std::process::{Command, Stdio};
    use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::*};
    use std::sync::mpsc::{channel, Receiver, Sender};
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};
    use studio::player::Pace;
    use studio::preview::{Preview, HEAD};
    use tauri::ipc::{Channel, InvokeResponseBody, Response};
    use tauri::webview::PlatformWebview;
    use tauri::{http, State, WebviewUrl, WebviewWindow, WebviewWindowBuilder};
    use webview2_com::Microsoft::Web::WebView2::Win32::*;
    use windows::core::{Interface, HSTRING};
    use windows::Win32::Foundation::{CloseHandle, FILETIME, HMODULE, HWND, LPARAM, POINT, WPARAM};
    use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_HARDWARE;
    use windows::Win32::Graphics::Direct3D11::*;
    use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC};
    use windows::Win32::Graphics::Dxgi::{IDXGIDevice, IDXGIOutput1, IDXGIOutputDuplication, DXGI_OUTDUPL_FRAME_INFO};
    use windows::Win32::Graphics::Gdi::ClientToScreen;
    use windows::Win32::System::Diagnostics::ToolHelp::*;
    use windows::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};
    use windows::Win32::System::ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX};
    use windows::Win32::System::Threading::{GetProcessTimes, OpenProcess, PROCESS_QUERY_INFORMATION, PROCESS_VM_READ};
    use windows::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, PostMessageW, SM_CXSCREEN, SM_CYSCREEN, WM_KEYDOWN, WM_KEYUP};

    /// 이름과, 표에 적을 말
    const WAYS: [(&str, &str); 11] = [
        ("none", "(게임만 돌고 화면은 받지 않음)"),
        ("invoke", "**A. 날 점을 Tauri 명령의 답으로 (Studio)**"),
        ("invoke-free", "A. 〃, 화면 갱신에 맞추지 않음"),
        ("invoke-plain", "A. 〃, 보통 캔버스"),
        ("fetch", "A. 날 점을 따로 둔 프로토콜로"),
        ("channel", "A. 날 점을 Tauri 채널로 밀기"),
        ("shared", "A. WebView2 와 메모리를 함께 쓰기"),
        ("bmp", "B. BMP 그림"),
        ("png", "B. PNG 그림"),
        ("window", "C. 따로 뜨는 게임 창 (`moru run` 그대로)"),
        ("paced", "C. 따로 뜨는 게임 창 (박자를 먼저 맞춤)"),
    ];
    const W: usize = 480;
    const H: usize = 270;
    const SCALE: usize = 2;
    /// 재기 전에 자리를 잡을 때까지. 박자를 맞추는 데 길면 3초가 걸린다
    const WARM: Duration = Duration::from_secs(4);

    /// 프로세스가 달라도 같은 시계 (밀리초)
    fn now() -> f64 {
        let (mut clock, mut rate) = (0, 0);
        let _ = unsafe { (QueryPerformanceCounter(&mut clock), QueryPerformanceFrequency(&mut rate)) };
        clock as f64 / rate as f64 * 1e3
    }

    /// 창을 띄울 자리: 첫 모니터의 오른쪽 아래. 하던 일을 덜 가린다
    fn corner() -> (i32, i32) {
        unsafe { (GetSystemMetrics(SM_CXSCREEN) - (W * SCALE) as i32 - 40, GetSystemMetrics(SM_CYSCREEN) - (H * SCALE) as i32 - 100) }
    }

    // ---- 재는 쪽

    /// 바탕 화면에서 게임이 그린 표식을 읽는 눈: 네모 하나, 틱의 이진수 열 칸, 맨 아래에 다시 열 칸
    struct Eye {
        context: ID3D11DeviceContext,
        desk: IDXGIOutputDuplication,
        strip: ID3D11Texture2D,
        at: (u32, u32),
        /// 게임의 점 하나의 크기
        dot: u32,
    }

    /// 바탕 화면이 새로 합쳐진 때, 위와 아래의 틱(아래 열 자리), 네모가 하얀가, 바로 앞에 눈이 못 본 화면이 있는가
    type Sight = (f64, u32, u32, bool, bool);

    impl Eye {
        unsafe fn open(at: (u32, u32), dot: u32) -> Eye {
            let (mut device, mut context) = (None, None);
            D3D11CreateDevice(None, D3D_DRIVER_TYPE_HARDWARE, HMODULE::default(), D3D11_CREATE_DEVICE_FLAG(0), None, D3D11_SDK_VERSION, Some(&mut device), None, Some(&mut context)).unwrap();
            let device: ID3D11Device = device.unwrap();
            // 창은 첫 모니터에 뜬다
            let screen: IDXGIOutput1 = device.cast::<IDXGIDevice>().unwrap().GetAdapter().unwrap().EnumOutputs(0).unwrap().cast().unwrap();
            let desk = screen.DuplicateOutput(&device).unwrap();
            let sample = DXGI_SAMPLE_DESC { Count: 1, Quality: 0 };
            let (read, kind) = (D3D11_CPU_ACCESS_READ.0 as u32, DXGI_FORMAT_B8G8R8A8_UNORM);
            let shape = D3D11_TEXTURE2D_DESC {
                Width: 96 * dot,
                Height: 2,
                MipLevels: 1,
                ArraySize: 1,
                Format: kind,
                SampleDesc: sample,
                Usage: D3D11_USAGE_STAGING,
                CPUAccessFlags: read,
                ..Default::default()
            };
            let mut strip = None;
            device.CreateTexture2D(&shape, None, Some(&mut strip)).unwrap();
            Eye { context: context.unwrap(), desk, strip: strip.unwrap(), at, dot }
        }

        /// 다음에 합쳐진 화면
        unsafe fn look(&self) -> Option<Sight> {
            let (mut info, mut frame) = (DXGI_OUTDUPL_FRAME_INFO::default(), None);
            self.desk.AcquireNextFrame(100, &mut info, &mut frame).ok()?;
            let at = info.LastPresentTime;
            if at == 0 {
                // 마우스만 움직였고 화면은 그대로다
                let _ = self.desk.ReleaseFrame();
                return None;
            }
            let from: ID3D11Texture2D = frame.unwrap().cast().unwrap();
            let (left, right) = (self.at.0, self.at.0 + 96 * self.dot);
            for (row, y) in [8, H as u32 - 8].into_iter().enumerate() {
                let top = self.at.1 + y * self.dot;
                self.context.CopySubresourceRegion(&self.strip, 0, 0, row as u32, 0, &from, 0, Some(&D3D11_BOX { left, top, front: 0, right, bottom: top + 1, back: 1 }));
            }
            let mut m = D3D11_MAPPED_SUBRESOURCE::default();
            self.context.Map(&self.strip, 0, D3D11_MAP_READ, 0, Some(&mut m)).unwrap();
            let on = |x: u32, row: u32| *(m.pData as *const u8).add((x * self.dot * 4 + row * m.RowPitch) as usize) > 127;
            let tick = |row| (0..10).fold(0, |n, b| n | (on(20 + b * 8, row) as u32) << b);
            let (up, low, white) = (tick(0), tick(1), on(8, 0));
            self.context.Unmap(&self.strip, 0);
            let _ = self.desk.ReleaseFrame();
            let mut rate = 0;
            let _ = QueryPerformanceFrequency(&mut rate);
            Some((at as f64 / rate as f64 * 1e3, up, low, white, info.AccumulatedFrames > 1))
        }
    }

    /// 정렬해서 그 자리의 값
    fn at(v: &mut [f64], p: f64) -> String {
        v.sort_by(f64::total_cmp);
        v.get(((v.len() as f64 * p) as usize).min(v.len().max(1) - 1)).map_or("—".into(), |v| format!("{v:.1}"))
    }

    /// 한 방법을 새 프로세스로 돌리며 바탕 화면을 지켜본다
    fn measure(way: &str, name: &str, seconds: u64) {
        let mut child = Command::new(std::env::current_exe().unwrap()).env("MORU_WAY", way).env("MORU_SECONDS", seconds.to_string()).stdout(Stdio::piped()).spawn().unwrap();
        let mut said = BufReader::new(child.stdout.take().unwrap()).lines().map(|l| serde_json::from_str::<Value>(&l.unwrap()).unwrap());
        let ready = said.next().unwrap_or_else(|| panic!("{way}: 창이 뜨지 않음"));
        let num = |v: &Value| v.as_f64().unwrap();
        let spot = (num(&ready["at"][0]) as u32, num(&ready["at"][1]) as u32);
        let dot = num(&ready["dot"]) as u32;
        let over = Arc::new(AtomicBool::new(false));
        let done = over.clone();
        let eye = std::thread::spawn(move || {
            let eye = unsafe { Eye::open(spot, dot) };
            let mut seen = vec![];
            while !done.load(Relaxed) {
                seen.extend(unsafe { eye.look() });
            }
            seen
        });
        let log = said.next().unwrap_or_else(|| panic!("{way}: 결과를 내지 못함"));
        over.store(true, Relaxed);
        let seen: Vec<Sight> = eye.join().unwrap();
        assert!(child.wait().unwrap().success(), "{way}");

        let (a, b) = (num(&log["from"]), num(&log["to"]));
        let within = |t: f64| t >= a && t < b;
        let secs = (b - a) / 1e3;
        let made: Vec<f64> = log["made"].as_array().unwrap().iter().map(num).collect();
        // 그때까지 만든 틱 가운데 아래 열 자리가 같은 마지막 것
        let tick = |t: f64, low: u32| {
            let n = made.partition_point(|m| *m <= t) as u32;
            n.checked_sub(n.wrapping_sub(low) & 1023).filter(|n| *n > 0)
        };
        let seen: Vec<Sight> = seen.into_iter().filter(|s| within(s.0)).collect();
        let torn = seen.iter().filter(|s| s.1 != s.2).count();
        // 틱마다 처음 나온 때. 눈이 못 본 화면이 끼면 그 앞뒤는 견주지 않는다
        let mut first: Vec<(f64, u32, bool)> = vec![];
        let mut blind = false;
        for s in &seen {
            blind |= s.4;
            let Some(n) = tick(s.0, s.1) else { continue };
            if first.last().is_none_or(|f| f.1 != n) {
                first.push((s.0, n, std::mem::take(&mut blind)));
            }
        }
        let sure = || first.windows(2).filter(|w| !w[1].2);
        let missed = first.iter().filter(|f| f.2).count();
        let mut late: Vec<f64> = first.iter().filter(|f| !f.2).map(|s| s.0 - made[s.1 as usize - 1]).collect();
        let skipped: u32 = sure().map(|w| w[1].1.saturating_sub(w[0].1 + 1)).sum();
        let mut gaps: Vec<f64> = sure().map(|w| w[1].0 - w[0].0).collect();
        let held = gaps.iter().filter(|g| **g > 25.0).count();
        let mut handed: Vec<f64> = log["drawn"].as_array().unwrap().iter().filter(|d| within(num(&d[1]))).map(|d| num(&d[1]) - made[num(&d[0]) as usize - 1]).collect();
        let keys: Vec<(f64, bool)> = log["keys"].as_array().unwrap().iter().map(|k| (num(&k[0]), k[1] == true)).filter(|k| within(k.0)).collect();
        let mut felt: Vec<f64> = keys.iter().filter_map(|k| Some(seen.iter().find(|s| s.0 > k.0 && s.3 == k.1)?.0 - k.0)).filter(|t| *t < 90.0).collect();
        let lost = keys.len() - felt.len();
        let use_of = |i: usize| (num(&log["usage"][1][i]) - num(&log["usage"][0][i])) / (b - a) * 100.0;
        let mb = |i: usize| num(&log["usage"][1][i]) / 1048576.0;
        println!(
            "| {name} | {:.1} | {:.1} | {skipped} / {held} / {torn} | {} | {} / {} | {} / {} | {} / {}{} | {:.0} + {:.0} | {:.0} + {:.0} |",
            made.iter().filter(|m| within(**m)).count() as f64 / secs,
            (first.len() + missed) as f64 / secs,
            at(&mut gaps, 1.0),
            at(&mut handed, 0.5),
            at(&mut handed, 0.99),
            at(&mut late, 0.5),
            at(&mut late, 0.99),
            at(&mut felt, 0.5),
            at(&mut felt, 0.95),
            if lost > 0 { format!(" ({}번 가운데 {lost}번 못 봄)", keys.len()) } else { String::new() },
            use_of(0),
            use_of(1),
            mb(2),
            mb(3),
        );
        if std::env::var("MORU_SEE").is_ok() {
            let when = sure().filter(|w| w[1].1 > w[0].1 + 1).map(|w| (w[0].0 - a) / 1e3).collect::<Vec<_>>();
            // 2초마다의 가운데 지연: 갱신의 어디쯤에 닿느냐에 따라 달라지는 모양
            let wave: Vec<String> = (0..seconds / 2).map(|k| at(&mut first.iter().filter(|s| ((s.0 - a) / 2e3) as u64 == k).map(|s| s.0 - made[s.1 as usize - 1]).collect::<Vec<_>>(), 0.5)).collect();
            eprintln!("  눈이 못 본 화면 {missed}, 건너뛴 때(초) {when:.1?}, 지연의 물결 {wave:?}");
        }
    }

    // ---- 재어지는 쪽

    /// 이 프로세스와 그 자손들: 이쪽 CPU 밀리초, 자손들 CPU 밀리초, 이쪽 메모리 바이트, 자손들 메모리 바이트
    fn usage() -> [f64; 4] {
        let mut all: Vec<(u32, u32)> = vec![];
        unsafe {
            let shot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0).unwrap();
            let mut e = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
            let mut more = Process32FirstW(shot, &mut e).is_ok();
            while more {
                all.push((e.th32ProcessID, e.th32ParentProcessID));
                more = Process32NextW(shot, &mut e).is_ok();
            }
            let _ = CloseHandle(shot);
        }
        let mut ours = vec![std::process::id()];
        let mut i = 0;
        while i < ours.len() {
            ours.extend(all.iter().filter(|p| p.1 == ours[i] && !ours.contains(&p.0)).map(|p| p.0).collect::<Vec<_>>());
            i += 1;
        }
        let mut sum = [0.0; 4];
        for (i, pid) in ours.into_iter().enumerate() {
            let k = (i > 0) as usize;
            unsafe {
                let Ok(h) = OpenProcess(PROCESS_QUERY_INFORMATION | PROCESS_VM_READ, false, pid) else { continue };
                let [mut a, mut b, mut kernel, mut user] = [FILETIME::default(); 4];
                let _ = GetProcessTimes(h, &mut a, &mut b, &mut kernel, &mut user);
                let mut m = PROCESS_MEMORY_COUNTERS_EX::default();
                let _ = K32GetProcessMemoryInfo(h, &mut m as *mut _ as *mut PROCESS_MEMORY_COUNTERS, size_of_val(&m) as u32);
                let _ = CloseHandle(h);
                let ms = |t: FILETIME| ((t.dwHighDateTime as u64) << 32 | t.dwLowDateTime as u64) as f64 / 1e4;
                sum[k] += ms(kernel) + ms(user);
                sum[k + 2] += m.PrivateUsage as f64;
            }
        }
        sum
    }

    struct Rig {
        preview: Preview,
        down: AtomicBool,
        over: AtomicBool,
        /// 틱마다 화면을 다 만든 때
        made: Mutex<Vec<f64>>,
        /// 키를 누르거나 뗀 때와, 그것으로 네모가 하얘지는가
        keys: Mutex<Vec<(f64, bool)>>,
        /// 채널로 밀 곳
        channel: Mutex<Option<Channel<InvokeResponseBody>>>,
        /// 함께 쓰는 메모리의 주소
        shared: Mutex<Option<usize>>,
        said: Mutex<Sender<Value>>,
    }

    fn rig() -> (Arc<Rig>, Receiver<Value>) {
        let (to, said) = channel();
        let r = Rig {
            preview: Preview::default(),
            down: false.into(),
            over: false.into(),
            made: Default::default(),
            keys: Default::default(),
            channel: Default::default(),
            shared: Default::default(),
            said: Mutex::new(to),
        };
        (Arc::new(r), said)
    }

    impl Rig {
        /// 잰 것을 재는 쪽에 넘긴다
        fn report(&self, from: f64, to: f64, usage: [[f64; 4]; 2], drawn: Vec<(f64, f64)>) {
            self.over.store(true, Relaxed);
            println!("{}", json!({ "from": from, "to": to, "usage": usage, "made": *self.made.lock().unwrap(), "keys": *self.keys.lock().unwrap(), "drawn": drawn }));
        }
    }

    fn stage() -> Session {
        Session::open(concat!(env!("CARGO_MANIFEST_DIR"), "/benches/stage").as_ref(), Setup::default()).unwrap_or_else(|e| panic!("{e}"))
    }

    fn step(s: &mut Session, down: bool) -> moru::render::Canvas {
        s.step(&[Input { keys: (down as u16) << 4, mx: 0, my: 0 }], None, &mut |_, _| {});
        s.frames(&[s.tick()]).remove(0)
    }

    /// 엔진: Studio 의 player 와 같은 박자와 순서
    fn engine(rig: &Rig, sync: bool) {
        let mut s = stage();
        let mut pace = Pace::new(60);
        while !rig.over.load(Relaxed) {
            pace.wait();
            let cv = step(&mut s, rig.down.load(Relaxed));
            rig.made.lock().unwrap().push(now());
            if let (Some(waited), true) = (rig.preview.show(s.tick(), W as u32, H as u32, &cv.px), sync) {
                pace.lean(waited);
            }
            let before = s.tick() - 1;
            if let Some(ch) = rig.channel.lock().unwrap().clone() {
                rig.preview.ask(before, Box::new(move |b| ch.send(InvokeResponseBody::Raw(b)).unwrap()));
            }
            if let Some(at) = *rig.shared.lock().unwrap() {
                rig.preview.ask(before, Box::new(move |b| unsafe { share(at as *mut u8, &b) }));
            }
        }
    }

    /// 세 자리를 돌려 쓰고, 다 적은 뒤에 번호를 올린다
    unsafe fn share(at: *mut u8, b: &[u8]) {
        let n = u32::from_le_bytes(b[..4].try_into().unwrap());
        std::ptr::copy_nonoverlapping(b[HEAD..].as_ptr(), at.add(64 + (n as usize % 3) * (W * H * 4)), W * H * 4);
        AtomicU32::from_ptr(at as *mut u32).store(n, Release);
    }

    /// 0.09~0.14초마다 키를 누르거나 뗀다
    fn hand(rig: Arc<Rig>, press: impl Fn(bool) + Send + 'static) {
        std::thread::spawn(move || {
            let (mut n, mut down) = (7u32, false);
            while !rig.over.load(Relaxed) {
                n = n.wrapping_mul(1664525).wrapping_add(1013904223);
                std::thread::sleep(Duration::from_micros(90_000 + (n >> 8) as u64 % 50_000));
                down = !down;
                rig.keys.lock().unwrap().push((now(), down));
                press(down);
            }
        });
    }

    fn bmp(raw: &[u8]) -> Vec<u8> {
        let size = (W * H * 4) as u32;
        let mut v = b"BM".to_vec();
        for x in [54 + size, 0, 54, 40, W as u32, (H as i32).wrapping_neg() as u32, 32 << 16 | 1, 0, size, 2835, 2835, 0, 0] {
            v.extend(x.to_le_bytes());
        }
        raw.as_chunks::<4>().0.iter().for_each(|p| v.extend([p[2], p[1], p[0], 255]));
        v
    }
    fn png(raw: &[u8]) -> Vec<u8> {
        moru::picture::write(&moru::snap::Img { w: W, h: H, px: raw.as_chunks::<4>().0.iter().map(|p| [p[0], p[1], p[2], 255]).collect() })
    }

    fn answer(rig: &Arc<Rig>, q: http::Request<Vec<u8>>, to: tauri::UriSchemeResponder) {
        let reply = |to: tauri::UriSchemeResponder, kind: &str, number: u32, body: Cow<'static, [u8]>| {
            to.respond(http::Response::builder().header("content-type", kind).header("cache-control", "no-store").header("x-number", number).body(body).unwrap())
        };
        let after = q.uri().query().and_then(|s| s.strip_prefix("after=")?.parse().ok()).unwrap_or(0);
        match q.uri().path() {
            "/clock" => reply(to, "text/plain", 0, now().to_string().into_bytes().into()),
            "/ready" | "/done" => {
                rig.said.lock().unwrap().send(serde_json::from_slice(q.body()).unwrap()).unwrap();
                reply(to, "text/plain", 0, b"ok"[..].into())
            }
            "/raw" => rig.preview.ask(after, Box::new(move |b| reply(to, "application/octet-stream", 0, b.into()))),
            path @ ("/bmp" | "/png") => {
                let png_too = path == "/png";
                rig.preview.ask(
                    after,
                    Box::new(move |b| {
                        let n = u32::from_le_bytes(b[..4].try_into().unwrap());
                        let (kind, body) = if png_too { ("image/png", png(&b[HEAD..])) } else { ("image/bmp", bmp(&b[HEAD..])) };
                        reply(to, kind, n, body.into())
                    }),
                )
            }
            _ => reply(to, "text/html; charset=utf-8", 0, include_bytes!("preview.html")[..].into()),
        }
    }

    #[tauri::command]
    fn press(rig: State<Arc<Rig>>, down: bool) {
        rig.down.store(down, Relaxed);
    }
    #[tauri::command]
    async fn frame(rig: State<'_, Arc<Rig>>, after: u32) -> Result<Response, ()> {
        let (to, mut got) = tauri::async_runtime::channel(1);
        rig.preview.ask(after, Box::new(move |b| drop(to.try_send(b))));
        Ok(Response::new(got.recv().await.ok_or(())?))
    }
    #[tauri::command]
    fn listen(rig: State<Arc<Rig>>, ch: Channel<InvokeResponseBody>) {
        *rig.channel.lock().unwrap() = Some(ch);
    }
    #[tauri::command]
    fn share_memory(win: WebviewWindow, rig: State<Arc<Rig>>) {
        let rig = rig.inner().clone();
        win.with_webview(move |w| unsafe {
            let env: ICoreWebView2Environment12 = w.environment().cast().unwrap();
            let core: ICoreWebView2_17 = w.controller().CoreWebView2().unwrap().cast().unwrap();
            let shared = env.CreateSharedBuffer(64 + 3 * (W * H * 4) as u64).unwrap();
            let mut at = std::ptr::null_mut();
            shared.Buffer(&mut at).unwrap();
            core.PostSharedBufferToScript(&shared, COREWEBVIEW2_SHARED_BUFFER_ACCESS_READ_WRITE, &HSTRING::from("null")).unwrap();
            *rig.shared.lock().unwrap() = Some(at as usize);
            // 재는 동안 살아 있어야 한다. 프로세스가 끝날 때 함께 사라진다
            std::mem::forget(shared);
        })
        .unwrap();
    }

    fn web(way: String, seconds: u64) {
        let (rig, said) = rig();
        let r = rig.clone();
        let data = std::env::temp_dir().join(format!("moru-bench-{}", std::process::id()));
        let folder = data.clone();
        // Studio 의 화면에 허락한 것과 따로, 재는 창에만 제 명령을 허락한다
        let mut context = tauri::generate_context!();
        for command in ["press", "frame", "listen", "share_memory"] {
            context.runtime_authority_mut().__allow_command(command.into(), Default::default());
        }
        let app = tauri::Builder::default()
            .register_asynchronous_uri_scheme_protocol("bench", move |_, q, to| answer(&r, q, to))
            .manage(rig.clone())
            .invoke_handler(tauri::generate_handler![press, frame, listen, share_memory])
            .setup(move |app| {
                let url = WebviewUrl::CustomProtocol(format!("bench://localhost/?way={way}").parse()?);
                let win = WebviewWindowBuilder::new(app, "bench", url)
                    .title("미리보기 재기")
                    .inner_size((W * SCALE) as f64, (H * SCALE) as f64)
                    .position(corner().0 as f64, corner().1 as f64)
                    .resizable(false)
                    .always_on_top(true)
                    .focused(false)
                    .data_directory(folder)
                    .build()?;
                let app = app.handle().clone();
                std::thread::spawn(move || {
                    said.recv().unwrap();
                    let mut origin = POINT::default();
                    let _ = unsafe { ClientToScreen(win.hwnd().unwrap(), &mut origin) };
                    let r = rig.clone();
                    let sync = !way.ends_with("-free");
                    std::thread::spawn(move || engine(&r, sync));
                    // 쓰던 창의 초점을 뺏지 않으려고, 키를 창 메시지가 아니라 브라우저의 입력 길에 넣는다
                    let w = win.clone();
                    let devtools = move |method: &'static str, with: Value| {
                        let call = move |w: PlatformWebview| unsafe {
                            let core = w.controller().CoreWebView2().unwrap();
                            core.CallDevToolsProtocolMethod(&HSTRING::from(method), &HSTRING::from(with.to_string()), None).unwrap();
                        };
                        let _ = w.with_webview(call);
                    };
                    devtools("Emulation.setFocusEmulationEnabled", json!({ "enabled": true }));
                    let press = move |down| devtools("Input.dispatchKeyEvent", json!({ "type": if down { "rawKeyDown" } else { "keyUp" }, "code": "KeyZ", "key": "z", "windowsVirtualKeyCode": 90 }));
                    hand(rig.clone(), press);
                    println!("{}", json!({ "at": [origin.x, origin.y], "dot": SCALE as f64 * win.scale_factor().unwrap() }));
                    std::thread::sleep(WARM);
                    let (from, before) = (now(), usage());
                    std::thread::sleep(Duration::from_secs(seconds));
                    let (to, after) = (now(), usage());
                    win.eval("finish()").unwrap();
                    let v = said.recv_timeout(Duration::from_secs(20)).expect("웹 화면이 답하지 않음");
                    let off = v["off"].as_f64().unwrap();
                    rig.report(from, to, [before, after], v["got"].as_array().unwrap().iter().map(|g| (g[0].as_f64().unwrap(), g[1].as_f64().unwrap() + off)).collect());
                    app.exit(0);
                });
                Ok(())
            })
            .build(context)
            .unwrap();
        app.run_return(|_, _| {});
        let _ = std::fs::remove_dir_all(data);
    }

    /// 창을 따로 띄운다. `moru run` 은 박자를 minifb 에 맡기는데, 그러면 만든 장을 쥔 채로 자고 나서 그린다.
    /// `paced` 는 먼저 자고, 그때의 입력으로 만들어 바로 그린다
    fn window(paced: bool, seconds: u64) {
        let (rig, _said) = rig();
        let mut win = minifb::Window::new("미리보기 재기", W * SCALE, H * SCALE, minifb::WindowOptions { topmost: true, ..Default::default() }).unwrap();
        win.set_position(corner().0 as isize, corner().1 as isize);
        win.set_target_fps(if paced { 0 } else { 60 });
        let top = HWND(win.get_window_handle());
        let mut origin = POINT::default();
        let _ = unsafe { ClientToScreen(top, &mut origin) };
        let to = top.0 as isize;
        hand(rig.clone(), move |down| {
            // Z 의 자리는 0x2c. 떼는 것은 위의 두 비트가 선다
            let (msg, l) = if down { (WM_KEYDOWN, 0x002c_0001) } else { (WM_KEYUP, 0xc02c_0001u32 as i32 as isize) };
            let _ = unsafe { PostMessageW(Some(HWND(to as *mut _)), msg, WPARAM(0x5a), LPARAM(l)) };
        });
        println!("{}", json!({ "at": [origin.x, origin.y], "dot": SCALE }));
        let mut s = stage();
        let mut big = vec![0u32; W * H * SCALE * SCALE];
        let start = now() + WARM.as_secs_f64() * 1e3;
        let (mut from, mut before) = (0.0, None);
        let mut due = Instant::now();
        loop {
            if paced {
                due += Duration::from_secs(1) / 60;
                std::thread::sleep(due.saturating_duration_since(Instant::now()));
                win.update();
            }
            match before {
                None if now() >= start => (from, before) = (now(), Some(usage())),
                Some(before) if now() >= from + seconds as f64 * 1e3 => return rig.report(from, now(), [before, usage()], vec![]),
                _ => {}
            }
            let cv = step(&mut s, win.is_key_down(minifb::Key::Z));
            rig.made.lock().unwrap().push(now());
            for (y, line) in big.as_chunks_mut::<{ W * SCALE }>().0.iter_mut().enumerate() {
                line.iter_mut().enumerate().for_each(|(x, p)| *p = cv.px[y / SCALE * W + x / SCALE]);
            }
            win.update_with_buffer(&big, W * SCALE, H * SCALE).unwrap();
        }
    }

    pub fn main() {
        if let Ok(way) = std::env::var("MORU_WAY") {
            let seconds = std::env::var("MORU_SECONDS").unwrap().parse().unwrap();
            return if ["window", "paced"].contains(&&way[..]) { window(way == "paced", seconds) } else { web(way, seconds) };
        }
        let words: Vec<String> = std::env::args().skip(1).filter(|a| !a.starts_with('-')).collect();
        let seconds = words.iter().find_map(|w| w.parse().ok()).unwrap_or(21);
        let chosen: Vec<&String> = words.iter().filter(|w| w.parse::<u64>().is_err()).collect();
        if let Some(odd) = chosen.iter().find(|c| WAYS.iter().all(|w| w.0 != **c)) {
            panic!("{odd}: 없는 방법. {:?}", WAYS.map(|w| w.0));
        }
        println!("| 방법 | 엔진 장/초 | 바탕 화면에 나온 장/초 | 건너뜀 / 멈칫 / 찢어짐 | 가장 긴 틈 ms | 만든 뒤 웹 화면이 그리기까지 ms (가운데 / p99) | 만든 뒤 바탕 화면까지 ms (〃) | 키에서 바탕 화면까지 ms (가운데 / p95) | CPU % (Studio + WebView2, 코어 하나가 100) | 메모리 MB (〃) |");
        println!("|---|--:|--:|--:|--:|--:|--:|--:|--:|--:|");
        for (way, name) in WAYS.iter().filter(|w| chosen.is_empty() || chosen.iter().any(|c| *c == w.0)) {
            measure(way, name, seconds);
        }
    }
}
