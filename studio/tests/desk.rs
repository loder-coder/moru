//! 책상(desk)의 시험: 창 없이 프로젝트를 열고, 돌리고, 멈추고, 망가뜨린다.
//!
//! 임시 폴더에 `project` 와 `outside` 를 나란히 두고, Studio 가 프로젝트 밖은 건드리지 않고
//! 안에서도 저장 파일 말고는 아무것도 쓰지 않는지 본다. 소리는 내지 않는다.

use moru::approval::Proposal;
use moru::project;
use moru::review::Answer;
use moru::session::{Session, Setup};
use moru::vm::Input;
use moru::work::fake::Fake;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::sync::mpsc::channel;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use studio::consent::Letter;
use studio::desk::Desk;
use studio::preview::HEAD;

const GAME: &str = "game \"시험\" { screen 64 48 }
state { t: int[0 to 100000] = 0  taps: int[0 to 1000] = 0  held: int[0 to 100000] = 0  dice: int[0 to 99] = 0  x: int[0 to 63] = 0  y: int[0 to 47] = 0 }
save { best: int[0 to 1000] = 0 }
system go writes t, taps, held, dice, x, y, best, random {
  t = min(t + 1, 100000)
  if pressed(Key.A) { taps = min(taps + 1, 1000) }
  if held(Key.A) { held = min(held + 1, 100000) }
  dice = rand(0 to 99)
  x = clamp(mouse_x, 0, 63)
  y = clamp(mouse_y, 0, 47)
  best = max(best, taps)
}
tick { go }
draw { background(#black) rect(x, y, 4, 4, #white) rect(dice % 60, 40, 4, 4, #red) text(1, 1, #white, \"{t}\") }
";
const SPEC: &str = "intent BEST \"최고 기록은 줄지 않는다\"\nrule best_grows for BEST: step best >= old(best)\n";
const A: u16 = 1 << 4;

struct Place {
    top: PathBuf,
    states: Arc<Mutex<Vec<Value>>>,
}

/// 폴더 안의 모든 파일과 내용
fn all(dir: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut v = BTreeMap::new();
    for e in fs::read_dir(dir).unwrap().map(|e| e.unwrap().path()) {
        if fs::metadata(&e).is_ok_and(|m| m.is_dir()) {
            v.extend(all(&e));
        } else {
            v.insert(e.clone(), fs::read(&e).unwrap_or_default());
        }
    }
    v
}

impl Place {
    fn new() -> Place {
        static N: AtomicU32 = AtomicU32::new(0);
        let top = std::env::temp_dir().join(format!("moru-studio-{}-{}", std::process::id(), N.fetch_add(1, Relaxed)));
        let _ = fs::remove_dir_all(&top);
        for d in ["outside", "project/src", "project/spec"] {
            fs::create_dir_all(top.join(d)).unwrap();
        }
        fs::write(top.join("outside/secret.moru"), "비밀").unwrap();
        fs::write(top.join("project/src/game.moru"), GAME).unwrap();
        fs::write(top.join("project/spec/spec.moru"), SPEC).unwrap();
        Place { top, states: Arc::default() }
    }
    fn at(&self, path: &str) -> PathBuf {
        self.top.join("project").join(path)
    }
    fn desk(&self) -> Desk {
        let states = self.states.clone();
        Desk::new(false, Arc::new(Fake::of(vec![])), move |_, s| states.lock().unwrap().push(s))
    }
    /// 프로젝트를 열고 첫 검수가 끝나기를 기다린다
    fn opened(&self) -> Desk {
        let d = self.desk();
        d.open(&self.top.join("project")).unwrap();
        until(&d, "첫 검수", |s| !s["check"].is_null());
        d
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        // 링크를 먼저 끊는다. 지우는 일이 링크를 따라 밖으로 나가지 않게
        for d in ["src/link", "proof", "src", "art"] {
            let _ = fs::remove_dir(self.at(d));
        }
        let _ = fs::remove_dir_all(&self.top);
    }
}

/// 상태가 그렇게 될 때까지 (10초 안에)
fn until(d: &Desk, what: &str, ok: impl Fn(&Value) -> bool) -> Value {
    let end = Instant::now() + Duration::from_secs(10);
    loop {
        let s = d.state();
        if ok(&s) {
            return s;
        }
        assert!(Instant::now() < end, "{what}: 기다려도 되지 않음. 지금 {s}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// `after` 보다 새 화면: (번호, 틱, 너비, 높이, 점들). 1초 안에 없으면 None
fn frame(d: &Desk, after: u32) -> Option<([u32; 4], Vec<u8>)> {
    let (to, got) = channel();
    d.preview.ask(after, Box::new(move |b| drop(to.send(b))));
    let b = got.recv_timeout(Duration::from_secs(1)).ok()?;
    Some((std::array::from_fn(|i| u32::from_le_bytes(b[i * 4..i * 4 + 4].try_into().unwrap())), b[HEAD..].to_vec()))
}

fn look(s: &Session, name: &str) -> i64 {
    s.look(&[name.into()]).unwrap()[name].as_i64().unwrap()
}

/// 폴더를 가리키는 링크. Windows 의 정션은 관리자 권한 없이도 만들 수 있다
fn link(at: &Path, to: &Path) {
    #[cfg(windows)]
    {
        let back = |p: &Path| p.to_str().unwrap().replace('/', "\\");
        let o = std::process::Command::new("cmd").args(["/c", "mklink", "/J"]).arg(back(at)).arg(back(to)).output().unwrap();
        assert!(o.status.success(), "정션을 만들지 못함: {}", String::from_utf8_lossy(&o.stderr));
    }
    #[cfg(unix)]
    std::os::unix::fs::symlink(to, at).unwrap();
}

#[test]
fn a_wrong_folder_is_refused_with_the_reason() {
    let p = Place::new();
    let d = p.desk();
    fs::create_dir_all(p.top.join("empty")).unwrap();
    fs::create_dir_all(p.top.join("bare/src")).unwrap();
    fs::write(p.top.join("bare/src/readme.txt"), "글").unwrap();
    for (at, why) in [("none", "os error"), ("project/src/game.moru", "폴더가 아님"), ("empty", "Moru 프로젝트가 아닙니다"), ("bare", "Moru 프로젝트가 아닙니다")] {
        let e = d.open(&p.top.join(at)).unwrap_err();
        assert!(e.contains(why) && e.contains(at.split('/').next_back().unwrap()), "{at}: {e}");
        assert_eq!((&d.state()["trouble"], &d.state()["project"]), (&json!(e), &Value::Null));
    }
    // 연 것이 없으면 돌릴 것도 없다
    d.run();
    assert_eq!(d.state()["run"], json!({ "is": "off" }));
    assert!(d.text("src/game.moru").is_err() && frame(&d, 0).is_none());
    // 열려 있던 프로젝트는 다른 것을 여는 데 실패해도 그대로 돈다
    d.open(&p.top.join("project")).unwrap();
    assert_eq!(d.state()["trouble"], Value::Null);
    d.run();
    d.open(&p.top.join("none")).unwrap_err();
    let s = d.state();
    assert_eq!((&s["project"]["name"], &s["run"]["is"]), (&json!("project"), &json!("on")), "{s}");
}

#[test]
fn an_opened_project_shows_its_files_its_check_and_its_first_screen() {
    let p = Place::new();
    let d = p.opened();
    let s = d.state();
    assert_eq!((&s["project"]["name"], &s["project"]["files"]), (&json!("project"), &json!(["src/game.moru", "spec/spec.moru"])));
    assert!(Path::new(s["project"]["dir"].as_str().unwrap()).is_absolute());
    let (proved, of) = (s["check"]["proof"]["proved"].as_u64().unwrap(), s["check"]["proof"]["obligations"].as_u64().unwrap());
    assert!(proved == of && of > 0, "{s}");
    // 빠른 검수는 VERIFIED 라고 하지 않는다
    assert_eq!((&s["check"]["status"], &s["run"]["is"]), (&json!("PARTIAL"), &json!("off")));
    let ([_, tick, w, h], px) = frame(&d, 0).unwrap();
    assert_eq!((tick, w, h, px.len()), (1, 64, 48, 64 * 48 * 4));
    assert!(px.chunks(4).all(|p| p[3] == 255) && px.chunks(4).any(|p| p[..3] == [255, 255, 255] || p[0] > 200), "첫 화면이 비었음");
    assert_eq!(d.text("spec/spec.moru").unwrap(), SPEC);
}

#[test]
fn a_game_runs_stops_and_runs_again_many_times() {
    let p = Place::new();
    let d = p.opened();
    let mut last = frame(&d, 0).unwrap().0[0];
    for round in 0..12 {
        d.run();
        assert_eq!(d.state()["run"], json!({ "is": "on", "fps": 60 }));
        let (mut ticks, begun) = (vec![], Instant::now());
        while ticks.len() < 8 {
            let ([n, tick, ..], _) = frame(&d, last).unwrap();
            assert!(n > last, "{round}: 같은 장이 다시 옴");
            last = n;
            ticks.push(tick);
        }
        // 앞 판이 멈추기 직전에 낸 장이 하나 먼저 올 수 있다
        let new = if ticks[0] > ticks[1] { &ticks[1..] } else { &ticks[..] };
        assert!(new[0] <= 2 && new.windows(2).all(|w| w[1] > w[0]), "{round}: 처음부터가 아님 {ticks:?}");
        assert!(begun.elapsed() < Duration::from_secs(1));
        match round % 3 {
            // 멈추고 다시, 멈추지 않고 다시, 두 번 멈추고 다시
            0 => {
                let end = d.stop().unwrap().tick();
                // 앞 판의 장이 하나 섞였으면 새 판은 7번이 아니라 6번 틱까지 보인 것이다
                assert!(end >= *ticks.last().unwrap(), "{round}: 본 것 {ticks:?}, 멈춘 틱 {end}");
            }
            1 => {}
            _ => {
                d.stop();
                assert!(d.stop().is_none());
            }
        }
    }
    d.stop();
    assert_eq!(d.state()["run"], json!({ "is": "off" }));
    let ([n, ..], _) = frame(&d, 0).unwrap();
    assert!(frame(&d, n).is_none(), "멈춘 뒤에도 장이 나옴");
}

#[test]
fn keys_and_mouse_reach_the_game() {
    let p = Place::new();
    let d = p.opened();
    // 돌지 않을 때 누른 것은 어디로도 가지 않는다
    d.press(1, A, (9, 9));
    d.run();
    let wait = |n: u32| {
        let ([from, ..], _) = frame(&d, 0).unwrap();
        (0..n).fold(from, |at, _| frame(&d, at).unwrap().0[0]);
    };
    wait(3);
    d.press(2, A, (10, 20));
    wait(10);
    d.press(3, 0, (10, 20));
    wait(3);
    // 틱과 틱 사이에 눌렀다 떼어도 한 번은 눌린 것이 된다
    d.press(4, A, (30, 40));
    d.press(5, 0, (30, 40));
    wait(3);
    // 떼는 것이 누르는 것보다 먼저 닿아도 눌린 채로 남지 않는다
    d.press(7, 0, (33, 44));
    d.press(6, A, (0, 0));
    wait(8);
    let s = d.stop().unwrap();
    assert_eq!((look(&s, "taps"), look(&s, "x"), look(&s, "y")), (3, 33, 44));
    let held = look(&s, "held");
    assert!((10..30).contains(&held), "누르고 있던 틱 {held}");
}

/// 화면이 늦거나 빠져도, 받은 입력을 다시 돌리면 같은 상태와 같은 화면이 나온다
#[test]
fn a_slow_screen_does_not_change_the_game() {
    let p = Place::new();
    let d = p.opened();
    let (mut seen, mut last) = (vec![], frame(&d, 0).unwrap().0[0]);
    d.run();
    for k in 0..40u32 {
        d.press(k as u64 + 1, if k % 3 == 0 { A } else { 0 }, (k as i32 % 64, k as i32 % 48));
        let ([n, tick, ..], px) = frame(&d, last).unwrap();
        last = n;
        seen.push((tick, px));
        // 웹 화면이 버벅이는 것처럼
        std::thread::sleep(Duration::from_millis((k as u64 * 7919) % 45));
    }
    let s = d.stop().unwrap();
    assert!(seen.windows(2).any(|w| w[1].0 > w[0].0 + 1), "빠진 장이 없으면 시험이 되지 않는다");
    let seed = s.setup.seed;
    let open = || Session::open(&p.top.join("project"), Setup { seed, ..Default::default() }).unwrap();
    let mut again = open();
    again.step(s.inputs(), None, &mut |_, _| {});
    assert!(again.mem() == s.mem() && again.tick() == s.tick());
    for (tick, px) in &seen {
        let cv = s.frames(&[*tick]).remove(0);
        let bytes: Vec<u8> = cv.px.iter().flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8, 255]).collect();
        assert!(bytes == *px, "{tick}틱의 화면이 되감은 것과 다름");
    }
    // 되감아도 같다
    let (mut s, mid) = (s, seen[20].0);
    s.goto(mid).unwrap();
    let mut other = open();
    other.step(&s.inputs()[..mid as usize], None, &mut |_, _| {});
    assert!(other.mem() == s.mem());
}

#[test]
fn running_is_not_proof_and_a_broken_rule_stops_the_game() {
    let p = Place::new();
    fs::write(p.at("spec/spec.moru"), "intent SHORT \"오래 가지 않는다\"\nrule short for SHORT: always t < 30\n").unwrap();
    let d = p.opened();
    let s = d.state();
    assert_eq!(s["check"]["status"], "FAILED");
    assert!(s["check"]["proof"]["proved"].as_u64() < s["check"]["proof"]["obligations"].as_u64());
    // 증명되지 않아도 돌려 볼 수는 있다. 둘은 다른 말로 나온다
    d.run();
    let s = d.state();
    assert_eq!((&s["run"]["is"], &s["check"]["status"]), (&json!("on"), &json!("FAILED")));
    let s = until(&d, "규칙이 깨지기", |s| s["run"]["is"] == "broken");
    assert_eq!(s["run"]["tick"], 30, "{s}");
    assert!(s["run"]["what"]["what"].as_str().unwrap().contains("short"), "{s}");
    // 깨진 순간의 화면이 남는다
    assert_eq!(frame(&d, 0).unwrap().0[1], 30);
    d.run();
    assert_eq!(d.state()["run"]["is"], "on");
}

#[test]
fn source_errors_are_shown_and_go_away_when_fixed() {
    let p = Place::new();
    fs::write(p.at("src/game.moru"), GAME.replace("taps + 1", "tops + 1")).unwrap();
    let d = p.opened();
    let s = d.state();
    let e = &s["check"]["errors"][0];
    assert!(s["check"]["status"] == "INVALID" && e["at"].as_str().unwrap().starts_with("src/game.moru:6:"), "{s}");
    d.run();
    assert_eq!(d.state()["run"]["is"], "failed");
    // 고치면 저절로 다시 검수하고 돌릴 수 있다
    fs::write(p.at("src/game.moru"), GAME).unwrap();
    until(&d, "다시 검수하기", |s| s["check"]["status"] == "PARTIAL");
    d.run();
    let s = d.state();
    assert_eq!((&s["run"]["is"], &s["stale"]), (&json!("on"), &json!(false)));
    // 도는 동안 바뀌면 옛 코드로 도는 것을 알린다
    fs::write(p.at("src/game.moru"), GAME.replace("\"시험\"", "\"바뀐 시험\"")).unwrap();
    until(&d, "바뀐 것을 알리기", |s| s["stale"] == true && s["run"]["is"] == "on");
    d.run();
    assert_eq!(d.state()["stale"], false);
    // 도는 동안 소스가 통째로 사라져도 게임은 돌고, 다시 켜면 까닭을 말한다
    fs::remove_file(p.at("src/game.moru")).unwrap();
    let s = until(&d, "사라진 것을 알리기", |s| s["check"]["status"] == "INVALID");
    assert_eq!(s["run"]["is"], "on");
    d.run();
    assert_eq!(d.state()["run"]["is"], "failed");
}

#[test]
fn a_changed_picture_is_noticed_too() {
    let p = Place::new();
    let dot = |v: u8| moru::picture::write(&moru::snap::Img { w: 1, h: 1, px: vec![[v, 0, 0, 255]] });
    fs::create_dir_all(p.at("art")).unwrap();
    fs::write(p.at("art/dot.png"), dot(9)).unwrap();
    let d = p.opened();
    d.run();
    assert_eq!(d.state()["stale"], false);
    fs::write(p.at("art/dot.png"), dot(200)).unwrap();
    until(&d, "그림이 바뀐 것을 알리기", |s| s["stale"] == true && s["run"]["is"] == "on");
    until(&d, "다시 검수하기", |s| s["check"]["status"] == "PARTIAL");
    d.run();
    assert_eq!(d.state()["stale"], false);
}

#[test]
fn another_project_replaces_the_running_one() {
    let p = Place::new();
    fs::create_dir_all(p.top.join("other/src")).unwrap();
    fs::write(p.top.join("other/src/a.moru"), GAME.replace("64 48", "32 32").replace("0 to 63", "0 to 31").replace("0 to 47", "0 to 31").replace(", 63)", ", 31)").replace(", 47)", ", 31)")).unwrap();
    let d = p.opened();
    d.run();
    d.open(&p.top.join("other")).unwrap();
    let s = until(&d, "검수", |s| !s["check"].is_null());
    assert_eq!((&s["project"]["name"], &s["project"]["files"], &s["run"]["is"]), (&json!("other"), &json!(["src/a.moru"]), &json!("off")), "{s}");
    assert_eq!(frame(&d, 0).unwrap().0[2..], [32, 32]);
    // 작업의 목록은 검수 바로 뒤에 따로 온다. 다 온 다음부터 조용해야 한다
    until(&d, "작업의 목록", |s| s["crew"]["agents"].is_array());
    // 앞의 프로젝트가 바뀌어도 여기에는 아무 일도 없다
    p.states.lock().unwrap().clear();
    fs::write(p.at("src/game.moru"), "망가짐").unwrap();
    std::thread::sleep(Duration::from_millis(1200));
    assert!(p.states.lock().unwrap().is_empty());
}

#[test]
fn only_the_save_file_is_written() {
    let p = Place::new();
    let before = all(&p.top);
    let d = p.opened();
    d.run();
    d.press(1, A, (0, 0));
    // 누른 것은 다음 틱에 들어간다. 기다리면 번호와 상관없이 바로 다음 장이 오므로, 장의 수가 아니라 틱으로 센다
    let mut seen = [0; 4];
    while seen[1] < 2 {
        seen = frame(&d, seen[0]).unwrap().0;
    }
    d.stop();
    let saved = p.at("proof/play.save.json");
    assert_eq!(serde_json::from_str::<Value>(&fs::read_to_string(&saved).unwrap()).unwrap(), json!({ "best": 1 }));
    // 다시 켜면 이어진다
    fs::write(&saved, "{ \"best\": 77 }").unwrap();
    d.run();
    frame(&d, 0).unwrap();
    assert_eq!(look(&d.stop().unwrap(), "best"), 77);
    // 깨진 저장 파일은 없는 것과 같다
    fs::write(&saved, "{ 깨짐").unwrap();
    d.run();
    frame(&d, 0).unwrap();
    assert_eq!(look(&d.stop().unwrap(), "best"), 0);
    drop(d);
    let mut after = all(&p.top);
    after.remove(&saved).unwrap();
    assert!(after == before, "저장 파일 말고 바뀐 것이 있음: {:?}", after.keys());
}

#[test]
fn nothing_outside_the_project_is_read_or_written() {
    let p = Place::new();
    let outside = p.top.join("outside");
    let before = all(&outside);
    fs::write(p.at("notes.moru"), "프로젝트 안이지만 소스가 아님").unwrap();
    let d = p.opened();
    let abs = outside.join("secret.moru").display().to_string();
    let bad = [
        "../outside/secret.moru",
        "..\\outside\\secret.moru",
        "src/../../outside/secret.moru",
        &abs,
        "\\\\localhost\\moru-none\\a.moru",
        "notes.moru",
        "src",
        "",
        ".",
        "src/game.moru/",
        "SRC/game.moru",
        "src\\game.moru",
        "src/game.moru:x",
        "NUL",
    ];
    for f in bad {
        let e = d.text(f).unwrap_err();
        assert!(e.contains("소스나 명세가 아님"), "{f}: {e}");
    }

    // 소스 폴더 안의 링크: 폴더는 소스가 아니므로 보이지 않는다
    link(&p.at("src/link"), &outside);
    std::thread::sleep(Duration::from_millis(700));
    assert!(d.text("src/link/secret.moru").is_err());

    // 저장할 폴더가 밖을 가리키면 켜지 않는다
    link(&p.at("proof"), &outside);
    d.run();
    let s = until(&d, "켜지 못하기", |s| s["run"]["is"] == "failed");
    assert!(s["run"]["why"].as_str().unwrap().contains("밖을 가리키는 링크"), "{s}");
    drop(d);
    fs::remove_dir(p.at("proof")).unwrap();
    fs::remove_dir(p.at("src/link")).unwrap();

    // 소스 폴더가 통째로 밖을 가리키는 프로젝트는 열리지 않는다
    fs::rename(p.at("src"), p.at("old")).unwrap();
    link(&p.at("src"), &outside);
    let e = p.desk().open(&p.top.join("project")).unwrap_err();
    assert!(e.contains("밖을 가리키는 링크"), "{e}");
    fs::remove_dir(p.at("src")).unwrap();
    assert!(all(&outside) == before, "프로젝트 밖이 바뀜");
}

/// 저장 파일 자리에 밖을 가리키는 심볼릭 링크가 있으면 읽지도 쓰지도 않는다. 만들 권한이 없는 컴퓨터에서는 건너뛰지만 CI 에서는 건너뛰지 않는다
#[test]
#[cfg(windows)]
fn a_linked_save_file_is_refused() {
    let p = Place::new();
    let secret = p.top.join("outside/best.json");
    fs::write(&secret, "{ \"best\": 5 }").unwrap();
    fs::create_dir_all(p.at("proof")).unwrap();
    if let Err(e) = std::os::windows::fs::symlink_file(&secret, p.at("proof/play.save.json")) {
        assert!(std::env::var_os("MORU_NEED_SYMLINK").is_none(), "심볼릭 링크 시험을 건너뛸 수 없는 곳인데 만들지 못함: {e}");
        return println!("건너뜀: 이 컴퓨터에서는 심볼릭 링크를 만들 권한이 없음 ({e})");
    }
    let d = p.opened();
    d.run();
    let s = until(&d, "켜지 못하기", |s| s["run"]["is"] == "failed");
    assert!(s["run"]["why"].as_str().unwrap().contains("밖을 가리키는 링크"), "{s}");
    assert_eq!(fs::read_to_string(&secret).unwrap(), "{ \"best\": 5 }");
}

/// 터미널에서 한 승인이 보이고, Studio 안에서 승인에 이르는 길은 확인 창을 지나는 하나뿐이다 (docs/ADR/0032)
#[test]
fn approval_is_shown_and_only_the_native_window_can_give_it() {
    let p = Place::new();
    let d = p.opened();
    assert_eq!(d.state()["check"]["spec"]["state"], "미승인");
    // 사람이 터미널에서 `moru accept` 한 것과 같다
    moru::project::open(&p.top.join("project")).unwrap().ok().unwrap().accept().unwrap();
    until(&d, "승인을 알아보기", |s| s["check"]["spec"]["state"] == "승인됨");
    fs::write(p.at("spec/spec.moru"), SPEC.replace(">= old(best)", ">= old(best) - 1")).unwrap();
    let s = until(&d, "바뀐 명세를 알아보기", |s| s["check"]["spec"]["state"] == "승인 뒤 바뀜");
    assert_eq!(s["check"]["spec"]["changes"].as_array().unwrap().len(), 1);

    // 화면이 부를 수 있는 것은 이것이 전부다. 더하려면 이 시험과 docs/SECURITY_MODEL.md 의 표를 고치며 다시 생각한다
    let may = |f: &str| serde_json::from_str::<Value>(&fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("capabilities").join(f)).unwrap()).unwrap()["permissions"].clone();
    assert_eq!(may("main.json"), json!(["core:event:allow-listen", "allow-state", "allow-choose", "allow-run", "allow-stop", "allow-text", "allow-press", "allow-frame"]));
    assert_eq!(may("approval.json"), json!(["approval:allow-ask"]));
    // 보고, 듣고, 견주고, 검수하고, 거절하고, 주석을 다는 것. 이 명령들이 아무것도 승인하지 못한다는 것은 tests/artifacts.rs 가 돌려 본다
    let review = ["refuse", "begin", "inspect", "artifact", "before", "picture", "compare", "hear", "hush", "still", "goto", "visit", "point", "note"];
    assert_eq!(may("review.json"), json!(review.map(|c| format!("review:allow-{c}"))));
    // 작업을 적고, 덧붙여 말하고, 멈추고, 보는 것. 맡기는 것은 approval 의 ask 하나로만 된다 (tests/crew.rs)
    assert_eq!(may("work.json"), json!(["work:allow-create", "work:allow-tell", "work:allow-cancel", "work:allow-log", "work:allow-look"]));
    assert_eq!(fs::read_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/capabilities")).unwrap().count(), 4);
    // 승인을 적는 곳은 하나이고, 묻는 것이 언제나 그보다 먼저다. 진짜 창에 잇는 곳도 하나다
    let (mut writes, mut asks) = (vec![], vec![]);
    for file in fs::read_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/src")).unwrap() {
        let file = file.unwrap();
        let text = fs::read_to_string(file.path()).unwrap();
        assert!(!text.contains("Command::new"), "Studio 안에 다른 프로그램을 켜는 길이 있음");
        let name = file.file_name().into_string().unwrap();
        // consent.rs 의 것은 승인할 것마다 엔진의 어느 함수인지 고르는 Subject::accept 안에만 있고, 그것을 부르는 곳이 desk.rs 다
        let inside = |at: usize| match name.as_str() {
            "consent.rs" => text[text[..at].rfind("    pub fn ").unwrap()..].starts_with("    pub fn accept(&self, via: &str)"),
            _ => text[..at].rfind("confirm(&subject.letter(").is_some_and(|c| c > text[..at].rfind("pub fn ").unwrap()),
        };
        writes.extend(text.match_indices(".accept(").map(|m| (name.clone(), inside(m.0))));
        asks.extend(text.match_indices(".approve(").map(|m| (name.clone(), text[m.0..].starts_with(".approve(&id, |letter| confirm::ask(over, letter))"))));
    }
    assert!(writes.iter().all(|w| w.1), "{writes:?}");
    writes.retain(|w| w.0 != "consent.rs");
    assert_eq!((writes, asks), (vec![("desk.rs".to_string(), true)], vec![("answers.rs".to_string(), true)]));
    // 작업을 시작하는 곳도 하나이고, 묻는 것이 먼저다
    let desk = fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/src/desk.rs")).unwrap();
    assert_eq!((desk.matches("self.hire(").count(), desk.matches("Job::start(").count()), (1, 1));
    let at = desk.find("self.hire(").unwrap();
    assert!(desk[..at].rfind("confirm(&subject.letter(").is_some_and(|c| c > desk[..at].rfind("pub fn ").unwrap()));
}

#[test]
fn inputs_are_plain_ticks() {
    // 아무것도 누르지 않은 판은 `moru sim` 의 빈 입력과 같다
    let p = Place::new();
    let d = p.opened();
    d.run();
    let ([n, ..], _) = frame(&d, 0).unwrap();
    frame(&d, n + 5).unwrap();
    let s = d.stop().unwrap();
    assert!(s.inputs().iter().all(|i| *i == Input::default()) && s.setup.plain());
}

// ---- 승인

/// 승인을 물을 수 있는 것의 표시
fn id(d: &Desk) -> String {
    until(d, "검수", |s| s["approval"]["id"].is_string())["approval"]["id"].as_str().unwrap().into()
}

impl Place {
    fn lock(&self) -> Option<Vec<u8>> {
        fs::read(self.at("spec.lock")).ok()
    }
    /// 터미널에서 `moru accept` 를 하고 y 를 누른 것과 같다
    fn accept_in_terminal(&self) {
        Proposal::of(project::open(&self.top.join("project")).unwrap().ok().unwrap()).unwrap().accept("terminal").unwrap();
    }
}

const NEVER: fn(&Letter) -> Result<bool, String> = |_| panic!("묻지 말아야 할 때 확인 창이 뜸");

#[test]
fn a_person_approves_the_spec_and_both_sides_see_it() {
    let p = Place::new();
    let d = p.opened();
    let s = d.state();
    let a = &s["approval"];
    assert_eq!((&a["is"], &a["can"], &a["first"], &a["last"]), (&json!("needed"), &json!(true), &json!(true), &Value::Null), "{a}");
    assert_eq!((&s["check"]["status"], &s["check"]["spec"]["state"]), (&json!("PARTIAL"), &json!("미승인")), "검수 통과는 승인이 아니다");

    // 그만두면 아무것도 적히지 않는다
    let before = all(&p.top);
    d.approve(&id(&d), |_| Ok(false)).unwrap();
    assert_eq!(d.state()["answer"], json!({ "good": false, "said": "승인하지 않았습니다" }));
    d.approve(&id(&d), |_| Err("창을 띄우지 못함".into())).unwrap();
    assert_eq!(d.state()["answer"]["good"], false);
    assert!(all(&p.top) == before);

    // 확인 창에는 대상, 바뀐 것, 검수, 보지 않은 것이 있고, 답하기 전에는 아무것도 적히지 않는다
    let mut seen = None;
    d.approve(&id(&d), |l| {
        assert!(all(&p.top) == before, "묻는 동안 파일이 바뀜");
        seen = Some(l.clone());
        Ok(true)
    })
    .unwrap();
    let l = seen.unwrap();
    let dir = s["project"]["dir"].as_str().unwrap();
    for part in [dir, "처음 하는 승인", "best_grows", "step best >= old(best)", "최고 기록은 줄지 않는다", "기계의 검수: 증명", "기계가 검수하지 않은 것", "승인하면"]
    {
        assert!(l.body.contains(part), "{part} 가 없음: {}", l.body);
    }
    assert!(l.head.contains("project"));
    let s = until(&d, "승인된 것이 보이기", |s| s["approval"]["is"] == "approved" && s["approval"]["last"].is_object());
    assert_eq!((&s["answer"]["said"], &s["check"]["spec"]["state"], &s["approval"]["can"], &s["approval"]["last"]["via"]), (&json!("승인했습니다"), &json!("승인됨"), &json!(false), &json!("studio")));
    // 터미널이 적는 것과 바이트까지 같다
    let ours = p.lock().unwrap();
    fs::remove_file(p.at("spec.lock")).unwrap();
    project::open(&p.top.join("project")).unwrap().ok().unwrap().accept().unwrap();
    assert_eq!(p.lock().unwrap(), ours);
    // 승인할 것이 없으면 묻지도 않는다
    until(&d, "승인", |s| s["approval"]["is"] == "approved");
    assert!(d.approve(&id(&d), NEVER).unwrap_err().contains("승인할 것이 없습니다"));

    // 명세가 바뀌면 풀리고, 터미널에서 승인하면 곧 보인다
    fs::write(p.at("spec/spec.moru"), SPEC.replace(">=", ">")).unwrap();
    let s = until(&d, "바뀐 것이 보이기", |s| s["approval"]["is"] == "failed");
    assert!(s["approval"]["why"][0].as_str().unwrap().contains("검수를 통과하지 못했습니다"), "{s}");
    assert_eq!(s["answer"], Value::Null, "옛 승인의 말이 남음");
    assert!(d.approve(&id(&d), NEVER).is_err(), "검수에 실패한 명세를 물음");
    fs::write(p.at("spec/spec.moru"), format!("{SPEC}rule t_grows for BEST: step t >= old(t)\n")).unwrap();
    let s = until(&d, "바뀐 것이 보이기", |s| s["approval"]["is"] == "changed");
    assert_eq!(
        (&s["approval"]["changes"][0]["how"], &s["approval"]["changes"][0]["name"], &s["approval"]["files"]),
        (&json!("추가"), &json!("t_grows"), &json!([{ "how": "변경", "name": "spec/spec.moru" }]))
    );
    p.accept_in_terminal();
    until(&d, "터미널의 승인이 보이기", |s| s["approval"]["is"] == "approved" && s["approval"]["last"]["via"] == "terminal");
}

/// 화면이 보내는 것은 믿지 않는다. 확인하는 사이에 무엇이 바뀌면 승인은 없던 것이 된다
#[test]
fn forged_and_outdated_approvals_are_thrown_away() {
    let p = Place::new();
    let d = p.opened();
    let good = id(&d);
    for bad in ["", "sha256:0000", "../other", &good.to_uppercase(), &format!("{good} "), &format!("{}0", &good[..good.len() - 1]), &p.at("spec").display().to_string()] {
        if bad != good {
            assert!(d.approve(bad, NEVER).unwrap_err().contains("보고 있던 것이"), "{bad}");
        }
    }
    // 화면이 옛것을 보고 있었다
    fs::write(p.at("spec/spec.moru"), format!("{SPEC}rule t_grows for BEST: step t >= old(t)\n")).unwrap();
    until(&d, "다시 검수하기", |s| s["approval"]["id"].is_string() && s["approval"]["id"] != good.as_str());
    assert!(d.approve(&good, NEVER).is_err());

    // 확인 창이 떠 있는 동안
    let refused = |what: &str, change: &dyn Fn()| {
        let now = id(&d);
        let before = p.lock();
        d.approve(&now, |_| {
            // 창이 떠 있는 동안 또 청해도 하나만 뜬다
            assert!(d.approve(&now, NEVER).unwrap_err().contains("이미 열려"));
            change();
            Ok(true)
        })
        .unwrap();
        let s = d.state();
        assert_eq!(s["answer"]["good"], false, "{what}: {s}");
        assert_eq!(p.lock(), before, "{what}: 승인이 적힘");
        assert!(!p.at(".moru").exists());
    };
    refused("규칙이 바뀜", &|| fs::write(p.at("spec/spec.moru"), SPEC).unwrap());
    until(&d, "다시 검수하기", |s| s["approval"]["changes"].as_array().is_some_and(|c| c.iter().all(|c| c["name"] != "t_grows")));
    refused("소스가 바뀜", &|| fs::write(p.at("src/game.moru"), format!("{GAME}// 한 줄\n")).unwrap());
    fs::write(p.at("src/game.moru"), GAME).unwrap();
    std::thread::sleep(Duration::from_millis(1300));
    refused("소스가 사라짐", &|| fs::remove_file(p.at("src/game.moru")).unwrap());
    fs::write(p.at("src/game.moru"), GAME).unwrap();
    std::thread::sleep(Duration::from_millis(1300));
    // 묻는 동안 다른 프로젝트를 열면 어느 쪽에도 적히지 않는다
    fs::create_dir_all(p.top.join("other/src")).unwrap();
    fs::write(p.top.join("other/src/a.moru"), GAME).unwrap();
    d.approve(&id(&d), |_| d.open(&p.top.join("other")).map(|_| true)).unwrap();
    assert!(p.lock().is_none() && !p.top.join("other/spec.lock").exists());
    // 창이 엔진 안의 문제로 죽어도 다음 승인을 막지 않는다
    let now = id(&d);
    let died = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| d.approve(&now, |_| panic!("시험으로 죽임"))));
    assert!(died.is_err());
    d.approve(&now, |_| Ok(true)).unwrap();
    assert!(p.top.join("other/spec.lock").exists());
}

