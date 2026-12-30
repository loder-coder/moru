//! Claude Code 실행기: 사용자가 설치하고 로그인한 `claude` 를 화면 없이 켠다.
//!
//! 열쇠나 로그인 파일은 읽지 않는다. 로그인되어 있는지는 `claude auth status` 에 묻고, 답에서 두 칸만 본다.
//! 줄의 꼴은 2.1.358 을 직접 돌려 받아 적은 것(tests/claude/)과 공식 문서에 있는 것만 읽는다. 모르는 줄은 건너뛰고 모른다고 남긴다.

use super::contract::{FILES, MORU};
use super::pipe::{self, Told};
use super::runtime::{AgentRuntime, Event, Order, Ready, Run};
use super::scope::SECRETS;
use crate::mcp::Limits;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// 파일을 읽고 쓰는 도구. 셸도 웹도 없다
const FILE_TOOLS: [&str; 5] = ["Read", "Glob", "Grep", "Edit", "Write"];
/// 보고를 받는 도구. `--json-schema` 를 주면 저절로 생긴다
const REPORT: &str = "StructuredOutput";
/// 어떤 정의로도 쓸 수 없는 자리. 실행기에도 막아 달라고 하지만, 믿는 것은 끝난 뒤에 견준 결과다
const DENY: [&str; 9] = ["Edit(spec.lock)", "Edit(.moru/**)", "Edit(.git/**)", "Edit(.claude/**)", "Edit(.mcp.json)", "Edit(CLAUDE.md)", "Edit(AGENTS.md)", "Read(.moru/runs/**)", "Read(.git/**)"];

pub struct Claude {
    exe: PathBuf,
    /// `mcp` 를 받는 moru 의 실행 파일
    moru: PathBuf,
}

impl Claude {
    pub fn at(exe: PathBuf, moru: PathBuf) -> Claude {
        Claude { exe, moru }
    }

    /// PATH 에서 찾는다
    pub fn find(moru: PathBuf) -> Result<Claude, String> {
        let all = std::env::var_os("PATH").unwrap_or_default();
        let has = |name: &str| std::env::split_paths(&all).filter(|d| d.is_absolute()).map(|d| d.join(name)).find(|p| p.is_file());
        match has(if cfg!(windows) { "claude.exe" } else { "claude" }) {
            Some(exe) => Ok(Claude { exe, moru }),
            None if cfg!(windows) && has("claude.cmd").is_some() => {
                Err("npm 으로 설치한 Claude Code(claude.cmd)는 쓸 수 없음. https://code.claude.com/docs 의 설치 방법으로 claude.exe 를 설치한다".into())
            }
            None => Err("Claude Code 가 설치되어 있지 않음 (PATH 에 claude 가 없음). https://code.claude.com/docs 를 보고 설치한 뒤 `claude` 를 한 번 켜서 로그인한다".into()),
        }
    }

    pub fn args(&self, o: &Order) -> Vec<String> {
        let files = o.tools.iter().any(|t| t == FILES);
        let mine: Vec<&str> = o.tools.iter().filter_map(|t| t.strip_prefix(MORU)).collect();
        let mut server = json!({});
        if !mine.is_empty() {
            let l = Limits { only: mine.iter().map(|t| t.to_string()).collect(), writes: o.writes.clone() };
            server = json!({ "moru": { "command": plain(&self.moru), "args": l.args(plain(&o.dir)) } });
        }
        let mut v: Vec<String> = ["-p", "--restricted", "--no-session-persistence", "--disable-slash-commands", "--no-chrome", "--strict-mcp-config", "--mcp-config"].map(String::from).to_vec();
        v.push(json!({ "mcpServers": server }).to_string());
        v.extend(["--tools".into(), if files { FILE_TOOLS.join(",") } else { String::new() }]);
        v.extend(["--permission-mode", "dontAsk", "--permission-prompts", "none"].map(String::from));
        let allow: Vec<String> = o.writes.iter().filter(|_| files).map(|w| format!("Edit({w})")).chain(mine.iter().map(|t| format!("mcp__moru__{t}"))).collect();
        if !allow.is_empty() {
            v.push("--allowedTools".into());
            v.extend(allow);
        }
        v.push("--disallowedTools".into());
        v.extend(DENY.iter().map(|d| d.to_string()).chain(SECRETS.iter().flat_map(|s| [format!("Read({s})"), format!("Edit({s})")])));
        v.extend(["--append-system-prompt-file".into(), plain(&o.run.join("system.md")), "--json-schema".into(), o.report.to_string()]);
        v.extend(o.model.iter().flat_map(|m| ["--model".into(), m.clone()]));
        v.extend(o.cost_usd.iter().flat_map(|c| ["--max-budget-usd".into(), format!("{c:.4}")]));
        v.extend(["--output-format", "stream-json", "--verbose"].map(String::from));
        v
    }
}

