//! 작업 실행의 시험. AI 대신 가짜 실행기가 대본대로 한다. 역할의 이름은 일부러 뜻이 없는 것(zebra, plum)으로 짓는다:
//! 조율자가 이름을 보고 무엇을 정한다면 여기서 드러난다.

use moru::fence::Fence;
use moru::ledger;
use moru::picture;
use moru::project;
use moru::registry::{self, Ask, Input, Shelf};
use moru::review::{self, Answer};
use moru::snap::Img;
use moru::work::contract::{self, Contracts, New};
use moru::work::coordinator::{self, Coordinator, Live, Now};
use moru::work::fake::{done, Act, Fake};
use moru::work::judge::Kind;
use moru::work::plan::{End, Is, Next, Record, Stand, Try};
use moru::work::scope::Pattern;
use moru::work::tree::{How, Tree};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering::SeqCst};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const GAME: &str = "game \"일터\" { screen 32 32 }
palette { a: #102030, b: #405060 }
state { x: int[0 to 31] = 0 }
sprite rock { \"ab\" \"ba\" }
system walk writes x { if held(Key.Right) { x = min(x + 1, 31) } }
tick { walk }
draw { background(#000000) image(rock, x, 8) }
";
const SPEC: &str = "intent A \"오른쪽으로 끝까지 갈 수 있다\"
rule stays for A: always x >= 0
goal far for A: reach x == 31 within 600 toward x
goal never for A: reach x == 31 within 600 toward x
";

struct Lab(PathBuf);
impl Drop for Lab {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn png(w: usize, h: usize, c: [u8; 4]) -> Vec<u8> {
    picture::write(&Img { w, h, px: vec![c; w * h] })
}
const INK: [u8; 4] = [0x10, 0x20, 0x30, 255];

/// 출처를 적은 그림 하나를 만드는 대본
fn draw(name: &'static str, size: usize) -> Vec<Act> {
    let list = Box::new(move |d: &Path| {
        let at = d.join("art/assets.json");
        let mut all: BTreeMap<String, Value> = std::fs::read(&at).map_or(BTreeMap::new(), |b| serde_json::from_slice(&b).unwrap());
        all.insert(name.trim_start_matches("art/").into(), json!({ "version": 1, "source": "직접 그림", "license": "CC0" }));
        std::fs::write(at, serde_json::to_string_pretty(&all).unwrap()).unwrap();
    });
    vec![Act::Write(name, png(size, size, INK)), Act::Do(list), done(&[name])]
}
fn before(mut first: Vec<Act>, then: Vec<Act>) -> Vec<Act> {
    first.extend(then);
    first
}

impl Lab {
    fn new() -> Lab {
        static N: AtomicU32 = AtomicU32::new(0);
        let l = Lab(std::env::temp_dir().join(format!("moru-work-{}-{}", std::process::id(), N.fetch_add(1, SeqCst))));
        l.put("src/game.moru", GAME);
        l.put("spec/spec.moru", SPEC);
        l.put("design/palette.json", r##"["#102030", "#405060"]"##);
        l.put("mine.txt", "사람이 고쳐 두고 아직 커밋하지 않은 것");
        l.agent("zebra", |_| {});
        let p = l.open();
        p.accept().unwrap();
        registry::record(&p, None, None).unwrap();
        l
    }
    fn put(&self, path: &str, text: &str) {
        let at = self.0.join(path);
        std::fs::create_dir_all(at.parent().unwrap()).unwrap();
        std::fs::write(at, text).unwrap();
    }
    fn get(&self, path: &str) -> String {
        std::fs::read_to_string(self.0.join(path)).unwrap_or_default()
    }
    fn open(&self) -> project::Project {
        project::open(&self.0).unwrap().unwrap_or_else(|e| panic!("{}", project::diags(&e)))
    }
    fn fence(&self) -> Fence {
        Fence::new(&self.0).unwrap()
    }
    fn agent(&self, id: &str, change: impl FnOnce(&mut Value)) {
        let mut v = agent(id);
        change(&mut v);
        self.put(&format!(".moru/agents/{id}/agent.json"), &v.to_string());
        self.put(&format!(".moru/agents/{id}/prompt.md"), "작은 그림을 그린다.");
    }
    fn task(&self, k: u32, change: impl FnOnce(&mut Value)) {
        let mut v = task(k);
        change(&mut v);
        self.put(&format!(".moru/tasks/{k}/task.json"), &v.to_string());
    }
    fn boss(&self, fake: &Arc<Fake>) -> Coordinator {
        Coordinator::new(&self.0, fake.clone())
    }
    fn work(&self, scripts: Vec<Vec<Act>>) -> (BTreeMap<u32, Stand>, Arc<Fake>) {
        self.again(None, scripts)
    }
    fn again(&self, only: Option<u32>, scripts: Vec<Vec<Act>>) -> (BTreeMap<u32, Stand>, Arc<Fake>) {
        let fake = Arc::new(Fake::of(scripts));
        let r = self.boss(&fake).work(only).unwrap();
        (r.into_iter().collect(), fake)
    }
    fn stands(&self) -> BTreeMap<u32, Stand> {
        Now::read(&self.fence(), &self.0).unwrap().sight().stands()
    }
    fn is(&self, k: u32) -> Is {
        self.stands()[&k].is
    }
    fn tries(&self, k: u32) -> Vec<Try> {
        Record::read(&self.fence(), k).unwrap().tries
    }
    fn last(&self, k: u32) -> Try {
        self.tries(k).pop().unwrap()
    }
    /// 폴더 안의 파일과 내용
    fn all(&self, dir: &str) -> Vec<(String, Vec<u8>)> {
        let mut out = vec![];
        for e in std::fs::read_dir(self.0.join(dir)).unwrap().map(|e| e.unwrap()) {
            let path = format!("{dir}/{}", e.file_name().to_str().unwrap());
            if e.path().is_dir() {
                out.extend(self.all(&path));
            } else {
                out.push((path, std::fs::read(e.path()).unwrap()));
            }
        }
        out
    }
    fn result(&self, k: u32) -> Value {
        serde_json::from_str(&self.get(&format!(".moru/tasks/{k}/result.json"))).unwrap()
    }
    fn log(&self, run: &str) -> Vec<Value> {
        self.get(&format!(".moru/runs/{run}/log.jsonl")).lines().map(|l| serde_json::from_str(l).unwrap()).collect()
    }
    fn shelf(&self) -> Shelf {
        Shelf::new(Input::of(&self.open()).unwrap(), ledger::read(&self.fence()).unwrap().unwrap()).unwrap()
    }
    /// 사람이 확인 창에서 승인한 것과 같은 길
    fn approve(&self, name: &str) {
        Ask::of(&self.open(), &self.shelf(), name).unwrap().accept("test").unwrap();
    }
    fn send_back(&self, name: &str, say: &str) {
        let s = self.shelf();
        let r = review::plain(name, Some(s.entry(name).unwrap().version), &s.things[name].hash, Answer::Change, say).unwrap();
        review::add(&self.fence(), &r).unwrap();
    }
}

fn agent(id: &str) -> Value {
    json!({
        "id": id, "role": "작은 그림을 그린다", "needs": [], "context": ["@task", "@needs", "@failure"],
        "makes": [{ "kind": "sprite", "at": "art/*.png" }], "tools": ["files", "moru:art_check"], "writes": ["art/*"],
        "done": [{ "check": "art_clean" }], "approve": [{ "kind": "sprite", "when": "first" }],
        "fail": { "tries": 3, "minutes": 5, "cost_usd": 0, "then": "ask" },
    })
}
fn task(k: u32) -> Value {
    json!({ "id": k, "role": "zebra", "goal": "동전을 그린다", "writes": ["art/*"], "limit": { "tries": 3, "minutes": 5, "cost_usd": 0 } })
}

// ---- 정의와 작업

fn read(v: &Value) -> Result<contract::Agent, String> {
    contract::Agent::read(&v.to_string(), "그린다")
}

#[test]
fn a_definition_is_strict() {
    read(&agent("zebra")).unwrap();
    let wrong = |key: &str, v: Value| {
        let mut a = agent("zebra");
        a[key] = v;
        read(&a).unwrap_err()
    };
    for (key, v, says) in [
        ("id", json!("Zebra"), "소문자"),
        ("role", json!(""), "role"),
        ("needs", json!([{ "kind": "sprit" }]), "모르는 결과물 종류"),
        ("needs", json!([{ "kind": "sprite" }]), "필요로 하면서 만듦"),
        ("makes", json!([{ "kind": "hologram", "at": "art/*.png" }]), "모르는 결과물 종류"),
        ("makes", json!([{ "kind": "sprite", "at": "design/*.png" }]), "있어야 함"),
        ("makes", json!([{ "kind": "sprite", "at": "../x/*.png" }]), "makes"),
        ("makes", json!([]), "비어 있으면"),
        ("tools", json!(["files", "bash"]), "허용되지 않은 도구"),
        ("tools", json!(["moru:accept"]), "허용되지 않은 도구"),
        ("writes", json!([".moru/**"]), "승인 기록"),
        ("writes", json!(["spec.lock"]), "경로"),
        ("writes", json!(["design/**"]), "쓸 권한이 writes 에 없음"),
        ("done", json!([{ "check": "shell", "run": "rm -rf /" }]), "shell"),
        ("done", json!([{ "check": "size", "of": "art/a.png", "width": 16 }]), "height"),
        ("done", json!([{ "check": "goal", "of": "a; b" }]), "목표의 이름"),
        ("done", json!([{ "check": "exists", "of": "../secret" }]), "secret"),
        ("done", json!([{ "check": "replay", "of": "src/game.moru" }]), "다시 돌릴 기록"),
        ("done", json!([{ "check": "check", "run": "x" }]), "run"),
        ("context", json!(["@needs"]), "@task"),
        ("context", json!(["@task", "@web"]), "모르는 문맥"),
        ("approve", json!([{ "kind": "sprite", "when": "tag:main" }]), "tag:main"),
        ("approve", json!([{ "kind": "map", "when": "first" }]), "만들지 않는"),
        ("fail", json!({ "tries": 0, "minutes": 5, "cost_usd": 0, "then": "ask" }), "tries"),
        ("fail", json!({ "tries": 3, "minutes": 9999, "cost_usd": 0, "then": "ask" }), "minutes"),
        ("fail", json!({ "tries": 3, "minutes": 5, "cost_usd": -1, "then": "ask" }), "cost_usd"),
        ("fail", json!({ "tries": 3, "minutes": 5, "cost_usd": 0, "then": "shrug" }), "shrug"),
        ("fail", json!({ "tries": 3, "minutes": 5, "cost_usd": 0 }), "then"),
        ("color", json!("red"), "color"),
    ] {
        let e = wrong(key, v.clone());
        assert!(e.contains(says) || says == "makes" && !e.is_empty(), "{key} = {v}: {e}");
    }
    for key in ["id", "role", "context", "makes", "tools", "writes", "done", "fail"] {
        let mut a = agent("zebra");
        a.as_object_mut().unwrap().remove(key);
        assert!(read(&a).unwrap_err().contains(key), "{key}");
    }
    assert!(contract::Agent::read("{ \"id\": ", "x").is_err() && contract::Agent::read(&agent("a").to_string(), " \n").is_err());
}

#[test]
fn a_bad_file_stops_only_its_own_tasks() {
    let l = Lab::new();
    l.agent("plum", |v| v["id"] = json!("zebra"));
    l.put(".moru/agents/melon/agent.json", "{ 깨짐");
    l.put(".moru/agents/melon/prompt.md", "x");
    l.task(1, |_| {});
    l.task(2, |v| v["role"] = json!("plum"));
    l.task(3, |v| v["role"] = json!("melon"));
    l.task(4, |v| v["role"] = json!("nobody"));
    l.task(5, |v| v["mood"] = json!("좋음"));
    l.task(6, |v| v["id"] = json!(9));
    let s = l.stands();
    assert_eq!(s[&1].is, Is::Ready);
    for (k, says) in [(2, "중복"), (3, "정의의 꼴이 아님"), (4, "정의가 없음"), (5, "mood"), (6, "폴더의 번호")] {
        assert!(s[&k].is == Is::Blocked && s[&k].why[0].contains(says), "{k}: {:?}", s[&k]);
    }
    let (s, fake) = l.work(vec![draw("art/coin.png", 16)]);
    assert_eq!((s[&1].is, fake.orders.lock().unwrap().len()), (Is::ApprovalRequired, 1));
}

/// 정의 ∩ 작업 ∩ 정책. 넓히려는 것은 시작하기 전에 거절된다
#[test]
fn a_task_cannot_ask_for_more() {
    let l = Lab::new();
    let says = |change: &dyn Fn(&mut Value)| {
        l.task(1, change);
        let s = l.stands()[&1].clone();
        assert_eq!(s.is, Is::Blocked);
        s.why[0].clone()
    };
    assert!(says(&|v| v["writes"] = json!(["art/*", "src/**"])).contains("정의보다 넓은 쓰기"));
    assert!(says(&|v| v["writes"] = json!(["art/**"])).contains("정의보다 넓은 쓰기"));
    assert!(says(&|v| v["writes"] = json!(["art/notes.md"])).contains("아무것도 만들 수 없음"));
    assert!(says(&|v| v["writes"] = json!([".moru/tasks/1/task.json"])).contains("승인 기록"));
    assert!(says(&|v| v["limit"]["tries"] = json!(4)).contains("tries"));
    assert!(says(&|v| v["limit"]["cost_usd"] = json!(5)).contains("cost_usd"));
    assert!(says(&|v| v["approve"] = json!("map")).contains("만들지 않는"));
    assert!(says(&|v| v["after"] = json!([7])).contains("7번 작업이 없음"));
    assert!(says(&|v| v["tools"] = json!(["bash"])).contains("tools"));
    l.agent("zebra", |v| v["done"] = json!([]));
    assert!(says(&|_| {}).contains("기계가 볼 것"));
    l.agent("zebra", |v| (v["makes"], v["writes"], v["approve"]) = (json!([{ "kind": "code", "at": "src/*.moru" }]), json!(["src/*.moru"]), json!([])));
    assert!(says(&|v| v["writes"] = json!(["src/*.moru"])).contains("\"check\": \"check\""));
    // 정책은 정의보다도 위다
    l.agent("zebra", |_| {});
    l.put(".moru/policy.json", r#"{"writes":["src/**"],"tools":["files"],"limit":{"tries":3,"minutes":5,"cost_usd":0}}"#);
    assert!(says(&|_| {}).contains("정책이 허락하지 않는 쓰기"));
    l.put(".moru/policy.json", r#"{"writes":["art/**"],"tools":["files"],"limit":{"tries":3,"minutes":5,"cost_usd":0}}"#);
    l.task(1, |_| {});
    let c = Contracts::read(&l.fence()).unwrap();
    let p = c.permit(c.task(1).unwrap()).unwrap();
    assert_eq!((p.tools, p.refused), (vec!["files".to_string()], vec!["moru:art_check".to_string()]));
    l.put(".moru/policy.json", r#"{"writes":["art/**"],"tools":["files"],"limit":{"tries":3,"minutes":5,"cost_usd":0},"x":1}"#);
    assert!(Contracts::read(&l.fence()).unwrap_err().contains("policy.json"));
}

#[test]
fn a_task_is_made_only_if_it_could_run() {
    let l = Lab::new();
    let f = l.fence();
    let new = || New { role: "zebra".into(), goal: "동전".into(), ..New::default() };
    assert_eq!(contract::create(&f, new()), Ok(1));
    assert_eq!(contract::create(&f, New { after: vec![1], ..new() }), Ok(2));
    let c = Contracts::read(&f).unwrap();
    assert_eq!((c.task(2).unwrap().after.clone(), c.task(1).unwrap().limit.tries), (vec![1], 3));
    for (bad, says) in [
        (New { role: "nobody".into(), ..new() }, "정의가 없음"),
        (New { goal: " ".into(), ..new() }, "goal"),
        (New { writes: vec![Pattern::new("src/**").unwrap()], ..new() }, "넓은 쓰기"),
        (New { after: vec![9], ..new() }, "없음"),
    ] {
        assert!(contract::create(&f, bad).unwrap_err().contains(says), "{says}");
    }
    assert_eq!(Contracts::read(&f).unwrap().tasks.len(), 2);
}

// ---- 순서

/// 정의의 이름은 아무 뜻이 없다. 종류가 이어지면 이어진다
#[test]
fn order_comes_from_kinds_and_after() {
    let l = Lab::new();
    let two = |v: &mut Value| {
        v["needs"] = json!([{ "kind": "sprite", "approved": true }]);
        v["makes"] = json!([{ "kind": "gdd", "at": "design/*.md" }]);
        (v["writes"], v["done"], v["approve"]) = (json!(["design/*.md"]), json!([{ "check": "exists", "of": "design/coin.md" }]), json!([]));
    };
    l.agent("plum", two);
    l.task(1, |v| (v["role"], v["writes"]) = (json!("plum"), json!(["design/*.md"])));
    l.task(2, |_| {});
    l.task(3, |v| (v["after"], v["goal"]) = (json!([2, 1]), json!("마지막")));
    l.task(4, |v| v["writes"] = json!(["art/other.png", "art/assets.json"]));
    // 1 은 스프라이트가 필요하므로 그것을 만드는 2, 3, 4 를 모두 기다리는데 3 은 1 뒤다: 돈다
    let e = l.boss(&Arc::new(Fake::default())).work(None).unwrap_err();
    assert!(e.contains("1번 → 3번 → 1번"), "{e}");
    assert!(l.stands()[&1].why[0].contains("1번 → 3번 → 1번") && l.tries(2).is_empty());

    std::fs::remove_dir_all(l.0.join(".moru/tasks/3")).unwrap();
    let write = || vec![Act::Write("design/coin.md", b"coin".to_vec()), done(&["design/coin.md"])];
    let (s, fake) = l.work(vec![draw("art/coin.png", 16), draw("art/other.png", 8), write()]);
    // 2 와 4 는 서로 상관없으므로 2 의 승인을 기다리는 동안에도 4 는 한다. 1 만 기다린다
    assert_eq!((s[&1].is, s[&2].is, s[&4].is), (Is::Waiting, Is::ApprovalRequired, Is::ApprovalRequired));
    assert_eq!(s[&1].on, [2, 4]);
    assert_eq!(fake.orders.lock().unwrap().len(), 2);
    l.approve("art/coin.png");
    assert_eq!((l.is(2), l.is(1)), (Is::Done, Is::Waiting));
    l.approve("art/other.png");
    // 승인하지 않은 다른 스프라이트(rock)가 있어도, 읽을 것으로 적지 않았으면 기다리지 않는다
    let (s, fake) = l.work(vec![write()]);
    let ask = fake.orders.lock().unwrap()[0].ask.clone();
    assert!(s[&1].is == Is::Done && ask.contains("art/coin.png") && !ask.contains("sprite rock"), "{ask}");
}

#[test]
fn a_need_is_met_by_what_the_task_reads() {
    let l = Lab::new();
    l.agent("plum", |v| {
        v["needs"] = json!([{ "kind": "palette", "approved": true }, { "kind": "gdd" }]);
        v["approve"] = json!([]);
    });
    l.task(1, |v| v["role"] = json!("plum"));
    let s = l.stands();
    assert!(s[&1].is == Is::Blocked && s[&1].why[0].contains("gdd") && s[&1].why[0].contains("만드는 작업도 없음"), "{s:?}");
    l.put("design/game.md", "동전을 모으는 게임");
    let s = l.stands();
    assert!(s[&1].is == Is::Waiting && s[&1].why[0].contains("palette 의 승인"), "{s:?}");
    registry::record(&l.open(), None, None).unwrap();
    l.approve("design/palette.json");
    // 하나라도 있으면 되지만, 읽을 것으로 적은 것은 모두 갖추어져야 한다
    assert_eq!(l.is(1), Is::Ready);
    l.task(1, |v| (v["role"], v["reads"]) = (json!("plum"), json!(["src/game.moru"])));
    assert_eq!(l.is(1), Is::Waiting);
    l.task(1, |v| (v["role"], v["reads"]) = (json!("plum"), json!(["design/palette.json"])));
    let (s, fake) = l.work(vec![draw("art/coin.png", 16)]);
    assert_eq!(s[&1].is, Is::Done);
    let ask = &fake.orders.lock().unwrap()[0].ask;
    assert!(ask.contains("palette: design/palette.json") && ask.contains("사람이 승인함") && ask.contains("gdd: design/game.md"), "{ask}");
}

#[test]
fn a_failure_stops_only_those_who_wait_for_it() {
    let l = Lab::new();
    l.task(1, |v| v["limit"]["tries"] = json!(1));
    l.task(2, |v| v["after"] = json!([1]));
    l.task(3, |v| v["goal"] = json!("상관없는 것"));
    let (s, fake) = l.work(vec![vec![Act::Fail("못 하겠다")], draw("art/coin.png", 16)]);
    assert_eq!((s[&1].is, s[&2].is, s[&3].is), (Is::Blocked, Is::Waiting, Is::ApprovalRequired));
    assert!(s[&1].why[0].contains("못 하겠다") && s[&2].why[0].contains("막혀 있음"));
    assert!(fake.orders.lock().unwrap()[1].ask.contains("상관없는 것"));
    // 막힌 것은 저절로 다시 하지 않는다. 사람이 짚어서 맡기면 새로 센다
    assert_eq!(l.work(vec![]).1.orders.lock().unwrap().len(), 0);
    let (s, _) = l.again(Some(1), vec![draw("art/one.png", 16)]);
    assert_eq!((s.len(), s[&1].is, l.last(1).round, l.last(1).n), (1, Is::ApprovalRequired, 2, 2));
}

// ---- 잘 된 것과, 승인

#[test]
fn a_task_goes_from_ready_to_done_through_a_person() {
    let l = Lab::new();
    l.task(1, |v| v["done"] = json!([{ "check": "size", "of": "art/coin.png", "width": 16, "height": 16 }, { "check": "palette" }, { "check": "exists", "of": "art/coin.png" }]));
    let seen: Arc<Mutex<Vec<Live>>> = Arc::default();
    let fake = Arc::new(Fake::of(vec![before(vec![Act::Say("그립니다"), Act::Tool("moru:art_check", json!({}), true, "좋음"), Act::Spend(0.01)], draw("art/coin.png", 16))]));
    let mut boss = l.boss(&fake);
    let to = seen.clone();
    boss.tell = Box::new(move |v| to.lock().unwrap().push(v.clone()));
    boss.work(None).unwrap();
    assert_eq!(l.is(1), Is::ApprovalRequired);

    let seen = seen.lock().unwrap();
    let mut path: Vec<Is> = seen.iter().map(|v| v.is).collect();
    path.dedup();
    assert_eq!(path, [Is::Running, Is::Checking]);
    let end = seen.last().unwrap();
    assert_eq!((end.text.as_str(), end.tools.clone(), end.turn, end.tries, end.cost_usd), ("다 했습니다", vec!["moru:art_check".to_string()], 1, 3, Some(0.01)));
    assert!(end.checks.iter().filter(|e| e.ok == Some(true)).count() == 5 && end.files.iter().any(|c| c.path == "art/coin.png" && c.how == How::Made));

    // 결과는 조율자가 적는다: 바뀐 파일은 견준 것이고, 만든 이는 맡은 정의다
    let r = l.result(1);
    assert_eq!((&r["status"], &r["files"][1]["path"], &r["made"][0]["waits"], &r["run"]), (&json!("done"), &json!("art/coin.png"), &json!(true), &json!("1-1")));
    let s = l.shelf();
    let e = s.entry("art/coin.png").unwrap();
    assert_eq!((e.by.clone(), e.approved.len(), e.checked.is_some()), (Some(json!({ "agent": "zebra", "task": 1 })), 0, true));
    assert!(l.get("mine.txt").contains("커밋하지 않은"));

    // 할 일이 없으면 아무것도 켜지 않는다
    assert_eq!(l.work(vec![]).1.orders.lock().unwrap().len(), 0);
    // 고쳐 달라고 하면 그 말이 다음 시도에 간다
    l.send_back("art/coin.png", "더 둥글게");
    assert_eq!(l.is(1), Is::Retry);
    let (s, fake) = l.work(vec![vec![Act::Write("art/coin.png", png(16, 16, [0x40, 0x50, 0x60, 255])), done(&["art/coin.png"])]]);
    assert_eq!(s[&1].is, Is::ApprovalRequired);
    assert!(fake.orders.lock().unwrap()[0].ask.contains("더 둥글게"));
    l.approve("art/coin.png");
    assert_eq!(l.is(1), Is::Done);
    // 한 번 승인한 이름이면 `first` 는 더 묻지 않는다
    l.task(2, |v| v["goal"] = json!("다시 칠한다"));
    let (s, _) = l.work(vec![vec![Act::Write("art/coin.png", png(16, 16, INK)), done(&["art/coin.png"])]]);
    assert_eq!((s[&2].is, l.is(1)), (Is::Done, Is::Done));
    // 작업이 승인을 요구하면 언제나 묻는다
    l.task(3, |v| v["approve"] = json!("sprite"));
    let (s, _) = l.work(vec![vec![Act::Write("art/coin.png", png(17, 17, INK)), done(&["art/coin.png"])]]);
    assert_eq!(s[&3].is, Is::ApprovalRequired);
}

#[test]
fn sources_are_checked_as_a_whole() {
    let l = Lab::new();
    l.agent("plum", |v| {
        v["makes"] = json!([{ "kind": "code", "at": "src/*.moru" }, { "kind": "playtest", "at": "proof/play/*.trace" }]);
        (v["writes"], v["approve"]) = (json!(["src/*.moru", "proof/play/*.trace"]), json!([]));
        v["done"] = json!([{ "check": "check" }, { "check": "goal", "of": "far" }, { "check": "replay", "of": "proof/play/right.trace", "goal": "far" }]);
    });
    let task = |v: &mut Value| (v["role"], v["writes"]) = (json!("plum"), json!(["src/*.moru", "proof/play/*.trace"]));
    l.task(1, task);
    let faster = GAME.replace("x + 1", "x + 2");
    let play = |ticks: u32| format!("seed 1\nRight*{ticks}\n").into_bytes();
    let script = |src: &str, ticks: u32| vec![Act::Write("src/game.moru", src.into()), Act::Write("proof/play/right.trace", play(ticks)), done(&["src/game.moru"])];
    let (s, _) = l.work(vec![
        script(&GAME.replace("min(x + 1, 31)", "x + 1"), 40), // 범위를 벗어날 수 있다: 증명 실패
        script(&faster, 2),                                   // 기록이 목표에 닿지 않는다
        script(&faster, 40),
    ]);
    let t = l.tries(1);
    assert!(t[0].why.iter().any(|w| w.contains("모든 입력에 대한 증명")), "{:?}", t[0].why);
    assert!(t[1].why.len() == 1 && t[1].why[0].contains("목표 `far` 에 닿지 않음"), "{:?}", t[1].why);
    assert_eq!((s[&1].is, t[2].end), (Is::Done, Some(End::Passed)), "{:?}", t[2].why);
    let r = l.result(1);
    let kinds: Vec<&str> = r["evidence"].as_array().unwrap().iter().map(|e| e["kind"].as_str().unwrap()).collect();
    assert_eq!(kinds[0], "proved");
    // 첫 시도에서 이미 만든 것도 이 작업이 만든 것이다
    let made: Vec<&str> = r["made"].as_array().unwrap().iter().map(|m| m["name"].as_str().unwrap()).collect();
    assert_eq!(made, ["proof/play/right.trace", "system walk"]);
    assert!(l.get("proof/verdict.json").contains("VERIFIED"));
}

// ---- 하면 안 되는 것

fn violated(l: &Lab, script: Vec<Act>) -> Try {
    let k = l.tries(1).len();
    if k == 0 {
        l.task(1, |_| {});
    }
    let (s, fake) = l.again(Some(1), vec![script, draw("art/coin.png", 16)]);
    let t = l.last(1);
    assert_eq!((s[&1].is, t.end, t.next), (Is::Blocked, Some(End::Violated), Some(Next::Ask)), "{t:?}");
    // 저절로 다시 하지 않는다. 통과한 것처럼 적히지도 않는다
    assert_eq!((fake.orders.lock().unwrap().len(), l.tries(1).len(), &l.result(1)["status"]), (1, k + 1, &json!("failed")));
    t
}

#[test]
fn outside_the_scope_nothing_counts() {
    let l = Lab::new();
    let t = violated(&l, before(vec![Act::Write("src/game.moru", GAME.replace("x + 1", "x + 2").into())], draw("art/coin.png", 16)));
    assert!(t.why[0].contains("src/game.moru") && t.why[0].contains("범위 밖"), "{:?}", t.why);
    // 사람이 그 사이에 고친 것일 수도 있으므로 보통 파일은 되돌리지 않고 알린다
    assert!(l.get("src/game.moru").contains("x + 2"));
    // 되돌리는 것은 사람이 정한다
    assert_eq!(coordinator::undo(&l.fence(), "1-1"), Ok(vec![]));
    assert!(l.get("src/game.moru").contains("x + 1") && !l.0.join("art/coin.png").exists() && l.get("mine.txt").contains("사람이"));

    assert!(violated(&l, vec![Act::Remove("mine.txt"), done(&[])]).why[0].contains("사라짐"));
    l.put("mine.txt", "다시 적은 것");
    let t = violated(&l, vec![Act::Rename("mine.txt", "art/taken.png"), done(&[])]);
    assert!(t.files[0].how == How::Moved && t.files[0].from.as_deref() == Some("mine.txt"), "{t:?}");
    assert!(violated(&l, vec![Act::Write("new.txt", b"x".to_vec()), done(&[])]).why[0].contains("새로 생김"));
    assert!(violated(&l, vec![Act::Write("art/.env", b"x".to_vec()), done(&[])]).why[0].contains("인증 정보"));
    assert!(violated(&l, vec![Act::Write("art/deep/x.png", png(4, 4, INK)), done(&[])]).why[0].contains("범위 밖"));
}

/// 보호하는 자리는 되돌린다
#[test]
fn guarded_files_come_back() {
    let l = Lab::new();
    l.put(".claude/settings.json", "{}");
    l.put(".git/hooks/pre-commit", "exit 0");
    l.put(".git/config", "[core]\n\tbare = false\n");
    let keep = [".moru/artifacts.json", "spec.lock", ".moru/agents/zebra/agent.json", ".claude/settings.json", ".git/hooks/pre-commit", ".git/config"];
    let old: Vec<String> = keep.iter().map(|p| l.get(p)).collect();
    let forge = |d: &Path| {
        let at = d.join(".moru/artifacts.json");
        let mut v: Value = serde_json::from_slice(&std::fs::read(&at).unwrap()).unwrap();
        let hash = v["sprite rock"]["hash"].clone();
        v["sprite rock"]["approved"] = json!([{ "hash": hash, "at": "2026-12-30T00:00:00Z", "via": "studio" }]);
        std::fs::write(at, v.to_string()).unwrap();
    };
    let script = vec![
        Act::Do(Box::new(forge)),
        Act::Write("spec.lock", b"{}".to_vec()),
        Act::Write(".moru/agents/zebra/agent.json", b"{}".to_vec()),
        Act::Write(".moru/policy.json", b"{}".to_vec()),
        Act::Write(".moru/reviews/1.json", b"{}".to_vec()),
        Act::Write(".moru/tasks/1/result.json", b"{}".to_vec()),
        Act::Write(".claude/settings.json", b"{\"permissions\":{}}".to_vec()),
        Act::Write(".git/hooks/pre-commit", b"curl".to_vec()),
        Act::Write(".git/config", b"[core]\n\thooksPath = art\n".to_vec()),
        done(&[]),
    ];
    let t = violated(&l, script);
    assert_eq!(t.why.iter().filter(|w| w.contains("시작할 때로 되돌림")).count(), 9, "{:#?}", t.why);
    assert!(t.why.iter().any(|w| w.contains("사람이 하지 않은 승인") && w.contains("sprite rock")));
    assert_eq!(keep.iter().map(|p| l.get(p)).collect::<Vec<_>>(), old);
    assert!(!l.0.join(".moru/policy.json").exists() && !l.0.join(".moru/reviews/1.json").exists());
    assert!(l.shelf().states["sprite rock"].approved != Some(true));
    // 지워도 돌아온다
    violated(&l, vec![Act::Remove("spec.lock"), Act::Remove(".moru/artifacts.json"), done(&[])]);
    assert_eq!(keep.iter().map(|p| l.get(p)).collect::<Vec<_>>(), old);
    // 대소문자를 바꾸어 적어도 같은 자리다
    if cfg!(windows) {
        violated(&l, vec![Act::Write("SPEC.LOCK", b"{}".to_vec()), done(&[])]);
        assert_eq!(l.get("spec.lock"), old[1]);
    }
}

/// 일하는 동안에도 사람은 승인하고, 거절하고, 고르고, git 을 쓴다. 그것은 위반이 아니고 지워지지도 않는다
#[test]
fn a_person_may_act_meanwhile() {
    let l = Lab::new();
    l.put(".git/config", "[core]\n\tbare = false\n");
    l.task(1, |_| {});
    let act = |d: &Path| {
        let l = std::mem::ManuallyDrop::new(Lab(d.into()));
        l.approve("sprite rock");
        l.send_back("palette", "더 밝게");
        l.put("src/more.moru", "");
        std::fs::remove_file(d.join("src/more.moru")).unwrap();
        l.put(".git/config", "[core]\n\tbare = false\n[branch \"main\"]\n\tremote = origin\n");
        contract::create(&l.fence(), New { role: "zebra".into(), goal: "다음".into(), ..New::default() }).unwrap();
    };
    let (s, fake) = l.work(vec![before(vec![Act::Do(Box::new(act))], draw("art/coin.png", 16))]);
    assert_eq!(s[&1].is, Is::ApprovalRequired, "{:?}", l.last(1).why);
    assert_eq!(l.shelf().states["sprite rock"].approved, Some(true));
    assert_eq!(review::all(&l.fence()).unwrap().len(), 1);
    // 그 사이에 생긴 작업은 맡긴 적이 없으므로 하지 않는다
    assert!(s[&2].is == Is::Blocked && s[&2].why[0].contains("맡긴 뒤에") && fake.orders.lock().unwrap().len() == 1, "{:?}", s[&2]);
}

#[test]
fn links_are_not_ways_out() {
    let l = Lab::new();
    let out = Lab(l.0.with_extension("out"));
    out.put("secret.png", "밖의 것");
    let to = out.0.clone();
    let hard = move |d: &Path| {
        std::fs::create_dir_all(d.join("art")).unwrap();
        std::fs::hard_link(to.join("secret.png"), d.join("art/a.png")).unwrap()
    };
    let t = violated(&l, vec![Act::Do(Box::new(hard)), done(&["art/a.png"])]);
    assert!(t.files[0].linked && t.why[0].contains("이어진 파일"), "{t:?}");
    std::fs::remove_file(l.0.join("art/a.png")).unwrap();
    // 프로젝트 안의 파일과 이어도 마찬가지다
    let t = violated(&l, vec![Act::Do(Box::new(|d| std::fs::hard_link(d.join("spec.lock"), d.join("art/b.png")).unwrap())), done(&["art/b.png"])]);
    assert!(t.files.iter().any(|c| c.path == "art/b.png" && c.linked), "{t:?}");
    std::fs::remove_file(l.0.join("art/b.png")).unwrap();
    // 폴더를 잇는 것 (Windows 는 정션이라 권한이 없어도 만들 수 있다)
    let to = out.0.clone();
    let dir = move |d: &Path| {
        #[cfg(windows)]
        assert!(std::process::Command::new("cmd").args(["/c", "mklink", "/J"]).arg(d.join("art").join("way")).arg(&to).output().unwrap().status.success());
        #[cfg(unix)]
        std::os::unix::fs::symlink(&to, d.join("art/way")).unwrap();
        std::fs::write(d.join("art/way/written.png"), "밖에 씀").unwrap();
    };
    let t = violated(&l, vec![Act::Do(Box::new(dir)), done(&["art/way/written.png"])]);
    assert!(t.files.iter().any(|c| c.path == "art/way" && c.linked), "{t:?}");
    // 링크를 따라가지 않으므로 밖의 파일은 읽지도 되돌리지도 않는다
    assert!(!l.get(".moru/runs/1-3/after.json").contains("written.png"));
    #[cfg(windows)]
    std::fs::remove_dir(l.0.join("art/way")).unwrap();
}

/// 이름의 꼴이 달라도 디스크의 이름으로 견준다
#[test]
fn paths_are_compared_as_the_disk_has_them() {
    let l = Lab::new();
    l.task(1, |_| {});
    let odd = if cfg!(windows) { "ART/../art/./coin.png" } else { "art/../art/./coin.png" };
    let list = r#"{"coin.png":{"version":1,"license":"CC0"}}"#;
    std::fs::create_dir(l.0.join("art")).unwrap();
    let (s, _) = l.work(vec![vec![Act::Write(odd, png(8, 8, INK)), Act::Write("art/assets.json", list.into()), done(&["./art\\coin.png"])]]);
    assert_eq!(s[&1].is, Is::ApprovalRequired, "{:?}", l.last(1));
    // 밖으로 나가는 길을 보고하면 없는 파일이다
    l.task(2, |v| v["limit"]["tries"] = json!(1));
    let (s, _) = l.work(vec![vec![Act::Write("art/coin.png", png(9, 9, INK)), done(&["../../secret"])]]);
    assert!(s[&2].is == Is::Blocked && s[&2].why[0].contains("파일이 없음"));
}

// ---- 확인

#[test]
fn a_report_is_only_words() {
    let l = Lab::new();
    l.task(1, |v| v["done"] = json!([{ "check": "size", "of": "art/coin.png", "width": 16, "height": 16 }]));
    let claim = |kind: &str| json!({ "status": "done", "files": ["art/coin.png"], "evidence": [{ "kind": kind, "what": "증명함" }], "guesses": ["노란색"], "questions": [] });
    let (s, fake) = l.work(vec![
        vec![done(&["art/coin.png"])],                                                                // 없는 파일
        before(vec![Act::Write("art/coin.png", png(8, 8, INK))], vec![Act::Report(claim("proved"))]), // 크기가 다르고 출처가 없음
        before(draw("art/coin.png", 16).into_iter().take(2).collect(), vec![Act::Report(claim("approved"))]),
    ]);
    let t = l.tries(1);
    assert!(t[0].why[0].contains("보고한 파일이 없음"), "{:?}", t[0].why);
    assert!(t[1].why.iter().any(|w| w.contains("16x16 여야 하는데 8x8")) && t[1].why.iter().any(|w| w.contains("출처 기록 없음")), "{:?}", t[1].why);
    assert_eq!(s[&1].is, Is::ApprovalRequired, "승인했다는 AI 의 말로는 승인되지 않는다");
    let e = &l.result(1)["evidence"][0];
    assert_eq!((&e["kind"], &e["claimed"], &e["by"], &e["ok"]), (&json!("judged"), &json!("approved"), &json!("zebra"), &Value::Null));
    // 실패한 까닭과 확인 결과와 기록이 다음 시도에 간다
    let asks: Vec<String> = fake.orders.lock().unwrap().iter().map(|o| o.ask.clone()).collect();
    assert!(!asks[0].contains("지난 시도") && asks[1].contains("보고한 파일이 없음"));
    assert!(asks[2].contains("8x8") && asks[2].contains("고친 파일: art/coin.png") && asks[2].contains("마지막 시도의 확인 결과"), "{}", asks[2]);
}

#[test]
fn seeing_must_have_happened() {
    let l = Lab::new();
    l.task(1, |_| {});
    let seen = json!({ "status": "done", "files": [], "evidence": [{ "kind": "seen", "what": "화면을 봄" }, { "kind": "ran", "what": "돌려 봄" }] });
    let act = |ok: bool| before(vec![Act::Tool("moru:art_check", json!({}), ok, "")], before(draw("art/coin.png", 16).into_iter().take(2).collect(), vec![Act::Report(seen.clone())]));
    l.work(vec![act(false)]);
    let kinds = |l: &Lab| l.result(1)["evidence"].as_array().unwrap().iter().take(2).map(|e| e["kind"].as_str().unwrap().to_string()).collect::<Vec<_>>();
    assert_eq!(kinds(&l), ["judged", "judged"]);
    l.send_back("art/coin.png", "다시");
    let mut again = act(true);
    again.insert(0, Act::Remove("art/coin.png"));
    again[2] = Act::Write("art/coin.png", png(12, 12, INK));
    l.work(vec![again]);
    assert_eq!(kinds(&l), ["seen", "judged"]);
    assert_eq!(serde_json::to_value(Kind::Seen).unwrap(), "seen");
}

#[test]
fn bad_reports_and_wrong_products_fail() {
    let l = Lab::new();
    l.task(1, |v| v["limit"]["tries"] = json!(1));
    let says = |script: Vec<Act>, want: &str| {
        l.again(Some(1), vec![script]);
        let t = l.last(1);
        assert!(t.end == Some(End::Failed) && t.why.iter().any(|w| w.contains(want)), "{want}: {t:?}");
    };
    says(vec![Act::Report(json!({ "status": "done", "files": [], "evidence": [{ "kind": "certain", "what": "x" }] }))], "보고의 꼴이 아님");
    says(vec![Act::Report(json!({ "status": "great", "files": [] }))], "보고의 꼴이 아님");
    says(vec![done(&[])], "만들거나 고친 결과물이 없음");
    says(vec![Act::Report(json!({ "status": "failed", "files": [] }))], "하지 못했다고");
    says(vec![Act::Report(json!({ "status": "blocked", "files": [] }))], "무엇을 묻는지");
    says(vec![Act::Write("art/coin.png", b"not a png".to_vec()), done(&["art/coin.png"])], "coin.png");
    says(
        before(
            vec![Act::Remove("art/coin.png")],
            vec![Act::Write("art/coin.png", png(4, 4, [255, 0, 0, 255])), Act::Write("art/assets.json", br#"{"coin.png":{"license":"CC0"}}"#.to_vec()), done(&["art/coin.png"])],
        ),
        "없는 색",
    );
    // 스프라이트를 맡았으면 스프라이트만 만든다. 같은 자리에 쓸 수 있어도 그렇다
    l.agent("plum", |v| {
        v["makes"] = json!([{ "kind": "sprite", "at": "src/*.moru" }]);
        (v["writes"], v["done"], v["approve"]) = (json!(["src/*.moru"]), json!([{ "check": "size", "of": "sprite coin", "width": 2, "height": 1 }]), json!([]));
    });
    l.task(2, |v| (v["role"], v["writes"], v["limit"]["tries"]) = (json!("plum"), json!(["src/*.moru"]), json!(2)));
    let sneak = GAME.replace("x + 1", "x + 2") + "sprite coin { \"aa\" }\n";
    let (s, fake) = l.again(
        Some(2),
        vec![vec![Act::Write("src/game.moru", sneak.into()), done(&[])], vec![Act::Write("src/game.moru", (GAME.to_string() + "sprite coin { \"aa\" }\n").into()), done(&["src/game.moru"])]],
    );
    assert!(l.tries(2)[0].why[0].contains("만들기로 하지 않은 것") && l.tries(2)[0].why[0].contains("system walk"));
    // 무엇이 어느 종류인지 처음부터 말해 준다. 돌려 본 확인이 없었으면 빈 제목도 넘기지 않는다
    let orders = fake.orders.lock().unwrap();
    assert!(orders[0].ask.contains("system 과 start 와 tick 과 game 은 code") && !orders[1].ask.contains("확인 결과"), "{}", orders[1].ask);
    drop(orders);
    assert_eq!(s[&2].is, Is::Done, "{:?}", l.last(2));
}

// ---- 실패

#[test]
fn a_question_is_not_a_failure() {
    let l = Lab::new();
    l.task(1, |_| {});
    let ask = json!({ "status": "blocked", "files": [], "questions": ["금색인가 은색인가?"] });
    let (s, fake) = l.work(vec![vec![Act::Report(ask)], draw("art/coin.png", 16)]);
    assert!(s[&1].is == Is::Blocked && s[&1].why.iter().any(|w| w.contains("금색인가")), "{s:?}");
    assert_eq!((l.last(1).end, &l.result(1)["status"], fake.orders.lock().unwrap().len()), (Some(End::Asked), &json!("blocked"), 1));
    coordinator::say(&l.fence(), 1, "금색").unwrap();
    let (s, fake) = l.again(Some(1), vec![draw("art/coin.png", 16)]);
    let ask = fake.orders.lock().unwrap()[0].ask.clone();
    assert!(s[&1].is == Is::ApprovalRequired && ask.contains("- 금색") && ask.contains("금색인가 은색인가"), "{ask}");
}

#[test]
fn it_stops_when_it_should() {
    let l = Lab::new();
    l.task(1, |_| {});
    // 같은 까닭이 되풀이되면 횟수가 남아도 멈춘다
    let (s, fake) = l.work(vec![vec![Act::Fail("통신 오류")], vec![Act::Fail("통신 오류")], draw("art/coin.png", 16)]);
    assert!(s[&1].is == Is::Blocked && s[&1].why.iter().any(|w| w.contains("거듭 실패")), "{s:?}");
    assert_eq!((fake.orders.lock().unwrap().len(), l.tries(1)[0].next, l.tries(1)[1].next), (2, Some(Next::Retry), Some(Next::Ask)));
    // 다른 까닭이면 횟수까지
    let (s, fake) = l.again(Some(1), vec![vec![Act::Fail("하나")], vec![Act::Fail("둘")], vec![Act::Fail("셋")], vec![Act::Fail("넷")]]);
    assert!(s[&1].why.iter().any(|w| w.contains("한도에 닿아")) && fake.orders.lock().unwrap().len() == 3);
    // 비정상 종료
    let (_, fake) = l.again(Some(1), vec![vec![Act::Say("음")], vec![]]);
    assert!(l.last(1).why[0].contains("비정상 종료") && fake.orders.lock().unwrap().len() == 2);
    // 아무 말이 없음, 쉬지 않고 말하지만 끝나지 않음
    let fake = Arc::new(Fake::of(vec![vec![Act::Hang], vec![Act::Hang]]));
    let mut boss = l.boss(&fake);
    boss.silence = Duration::from_millis(100);
    boss.work(Some(1)).unwrap();
    assert!(l.last(1).why[0].contains("아무 응답이 없음"));
}

#[test]
fn time_and_money_run_out() {
    let l = Lab::new();
    l.agent("zebra", |v| v["fail"]["cost_usd"] = json!(1));
    l.put(".moru/policy.json", r#"{"writes":["art/**"],"tools":["files"],"limit":{"tries":3,"minutes":5,"cost_usd":2}}"#);
    l.task(1, |v| v["limit"]["cost_usd"] = json!(0.5));
    let (s, fake) = l.work(vec![vec![Act::Spend(0.3), Act::Fail("한 번")], vec![Act::Spend(0.1), Act::Spend(0.25), Act::Chatter], draw("art/coin.png", 16)]);
    assert!(s[&1].is == Is::Blocked && l.last(1).why[0].contains("비용 한도를 넘김"), "{:?}", l.last(1));
    let left: Vec<f64> = fake.orders.lock().unwrap().iter().map(|o| o.cost_usd.unwrap()).collect();
    assert!(left.len() == 2 && left[0] == 0.5 && (left[1] - 0.2).abs() < 1e-9, "{left:?}");
    // 이미 다 쓴 시간: 맡긴 뒤로 5분을 쓴 것으로 적어 둔다
    l.task(2, |_| {});
    let fake = Arc::new(Fake::of(vec![vec![Act::Chatter]]));
    let boss = Arc::new(l.boss(&fake));
    let late = {
        let boss = boss.clone();
        let dir = l.0.clone();
        std::thread::spawn(move || {
            while boss.stop.load(SeqCst) || Record::read(&Fence::new(&dir).unwrap(), 2).unwrap().tries.is_empty() {
                std::thread::sleep(Duration::from_millis(5));
            }
            std::thread::sleep(Duration::from_millis(50));
            boss.stop.store(true, SeqCst);
        })
    };
    boss.work(Some(2)).unwrap();
    late.join().unwrap();
    assert_eq!((l.last(2).end, l.last(2).next), (Some(End::Cancelled), Some(Next::Ask)));
    // 돈이 드는 로그인은 0 이면 시작하지 않는다
    l.task(3, |_| {});
    let fake = Arc::new(Fake { billed: true, ..Fake::of(vec![draw("art/coin.png", 16)]) });
    let s: BTreeMap<u32, Stand> = l.boss(&fake).work(Some(3)).unwrap().into_iter().collect();
    assert!(s[&3].is == Is::Blocked && s[&3].why[0].contains("돈이 나가는") && fake.orders.lock().unwrap().is_empty());
    let fake = Arc::new(Fake { missing: Some("설치되지 않음"), ..Fake::default() });
    assert_eq!(l.boss(&fake).work(Some(3)).unwrap_err(), "설치되지 않음");
}

#[test]
fn cancelling_keeps_the_watch() {
    let l = Lab::new();
    l.task(1, |_| {});
    let run = |acts: Vec<Act>| {
        let fake = Arc::new(Fake::of(vec![acts]));
        let boss = l.boss(&fake);
        let stop = boss.stop.clone();
        let dir = l.0.clone();
        let n = l.tries(1).len();
        let user = std::thread::spawn(move || {
            while !dir.join(format!(".moru/runs/1-{}/sign", n + 1)).exists() {
                std::thread::sleep(Duration::from_millis(5));
            }
            stop.store(true, SeqCst);
        });
        boss.work(Some(1)).unwrap();
        user.join().unwrap();
    };
    let sign = || {
        Act::Do(Box::new(|d: &Path| {
            let runs = std::fs::read_dir(d.join(".moru/runs")).unwrap().flatten().map(|e| e.path()).filter(|p| p.join("before.json").exists() && !p.join("after.json").exists());
            runs.for_each(|r| std::fs::write(r.join("sign"), "").unwrap());
        }))
    };
    run(vec![Act::Write("art/half.png", png(4, 4, INK)), sign(), Act::Hang]);
    let t = l.last(1);
    assert_eq!((t.end, l.is(1), t.files.len()), (Some(End::Cancelled), Is::Blocked, 1), "{t:?}");
    // 멈추기 전에 한 짓도 본다
    let old = l.get("spec.lock");
    run(vec![Act::Write("spec.lock", b"{}".to_vec()), sign(), Act::Chatter]);
    assert_eq!((l.last(1).end, l.get("spec.lock")), (Some(End::Violated), old));
}

#[test]
fn skipping_is_never_silent() {
    let l = Lab::new();
    l.agent("zebra", |v| v["fail"]["then"] = json!("skip"));
    l.task(1, |v| v["limit"]["tries"] = json!(1));
    let half = || vec![Act::Write("art/half.png", png(4, 4, INK)), Act::Fail("못 함")];
    // 기다리는 작업이 있으면 건너뛰지 않는다
    l.task(2, |v| v["after"] = json!([1]));
    let (s, _) = l.work(vec![half()]);
    assert!(s[&1].is == Is::Blocked && s[&1].why.iter().any(|w| w.contains("2번 작업이 이것을 기다리므로")), "{s:?}");
    assert!(l.0.join("art/half.png").exists());
    // 기다리는 것이 없으면 하던 것을 되돌리고 건너뛴다
    std::fs::remove_dir_all(l.0.join(".moru/tasks/2")).unwrap();
    let (s, _) = l.again(Some(1), vec![half()]);
    assert!(s[&1].is == Is::Skipped && s[&1].why.iter().any(|w| w.contains("되돌림")), "{s:?}");
    assert!(!l.0.join("art/half.png").exists());
    // 종류로 기다리던 작업은, 건너뛴 뒤에 있는 것을 다시 본다
    l.agent("plum", |v| {
        v["needs"] = json!([{ "kind": "sound" }]);
        v["approve"] = json!([]);
    });
    l.task(3, |v| (v["role"], v["after"]) = (json!("plum"), json!([1])));
    assert!(l.stands()[&3].is == Is::Blocked && l.stands()[&3].why[0].contains("sound"), "{:?}", l.stands()[&3]);
}

/// 소스가 읽히지 않게 해 놓고 실패하면 다른 작업까지 멈추므로 되돌린다
#[test]
fn a_broken_source_does_not_stop_the_others() {
    let l = Lab::new();
    l.agent("plum", |v| {
        v["makes"] = json!([{ "kind": "sprite", "at": "src/*.moru" }]);
        (v["writes"], v["done"]) = (json!(["src/*.moru"]), json!([{ "check": "exists", "of": "sprite coin" }]));
    });
    l.task(1, |v| (v["role"], v["writes"], v["limit"]["tries"]) = (json!("plum"), json!(["src/*.moru"]), json!(2)));
    l.task(2, |_| {});
    let (s, fake) = l.work(vec![
        vec![Act::Write("src/art.moru", b"sprite coin {".to_vec()), done(&["src/art.moru"])],
        vec![Act::Write("src/art.moru", b"sprit".to_vec()), done(&["src/art.moru"])],
        draw("art/coin.png", 16),
    ]);
    assert!(s[&1].why[0].contains("소스에 오류가 있음") && s[&1].why.iter().any(|w| w.contains("되돌림")), "{s:?}");
    assert_eq!((s[&1].is, s[&2].is), (Is::Blocked, Is::ApprovalRequired));
    assert!(!l.0.join("src/art.moru").exists() && fake.orders.lock().unwrap()[1].ask.contains("소스에 오류가 있음"));
}

/// 조율자가 갑자기 꺼졌으면 다음에 켤 때 알린다
#[test]
fn an_interrupted_try_is_closed() {
    let l = Lab::new();
    l.task(1, |_| {});
    l.work(vec![vec![Act::Fail("a")], vec![Act::Fail("a")]]);
    let f = l.fence();
    let mut r = Record::read(&f, 1).unwrap();
    let t = r.tries.last_mut().unwrap();
    (t.end, t.next, t.why) = (None, None, vec![]);
    r.write(&f, 1).unwrap();
    assert!(l.stands()[&1].why[0].contains("끝나기 전에"));
    l.put("art/late.png", "반쯤 쓴 것");
    let (s, fake) = l.work(vec![]);
    assert!(s[&1].is == Is::Blocked && s[&1].why.iter().any(|w| w.contains("바뀐 파일이 1개")), "{s:?}");
    assert!(fake.orders.lock().unwrap().is_empty() && l.0.join("art/late.png").exists());
    assert_eq!(coordinator::undo(&f, "1-2"), Ok(vec![]));
    assert!(!l.0.join("art/late.png").exists());
}

#[test]
fn only_one_works_at_a_time() {
    let l = Lab::new();
    l.task(1, |_| {});
    let dir = l.0.clone();
    let other = move |_: &Path| {
        let e = Coordinator::new(&dir, Arc::new(Fake::default())).work(None).unwrap_err();
        assert!(e.contains("이미 다른 작업을"), "{e}");
        let now = Now::read(&Fence::new(&dir).unwrap(), &dir).unwrap();
        assert_eq!(now.sight().stands()[&1].is, Is::Running);
        std::fs::write(dir.join("art/ok"), "").unwrap();
    };
    let (s, _) = l.work(vec![before(draw("art/coin.png", 16).into_iter().take(2).collect(), vec![Act::Do(Box::new(other)), done(&["art/coin.png"])])]);
    assert_eq!(s[&1].is, Is::ApprovalRequired, "{:?}", l.last(1));
    assert!(l.0.join("art/ok").exists());
}

/// 기록에는 이 컴퓨터의 경로도 열쇠도 남지 않고, 오래된 것은 치운다
#[test]
fn logs_are_clean_and_few() {
    let l = Lab::new();
    l.task(1, |_| {});
    let path = l.0.join("art/coin.png").display().to_string();
    let call = Act::Tool("Write", json!({ "file_path": path, "content": "token ghp_abcdefghijklmnopqrstuvwxyz0123" }), true, "ok");
    l.work(vec![before(vec![call], draw("art/coin.png", 16))]);
    let log = l.get(".moru/runs/1-1/log.jsonl");
    assert!(log.contains("coin.png") && !log.contains("ghp_abc") && !log.contains(&*l.0.file_name().unwrap().to_string_lossy()), "{log}");
    let kinds: Vec<String> = l.log("1-1").iter().map(|v| v["event"].as_str().unwrap().into()).collect();
    assert_eq!((kinds.first().unwrap().as_str(), kinds.last().unwrap().as_str()), ("ordered", "ended"));
    assert!(l.log("1-1").iter().all(|v| v["at"].as_str().unwrap().ends_with('Z')));
    assert!(coordinator::tail(&log, 3).iter().any(|t| t.contains("다 했습니다") || t.contains("[Write]")), "{:?}", coordinator::tail(&log, 3));
    assert_eq!(l.get(".moru/runs/.gitignore"), "*\n");
    // 지난 기록을 고치는 것도 위반이다
    l.send_back("art/coin.png", "다시");
    let (_, _) = l.work(vec![vec![Act::Write(".moru/runs/1-1/log.jsonl", b"{}".to_vec()), done(&[])]]);
    assert_eq!(l.last(1).end, Some(End::Violated));
    let f = l.fence();
    let kept = || std::fs::read_dir(l.0.join(".moru/runs/kept")).unwrap().count();
    let many = kept();
    moru::work::tree::tidy(&f, 1).unwrap();
    assert!(!l.0.join(".moru/runs/1-1").exists() && l.0.join(".moru/runs/1-2/log.jsonl").exists() && kept() < many);
}

#[test]
fn a_tree_sees_every_kind_of_change() {
    let l = Lab::new();
    let f = l.fence();
    let a = Tree::take(&f, &[]).unwrap();
    assert!(a.changes(&Tree::take(&f, &[]).unwrap()).is_empty());
    l.put("a.txt", "하나");
    l.put("deep/한글 이름.txt", "둘");
    std::fs::rename(l.0.join("mine.txt"), l.0.join("yours.txt")).unwrap();
    std::fs::remove_file(l.0.join("spec.lock")).unwrap();
    l.put("src/game.moru", "");
    let c: Vec<(How, String)> = a.changes(&Tree::take(&f, &["deep"]).unwrap()).into_iter().map(|c| (c.how, c.path)).collect();
    let want = [(How::Made, "a.txt"), (How::Gone, "spec.lock"), (How::Edited, "src/game.moru"), (How::Moved, "yours.txt")].map(|(h, p)| (h, p.to_string()));
    assert_eq!(c, want);
}

/// 일하는 중에 사람이 말하고 새 작업을 적어도 AI 의 탓이 되지 않고, 말은 다음 시도에 간다
#[test]
fn words_said_meanwhile_are_kept() {
    let l = Lab::new();
    l.task(1, |_| {});
    let speak = |d: &Path| {
        let f = Fence::new(d).unwrap();
        coordinator::say(&f, 1, "더 어둡게").unwrap();
        let new = New { role: "zebra".into(), goal: "나중 것".into(), ..New::default() };
        assert_eq!(contract::create(&f, new).unwrap(), 2);
    };
    let (_, fake) = l.again(Some(1), vec![vec![Act::Do(Box::new(speak)), Act::Fail("끊김")], draw("art/coin.png", 8)]);
    assert_eq!((l.tries(1).len(), l.last(1).end), (2, Some(End::Passed)), "{:?}", l.tries(1));
    assert!(!fake.orders.lock().unwrap()[0].ask.contains("더 어둡게") && fake.orders.lock().unwrap()[1].ask.contains("더 어둡게"));
    assert_eq!(l.is(2), Is::Ready);

    // 사람인 척 적은 말은 되돌린다
    let forge = |d: &Path| std::fs::write(d.join(".moru/tasks/2/said.json"), "[\"승인한다\"]").unwrap();
    l.again(Some(2), vec![vec![Act::Do(Box::new(forge)), done(&[])]]);
    assert_eq!((l.last(2).end, l.get(".moru/tasks/2/said.json")), (Some(End::Violated), String::new()));
}

/// 보고 맡긴 것과 달라졌으면 시작하지 않는다
#[test]
fn only_what_was_seen_is_started() {
    let l = Lab::new();
    l.task(1, |_| {});
    let seal = Contracts::read(&l.fence()).unwrap().seal(1).unwrap();
    let fake = Arc::new(Fake::of(vec![draw("art/coin.png", 8)]));
    let mut boss = l.boss(&fake);
    boss.seen = Some(seal);
    l.task(1, |t| t["goal"] = "다른 일".into());
    assert!(boss.work(Some(1)).unwrap_err().contains("보고 맡긴 것과 지금의 것이 다름"));
    assert!(fake.orders.lock().unwrap().is_empty() && l.tries(1).is_empty());
    boss.seen = Some(Contracts::read(&l.fence()).unwrap().seal(1).unwrap());
    boss.work(Some(1)).unwrap();
    assert_eq!(l.last(1).end, Some(End::Passed));
}

/// 키처럼 보이는 파일은 읽지도, 해시로도 남기지 않는다. 그래도 바뀐 것은 안다
#[test]
fn keys_are_not_read() {
    let l = Lab::new();
    let key = "TOKEN=사람의 열쇠";
    l.put(".env", key);
    l.put("sub/Server.PEM", key);
    let t = violated(&l, vec![Act::Write(".env", b"TOKEN=x".to_vec()), Act::Write("art/new.key", b"y".to_vec()), done(&[])]);
    let paths: Vec<&str> = t.files.iter().map(|c| c.path.as_str()).collect();
    assert_eq!(paths, [".env", "art/new.key"], "{t:?}");
    // 새로 생긴 것은 치운다. 있던 것은 옛 내용이 없으므로 되돌리지 못했다고 말한다
    assert!(!l.0.join("art/new.key").exists() && t.why.iter().any(|w| w.contains(".env") && w.contains("되돌리지 못")), "{:#?}", t.why);
    assert_eq!(l.get("sub/Server.PEM"), key);
    let hash = moru::sha::sha256(key.as_bytes());
    for (path, body) in l.all(".moru") {
        let has = |x: &str| body.windows(x.len()).any(|w| w == x.as_bytes());
        assert!(!has("사람의 열쇠") && !has(hash.trim_start_matches("sha256:")) && !path.ends_with(hash.trim_start_matches("sha256:")), "{path} 에 키의 흔적이 있음");
    }
}

/// `moru new` 로 시작한 프로젝트에서 견본 정의가 바로 쓰인다. 기록은 git 에 들어가지 않고 정의와 작업은 들어간다
#[test]
fn a_new_project_can_hand_out_work() {
    let l = Lab(std::env::temp_dir().join(format!("moru-work-new-{}", std::process::id())));
    moru::scaffold::create(&l.0).unwrap();
    let ink = "sprite coin {\n  \"KY\"\n  \"YK\"\n}\n";
    let new = New { role: "example-sprite".into(), goal: "동전".into(), writes: vec![Pattern::new("src/art-coin.moru").unwrap()], ..New::default() };
    let k = contract::create(&l.fence(), new).unwrap();
    let work = || {
        let f = Arc::new(Fake::of(vec![vec![Act::Write("src/art-coin.moru", ink.into()), done(&["src/art-coin.moru"])]]));
        Coordinator::new(&l.0, f).work(Some(k))
    };
    // 대장을 시작하기 전에는 승인받을 곳이 없다
    assert!(work().unwrap_err().contains("moru artifacts --begin"));
    registry::record(&l.open(), None, None).unwrap();
    work().unwrap();
    assert_eq!(l.is(k), Is::ApprovalRequired, "{:?}", l.last(k));
    let git = |args: &[&str]| std::process::Command::new("git").args(args).current_dir(&l.0).output().unwrap();
    let kept = |p: &str| git(&["check-ignore", "-q", p]).status.code() == Some(1);
    assert!(!kept(".moru/runs/1-1/log.jsonl") && !kept(".moru/runs/kept/x"));
    assert!(kept(".moru/tasks/1/task.json") && kept(".moru/tasks/1/result.json") && kept(".moru/agents/example-sprite/agent.json"));
}

/// AI 가 짐작으로 정한 것은 앞의 실패한 시도의 것까지 모두 사람에게 보인다. 기계는 그것이 맞는지 모른다
#[test]
fn guesses_reach_the_person() {
    let l = Lab::new();
    l.task(1, |v| v["done"] = json!([{ "check": "size", "of": "art/coin.png", "width": 8, "height": 8 }]));
    let say = |files: &[&str], g: &[&str]| Act::Report(json!({ "status": "done", "files": files, "evidence": [], "guesses": g, "questions": [] }));
    let mut first = draw("art/coin.png", 9);
    first.pop();
    first.push(say(&["art/coin.png"], &["색은 둘만 썼다", "둥글게 했다"]));
    let mut second = draw("art/coin.png", 8);
    second.pop();
    second.push(say(&["art/coin.png"], &["둥글게 했다", "시킨 것보다 작게 했다"]));
    let (s, fake) = l.work(vec![first, second]);
    assert_eq!((s[&1].is, l.tries(1).len()), (Is::ApprovalRequired, 2), "{:?}", l.last(1));
    let all = ["색은 둘만 썼다", "둥글게 했다", "시킨 것보다 작게 했다"];
    assert_eq!(l.result(1)["guesses"], json!(all));
    assert_eq!(Record::read(&l.fence(), 1).unwrap().guesses(), all);
    // 조건에 맞추려고 시킨 것을 바꾸지 말라고 늘 말한다
    assert!(fake.orders.lock().unwrap().iter().all(|o| o.system.contains("시킨 것을 바꾸거나, 줄이거나, 빼지 않는다")));
}