/// 검수가 끝나기 전, 읽을 수 없을 때, 열지 않았을 때는 물을 것이 없다. 승인 기록을 손으로 고친 것은 드러난다
#[test]
fn there_is_nothing_to_approve_without_a_checked_spec() {
    let p = Place::new();
    let d = p.desk();
    assert!(d.approve("", NEVER).is_err() && d.refuse("", Answer::Reject, "까닭").is_err());
    fs::write(p.at("src/game.moru"), "game {").unwrap();
    d.open(&p.top.join("project")).unwrap();
    let s = until(&d, "읽지 못한 것이 보이기", |s| s["approval"]["is"] == "failed");
    assert!(s["approval"]["id"].is_null() && s["approval"]["can"] == false);
    assert!(d.approve("", NEVER).is_err());

    fs::write(p.at("src/game.moru"), GAME).unwrap();
    id(&d);
    p.accept_in_terminal();
    until(&d, "승인", |s| s["approval"]["is"] == "approved");
    let lock = String::from_utf8(p.lock().unwrap()).unwrap();
    fs::write(p.at("spec.lock"), lock.replace("old(best)", "0")).unwrap();
    let s = until(&d, "고친 기록이 드러나기", |s| s["approval"]["is"] == "changed");
    assert_eq!((&s["approval"]["last"], &s["approval"]["changes"][0]["old"]), (&Value::Null, &json!("rule best_grows for BEST: step best >= 0")), "{s}");
}

