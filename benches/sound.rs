//! 소리를 만들고 섞는 데 드는 시간과 기억을 잰다: `cargo bench --bench sound` (40초쯤).
//! 한 부분만 재려면 `-- make`, `-- mix`, `-- games`, `-- device`.
//!
//! 앞의 셋은 셈만 하므로 소리 장치가 없어도 된다. `device` 만 진짜 장치에 내보내며, 게임의 틱이 소리 때문에 기다린 시간과
//! 끊긴 수를 잰다. 음량을 0 으로 두어 들리지 않는다. 셈이 빠른 것과 장치가 끊기지 않는 것은 다른 이야기라 표를 나눈다.
//! 같은 것을 다섯 번 재서 가운데 값과 가장 작은/큰 값을 적는다. 결과는 docs/SOUND_SYSTEM.md 에 옮긴다.
//! 시간은 컴퓨터마다 다르므로 CI 에서는 돌지 않는다. 소리가 맞는지는 tests/sound.rs 가 지킨다.

use moru::check;
use moru::ir::Program;
use moru::play::audio::{Audio, BLOCK};
use moru::project;
use moru::sound::{self, Mixer, CLASSIC, PRESETS, RATE};
use std::hint::black_box;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::time::{Duration, Instant};

const ROUNDS: usize = 5;
const TUNE: &str = "music tune { tempo: 140, square: \"C4 E4 G4 E4\", pulse: \"C5 - G4 -\", triangle: \"C2 - - -\", drum: \"k h s h\", volume: 40 } ";
/// 바탕에 차례로 더하는 층: 거르개, 잡음, 알갱이, 떨림이 고루 있다
const LAYERS: [&str; 7] = [
    "layer { wave: Noise, ms: 1000, high_pass: 2000, volume: 40 }",
    "layer { wave: Sine, ms: 1000, pitch: 50, volume: 80 }",
    "layer { wave: Square, ms: 1000, pitch: 101, duty: 30, volume: 60, pan: 30 }",
    "layer { wave: Noise, ms: 1000, grain: 40, high_pass: 1000, volume: 50, pan: -30 }",
    "layer { wave: Triangle, ms: 1000, pitch: 200, vibrato: 20, volume: 50 }",
    "layer { wave: Noise, ms: 1000, low_pass: 4000, sweep: -3500, resonance: 60, volume: 50 }",
    "layer { wave: Saw, ms: 1000, pitch: 99, low_pass: 2000, resonance: 20, volume: 50 }",
];

fn load(src: &str) -> Program {
    let src = format!("game \"재기\" {{ screen 64 64 }}\n{src}\ntick {{ }} draw {{ }}");
    check::load(&[("game.moru".into(), src, false)], &Default::default()).1.unwrap_or_else(|e| panic!("{}", project::diags(&e)))
}
/// 가운데 값과, 가장 작은 것과 큰 것
fn spread(mut v: Vec<f64>) -> [f64; 3] {
    v.sort_by(f64::total_cmp);
    [v[v.len() / 2], v[0], v[v.len() - 1]]
}
/// f 를 한 번 하는 데 드는 밀리초. 짧은 일은 여러 번 하고 나눈다
fn cost(mut f: impl FnMut()) -> [f64; 3] {
    let t = Instant::now();
    f();
    let times = (0.02 / t.elapsed().as_secs_f64().max(1e-7)).clamp(1.0, 2000.0) as usize;
    let one = |_| {
        let t = Instant::now();
        (0..times).for_each(|_| f());
        t.elapsed().as_secs_f64() * 1e3 / times as f64
    };
    spread((0..ROUNDS).map(one).collect())
}

/// 1초짜리 효과음 하나를 만든다
fn make(name: &str, body: &str) {
    let s = load(&format!("sound s {{ ms: 1000, {body} }}")).sounds[0].shape;
    let [ms, lo, hi] = cost(|| drop(black_box(sound::render(black_box(&s)))));
    println!("| {name} | {ms:.2} ({lo:.2}~{hi:.2}) | {:.0} | {:.0}배 |", ms * 1e6 / RATE as f64, 1000.0 / ms);
}

