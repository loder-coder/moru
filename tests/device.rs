//! 진짜 소리 장치에 내보내는 시험: `cargo test --test device`
//!
//! 장치가 없는 컴퓨터(GitHub 의 기계 등)에서는 할 수 없는 일이라 다른 시험과 따로 두었다. 결과는 셋 가운데 하나로 적는다.
//!   통과  장치를 열어 정말 내보냈다
//!   생략  장치가 없어 하지 못했다. 통과한 것이 아니다
//!   실패  장치가 있는데 틀렸다
//! 장치가 꼭 있어야 하는 곳에서는 MORU_NEED_AUDIO=1 을 준다. 그러면 생략도 실패다.
//!
//! 전체 음량을 0 으로 두고 돌리므로 소리는 나지 않는다. 그래서 "소리가 들리는가" 는 이 시험이 말하지 못한다.
//! 들어 보려면 `moru sound 게임 -o 폴더` 로 저장해 사람이 듣는다.

use moru::check;
use moru::play::audio::Audio;
use std::process::exit;
use std::sync::atomic::Ordering::Relaxed;
use std::time::{Duration, Instant};

const GAME: &str = "game \"장치\" { screen 64 64 }
sound beep { preset: Coin }
music calm { tempo: 300, square: \"C4 E4 G4 E4\" }
tick { } draw { }";

/// 결과를 적는다. GitHub 에서는 실행 요약에도 남아 통과와 생략을 눈으로 가릴 수 있다
fn told(how: &str) {
    println!("소리 장치: {how}");
    if let Some(f) = std::env::var_os("GITHUB_STEP_SUMMARY") {
        let f = std::fs::OpenOptions::new().append(true).create(true).open(f);
        let _ = f.and_then(|mut f| std::io::Write::write_all(&mut f, format!("### 소리 장치 시험\n{how}\n").as_bytes()));
    }
}

fn main() {
    let p = check::load(&[("game.moru".into(), GAME.into(), false)], &Default::default()).1.unwrap();
    let open = || Audio::new(&p.sounds, &p.musics);
    let wait = |ms| std::thread::sleep(Duration::from_millis(ms));
    let mut a = open();
    let t = Instant::now();
    while !a.health.on.load(Relaxed) && t.elapsed() < Duration::from_secs(3) {
        wait(5);
    }
    if !a.health.on.load(Relaxed) {
        told("생략 (장치가 없거나 열리지 않음). 통과가 아니다");
        // GitHub 의 실행 요약에 남긴다
        println!("::notice title=소리 장치 시험::생략. 이 기계에는 소리 장치가 없어 내보내는 시험을 하지 못했습니다. 통과가 아닙니다.");
        exit(if std::env::var("MORU_NEED_AUDIO").is_ok() { 1 } else { 0 });
    }
    let mut bad = vec![];
    let mut check = |ok: bool, what: String| {
        println!("  {} {what}", if ok { "통과" } else { "실패" });
        if !ok {
            bad.push(what);
        }
    };
    println!("  알림 장치에 {} 내보낸다", if a.health.wide.load(Relaxed) { "좌우를 따로" } else { "한 줄로(mono)" });
    // 게임처럼 틱마다 소리를 준다. 음량은 0
    let (t, from) = (Instant::now(), a.health.sent.load(Relaxed));
    let mut most = 0.0f64;
    for i in 0..120 {
        let one = Instant::now();
        a.tick(if i % 10 == 0 { &[0] } else { &[] }, Some(0), [0, 100, 100]);
        most = most.max(one.elapsed().as_secs_f64() * 1000.0);
        wait(16);
    }
    let (seconds, sent) = (t.elapsed().as_secs_f64(), (a.health.sent.load(Relaxed) - from) as f64);
    let rate = sent / seconds;
    check((40_000.0..49_000.0).contains(&rate), format!("장치가 표본을 제 빠르기로 가져간다: 1초에 {rate:.0} (44100 이어야 함)"));
    check(a.health.lost.load(Relaxed) == 0, "도중에 장치를 잃지 않았다".into());
    let dry = a.health.dry.load(Relaxed);
    check(dry <= 2, format!("{seconds:.1}초 동안 끊긴 수 {dry}"));
    check(most < 5.0, format!("게임의 한 틱이 소리 때문에 기다린 가장 긴 시간 {most:.3} ms"));
    // 여러 게임이 함께 켜져도 되고, 끄면 곧 놓아준다
    let mut b = open();
    b.tick(&[0], None, [0; 3]);
    wait(300);
    check(b.health.on.load(Relaxed) && b.health.sent.load(Relaxed) > 0, "두 게임이 함께 소리를 낸다".into());
    let t = Instant::now();
    drop(a);
    drop(b);
    check(t.elapsed() < Duration::from_secs(1), format!("끄는 데 {} ms", t.elapsed().as_millis()));
    let c = open();
    wait(300);
    check(c.health.on.load(Relaxed), "다시 켤 수 있다".into());
    drop(c);
    told(&if bad.is_empty() { "통과 (장치에 정말 내보냄. 들리는지는 사람이 확인)".into() } else { format!("실패: {}", bad.join(", ")) });
    exit(!bad.is_empty() as i32);
}