/// 거절과 수정 요청은 까닭과 함께 적히고, 아무것도 승인하지 않는다
#[test]
fn refusing_is_written_down_and_grants_nothing() {
    let p = Place::new();
    let d = p.opened();
    let now = id(&d);
    assert!(d.refuse(&now, Answer::Reject, " \n ").unwrap_err().contains("까닭"));
    assert!(d.refuse(&now, Answer::Approve, "승인").is_err(), "거절하는 길로 승인됨");
    assert!(d.refuse("sha256:0", Answer::Reject, "까닭").is_err());
    assert!(d.refuse(&now, Answer::Reject, &"가".repeat(5000)).is_err());
    assert!(!p.at(".moru").exists());
    d.refuse(&now, Answer::Reject, "규칙이 너무 느슨하다").unwrap();
    d.refuse(&now, Answer::Change, "기록은 100까지만\r\n둘째 줄\u{7}").unwrap();
    let read = |n: u32| serde_json::from_str::<Value>(&fs::read_to_string(p.at(&format!(".moru/reviews/{n}.json"))).unwrap()).unwrap();
    assert_eq!((&read(1)["of"], &read(1)["answer"], &read(1)["hash"], &read(1)["notes"][0]["state"]), (&json!("spec"), &json!("reject"), &json!(now), &json!("open")));
    assert_eq!((&read(2)["answer"], &read(2)["notes"][0]["say"]), (&json!("change"), &json!("기록은 100까지만\n둘째 줄")));
    assert!(p.lock().is_none() && d.state()["approval"]["is"] == "needed");
    assert!(d.state()["answer"]["said"].as_str().unwrap().contains("reviews/2.json"));
}