/// 조각들을 이어 섞는다. `busy` 만큼의 효과음이 늘 울리고, `cut` 이면 조각마다 모두 새것에 자리를 뺏긴다
fn mix(name: &str, src: &str, busy: usize, cut: bool, wide: bool) {
    let p = load(src);
    let tune = (!p.musics.is_empty()).then_some(0);
    let mut rounds: Vec<(f64, f64)> = vec![];
    for _ in 0..ROUNDS {
        let mut m = Mixer::new(&p.sounds, &p.musics);
        let mut out = vec![0i16; if wide { BLOCK * 2 } else { BLOCK }];
        let mut each = vec![];
        for i in 0..3000 {
            let now = m.playing();
            let all = 0..p.sounds.len() as u16;
            let start: Vec<u16> = if cut { all.filter(|n| *n as usize / busy == i % 2).collect() } else { all.filter(|n| !now.contains(n)).take(busy - now.len()).collect() };
            m.tick(&start, tune, [100; 3]);
            assert_eq!(m.busy(), busy);
            let t = Instant::now();
            if wide {
                m.wide(&mut out);
            } else {
                m.fill(&mut out);
            }
            each.push(t.elapsed().as_secs_f64() * 1e6);
            black_box(&out);
        }
        // 되울림이 차오르는 앞은 뺀다
        let mut each = each.split_off(500);
        each.sort_by(f64::total_cmp);
        rounds.push((each.iter().sum::<f64>() / each.len() as f64, each[each.len() * 99 / 100]));
    }
    let [us, lo, hi] = spread(rounds.iter().map(|r| r.0).collect());
    let late = spread(rounds.iter().map(|r| r.1).collect())[0];
    let whole = BLOCK as f64 / RATE as f64 * 1e6;
    println!("| {name} | {us:.1} ({lo:.1}~{hi:.1}) | {late:.1} | {:.2}% |", us / whole * 100.0);
}

