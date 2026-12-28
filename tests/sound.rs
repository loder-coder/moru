//! 소리의 회귀 시험: 선언, 준비된 효과음, 섞기, 음량. 소리 장치 없이 표본으로 확인한다.
//! 진짜 장치에 내보내는 시험은 tests/device.rs 에 따로 있다. 듣기 좋은지는 사람만 안다.

use moru::check;
use moru::code::compile;
use moru::ir::{Program, Shape, Tone, Wave, Whole, LAYERS};
use moru::project::{self, Level};
use moru::session::{Session, Setup};
use moru::sim::{Rng, Trace};
use moru::sound::{self, Mixer, CLASSIC, PRESETS, SAME, VOICES};
use moru::vm::Vm;
use moru::watch;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};

struct Game(PathBuf);
impl Drop for Game {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
impl Game {
    fn new(src: &str) -> Game {
        static N: AtomicU32 = AtomicU32::new(0);
        let d = std::env::temp_dir().join(format!("moru-sound-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
        std::fs::create_dir_all(d.join("src")).unwrap();
        std::fs::write(d.join("src/game.moru"), src).unwrap();
        Game(d)
    }
    fn open(&self) -> Session {
        Session::open(&self.0, Setup::default()).unwrap_or_else(|e| panic!("{e:#}"))
    }
    fn proved(&self) {
        let p = project::open(&self.0).unwrap().unwrap_or_else(|e| panic!("{}", project::diags(&e)));
        let v = project::verify(&p, Level::Full);
        assert!(v.ok(), "{}", v.text(&p.p));
    }
}

fn load(src: &str) -> Result<Program, Vec<String>> {
    let src = format!("game \"소리\" {{ screen 64 64 }}\n{src}\ndraw {{ }}");
    let (_, p) = check::load(&[("game.moru".into(), src, false)], &Default::default());
    p.map_err(|e| e.iter().map(|d| d.code.to_string()).collect())
}
/// 효과음 하나의 모양
fn shape(body: &str) -> Shape {
    load(&format!("sound s {{ {body} }} tick {{ }}")).unwrap_or_else(|e| panic!("{body}: {e:?}")).sounds[0].shape
}
fn errors(body: &str) -> Vec<String> {
    load(&format!("sound s {{ {body} }} tick {{ }}")).err().unwrap_or_default()
}

#[test]
fn sounds_are_written_as_presets_or_numbers() {
    // 예전 문법은 뜻이 그대로다
    assert_eq!(shape("freq: 260, slide: -180, ms: 110, volume: 40, noise: 60"), Shape { freq: 260, slide: -180, ms: 110, volume: 40, noise: 60, ..Shape::PLAIN });
    assert_eq!(shape(""), Shape::PLAIN);
    // 준비된 것 열 가지는 이름만으로 된다
    for (name, want) in PRESETS {
        assert_eq!(shape(&format!("preset: {name}")), want);
    }
    // 어디에 적든 preset 은 바탕이고 나머지가 덮는다
    let coin = PRESETS.iter().find(|p| p.0 == "Coin").unwrap().1;
    for s in ["preset: Coin, freq: 700, volume: 10", "freq: 700, preset: Coin, volume: 10"] {
        assert_eq!(shape(s), Shape { freq: 700, volume: 10, ..coin });
    }
    // 길이만 바꾸면 안의 때도 함께 줄고, 적은 것은 적은 대로다
    assert_eq!(shape("preset: Coin, ms: 210"), Shape { ms: 210, attack: 1, sustain: 55, jump_at: 35, ..coin });
    assert_eq!(shape("preset: Coin, ms: 210, jump_at: 100"), Shape { ms: 210, attack: 1, sustain: 55, jump_at: 100, ..coin });
    // 처음부터 짓기. 상수도 된다
    let p = load("const LOW = 90 sound s { wave: Saw, freq: LOW * 2, ms: 300, attack: 10, sustain: 100, vibrato: 12, vibrato_rate: 6, low_pass: 3000, high_pass: 80, priority: 9 } tick { }").unwrap();
    let want = Shape { wave: Wave::Saw, freq: 180, ms: 300, attack: 10, sustain: 100, vibrato: 12, vibrato_rate: 6, low_pass: 3000, high_pass: 80, priority: 9, ..Shape::PLAIN };
    assert_eq!(p.sounds[0].shape, want);
}

#[test]
fn wrong_sounds_are_explained() {
    for (s, code) in [
        ("preset: Boing", "E010"),
        ("preset: 3", "E010"),
        ("wave: Wobbly", "E010"),
        ("loudness: 3", "E010"),
        ("freq: 9", "E013"),
        ("duty: 2", "E013"),
        ("wave: Sine, duty: 20", "E013"),
        ("priority: 10", "E013"),
        ("vibrato_rate: 0", "E013"),
        ("ms: 100, attack: 60, sustain: 60", "E013"),
        ("ms: 100, jump: 50, jump_at: 100", "E013"),
        ("preset: Coin, sustain: 500", "E013"),
    ] {
        assert_eq!(errors(s), [code], "{s}");
    }
    // 새 열쇠와 준비된 것의 이름은 예약어가 아니다: 같은 이름을 쓰던 게임이 그대로 돈다
    let p = load("enum Coin { Pickup, Jump } state { wave: int[0 to 9] = 1  preset: int[0 to 9] = 2  attack: Coin = Coin.Jump } sound jump { preset: Jump } system s writes wave { if wave < 9 { wave += 1  play jump } } tick { s }").unwrap();
    assert!(p.sounds.len() == 1 && p.states.len() == 3);
}

/// 겹치는 층: 적지 않은 것은 바탕을 따르고, preset 의 층에는 더해진다
#[test]
fn layers_are_written_inside_a_sound() {
    let s = shape("wave: Sine, freq: 300, ms: 200, layer { at: 50, pitch: 200, volume: 40 } layer { wave: Noise, ms: 20, high_pass: 2000, curve: 3 }, volume: 70");
    let base = Shape { wave: Wave::Sine, freq: 300, ms: 200, volume: 70, ..Shape::PLAIN };
    let mut want = base;
    // 길이를 적지 않은 층은 소리가 끝날 때까지다
    want.layers[0] = Some(Tone { at: 50, ms: 150, pitch: 200, volume: 40, ..Tone::PLAIN });
    want.layers[1] = Some(Tone { wave: Wave::Noise, ms: 20, high_pass: 2000, curve: 3, ..Tone::PLAIN });
    assert_eq!(s, want);
    assert!(sound::sound(&s) != sound::sound(&base) && sound::sound(&s).len() == sound::sound(&base).len());
    // 굽은 변화와 거르개도 숫자로 적는다. 상수도 된다
    let p = load("const LONG = 100 sound s { wave: Saw, ms: LONG * 4, slide: 500, slide_ms: LONG, slide_curve: 3, attack: 5, decay: 50, level: 30, sustain: 40, curve: 2, low_pass: 4000, sweep: -3000, resonance: 40, seed: 7, grain: 20, noise: 50 } tick { }").unwrap();
    let want = Shape {
        wave: Wave::Saw,
        ms: 400,
        slide: 500,
        slide_ms: 100,
        slide_curve: 3,
        attack: 5,
        decay: 50,
        level: 30,
        sustain: 40,
        curve: 2,
        low_pass: 4000,
        sweep: -3000,
        resonance: 40,
        seed: 7,
        grain: 20,
        noise: 50,
        ..Shape::PLAIN
    };
    assert_eq!(p.sounds[0].shape, want);
    // 준비된 소리에 층을 얹어도 본디 있던 것은 그대로다
    let coin = shape("preset: Coin");
    let count = |s: &Shape| s.layers.iter().flatten().count();
    let more = shape("preset: Coin, layer { pitch: 300, volume: 10 }");
    assert!(count(&more) == count(&coin) + 1 && more.layers[..count(&coin)] == coin.layers[..count(&coin)] && Shape { layers: coin.layers, ..more } == coin);
    for (s, code) in [
        ("layer { boom: 3 }", "E010"),
        ("layer { priority: 3 }", "E010"),
        ("layer { preset: Coin }", "E010"),
        ("layer { wave: Wobbly }", "E010"),
        ("layer { volume: 201 }", "E013"),
        ("layer { pitch: 5 }", "E013"),
        ("ms: 100, layer { at: 50, ms: 60 }", "E013"),
        ("ms: 100, layer { at: 100 }", "E013"),
        ("ms: 100, layer { attack: 60, sustain: 60 }", "E013"),
        ("layer { freq: 300, pitch: 200 }", "E013"),
        ("wave: Sine, layer { duty: 20 }", "E013"),
        ("resonance: 30", "E013"),
        ("layer { sweep: 100 }", "E013"),
        ("decay: 30", "E013"),
        ("curve: 9", "E013"),
        ("ms: 100, attack: 40, decay: 40, level: 50, sustain: 40", "E013"),
        ("layer: 3", "E010"),
        ("layer { at 3 }", "E002"),
    ] {
        assert_eq!(errors(s), [code], "{s}");
    }
    assert!(errors(&"layer { volume: 5 } ".repeat(LAYERS)).is_empty());
    assert_eq!(errors(&"layer { volume: 5 } ".repeat(LAYERS + 1)), ["E013"]);
    // layer 도 예약어가 아니다
    assert!(load("state { layer: int[0 to 9] = 1 } sound at { layer { at: 3 } } system s writes layer { layer = 2 } tick { s }").is_ok());
}

/// 옛 열쇠로 덮어쓰던 게임은 다시 지은 준비된 소리에서도 오류가 나지 않고, 적은 것은 바탕만이 아니라 소리 전체에 걸린다
#[test]
fn presets_can_be_changed_like_before() {
    /// 옛 준비된 소리를 숫자로 풀어 적고, 게임이 덮어쓴 것을 그 위에 얹은 선언
    fn spelled(s: &Shape, over: &[(&str, String)]) -> String {
        let given = |k: &str| over.iter().find(|x| x.0 == k).map(|x| x.1.clone());
        let ms: i64 = given("ms").map_or(s.ms, |v| v.parse().unwrap());
        let mut all = vec![("wave", format!("{:?}", s.wave)), ("ms", ms.to_string())];
        // 길이를 바꾸면 안의 때도 같은 비율로 바뀐다
        all.extend([("attack", s.attack), ("sustain", s.sustain), ("jump_at", s.jump_at)].map(|(k, v)| (k, (v * ms / s.ms).to_string())));
        all.extend([("freq", s.freq), ("slide", s.slide), ("volume", s.volume), ("noise", s.noise), ("jump", s.jump), ("vibrato", s.vibrato)].map(|(k, v)| (k, v.to_string())));
        all.extend([("vibrato_rate", s.vibrato_rate), ("low_pass", s.low_pass), ("high_pass", s.high_pass), ("priority", s.priority)].map(|(k, v)| (k, v.to_string())));
        all.extend((s.duty != 50 && given("wave").is_none()).then(|| ("duty", s.duty.to_string())));
        all.retain(|x| given(x.0).is_none());
        all.iter().chain(over).map(|(k, v)| format!("{k}: {v}")).collect::<Vec<_>>().join(", ")
    }
    // 옛 숫자를 그대로 적으면 지금도 옛 소리가 표본까지 같게 난다
    for (name, old) in CLASSIC {
        let s = shape(&spelled(&old, &[]));
        assert!(s == old && s.old() && sound::sound(&s) == sound::sound(&old), "{name}");
    }
    // 옛것 위에서 맞던 덮어쓰기는 새것 위에서도 맞다
    let mut r = Rng(31);
    let mut fine = 0;
    for i in 0..1500 {
        let (name, old) = CLASSIC[i % 10];
        let mut pick = |lo: i64, hi: i64| lo + r.below((hi - lo + 1) as u64) as i64;
        let mut over: Vec<(&str, String)> = vec![];
        for _ in 0..pick(1, 3) {
            let (k, lo, hi) = [
                ("freq", 20, 8000),
                ("slide", -8000, 8000),
                ("ms", 5, 1500),
                ("volume", 0, 100),
                ("noise", 0, 100),
                ("duty", 5, 95),
                ("attack", 0, 300),
                ("sustain", 0, 600),
                ("jump", -900, 900),
                ("jump_at", 0, 300),
                ("vibrato", 0, 200),
                ("vibrato_rate", 1, 50),
                ("low_pass", 0, 20000),
                ("high_pass", 0, 20000),
                ("priority", 0, 9),
                ("wave", 0, 3),
            ][pick(0, 15) as usize];
            let v = pick(lo, hi);
            if over.iter().all(|x| x.0 != k) {
                over.push((k, if k == "wave" { ["Square", "Triangle", "Saw", "Sine"][v as usize].into() } else { v.to_string() }));
            }
        }
        let text = over.iter().map(|(k, v)| format!("{k}: {v}")).collect::<Vec<_>>().join(", ");
        if errors(&spelled(&old, &over)).is_empty() {
            fine += 1;
            assert!(errors(&format!("preset: {name}, {text}")).is_empty(), "{name}: {text}");
        }
    }
    assert!(fine > 700, "{fine}");

    // 어둡게, 얇게, 천천히 커지게: 층까지 모두 바뀐다
    let of = |s: &str| sound::sound(&shape(s));
    let bright = |v: &[i16]| v.windows(2).map(|w| (w[1] as f64 - w[0] as f64).abs()).sum::<f64>() / v.iter().map(|x| (*x as f64).abs()).sum::<f64>();
    let loud = |v: &[i16]| v.iter().map(|x| x.unsigned_abs() as i64).max().unwrap();
    let (boom, coin) = (of("preset: Explosion"), of("preset: Coin"));
    assert!(bright(&of("preset: Explosion, low_pass: 400")) < 0.4 * bright(&boom) && bright(&of("preset: Coin, high_pass: 4000")) > 1.5 * bright(&coin));
    let slow = of("preset: Explosion, attack: 300");
    assert!(loud(&boom[..2000]) * 2 > loud(&boom) && loud(&slow[..2000]) * 3 < loud(&slow) && (loud(&slow) - loud(&boom)).abs() <= 1);
    // 바탕의 거르개를 움직이거나 세우는 값과 함께 적으면 바탕의 것이다. 0 이면 바탕의 거르개를 뗀다
    let base = PRESETS[4].1;
    assert_eq!(shape("preset: Explosion, low_pass: 400, high_pass: 90, attack: 7"), Shape { whole: Whole { attack: 7, low_pass: 400, high_pass: 90 }, ..base });
    assert_eq!(shape("preset: Explosion, low_pass: 400, sweep: 100"), Shape { low_pass: 400, sweep: 100, ..base });
    assert_eq!(shape("preset: Explosion, low_pass: 0"), Shape { low_pass: 0, ..base });
    // 파형을 바꾸면 바탕을 따르는 층도 함께 바뀐다
    let sine = shape("preset: Laser, wave: Sine");
    assert!(sine.layers == PRESETS[5].1.layers && bright(&sound::sound(&sine)) < 0.6 * bright(&of("preset: Laser")));
}

/// 게임에 필요한 여섯 가지를 실제로 만들어, 들리는 크기이고 넘치지 않는지 본다. 좋은 소리인지는 이 시험이 말하지 못한다
#[test]
fn the_six_sounds_a_game_needs_are_made() {
    let p =
        load("sound coin { preset: Coin } sound jump { preset: Jump } sound hit { preset: Hit } sound die { preset: Death } sound boom { preset: Explosion } sound ok { preset: Confirm } tick { }")
            .unwrap();
    for s in &p.sounds {
        let f = sound::facts(&sound::sound(&s.shape));
        assert!(f["ms"] == s.shape.ms && f.get("silent").is_none() && (5..=27).contains(&f["peak_percent"].as_i64().unwrap()), "{} {f}", s.name);
    }
}

/// 사람이 들을 파일들: 게임의 소리와, 준비된 소리의 옛것과 새것. 사람이 안내에 적은 것과 소리가 아닌 파일은 지우지 않는다
#[test]
fn sounds_are_saved_for_people_to_hear() {
    let g = Game::new("game \"소리\" { screen 64 64 } sound plain { ms: 100 } sound near { ms: 100, pan: 30 } sound far { ms: 100, reverb: Cave } sound pick { preset: Pickup } music m { square: \"C4\" } tick { } draw { }");
    let run = |args: &[&str]| {
        std::process::Command::new(std::env::var("MORU_EXE").unwrap_or(env!("CARGO_BIN_EXE_moru").into()))
            .arg("sound")
            .args(args)
            .current_dir(&g.0)
            .stdin(std::process::Stdio::null())
            .output()
            .unwrap()
    };
    let read = |f: &str| std::fs::read(g.0.join(f)).unwrap_or_else(|e| panic!("{f}: {e}"));
    let out = run(&[".", "-o", "wav"]);
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    // 가운데에서 마르게 나는 소리와 음악은 예전처럼 한 줄(mono)이고, 나머지는 좌우다. 앞 1.5초는 비었다
    let (lead, p) = (66150, project::open(&g.0).unwrap().unwrap_or_else(|e| panic!("{}", project::diags(&e))));
    assert!(read("wav/plain.wav") == sound::wav(&sound::sound(&p.p.sounds[0].shape)) && read("wav/m.wav") == sound::wav(&sound::music(&p.p.musics[0])));
    for (i, name) in ["plain", "near", "far", "pick"].into_iter().enumerate() {
        let (wav, sides) = (read(&format!("wav/{name}.wav")), 1 + (i > 0) as usize);
        assert!(wav[22] as usize == sides && wav[44..44 + lead * 2 * sides].iter().all(|b| *b == 0), "{name}");
        assert!(i == 0 || wav == sound::wav_wide(&sound::listen(&p.p.sounds[i].shape)), "{name}");
    }
    let text = String::from_utf8(out.stdout).unwrap();
    let far: serde_json::Value = serde_json::from_str(text.lines().find_map(|l| l.strip_prefix("far  ")).unwrap()).unwrap();
    assert!(far["tail_ms"].as_i64().unwrap() > 500 && far["clipped"] == 0 && far["dc_percent"].as_f64().unwrap().abs() < 0.2 && text.contains("사람이 들어야"), "{far}");

    // 준비된 소리는 게임이 없어도 된다
    let out = run(&["--presets", "-o", "listen"]);
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let want = sound::audition();
    assert!(want.iter().all(|(name, data)| read(&format!("listen/{name}")) == *data) && want.len() == 37);
    let guide = g.0.join("listen").join(sound::GUIDE);
    std::fs::write(&guide, "\u{feff}moru: 동전이 더 낫다").unwrap();
    let out = run(&["--presets", "-o", "listen"]);
    assert!(out.status.success() && String::from_utf8_lossy(&out.stdout).contains("그대로 두었습니다") && std::fs::read_to_string(&guide).unwrap().ends_with("동전이 더 낫다"));
    std::fs::write(g.0.join("listen/blind.wav"), "일기").unwrap();
    assert!(!run(&["--presets", "-o", "listen"]).status.success() && read("listen/blind.wav") == "일기".as_bytes());
}

/// 설계 안내서에 적은 선언이 엔진의 표와 표본까지 같은가. 문서는 저절로 고쳐지지 않는다
#[test]
fn the_design_guide_is_true() {
    let doc = include_str!("../docs/SOUND_DESIGN_GUIDE.md").replace("\r\n", "\n");
    let blocks: Vec<&str> = doc.split("\n```\n").skip(1).step_by(2).collect();
    assert_eq!(blocks.len(), 11);
    let load = |s: &str| load(&format!("{s} tick {{ }}")).unwrap_or_else(|e| panic!("{s}: {e:?}")).sounds;
    for (i, ((name, want), block)) in PRESETS.iter().zip(&blocks).enumerate() {
        let got = &load(block)[0];
        let (a, b) = (sound::render(&got.shape), sound::render(want));
        assert!(got.name == name.to_lowercase() && a.mid == b.mid && a.side == b.side, "{name}");
        assert_eq!((got.shape.reverb, got.shape.wet, got.shape.priority), (want.reverb, want.wet, want.priority), "{name}");
        // 글로 적은 층의 수와 길이도
        let text = doc.split(&format!("### {}. {name}:", i + 1)).nth(1).unwrap().split("```").next().unwrap();
        let layers = 1 + want.layers.iter().flatten().count();
        assert!(text.contains(&format!("| 레이어 | {layers}: ")) && text.contains(&format!("| 길이 | {}ms", want.ms)), "{name}");
    }
    let old = load(blocks[10]);
    assert!(old.len() == 10 && old.iter().zip(&CLASSIC).all(|(got, (name, want))| got.name == name.to_lowercase() && got.shape == *want));
}

// ── 섞기 ──

const TUNE: &str = "music calm { square: \"C4 E4 G4 -\", volume: 60 } music fast { tempo: 200, triangle: \"C5 . E5 .\", volume: 60 }";

fn mixer(src: &str) -> Mixer {
    let p = load(&format!("{src} tick {{ }}")).unwrap_or_else(|e| panic!("{src}: {e:?}"));
    Mixer::new(&p.sounds, &p.musics)
}
fn take(m: &mut Mixer, n: usize) -> Vec<i16> {
    let mut v = vec![0; n];
    m.fill(&mut v);
    v
}
fn quiet(v: &[i16]) -> bool {
    v.iter().all(|x| *x == 0)
}
/// 음량이 옮겨 가는 데 걸리는 표본. 그 뒤로는 말한 음량 그대로다
const SETTLE: usize = 220;

#[test]
fn volumes_are_independent_and_exact() {
    let game = format!("{TUNE} sound beep {{ wave: Square, ms: 2000, sustain: 1900, volume: 70 }}");
    let only = |sounds: &[u16], tune: Option<u16>, volume: [i64; 3]| {
        let mut m = mixer(&game);
        m.tick(sounds, tune, volume);
        take(&mut m, 30_000)
    };
    let full = [100; 3];
    let (song, beep) = (only(&[], Some(0), full), only(&[0], None, full));
    assert!(!quiet(&song) && !quiet(&beep));
    let p = load(&format!("{game} tick {{ }}")).unwrap();
    assert!(song[..] == sound::music(&p.musics[0]).iter().cycle().take(30_000).copied().collect::<Vec<_>>()[..], "음량 100 이면 파형 그대로다");
    assert!(beep[..] == sound::sound(&p.sounds[0].shape)[..30_000]);
    // 함께 울리면 더한 것이다
    let sum = |a: i64, b: i64| -> Vec<i16> { song.iter().zip(&beep).map(|(x, y)| ((*x as i64 * a + *y as i64 * b) / 10_000) as i16).collect() };
    assert!(only(&[0], Some(0), full) == sum(10_000, 10_000));
    // 저마다 제 것만 줄인다. 전체는 둘 다 줄인다
    for (v, a, b) in [([100, 0, 100], 0, 10_000), ([100, 100, 0], 10_000, 0), ([100, 37, 81], 3700, 8100), ([50, 100, 100], 5000, 5000), ([50, 30, 80], 1500, 4000)] {
        assert!(only(&[0], Some(0), v) == sum(a, b), "{v:?}");
    }
    assert!(quiet(&only(&[0], Some(0), [0, 100, 100])));
    // 범위 밖의 음량은 끝으로 본다
    assert!(only(&[0], Some(0), [500, 100, -3]) == sum(10_000, 0));
}

#[test]
fn turning_the_volume_does_not_restart_the_music() {
    let mut a = mixer(TUNE);
    let mut b = mixer(TUNE);
    let one = sound::music(&load(&format!("{TUNE} tick {{ }}")).unwrap().musics[0]).len();
    a.tick(&[], Some(0), [100; 3]);
    b.tick(&[], Some(0), [100; 3]);
    let (mut x, mut y) = (vec![], vec![]);
    // 음악 음량을 0 으로 내렸다가 되돌려도, 그대로 둔 것과 같은 자리를 연주하고 있다
    for t in 0..240 {
        let v = if (30..90).contains(&t) { 0 } else { 100 };
        a.tick(&[], Some(0), [100, v, 100]);
        b.tick(&[], Some(0), [100; 3]);
        x.extend(take(&mut a, 735));
        y.extend(take(&mut b, 735));
    }
    assert!(x.len() > 5 * one, "여러 바퀴를 돌았다");
    assert!(x[..30 * 735] == y[..30 * 735] && x[90 * 735 + SETTLE..] == y[90 * 735 + SETTLE..]);
    assert!(quiet(&x[30 * 735 + SETTLE..90 * 735]));
    // 되풀이는 빈틈이 없다: 한 바퀴 뒤가 처음과 같다
    assert!(y[..one] == y[one..2 * one] && y[..one] == y[4 * one..5 * one]);
    // 바뀌는 동안에도 딱 소리가 없다: 이웃한 표본의 차이가 본디 음악의 것보다 커지지 않는다
    let step = |v: &[i16]| v.windows(2).map(|w| (w[1] as i32 - w[0] as i32).abs()).max().unwrap();
    assert!(step(&x) <= step(&y) + 40, "{} {}", step(&x), step(&y));
    // 다른 음악은 처음부터, 멈추면 곧 조용하다
    a.tick(&[], Some(1), [100; 3]);
    let v = take(&mut a, 5000);
    let fast = sound::music(&load(&format!("{TUNE} tick {{ }}")).unwrap().musics[1]);
    assert!(v[132..] == fast[132..5000]);
    a.tick(&[], None, [100; 3]);
    assert!(quiet(&take(&mut a, 5000)[132..]));
}

/// 몇 표본씩 꺼내든, 다시 돌리든 같은 소리다. 아무리 많이 겹쳐도 넘치지 않는다
#[test]
fn mixing_is_deterministic_and_never_overflows() {
    let sounds: String = (0..12).map(|i| format!("sound s{i} {{ preset: {}, volume: 100, priority: {} }} ", PRESETS[i % 10].0, i % 10)).collect();
    let game = format!("{TUNE} {sounds}");
    let run = |sizes: &[usize]| {
        let mut m = mixer(&game);
        let mut r = Rng(5);
        let (mut out, mut k) = (vec![], 0);
        for t in 0..300 {
            let n = r.below(5) as usize;
            let v: Vec<u16> = (0..n).map(|_| r.below(12) as u16).collect();
            m.tick(&v, [None, Some(0), Some(1)][t / 40 % 3], [100, r.below(101) as i64, 100]);
            let mut left = 735;
            while left > 0 {
                let n = sizes[k % sizes.len()].min(left);
                k += 1;
                left -= n;
                out.extend(take(&mut m, n));
            }
        }
        (out, m.tally)
    };
    let (a, tally) = run(&[735]);
    for sizes in [&[1usize][..], &[512], &[7, 300, 1, 64]] {
        let (b, t) = run(sizes);
        assert!(a == b && t == tally, "{sizes:?}");
    }
    let most = a.iter().map(|x| x.unsigned_abs()).max().unwrap();
    assert!(most > 24_000 && most < 32_767, "{most}: 눌러 담는 곳까지 갔지만 끝에 닿지는 않았다");
    assert!(tally.most as usize == VOICES && tally.cut > 20 && tally.refused > 5 && tally.merged > 5, "{tally:?}");
}

/// 가장 바쁜 순간: 여덟 자리가 모두 여덟 층짜리이고, 네 곳이 모두 가장 세게 되울리고, 사라지는 것들과 음악까지 겹친다
fn busiest(wide: bool) -> (Vec<i16>, Mixer) {
    let layers = "layer { wave: Noise, volume: 200, sustain: 3000, resonance: 100, low_pass: 200, sweep: 19000 } ".repeat(LAYERS);
    let one = |i: i64| {
        let (hz, pan, place) = (40 + i * 300, i * 18 - 99, ["Room", "Hall", "Cave", "Echo"][i as usize % 4]);
        format!("sound s{i} {{ wave: Square, freq: {hz}, ms: 3000, sustain: 2900, volume: 100, pan: {pan}, reverb: {place}, wet: 100 {layers} }} ")
    };
    let mut m = mixer(&format!("{TUNE} {}", (0..12).map(one).collect::<String>()));
    let n = if wide { 1470 } else { 735 };
    let mut out = vec![0; 240 * n];
    for (t, out) in out.chunks_mut(n).enumerate() {
        // 틱마다 새 소리가 옛 소리를 뺏는다: 사라지는 것까지 열 넘게 함께 울린다
        m.tick_at(&[t as u16 % 12, (t as u16 * 5 + 1) % 12], &[-100, 100], Some(0), [100; 3]);
        if wide {
            m.wide(out);
        } else {
            m.fill(out);
        }
    }
    (out, m)
}

/// 넘치지 않고, 기억을 더 쓰지 않고, 그치면 멎는다
#[test]
fn the_busiest_moment_is_safe() {
    for wide in [false, true] {
        let (out, mut m) = busiest(wide);
        let most = out.iter().map(|x| x.unsigned_abs()).max().unwrap();
        assert!(most > 30_000 && most < 32_767 && m.tally.most as usize == VOICES && m.tally.cut > 200, "{most} {:?}", m.tally);
        // 되울리는 곳은 소리마다가 아니라 넷뿐이다
        let bytes = m.bytes();
        assert!(bytes[1] > 200_000 && bytes[1] < 300_000, "{bytes:?}");
        m.tick(&[], None, [100; 3]);
        let mut rest = vec![0; 44_100 * 2];
        (0..12).for_each(|_| m.wide(&mut rest));
        assert!(m.still() && quiet(&rest) && m.bytes() == bytes);
    }
}

/// 섞은 소리도 어느 컴퓨터에서나 표본까지 같다
#[test]
fn mixing_is_pinned() {
    let hash = |wide| busiest(wide).0.iter().fold(0xcbf29ce484222325u64, |h, x| (h ^ *x as u16 as u64).wrapping_mul(0x100000001b3));
    assert_eq!([false, true].map(hash), [1423307340613367898, 15366983839144838024]);
}

/// 자리가 모자랄 때 누가 남는가
#[test]
fn voices_are_shared_by_the_written_rule() {
    let names = ["low", "mid", "mid2", "high", "a", "b", "c", "d", "e", "f"];
    let rank = [1, 5, 5, 9, 5, 5, 5, 5, 5, 5];
    let game: String = names.iter().zip(rank).map(|(n, r)| format!("sound {n} {{ wave: Square, ms: 1000, sustain: 900, priority: {r} }} ")).collect();
    let id = |n: &str| names.iter().position(|x| *x == n).unwrap() as u16;
    let start = |all: &[&str]| {
        let mut m = mixer(&game);
        for n in all {
            m.tick(&[id(n)], None, [100; 3]);
            take(&mut m, 200);
        }
        m
    };
    // 같은 틱의 같은 소리는 하나다
    let mut m = mixer(&game);
    m.tick(&[1, 1, 1, 1], None, [100; 3]);
    assert!(m.busy() == 1 && m.tally.merged == 3 && take(&mut m, 5000).iter().all(|x| x.unsigned_abs() < 4000), "겹쳐서 커지지 않는다");
    // 같은 소리는 셋까지
    let m = start(&["mid"; 10]);
    assert!(m.busy() == SAME && m.tally.cut == 7 && m.tally.refused == 0);
    // 여덟이 차면 덜 중요한 것을 뺏고, 그다음은 가장 오래된 것을 뺏는다
    let full = ["mid", "low", "high", "a", "b", "c", "d", "e"];
    let mut m = start(&full);
    assert!(m.busy() == VOICES && m.tally.cut == 0);
    m.tick(&[id("f")], None, [100; 3]);
    assert_eq!(m.playing(), [1, 3, 4, 5, 6, 7, 8, 9], "low 가 나간다");
    m.tick(&[id("mid2")], None, [100; 3]);
    assert_eq!(m.playing(), [3, 4, 5, 6, 7, 8, 9, 2], "가장 오래된 mid 가 나간다");
    // 모두 더 중요하면 새 소리가 울리지 않는다
    let before = m.tally;
    m.tick(&[id("low")], None, [100; 3]);
    assert!(m.playing() == [3, 4, 5, 6, 7, 8, 9, 2] && m.tally.refused == before.refused + 1 && m.tally.cut == before.cut);
    // 뺏긴 소리는 딱 끊기지 않고 3밀리초에 걸쳐 사라지고, 음악은 언제나 남는다
    let mut m = mixer(&format!("{game} {TUNE}"));
    (0..60).for_each(|i| {
        m.tick(&[i % 10], Some(0), [100, 100, 0]);
        take(&mut m, 100);
    });
    assert!(!quiet(&take(&mut m, 5000)));
    // 소리 없이 셈만 해도 같은 소리가 남는다
    let p = load(&format!("{game} tick {{ }}")).unwrap();
    let (mut a, mut b) = (Mixer::new(&p.sounds, &[]), Mixer::plan(&p.sounds));
    let mut r = Rng(9);
    for t in 0..500 {
        let v: Vec<u16> = (0..r.below(3)).map(|_| r.below(10) as u16).collect();
        a.tick(&v, None, [100; 3]);
        b.tick(&v, None, [100; 3]);
        assert_eq!((a.playing(), a.tally), (b.playing(), b.tally), "{t}");
        take(&mut a, 735);
        b.skip(735);
    }
    assert!(a.tally.cut > 10);
}

// ── 되울림 ──

/// 되울림은 본디 소리에 더해질 뿐이고, 자리를 쓰지 않고, 소리가 끝난 뒤에도 이어지다 완전히 멎는다
#[test]
fn reverb_is_added_beside_the_sound() {
    let dry = "wave: Square, freq: 600, ms: 150, volume: 60";
    let play = |body: &str, volume: i64| {
        let mut m = mixer(&format!("sound s {{ {body} }}"));
        m.tick(&[0], None, [100, 100, volume]);
        (take(&mut m, 300_000), m)
    };
    let (a, _) = play(dry, 100);
    let mut ends = vec![];
    for place in ["Room", "Hall", "Cave", "Echo"] {
        let (b, m) = play(&format!("{dry}, reverb: {place}, wet: 50"), 100);
        // 처음 몇 밀리초는 본디 소리뿐이다
        assert!(a[..400] == b[..400] && a != b, "{place}");
        let tail = b.iter().rposition(|x| *x != 0).unwrap();
        ends.push(tail);
        assert!(m.still() && m.busy() == 0 && tail > 6615 + 4000, "{place} {tail}");
        // 두 배로 흘려 넣으면 두 배로 되울린다
        let (c, _) = play(&format!("{dry}, reverb: {place}, wet: 100"), 100);
        assert!(a.iter().zip(&b).zip(&c).all(|((a, b), c)| ((*c as i32 - *a as i32) - 2 * (*b as i32 - *a as i32)).abs() <= 6), "{place}");
        // 효과음의 음량은 되울림까지 함께 줄인다
        let (d, _) = play(&format!("{dry}, reverb: {place}, wet: 50"), 50);
        assert!(b.iter().zip(&d).all(|(b, d)| (*b as i32 / 2 - *d as i32).abs() <= 1) && quiet(&play(&format!("{dry}, reverb: {place}"), 0).0));
    }
    assert!(ends[0] < ends[1] && ends[1] < ends[2], "방 < 홀 < 동굴 {ends:?}");
    // wet 0 이거나 Dry 이면 없는 것과 같다. 곳만 적으면 들릴 만큼은 되울린다
    for body in ["reverb: Hall, wet: 0", "reverb: Dry"] {
        assert!(play(&format!("{dry}, {body}"), 100).0 == a);
    }
    assert!(shape("reverb: Hall").wet == 30 && shape("reverb: Hall, wet: 5").wet == 5 && shape("preset: Coin, reverb: Dry").wet == 0);
    assert_eq!((errors("wet: 20"), errors("reverb: Attic"), errors("reverb: Room, wet: 101")), (vec!["E013".into()], vec!["E010".into()], vec!["E013".into()]));

    // 되울리는 동안에도 자리는 비어 있고, 자리 뺏기는 되울림이 없을 때와 같다
    let names: String = (0..10).map(|i| format!("sound s{i} {{ ms: {}, reverb: {}, wet: 80, priority: {} }} ", 100 + i * 40, ["Room", "Cave", "Hall"][i % 3], i % 4)).collect();
    let (mut wet, mut plain) = (mixer(&names), mixer(&names.replace("wet: 80", "wet: 0")));
    let plan = load(&format!("{names} tick {{ }}")).unwrap();
    let mut plan = Mixer::plan(&plan.sounds);
    let mut r = Rng(21);
    for t in 0..400 {
        let v: Vec<u16> = (0..r.below(4)).map(|_| r.below(10) as u16).collect();
        for m in [&mut wet, &mut plain, &mut plan] {
            m.tick(&v, None, [100; 3]);
        }
        assert!(wet.playing() == plain.playing() && wet.tally == plain.tally && plan.tally == wet.tally, "{t}");
        take(&mut wet, 735);
        take(&mut plain, 735);
        plan.skip(735);
    }
    assert!(wet.tally.cut > 20 && !wet.still());
}

/// 되울리는 소리도 몇 표본씩 꺼내든 같고, 만들지 않고 지나가도 그 뒤가 같다. 쉬는 곳은 셈하지 않는다
#[test]
fn reverb_does_not_depend_on_how_it_is_read() {
    let game = "sound a { preset: Hit, reverb: Cave, wet: 100 } sound b { preset: Coin, reverb: Room, wet: 100 } sound c { ms: 60, reverb: Echo }";
    let run = |sizes: &[usize], skip: std::ops::Range<usize>| {
        let mut m = mixer(game);
        let mut out = vec![];
        for t in 0..300 {
            m.tick(if t < 200 && t % 7 == 0 { &[0, 1, 2][t / 7 % 3..t / 7 % 3 + 1] } else { &[] }, None, [100; 3]);
            let mut left = 735;
            for n in sizes.iter().cycle() {
                let n = left.min(*n);
                if skip.contains(&t) {
                    m.skip(n);
                    out.extend(vec![0; n]);
                } else {
                    out.extend(take(&mut m, n));
                }
                left -= n;
                if left == 0 {
                    break;
                }
            }
        }
        out
    };
    let all = run(&[735], 0..0);
    assert!(run(&[1], 0..0) == all && run(&[13, 512, 99], 0..0) == all);
    for skip in [0..1, 5..60, 100..290] {
        let some = run(&[500], skip.clone());
        assert!(some[..skip.start * 735] == all[..skip.start * 735] && some[skip.end * 735..] == all[skip.end * 735..], "{skip:?}");
    }
    assert!(all[280 * 735..].iter().any(|x| *x != 0), "동굴이 아직 울린다");
}

// ── 좌우 ──

/// 다음 n 표본의 왼쪽과 오른쪽
fn ears(m: &mut Mixer, n: usize) -> (Vec<i16>, Vec<i16>) {
    let mut v = vec![0; n * 2];
    m.wide(&mut v);
    (v.iter().step_by(2).copied().collect(), v.iter().skip(1).step_by(2).copied().collect())
}

/// 왼쪽 = 가운데 - 치우침, 오른쪽 = 가운데 + 치우침. 스피커 하나로 들으면 자리와 상관없이 같다
#[test]
fn sounds_come_from_where_they_are_put() {
    const N: usize = 9000;
    let one = |body: &str, pan: i64| {
        let game = format!("sound s {{ wave: Saw, freq: 300, ms: 200, volume: 80, {body} }}");
        let (mut a, mut b) = (mixer(&game), mixer(&game));
        a.tick_at(&[0], &[pan], None, [100; 3]);
        b.tick_at(&[0], &[pan], None, [100; 3]);
        (ears(&mut a, N), take(&mut b, N))
    };
    let loud = |v: &[i16]| v.iter().map(|x| x.unsigned_abs()).max().unwrap() as i64;
    let ((l, r), mono) = one("", 0);
    assert!(l == mono && r == mono && !quiet(&mono), "적지 않으면 가운데이고, 두 귀가 같다");
    // 자리를 틀 때 적든 소리에 적든 같다
    for (pan, left, right) in [(-100, 200, 0), (-50, 150, 50), (-7, 107, 93), (25, 75, 125), (100, 0, 200)] {
        let ((l, r), same) = one("", pan);
        assert!(same == mono, "{pan}: 스피커 하나로는 달라지지 않는다");
        for ((l, r), m) in l.iter().zip(&r).zip(&mono) {
            let m = *m as i64;
            assert!((*l as i64 * 100 - m * left).abs() <= 100 && (*r as i64 * 100 - m * right).abs() <= 100, "{pan} {l} {r} {m}");
        }
        assert!((loud(&l) * 100 - loud(&mono) * left).abs() < 200 && l != r);
        let ((l2, r2), _) = one(&format!("pan: {pan}"), 0);
        assert!(l2.iter().chain(&r2).zip(l.iter().chain(&r)).all(|(a, b)| (a - b).abs() <= 1), "{pan}");
        // 왼쪽과 오른쪽을 바꾸면 귀만 바뀐다
        let ((l3, r3), _) = one("", -pan);
        assert!(l3 == r && r3 == l);
    }
    // 범위 밖은 끝으로 본다
    assert!(one("", 900).0 == one("", 100).0);
    // 층마다 자리가 다르면 저마다 제자리에서 난다
    let ((l, r), _) = one("layer { wave: Sine, freq: 2000, sustain: 100, pan: -100 } layer { wave: Sine, freq: 3100, sustain: 100, pan: 100 }", 0);
    let power = |v: &[i16], f: f64| {
        let w = f / 44100.0 * std::f64::consts::TAU;
        let (a, b) = v.iter().enumerate().fold((0.0, 0.0), |(a, b), (i, x)| (a + *x as f64 * (w * i as f64).cos(), b + *x as f64 * (w * i as f64).sin()));
        (a * a + b * b).sqrt()
    };
    assert!(power(&l, 2000.0) > 20.0 * power(&r, 2000.0) && power(&r, 3100.0) > 20.0 * power(&l, 3100.0));
    // 자리를 뺏겨 사라지는 동안에도 제자리에 있다: 오른쪽 끝의 소리는 왼쪽에서 한 번도 들리지 않는다
    let mut m = mixer("sound s { wave: Saw, freq: 300, ms: 1000, sustain: 900, pan: 100 }");
    for _ in 0..8 {
        m.tick(&[0], None, [100; 3]);
        let (l, r) = ears(&mut m, 500);
        assert!(quiet(&l) && loud(&r) > 1000);
    }
    assert_eq!(m.tally.cut, 5);
    // 같은 틱에 같은 소리가 양쪽에서 나면 하나로 치고 그 가운데에서 난다. 순서는 상관없다
    let both = |pans: &[i64]| {
        let mut m = mixer("sound s { wave: Saw, ms: 200 } sound t { ms: 50 }");
        m.tick_at(&vec![0; pans.len()], pans, None, [100; 3]);
        (ears(&mut m, N), m.tally.started)
    };
    assert!(both(&[-80, 80]) == both(&[0]) && both(&[-80, 20, 90]) == both(&[90, -80, 20]) && both(&[-80, 20, 90]) == both(&[10]));
}

/// 울림과 음악과 음량이 함께 있어도 한 줄로 들은 것은 두 귀의 평균이고, 몇 표본씩 꺼내든 같다
#[test]
fn one_speaker_hears_the_middle_of_two() {
    let game = format!(
        "{TUNE} sound a {{ preset: Laser, pan: -60, reverb: Hall, wet: 40 }} sound b {{ preset: Hit, layer {{ freq: 900, pan: 80, ms: 60 }} }} sound c {{ ms: 300, volume: 20, reverb: Echo }}"
    );
    let run = |size: usize, wide: bool| {
        let mut m = mixer(&game);
        let mut out = vec![];
        for t in 0..200i64 {
            let v: &[u16] = [&[0u16][..], &[], &[1], &[2, 1], &[]][t as usize % 5];
            m.tick_at(v, &[t % 201 - 100, 30], Some(0), [100, 40, 100 - t % 60]);
            let mut left = 735;
            while left > 0 {
                let n = size.min(left);
                left -= n;
                if wide {
                    let (l, r) = ears(&mut m, n);
                    out.extend(l.into_iter().zip(r));
                } else {
                    out.extend(take(&mut m, n).into_iter().map(|x| (x, x)));
                }
            }
        }
        out
    };
    let (two, one) = (run(735, true), run(735, false));
    assert!(two == run(100, true) && two == run(1, true));
    assert!(two.iter().any(|(l, r)| (l - r).abs() > 500));
    for ((l, r), (m, _)) in two.iter().zip(&one) {
        let far = l.unsigned_abs().max(r.unsigned_abs());
        assert!(far > 24_000 || ((*l as i32 + *r as i32) / 2 - *m as i32).abs() <= 1, "{l} {r} {m}");
    }
}

const WHERE: &str = "game \"자리\" { screen 200 64 }
state { x: int[0 to 199] = 0  pan: int[0 to 9] = 3 }
sound boom { preset: Explosion }
music calm { square: \"C4\" }
system s writes x, pan {
  x = min(x + 1, 199)
  if pressed(Key.A) { play boom pan x - 100 }
  if pressed(Key.B) { play boom pan -40  play boom }
  if pressed(Key.Start) {
    play boom
    pan = 4
  }
}
tick { s }
draw { rect(x, 1, 2, 2, #white) }";

/// 자리는 게임의 상태에서 셈한다. 벗어나지 않는지는 증명하고, pan 이라는 이름을 쓰던 게임도 그대로다
#[test]
fn a_game_says_where_a_sound_is() {
    let g = Game::new(WHERE);
    g.proved();
    let mut s = g.open();
    s.play(&Trace::parse(1, "_*29, A*1, _*9, B*1, Start*1").unwrap(), None, &[], &[]).unwrap();
    let e = watch::events(&s, None, None, &["sound boom".into()], 9).unwrap();
    let e: Vec<(i64, Option<i64>)> = e["events"].as_array().unwrap().iter().map(|e| (e["tick"].as_i64().unwrap(), e["to"]["pan"].as_i64())).collect();
    assert_eq!(e, [(30, Some(-70)), (40, Some(-40)), (40, None), (41, None)]);
    assert_eq!(s.look(&["pan".into()]).unwrap()["pan"], 4);
    // 그 자리가 소리마다 하나씩 그대로 믹서로 간다. 지난 틱의 것은 남지 않는다
    let c = compile(&project::open(&g.0).unwrap().unwrap_or_else(|e| panic!("{}", project::diags(&e))).p, true);
    let mut vm = Vm::new(&c, 1, true);
    vm.begin().unwrap();
    let mut heard = vec![];
    for (t, i) in Trace::parse(1, "_*29, A*1, _*9, B*1, Start*1, _*5").unwrap().inputs().enumerate() {
        vm.tick(i).unwrap();
        heard.extend((!vm.sounds.is_empty() || !vm.pans.is_empty()).then(|| (t + 1, vm.sounds.clone(), vm.pans.clone())));
    }
    assert_eq!(heard, [(30, vec![0], vec![-70]), (40, vec![0, 0], vec![-40, 0]), (41, vec![0], vec![0])]);
    // 화면 밖까지 가면 증명되지 않는다
    let bad = Game::new(&WHERE.replace("pan x - 100", "pan x - 90"));
    let p = project::open(&bad.0).unwrap().unwrap_or_else(|e| panic!("{}", project::diags(&e)));
    let v = project::verify(&p, Level::Fast);
    assert!(!v.ok() && v.text(&p.p).contains("V01"), "{}", v.text(&p.p));
    for (play, code) in [("play boom pan 101", "E013"), ("play boom pan true", "E015"), ("play calm pan 3", "E019"), ("play x pan 3", "E016"), ("play nope pan 3", "E010")] {
        let (_, p) = check::load(&[("game.moru".into(), WHERE.replace("play boom pan x - 100", play), false)], &Default::default());
        assert_eq!(p.err().unwrap().iter().map(|d| d.code).collect::<Vec<_>>(), [code], "{play}");
    }
}

// ── 게임 속의 음량 ──

const MENU: &str = "game \"음량\" { screen 64 64 }
enum Where { Menu, Play }
save { loud: int[0 to 10] = 7 }
state { mode: Where = Where.Menu  mute: bool = false }
music theme { square: \"C4 E4\" }
sound ok { preset: Confirm }
mixer { master: if mute then 0 else 100, music: loud * 10, sfx: if mode == Where.Menu then 40 else 90 }
system menu writes loud, mute, mode {
  play theme
  if pressed(Key.Up) { loud = min(loud + 1, 10)  play ok }
  if pressed(Key.Down) { loud = max(loud - 1, 0)  play ok }
  if pressed(Key.B) { mute = not mute }
  if pressed(Key.Start) { mode = Where.Play }
}
tick { menu }
draw { rect(4, 4, loud * 5, 4, #white) }";

#[test]
fn volume_follows_the_game_state() {
    let g = Game::new(MENU);
    let mut s = g.open();
    let mix = |s: &Session| {
        let v = s.look(&["mixer".into()]).unwrap()["mixer"].clone();
        ["master", "music", "sfx"].map(|k| v[k].as_i64().unwrap())
    };
    // 켠 직후에도, 저장된 값으로 켜도, 값을 바꿔 넣어도 식 그대로다
    assert_eq!(mix(&s), [100, 70, 40]);
    assert_eq!(mix(&Session::open(&g.0, Setup { save: "loud=2".into(), ..Setup::default() }).unwrap()), [100, 20, 40]);
    assert_eq!(mix(&Session::open(&g.0, Setup { set: "loud=3, mode=Play, mute=true".into(), ..Setup::default() }).unwrap()), [0, 30, 90]);
    // 바뀐 틱에 바로 따라간다
    let go = |s: &mut Session, t: &str| s.play(&Trace::parse(1, t).unwrap(), None, &[], &[]).unwrap();
    let v = go(&mut s, "Down*1, _*1, Down*1, Start*1");
    assert_eq!(mix(&s), [100, 50, 90]);
    assert_eq!(v["changed"]["mixer"], serde_json::json!([{ "master": 100, "music": 70, "sfx": 40 }, { "master": 100, "music": 50, "sfx": 90 }]));
    go(&mut s, "B*1");
    assert_eq!(mix(&s), [0, 50, 90]);
    // 되감으면 음량도 돌아간다
    s.goto(1).unwrap();
    assert_eq!(mix(&s), [100, 60, 40]);
    s.goto(5).unwrap();
    assert_eq!(mix(&s), [0, 50, 90]);
    // 언제 왜 바뀌었는지 물을 수 있고, 음악은 다시 틀지 않았다
    let e = watch::events(&s, Some(0), None, &["volume music".into(), "music theme".into()], 50).unwrap();
    let e: Vec<(i64, &str, i64)> = e["events"].as_array().unwrap().iter().map(|e| (e["tick"].as_i64().unwrap(), e["what"].as_str().unwrap(), e["to"].as_i64().unwrap_or(-1))).collect();
    assert_eq!(e, [(1, "music theme", -1), (1, "volume music", 60), (3, "volume music", 50)]);
    // 음량도 증명한다
    g.proved();
    let bad = Game::new(&MENU.replace("loud * 10", "loud * 11"));
    let p = project::open(&bad.0).unwrap().unwrap_or_else(|e| panic!("{}", project::diags(&e)));
    let v = project::verify(&p, Level::Fast);
    assert!(!v.ok() && v.text(&p.p).contains("V01"), "{}", v.text(&p.p));
}

#[test]
fn wrong_mixers_are_explained() {
    let with = |m: &str| load(&format!("state {{ n: int[0 to 9] = 0 }} {m} system s writes n {{ n = 1 }} tick {{ s }}")).err().unwrap_or_default();
    assert!(with("mixer { music: n * 10 }").is_empty() && with("mixer { }").is_empty());
    for (m, code) in [
        ("mixer { voice: 3 }", "E010"),
        ("mixer { sfx: 1, sfx: 2 }", "E011"),
        ("mixer { sfx: 1 } mixer { music: 1 }", "E011"),
        ("mixer { sfx: true }", "E015"),
        ("mixer { sfx: rand(0 to 9) }", "E019"),
        ("mixer { sfx: nope }", "E010"),
        ("mixer { 3: 4 }", "E002"),
    ] {
        assert_eq!(with(m), [code], "{m}");
    }
    // mixer 라는 이름을 쓰던 게임은 그대로 돈다
    assert!(load("state { mixer: int[0 to 9] = 0 } system s writes mixer { mixer = 1 } tick { s }").is_ok());
}

/// 소리를 만들지 않고 지나가도 (장치가 없거나 잃었을 때) 시간은 흐른다: 그 뒤는 줄곧 만들던 것과 같다
#[test]
fn skipping_keeps_time() {
    let p = load("sound boom { preset: Explosion } sound ok { preset: Confirm } music theme { tempo: 200, square: \"C4 E4 G4 A4 | B4 G4 E4 D4\" } tick { }").unwrap();
    for n in [1usize, 700, 5_000, 40_000, 150_000] {
        let [mut a, mut b] = [0; 2].map(|_| sound::Mixer::new(&p.sounds, &p.musics));
        for m in [&mut a, &mut b] {
            m.tick(&[0, 1], Some(0), [100, 60, 80]);
        }
        a.fill(&mut vec![0; n]);
        b.skip(n);
        assert_eq!(a.playing(), b.playing(), "{n}");
        let [mut x, mut y] = [0; 2].map(|_| vec![0; 3_000]);
        a.fill(&mut x);
        b.fill(&mut y);
        assert!(x == y && x.iter().any(|v| *v != 0), "{n}");
    }
}

/// AI 가 소리에 대해 물을 수 있는 것: 선언, 파형을 잰 수, 틀었다는 기록, 음량. 들었다고는 하지 않는다
#[test]
fn an_ai_can_ask_what_was_played() {
    let g = Game::new(
        "game \"소리\" { screen 64 64 } state { loud: int[0 to 10] = 5 } sound coin { preset: Coin } sound spam { preset: Explosion, ms: 900 } sound bare { freq: 300 }
         music theme { tempo: 120, volume: 30, square: \"C4 E4\" } mixer { music: loud * 10, sfx: loud * 8 }
         system s writes loud { if pressed(Key.A) { play coin } if held(Key.B) { play spam } if pressed(Key.Start) { play theme } if pressed(Key.Up) { loud = 10 } }
         tick { s } draw { rect(loud, 1, 9, 9, #white) }",
    );
    let mut s = g.open();
    s.play(&Trace::parse(1, "Start*1, A*1, _*9, A*1, Up*1, _*9").unwrap(), None, &[], &[]).unwrap();
    let ask = |s: &Session, w: &str| watch::inspect(s, Some(w), None).unwrap();
    for w in ["coin", "sound coin"] {
        let v = ask(&s, w);
        assert!(v["played_in_last_600_ticks"] == 2 && v["latest"][1]["tick"] == 12 && v["volume_now"]["percent"] == 80, "{v}");
        assert!(v["declared"]["freq"] == 988 && v["waveform"]["ms"] == 420 && (v["waveform"]["ends_hz"].as_i64().unwrap() - 1319).abs() < 40, "{v}");
        assert!(v["note"].as_str().unwrap().contains("알 수 없다"));
    }
    // 층과 새 값은 적은 것만 보인다. 옛 열쇠만 쓴 소리는 예전 그대로 열여섯이다
    let v = ask(&s, "coin");
    assert!(v["declared"]["reverb"] == "Room" && v["declared"].get("grain").is_none() && v["waveform"]["tail_ms"].as_i64().unwrap() > 50, "{v}");
    assert!(v["declared"]["layers"].as_array().unwrap().len() == 6 && v["declared"]["layers"][1] == serde_json::json!({ "ms": 70, "volume": 110, "pitch": 276, "wave": "Sine", "curve": 3 }), "{v}");
    assert!(ask(&s, "bare")["declared"].as_object().unwrap().len() == 16);
    let v = ask(&s, "music theme");
    assert!(v["playing_now"] == true && v["declared"]["voices"] == serde_json::json!(["square"]) && v["volume_now"]["percent"] == 100, "{v}");
    s.goto(0).unwrap();
    assert!(ask(&s, "theme")["playing_now"] == false && ask(&s, "coin")["played_in_last_600_ticks"] == 0);
    s.goto(22).unwrap();
    let v = ask(&s, "mixer");
    assert!(
        v["now"] == serde_json::json!({ "master": 100, "music": 100, "sfx": 80 }) && v["latest"].as_array().unwrap().len() == 2 && v["latest"][0]["what"].as_str().unwrap().starts_with("volume"),
        "{v}"
    );
    // 드문드문 트는 게임에는 할 말이 없다
    let v = watch::metrics(&s, None, None, &Default::default()).unwrap();
    assert!(v["engine"]["mixing"] == serde_json::json!({ "started": 2, "most_at_once": 2, "same_tick_merged": 0, "cut_short": 0, "had_no_room": 0, "room": 8 }), "{v}");
    assert!(v["look_here"].as_array().unwrap().iter().all(|x| x["what"] != "sounds"), "{v}");
    // 틱마다 트는 게임이면 알려 준다: 셋까지만 겹치고 나머지는 앞의 것을 자른다
    s.play(&Trace::parse(1, "B*100").unwrap(), None, &[], &[]).unwrap();
    let v = watch::metrics(&s, Some(22), None, &Default::default()).unwrap();
    assert!(v["engine"]["mixing"]["started"] == 100 && v["engine"]["mixing"]["cut_short"] == 97 && v["engine"]["mixing"]["most_at_once"] == 3, "{v}");
    assert!(v["look_here"].as_array().unwrap().iter().any(|x| x["what"] == "sounds" && x["why"].as_str().unwrap().contains("97번")), "{v}");
}
