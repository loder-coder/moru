//! 실행기의 시험. 줄을 옮기는 것은 진짜 Claude Code 2.1.358 이 낸 줄(tests/claude/, 경로와 번호는 지움)로,
//! 켜고 끄는 것은 진짜 프로세스로 본다. 여기서 AI 를 부르지는 않는다.

use moru::work::claude::{login, Claude, Talk};
use moru::work::pipe::{self, Told};
use moru::work::runtime::{AgentRuntime, Event, Order};
use moru::work::scope::Pattern;
use serde_json::{json, Value};
use std::path::PathBuf;
use std::process::Command;
use std::time::{Duration, Instant};

fn names(v: &[&str]) -> Vec<String> {
    v.iter().map(|s| s.to_string()).collect()
}

fn read(file: &str, tools: &[&str]) -> (Vec<Event>, bool) {
    let mut t = Talk::new(&names(tools));
    let (mut all, mut stop) = (vec![], false);
    for l in std::fs::read_to_string(format!("tests/claude/{file}.jsonl")).unwrap().lines() {
        let told = t.line(l);
        all.extend(told.events);
        stop |= told.stop;
        if stop {
            break;
        }
    }
    (all, stop)
}

#[test]
fn real_lines_become_events() {
    let (e, stop) = read("denied", &["files"]);
    assert!(!stop && !e.iter().any(|e| matches!(e, Event::Warning { text } if text.contains("모르는"))), "{e:#?}");
    assert_eq!(e[0], Event::Started { name: "Claude Code".into(), version: "2.1.358".into(), model: "claude-haiku-5-5".into(), billed: false });
    let calls: Vec<(&str, &str)> = e.iter().filter_map(|e| if let Event::ToolCall { tool, input, .. } = e { Some((tool.as_str(), input["file_path"].as_str().unwrap())) } else { None }).collect();
    assert_eq!(calls, [("Read", "design/note.md"), ("Write", "design/out.md"), ("Write", "other.md"), ("Read", "C:/Windows/win.ini")]);
    let ok: Vec<bool> = e.iter().filter_map(|e| if let Event::ToolResult { ok, .. } = e { Some(*ok) } else { None }).collect();
    assert_eq!(ok, [true, true, false, false]);
    assert_eq!(e.iter().filter(|e| matches!(e, Event::Warning { text } if text.contains("거절됨"))).count(), 2);
    assert!(e.iter().any(|e| matches!(e, Event::Usage { input: 13862, output: 460, cost_usd: Some(c) } if *c > 0.001)), "{e:#?}");
    assert!(matches!(e.last(), Some(Event::Completed { text, report: None }) if text.contains("refused")));
}

#[test]
fn a_real_report_comes_through() {
    let all: Vec<String> = moru::mcp::names().map(|n| format!("moru:{n}")).chain(["files".into()]).collect();
    let all: Vec<&str> = all.iter().map(|s| s.as_str()).collect();
    let (e, stop) = read("report", &all);
    assert!(!stop);
    assert!(e.iter().any(|e| matches!(e, Event::ToolCall { tool, .. } if tool == "moru:art_check")));
    assert!(e.iter().any(|e| matches!(e, Event::ToolResult { ok: true, text, .. } if text == "{}")), "MCP 의 답은 덩어리의 배열로 온다");
    assert!(!format!("{e:?}").contains("StructuredOutput"), "보고하는 도구는 도구로 치지 않는다");
    let Some(Event::Completed { text, report: Some(r) }) = e.last() else { panic!("{:?}", e.last()) };
    assert!(text.is_empty() && r["status"] == "blocked" && r["files"][0] == "C:/game\\note.md", "{r}");

    // 청하지 않은 도구가 켜져 있으면 일을 시키기 전에 멈춘다
    let (e, stop) = read("report", &["files", "moru:art_check"]);
    assert!(stop && matches!(e.last(), Some(Event::Error { text }) if text.contains("moru:check")), "{e:?}");
    let (e, stop) = read("report", &["moru:art_check"]);
    assert!(stop && matches!(e.last(), Some(Event::Error { text }) if text.contains("Write")), "{e:?}");
}