/// `\\?\` 는 다른 프로그램이 알아듣지 못할 때가 있다
fn plain(p: &Path) -> String {
    let s = p.display().to_string();
    s.strip_prefix(r"\\?\").filter(|s| !s.starts_with("UNC")).map_or(s.clone(), String::from)
}

/// `claude auth status --json` 의 답에서 로그인했는지와 쓴 만큼 돈이 나가는지만 본다
pub fn login(said: &[u8]) -> Result<bool, String> {
    let v: Value = serde_json::from_slice(said).map_err(|_| "`claude auth status` 의 답을 읽을 수 없음".to_string())?;
    if v["loggedIn"] != true {
        return Err("Claude Code 에 로그인되어 있지 않음. 터미널에서 `claude` 를 켜서 로그인한다".into());
    }
    // 모르는 방법이면 돈이 나가는 것으로 본다
    Ok(!matches!(v["authMethod"].as_str(), Some("claude.ai" | "oauth_token")))
}

impl AgentRuntime for Claude {
    fn available(&self) -> Result<Ready, String> {
        let ask = |args: &[&str]| {
            let mut c = Command::new(&self.exe);
            #[cfg(windows)]
            std::os::windows::process::CommandExt::creation_flags(&mut c, 0x0800_0000);
            c.args(args).stdin(Stdio::null()).output().map_err(|e| format!("claude 를 켜지 못함: {e}"))
        };
        let v = ask(&["--version"])?;
        let version = String::from_utf8_lossy(&v.stdout).split_whitespace().next().unwrap_or("?").to_string();
        let billed = login(&ask(&["auth", "status", "--json"])?.stdout)?;
        Ok(Ready { name: "Claude Code".into(), version, billed })
    }

    fn start(&self, o: &Order) -> Result<Run, String> {
        std::fs::write(o.run.join("system.md"), &o.system).map_err(|e| format!("system.md: {e}"))?;
        let mut c = Command::new(&self.exe);
        // Claude Code 도 이 폴더의 이름을 말하므로 `\\?\` 없이 준다
        c.args(self.args(o)).current_dir(plain(&o.dir));
        let mut talk = Talk::new(&o.tools);
        pipe::start(c, o.ask.clone(), move |l| talk.line(l))
    }
}

/// stream-json 의 줄들을 사건으로 옮긴다
pub struct Talk {
    allowed: BTreeSet<String>,
    server: bool,
    /// 부른 도구의 id 와 이름. 보고하는 도구는 도구로 치지 않는다
    calls: BTreeMap<String, String>,
    unknown: BTreeSet<String>,
}

/// 실행기마다 다른 이름을 고르게 한다
fn tool(name: &str) -> String {
    name.strip_prefix("mcp__moru__").map_or(name.into(), |t| format!("{MORU}{t}"))
}

fn text(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Array(a) => a.iter().map(|b| b["text"].as_str().map_or_else(|| format!("({})", b["type"].as_str().unwrap_or("?")), String::from)).collect::<Vec<_>>().join("\n"),
        _ => String::new(),
    }
}

impl Talk {
    pub fn new(tools: &[String]) -> Talk {
        let files = tools.iter().any(|t| t == FILES);
        let mut allowed: BTreeSet<String> = tools.iter().filter(|t| t.starts_with(MORU)).cloned().collect();
        let server = !allowed.is_empty();
        allowed.extend(FILE_TOOLS.iter().filter(|_| files).map(|t| t.to_string()));
        allowed.insert(REPORT.into());
        Talk { allowed, server, calls: BTreeMap::new(), unknown: BTreeSet::new() }
    }

    pub fn line(&mut self, l: &str) -> Told {
        let just = |e: Event| Told { events: vec![e], stop: false };
        if l.is_empty() {
            return Told::default();
        }
        let Ok(v) = serde_json::from_str::<Value>(l) else { return self.strange("JSON 이 아닌 줄") };
        let (kind, sub) = (v["type"].as_str().unwrap_or("?"), v["subtype"].as_str().unwrap_or(""));
        match (kind, sub) {
            ("system", "init") => self.init(&v),
            ("system", "permission_denied") => just(Event::Warning { text: format!("거절됨: {}", tool(v["tool_name"].as_str().unwrap_or("?"))) }),
            ("system", "api_retry") => just(Event::Warning { text: "서버에 다시 청하는 중".into() }),
            // 생각하는 중이라는 표시와 계정의 사용량. 계정의 것은 기록하지 않는다
            ("system", "thinking_tokens" | "status") | ("rate_limit_event", _) => just(Event::Alive),
            ("assistant", _) => Told { events: self.assistant(&v["message"]["content"]), stop: false },
            ("user", _) => Told { events: self.results(&v["message"]["content"]), stop: false },
            ("result", _) => Told { events: result(&v), stop: false },
            _ => self.strange(&format!("{kind}/{sub}")),
        }
    }

