//! 켜 둔 게임(Session)의 속도와 메모리를 잰다: `cargo bench --bench session` (1분 안쪽).
//! 한 부분만 재려면 `-- ticks`, `-- rewind`, `-- calls`.
//!
//! 통계 라이브러리 없이 시계와, 할당한 바이트를 세는 할당기만 쓴다. 결과는 마크다운 표로 나오고 docs/SESSION_PERFORMANCE.md 에 옮긴다.
//! 시간은 컴퓨터마다 다르므로 CI 에서는 돌지 않는다. 메모리와 되감기의 성질은 src/session.rs 의 시험이 지킨다.

use moru::session::{Session, Setup};
use moru::vm::Input;
use moru::watch::{self, Qa};
use std::alloc::{GlobalAlloc, Layout, System};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::time::Instant;

struct Count;
static LIVE: AtomicUsize = AtomicUsize::new(0);
static PEAK: AtomicUsize = AtomicUsize::new(0);
unsafe impl GlobalAlloc for Count {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        PEAK.fetch_max(LIVE.fetch_add(l.size(), Relaxed) + l.size(), Relaxed);
        System.alloc(l)
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        LIVE.fetch_sub(l.size(), Relaxed);
        System.dealloc(p, l)
    }
}
#[global_allocator]
static A: Count = Count;

