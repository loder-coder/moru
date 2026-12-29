//! 보고 고르는 일의 시험: 상자 안을 그린 것, 게임의 순간, 지킬 곳, 주석의 상태, 후보, 그리고 배포판의 차단.

use moru::fence::Fence;
use moru::project::{self, Project};
use moru::registry::{self, Ask, Input, Shelf};

use moru::review::{self, Answer, Close, Moment, Note, Review, State};
use moru::session::{Session, Setup};
use moru::sha::sha256;
use moru::sim::Trace;
use moru::snap::Img;
use moru::{bundle, candidates, ledger, picture, view, watch};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::process::Command;

const GAME: &str = "game \"보기\" { screen 48 32 }
const SPEED = 1
sprite hero = \"hero.png\"
sprite leaf { \"aa\" \"aa\" }
palette { a: #20c040 }
pool foes[4] { x: int[0 to 47] y: int[0 to 31] }
state { t: int[0 to 9999] = 0  x: int[0 to 40] = 0  look: slime = slime.walk }
anim slime { walk = [hero, leaf2] every 4  back = flip walk }
sprite leaf2 { \"aa......\" \"........\" \"........\" \"........\" \"........\" \"........\" \"........\" \".......a\" }
map cave { \"##..##\" \"......\" \"######\" }
tiles walls = cave size 8 { '#' = leaf2 }
sound pick { preset: Pickup }
system go writes t, x { t = min(t + 1, 9999)  if held(Key.Right) { x = min(x + SPEED, 40) } }
system born writes foes { if t == 2 { spawn foes { x: 10, y: 12 } else { } spawn foes { x: 30, y: 12 } else { } } }
tick { go born }
draw {
  background(#000000)
  tiles(walls)
  for f in foes { image(leaf, f.x, f.y) }
  image(hero, x, 8)
  blend Alpha 50 { rect(0, 8, 48, 4, #ff0000) }
}";

struct Temp(PathBuf);
impl Temp {
    fn new(tag: &str) -> Temp {
        let t = Temp(std::env::temp_dir().join(format!("moru-review-{tag}-{}", std::process::id())));
        let _ = std::fs::remove_dir_all(&t.0);
        t.put("src/game.moru", GAME.as_bytes());
        t.put("spec/spec.moru", b"");
        t.put("art/hero.png", &paint(8, 8, 200));
        t
    }
    fn put(&self, path: &str, bytes: &[u8]) {
        std::fs::create_dir_all(self.0.join(path).parent().unwrap()).unwrap();
        std::fs::write(self.0.join(path), bytes).unwrap();
    }
    fn read(&self, path: &str) -> Vec<u8> {
        std::fs::read(self.0.join(path)).unwrap()
    }
    fn open(&self) -> Project {
        project::open(&self.0).unwrap().unwrap_or_else(|e| panic!("{}", project::diags(&e)))
    }
    fn fence(&self) -> Fence {
        Fence::new(&self.0).unwrap()
    }
    fn play(&self, input: &str) -> Session {
        let mut s = Session::of(self.open(), Setup::default()).unwrap();
        s.step(&Trace::parse(1, input).unwrap().inputs().collect::<Vec<_>>(), None, &mut |_, _| {});
        s
    }
    fn shelf(&self) -> Shelf {
        Shelf::new(Input::of(&self.open()).unwrap(), ledger::read(&self.fence()).unwrap().unwrap_or_default()).unwrap()
    }
    fn state(&self, n: &str) -> &'static str {
        self.shelf().states[n].is.word()
    }
    /// 검수를 다 한 셈 치고 적는다
    fn check(&self) {
        registry::record(&self.open(), Some(true), None).unwrap();
    }
    fn yes(&self, n: &str) -> Result<(), String> {
        Ask::of(&self.open(), &self.shelf(), n)?.accept("studio")
    }
    fn blocked(&self) -> Vec<String> {
        let (s, f) = registry::record(&self.open(), Some(true), None).unwrap();
        registry::blocked(&self.open(), &s, &f).unwrap()
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn paint(w: usize, h: usize, red: u8) -> Vec<u8> {
    picture::write(&Img { w, h, px: vec![[red, 0, 0, 255]; w * h] })
}

fn note(n: u32, area: [i64; 4], keep: bool) -> Note {
    Note { n, area: Some(area), keep, say: "여기".into(), ..Note::default() }
}

/// 상자의 답은 상자 안의 점마다 game_inspect 에 물은 것을 모은 것과 같다
#[test]
fn a_box_finds_everything_painted_inside_it() {
    let t = Temp::new("box");
    let s = t.play("Right*8");
    // 원소의 이름, 겹침, 반투명까지: 주인공(8,8)과 반투명한 띠, 그 아래의 배경
    let v = watch::region(&s, [8, 8, 8, 4]).unwrap();
    let names: Vec<&str> = v.iter().map(|o| o["draw"].as_str().unwrap()).collect();
    assert_eq!(names, ["rect", "image hero", "background"]);
    assert_eq!((&v[0]["blend"]["strength"], &v[0]["pixels"], &v[1]["sprite"], &v[1]["visible"]), (&json!(50), &json!(32), &json!("hero"), &json!(32)));
    assert!(v[1]["at"].as_str().unwrap().starts_with("src/game.moru:20") && v[1]["source"].as_str().unwrap().contains("image(hero, x, 8)"));
    let v = watch::region(&s, [30, 12, 2, 2]).unwrap();
    assert_eq!((v[0]["draw"].as_str(), v[0]["of"].as_str()), (Some("image leaf"), Some("foes[1]")));
    // 같은 층의 타일은 하나로 센다
    let v = watch::region(&s, [0, 16, 48, 8]).unwrap();
    let tiles: Vec<_> = v.iter().filter(|o| o["draw"].as_str().unwrap().starts_with("tile")).collect();
    assert_eq!((tiles.len(), &tiles[0]["draw"], &tiles[0]["times"]), (1, &json!("tile walls"), &json!(6)));

    // 무작위 상자를 점마다 물은 것과 견준다
    let mut seed = 7u64;
    let mut dice = |n: i64| {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        ((seed >> 33) % n as u64) as i64
    };
    for _ in 0..60 {
        let (w, h) = (1 + dice(12), 1 + dice(12));
        let b = [dice(48 - w), dice(32 - h), w, h];
        let mut want: Vec<(String, u64)> = vec![];
        for p in (0..w * h).map(|i| (b[0] + i % w, b[1] + i / w)) {
            for o in watch::inspect(&s, None, Some(p)).unwrap()["painted_by_top_first"].as_array().unwrap() {
                let name = format!("{} {} {}", o["draw"].as_str().unwrap().split('[').next().unwrap(), o["at"], o["of"]);
                match want.iter_mut().find(|x| x.0 == name) {
                    Some(x) => x.1 += 1,
                    None => want.push((name, 1)),
                }
            }
        }
        let mut got: Vec<(String, u64)> = watch::region(&s, b).unwrap().iter().map(|o| (format!("{} {} {}", o["draw"].as_str().unwrap(), o["at"], o["of"]), o["pixels"].as_u64().unwrap())).collect();
        want.sort();
        got.sort();
        assert_eq!(got, want, "{b:?}");
    }
    for bad in [[48, 0, 1, 1], [0, 0, 0, 5], [-5, -5, 5, 5], [i64::MAX, 0, i64::MAX, 1]] {
        assert!(watch::region(&s, bad).is_err(), "{bad:?}");
    }
    // 그림의 이름에서 결과물로
    let shelf = t.shelf();
    assert_eq!(shelf.owners("hero"), ["art/hero.png"]);
    assert_eq!(shelf.owners("leaf"), ["sprite leaf"]);
    assert_eq!(shelf.owners("slime.walk[2]"), ["anim slime"]);
    assert!(shelf.owners("없음").is_empty() && shelf.owners("").is_empty());
}

#[test]
fn a_moment_opens_again_exactly() {
    let t = Temp::new("moment");
    let s = t.play("Right*8, _*3, A@5:6*2");
    let m = Moment::of(&s).unwrap();
    assert_eq!((m.tick, m.input.as_str()), (13, "Right*8, _*3, A@5:6*2"));
    let again = m.open(t.open()).unwrap();
    assert_eq!((again.mem(), again.tick()), (s.mem(), 13));
    // 소스가 바뀌면 다른 순간이라고 알 수 있다
    t.put("src/game.moru", GAME.replace("SPEED = 1", "SPEED = 2").as_bytes());
    assert_ne!(review::code(&t.open()), m.code);
    assert_ne!(m.open(t.open()).unwrap().mem(), s.mem());
    // 적힌 것이 이상하면 열지 않는다
    for (input, tick) in [("_*4000000000", 4_000_000_000u32), ("_*5", 6), ("_*600000", 600_000), ("Up*x", 1)] {
        assert!(Moment { input: input.into(), tick, ..m.clone() }.open(t.open()).is_err(), "{input}");
    }
    let odd = Session::of(t.open(), Setup { set: "x=3".into(), ..Setup::default() }).unwrap();
    assert!(Moment::of(&odd).is_err());
}

/// 지킬 곳은 점 하나만 달라도 알아채고, 그 밖이 달라진 것은 상관하지 않는다
#[test]
fn a_kept_place_notices_a_single_dot() {
    let t = Temp::new("keep");
    let s = t.play("Right*8");
    let mut r = Review {
        moment: Some(Moment::of(&s).unwrap()),
        notes: vec![note(1, [8, 12, 8, 4], true), note(2, [0, 0, 4, 4], false)],
        ..review::plain("draw", None, "sha256:x", Answer::Change, "얼굴은 그대로").unwrap()
    };
    review::seal(&t.open(), &mut r).unwrap();
    assert!(r.notes[0].pixels.is_some() && r.notes[1].pixels.is_none());
    let k = review::add(&t.fence(), &r).unwrap();
    let lost = || review::lost(&t.open(), &review::all(&t.fence()).unwrap());
    assert_eq!(lost(), []);
    // 상자 밖의 점 하나
    let dot = |x: usize, y: usize| {
        let mut px = vec![[200, 0, 0, 255]; 64];
        px[y * 8 + x] = [201, 0, 0, 255];
        t.put("art/hero.png", &picture::write(&Img { w: 8, h: 8, px }));
    };
    dot(0, 3);
    assert_eq!(lost(), []);
    dot(7, 7);
    assert_eq!((lost().len(), lost()[0].review, lost()[0].n, lost()[0].why.as_str()), (1, k, 1, "점이 달라짐"));
    // 되돌리면 다시 지켜진 것이다
    t.put("art/hero.png", &paint(8, 8, 200));
    assert_eq!(lost(), []);
    // 거기까지 갈 수 없게 되어도 사람이 봐야 한다
    let mut bad = r.clone();
    bad.moment.as_mut().unwrap().tick += 1;
    assert!(review::lost(&t.open(), &[(9, Ok(bad))])[0].why.starts_with("다시 볼 수 없음"));

    // 그림과 애니메이션의 장에도 단다
    for (of, clip, frame, area) in [("art/hero.png", None, vec![], [0, 0, 3, 3]), ("anim slime", Some("walk"), vec![1], [0, 0, 2, 2]), ("anim slime", Some("back"), vec![1], [6, 0, 2, 2])] {
        let mut n = note(1, area, true);
        (n.clip, n.frame) = (clip.map(String::from), frame);
        let mut r = Review { notes: vec![n], ..review::plain(of, None, "sha256:x", Answer::Change, "그대로").unwrap() };
        review::seal(&t.open(), &mut r).unwrap();
        let one = [(1, Ok(r))];
        assert_eq!(review::lost(&t.open(), &one), []);
        t.put("src/game.moru", GAME.replace("#20c040", "#20c041").as_bytes());
        t.put("art/hero.png", &paint(8, 8, 199));
        assert_eq!(review::lost(&t.open(), &one).len(), 1, "{of} {clip:?}");
        t.put("src/game.moru", GAME.as_bytes());
        t.put("art/hero.png", &paint(8, 8, 200));
    }
    let mut far = Review { notes: vec![note(1, [6, 6, 3, 3], true)], ..review::plain("art/hero.png", None, "h", Answer::Change, "x").unwrap() };
    assert!(review::seal(&t.open(), &mut far).is_err(), "그림 밖의 상자");
}

/// open → answered 는 AI 가, closed 는 사람만
#[test]
fn only_a_person_closes_a_note() {
    let t = Temp::new("notes");
    let k = review::add(&t.fence(), &review::plain("map cave", Some(2), "sha256:x", Answer::Change, "문이 좁다").unwrap()).unwrap();
    let now = || review::one(&t.fence(), k).unwrap().notes[0].clone();
    assert_eq!(now().state, State::Open);
    assert!(review::reply(&t.fence(), k, 1, " \n ").is_err() && review::reply(&t.fence(), k, 9, "x").is_err() && review::reply(&t.fence(), 77, 1, "x").is_err());
    review::reply(&t.fence(), k, 1, "두 칸으로 넓혔다").unwrap();
    assert_eq!((now().state, now().reply.as_deref()), (State::Answered, Some("두 칸으로 넓혔다")));
    // 보고 있는 사이에 답이 바뀌면 닫지 않는다
    let old = Close::of(&t.open(), k, 1).unwrap();
    review::reply(&t.fence(), k, 1, "세 칸으로 넓혔다").unwrap();
    assert!(old.accept().unwrap_err().contains("바뀜"));
    let c = Close::of(&t.open(), k, 1).unwrap();
    assert_ne!(c.id(), old.id());
    c.accept().unwrap();
    assert!(now().state == State::Closed && now().closed.is_some());
    // 닫은 것은 AI 가 다시 열지 못한다
    assert!(review::reply(&t.fence(), k, 1, "또 고쳤다").is_err() && c.accept().is_err());
    assert_eq!(now().state, State::Closed);
    // 명령줄로도: 단말이 아니면 닫거나 고를 수 없다
    let run = |a: &[&str]| Command::new(env!("CARGO_BIN_EXE_moru")).args(a).current_dir(&t.0).stdin(std::process::Stdio::null()).output().unwrap();
    let k = review::add(&t.fence(), &review::plain("map cave", Some(2), "sha256:x", Answer::Change, "또").unwrap()).unwrap();
    for a in [["accept", "--close", &format!("{k}.1")], ["accept", "--pick", "hero/A"], ["accept", "--of", "map cave"]] {
        assert_eq!(run(&a).status.code(), Some(2), "{a:?}");
    }
    assert!(run(&["reviews", "--answer", &format!("{k}.1"), "--say", "고침"]).status.success());
    assert_eq!(review::one(&t.fence(), k).unwrap().notes[0].state, State::Answered);
}

/// 승인한 것을 거절하면 승인이 아니다. 다시 승인하면 다시 승인이다
#[test]
fn a_later_answer_wins() {
    let t = Temp::new("later");
    t.check();
    assert_eq!(t.state("map cave"), "approval_required");
    t.yes("map cave").unwrap();
    assert_eq!(t.state("map cave"), "good");
    let hash = t.shelf().things["map cave"].hash.clone();
    let say = |a, h: &str| review::add(&t.fence(), &review::plain("map cave", Some(1), h, a, "아니다").unwrap()).unwrap();
    // 다른 내용의 거절과 수정 요청은 승인을 뒤집지 않는다
    say(Answer::Reject, "sha256:옛것");
    say(Answer::Change, &hash);
    assert_eq!(t.state("map cave"), "good");
    say(Answer::Reject, &hash);
    assert_eq!(t.state("map cave"), "approval_required");
    assert!(t.shelf().no("map cave").is_some());
    t.yes("map cave").unwrap();
    assert_eq!(t.state("map cave"), "good");
    let l = ledger::read(&t.fence()).unwrap().unwrap();
    assert_eq!(l["map cave"].approved.len(), 2, "이력은 지워지지 않는다");
}

fn add(t: &Temp, name: &str, of: &str, bytes: &[u8], say: &str) -> Result<String, String> {
    candidates::add(&t.0, name, candidates::New { of, bytes, say, by: Some(json!({ "agent": "artist" })), origin: Some(json!({ "from": "raw.png", "source": "직접", "license": "CC0-1.0" })) })
}

/// 후보는 고르기 전에 게임에 섞이지 않고, 고른 뒤에는 아무것도 사라지지 않는다
#[test]
fn candidates_stay_out_until_a_person_picks_one() {
    let t = Temp::new("pick");
    t.check();
    let (src, art) = (t.read("src/game.moru"), t.read("art/hero.png"));
    assert_eq!(add(&t, "hero", "art/hero.png", &paint(8, 8, 100), "어두운").unwrap(), "A");
    assert_eq!(add(&t, "hero", "art/hero.png", &paint(8, 8, 250), "밝은").unwrap(), "B");
    assert!(add(&t, "hero", "art/hero.png", &paint(8, 8, 250), "").unwrap_err().contains("똑같음"));
    assert!(add(&t, "hero", "art/hero.png", &paint(16, 8, 9), "").unwrap_err().contains("크기가 다름"));
    assert!(add(&t, "hero", "art/hero.png", b"not a png", "").is_err());
    assert!(add(&t, "hero", "art/other.png", &paint(8, 8, 9), "").unwrap_err().contains("다른 이름"));
    for (name, of) in [
        ("x", "../art/hero.png"),
        ("x", "art/../src/game.moru"),
        ("x", "spec/spec.moru"),
        ("x", "spec.lock"),
        ("x", ".moru/artifacts.json"),
        ("..", "art/hero.png"),
        ("a/b", "art/hero.png"),
        (".x", "art/hero.png"),
        ("x", "art/sub/hero.png"),
    ] {
        assert!(add(&t, name, of, &paint(8, 8, 9), "").is_err(), "{name} {of}");
    }
    assert!(t.read("art/hero.png") == art && t.read("src/game.moru") == src);
    assert_eq!(t.state("art/hero.png"), "approval_required");

    // 게임에 넣은 모습: 같은 입력, 같은 틱에서 그림만 다르다
    let m = Moment::of(&t.play("Right*8")).unwrap();
    let v = candidates::compare(&t.0, "hero", Some(&m)).unwrap();
    assert_eq!(v.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(), ["지금", "A", "B"]);
    let screens: Vec<_> = v.iter().map(|s| s.screen.as_ref().unwrap()).collect();
    let at = |s: &view::Image, x: usize, y: usize| s.px[y * 48 + x];
    assert_eq!(screens.iter().map(|s| at(s, 9, 13)).collect::<Vec<_>>(), [0xc80000, 0x640000, 0xfa0000]);
    assert!(screens.iter().all(|s| (s.w, s.h) == (48, 32) && at(s, 30, 12) == at(screens[0], 30, 12)));
    let apart = v[1].apart.as_ref().unwrap();
    assert!(v[0].apart.is_none() && apart["state_first_differs"].is_null() && apart["screen_first_differs"] == json!(0));

    // 고르기: 있던 것이 남고, 그 그림이 승인된다
    let pick = candidates::Pick::of(&t.0, "hero", "B").unwrap();
    assert_eq!((pick.why.len(), pick.pictures().iter().flatten().count()), (0, 2));
    assert_eq!(pick.accept("studio").unwrap(), None);
    assert_eq!((t.read("art/hero.png"), t.state("art/hero.png")), (paint(8, 8, 250), "good"));
    let set = candidates::one(&t.fence(), "hero").unwrap();
    let was = set.picked[0].was.clone().unwrap();
    assert!(t.read(&format!(".moru/candidates/hero/{was}")) == art && t.read(".moru/candidates/hero/A.png") == paint(8, 8, 100));
    let list: Value = serde_json::from_slice(&t.read("art/assets.json")).unwrap();
    assert_eq!((&list["hero.png"]["license"], &list["hero.png"]["version"]), (&json!("CC0-1.0"), &json!(1)));
    assert!(pick.accept("studio").is_err(), "같은 창으로 두 번");
    // 다른 결과물은 승인되지 않았다
    assert_eq!(t.state("map cave"), "approval_required");
}

/// 묻는 사이에 후보나 지금 것이 바뀌면 넣지 않는다
#[test]
fn a_pick_is_dropped_when_anything_moved() {
    let t = Temp::new("moved");
    t.check();
    add(&t, "hero", "art/hero.png", &paint(8, 8, 100), "").unwrap();
    let ask = || candidates::Pick::of(&t.0, "hero", "A").unwrap();
    let p = ask();
    t.put("art/hero.png", &paint(8, 8, 3));
    assert!(p.accept("studio").unwrap_err().contains("바뀜"));
    let p = ask();
    t.put(".moru/candidates/hero/A.png", &paint(8, 8, 101));
    assert!(p.accept("studio").is_err());
    assert!(!ask().why.is_empty(), "적힌 해시와 다른 파일은 고를 수 없다");
    assert_eq!(t.read("art/hero.png"), paint(8, 8, 3));
    // 손으로 고친 기록이 프로젝트 밖이나 승인 기록을 가리켜도 쓰지 않는다
    t.put(".moru/candidates/hero/A.png", &paint(8, 8, 100));
    for (from, to) in [("art/hero.png", "spec.lock"), ("art/hero.png", "../out.png"), ("\"A.png\"", "\"../../../src/game.moru\"")] {
        let set = String::from_utf8(t.read(".moru/candidates/hero/set.json")).unwrap();
        t.put(".moru/candidates/hero/set.json", set.replace(from, to).as_bytes());
        assert!(candidates::Pick::of(&t.0, "hero", "A").map_or(true, |p| p.accept("studio").is_err()), "{to}");
        t.put(".moru/candidates/hero/set.json", set.as_bytes());
    }
    assert!(!t.0.join("spec.lock").exists() && !t.0.join("../out.png").exists());
}

/// 규칙의 후보: 같은 입력을 두 판에 주고 무엇이 달라지는지 본다
#[test]
fn rules_are_compared_with_the_same_input() {
    let t = Temp::new("rules");
    t.check();
    let fast = GAME.replace("SPEED = 1", "SPEED = 3");
    assert!(add(&t, "speed", "src/game.moru", b"game {", "").unwrap_err().contains("컴파일되지 않음"));
    add(&t, "speed", "src/game.moru", fast.as_bytes(), "세 배 빠르게").unwrap();
    let m = Moment::of(&t.play("_*4, Right*6")).unwrap();
    let v = candidates::compare(&t.0, "speed", Some(&m)).unwrap();
    let a = v[1].apart.as_ref().unwrap();
    assert_eq!((&a["at_the_end"]["x"], &a["state_first_differs"], &a["input_first_differs"]), (&json!([6, 18]), &json!(5), &Value::Null));
    assert!(v[1].picture.is_none());
    let note = candidates::Pick::of(&t.0, "speed", "A").unwrap().accept("studio").unwrap();
    assert!(note.unwrap().contains("하나씩 승인"));
    assert_eq!(t.read("src/game.moru"), fast.as_bytes());
    assert!(t.0.join(".moru/candidates/speed/was-1.moru").exists());
}

/// 배포판은 결과물마다 준비되어야 나온다. 명세의 승인 하나로 나머지가 지나가지 않는다
#[test]
fn a_build_waits_for_every_artifact() {
    let t = Temp::new("build");
    let (runner, out) = (Path::new(env!("CARGO_BIN_EXE_moru")), t.0.join("game.exe"));
    let build = || bundle::build(&t.open(), runner, &out).map(|_| ()).map_err(|e| e.1);
    let spec = || moru::approval::Proposal::of(t.open()).unwrap().accept("studio").unwrap();
    assert!(build().unwrap_err().contains("명세가 미승인"));
    spec();
    // 대장을 쓰지 않는 프로젝트는 전과 똑같다
    build().unwrap();
    std::fs::remove_file(&out).unwrap();

    t.check();
    let why = build().unwrap_err();
    for n in ["art/hero.png", "map cave", "sound pick", "anim slime", "draw"] {
        assert!(why.contains(&format!("{n} — 승인 필요")), "{n}: {why}");
    }
    assert!(!why.contains("system go") && !out.exists());
    let rest: Vec<String> = t.shelf().states.iter().filter(|s| s.1.is.word() == "approval_required").map(|s| s.0.clone()).collect();
    let (last, first) = rest.split_last().unwrap();
    first.iter().for_each(|n| t.yes(n).unwrap());
    assert!(build().unwrap_err().contains(&format!("결과물 1가지가 아직 준비되지 않아 배포판을 만들지 않습니다:\n  {last} — 승인 필요")));
    t.yes(last).unwrap();
    build().unwrap();
    std::fs::remove_file(&out).unwrap();

    // 맵만 고치면 맵만 다시 승인한다. 다른 것의 승인은 그대로다
    t.put("src/game.moru", GAME.replace("\"......\"", "\"..#...\"").as_bytes());
    let why = t.blocked();
    assert!(why.len() == 1 && why[0].starts_with("map cave — 승인 필요"), "{why:?}");
    assert!(build().is_err());
    t.put("src/game.moru", GAME.as_bytes());
    assert_eq!(t.blocked(), Vec::<String>::new());

    // 지켜 달라던 곳이 바뀌었으면, 내용이 승인된 것이어도 사람이 다시 본다
    let mut r = Review { moment: Some(Moment::of(&t.play("_*3")).unwrap()), notes: vec![note(1, [0, 12, 8, 4], true)], ..review::plain("draw", None, "h", Answer::Change, "그대로").unwrap() };
    review::seal(&t.open(), &mut r).unwrap();
    r.notes[0].pixels = Some(sha256(b"other"));
    let k = review::add(&t.fence(), &r).unwrap();
    assert!(t.blocked().len() == 1 && build().unwrap_err().contains("지켜 달라던 곳"));
    Close::of(&t.open(), k, 1).unwrap().accept().unwrap();
    build().unwrap();
    std::fs::remove_file(&out).unwrap();

    // 플레이 기록이 더는 목표에 닿지 못하면 막는다
    t.put("spec/spec.moru", "intent FAR \"끝까지 간다\"\ngoal far for FAR: reach x == 20 within 600".as_bytes());
    spec();
    t.put("proof/play/walk.trace", b"seed 1\nRight*20\n");
    assert_eq!(t.blocked(), Vec::<String>::new());
    t.put("src/game.moru", GAME.replace("held(Key.Right)", "held(Key.Right) and t > 5").as_bytes());
    let why = build().unwrap_err();
    assert!(why.contains("proof/play/walk.trace") && why.contains("전에 닿던 목표에 닿지 못함"), "{why}");
    assert!(!out.exists());
}

/// 480x270 화면 전체를 묻는 시간. 주석을 달 때만 켜므로 화면 한 장에 5밀리초까지 괜찮다.
/// 화면을 8점짜리 타일로 가득 채우고 그림 120개와 비치는 것 셋을 얹는다
#[test]
fn finding_the_source_is_fast_enough() {
    let t = Temp::new("fast");
    let rows = "\"".to_string() + &"#".repeat(60) + "\" ";
    let game = format!(
        "game \"큰 화면\" {{ screen 480 270 }}
sprite hero = \"hero.png\"
palette {{ a: #20c040 }}
sprite leaf {{ {} }}
map field {{ {} }}
tiles ground = field size 8 {{ '#' = leaf }}
pool foes[120] {{ x: int[0 to 479] y: int[0 to 269] }}
state {{ t: int[0 to 999] = 0 }}
system born writes t, foes {{ if t < 120 {{ spawn foes {{ x: t * 37 % 470, y: t * 53 % 260 }} else {{ }} t = t + 1 }} }}
tick {{ born }}
draw {{ background(#000000) tiles(ground) for f in foes {{ image(hero, f.x, f.y) }} blend Alpha 40 {{ rect(0, 0, 480, 90, #ff0000) rect(0, 90, 480, 90, #00ff00) rect(0, 180, 480, 90, #0000ff) }} }}",
        "\"aaaaaaaa\" ".repeat(8),
        rows.repeat(34)
    );
    t.put("src/game.moru", game.as_bytes());
    let s = t.play("_*130");
    let mut took: Vec<u128> = (0..40)
        .map(|_| {
            let t = std::time::Instant::now();
            let v = watch::region(&s, [0, 0, 480, 270]).unwrap();
            assert!(v.len() == 40 && v[0]["draw"] == "rect");
            t.elapsed().as_micros()
        })
        .collect();
    took.sort();
    println!("480x270 전체 상자, 타일 2040개와 그림 120개: 가운데 {}µs, 가장 긴 것 {}µs", took[20], took[39]);
    // 목표는 5밀리초이고 잰 값은 docs/VISUAL_APPROVAL.md 에 있다. 여기서는 다른 시험과 함께 도는 느린 컴퓨터에서도 크게 느려진 것만 잡는다
    assert!(took[0] < 20_000, "{took:?}");
    // 보통 다는 크기의 상자
    let t = std::time::Instant::now();
    (0..40).for_each(|_| drop(watch::region(&s, [200, 100, 32, 32]).unwrap()));
    println!("32x32 상자: {}µs", t.elapsed().as_micros() / 40);
}
