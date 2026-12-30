//! 결과물 대장, 후보, 주석을 책상(desk)에서: 하나씩 승인하고, 거절하고, 견주고, 순간을 다시 열고, 주석을 닫는다.
//!
//! 셈이 맞는지는 엔진의 시험(tests/registry.rs, tests/review.rs)이 본다. 여기서는 Studio 를 지나도 같은지,
//! 그리고 승인에 이르는 길이 확인 창 하나뿐인지를 본다. 소리는 내지 않는다.

use moru::registry::{self, Ask, Input, Shelf};
use moru::review::{self, Answer};
use moru::snap::Img;
use moru::work::fake::Fake;
use moru::{candidates, ledger, picture, project};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::sync::Arc;
use std::time::{Duration, Instant};
use studio::consent::Letter;
use studio::desk::Desk;
use studio::looking::Said;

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
}
";

struct Place(PathBuf);

impl Place {
    fn new() -> Place {
        static N: AtomicU32 = AtomicU32::new(0);
        let p = Place(std::env::temp_dir().join(format!("moru-artifacts-{}-{}", std::process::id(), N.fetch_add(1, Relaxed))));
        let _ = fs::remove_dir_all(&p.0);
        p.put("src/game.moru", GAME.as_bytes());
        p.put("spec/spec.moru", b"");
        p.put("art/hero.png", &paint(8, 200));
        p
    }
    fn put(&self, path: &str, bytes: &[u8]) {
        fs::create_dir_all(self.0.join(path).parent().unwrap()).unwrap();
        fs::write(self.0.join(path), bytes).unwrap();
    }
    fn read(&self, path: &str) -> Vec<u8> {
        fs::read(self.0.join(path)).unwrap()
    }
    fn json(&self, path: &str) -> Value {
        serde_json::from_slice(&self.read(path)).unwrap()
    }
    fn open(&self) -> project::Project {
        project::open(&self.0).unwrap().ok().unwrap()
    }
    fn desk(&self) -> Desk {
        let d = Desk::new(false, Arc::new(Fake::of(vec![])), |_, _| {});
        d.open(&self.0).unwrap();
        until(&d, "첫 셈", |s| s["book"]["rows"].is_array());
        d
    }
    /// 대장을 시작하고 전체 검수까지 마친 책상
    fn checked(&self) -> Desk {
        let d = self.desk();
        d.begin().unwrap();
        inspect(&d);
        d
    }
    fn add(&self, name: &str, of: &str, bytes: &[u8]) {
        candidates::add(&self.0, name, candidates::New { of, bytes, say: "이런 것", by: None, origin: None }).unwrap();
    }
}
impl Drop for Place {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn paint(n: usize, red: u8) -> Vec<u8> {
    picture::write(&Img { w: n, h: n, px: vec![[red, 0, 0, 255]; n * n] })
}

fn all(dir: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut v = BTreeMap::new();
    for e in fs::read_dir(dir).unwrap().map(|e| e.unwrap().path()) {
        if e.is_dir() {
            v.extend(all(&e));
        } else {
            v.insert(e.clone(), fs::read(&e).unwrap());
        }
    }
    v
}

fn until(d: &Desk, what: &str, ok: impl Fn(&Value) -> bool) -> Value {
    let end = Instant::now() + Duration::from_secs(20);
    loop {
        let s = d.state();
        if ok(&s) {
            return s;
        }
        assert!(Instant::now() < end, "{what}: 기다려도 되지 않음. 지금 {s}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn row(s: &Value, name: &str) -> Value {
    s["book"]["rows"].as_array().and_then(|r| r.iter().find(|r| r["name"] == name)).cloned().unwrap_or_default()
}
/// 그 결과물이 그렇게 될 때까지
fn wait(d: &Desk, name: &str, ok: impl Fn(&Value) -> bool) -> Value {
    row(&until(d, name, |s| ok(&row(s, name))), name)
}
fn id(d: &Desk, name: &str) -> String {
    wait(d, name, |r| r["ask"]["id"].is_string())["ask"]["id"].as_str().unwrap().into()
}
fn inspect(d: &Desk) {
    d.inspect().unwrap();
    until(d, "전체 검수", |s| s["book"]["busy"] == false && s["book"]["rows"].as_array().is_some_and(|r| r.iter().all(|r| r["checked"] == true)));
}
/// 확인 창에서 좋다고 하고, 그 창에 적힌 것을 돌려준다
fn yes(d: &Desk, id: &str) -> Letter {
    let mut seen = None;
    d.approve(id, |l| {
        seen = Some(l.clone());
        Ok(true)
    })
    .unwrap();
    let s = d.state();
    assert_eq!(s["answer"]["good"], true, "{}", s["answer"]);
    seen.unwrap()
}
const NEVER: fn(&Letter) -> Result<bool, String> = |_| panic!("묻지 말아야 할 때 확인 창이 뜸");

fn mark(area: [i64; 4], keep: bool, say: &str) -> Said {
    serde_json::from_value(json!({ "box": area, "keep": keep, "say": say })).unwrap()
}

/// 결과물은 하나씩 승인된다. 터미널의 승인과 Studio 의 승인은 같은 곳에 같은 꼴로 적힌다
#[test]
fn artifacts_are_approved_one_at_a_time_and_both_sides_agree() {
    let p = Place::new();
    let d = p.desk();
    let s = d.state();
    assert_eq!(s["book"]["begun"], false);
    assert!(!p.0.join(".moru").exists(), "여는 것만으로 대장이 생김");
    assert!(d.approve(&id(&d, "map cave"), NEVER).unwrap_err().contains("대장"), "대장이 없는데 물음");
    d.begin().unwrap();
    let r = wait(&d, "map cave", |r| r["version"] == 1);
    assert_eq!((&r["checked"], &r["approved"]), (&json!(false), &json!(false)));
    assert!(d.approve(&id(&d, "map cave"), NEVER).unwrap_err().contains("검수"), "검수하지 않은 것을 물음");
    inspect(&d);
    let r = wait(&d, "map cave", |r| r["checked"] == true);
    assert_eq!((&r["state"], &r["approved"]), (&json!("approval_required"), &json!(false)), "검수 통과는 승인이 아니다");

    // 그만두면 아무것도 적히지 않고, 묻는 동안에도 그렇다
    let before = all(&p.0);
    d.approve(&id(&d, "map cave"), |_| {
        assert!(all(&p.0) == before);
        Ok(false)
    })
    .unwrap();
    assert!(all(&p.0) == before && d.state()["answer"]["good"] == false);

    let l = yes(&d, &id(&d, "map cave"));
    for part in ["src/game.moru:10", "처음 하는 승인", "map cave", "##..##", "이 결과물의 지금 내용만", "기계의 검수는 통과"] {
        assert!(l.body.contains(part), "{part}: {}", l.body);
    }
    wait(&d, "map cave", |r| r["approved"] == true && r["state"] == "good" && r["approval"]["via"] == "studio");
    let s = d.state();
    for n in ["art/hero.png", "anim slime", "sound pick"] {
        assert_eq!(row(&s, n)["approved"], false, "{n} 이(가) 덩달아 승인됨");
    }
    assert!(!p.0.join("spec.lock").exists());

    // 터미널에서 승인한 것이 보이고, 두 쪽의 목록이 같다
    let shelf = || Shelf::new(Input::of(&p.open()).unwrap(), ledger::read(&moru::fence::Fence::new(&p.0).unwrap()).unwrap().unwrap()).unwrap();
    Ask::of(&p.open(), &shelf(), "anim slime").unwrap().accept("terminal").unwrap();
    wait(&d, "anim slime", |r| r["approval"]["via"] == "terminal" && r["state"] == "good");
    let s = d.state();
    for r in registry::list(&shelf(), None) {
        let ours = row(&s, r["name"].as_str().unwrap());
        for k in ["state", "approved", "version", "hash", "checked", "why"] {
            assert_eq!(ours[k], r[k], "{} {k}", r["name"]);
        }
    }
    let book = p.json(".moru/artifacts.json").to_string();
    assert!(book.contains("\"via\":\"studio\"") && book.contains("\"via\":\"terminal\""));
    // 이미 승인한 것은 또 묻지 않는다
    assert!(d.approve(&id(&d, "map cave"), NEVER).is_err());

    // 승인한 것이 바뀌면 풀리고, 되돌리면 되살아난다. 명세를 승인해도 결과물은 그대로다
    p.put("src/game.moru", GAME.replace("##..##", "#...##").as_bytes());
    let r = wait(&d, "map cave", |r| r["state"] == "changed");
    assert_eq!(r["approved"], false);
    p.put("src/game.moru", GAME.as_bytes());
    wait(&d, "map cave", |r| r["state"] == "good" && r["approved"] == true);
    let spec = until(&d, "명세", |s| s["approval"]["id"].is_string())["approval"]["id"].as_str().unwrap().to_string();
    yes(&d, &spec);
    assert_eq!(wait(&d, "sound pick", |r| !r.is_null())["approved"], false);
}

/// 확인 창의 그림은 화면이 아니라 파일에서 읽은 것이다. 전에 승인한 것이 git 에 있으면 나란히 보인다
#[test]
fn the_window_shows_the_real_pictures() {
    let p = Place::new();
    let git = |args: &[&str]| {
        let o = std::process::Command::new("git")
            .arg("-C")
            .arg(&p.0)
            .args(["-c", "user.name=t", "-c", "user.email=t@t", "-c", "commit.gpgsign=false", "-c", "core.autocrlf=false"])
            .args(args)
            .output()
            .unwrap();
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    };
    let d = p.checked();
    yes(&d, &id(&d, "anim slime"));
    let l = yes(&d, &id(&d, "art/hero.png"));
    let shown = |l: &Letter| l.pictures.iter().map(|(n, i)| (n.clone(), i.w, i.px[0] >> 16 & 255)).collect::<Vec<_>>();
    assert_eq!(shown(&l), [("지금 것".to_string(), 8, 200)]);
    git(&["init", "-q"]);
    git(&["add", "-A"]);
    git(&["commit", "-q", "-m", "첫 그림"]);
    p.put("art/hero.png", &paint(8, 90));
    p.put("src/game.moru", GAME.replace("every 4", "every 5").as_bytes());
    wait(&d, "art/hero.png", |r| r["state"] == "changed");
    wait(&d, "anim slime", |r| r["state"] == "changed");
    inspect(&d);
    let mut l = None;
    d.approve(&id(&d, "art/hero.png"), |x| {
        l = Some(x.clone());
        Ok(false)
    })
    .unwrap();
    assert_eq!(shown(&l.unwrap()), [("전에 승인한 것".to_string(), 8, 200), ("지금 것".to_string(), 8, 90)]);

    // 애니메이션은 쓰인 그림이 모두 보인다
    d.approve(&id(&d, "anim slime"), |l| {
        let (n, i) = &l.pictures[1];
        assert_eq!((n.as_str(), i.w, i.h), ("지금 것 (그림 2장)", 17, 8));
        assert_eq!((i.px[0], i.px[9]), (0x5a0000, 0x20c040));
        assert!([8, 16].iter().all(|x| i.px[*x] >> 24 == 255), "그림 사이나 빈 점이 칠해짐");
        assert_eq!(l.pictures[0].0, "전에 승인한 것 (그림 2장)");
        Ok(false)
    })
    .unwrap();

    // 옛 버전: 목록, 그때의 글, 그때의 그림
    let a = d.artifact("art/hero.png").unwrap();
    let commit = a["past"][0]["commit"].as_str().unwrap().to_string();
    assert_eq!((&a["past"][0]["said"], &a["past"][0]["approved"]), (&json!("첫 그림"), &json!(true)));
    let red = |b: Vec<u8>| b[4 + u32::from_le_bytes(b[..4].try_into().unwrap()) as usize];
    assert_eq!((red(d.picture("art/hero.png", None).unwrap()), red(d.picture("art/hero.png", Some(&commit)).unwrap())), (90, 200));
    p.put("src/game.moru", GAME.replace("##..##", "#...##").as_bytes());
    wait(&d, "map cave", |r| r["state"] == "changed");
    let (now, was) = (d.artifact("map cave").unwrap(), d.before("map cave", &commit).unwrap());
    assert!(now["written"].as_str().unwrap().contains("#...##") && was["written"].as_str().unwrap().contains("##..##"));
    // 프로젝트에 없는 것과 엉뚱한 커밋은 보이지 않는다
    for (n, c) in [("map cave", "HEAD"), ("map cave", "../x"), ("../secret", commit.as_str()), ("src/game.moru", commit.as_str())] {
        assert!(d.before(n, c).is_err(), "{n} {c}");
    }
    assert!(d.artifact("../spec.lock").is_err() && d.picture("map cave", None).is_err());
}

/// 화면이 지어낸 것, 옛것, 묻는 사이에 바뀐 것은 승인되지 않는다
#[test]
fn a_moved_or_forged_artifact_is_not_approved() {
    let p = Place::new();
    let d = p.checked();
    let good = id(&d, "map cave");
    let hash = wait(&d, "map cave", |_| true)["hash"].as_str().unwrap().to_string();
    for bad in ["map cave", hash.as_str(), "", &good.to_uppercase(), ".moru/artifacts.json"] {
        assert!(d.approve(bad, NEVER).is_err(), "{bad}");
    }
    let approved = || fs::read_to_string(p.0.join(".moru/artifacts.json")).map_or(0, |t| t.matches("\"via\"").count());
    let refused = |what: &str, change: &dyn Fn()| {
        d.approve(&id(&d, "map cave"), |_| {
            change();
            Ok(true)
        })
        .unwrap();
        assert_eq!((&d.state()["answer"]["good"], approved()), (&json!(false), 0), "{what}");
    };
    refused("내용이 바뀜", &|| p.put("src/game.moru", GAME.replace("##..##", "#...##").as_bytes()));
    p.put("src/game.moru", GAME.as_bytes());
    wait(&d, "map cave", |r| r["state"] == "approval_required" && r["hash"] == hash.as_str());
    refused("소스를 읽을 수 없음", &|| p.put("src/game.moru", b"game {"));
    until(&d, "읽지 못함", |s| s["book"]["trouble"].is_string());
    assert!(d.approve(&good, NEVER).is_err());
    p.put("src/game.moru", GAME.as_bytes());
    wait(&d, "map cave", |r| r["state"] == "approval_required");
    refused("대장이 사라짐", &|| fs::remove_file(p.0.join(".moru/artifacts.json")).unwrap());
}

/// 화면이 부를 수 있는 나머지 명령(review)을 다 돌려도 아무것도 승인되지 않고, 주석도 닫히지 않는다
#[test]
fn nothing_but_the_window_grants_anything() {
    let p = Place::new();
    let d = p.checked();
    p.add("hero", "art/hero.png", &paint(8, 90));
    let set = until(&d, "후보", |s| s["book"]["sets"][0]["id"].is_string())["book"]["sets"][0].clone();
    let grants = || {
        let v = p.json(".moru/artifacts.json");
        let yes: usize = v.as_object().unwrap().values().filter_map(|e| e["approved"].as_array()).map(|a| a.len()).sum();
        (yes, p.0.join("spec.lock").exists(), p.read("art/hero.png"), p.read("src/game.moru"), p.json(".moru/candidates/hero/set.json"))
    };
    let before = grants();
    assert_eq!((before.0, before.1), (0, false));
    let ids = [id(&d, "map cave"), id(&d, "art/hero.png"), set["id"].as_str().unwrap().into(), set["choices"][0]["id"].as_str().unwrap().into()];
    for i in &ids {
        assert!(d.refuse(i, Answer::Approve, "승인").is_err());
        assert!(d.note(i, Answer::Approve, vec![mark([0, 0, 4, 4], false, "승인")], false).is_err());
        assert!(d.refuse(i, Answer::Change, "이렇게").is_ok());
    }
    assert!(d.approve(&ids[2], NEVER).is_err(), "후보 묶음을 통째로 승인하려 함");
    d.begin().unwrap();
    inspect(&d);
    d.still().unwrap();
    d.goto(1).unwrap();
    d.point([0, 0, 48, 32]).unwrap();
    d.note(&id(&d, "art/hero.png"), Answer::Change, vec![mark([0, 8, 4, 4], true, "")], true).unwrap();
    d.visit(Some(5)).unwrap();
    d.hear("sound pick").unwrap();
    d.hush();
    d.compare("hero", "still").unwrap();
    d.compare("hero", "5").unwrap();
    d.artifact("map cave").unwrap();
    d.picture("anim slime", None).unwrap();
    assert!(grants() == before);
    let s = until(&d, "답이 다 보이기", |s| s["book"]["reviews"].as_array().is_some_and(|r| r.len() == 5));
    assert!(s["book"]["reviews"].as_array().unwrap().iter().all(|r| r["notes"].as_array().unwrap().iter().all(|n| n["state"] == "open")));
}

/// 거절하면 승인된 것도 풀리고, 고친 뒤 다시 승인할 수 있다
#[test]
fn a_refused_artifact_waits_for_a_person_again() {
    let p = Place::new();
    let d = p.checked();
    yes(&d, &id(&d, "sound pick"));
    let r = wait(&d, "sound pick", |r| r["approved"] == true && r["ask"]["why"][0].is_string());
    d.refuse(r["ask"]["id"].as_str().unwrap(), Answer::Reject, "너무 날카롭다").unwrap();
    let r = wait(&d, "sound pick", |r| r["refused"] == 1);
    assert_eq!((&r["approved"], &r["state"]), (&json!(false), &json!("approval_required")));
    let v = p.json(".moru/reviews/1.json");
    assert_eq!((&v["of"], &v["answer"], &v["version"], &v["notes"][0]["say"]), (&json!("sound pick"), &json!("reject"), &json!(1), &json!("너무 날카롭다")));
    yes(&d, &id(&d, "sound pick"));
    wait(&d, "sound pick", |r| r["approved"] == true && r["refused"].is_null());
}

/// 듣지 않은 소리는 확인 창이 그렇다고 말한다. 들었다고 승인되는 것은 아니다
#[test]
fn an_unheard_sound_says_so() {
    let p = Place::new();
    let d = p.checked();
    let body = |d: &Desk| {
        let mut b = String::new();
        d.approve(&id(d, "sound pick"), |l| {
            b = l.body.clone();
            assert!(l.agree.contains("들어 보았고"));
            Ok(false)
        })
        .unwrap();
        b
    };
    assert!(body(&d).contains("아직 들려주지 않았습니다"));
    assert!(d.hear("sound nothing").is_err() && d.hear("map cave").is_err());
    assert!(d.hear("sound pick").unwrap() > 20);
    assert!(!body(&d).contains("아직 들려주지 않았습니다"));
    assert_eq!(wait(&d, "sound pick", |_| true)["approved"], false);
    // 소리가 바뀌면 들은 적이 없는 것이다
    p.put("src/game.moru", GAME.replace("preset: Pickup", "preset: Coin").as_bytes());
    wait(&d, "sound pick", |r| r["state"] == "changed");
    inspect(&d);
    assert!(body(&d).contains("아직 들려주지 않았습니다"));
}

/// 멈춘 순간에 단 주석은 무엇이 그렸는지와 함께 적히고, 새 코드에서 같은 순간이 다시 열린다
#[test]
fn a_note_on_the_screen_knows_its_source_and_its_moment() {
    let p = Place::new();
    let d = p.checked();
    assert!(d.point([0, 0, 4, 4]).is_err() && d.goto(0).is_err() && d.visit(None).is_err());
    d.still().unwrap();
    let s = d.state();
    assert_eq!((&s["run"]["is"], &s["run"]["tick"]), (&json!("still"), &json!(1)));

    // 놀다가 멈추면 그 틱이고, 지나온 곳으로만 갈 수 있다
    d.run();
    std::thread::sleep(Duration::from_millis(200));
    d.still().unwrap();
    let last = d.state()["run"]["last"].as_u64().unwrap() as u32;
    assert!(last > 3);
    d.goto(3).unwrap();
    assert_eq!(d.state()["run"]["tick"], 3);

    // 반투명한 것 아래까지, 그리고 풀의 몇 번째인가까지
    let v = d.point([10, 12, 2, 2]).unwrap();
    let foe = v.iter().find(|o| o["of"] == "foes[0]").unwrap();
    assert_eq!((&foe["at"], &foe["made"]), (&json!("src/game.moru:19"), &json!(["sprite leaf"])), "{foe}");
    let v = d.point([0, 9, 2, 2]).unwrap();
    assert_eq!((&v[0]["blend"]["strength"], &v[0]["made"], &v[1]["made"]), (&json!(50), &json!(["draw"]), &json!(["art/hero.png"])), "{v:?}");
    assert!(d.point([48, 0, 9, 9]).is_err() && d.point([4, 4, -2, 2]).is_err() && d.point([i64::MAX, 0, i64::MAX, 1]).is_err());

    let hero = id(&d, "art/hero.png");
    assert!(d.note(&hero, Answer::Change, vec![], true).is_err());
    assert!(d.note(&hero, Answer::Change, vec![mark([0, 8, 4, 4], false, " ")], true).unwrap_err().contains("무엇을 고칠지"));
    d.note(&hero, Answer::Change, vec![mark([0, 13, 4, 2], false, "눈을 더 크게"), mark([24, 0, 8, 8], true, "")], true).unwrap();
    let v = p.json(".moru/reviews/1.json");
    assert_eq!((&v["of"], &v["moment"]["tick"], &v["notes"][0]["box"]), (&json!("art/hero.png"), &json!(3), &json!([0, 13, 4, 2])));
    assert_eq!((&v["notes"][0]["drawn_by"][0]["at"], &v["notes"][0]["drawn_by"][0]["sprite"]), (&json!("src/game.moru:20"), &json!("hero")));
    assert!(v["notes"][1]["pixels"].is_string() && v["notes"][0]["pixels"].is_null());

    // 화면이 출처나 상태를 지어내 넘기지 못한다
    for forged in [json!({ "say": "x", "state": "closed" }), json!({ "say": "x", "drawn_by": [] }), json!({ "say": "x", "pixels": "sha256:0" })] {
        assert!(serde_json::from_value::<Said>(forged).is_err());
    }

    // 코드가 바뀌면 낡은 화면에는 달지 못하고, 다시 열면 같은 틱의 새 화면이다. 지킬 곳이 달라진 것이 드러난다
    p.put("src/game.moru", GAME.replace("background(#000000)", "background(#101010)").as_bytes());
    until(&d, "낡음", |s| s["stale"] == true && s["book"]["reviews"][0]["notes"][1]["lost"].is_string());
    assert!(d.note(&id(&d, "art/hero.png"), Answer::Change, vec![mark([0, 0, 1, 1], false, "여기")], true).unwrap_err().contains("바뀌었습니다"));
    d.visit(None).unwrap();
    let s = d.state();
    assert_eq!((&s["run"]["tick"], &s["stale"], &s["run"]["last"]), (&json!(3), &json!(false), &json!(3)));
    d.stop();
    assert_eq!(d.state()["run"]["is"], "off");
    d.visit(Some(1)).unwrap();
    assert_eq!((&d.state()["run"]["tick"], &d.state()["run"]["review"]), (&json!(3), &json!(1)));
    assert!(d.visit(Some(9)).is_err());
}

/// 주석은 AI 가 답해도 열려 있고, 사람이 확인 창에서 닫는다. 지킬 곳이 달라졌으면 창이 그렇다고 말한다
#[test]
fn only_the_window_closes_a_note() {
    let p = Place::new();
    let d = p.checked();
    d.still().unwrap();
    d.note(&id(&d, "draw"), Answer::Change, vec![mark([20, 0, 8, 8], true, "하늘은 그대로")], true).unwrap();
    let close = |s: &Value| s["book"]["reviews"][0]["notes"][0]["close"].as_str().map(String::from);
    let first = close(&until(&d, "주석", |s| close(s).is_some())).unwrap();
    p.put("src/game.moru", GAME.replace("background(#000000)", "background(#101010)").as_bytes());
    let f = moru::fence::Fence::new(&p.0).unwrap();
    review::reply(&f, 1, 1, "하늘을 밝혔습니다").unwrap();
    let s = until(&d, "AI 의 답", |s| s["book"]["reviews"][0]["notes"][0]["state"] == "answered" && s["book"]["reviews"][0]["notes"][0]["lost"].is_string());
    let second = close(&s).unwrap();
    assert!(first != second && d.approve(&first, NEVER).is_err(), "답하기 전의 것으로 닫음");
    // 묻는 사이에 답이 바뀌면 닫지 않는다
    d.approve(&second, |_| {
        review::reply(&f, 1, 1, "사실은 아무것도 안 했습니다").unwrap();
        Ok(true)
    })
    .unwrap();
    assert_eq!((&d.state()["answer"]["good"], &p.json(".moru/reviews/1.json")["notes"][0]["state"]), (&json!(false), &json!("answered")));
    let third = close(&until(&d, "바뀐 답", |s| close(s).is_some_and(|c| c != second))).unwrap();
    let l = yes(&d, &third);
    for part in ["하늘은 그대로", "사실은 아무것도", "바꾸지 말라고 한 곳", "주의"] {
        assert!(l.body.contains(part), "{part}: {}", l.body);
    }
    let s = until(&d, "닫힘", |s| s["book"]["reviews"][0]["notes"][0]["state"] == "closed");
    assert!(close(&s).is_none());
    assert!(review::reply(&f, 1, 1, "다시").is_err());
}

/// 후보: 같은 순간의 게임에 넣어 견주고, 하나를 고르면 그 그림만 승인된다. 고르지 않은 것도 남는다
#[test]
fn candidates_are_compared_in_the_game_and_picked_in_the_window() {
    let p = Place::new();
    let d = p.checked();
    p.add("hero", "art/hero.png", &paint(8, 90));
    p.add("hero", "art/hero.png", &paint(8, 250));
    let s = until(&d, "후보", |s| s["book"]["sets"][0]["choices"].as_array().is_some_and(|c| c.len() == 2 && c[1]["id"].is_string()));
    let set = &s["book"]["sets"][0];
    d.still().unwrap();
    let b = d.compare("hero", "still").unwrap();
    let n = u32::from_le_bytes(b[..4].try_into().unwrap()) as usize;
    let head: Value = serde_json::from_slice(&b[4..4 + n]).unwrap();
    assert_eq!(head["shown"].as_array().unwrap().iter().map(|s| s["name"].as_str().unwrap()).collect::<Vec<_>>(), ["지금", "A", "B"]);
    assert_eq!(head["images"], json!([[8, 8], [48, 32], [8, 8], [48, 32], [8, 8], [48, 32]]));
    // 게임 화면에서 그림이 놓인 점 (0, 13) 의 빨강
    let size = |k: usize| (0..k).map(|i| head["images"][i][0].as_u64().unwrap() * head["images"][i][1].as_u64().unwrap() * 4).sum::<u64>() as usize;
    assert_eq!([1, 3, 5].map(|k| b[4 + n + size(k) + 13 * 48 * 4]), [200, 90, 250]);
    assert!(d.compare("nothing", "first").is_err() && d.compare("../x", "first").is_err() && d.compare("hero", "7").is_err());

    // 골랐다가 그 사이에 후보가 바뀌면 넣지 않는다
    let (a, b) = (set["choices"][0]["id"].as_str().unwrap(), set["choices"][1]["id"].as_str().unwrap());
    d.approve(a, |_| {
        p.put(".moru/candidates/hero/A.png", &paint(8, 1));
        Ok(true)
    })
    .unwrap();
    assert!(d.state()["answer"]["good"] == false && p.read("art/hero.png") == paint(8, 200));
    p.put(".moru/candidates/hero/A.png", &paint(8, 90));
    until(&d, "되돌린 후보", |s| s["book"]["sets"][0]["choices"][1]["id"] == b);
    let l = yes(&d, b);
    assert_eq!(l.pictures.iter().map(|(n, i)| (n.as_str(), i.px[0] >> 16 & 255)).collect::<Vec<_>>(), [("지금 것", 200), ("후보 B", 250)]);
    assert!(p.read("art/hero.png") == paint(8, 250) && p.read(".moru/candidates/hero/A.png") == paint(8, 90));
    wait(&d, "art/hero.png", |r| r["approved"] == true && r["approval"]["via"] == "studio");
    let s = until(&d, "고른 것", |s| s["book"]["sets"][0]["picked"]["choice"] == "B");
    assert_eq!(row(&s, "map cave")["approved"], false);

    // 모두 거절하고 섞어 달라고 하기
    let set = s["book"]["sets"][0].clone();
    d.refuse(set["id"].as_str().unwrap(), Answer::Reject, "둘 다 아니다").unwrap();
    d.refuse(set["choices"][0]["id"].as_str().unwrap(), Answer::Change, "A의 머리에 B의 색을 적용").unwrap();
    assert_eq!((&p.json(".moru/reviews/1.json")["candidate"], &p.json(".moru/reviews/2.json")["candidate"]), (&json!("hero"), &json!("hero/A")));
    assert_eq!(p.json(".moru/reviews/2.json")["notes"][0]["say"], "A의 머리에 B의 색을 적용");
}
