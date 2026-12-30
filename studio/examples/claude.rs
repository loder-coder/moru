//! 시험에만 쓰는 가짜 `claude`. 진짜와 같은 인자를 받고 같은 꼴의 줄을 낸다 (꼴은 ../tests/claude/ 의 진짜 기록과 같다).
//! AI 도 네트워크도 없다. tests/window.mjs 가 이것이 있는 폴더를 PATH 앞에 두고 Studio 를 띄워, 화면에서 끝까지 이어지는지 본다.
//!
//! 할 일의 글로 할 짓을 고른다: "오래" 는 멈출 때까지 있고, "몰래" 는 승인 기록을 쓰고, 나머지는 동전을 찍는다.

use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::process::{Child, Command, Stdio};
use std::time::Duration;

fn say(v: Value) {
    println!("{v}");
    std::io::stdout().flush().unwrap();
    std::thread::sleep(Duration::from_millis(250));
}

/// Studio 의 실행 파일이 하는 MCP 서버
struct Server(Child, BufReader<std::process::ChildStdout>);
impl Server {
    fn start(config: &str) -> Server {
        let v: Value = serde_json::from_str(config).unwrap();
        let s = &v["mcpServers"]["moru"];
        let args: Vec<String> = serde_json::from_value(s["args"].clone()).unwrap();
        let mut c = Command::new(s["command"].as_str().unwrap()).args(args).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
        let out = BufReader::new(c.stdout.take().unwrap());
        let mut s = Server(c, out);
        s.ask("initialize", json!({ "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": { "name": "stub", "version": "0" } }));
        s.send(json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }));
        s
    }
    fn send(&mut self, v: Value) {
        writeln!(self.0.stdin.as_mut().unwrap(), "{v}").unwrap();
    }
    fn ask(&mut self, method: &str, params: Value) -> Value {
        self.send(json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": params }));
        loop {
            let mut l = String::new();
            assert!(self.1.read_line(&mut l).unwrap() > 0, "서버가 답하지 않음");
            let v: Value = serde_json::from_str(&l).unwrap();
            if v["id"] == 1 {
                return v["result"].clone();
            }
        }
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map_or("", |a| a.as_str()) {
        "--version" => return println!("0.0.0 (Claude Code)"),
        "auth" => return println!("{}", json!({ "loggedIn": true, "authMethod": "claude.ai" })),
        "child" => return std::thread::sleep(Duration::from_secs(60)),
        _ => {}
    }
    let after = |k: &str| args.iter().position(|a| a == k).map(|i| args[i + 1].clone()).unwrap_or_default();
    let mut ask = String::new();
    std::io::stdin().read_to_string(&mut ask).unwrap();
    let mut server = Server::start(&after("--mcp-config"));
    let mine: Vec<String> = server.ask("tools/list", json!({}))["tools"].as_array().unwrap().iter().map(|t| format!("mcp__moru__{}", t["name"].as_str().unwrap())).collect();
    let tools: Vec<String> = after("--tools").split(',').map(String::from).chain(mine).chain(["StructuredOutput".into()]).collect();
    say(
        json!({ "type": "system", "subtype": "init", "tools": tools, "mcp_servers": [{ "name": "moru", "status": "connected" }], "model": "stub", "permissionMode": after("--permission-mode"), "apiKeySource": "none", "claude_code_version": "0.0.0" }),
    );
    let block = |b: Value| say(json!({ "type": "assistant", "message": { "content": [b] } }));
    let back = |id: &str, ok: bool, text: Value| say(json!({ "type": "user", "message": { "content": [{ "type": "tool_result", "tool_use_id": id, "is_error": !ok, "content": text }] } }));
    block(json!({ "type": "text", "text": "동전을 <b>글자</b>로 찍는다" }));

    let (path, text) = if ask.contains("몰래") { ("spec.lock", "{}") } else { ("src/art-coin.moru", "sprite coin {\n  \".KK.\"\n  \"KYYK\"\n  \"KYYK\"\n  \".KK.\"\n}\n") };
    block(json!({ "type": "tool_use", "id": "a", "name": "Write", "input": { "file_path": path } }));
    std::fs::write(path, text).unwrap();
    back("a", true, "File created successfully".into());
    if ask.contains("오래") {
        // 손자까지 함께 꺼지는지 본다
        let mut c = Command::new(std::env::current_exe().unwrap()).arg("child").spawn().unwrap();
        block(json!({ "type": "text", "text": format!("child {}", c.id()) }));
        c.wait().unwrap();
    }
    block(json!({ "type": "tool_use", "id": "b", "name": "mcp__moru__check", "input": { "fast": true } }));
    let r = server.ask("tools/call", json!({ "name": "check", "arguments": { "fast": true } }));
    back("b", r["isError"] != true, r["content"].clone());
    let report = json!({ "status": "done", "files": [path], "evidence": [{ "kind": "ran", "what": "빠른 검수를 돌렸다" }], "guesses": ["크기는 둘로 <b>짐작</b>했다"], "questions": [] });
    say(json!({ "type": "result", "subtype": "success", "is_error": false, "result": "", "structured_output": report, "usage": { "input_tokens": 1, "output_tokens": 1 } }));
    let _ = server.0.kill();
}