/// 프로젝트의 글이 확인 창의 말처럼 보이거나, 보이지 않는 글자로 뜻을 숨기지 못한다
#[test]
fn a_letter_cannot_be_dressed_up() {
    let p = Place::new();
    fs::write(p.at("spec/spec.moru"), "intent BEST \"줄지 않는다\u{202e}\u{200b}\"\nrule best_grows for BEST: step best >= old(best)\nscenario s for BEST { wait 1 expect t == 1 }\n").unwrap();
    let d = p.opened();
    let mut body = String::new();
    d.approve(&id(&d), |l| {
        body = l.body.clone();
        Ok(false)
    })
    .unwrap();
    assert!(body.contains("줄지 않는다\\u{202e}\\u{200b}"), "{body}");
    // 여러 줄인 시나리오는 모두 들여 쓴다
    let story: Vec<_> = body.lines().skip_while(|l| !l.contains("scenario s")).take_while(|l| !l.is_empty()).collect();
    assert!(story.len() >= 3 && story.iter().all(|l| l.starts_with("        ")), "{story:?}");
}

/// 승인은 `spec.lock` 이 먼저, 언제 했는지는 그다음에 적힌다. 그 사이에 읽었어도 적히고 나면 화면이 따라간다
#[test]
fn the_time_of_approval_shows_up_when_it_is_written() {
    let p = Place::new();
    let dir = p.top.join("project");
    Proposal::of(project::open(&dir).unwrap().ok().unwrap()).unwrap().accept("studio").unwrap();
    let ledger = p.at(".moru/artifacts.json");
    let written = fs::read(&ledger).unwrap();
    fs::remove_file(&ledger).unwrap();
    let d = p.opened();
    let s = until(&d, "승인됨", |s| s["approval"]["is"] == "approved" && s["book"]["rows"].is_array());
    assert!(s["approval"]["last"].is_null(), "{}", s["approval"]);
    fs::write(&ledger, written).unwrap();
    let s = until(&d, "언제 승인했는지", |s| s["approval"]["last"]["via"] == "studio");
    assert_eq!((&s["approval"]["is"], &s["approval"]["files"], &s["approval"]["trouble"]), (&json!("approved"), &json!([]), &json!(null)));
}