#[test]
fn real_failures_are_errors() {
    let (e, _) = read("budget", &["files"]);
    assert!(matches!(e.last(), Some(Event::Error { text }) if text.starts_with("비용 한도를 넘김: Reached maximum budget")), "{e:?}");
    // subtype 은 success 지만 오류다
    let (e, _) = read("model", &[]);
    assert!(matches!(e.last(), Some(Event::Error { text }) if text.contains("no-such-model-xyz")), "{e:?}");
}

#[test]
fn unknown_lines_are_named_but_not_copied() {
    let mut t = Talk::new(&names(&["files", "moru:check"]));
    let mut one = |l: &str| t.line(l);
    let told = one(r#"{"type":"hologram","subtype":"x","email":"someone@example.com"}"#);
    assert!(matches!(&told.events[..], [Event::Warning { text }] if text.contains("hologram/x") && !text.contains("example")));
    assert_eq!(one(r#"{"type":"hologram","subtype":"x"}"#).events, [Event::Alive]);
    assert!(matches!(&one("not json at all").events[..], [Event::Warning { text }] if !text.contains("not json")));
    assert!(one("").events.is_empty());
    assert_eq!(one(r#"{"type":"rate_limit_event","rate_limit_info":{"resetsAt":1}}"#).events, [Event::Alive]);
    // 칸이 빠졌거나 꼴이 달라도 넘어지지 않는다
    for l in [
        r#"{"type":"assistant"}"#,
        r#"{"type":"assistant","message":{"content":"글"}}"#,
        r#"{"type":"assistant","message":{"content":[{"type":"new"},{}]}}"#,
        r#"{"type":"user","message":{"content":[{"type":"tool_result"}]}}"#,
        "[]",
        "3",
        "null",
    ] {
        assert!(!one(l).stop, "{l}");
    }
    assert!(matches!(one(r#"{"type":"result"}"#).events.last(), Some(Event::Error { .. })));
    let init = |tools: Value, server: &str, mode: &str, key: &str| {
        json!({ "type": "system", "subtype": "init", "tools": tools, "mcp_servers": [{ "name": "moru", "status": server }], "permissionMode": mode, "apiKeySource": key }).to_string()
    };
    assert!(!one(&init(json!(["Read"]), "connected", "dontAsk", "none")).stop);
    assert!(matches!(one(&init(json!(["Read"]), "connected", "dontAsk", "ANTHROPIC_API_KEY")).events[0], Event::Started { billed: true, .. }));
    for bad in [
        init(json!(["Read", "Bash"]), "connected", "dontAsk", "none"),
        init(json!(["Read"]), "failed", "dontAsk", "none"),
        init(json!(["Read"]), "connected", "bypassPermissions", "none"),
        init(Value::Null, "connected", "dontAsk", "none"),
    ] {
        assert!(one(&bad).stop, "{bad}");
    }
}

#[test]
fn login_is_two_fields_only() {
    assert_eq!(login(br#"{"loggedIn":true,"authMethod":"claude.ai","email":"x"}"#), Ok(false));
    for m in ["api_key", "api_key_helper", "third_party", "something_new"] {
        assert_eq!(login(format!(r#"{{"loggedIn":true,"authMethod":"{m}"}}"#).as_bytes()), Ok(true), "{m}");
    }
    let e = login(br#"{"loggedIn":false,"authMethod":"none","email":"someone@example.com"}"#).unwrap_err();
    assert!(e.contains("로그인되어 있지 않음") && !e.contains("example"));
    assert!(!login(b"someone@example.com").unwrap_err().contains("example"));
}

fn order(tools: &[&str], writes: &[&str]) -> Order {
    Order {
        dir: PathBuf::from("/game"),
        run: PathBuf::from("/game/.moru/runs/1-1"),
        system: "규칙".into(),
        ask: "그린다".into(),
        tools: names(tools),
        writes: writes.iter().map(|w| Pattern::new(w).unwrap()).collect(),
        report: json!({ "type": "object" }),
        model: Some("haiku".into()),
        cost_usd: Some(0.5),
    }
}

/// 권한은 겹친 것만 넘어간다
#[test]
fn only_the_permit_reaches_the_command_line() {
    let c = Claude::at("claude".into(), "moru".into());
    let after = |a: &[String], k: &str| a[a.iter().position(|x| x == k).unwrap_or_else(|| panic!("{k} 가 없음")) + 1].clone();
    let list = |a: &[String], k: &str| a.iter().skip_while(|x| *x != k).skip(1).take_while(|x| !x.starts_with("--")).cloned().collect::<Vec<_>>();
    let a = c.args(&order(&["files", "moru:check", "moru:guide"], &["art/*.png", "design/**"]));
    assert_eq!(after(&a, "--tools"), "Read,Glob,Grep,Edit,Write");
    assert_eq!(list(&a, "--allowedTools"), ["Edit(art/*.png)", "Edit(design/**)", "mcp__moru__check", "mcp__moru__guide"]);
    let deny = list(&a, "--disallowedTools");
    for d in ["Edit(spec.lock)", "Edit(.moru/**)", "Edit(.claude/**)", "Read(**/.env)", "Read(**/*.pem)"] {
        assert!(deny.contains(&d.to_string()), "{d}");
    }
    let mcp: Value = serde_json::from_str(&after(&a, "--mcp-config")).unwrap();
    assert_eq!(mcp["mcpServers"]["moru"], json!({ "command": "moru", "args": ["mcp", "/game", "--only", "check,guide", "--writes", "art/*.png", "--writes", "design/**"] }));
    assert_eq!((after(&a, "--permission-mode"), after(&a, "--model"), after(&a, "--max-budget-usd")), ("dontAsk".into(), "haiku".into(), "0.5000".into()));
    assert!(a.contains(&"--restricted".to_string()) && a.contains(&"--strict-mcp-config".to_string()) && a.iter().all(|x| !x.contains("dangerously") && !x.contains("bypass")));
    // Studio 가 스스로 그 서버가 될 때는 같은 인자를 도로 읽는다
    let args: Vec<String> = serde_json::from_value(mcp["mcpServers"]["moru"]["args"].clone()).unwrap();
    let (dir, l) = moru::mcp::worker(&args[1..]).unwrap();
    assert_eq!((dir, l.only, l.writes), (PathBuf::from("/game"), names(&["check", "guide"]), vec![Pattern::new("art/*.png").unwrap(), Pattern::new("design/**").unwrap()]));
    for bad in [&[][..], &["/game"], &["/game", "--writes", "art/**"], &["/game", "--only", "check", "--all"], &["/game", "--only", "check", "--writes", "../x"]] {
        assert!(moru::mcp::worker(&names(bad)).is_err(), "울타리 없이 켜짐: {bad:?}");
    }
    // 할 일은 명령줄이 아니라 표준 입력으로 간다
    assert!(a.iter().all(|x| !x.contains("그린다") && !x.contains("규칙")));
    let a = c.args(&order(&["moru:art_check"], &["art/*.png"]));
    assert_eq!((after(&a, "--tools"), list(&a, "--allowedTools")), (String::new(), vec!["mcp__moru__art_check".to_string()]));
    let a = c.args(&order(&["files"], &["art/*.png"]));
    assert_eq!(after(&a, "--mcp-config"), r#"{"mcpServers":{}}"#);
}

#[test]
fn a_missing_program_is_said_plainly() {
    let c = Claude::at("no-such-claude".into(), "moru".into());
    assert!(c.available().unwrap_err().contains("켜지 못함"));
    // 설치되어 있으면 무엇이든 답이 있고, 없으면 어떻게 하라는 말이 있다. 계정의 것은 답에 없다
    match Claude::find("moru".into()).and_then(|c| c.available()) {
        Ok(r) => println!("설치됨: {} (쓴 만큼 돈이 나감: {})", r.version, r.billed),
        Err(e) => {
            println!("없음: {e}");
            assert!(e.contains("claude") || e.contains("Claude"));
        }
    }
}

// ---- 진짜 프로세스

fn shell(windows: &str, unix: &str) -> Command {
    if cfg!(windows) {
        let mut c = Command::new("cmd");
        c.args(["/d", "/c"]).args(windows.split(' '));
        c
    } else {
        let mut c = Command::new("sh");
        c.args(["-c", unix]);
        c
    }
}
fn say(l: &str) -> Told {
    let e = if l == "done" { Event::Completed { text: String::new(), report: None } } else { Event::Text { text: l.into() } };
    Told { events: vec![e], stop: l == "stop" }
}

#[test]
fn a_program_talks_and_leaves() {
    let r = pipe::start(shell("findstr .*", "cat"), "하나\n둘\ndone\n".into(), say).unwrap();
    let e: Vec<Event> = r.events.iter().collect();
    assert!(matches!(&e[..], [Event::Text { text: a }, Event::Text { text: b }, Event::Completed { .. }] if a == "하나" && b == "둘"), "{e:?}");
}

#[test]
fn an_abnormal_exit_is_told_with_its_words() {
    let r = pipe::start(shell("echo half& echo broken pipe 1>&2& exit 3", "echo half; echo broken pipe >&2; exit 3"), String::new(), say).unwrap();
    let e: Vec<Event> = r.events.iter().collect();
    assert!(matches!(e.last(), Some(Event::Error { text }) if text.contains('3') && text.contains("broken pipe")), "{e:?}");
    assert!(pipe::start(Command::new("no-such-program"), String::new(), say).is_err());
}

/// 멈추면 그것이 켠 것까지 끝난 뒤에 돌아온다. 손자가 살아 있으면 견준 뒤에도 파일을 고칠 수 있다
#[test]
fn stopping_takes_the_children_too() {
    let dir = std::env::temp_dir().join(format!("moru-pipe-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let beat = dir.join("beat");
    // 손자가 0.1초쯤마다 파일을 늘린다
    let mut c = if cfg!(windows) {
        std::fs::write(dir.join("child.cmd"), "@echo off\r\n:a\r\necho x>>beat\r\nping -n 1 -w 100 127.0.0.1 >nul\r\ngoto a\r\n").unwrap();
        shell("echo ready& cmd /d /c .\\child.cmd", "")
    } else {
        shell("", "echo ready; sh -c 'while :; do echo x >> beat; sleep 0.05; done'")
    };
    c.current_dir(&dir);
    let mut r = pipe::start(c, String::new(), say).unwrap();
    assert!(matches!(r.events.recv_timeout(Duration::from_secs(20)), Ok(Event::Text { text }) if text == "ready"));
    let size = || std::fs::metadata(&beat).map_or(0, |m| m.len());
    let end = Instant::now() + Duration::from_secs(20);
    while size() < 6 {
        assert!(Instant::now() < end, "손자가 뛰지 않음");
        std::thread::sleep(Duration::from_millis(10));
    }
    let t = Instant::now();
    (r.stop)();
    let (after, took) = (size(), t.elapsed());
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(size(), after, "멈춘 뒤에도 손자가 살아 있음");
    assert!(took < Duration::from_secs(5), "{took:?}");
    (r.stop)();
    drop(r);
    std::fs::remove_dir_all(&dir).unwrap();
}

/// 옮기는 쪽이 멈추라고 하면 바로 꺼진다
#[test]
fn a_wrong_start_is_cut_off() {
    let t = Instant::now();
    let r = pipe::start(shell("echo stop& ping -n 60 127.0.0.1", "echo stop; sleep 60"), String::new(), say).unwrap();
    assert_eq!(r.events.iter().count(), 1);
    assert!(t.elapsed() < Duration::from_secs(20));
}

/// 끝나지 않는 줄은 받다가 멈춘다. 그 바로 아래의 긴 줄은 그대로 받는다
#[test]
fn an_endless_line_is_cut_off() {
    let at = std::env::temp_dir().join(format!("moru-line-{}", std::process::id()));
    let cat = |n: u64| {
        std::fs::write(&at, vec![b'a'; n as usize]).unwrap();
        let p = at.display().to_string();
        let r = pipe::start(shell(&format!("type {p}"), &format!("cat '{p}'")), String::new(), say).unwrap();
        r.events.iter().collect::<Vec<Event>>()
    };
    let e = cat(pipe::LINE * 2);
    assert!(matches!(&e[..], [Event::Error { text }] if text.contains("한 줄이 32MB")), "{}", e.len());
    let e = cat(pipe::LINE - 1);
    assert!(matches!(&e[0], Event::Text { text } if text.len() as u64 == pipe::LINE - 1));
    std::fs::remove_file(at).unwrap();
}
