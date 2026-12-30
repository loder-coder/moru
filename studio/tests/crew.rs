//! 작업의 시험: 창 없이, 가짜 실행기로. 적기, 확인 창을 지나 맡기기, 하는 동안의 소식, 멈추기, 물음에 답하기, 승인까지.

use moru::work::fake::{done, Act, Fake};
use moru::work::runtime::AgentRuntime;
use serde_json::{json, Value};
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use studio::consent::Letter;
use studio::crew::Installed;
use studio::desk::Desk;

const GAME: &str = "game \"일터\" { screen 32 32 }
state { x: int[0 to 31] = 0 }
sprite rock { \"KK\" \"KK\" }
system walk writes x { if held(Key.Right) { x = min(x + 1, 31) } }
tick { walk }
draw { background(#000000) image(rock, x, 8) }
";
const COIN: &str = "sprite coin {\n  \"KK\"\n  \"KY\"\n}\n";

struct Place {
    dir: PathBuf,
    /// 화면에 보낸 소식들
    told: Arc<Mutex<Vec<(&'static str, Value)>>>,
}
impl Drop for Place {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

impl Place {
    fn new() -> Place {
        static N: AtomicU32 = AtomicU32::new(0);
        let p = Place { dir: std::env::temp_dir().join(format!("moru-crew-{}-{}", std::process::id(), N.fetch_add(1, Relaxed))), told: Arc::default() };
        p.put("src/game.moru", GAME);
        p.put("spec/spec.moru", "");
        let agent = json!({
            "id": "plum", "role": "작은 그림을 찍는다", "needs": [], "context": ["@task", "@failure"], "makes": [{ "kind": "sprite", "at": "src/art-*.moru" }],
            "tools": ["files", "moru:check"], "writes": ["src/art-*.moru"], "done": [{ "check": "check" }], "approve": [{ "kind": "sprite", "when": "first" }],
            "fail": { "tries": 2, "minutes": 5, "cost_usd": 0, "then": "ask" }
        });
        p.put(".moru/agents/plum/agent.json", &agent.to_string());
        p.put(".moru/agents/plum/prompt.md", "글자로 찍는다.");
        p
    }
    fn put(&self, path: &str, text: &str) {
        fs::create_dir_all(self.dir.join(path).parent().unwrap()).unwrap();
        fs::write(self.dir.join(path), text).unwrap();
    }
    fn get(&self, path: &str) -> String {
        fs::read_to_string(self.dir.join(path)).unwrap_or_default()
    }
    fn desk(&self, runtime: Arc<dyn AgentRuntime>) -> Desk {
        let told = self.told.clone();
        let d = Desk::new(false, runtime, move |n, v| told.lock().unwrap().push((n, v)));
        d.open(&self.dir).unwrap();
        until(&d, "실행기를 찾기", |s| !s["crew"]["runtime"].is_null() && s["book"]["rows"].is_array());
        d
    }
    /// 대장까지 시작한 책상
    fn ready(&self, scripts: Vec<Vec<Act>>) -> (Desk, Arc<Fake>) {
        let fake = Arc::new(Fake::of(scripts));
        let d = self.desk(fake.clone());
        d.begin().unwrap();
        until(&d, "대장", |s| s["book"]["begun"] == true);
        (d, fake)
    }
}

fn until(d: &Desk, what: &str, ok: impl Fn(&Value) -> bool) -> Value {
    let end = Instant::now() + Duration::from_secs(20);
    loop {
        let s = d.state();
        if ok(&s) {
            return s;
        }
        assert!(Instant::now() < end, "{what}: 기다려도 되지 않음. 지금 {} {} {}", s["crew"], s["live"], s["answer"]);
        std::thread::sleep(Duration::from_millis(5));
    }
}
fn is(s: &Value, k: usize) -> &str {
    s["crew"]["tasks"][k - 1]["is"].as_str().unwrap_or("")
}
/// 맡길 수 있게 된 작업의 이름표
fn id(d: &Desk, k: usize) -> String {
    let s = until(d, "맡길 수 있기", |s| s["live"].is_null() && s["crew"]["tasks"][k - 1]["ask"]["why"] == json!([]));
    s["crew"]["tasks"][k - 1]["ask"]["id"].as_str().unwrap().into()
}
fn yes(_: &Letter) -> Result<bool, String> {
    Ok(true)
}

#[test]
fn a_task_goes_through_the_window_and_waits_for_approval() {
    let p = Place::new();
    let (d, fake) = p.ready(vec![vec![Act::Say("작은 동전을 찍는다"), Act::Tool("moru:check", json!({}), true, "좋다"), Act::Write("src/art-coin.moru", COIN.into()), done(&["src/art-coin.moru"])]]);
    assert!(d.task("plum", "동전", "src/game.moru").unwrap_err().contains("정의보다 넓은"), "정의보다 넓은 작업이 적힘");
    assert!(d.task("none", "동전", "").is_err() && d.task("plum", " ", "").is_err());
    assert_eq!(d.task("plum", "동전 그림\u{202e}을 만든다", "src/art-coin.moru").unwrap(), 1);
    let id = id(&d, 1);

    // 창에는 할 일, 쓸 곳, 지침, 무엇이 어디로 가는지가 다 있다. 그만두면 아무 일도 없다
    let mut seen = None;
    d.approve(&id, |l| {
        seen = Some(l.clone());
        Ok(false)
    })
    .unwrap();
    let l = seen.unwrap();
    for has in
        ["동전 그림\\u{202e}을 만든다", "plum (작은 그림을 찍는다)", "쓸 수 있는 곳: src/art-coin.moru", "files, moru:check", "시도 2번, 모두 5분", "moru check", "그쪽 서버로 간다", "글자로 찍는다."]
    {
        assert!(l.body.contains(has), "{has} 가 창에 없음: {}", l.body);
    }
    assert!(l.head.contains("1번 작업") && l.yes == "맡기기" && l.pictures.is_empty());
    assert_eq!((&d.state()["answer"], fake.orders.lock().unwrap().len()), (&json!({ "good": false, "said": "맡기지 않았습니다", "work": true }), 0));

    // 맡기면 하는 동안의 소식이 오고, 끝나면 승인을 기다린다
    d.approve(&id, yes).unwrap();
    assert_eq!(d.state()["answer"]["said"], "1번 작업을 맡겼습니다");
    let s = until(&d, "끝나기", |s| s["live"].is_null() && is(s, 1) == "approval_required");
    let t = &s["crew"]["tasks"][0];
    assert_eq!(
        (&t["made"][0]["name"], &t["made"][0]["waits"], &t["files"], &t["ask"], &t["run"]),
        (&json!("sprite coin"), &json!(true), &json!(["src/art-coin.moru (새로 생김)"]), &Value::Null, &json!("1-1"))
    );
    let live: Vec<Value> = p.told.lock().unwrap().iter().filter(|x| x.0 == "live").map(|x| x.1.clone()).collect();
    assert!(!live.is_empty() && live.iter().all(|v| v["task"] == 1 && v["agent"] == "plum" && v["seconds"].is_u64()), "{live:?}");

    // 기록에는 AI 가 한 일과 조율자가 확인한 것이 있다
    let log = d.log("1-1").unwrap();
    assert!(log["lines"].to_string().contains("작은 동전을 찍는다") && log["lines"].to_string().contains("[moru:check]"));
    assert!(log["checks"].as_array().unwrap().iter().any(|c| c["kind"] == "proved" && c["ok"] == true), "{log}");
    for bad in ["1-9", "../1-1", "1", "", "1-1/../../x"] {
        assert!(d.log(bad).is_err(), "{bad}");
    }

    // 승인은 있던 길로 한다. 그제야 작업이 끝난다
    let ask = until(&d, "결과물", |s| s["book"]["rows"].as_array().unwrap().iter().any(|r| r["name"] == "sprite coin"))["book"]["rows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["name"] == "sprite coin")
        .unwrap()["ask"]["id"]
        .as_str()
        .unwrap()
        .to_string();
    until(&d, "검수", |s| !s["check"].is_null());
    d.approve(&ask, yes).unwrap();
    until(&d, "작업이 끝나기", |s| is(s, 1) == "done");
}

#[test]
fn stopping_and_answering() {
    let p = Place::new();
    let ask = json!({ "status": "blocked", "files": [], "evidence": [], "guesses": [], "questions": ["금색인가 은색인가"] });
    let (d, fake) = p.ready(vec![
        vec![Act::Write("src/art-half.moru", "sprite half { \"K\" }\n".into()), Act::Hang],
        vec![Act::Report(ask)],
        vec![Act::Write("src/art-coin.moru", COIN.into()), done(&["src/art-coin.moru"])],
    ]);
    d.task("plum", "동전", "").unwrap();
    d.task("plum", "나중 것", "").unwrap();
    d.approve(&id(&d, 1), yes).unwrap();
    until(&d, "하는 중", |s| s["live"]["is"] == "running" && s["live"]["run"] == "1-1");
    // 하는 동안에는 다른 것을 맡기거나 다른 프로젝트를 열 수 없다
    let other = d.state()["crew"]["tasks"][1]["ask"]["id"].as_str().unwrap_or("").to_string();
    assert!(d.approve(&other, |_| panic!("하는 동안 창이 뜸")).unwrap_err().contains("하던 작업"));
    assert!(d.open(&p.dir).unwrap_err().contains("하던 작업"));
    d.cancel();
    let s = until(&d, "멈추기", |s| s["live"].is_null() && is(s, 1) == "blocked");
    assert_eq!((&s["crew"]["tasks"][0]["why"], &s["crew"]["tasks"][0]["files"]), (&json!(["사람이 멈춤"]), &json!(["src/art-half.moru (새로 생김)"])));

    // 다시 맡기면 묻고, 답하면 그 답이 간다. 답하기 전의 창은 답한 뒤에는 쓸 수 없다
    d.approve(&id(&d, 1), yes).unwrap();
    let s = until(&d, "묻기", |s| s["live"].is_null() && s["crew"]["tasks"][0]["asked"] == true);
    assert!(s["crew"]["tasks"][0]["why"].to_string().contains("금색인가 은색인가"));
    let old = id(&d, 1);
    d.tell(1, "금색").unwrap();
    assert!(d.tell(9, "없는 작업").is_err() && d.tell(1, "  ").is_err());
    until(&d, "적힌 답", |s| s["crew"]["tasks"][0]["said"] == json!(["금색"]));
    assert!(d.approve(&old, |_| panic!("지난 것으로 창이 뜸")).is_err());
    let mut body = String::new();
    d.approve(&id(&d, 1), |l| {
        body = l.body.clone();
        Ok(true)
    })
    .unwrap();
    assert!(body.contains("금색인가 은색인가") && body.contains("덧붙인 말:\n  - 금색"), "{body}");
    until(&d, "끝나기", |s| s["live"].is_null() && is(s, 1) == "approval_required");
    assert!(fake.orders.lock().unwrap()[2].ask.contains("금색"));
}

#[test]
fn what_was_shown_is_what_is_started() {
    let p = Place::new();
    let (d, fake) = p.ready(vec![vec![Act::Write("src/art-coin.moru", COIN.into()), done(&[])]]);
    d.task("plum", "동전", "").unwrap();
    // 창이 떠 있는 동안 지침이 바뀌었다
    d.approve(&id(&d, 1), |_| {
        p.put(".moru/agents/plum/prompt.md", "다른 지침");
        Ok(true)
    })
    .unwrap();
    until(&d, "시작하지 않은 까닭", |s| s["live"].is_null() && s["answer"]["said"].as_str().is_some_and(|t| t.contains("보고 맡긴 것과 지금의 것이 다름")));
    assert!(fake.orders.lock().unwrap().is_empty() && p.get("src/art-coin.moru").is_empty());
}

#[test]
fn a_task_that_cannot_start_says_why() {
    let p = Place::new();
    let why = |s: &Value| s["crew"]["tasks"][0]["ask"]["why"].to_string();
    // 대장을 아직 쓰지 않고, 실행기도 없다
    let d = p.desk(Arc::new(Fake { missing: Some("Claude Code 가 설치되어 있지 않음"), ..Fake::default() }));
    d.task("plum", "동전", "").unwrap();
    let s = until(&d, "까닭", |s| why(s).contains("대장을 시작") && why(s).contains("설치되어 있지 않음"));
    let id = s["crew"]["tasks"][0]["ask"]["id"].as_str().unwrap().to_string();
    assert!(d.approve(&id, |_| panic!("맡길 수 없는데 창이 뜸")).is_err());
    drop(d);
    // 쓴 만큼 돈이 나가는 로그인인데 한도가 0 이다
    let d = p.desk(Arc::new(Fake { billed: true, ..Fake::default() }));
    until(&d, "돈", |s| why(s).contains("비용 한도(cost_usd)가 0"));
    drop(d);
    // 정의가 망가지면 그 정의의 작업만 막히고, 까닭이 보인다
    p.put(".moru/agents/plum/agent.json", "{}");
    let d = p.desk(Arc::new(Fake::default()));
    let s = until(&d, "막힌 작업", |s| is(s, 1) == "blocked");
    assert!(s["crew"]["agents"][0]["trouble"].is_string() && s["crew"]["tasks"][0]["ask"].is_null());
}

/// 창을 닫으면 하던 것을 멈추고 확인까지 마친 뒤에 나간다
#[test]
fn leaving_finishes_the_watch() {
    let p = Place::new();
    let (d, _) = p.ready(vec![vec![Act::Write("src/art-half.moru", "sprite half { \"K\" }\n".into()), Act::Write("spec.lock", b"{}".to_vec()), Act::Hang]]);
    d.task("plum", "동전", "").unwrap();
    d.approve(&id(&d, 1), yes).unwrap();
    until(&d, "하는 중", |s| s["live"]["run"] == "1-1");
    let end = Instant::now() + Duration::from_secs(5);
    while p.get("spec.lock").is_empty() && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(5));
    }
    d.leave();
    let state: Value = serde_json::from_str(&p.get(".moru/tasks/1/state.json")).unwrap();
    assert_eq!((&state["tries"][0]["end"], p.get("spec.lock")), (&json!("violated"), String::new()), "{state}");
}

/// 설치된 것을 찾는 길. 있으면 판이, 없으면 어떻게 하라는 말이 나온다
#[test]
fn the_installed_program_is_asked() {
    match Installed.available() {
        Ok(r) => assert!(r.name == "Claude Code" && !r.version.is_empty()),
        Err(e) => assert!(e.contains("로그인") || e.contains("설치"), "{e}"),
    }
}
