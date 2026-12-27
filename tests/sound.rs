//! 소리의 회귀 시험: 선언, 준비된 효과음, 섞기, 음량. 소리 장치 없이 표본으로 확인한다.
//! 진짜 장치에 내보내는 시험은 tests/device.rs 에 따로 있다. 듣기 좋은지는 사람만 안다.

use moru::check;
use moru::ir::{Program, Shape, Wave};
use moru::project::{self, Level};
use moru::session::{Session, Setup};
use moru::sim::{Rng, Trace};
use moru::sound::{self, Mixer, PRESETS, SAME, VOICES};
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
        "game \"소리\" { screen 64 64 } state { loud: int[0 to 10] = 5 } sound coin { preset: Coin } sound spam { preset: Explosion, ms: 900 }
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
