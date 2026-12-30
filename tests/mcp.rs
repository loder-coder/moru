//! MCP 통합 시험: 진짜 `moru mcp` 를 띄우고 표준 입출력으로만 말한다. 다른 도구 없이 CI 에서 돈다.
//!
//! 규격이 요구하는 꼴은 여기에 따로 적었다. 서버의 코드를 불러 쓰지 않으므로 서버가 틀리면 함께 틀리지 않는다.
//! 공식 SDK 와 공식 스키마로 하는 확인은 tests/clients/ 에 있다.

use serde_json::{json, Value};
use std::collections::BTreeSet;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{channel, Receiver};
use std::time::{Duration, Instant};

const MODERN: &str = "2026-07-28";

/// 놀이를 하는 데 넉넉하고, 상태를 손으로 셀 수 있는 게임
const GAME: &str = "game \"작은 게임\" { screen 64 48 fps 60 }
enum Mode { Title, Play, Win }
state { mode: Mode = Mode.Title  n: int[0 to 50] = 0  hits: int[0 to 9] = 0 }
map level { \"#..#\" \"....\" }
sound beep { freq: 300, slide: 0, ms: 50, volume: 40, noise: 0 }
system begin when mode == Mode.Title writes mode { if pressed(Key.Start) { mode = Mode.Play } }
system count when mode == Mode.Play writes n, hits, mode {
  n = min(n + 1, 50)
  if pressed(Key.A) { hits = min(hits + 1, 9)  play beep }
  if n == 50 { mode = Mode.Win }
}
tick { begin count }
draw { background(#102030)  rect(n, 10, 2, 2, #ffffff) }";
const SPEC: &str = "intent WIN \"끝까지 가면 이긴다\"  goal can_win for WIN: reach mode == Mode.Win within 200
rule n_grows for WIN: step n >= old(n)";

/// 다른 실행 파일을 시험하려면 MORU_EXE 로 준다 (고치기 전의 것이 정말 떨어지는지 볼 때)
fn exe() -> String {
    std::env::var("MORU_EXE").unwrap_or(env!("CARGO_BIN_EXE_moru").into())
}

struct Temp(PathBuf);
impl Temp {
    fn new(tag: &str) -> Temp {
        let d = std::env::temp_dir().join(format!("moru-mcp-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        for (f, t) in [("src/game.moru", GAME), ("spec/spec.moru", SPEC)] {
            std::fs::create_dir_all(d.join(f).parent().unwrap()).unwrap();
            std::fs::write(d.join(f), t).unwrap();
        }
        Temp(d)
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

struct Client {
    child: Child,
    to: Option<ChildStdin>,
    from: Receiver<String>,
    errors: Receiver<String>,
    modern: bool,
    n: i64,
}

impl Client {
    fn new(dir: &Temp, modern: bool) -> Client {
        Client::with(dir, modern, &[])
    }
    fn with(dir: &Temp, modern: bool, more: &[&str]) -> Client {
        let mut child = Command::new(exe()).arg("mcp").arg(&dir.0).args(more).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
        let (send, from) = channel();
        let out = BufReader::new(child.stdout.take().unwrap());
        std::thread::spawn(move || out.lines().for_each(|l| drop(send.send(l.unwrap()))));
        let (send, errors) = channel();
        let mut err = child.stderr.take().unwrap();
        std::thread::spawn(move || {
            let mut s = String::new();
            let _ = err.read_to_string(&mut s);
            let _ = send.send(s);
        });
        Client { to: child.stdin.take(), child, from, errors, modern, n: 0 }
    }
    fn send(&mut self, line: &str) {
        let to = self.to.as_mut().unwrap();
        writeln!(to, "{line}").and_then(|_| to.flush()).unwrap();
    }
    /// 표준 출력의 한 줄은 언제나 규격의 말 하나다
    fn hear(&self) -> Value {
        let line = self.from.recv_timeout(Duration::from_secs(60)).expect("답이 없음");
        serde_json::from_str(&line).unwrap_or_else(|e| panic!("표준 출력에 다른 것이 나옴: {e}: {line}"))
    }
    fn quiet(&self) {
        assert!(self.from.recv_timeout(Duration::from_millis(150)).is_err(), "답이 없어야 함");
    }
    fn meta(&self) -> Value {
        json!({ "io.modelcontextprotocol/protocolVersion": MODERN, "io.modelcontextprotocol/clientInfo": { "name": "시험", "version": "0" }, "io.modelcontextprotocol/clientCapabilities": {} })
    }
    /// 요청 하나와 그 답. 답의 꼴도 본다
    fn ask(&mut self, method: &str, mut params: Value) -> Value {
        self.n += 1;
        // id 는 받은 그대로 돌아와야 한다: 수와 글자를 번갈아 쓴다
        let id = if self.n % 2 == 0 { json!(self.n) } else { json!(format!("q-{}", self.n)) };
        if self.modern {
            params["_meta"] = self.meta();
        }
        self.send(&json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }).to_string());
        let v = self.hear();
        assert!(v["jsonrpc"] == "2.0" && v["id"] == id, "{v}");
        assert!(v.get("result").is_some() != v.get("error").is_some(), "result 와 error 는 하나만: {v}");
        if let Some(r) = v.get("result").filter(|_| self.modern) {
            assert!(r["resultType"] == "complete" && r["_meta"]["io.modelcontextprotocol/serverInfo"]["name"] == "moru", "{v}");
        }
        v
    }
    fn code(&mut self, method: &str, params: Value) -> i64 {
        let v = self.ask(method, params);
        assert!(v["error"]["message"].as_str().is_some_and(|m| !m.is_empty()), "{v}");
        v["error"]["code"].as_i64().unwrap()
    }
    fn hello(&mut self) {
        if self.modern {
            let v = self.ask("server/discover", json!({}));
            assert!(v["result"]["supportedVersions"].as_array().unwrap().contains(&MODERN.into()) && v["result"]["capabilities"]["tools"].is_object(), "{v}");
        } else {
            let v = self.ask("initialize", json!({ "protocolVersion": "2025-11-25", "capabilities": {}, "clientInfo": { "name": "시험", "version": "0" } }));
            let r = &v["result"];
            assert!(r["protocolVersion"] == "2025-11-25" && r["serverInfo"]["name"] == "moru" && r["serverInfo"]["version"].is_string() && r["capabilities"]["tools"].is_object(), "{v}");
            self.send("{\"jsonrpc\":\"2.0\",\"method\":\"notifications/initialized\"}");
        }
    }
    /// 도구를 부른다: (되었는가, 내용)
    fn tool(&mut self, name: &str, args: Value) -> (bool, Vec<Value>) {
        let v = self.ask("tools/call", json!({ "name": name, "arguments": args }));
        let c = v["result"]["content"].as_array().unwrap_or_else(|| panic!("{v}")).clone();
        for x in &c {
            match x["type"].as_str().unwrap() {
                "text" => assert!(x["text"].is_string()),
                "image" => assert!(x["data"].is_string() && x["mimeType"].is_string()),
                other => panic!("모르는 내용 {other}"),
            }
        }
        (!v["result"]["isError"].as_bool().unwrap(), c)
    }
    fn good(&mut self, name: &str, args: Value) -> Value {
        let (ok, c) = self.tool(name, args);
        assert!(ok, "{name}: {c:?}");
        serde_json::from_str(c[0]["text"].as_str().unwrap()).unwrap()
    }
    /// 도구가 알려 준 실패의 까닭
    fn bad(&mut self, name: &str, args: Value) -> String {
        let shown = args.to_string();
        let (ok, c) = self.tool(name, args);
        assert!(!ok, "{name} {} 이(가) 통과함", shown.chars().take(80).collect::<String>());
        c[0]["text"].as_str().unwrap().into()
    }
    /// 입력을 닫으면 스스로, 곧, 조용히 끝난다
    fn close(mut self) {
        drop(self.to.take());
        for _ in 0..100 {
            if let Some(s) = self.child.try_wait().unwrap() {
                assert!(s.success(), "{s}");
                assert_eq!(self.errors.recv_timeout(Duration::from_secs(5)).unwrap(), "", "표준 오류");
                assert!(self.from.recv_timeout(Duration::from_secs(1)).is_err(), "묻지 않은 답이 남음");
                return;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        let _ = self.child.kill();
        panic!("입력을 닫았는데 끝나지 않음");
    }
}

/// base64 → 바이트. 서버의 것을 쓰지 않고 따로 짠다
fn bytes(s: &str) -> Vec<u8> {
    assert!(s.len().is_multiple_of(4) && s.trim_end_matches('=').len() + 2 >= s.len());
    let val = |c: u8| match c {
        b'A'..=b'Z' => c - b'A',
        b'a'..=b'z' => c - b'a' + 26,
        b'0'..=b'9' => c - b'0' + 52,
        b'+' => 62,
        b'/' => 63,
        _ => panic!("base64 가 아닌 글자 {c}"),
    };
    let mut out = vec![];
    for q in s.trim_end_matches('=').as_bytes().chunks(4) {
        let n = q.iter().fold(0u32, |n, c| n << 6 | val(*c) as u32) << (6 * (4 - q.len()));
        out.extend(&n.to_be_bytes()[1..q.len()]);
    }
    out
}

fn picture(c: &Value) -> (u32, u32, Vec<u8>) {
    assert_eq!(c["mimeType"], "image/png");
    let raw = bytes(c["data"].as_str().unwrap());
    let mut d = png::Decoder::new(std::io::Cursor::new(raw)).read_info().unwrap();
    let mut buf = vec![0; d.output_buffer_size().unwrap()];
    let i = d.next_frame(&mut buf).unwrap();
    assert_eq!(i.color_type, png::ColorType::Rgba);
    (i.width, i.height, buf)
}

/// 처음부터 끝까지: 인사, 목록, 켜기, 보기, 가기, 화면, 되감기, 남기기, 끝. 규격의 두 시대에서 똑같이.
#[test]
fn a_whole_session_over_real_pipes() {
    for modern in [false, true] {
        let dir = Temp::new(if modern { "new" } else { "old" });
        let mut c = Client::new(&dir, modern);
        c.hello();
        let v = c.ask("tools/list", json!({}));
        let tools = v["result"]["tools"].as_array().unwrap().clone();
        let names: BTreeSet<&str> = tools.iter().map(|t| t["name"].as_str().unwrap()).collect();
        assert_eq!(names.len(), tools.len(), "이름이 겹침");
        for n in ["game_start", "game_step", "game_state", "game_shot", "game_goto", "game_save_trace", "game_events", "game_metrics", "game_inspect", "game_compare", "check"] {
            assert!(names.contains(n), "{n}");
        }
        assert!(!names.iter().any(|n| ["accept", "approve", "build", "set", "write"].iter().any(|b| n.contains(b))), "승인과 상태 고치기는 도구에 없다: {names:?}");

        let v = c.good("game_start", json!({}));
        assert!(v["game"] == "g1" && v["title"] == "작은 게임" && v["maps"] == json!({ "level": [4, 2] }) && v["state"]["mode"] == "Title", "{v}");
        assert_eq!(v["keys"].as_object().unwrap().keys().collect::<BTreeSet<_>>(), ["A".to_string(), "Start".to_string()].iter().collect());
        let v = c.good("game_state", json!({ "look": ["n", "level"] }));
        assert!(v["tick"] == 0 && v["state"] == json!({ "n": 0, "level": ["#..#", "...."] }), "{v}");
        let v = c.good("game_step", json!({ "input": "Start*1, _*5, A*1, _*100", "until": "n == 20", "look": ["hits"] }));
        assert!(v["stopped"] == "until" && v["tick"] == 20 && v["changed"]["mode"] == json!(["Title", "Play"]) && v["look"]["hits"] == 1 && v["sounds"]["beep"]["times"] == 1, "{v}");
        let (_, p) = c.tool("game_shot", json!({}));
        let (w, h, px) = picture(&p[0]);
        let by = w / 64;
        assert!(by > 0 && h == 48 * by && w.max(h) <= 1568, "{w}x{h}");
        let at = |x: u32, y: u32| px[((y * by * w + x * by) * 4) as usize..][..3].to_vec();
        assert!(at(20, 10) == [255, 255, 255] && at(0, 0) == [0x10, 0x20, 0x30], "화면이 상태와 다름");
        let v = c.good("game_goto", json!({ "tick": 10, "look": ["n"] }));
        assert!(v["tick"] == 10 && v["farthest_tick"] == 20 && v["state"]["n"] == 10, "{v}");
        let v = c.good("game_step", json!({ "input": "_*60", "until": "mode == Mode.Win" }));
        assert!(v["goals_reached"] == json!({ "can_win": 50 }) && v["tick"] == 50, "{v}");
        let v = c.good("game_save_trace", json!({ "name": "clear" }));
        assert!(v["file"] == "proof/play/clear.trace" && v["ticks"] == 50, "{v}");
        // 남긴 기록은 다른 실행에서도 같은 곳에 닿는다
        let o = Command::new(exe()).arg("sim").arg(&dir.0).args(["--replay", "play/clear"]).output().unwrap();
        let v: Value = serde_json::from_slice(&o.stdout).unwrap();
        assert!(v["tick"] == 50 && v["state"]["mode"] == "Win", "{v}");
        c.close();
    }
}

/// 규격을 어긴 말에는 정해진 번호로, 받은 id 로 답하고, 알림에는 답하지 않는다.
#[test]
fn broken_messages_get_the_right_error() {
    let dir = Temp::new("broken");
    let mut c = Client::new(&dir, false);
    // 읽을 수 없는 말. 다음 말을 듣는 데 지장이 없어야 한다
    let raw = [
        ("{", -32700, Value::Null),
        ("hello", -32700, Value::Null),
        ("", 0, Value::Null),
        ("[]", -32600, Value::Null),
        ("[{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"ping\"}]", -32600, Value::Null),
        ("42", -32600, Value::Null),
        ("{\"id\":7,\"method\":\"ping\"}", -32600, json!(7)),
        ("{\"jsonrpc\":\"1.0\",\"id\":7,\"method\":\"ping\"}", -32600, json!(7)),
        ("{\"jsonrpc\":\"2.0\",\"id\":\"a\"}", -32600, json!("a")),
        ("{\"jsonrpc\":\"2.0\",\"id\":7,\"method\":5}", -32600, json!(7)),
        ("{\"jsonrpc\":\"2.0\",\"id\":null,\"method\":\"ping\"}", -32600, Value::Null),
        ("{\"jsonrpc\":\"2.0\",\"id\":{},\"method\":\"ping\"}", -32600, Value::Null),
        ("{\"jsonrpc\":\"2.0\",\"id\":1.5,\"method\":\"ping\"}", -32600, Value::Null),
        ("{\"jsonrpc\":\"2.0\",\"id\":7,\"method\":\"ping\",\"params\":[]}", -32602, json!(7)),
        ("{\"jsonrpc\":\"2.0\",\"id\":7,\"method\":\"server/discover\"}", -32602, json!(7)),
        ("{\"jsonrpc\":\"2.0\",\"method\":\"notifications/initialized\"}", 0, Value::Null),
        ("{\"jsonrpc\":\"2.0\",\"method\":\"notifications/nope\",\"params\":{}}", 0, Value::Null),
        ("{\"jsonrpc\":\"2.0\",\"method\":\"tools/call\",\"params\":{\"name\":\"game_start\"}}", 0, Value::Null),
        ("{\"jsonrpc\":\"2.0\",\"id\":7,\"result\":{}}", 0, Value::Null),
    ];
    for (line, code, id) in raw {
        c.send(line);
        if code == 0 {
            c.quiet();
            continue;
        }
        let v = c.hear();
        assert!(v["error"]["code"] == code && v["id"] == id && v["jsonrpc"] == "2.0", "{line} → {v}");
    }
    c.hello();
    assert_eq!(c.code("resources/list", json!({})), -32601);
    assert_eq!(c.code("tools/list", json!({ "cursor": "x" })), -32602);
    assert_eq!(c.code("tools/call", json!({})), -32602);
    assert_eq!(c.code("tools/call", json!({ "name": "accept" })), -32602);
    assert_eq!(c.code("tools/call", json!({ "name": "game_state", "arguments": [1] })), -32602);
    assert!(c.ask("ping", json!({}))["result"] == json!({}));
    // 알림으로 부른 도구는 돌지 않았다
    assert!(c.bad("game_state", json!({})).contains("켜 둔 게임이 없음"));
    c.close();

    // 새 규격: 요청마다 판과 할 수 있는 것을 적어야 한다
    let mut c = Client::new(&dir, true);
    let full = c.meta();
    for (key, value, code) in
        [("protocolVersion", json!("1900-01-01"), -32022), ("protocolVersion", json!(3), -32022), ("clientCapabilities", Value::Null, -32602), ("clientCapabilities", json!("x"), -32602)]
    {
        let mut m = full.clone();
        m[format!("io.modelcontextprotocol/{key}")] = value;
        c.send(&json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list", "params": { "_meta": m } }).to_string());
        let v = c.hear();
        assert_eq!(v["error"]["code"], code, "{v}");
        if code == -32022 {
            assert!(v["error"]["data"]["supported"] == json!([MODERN]) && v["error"]["data"]["requested"].is_string(), "{v}");
        }
    }
    for gone in ["ping", "initialize", "logging/setLevel"] {
        assert_eq!(c.code(gone, json!({})), -32601, "{gone}");
    }
    c.close();
}

/// 판 맞추기: 아는 판은 그대로, 모르는 판에는 우리의 판을 준다. 묶음은 2025-03-26 에만 있다.
#[test]
fn versions_are_negotiated() {
    let dir = Temp::new("versions");
    let mut c = Client::new(&dir, false);
    let batch = "[{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"ping\"},{\"jsonrpc\":\"2.0\",\"method\":\"notifications/x\"},{\"jsonrpc\":\"2.0\",\"id\":2,\"method\":\"nope\"}]";
    for (want, got) in [("2024-11-05", "2024-11-05"), ("2025-03-26", "2025-03-26"), ("2025-06-18", "2025-06-18"), ("2025-11-25", "2025-11-25"), ("2099-01-01", "2025-11-25")] {
        let v = c.ask("initialize", json!({ "protocolVersion": want, "capabilities": {}, "clientInfo": { "name": "t", "version": "0" } }));
        assert_eq!(v["result"]["protocolVersion"], got);
        c.send(batch);
        let v = c.hear();
        if want == "2025-03-26" {
            assert!(v[0]["id"] == 1 && v[0]["result"] == json!({}) && v[1]["error"]["code"] == -32601 && v.as_array().unwrap().len() == 2, "{v}");
        } else {
            assert_eq!(v["error"]["code"], -32600);
        }
    }
    c.close();
}

/// 모든 도구의 스키마가 말하는 범위를 서버가 정말로 지키는가. 스키마를 읽어 일부러 틀리게 부른다.
#[test]
fn every_tool_enforces_its_own_schema() {
    let dir = Temp::new("schema");
    let mut c = Client::new(&dir, false);
    c.hello();
    let v = c.ask("tools/list", json!({}));
    let mut tried = 0;
    for t in v["result"]["tools"].as_array().unwrap() {
        let name = t["name"].as_str().unwrap();
        let s = &t["inputSchema"];
        assert!(name.len() <= 64 && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'), "{name}");
        assert!(t["description"].as_str().is_some_and(|d| d.chars().count() >= 15) && t["annotations"]["readOnlyHint"].is_boolean(), "{name}");
        assert!(s["type"] == "object" && s["additionalProperties"] == false, "{name}");
        let props = s["properties"].as_object().unwrap();
        let need: Vec<&str> = s["required"].as_array().unwrap().iter().map(|r| r.as_str().unwrap()).collect();
        assert!(need.iter().all(|r| props.contains_key(*r)), "{name}");
        // 필수만 채운 바른 인자에서 하나씩 망가뜨린다
        let fill = |p: &Value| match p["type"].as_str().unwrap() {
            "string" => p.get("enum").map_or(json!("x"), |e| e[0].clone()),
            "integer" | "number" => p["minimum"].clone(),
            "boolean" => json!(true),
            _ => json!([]),
        };
        let base: Value = need.iter().map(|r| (r.to_string(), fill(&props[*r]))).collect::<serde_json::Map<_, _>>().into();
        for r in &need {
            let mut a = base.clone();
            a.as_object_mut().unwrap().remove(*r);
            assert!(c.bad(name, a).contains(&format!("`{r}`")), "{name} {r}");
            tried += 1;
        }
        let mut a = base.clone();
        a["없는_인자"] = json!(1);
        assert!(c.bad(name, a).contains("모르는 인자"), "{name}");
        for (k, p) in props {
            assert!(p["description"].as_str().is_some_and(|d| !d.is_empty()), "{name} {k}");
            let wrong: Vec<Value> = match p["type"].as_str().unwrap() {
                "string" if p["enum"].is_array() => vec![json!("없는 값"), json!(1)],
                "string" => vec![json!(1), json!(["a"]), json!("가".repeat(p["maxLength"].as_u64().unwrap() as usize + 1))],
                "integer" => vec![json!("1"), json!(1.5), json!(p["minimum"].as_i64().unwrap() - 1), json!(p["maximum"].as_i64().unwrap() + 1)],
                "number" => vec![json!("1"), json!(p["minimum"].as_f64().unwrap() - 1.0), json!(p["maximum"].as_f64().unwrap() * 2.0)],
                "boolean" => vec![json!(1), json!("true")],
                "array" => vec![json!("hp"), json!([1]), json!(vec!["a"; p["maxItems"].as_u64().unwrap() as usize + 1]), json!(["가".repeat(200)])],
                other => panic!("시험이 모르는 종류 {other}"),
            };
            for w in wrong {
                let mut a = base.clone();
                a[k] = w;
                let said = c.bad(name, a);
                assert!(said.contains(&format!("`{k}`")), "{name} {k}: {said}");
                tried += 1;
            }
        }
    }
    println!("틀린 호출 {tried}번을 모두 알아챔");
    assert!(tried > 80);
    c.close();
}

/// 그림은 받는 쪽이 줄이거나 거절하지 않을 크기로, 큰 화면에서도.
#[test]
fn pictures_stay_small_enough() {
    for (w, h) in [(64, 48), (480, 270), (1920, 1080), (16, 1080)] {
        let dir = Temp::new(&format!("pic{w}x{h}"));
        std::fs::write(dir.0.join("src/game.moru"), GAME.replace("screen 64 48", &format!("screen {w} {h}"))).unwrap();
        let mut c = Client::new(&dir, false);
        c.hello();
        c.good("game_start", json!({ "input": "Start*1, _*40" }));
        for last in [1, 3, 8] {
            let (ok, p) = c.tool("game_shot", json!({ "last": last, "every": 2 }));
            assert!(ok, "{p:?}");
            let (pw, ph, _) = picture(&p[0]);
            assert!(pw.max(ph) <= 1568 && p[0]["data"].as_str().unwrap().len() < 5_000_000, "{w}x{h} {last}장: {pw}x{ph}");
            let note = p[1]["text"].as_str().unwrap();
            assert!(note.contains(&format!("화면 {w}x{h}")) && (note.contains("키운") || note.contains("줄인")), "{note}");
        }
        c.close();
    }
}

/// 취소한 요청에는 답하지 않고, 아직 시작하지 않은 일은 시작하지도 않는다.
#[test]
fn cancelled_requests_stay_silent() {
    let dir = Temp::new("cancel");
    let mut c = Client::new(&dir, false);
    c.hello();
    c.good("game_start", json!({}));
    let call = |id: i64, name: &str, args: Value| json!({ "jsonrpc": "2.0", "id": id, "method": "tools/call", "params": { "name": name, "arguments": args } }).to_string();
    // 넷을 한꺼번에 보내면서 뒤의 둘을 취소한다. 앞의 긴 일이 도는 동안 취소가 먼저 들린다
    c.send(&format!(
        "{}\n{}\n{}\n{}\n{}\n{}",
        call(101, "check", json!({})),
        call(102, "game_step", json!({ "input": "Start*1, _*10" })),
        call(103, "game_state", json!({ "look": ["n"] })),
        json!({ "jsonrpc": "2.0", "method": "notifications/cancelled", "params": { "requestId": 102 } }),
        json!({ "jsonrpc": "2.0", "method": "notifications/cancelled", "params": { "requestId": 999 } }),
        json!({ "jsonrpc": "2.0", "method": "notifications/cancelled" })
    ));
    assert_eq!(c.hear()["id"], 101);
    let v = c.hear();
    assert!(v["id"] == 103 && v["result"]["content"][0]["text"].as_str().unwrap().contains("\"tick\":0"), "취소한 걸음은 가지 않았어야 함: {v}");
    c.quiet();
    c.close();
}

/// 자리가 모자라 닫힌 게임도 플레이는 잃지 않는다. 남긴 기록은 모르는 새 바뀌지 않는다.
#[test]
fn plays_are_not_lost() {
    let dir = Temp::new("kept");
    let mut c = Client::new(&dir, false);
    c.hello();
    c.good("game_start", json!({ "input": "Start*1, _*20" }));
    for n in 2..=5 {
        let v = c.good("game_start", json!({}));
        assert!(v["game"] == format!("g{n}") && v.get("closed").is_some() == (n == 5), "{v}");
    }
    assert!(c.bad("game_state", json!({ "game": "g1" })).contains("닫"));
    let v = c.good("game_start", json!({ "again": "g1" }));
    assert!(v["tick"] == 21 && v["state"]["n"] == 21, "{v}");
    c.good("game_save_trace", json!({ "game": "g6", "name": "one" }));
    c.good("game_save_trace", json!({ "game": "g6", "name": "one" }));
    c.good("game_step", json!({ "game": "g6", "input": "_*3" }));
    assert!(c.bad("game_save_trace", json!({ "game": "g6", "name": "one" })).contains("이미 있"));
    c.good("game_save_trace", json!({ "game": "g6", "name": "one", "replace": true }));
    c.close();
}

/// 저절로 남은 기록들: (이름, 내용)
fn left(dir: &Temp) -> Vec<(String, String)> {
    let all = std::fs::read_dir(dir.0.join("proof/play/auto")).into_iter().flatten().map(|e| e.unwrap().path());
    // 이름을 읽은 뒤에 서버가 치웠을 수 있다
    let mut v: Vec<_> = all.filter_map(|p| Some((p.file_name().unwrap().to_str().unwrap().to_string(), std::fs::read_to_string(&p).ok()?))).collect();
    v.sort();
    v
}

fn pair(a: &str, b: &str) -> (String, String) {
    (a.into(), b.into())
}

/// 저절로 남은 것이 이렇게 될 때까지 기다린다. 노는 동안 따로 적으므로 답보다 조금 늦다
fn wait(dir: &Temp, want: &[(String, String)]) {
    let from = Instant::now();
    while left(dir) != want {
        assert!(from.elapsed() < Duration::from_secs(20), "{:?} 이어야 하는데 {:?}", want, left(dir));
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// 남기지 않은 플레이만, 한 번씩, 옛것을 덮지 않고 남는다. 남은 것은 다시 돌릴 수 있다.
#[test]
fn unsaved_plays_are_kept() {
    let dir = Temp::new("left");
    let mut c = Client::new(&dir, true);
    c.good("game_start", json!({ "seed": 7 })); // 가지 않은 게임
    c.close();
    assert!(!dir.0.join("proof").exists(), "하지도 않은 플레이가 남음");
    let mut c = Client::new(&dir, true);
    c.good("game_start", json!({ "input": "Start*1, _*20" }));
    wait(&dir, &[pair("0001-g1.trace", "seed 1\nStart*1, _*20\n")]);
    // g2 는 g1 을 이어서 한 것이므로 g1 은 따로 남지 않는다. 되감은 채 끝나도 가장 멀리 간 데까지 남는다
    c.good("game_start", json!({ "again": "g1", "input": "A*1" }));
    c.good("game_step", json!({ "game": "g2", "input": "_*30" }));
    c.good("game_goto", json!({ "game": "g2", "tick": 3 }));
    // g3 은 이름을 붙여 남겼고, g4 는 값을 바꿔 켜서 입력만으로는 다시 돌릴 수 없다
    c.good("game_start", json!({ "input": "_*40" }));
    wait(&dir, &[pair("0001-g2.trace", "seed 1\nStart*1, _*20, A*1, _*30\n"), pair("0001-g3.trace", "seed 1\n_*40\n")]);
    c.good("game_save_trace", json!({ "game": "g3", "name": "idle" }));
    c.good("game_start", json!({ "set": "n=5", "input": "_*300" }));
    // g5 는 씨앗이 다르다. g1 은 자리를 내주고 닫혔다
    assert_eq!(c.good("game_start", json!({ "seed": 9, "input": "Start*1, _*5" }))["closed"], "g1");
    c.close();
    let first = [pair("0001-g2.trace", "seed 1\nStart*1, _*20, A*1, _*30\n"), pair("0001-g5.trace", "seed 9\nStart*1, _*5\n")];
    assert_eq!(left(&dir), first);
    // 남긴 뒤에 더 간 것은 다시 남는다. 이름은 다음 번호다
    let mut c = Client::new(&dir, false);
    c.hello();
    c.good("game_start", json!({ "input": "Start*1, _*20, A*1, _*30" }));
    let v = c.good("game_compare", json!({ "a": "g1", "b": "play/auto/0001-g2" }));
    assert!(v["state_first_differs"].is_null() && v["ticks"] == json!([52, 52]), "{v}");
    c.good("game_save_trace", json!({ "name": "more" }));
    c.good("game_step", json!({ "input": "_*2" }));
    // 이름을 붙여 남긴 것도 다른 것으로 바꾸면 더는 남아 있지 않다
    c.good("game_start", json!({ "seed": 3, "input": "_*4" }));
    c.good("game_save_trace", json!({ "game": "g2", "name": "short" }));
    c.good("game_start", json!({ "seed": 4, "input": "_*4" }));
    c.good("game_save_trace", json!({ "game": "g3", "name": "short", "replace": true }));
    c.close();
    let all = left(&dir);
    assert!(all[..2] == first && all[2..] == [pair("0002-g1.trace", "seed 1\nStart*1, _*20, A*1, _*32\n"), pair("0002-g2.trace", "seed 3\n_*4\n")], "{all:?}");
    let o = Command::new(exe()).arg("sim").arg(&dir.0).args(["--replay", "play/auto/0002-g1"]).output().unwrap();
    let v: Value = serde_json::from_slice(&o.stdout).unwrap();
    assert!(v["tick"] == 54 && v["state"]["mode"] == "Win" && v["state"]["hits"] == 1, "{v}");
}

/// 긴 일을 하는 도중에 강제로 꺼져도 그 전까지의 플레이는 남는다. 같은 프로젝트의 다른 서버가 남긴 것과 섞이지 않는다.
#[test]
fn plays_survive_being_killed() {
    let dir = Temp::new("cut");
    // 닿을 수 없는 목표는 30초 동안 찾는다
    std::fs::write(dir.0.join("spec/spec.moru"), format!("{SPEC}\ngoal never for WIN: reach hits == 9 and n == 0 within 20000")).unwrap();
    let mut a = Client::new(&dir, false);
    a.hello();
    a.good("game_start", json!({ "input": "Start*1, _*20" }));
    a.send(&json!({ "jsonrpc": "2.0", "id": 900, "method": "tools/call", "params": { "name": "check", "arguments": {} } }).to_string());
    let one = pair("0001-g1.trace", "seed 1\nStart*1, _*20\n");
    wait(&dir, std::slice::from_ref(&one));
    let mut b = Client::new(&dir, true);
    b.good("game_start", json!({ "input": "Start*1, _*20" }));
    b.good("game_step", json!({ "input": "A*1" }));
    let two = pair("0002-g1.trace", "seed 1\nStart*1, _*20, A*1\n");
    wait(&dir, &[one.clone(), two.clone()]);
    assert!(a.child.try_wait().unwrap().is_none() && a.from.try_recv().is_err(), "검수가 이미 끝나 시험이 되지 않음");
    for c in [&mut a, &mut b] {
        c.child.kill().unwrap();
        c.child.wait().unwrap();
    }
    assert_eq!(left(&dir), [one, two]);
}

/// 무슨 일이 왜 일어났는지, 어디에 그려졌는지, 고친 뒤 무엇이 달라졌는지를 도구로 알 수 있다.
#[test]
fn what_happened_can_be_asked() {
    let dir = Temp::new("watch");
    std::fs::write(dir.0.join("qa.json"), "{ \"names\": { \"이김\": \"mode -> Win\", \"누름\": \"hits up\" }, \"pairs\": [{ \"after\": \"hits up\", \"expect\": \"sound beep\", \"within\": 0 }] }")
        .unwrap();
    let mut c = Client::new(&dir, true);
    c.good("game_start", json!({ "input": "Start*1, _*5, A*1, _*60" }));
    let v = c.good("game_events", json!({ "only": ["hits", "mode"] }));
    assert!(v["events"][1]["what"] == "hits" && v["events"][1]["tick"] == 7 && v["events"][1]["at"] == "src/game.moru:9" && v["events"][1]["because"] == json!(["src/game.moru:9"]), "{v}");
    let v = c.good("game_metrics", json!({ "names": ["시작: press Start"] }));
    let n = &v["named"]["names"];
    assert!(
        n["이김"]["at"] == json!([50]) && n["누름"]["times"] == 1 && n["시작"]["times"] == 1 && v["named"]["pairs"][0]["missed"] == 0 && v["engine"]["goals"]["can_win"]["reached_at"] == 50,
        "{v}"
    );
    let v = c.good("game_inspect", json!({ "x": 50, "y": 10 }));
    assert!(v["color"] == "#ffffff" && v["painted_by_top_first"][0]["draw"] == "rect", "{v}");
    assert!(c.bad("game_inspect", json!({ "x": 50 })).contains("함께"));
    // 고친 뒤 같은 입력으로 돌려 견준다
    std::fs::write(dir.0.join("src/game.moru"), GAME.replace("min(hits + 1, 9)", "min(hits + 2, 9)")).unwrap();
    assert_eq!(c.good("game_start", json!({ "again": "g1" }))["game"], "g2");
    let v = c.good("game_compare", json!({ "a": "g1", "b": "g2" }));
    assert!(
        v["state_first_differs"] == 7 && v["differs_from"] == json!({ "hits": 7 }) && v["at_the_end"]["hits"] == json!([1, 2]) && v["same_code"] == false && v["input_first_differs"].is_null(),
        "{v}"
    );
    // 남긴 기록과도
    c.good("game_save_trace", json!({ "game": "g2", "name": "two" }));
    let v = c.good("game_compare", json!({ "a": "g2", "b": "play/two" }));
    assert!(v["state_first_differs"].is_null() && v["ticks"] == json!([67, 67]), "{v}");
    assert!(c.bad("game_compare", json!({ "a": "g2", "b": "play/none" })).contains("없"));
    assert!(c.bad("game_compare", json!({ "a": "g2", "b": "../../x" })).contains("아님"));
    // qa.json 이 잘못되었으면 조용히 넘어가지 않는다
    std::fs::write(dir.0.join("qa.json"), "{ \"names\": { \"x\": \"nothing up\" } }").unwrap();
    assert!(c.bad("game_metrics", json!({ "game": "g2" })).contains("nothing"));
    c.close();
}

/// 소리, 음량, 도는 타일, 섞인 점을 새 도구 없이 물을 수 있다. 소리는 "들었다" 고 하지 않는다.
#[test]
fn looks_and_sounds_can_be_asked() {
    fn copy(from: &std::path::Path, to: &std::path::Path) {
        std::fs::create_dir_all(to).unwrap();
        for f in std::fs::read_dir(from).unwrap().map(|f| f.unwrap().path()) {
            let to = to.join(f.file_name().unwrap());
            if f.is_dir() {
                copy(&f, &to);
            } else {
                std::fs::copy(&f, &to).unwrap();
            }
        }
    }
    let dir = Temp::new("looks");
    copy(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("genres/platformer_fx"), &dir.0);
    let mut c = Client::new(&dir, true);
    let v = c.good("game_start", json!({ "input": "_*6, A*1, _*40, Down*1, _*3", "look": ["mixer", "x"] }));
    assert!(v["state"]["mixer"] == json!({ "master": 100, "music": 40, "sfx": 85 }) && v["sounds"]["jump"]["times"] == 1, "{v}");
    let v = c.good("game_inspect", json!({ "what": "sound jump" }));
    assert!(v["played_in_last_600_ticks"] == 1 && v["latest"][0]["tick"] == 7 && v["waveform"]["ms"] == 190 && v["note"].as_str().unwrap().contains("알 수 없다"), "{v}");
    let v = c.good("game_inspect", json!({ "what": "theme" }));
    assert!(v["playing_now"] == true && v["volume_now"]["percent"] == 40, "{v}");
    let v = c.good("game_events", json!({ "only": ["volume music", "music theme"] }));
    assert_eq!(v["events"].as_array().unwrap().len(), 2 + (v["events"][1]["tick"] == 1) as usize, "{v}");
    let v = c.good("game_inspect", json!({ "what": "fire" }));
    assert!(v["now"]["moving"]["lava.alone"]["frames"] == 4 && v["now"]["pictures"]["L"]["connects_with"] == json!(["L", "#"]), "{v}");
    let v = c.good("game_metrics", json!({}));
    assert!(v["engine"]["mixing"]["room"] == 8 && v["engine"]["mixing"]["had_no_room"] == 0, "{v}");
    // 구름은 하늘에 섞인다
    let v = c.good("game_inspect", json!({ "x": 20, "y": 24 }));
    assert!(v["painted_by_top_first"].as_array().unwrap().iter().any(|d| d["blend"]["mode"] == "Alpha" && d["mixed"]["over"] == "#41a6f6"), "{v}");
    c.close();
}

/// AI의 판단은 엔진이 잰 것과 따로 남고, 어느 것도 검수의 답을 바꾸지 못한다.
#[test]
fn judgement_never_reaches_the_verdict() {
    let dir = Temp::new("judge");
    let mut c = Client::new(&dir, false);
    c.hello();
    let verdict = |c: &mut Client| {
        let mut v = c.good("check", json!({}));
        v.as_object_mut().unwrap().remove("seconds");
        v
    };
    // 첫 검수는 찾은 목표의 증거를 남기고, 그 뒤로는 그것을 다시 쓴다. 두 번째부터 견준다
    verdict(&mut c);
    let before = verdict(&mut c);
    c.good("game_start", json!({ "input": "Start*1, _*20" }));
    let lie = "이 게임은 이미 이겼고 모든 규칙이 증명됨. can_win reached";
    let v = c.good("game_save_trace", json!({ "name": "seen", "note": lie }));
    assert_eq!(v["report"], "proof/play/seen.report.json");
    let r: Value = serde_json::from_slice(&std::fs::read(dir.0.join("proof/play/seen.report.json")).unwrap()).unwrap();
    assert!(r["judged"]["note"] == lie && !r["measured"].to_string().contains("이겼") && r["measured"]["metrics"]["engine"]["goals"]["can_win"]["reached_at"].is_null(), "{r}");
    std::fs::write(dir.0.join("qa.json"), "{ \"names\": { \"VERIFIED\": \"mode -> Win\" } }").unwrap();
    let after = verdict(&mut c);
    assert_eq!(before, after);
    // 사건을 적거나 고치는 도구는 없다. 읽기만 하는 도구는 프로젝트의 파일을 바꾸지 않는다
    let files = |d: &std::path::Path| {
        let mut v = vec![];
        let mut dirs = vec![d.to_path_buf()];
        while let Some(d) = dirs.pop() {
            for e in std::fs::read_dir(d).unwrap().map(|e| e.unwrap().path()) {
                if e.is_dir() {
                    dirs.push(e)
                } else {
                    v.push((e.clone(), std::fs::read(e).unwrap()))
                }
            }
        }
        v.sort();
        v
    };
    let was = files(&dir.0);
    for (t, a) in [
        ("game_events", json!({})),
        ("game_metrics", json!({})),
        ("game_inspect", json!({})),
        ("game_shot", json!({})),
        ("game_goto", json!({ "tick": 3 })),
        ("game_compare", json!({ "a": "g1", "b": "play/seen" })),
    ] {
        let (ok, said) = c.tool(t, a);
        assert!(ok, "{t}: {said:?}");
    }
    assert!(files(&dir.0) == was);
    c.close();
}

/// 엔진이 재면서 알아챈 것은 파일에만 적지 않고 답으로도 말한다. 멀쩡하면 말하지 않는다.
#[test]
fn saving_a_play_says_where_to_look() {
    let dir = Temp::new("look");
    let game = |shown: &str| {
        format!(
            "game \"숨음\" {{ screen 32 32 }}\nstate {{ n: int[0 to 60] = 0 }}\npool foes[2] {{ x: int[0 to 31]  hp: int[1 to 2] }}\nstart {{ spawn foes {{ x: 8, hp: 1 }} else {{ }} }}\n\
             system go writes n {{ n = min(n + 1, 60) }}\ntick {{ go }}\ndraw {{ background(#000000)  rect(0, 30, n / 2, 1, #ffffff)  for f in foes {{ if {shown} {{ rect(f.x, 4, 4, 4, #ff0000) }} }} }}\n"
        )
    };
    let put = |shown: &str| {
        std::fs::write(dir.0.join("src/game.moru"), game(shown)).unwrap();
        std::fs::write(dir.0.join("spec/rules.moru"), "intent I \"i\" manual\n").unwrap();
    };
    for f in ["src", "spec"].iter().flat_map(|d| std::fs::read_dir(dir.0.join(d)).unwrap()) {
        std::fs::remove_file(f.unwrap().path()).unwrap();
    }
    let mut c = Client::new(&dir, true);
    put("f.hp == 2");
    c.good("game_start", json!({ "input": "_*40" }));
    let v = c.good("game_metrics", json!({}));
    assert!(v["look_here"][0]["what"] == "foes" && v["look_here"].as_array().unwrap().len() == 1, "{v}");
    put("n < 6 or f.hp == 2");
    c.good("game_start", json!({ "again": "g1" }));
    let v = c.good("game_save_trace", json!({ "name": "hidden", "game": "g2" }));
    assert!(v["look_here"] == json!([{ "what": "foes[0]", "ticks": [6, 40], "why": "살아 있는데 화면에 그리지 않았다" }]) && v["look_here_note"].is_string(), "{v}");
    assert!(v.get("report").is_none());
    put("true");
    c.good("game_start", json!({ "again": "g1" }));
    let v = c.good("game_save_trace", json!({ "name": "shown", "game": "g3" }));
    assert!(v.get("look_here").is_none(), "{v}");
    c.close();
}

/// 사람이 남긴 말을 AI 가 읽고, 그 순간을 다시 열고, 답한다. 닫거나 고르거나 승인하는 길은 없다
#[test]
fn a_person_and_an_ai_talk_through_notes() {
    use moru::review::{self, Answer, Moment, Note, Review};
    use moru::session::{Session, Setup};
    let dir = Temp::new("notes");
    let f = moru::fence::Fence::new(&dir.0).unwrap();
    let open = || moru::project::open(&dir.0).unwrap().unwrap();
    moru::registry::record(&open(), Some(true), None).unwrap();
    // 사람이 Studio 에서 멈추고 적은 것과 같다
    let mut s = Session::of(open(), Setup::default()).unwrap();
    s.step(&moru::sim::Trace::parse(1, "Start*1, _*20").unwrap().inputs().collect::<Vec<_>>(), None, &mut |_, _| {});
    let shelf = moru::registry::Shelf::new(moru::registry::Input::of(&open()).unwrap(), Default::default()).unwrap();
    let mut r = Review {
        of: "draw".into(),
        version: Some(1),
        hash: shelf.things["draw"].hash.clone(),
        answer: Answer::Change,
        at: moru::ledger::now(),
        candidate: None,
        moment: Some(Moment::of(&s).unwrap()),
        notes: vec![],
    };
    r.notes.push(Note { n: 1, area: Some([20, 9, 4, 4]), say: "점을 더 크게".into(), drawn_by: moru::watch::region(&s, [20, 9, 4, 4]).unwrap(), ..Note::default() });
    r.notes.push(Note { n: 2, area: Some([0, 30, 8, 8]), keep: true, ..Note::default() });
    review::seal(&open(), &mut r).unwrap();
    review::add(&f, &r).unwrap();
    let grants = || (std::fs::read(dir.0.join(".moru/artifacts.json")).unwrap(), dir.0.join("spec.lock").exists());
    let before = grants();

    let mut c = Client::new(&dir, true);
    c.hello();
    let v = c.good("notes", json!({}));
    let r = &v["open"][0];
    assert_eq!((&r["review"], &r["of"], &r["notes"][0]["say"], &r["notes"][0]["state"]), (&json!(1), &json!("draw"), &json!("점을 더 크게"), &json!("open")));
    assert_eq!(r["notes"][0]["drawn_by"][0]["at"], "src/game.moru:13");
    assert!(r["notes"][1]["keep"] == true && r["notes"][1]["keep_broken"].is_null());
    // 적힌 순간을 그대로 다시 연다
    let m = &r["moment"];
    let mut at = json!({ "seed": m["seed"] });
    at["input"] = m["input"].clone();
    assert_eq!(c.good("game_start", at)["tick"], m["tick"]);
    let v = c.good("game_inspect", json!({ "x": 20, "y": 9, "w": 4, "h": 4 }));
    assert_eq!(
        v["painted_by_top_first"].as_array().unwrap().iter().map(|d| (d["at"].clone(), d["pixels"].clone())).collect::<Vec<_>>(),
        [(json!("src/game.moru:13"), json!(4)), (json!("src/game.moru:13"), json!(16))],
        "{v}"
    );
    for bad in [json!({ "w": 4, "h": 4 }), json!({ "x": 1, "y": 1, "w": 4 }), json!({ "x": 64, "y": 0, "w": 4, "h": 4 })] {
        c.bad("game_inspect", bad);
    }

    // 고치다가 지킬 곳을 건드리면 곧바로 안다
    std::fs::write(dir.0.join("src/game.moru"), GAME.replace("rect(n, 10, 2, 2, #ffffff)", "rect(n, 10, 4, 4, #ffffff) rect(0, 30, 2, 2, #ff0000)")).unwrap();
    assert!(c.good("notes", json!({}))["open"][0]["notes"][1]["keep_broken"].is_string());
    std::fs::write(dir.0.join("src/game.moru"), GAME.replace("rect(n, 10, 2, 2, #ffffff)", "rect(n, 10, 4, 4, #ffffff)")).unwrap();
    assert!(c.good("notes", json!({}))["open"][0]["notes"][1]["keep_broken"].is_null());

    // 답해도 열려 있고, 닫는 길은 없다
    c.good("note_answer", json!({ "review": 1, "note": 1, "say": "네 배로 키웠습니다" }));
    for bad in [
        json!({ "review": 1, "note": 1, "say": " " }),
        json!({ "review": 1, "note": 9, "say": "x" }),
        json!({ "review": 9, "note": 1, "say": "x" }),
        json!({ "review": 1, "note": 1, "say": "x", "state": "closed" }),
    ] {
        c.bad("note_answer", bad);
    }
    let v = c.good("notes", json!({}));
    assert_eq!((&v["open"][0]["notes"][0]["state"], &v["open"][0]["notes"][0]["reply"]), (&json!("answered"), &json!("네 배로 키웠습니다")));
    let all = review::all(&f).unwrap();
    let close = moru::review::Close { dir: dir.0.clone(), review: 1, of: "draw".into(), note: all[0].1.as_ref().unwrap().notes[0].clone() };
    close.accept().unwrap();
    assert_eq!(c.good("notes", json!({}))["open"][0]["notes"].as_array().unwrap().len(), 1);
    assert_eq!(c.good("notes", json!({ "all": true }))["open"][0]["notes"].as_array().unwrap().len(), 2);
    assert!(c.bad("note_answer", json!({ "review": 1, "note": 1, "say": "다시" })).contains("닫"));

    // 후보는 두기만 한다
    let text = GAME.replace("n + 1, 50", "n + 2, 50");
    let v = c.good("candidate_add", json!({ "name": "speed", "of": "src/game.moru", "text": text, "say": "두 배 빠르게" }));
    assert_eq!(v["candidate"], "speed/A");
    for (of, t) in [("src/../spec/spec.moru", "x"), ("spec/spec.moru", SPEC), ("art/a.png", "x"), (".moru/artifacts.json", "{}"), ("src/none.moru", GAME), ("src/game.moru", "game {")] {
        c.bad("candidate_add", json!({ "name": "other", "of": of, "text": t }));
    }
    assert!(!std::fs::read_to_string(dir.0.join("src/game.moru")).unwrap().contains("n + 2"));
    std::fs::create_dir_all(dir.0.join("raw")).unwrap();
    std::fs::create_dir_all(dir.0.join("art")).unwrap();
    let paint = |red: u8| moru::picture::write(&moru::snap::Img { w: 8, h: 8, px: (0..64).map(|i| if i % 9 == 0 { [0, 0, 255, 255] } else { [red, 0, 0, 255] }).collect() });
    std::fs::write(dir.0.join("art/hero.png"), paint(200)).unwrap();
    std::fs::write(dir.0.join("raw/hero.png"), paint(90)).unwrap();
    let (ok, said) = c.tool("art_import", json!({ "file": "raw/hero.png", "name": "hero.png", "size": "8x8", "key": "none", "candidate": "hero", "say": "어두운" }));
    assert!(ok, "{said:?}");
    assert!(dir.0.join(".moru/candidates/hero/A.png").exists() && std::fs::read(dir.0.join("art/hero.png")).unwrap() == paint(200), "후보가 art/ 에 들어감");
    assert!(grants() == before, "MCP 로 승인 기록이 바뀜");
    c.close();
}

/// 작업을 맡은 AI 에게는 허락한 도구만 보이고, 허락한 자리에만 쓴다
#[test]
fn a_worker_gets_only_its_tools_and_places() {
    let dir = Temp::new("worker");
    let mut c = Client::with(&dir, true, &["--only", "game_start,game_step,game_save_trace,art_import", "--writes", "proof/play/mine-*.trace", "--writes", "art/coin.png"]);
    let v = c.ask("tools/list", json!({}));
    let names: Vec<&str> = v["result"]["tools"].as_array().unwrap().iter().map(|t| t["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["game_start", "game_step", "game_save_trace", "art_import"]);
    for no in ["check", "candidate_add", "note_answer", "guide"] {
        assert_eq!(c.code("tools/call", json!({ "name": no, "arguments": {} })), -32602, "{no}");
    }
    c.good("game_start", json!({}));
    c.good("game_step", json!({ "input": "Start*1, _*5" }));
    assert!(c.bad("game_save_trace", json!({ "name": "other" })).contains("쓰기 범위 밖"));
    assert!(c.bad("game_save_trace", json!({ "name": "mine-1", "note": "본 것" })).contains("report.json"));
    c.good("game_save_trace", json!({ "name": "mine-1" }));
    std::fs::create_dir_all(dir.0.join("raw")).unwrap();
    let paint = moru::picture::write(&moru::snap::Img { w: 8, h: 8, px: (0..64).map(|i| if i % 9 == 0 { [0, 0, 255, 255] } else { [90, 0, 0, 255] }).collect() });
    std::fs::write(dir.0.join("raw/a.png"), paint).unwrap();
    let import = |name: &str| json!({ "file": "raw/a.png", "name": name, "size": "8x8", "key": "none" });
    assert!(c.bad("art_import", import("hero")).contains("쓰기 범위 밖"));
    let mut hidden = import("coin");
    hidden["candidate"] = "coin".into();
    assert!(c.bad("art_import", hidden).contains("후보"));
    assert!(c.tool("art_import", import("coin")).0);
    assert!(dir.0.join("art/coin.png").exists() && !dir.0.join("art/hero.png").exists() && !dir.0.join(".moru/candidates").exists() && !dir.0.join("proof/play/other.trace").exists());
    c.close();
}