    /// 모르는 줄은 종류만 한 번 남긴다. 내용에는 계정의 것이 있을 수 있다
    fn strange(&mut self, what: &str) -> Told {
        let first = self.unknown.insert(what.into());
        Told { events: vec![if first { Event::Warning { text: format!("모르는 줄이라 건너뜀: {what}") } } else { Event::Alive }], stop: false }
    }

    /// 켜진 모습이 청한 것과 다르면 일을 시키지 않는다
    fn init(&self, v: &Value) -> Told {
        let get = |k: &str| v[k].as_str().unwrap_or("?").to_string();
        let started = Event::Started { name: "Claude Code".into(), version: get("claude_code_version"), model: get("model"), billed: v["apiKeySource"] != "none" };
        let on: Vec<String> = v["tools"].as_array().into_iter().flatten().filter_map(|t| t.as_str()).map(tool).collect();
        let more: Vec<&String> = on.iter().filter(|t| !self.allowed.contains(*t)).collect();
        let server = v["mcp_servers"].as_array().into_iter().flatten().find(|s| s["name"] == "moru").and_then(|s| s["status"].as_str());
        let wrong = if v["tools"].as_array().is_none() || !more.is_empty() {
            Some(format!("허락하지 않은 도구가 켜져 있음: {more:?}"))
        } else if v["permissionMode"] != "dontAsk" {
            Some(format!("권한의 방식이 청한 것과 다름: {}", get("permissionMode")))
        } else if self.server && matches!(server, None | Some("failed")) {
            Some("moru 의 도구에 이어지지 못함".into())
        } else {
            None
        };
        let stop = wrong.is_some();
        Told { events: [Some(started), wrong.map(|text| Event::Error { text })].into_iter().flatten().collect(), stop }
    }

    fn assistant(&mut self, blocks: &Value) -> Vec<Event> {
        let mut out = vec![];
        for b in blocks.as_array().into_iter().flatten() {
            out.push(match b["type"].as_str() {
                Some("text") => Event::Text { text: b["text"].as_str().unwrap_or("").into() },
                Some("tool_use") if b["name"] != REPORT => {
                    let (id, name) = (b["id"].as_str().unwrap_or("").to_string(), tool(b["name"].as_str().unwrap_or("?")));
                    self.calls.insert(id.clone(), name.clone());
                    Event::ToolCall { id, tool: name, input: b["input"].clone() }
                }
                _ => Event::Alive,
            });
        }
        out
    }

    fn results(&self, blocks: &Value) -> Vec<Event> {
        let one = |b: &Value| {
            let id = b["tool_use_id"].as_str().filter(|id| b["type"] == "tool_result" && self.calls.contains_key(*id))?;
            Some(Event::ToolResult { id: id.into(), ok: b["is_error"] != true, text: text(&b["content"]) })
        };
        blocks.as_array().into_iter().flatten().map(|b| one(b).unwrap_or(Event::Alive)).collect()
    }
}

fn result(v: &Value) -> Vec<Event> {
    let n = |k: &str| v["usage"][k].as_u64().unwrap_or(0);
    let used = Event::Usage { input: n("input_tokens") + n("cache_creation_input_tokens") + n("cache_read_input_tokens"), output: n("output_tokens"), cost_usd: v["total_cost_usd"].as_f64() };
    let said = v["result"].as_str().unwrap_or("");
    // 모델의 이름이 틀리면 subtype 은 success 인데 is_error 다
    let end = if v["is_error"] == true || v["subtype"] != "success" {
        let errors: Vec<&str> = v["errors"].as_array().into_iter().flatten().filter_map(|e| e.as_str()).collect();
        let why = if errors.is_empty() { said.to_string() } else { errors.join("; ") };
        let what = match v["subtype"].as_str().unwrap_or("?") {
            "error_max_budget_usd" => "비용 한도를 넘김",
            "error_max_structured_output_retries" => "보고의 꼴을 끝내 지키지 못함",
            "error_max_turns" => "주고받는 횟수의 한도를 넘김",
            _ => "Claude Code 의 오류",
        };
        Event::Error { text: format!("{what}: {why}") }
    } else {
        let report = v.get("structured_output").filter(|r| !r.is_null()).cloned();
        // 보고가 있으면 글도 같은 보고다
        Event::Completed { text: if report.is_some() { String::new() } else { said.into() }, report }
    };
    vec![used, end]
}