/// 개체가 많은 게임. 서로 부딪히는지 모두 견주므로 개체 수의 제곱으로 느려진다
fn crowd(n: usize) -> String {
    format!(
        "game \"무리\" {{ screen 320 240 fps 60 }}
state {{ born: bool = false  hits: int[0 to 1000000] = 0 }}
pool ones[{n}] {{ x: int[0 to 319]  y: int[0 to 239]  dx: int[-1 to 1] }}
system birth when not born writes born, ones, random {{
  born = true
  for i in 1 to {n} {{ spawn ones {{ x: rand(0 to 319), y: rand(0 to 239), dx: rand(-1 to 1) }} else {{ }} }}
}}
system drift writes ones {{ for o in ones {{ o.x = clamp(o.x + o.dx, 0, 319)  if o.x == 0 {{ o.dx = 1 }} else if o.x == 319 {{ o.dx = -1 }} }} }}
system meet writes hits {{ for a in ones {{ for b in ones {{ if a.x == b.x and a.y == b.y {{ hits = min(hits + 1, 1000000) }} }} }} }}
tick {{ birth drift meet }}
draw {{ background(#000000)  for o in ones {{ rect(o.x, o.y, 2, 2, #ffffff) }} }}"
    )
}

/// 틱마다 바뀌는 입력. 기록이 가장 커지는 경우다
fn noise(n: usize) -> Vec<Input> {
    let mut r = 0x9E37_79B9_7F4A_7C15u64;
    let mut next = move || {
        r ^= r << 13;
        r ^= r >> 7;
        r ^= r << 17;
        r
    };
    (0..n).map(|_| Input { keys: (next() & 0x3FF) as u16, mx: 0, my: 0 }).collect()
}

fn ms(from: Instant) -> f64 {
    from.elapsed().as_secs_f64() * 1e3
}
fn kb(n: usize) -> String {
    if n >= 10 << 20 {
        format!("{:.1}MB", n as f64 / 1048576.0)
    } else {
        format!("{:.0}KB", n as f64 / 1024.0)
    }
}
fn middle(mut v: Vec<f64>) -> f64 {
    v.sort_by(f64::total_cmp);
    v[v.len() / 2]
}
fn once(f: &mut impl FnMut()) -> f64 {
    let t = Instant::now();
    f();
    ms(t)
}
/// 여러 번 재서 가운데 값. 0.3초가 넘는 일은 흔들림이 작으므로 한 번만
fn typical(times: usize, mut f: impl FnMut()) -> f64 {
    let first = once(&mut f);
    if first > 300.0 {
        first
    } else {
        middle((1..times).map(|_| once(&mut f)).chain([first]).collect())
    }
}

fn main() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let tmp = std::env::temp_dir().join(format!("moru-bench-{}", std::process::id()));
    let made = |n: usize| {
        let d = tmp.join(format!("crowd{n}"));
        std::fs::create_dir_all(d.join("src")).unwrap();
        std::fs::write(d.join("src/game.moru"), crowd(n)).unwrap();
        d
    };
    let games: Vec<(String, PathBuf, usize)> = vec![
        ("견본 (template)".into(), root.join("template"), 100_000),
        ("cave".into(), root.join("examples/cave"), 100_000),
        ("탑다운".into(), root.join("genres/topdown"), 100_000),
        ("개체 32".into(), made(32), 100_000),
        ("개체 128".into(), made(128), 10_000),
        ("개체 512".into(), made(512), 1_000),
    ];
    let open = |d: &Path| Session::open(d, Setup::default()).unwrap();

    let part = std::env::args().skip(1).find(|a| !a.starts_with('-'));
    let want = |p: &str| part.as_deref().is_none_or(|w| w == p);

    if want("ticks") {
        println!("### 틱의 시간 (입력이 틱마다 바뀜, 검사 켜짐)\n\n| 게임 | 틱 | 평균 | p95 | p99 | 가장 긴 틱 | 모두 |\n|---|--:|--:|--:|--:|--:|--:|");
        for (name, dir, most) in &games {
            for n in [1_000, 10_000, 100_000].into_iter().filter(|n| n <= most) {
                let mut s = open(dir);
                let mut each = Vec::with_capacity(n);
                let t = Instant::now();
                let mut last = t;
                s.step(&noise(n), None, &mut |_, _| {
                    let now = Instant::now();
                    each.push((now - last).as_secs_f64() * 1e6);
                    last = now;
                });
                let all = ms(t);
                assert_eq!(s.tick() as usize, n, "{name}: {:?}", s.violation());
                each.sort_by(f64::total_cmp);
                let at = |p: f64| each[((n as f64 * p) as usize).min(n - 1)];
                println!("| {name} | {n} | {:.1}µs | {:.1}µs | {:.1}µs | {:.0}µs | {all:.0}ms |", each.iter().sum::<f64>() / n as f64, at(0.95), at(0.99), each[n - 1]);
            }
        }
    }

    if want("rewind") {
        rewind(&games[..5], &open);
    }
    if want("calls") {
        calls(&games[2].1, &open);
    }
    println!("\n가장 많이 쓴 메모리 {}", kb(PEAK.load(Relaxed)));
    let _ = std::fs::remove_dir_all(&tmp);
}

fn rewind(games: &[(String, PathBuf, usize)], open: &dyn Fn(&Path) -> Session) {
    let mut done = vec![];
    for (name, dir, n) in games {
        let input = noise(*n);
        let mut s = open(dir);
        let live = LIVE.load(Relaxed);
        s.step(&input, None, &mut |_, _| {});
        let grown = LIVE.load(Relaxed) - live;
        done.push((name, s, *n, grown));
    }
    println!("\n### 되감기와 화면\n\n| 게임 | 지나온 틱 | 아무 틱으로 (가운데 값) | 가장 느린 것 | 지금 화면 | 옛 화면 8장 | PNG 한 장 |\n|---|--:|--:|--:|--:|--:|--:|");
    for (name, s, n, _) in &mut done {
        let n = *n as u32;
        // 여기저기 되감는다. 이미 그 자리이면 할 일이 없으므로 잴 때마다 처음으로 돌아간다
        let mut one = |t: u32| {
            s.goto(0).unwrap();
            once(&mut || s.goto(t).unwrap())
        };
        let last = one(n);
        let many = if last > 300.0 { 3 } else { 40 };
        let mut all: Vec<f64> = (0..many).map(|i| one((i * 2 + 1) * (n / many / 2) - 1)).chain([last]).collect();
        all.sort_by(f64::total_cmp);
        s.goto(n).unwrap();
        let now = typical(9, || drop(s.frames(&[n])));
        let old: Vec<u32> = (0..8).map(|i| n - 70 + i * 10).collect();
        let sheet = typical(9, || drop(s.frames(&old)));
        let cv = s.frames(&[n]).pop().unwrap();
        let png = typical(9, || drop(cv.png(2)));
        println!("| {name} | {n} | {:.1}ms | {:.1}ms | {now:.2}ms | {sheet:.1}ms | {png:.1}ms |", all[all.len() / 2], all[all.len() - 1]);
    }

    println!("\n### 메모리와 크기\n\n| 게임 | 지나온 틱 | 플레이로 는 메모리 | 입력 (틱마다 {}B) | 상태 한 벌 | 상태 JSON | 기록 파일 |\n|---|--:|--:|--:|--:|--:|--:|", std::mem::size_of::<Input>());
    for (name, s, n, grown) in &done {
        println!(
            "| {name} | {n} | {} | {} | {}B | {}B | {} |",
            kb(*grown),
            kb(n * std::mem::size_of::<Input>()),
            s.mem().len() * 8,
            s.look(&[]).unwrap().to_string().len(),
            kb(s.trace().show().len())
        );
    }
}

fn calls(dir: &Path, open: &dyn Fn(&Path) -> Session) {
    println!("\n### AI의 한 번의 부름 (탑다운)\n\n| 일 | 가운데 값 |\n|---|--:|");
    println!("| 게임 켜기 | {:.1}ms |", typical(9, || drop(open(dir))));
    let mut s = open(dir);
    println!("| 60틱 가기 | {:.2}ms |", typical(50, || drop(s.step(&noise(60), None, &mut |_, _| {}))));
    println!("| 조건식 하나 읽기 (`until`) | {:.1}ms |", typical(9, || drop(s.condition("hp == 0").unwrap())));
    println!("| 상태 읽기 | {:.3}ms |", typical(50, || drop(s.look(&[]).unwrap())));
    s.step(&noise(100_000 - s.tick() as usize), None, &mut |_, _| {});
    println!("| 마지막 600틱의 일 (`game_events`) | {:.1}ms |", typical(9, || drop(watch::events(&s, None, None, &[], 40).unwrap())));
    println!("| 1,000틱의 지표 (`game_metrics`) | {:.0}ms |", typical(5, || drop(watch::metrics(&s, Some(99_000), None, &Qa::default()).unwrap())));
    println!("| 100,000틱의 지표 | {:.0}ms |", typical(1, || drop(watch::metrics(&s, None, None, &Qa::default()).unwrap())));
    println!("| 화면을 이루는 것들 (`game_inspect`) | {:.1}ms |", typical(9, || drop(watch::inspect(&s, None, None).unwrap())));

    println!("\n### 여러 게임을 함께, 그리고 닫은 뒤 (탑다운, 하나에 25,000틱)\n\n| 켠 수 | 모두 가는 데 | 살아 있는 메모리 | 모두 닫은 뒤 남은 것 |\n|--:|--:|--:|--:|");
    let input = noise(25_000);
    for many in [1, 4, 16] {
        let base = LIVE.load(Relaxed);
        let t = Instant::now();
        let mut v: Vec<Session> = (0..many).map(|_| open(dir)).collect();
        // 번갈아 조금씩: 한 게임이 다른 게임을 건드리지 않는다
        for part in input.chunks(500) {
            v.iter_mut().for_each(|s| drop(s.step(part, None, &mut |_, _| {})));
        }
        let (time, live) = (ms(t), LIVE.load(Relaxed) - base);
        assert!(v.iter().all(|s| s.mem() == v[0].mem()));
        drop(v);
        println!("| {many} | {time:.0}ms | {} | {}B |", kb(live), LIVE.load(Relaxed) as i64 - base as i64);
    }
}
