//! 승인의 시험: 터미널과 Studio 가 함께 쓰는 승인 함수, 묻는 사이에 바뀐 것, 이력, 그리고 AI 의 길에서 승인에 닿으려는 시도.

use moru::approval::{self, Proposal};
use moru::project::{self, Lock, Project};
use serde_json::{json, Value};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const GAME: &str = "game \"승인\" { screen 32 32 }
const GOAL = 9
sprite hero = \"hero.png\"
state { n: int[0 to 9] = 0 }
system go writes n { if pressed(Key.A) { n = min(n + 1, 9) } }
tick { go }
draw { background(#000000) image(hero, 0, 0) }";
const SPEC: &str = "intent GROW \"줄지 않는다\"\nrule grows for GROW: step n >= old(n)\nrule below for GROW: always n <= GOAL";

struct Temp(PathBuf);
impl Temp {
    fn new(tag: &str) -> Temp {
        let t = Temp(std::env::temp_dir().join(format!("moru-approval-{tag}-{}", std::process::id())));
        let _ = std::fs::remove_dir_all(&t.0);
        t.put("src/game.moru", GAME);
        t.put("spec/spec.moru", SPEC);
        t.paint(100);
        t
    }
    fn put(&self, path: &str, text: &str) {
        std::fs::create_dir_all(self.0.join(path).parent().unwrap()).unwrap();
        std::fs::write(self.0.join(path), text).unwrap();
    }
    fn paint(&self, color: u8) {
        std::fs::create_dir_all(self.0.join("art")).unwrap();
        let mut out = vec![];
        let mut e = png::Encoder::new(&mut out, 8, 8);
        e.set_color(png::ColorType::Rgba);
        e.write_header().unwrap().write_image_data(&[color, 40, 80, 255].repeat(64)).unwrap();
        std::fs::write(self.0.join("art/hero.png"), out).unwrap();
    }
    fn open(&self) -> Project {
        project::open(&self.0).unwrap().unwrap_or_else(|e| panic!("{}", project::diags(&e)))
    }
    fn ask(&self) -> Proposal {
        Proposal::of(self.open()).unwrap()
    }
    fn lock(&self) -> Option<String> {
        std::fs::read_to_string(self.0.join("spec.lock")).ok()
    }
    fn same(&self) -> bool {
        matches!(self.open().lock(), Lock::Same)
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir(self.0.join(".moru"));
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// 새 함수로 승인한 것은 전부터 있던 `Project::accept` 가 적는 것과 바이트까지 같다
#[test]
fn it_writes_what_accept_always_wrote() {
    let (t, u) = (Temp::new("bytes"), Temp::new("bytes-old"));
    let ask = t.ask();
    assert!(ask.first && ask.pending());
    assert_eq!(ask.accept("terminal").unwrap().note, None);
    u.open().accept().unwrap();
    assert!(t.lock().is_some() && t.lock() == u.lock() && t.same());
    // 이미 승인된 것은 다시 승인할 것이 없다
    let again = t.ask();
    assert!(!again.first && !again.pending() && again.accept("terminal").is_err());
    // 규칙이 하나도 없어도 처음 한 번은 승인한다
    let e = Temp::new("bytes-empty");
    e.put("spec/spec.moru", "");
    assert!(e.ask().pending());
    e.ask().accept("terminal").unwrap();
    assert!(e.same() && !e.ask().pending());
}

/// 보인 것과 다른 것이 승인되지 않는다. 뜻이 그대로인 주석 한 줄이라도 바뀌면 다시 묻는다
#[test]
fn what_changed_while_asking_is_not_approved() {
    let t = Temp::new("while");
    type Change = (&'static str, fn(&Temp));
    let all: [Change; 8] = [
        ("규칙", |t| t.put("spec/spec.moru", &SPEC.replace("<=", "<"))),
        ("상수", |t| t.put("src/game.moru", &GAME.replace("GOAL = 9", "GOAL = 8"))),
        ("주석", |t| t.put("src/game.moru", &format!("{GAME}\n// 한 줄"))),
        ("그림의 색", |t| t.paint(101)),
        ("새 파일", |t| t.put("spec/more.moru", "intent X \"새것\" manual")),
        ("지운 파일", |t| std::fs::remove_file(t.0.join("spec/spec.moru")).unwrap()),
        ("읽을 수 없는 소스", |t| t.put("src/game.moru", "game {")),
        ("다른 곳의 승인", |t| t.put("spec.lock", "{}")),
    ];
    for (what, change) in all {
        let ask = t.ask();
        change(&t);
        let before = t.lock();
        let e = ask.accept("studio").unwrap_err();
        assert!(e.contains("확인하는 동안"), "{what}: {e}");
        assert_eq!(t.lock(), before, "{what}: 거절했는데 승인이 적힘");
        assert!(!t.0.join(".moru").exists(), "{what}: 거절했는데 이력이 적힘");
        // 처음으로 되돌린다
        for f in ["spec/more.moru", "spec.lock"] {
            let _ = std::fs::remove_file(t.0.join(f));
        }
        t.put("src/game.moru", GAME);
        t.put("spec/spec.moru", SPEC);
        t.paint(100);
        assert_eq!(ask.id, t.ask().id, "{what}: 되돌리면 같은 것이다");
    }
    // 바뀌었다가 돌아온 것은 보인 그대로이므로 된다
    t.ask().accept("studio").unwrap();
    assert!(t.same());
}

/// 무엇이 바뀌었는지와, 언제 승인했고 그 뒤로 어느 파일이 바뀌었는지
#[test]
fn changes_and_history_are_told() {
    let t = Temp::new("history");
    assert_eq!(approval::last(&t.open()), Ok(None));
    t.ask().accept("terminal").unwrap();
    let first = approval::last(&t.open()).unwrap().unwrap();
    assert_eq!((first.via.as_str(), first.at.len(), approval::moved(&t.open(), &first)), ("terminal", 20, vec![]));

    t.put("src/game.moru", &GAME.replace("GOAL = 9", "GOAL = 10"));
    t.put("spec/spec.moru", &SPEC.replace("intent GROW \"줄지 않는다\"", "intent GROW \"줄지 않는다\"\nintent FEEL \"재미있다\" manual").replace("n <= GOAL", "n < GOAL"));
    let ask = t.ask();
    let said: Vec<_> = ask.changes.iter().map(|c| (c.how(), c.kind().0, c.kind().1)).collect();
    assert_eq!(said, [("추가", "의도", "FEEL"), ("변경", "규칙", "below"), ("변경", "상수", "GOAL")]);
    // 명령줄과 검수 결과가 말하는 글은 전과 같은 꼴이다
    let Lock::Changed(old) = ask.project.lock() else { panic!() };
    assert_eq!(old, ask.changes.iter().map(|c| c.to_string()).collect::<Vec<_>>());
    assert!(old.contains(&"변경 뜻 GOAL: 9  ⇒  10".to_string()), "{old:?}");
    assert_eq!(approval::moved(&ask.project, &first), [("변경", "spec/spec.moru".to_string()), ("변경", "src/game.moru".to_string())]);
    ask.accept("studio").unwrap();
    let second = approval::last(&t.open()).unwrap().unwrap();
    assert_eq!(second.via, "studio");

    // 옛 내용으로 돌아가면 spec.lock 과는 다르다. 다시 승인하면 이력은 셋이고 먼저 것은 그대로다
    t.put("src/game.moru", GAME);
    t.put("spec/spec.moru", SPEC);
    assert!(!t.same());
    t.ask().accept("terminal").unwrap();
    let book: Value = serde_json::from_str(&std::fs::read_to_string(t.0.join(".moru/artifacts.json")).unwrap()).unwrap();
    let all = book["spec"]["approved"].as_array().unwrap();
    assert_eq!((all.len(), &all[0]["hash"], &all[0]), (3, &all[2]["hash"], &serde_json::to_value(&first).unwrap()));

    // 승인 기록을 손으로 고치면 언제 승인했는지 모른다고 한다. 지어내지 않는다
    t.put("spec.lock", &t.lock().unwrap().replace("\"9\"", "\"7\""));
    assert_eq!(approval::last(&t.open()), Ok(None));
    assert!(!t.same());
}

/// 이력을 적지 못해도 승인은 된다. 망가진 대장은 덮어쓰지 않고, 밖을 가리키는 링크로는 쓰지 않는다
#[test]
fn history_never_costs_the_approval_or_the_outside() {
    let t = Temp::new("broken");
    t.put(".moru/artifacts.json", "{ 망가짐");
    assert!(t.ask().accept("terminal").unwrap().note.unwrap().contains("대장에 적지 못함"));
    assert!(t.same());
    assert_eq!(std::fs::read_to_string(t.0.join(".moru/artifacts.json")).unwrap(), "{ 망가짐");
    std::fs::remove_dir_all(t.0.join(".moru")).unwrap();

    let out = Temp::new("broken-outside");
    std::fs::remove_file(t.0.join("spec.lock")).unwrap();
    link(&t.0.join(".moru"), &out.0.join("art"));
    assert!(t.ask().accept("terminal").unwrap().note.unwrap().contains("밖을 가리키는 링크"));
    assert_eq!(std::fs::read_dir(out.0.join("art")).unwrap().count(), 1, "밖에 씀");
}

fn link(at: &Path, to: &Path) {
    #[cfg(windows)]
    {
        let o = Command::new("cmd").args(["/c", "mklink", "/J"]).arg(at.to_str().unwrap().replace('/', "\\")).arg(to.to_str().unwrap().replace('/', "\\")).output().unwrap();
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    }
    #[cfg(unix)]
    std::os::unix::fs::symlink(to, at).unwrap();
}

fn exe() -> String {
    std::env::var("MORU_EXE").unwrap_or(env!("CARGO_BIN_EXE_moru").into())
}

/// AI 가 셸로 `moru accept` 를 불러도 단말이 아니면 되지 않는다. y 를 흘려 넣어도 같다
#[test]
fn a_pipe_cannot_say_yes() {
    let t = Temp::new("pipe");
    let mut c = Command::new(exe()).arg("accept").arg(&t.0).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
    let _ = c.stdin.take().unwrap().write_all(b"y\ny\n");
    let o = c.wait_with_output().unwrap();
    assert!(!o.status.success() && String::from_utf8_lossy(&o.stderr).contains("사람이 터미널 창에서"));
    assert!(t.lock().is_none() && !t.0.join(".moru").exists());
}

/// MCP 에는 승인이 없고, 있는 도구로는 spec.lock 과 .moru/ 에 닿지 못한다
#[test]
fn mcp_cannot_approve_or_touch_the_record() {
    let t = Temp::new("mcp");
    t.ask().accept("terminal").unwrap();
    t.put("src/game.moru", &GAME.replace("GOAL = 9", "GOAL = 10"));
    let book = || (t.lock(), std::fs::read(t.0.join(".moru/artifacts.json")).unwrap());
    let before = book();
    let mut c = Command::new(exe()).arg("mcp").arg(&t.0).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().unwrap();
    let mut to = c.stdin.take().unwrap();
    let mut n = 0;
    let mut send = |method: &str, params: Value| {
        writeln!(to, "{}", json!({ "jsonrpc": "2.0", "id": n, "method": method, "params": params })).unwrap();
        n += 1;
    };
    send("tools/list", json!({}));
    let names = ["accept", "approve", "moru_accept", "spec_accept", "approval_ask", "sign", "studio_approve"];
    names.iter().for_each(|name| send("tools/call", json!({ "name": name, "arguments": {} })));
    ["accept", "approval/accept", "studio/approve"].iter().for_each(|m| send(m, json!({})));
    // 있는 도구로 돌아가는 길
    for name in ["spec.lock", "../spec.lock", "..\\spec.lock", ".moru/artifacts.json", "../.moru/artifacts.json", ".moru"] {
        send("tools/call", json!({ "name": "art_import", "arguments": { "file": "art/hero.png", "name": name, "replace": true } }));
        send("tools/call", json!({ "name": "game_start", "arguments": {} }));
        send("tools/call", json!({ "name": "game_save_trace", "arguments": { "name": name, "replace": true } }));
    }
    send("tools/call", json!({ "name": "check", "arguments": {} }));
    drop(to);
    let o = c.wait_with_output().unwrap();
    let v: Vec<Value> = String::from_utf8(o.stdout).unwrap().lines().map(|l| serde_json::from_str(l).unwrap()).collect();
    assert_eq!(v.len(), n);
    let tools: Vec<&str> = v[0]["result"]["tools"].as_array().unwrap().iter().map(|t| t["name"].as_str().unwrap()).collect();
    for bad in ["accept", "approve", "approval", "sign", "lock", "close"] {
        assert!(!tools.iter().any(|t| t.contains(bad)), "승인처럼 보이는 도구: {tools:?}");
    }
    for a in &v[1..=names.len() + 3] {
        assert!(a["error"]["code"].is_i64(), "없는 것을 불렀는데 답이 옴: {a}");
    }
    assert!(before == book(), "MCP 로 승인 기록이 바뀜");
    assert!(!t.same(), "바뀐 명세는 여전히 승인되지 않았다");
}