/// 진짜 장치에 5초 동안 내보내며, 틱마다 소리를 주는 데 걸린 시간을 잰다
fn device(name: &str, src: &str, every: usize) -> bool {
    let p = load(src);
    let mut a = Audio::new(&p.sounds, &p.musics);
    let t = Instant::now();
    while !a.health.on.load(Relaxed) {
        if t.elapsed() > Duration::from_secs(3) {
            println!("\n장치가 없거나 열리지 않아 재지 못했다.");
            return false;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    let (from, dry, t) = (a.health.sent.load(Relaxed), a.health.dry.load(Relaxed), Instant::now());
    let mut waits = vec![];
    for i in 0..300usize {
        let start: Vec<u16> = if i % every == 0 { (0..p.sounds.len() as u16).collect() } else { vec![] };
        let one = Instant::now();
        a.tick_at(&start, &[], (!p.musics.is_empty()).then_some(0), [0, 100, 100]);
        waits.push(one.elapsed().as_secs_f64() * 1e3);
        std::thread::sleep(Duration::from_millis(16));
    }
    waits.sort_by(f64::total_cmp);
    let rate = (a.health.sent.load(Relaxed) - from) as f64 / t.elapsed().as_secs_f64();
    let dry = a.health.dry.load(Relaxed) - dry;
    println!("| {name} | {rate:.0} | {dry} | {:.4} | {:.4} | {:.4} |", waits[150], waits[297], waits[299]);
    true
}

fn main() {
    let part = std::env::args().skip(1).find(|a| !a.starts_with('-'));
    let want = |p: &str| part.as_deref().is_none_or(|w| w == p);
    let deep = |n: usize| format!("wave: Saw, freq: 220, slide: -100, low_pass: 3000, resonance: 30 {}", LAYERS[..n].join(" "));
    // 늘 울리고 있도록 길고, 중요한 정도가 같은 효과음들. extra 에는 저마다 다르게 할 것을 적는다
    let long = |n: usize, extra: &dyn Fn(usize) -> String| (0..n).map(|i| format!("sound s{i} {{ wave: Saw, freq: {}, ms: 3000, sustain: 2900, {} }} ", 200 + i * 40, extra(i))).collect::<String>();
    let place = |i: usize| ["Room", "Hall", "Cave", "Echo"][i % 4];

    if want("make") {
        println!("\n### 만들기 (게임을 켤 때 한 번)\n\n| 1초짜리 효과음 | ms (다섯 번의 범위) | 표본마다 ns | 실시간보다 |\n|---|--:|--:|--:|");
        make("옛 합성기, 옛 파형", "freq: 220");
        make("옛 합성기, 곱게 셈하는 파형", "wave: Saw, freq: 220, low_pass: 3000");
        for (name, n) in [("새 합성기, 층 1 (바탕만)", 0), ("층 3", 2), ("층 5", 4), ("층 8 (가장 많이)", 7)] {
            make(name, &deep(n));
        }
        println!("\n### 준비된 효과음\n\n| 이름 | 층 | 길이 ms | 옛것 ms | 새것 ms | 옛것 KB | 새것 KB |\n|---|--:|--:|--:|--:|--:|--:|");
        let mut sum = [0.0; 4];
        for ((name, new), (_, old)) in PRESETS.iter().zip(&CLASSIC) {
            let of = |s| {
                let v = sound::render(s);
                (cost(|| drop(black_box(sound::render(black_box(s)))))[0], (v.mid.len() + v.side.len()) as f64 * 2.0 / 1024.0)
            };
            let ((a, x), (b, y)) = (of(old), of(new));
            println!("| {name} | {} | {} | {a:.2} | {b:.2} | {x:.0} | {y:.0} |", 1 + new.layers.iter().flatten().count(), new.ms);
            sum.iter_mut().zip([a, b, x, y]).for_each(|(s, v)| *s += v);
        }
        println!("| 모두 | | | {:.1} | {:.1} | {:.0} | {:.0} |", sum[0], sum[1], sum[2], sum[3]);
    }
    if want("mix") {
        println!("\n### 섞기 (표본 {BLOCK}개 = {:.1}ms 마다)\n\n| 장면 | 평균 µs (다섯 번의 범위) | p99 | 쓸 수 있는 시간의 |\n|---|--:|--:|--:|", BLOCK as f64 * 1000.0 / RATE as f64);
        let plain = |n: usize| long(n, &|_| String::new());
        mix("스피커 하나: 효과음 8 + 음악", &(plain(8) + TUNE), 8, false, false);
        mix("좌우: 효과음 1", &plain(1), 1, false, true);
        mix("효과음 8", &plain(8), 8, false, true);
        mix("효과음 8, 저마다 다른 자리(pan)", &long(8, &|i| format!("pan: {}", i as i64 * 25 - 90)), 8, false, true);
        mix("효과음 8 + 음악", &(plain(8) + TUNE), 8, false, true);
        mix("효과음 8, 저마다 여덟 층", &long(8, &|i| format!("pan: {} {}", i as i64 * 25 - 90, LAYERS.join(" "))), 8, false, true);
        for k in 0..4 {
            mix(&format!("효과음 8 + {}", place(k)), &long(8, &|_| format!("reverb: {}, wet: 50", place(k))), 8, false, true);
        }
        mix("효과음 8 + 네 곳 모두 + 음악", &(long(8, &|i| format!("reverb: {}, wet: 50", place(i))) + TUNE), 8, false, true);
        mix("가장 바쁜 때: 거기에 조각마다 여덟이 모두 뺏김", &(long(16, &|i| format!("pan: {}, reverb: {}, wet: 100", i as i64 * 12 - 90, place(i))) + TUNE), 8, true, true);
    }
    if want("games") {
        println!("\n### 게임을 켤 때\n\n| 게임 | 효과음 | 음악 | 모두 만드는 시간 ms | 파형 KB | 되울리는 곳 KB |\n|---|--:|--:|--:|--:|--:|");
        for g in ["template", "examples/cave", "genres/platformer_fx", "genres/quarter_fx", "genres/topdown_fx"] {
            let p = project::open(&Path::new(env!("CARGO_MANIFEST_DIR")).join(g)).unwrap().unwrap_or_else(|_| panic!("{g}"));
            let [ms, ..] = cost(|| drop(black_box(Mixer::new(&p.p.sounds, &p.p.musics))));
            let [waves, places] = Mixer::new(&p.p.sounds, &p.p.musics).bytes().map(|b| b as f64 / 1024.0);
            println!("| {g} | {} | {} | {ms:.1} | {waves:.0} | {places:.0} |", p.p.sounds.len(), p.p.musics.len());
        }
        let four = load(&long(4, &|i| format!("reverb: {}", place(i))));
        println!("\n되울리는 곳 넷을 모두 쓰면 {:.0}KB. 효과음이 몇이든 이보다 늘지 않는다.", Mixer::new(&four.sounds, &[]).bytes()[1] as f64 / 1024.0);
    }
    if want("device") {
        println!("\n### 진짜 장치 (5초씩, 음량 0)\n\n| 장면 | 1초에 가져간 표본 | 끊긴 수 | 틱이 기다린 ms p50 | p99 | 가장 긴 것 |\n|---|--:|--:|--:|--:|--:|");
        let busy = long(8, &|i| format!("reverb: {}, wet: 100, pan: {}", place(i), i as i64 * 25 - 90)) + TUNE;
        let on = device("효과음 하나", "sound s { preset: Coin }", 10) && device("효과음 8 + 네 곳 + 음악", &busy, 60);
        if on {
            let cores = std::thread::available_parallelism().map_or(4, |n| n.get());
            let stop = AtomicBool::new(false);
            std::thread::scope(|s| {
                (0..cores).for_each(|_| {
                    s.spawn(|| {
                        while !stop.load(Relaxed) {
                            black_box((0..4096u64).fold(0, |a, b| black_box(a ^ b)));
                        }
                    });
                });
                device(&format!("거기에 코어 {cores}개를 모두 쓰는 다른 일"), &busy, 60);
                stop.store(true, Relaxed);
            });
        }
    }
}
