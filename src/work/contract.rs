//! 계약: 누가 무엇을 할 수 있는가(정의), 이번에 무엇을 하는가(작업), 이 프로젝트가 무엇까지 허락하는가(정책).
//!
//! 셋을 겹친 것이 실제 권한(Permit)이다. 겹치기만 하므로 어느 하나로는 넓어지지 않는다.
//! 역할의 이름으로 갈라지는 곳은 없다. 종류, 도구, 경로, 확인만 안다. 모르는 칸은 받지 않는다.

use super::scope::Pattern;
use crate::fence::Fence;
use crate::registry::{self, judged};
use crate::sha::sha256;
use crate::{ledger, mcp};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

pub const AGENTS: &str = ".moru/agents";
pub const TASKS: &str = ".moru/tasks";
pub const POLICY: &str = ".moru/policy.json";
const MOST: u64 = 256 << 10;
/// 역할 글과 목표의 글자 수
const PROMPT: usize = 40_000;
const GOAL: usize = 4_000;

/// 문맥으로 넘길 수 있는 것
const CONTEXT: [&str; 3] = ["@task", "@needs", "@failure"];
/// 파일을 읽고, 허락한 자리에 쓰는 도구
pub const FILES: &str = "files";
/// moru 의 MCP 도구
pub const MORU: &str = "moru:";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Need {
    pub kind: String,
    /// 사람이 승인한 것이어야 하는가
    #[serde(default)]
    pub approved: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Make {
    pub kind: String,
    pub at: Pattern,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum When {
    /// 그 이름으로 승인한 적이 없을 때만
    First,
    Always,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Approve {
    pub kind: String,
    pub when: When,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Then {
    /// 사람에게 보이고 멈춘다
    Ask,
    /// 기다리는 작업이 없을 때만 건너뛴다
    Skip,
}

/// 끝났는지 조율자가 직접 보는 방법. 이 일곱뿐이고, 명령을 적는 칸은 없다.
/// `of` 는 경로의 꼴(`art/*.png`)이나 결과물의 이름(`sprite coin`)이다
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "check", rename_all = "snake_case", deny_unknown_fields)]
pub enum Check {
    /// `moru check` 를 다 통과한다
    Check {},
    /// 이 목표에 닿는 입력이 있다
    Goal {
        of: String,
    },
    /// 플레이 기록을 지금의 코드로 다시 돌려도 규칙이 깨지지 않는다
    Replay {
        of: String,
        /// 이 목표에도 닿아야 한다
        #[serde(default, skip_serializing_if = "Option::is_none")]
        goal: Option<String>,
    },
    /// 이번에 만든 그림에 `moru art` 가 손볼 곳을 찾지 못한다
    ArtClean {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        of: Option<String>,
    },
    /// 이번에 만든 그림이 design/palette.json 의 색만 쓴다
    Palette {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        of: Option<String>,
    },
    Size {
        of: String,
        width: u32,
        height: u32,
    },
    /// 비어 있지 않은 파일이나 결과물이 있다
    Exists {
        of: String,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Fail {
    pub tries: u32,
    pub minutes: u32,
    pub cost_usd: f64,
    pub then: Then,
}

/// 한 번 맡길 때의 한도. 시도를 모두 더한 것이다
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Limit {
    pub tries: u32,
    pub minutes: u32,
    /// 0 이면 쓴 만큼 돈이 나가는 실행기로는 시작하지 않는다
    pub cost_usd: f64,
}

/// `.moru/agents/<id>/agent.json` 과 `prompt.md`
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Agent {
    pub id: String,
    pub role: String,
    #[serde(default)]
    pub needs: Vec<Need>,
    pub context: Vec<String>,
    pub makes: Vec<Make>,
    pub tools: Vec<String>,
    pub writes: Vec<Pattern>,
    pub done: Vec<Check>,
    #[serde(default)]
    pub approve: Vec<Approve>,
    pub fail: Fail,
    #[serde(skip)]
    pub prompt: String,
}

/// `.moru/tasks/<id>/task.json`
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Task {
    pub id: u32,
    /// 맡을 정의의 id
    pub role: String,
    pub goal: String,
    #[serde(default)]
    pub reads: Vec<Pattern>,
    pub writes: Vec<Pattern>,
    #[serde(default)]
    pub after: Vec<u32>,
    #[serde(default)]
    pub done: Vec<Check>,
    /// 이 종류로 만든 것은 사람의 승인을 기다린다
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub approve: Option<String>,
    pub limit: Limit,
}

/// `.moru/policy.json`. 없으면 기본이다
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Policy {
    pub writes: Vec<Pattern>,
    pub tools: Vec<String>,
    pub limit: Limit,
}

impl Default for Policy {
    fn default() -> Policy {
        let writes = ["src/**", "spec/**", "art/**", "design/**", "raw/**", "proof/play/*"].map(|p| Pattern::new(p).unwrap()).to_vec();
        Policy { writes, tools: tools(), limit: Limit { tries: 5, minutes: 60, cost_usd: 0.0 } }
    }
}

/// 줄 수 있는 도구 전부. 승인하는 도구는 moru 에 없으므로 여기에도 없다
pub fn tools() -> Vec<String> {
    [FILES.to_string()].into_iter().chain(mcp::names().map(|n| format!("{MORU}{n}"))).collect()
}

fn kind(k: &str) -> Result<(), String> {
    let known: Vec<&str> = registry::KINDS.iter().map(|x| x.0).collect();
    if known.contains(&k) {
        Ok(())
    } else {
        Err(format!("모르는 결과물 종류 `{}` (있는 것: {})", k.escape_debug(), known.join(", ")))
    }
}

fn once<T: PartialEq + std::fmt::Debug>(what: &str, v: &[T]) -> Result<(), String> {
    match v.iter().enumerate().find(|(i, x)| v[..*i].contains(x)) {
        Some((_, x)) => Err(format!("{what} 에 같은 것이 두 번 있음: {x:?}")),
        None => Ok(()),
    }
}

fn limits(tries: u32, minutes: u32, cost: f64) -> Result<(), String> {
    if !(1..=10).contains(&tries) {
        return Err("tries 는 1 부터 10 까지".into());
    }
    if !(1..=240).contains(&minutes) {
        return Err("minutes 는 1 부터 240 까지".into());
    }
    // JSON 에는 NaN 이 없지만 1e999 는 무한대가 된다
    if !(0.0..=1000.0).contains(&cost) {
        return Err("cost_usd 는 0 부터 1000 까지".into());
    }
    Ok(())
}

/// 만드는 방법을 알리는 말 앞에 어느 파일인지 붙인다
fn at<T>(path: &str, r: Result<T, String>) -> Result<T, String> {
    r.map_err(|e| format!("{path}: {e}"))
}

/// 경로의 꼴이거나 결과물의 이름
fn target(of: &str) -> Result<(), String> {
    if of.contains('/') {
        return Pattern::new(of).map(|_| ());
    }
    let word = of.split(' ').next().unwrap_or("");
    if of.chars().count() <= 100 && ["sprite", "map", "sound", "music", "palette", "anim", "tiles", "draw", "system", "tick", "start", "game", "mixer"].contains(&word) {
        Ok(())
    } else {
        Err(format!("`{}`: 경로(art/hero.png)나 결과물의 이름(sprite hero)이어야 함", of.escape_debug()))
    }
}

impl Check {
    fn proper(&self) -> Result<(), String> {
        let word = |s: &str| if !s.is_empty() && s.chars().all(|c| c.is_alphanumeric() || c == '_') { Ok(()) } else { Err(format!("`{}`: 목표의 이름이 아님", s.escape_debug())) };
        match self {
            Check::Check {} => Ok(()),
            Check::Goal { of } => word(of),
            Check::Replay { of, goal } => {
                goal.iter().try_for_each(|g| word(g))?;
                if of.starts_with("proof/") && of.ends_with(".trace") {
                    Pattern::new(of).map(|_| ())
                } else {
                    Err(format!("`{}`: 다시 돌릴 기록은 proof/play/이름.trace", of.escape_debug()))
                }
            }
            Check::ArtClean { of } => of.iter().try_for_each(|o| if o.starts_with("art/") { target(o) } else { Err(format!("`{}`: art/ 의 그림이어야 함", o.escape_debug())) }),
            Check::Palette { of } => of.iter().filter(|o| *o != "palette").try_for_each(|o| target(o)),
            Check::Size { of, width, height } => {
                if !(1..=1024).contains(width) || !(1..=1024).contains(height) {
                    return Err("width 와 height 는 1 부터 1024 까지".into());
                }
                target(of)
            }
            Check::Exists { of } => target(of),
        }
    }

    /// 사람과 AI 에게 보일 말
    pub fn words(&self) -> String {
        match self {
            Check::Check {} => "`moru check` 를 다 통과한다 (증명, 시나리오, 퍼징, 목표)".into(),
            Check::Goal { of } => format!("목표 `{of}` 에 닿을 수 있다"),
            Check::Replay { of, goal: None } => format!("{of} 를 다시 돌려도 규칙이 깨지지 않는다"),
            Check::Replay { of, goal: Some(g) } => format!("{of} 를 다시 돌리면 목표 `{g}` 에 닿는다"),
            Check::ArtClean { of } => format!("{}: `moru art` 가 손볼 곳을 찾지 못한다", of.as_deref().unwrap_or("이번에 만든 그림")),
            Check::Palette { of } => format!("{}: {} 의 색만 쓴다", of.as_deref().filter(|o| *o != "palette").unwrap_or("이번에 만든 그림"), registry::PALETTE),
            Check::Size { of, width, height } => format!("{of} 의 크기가 {width}x{height} 이다"),
            Check::Exists { of } => format!("{of} 이(가) 있고 비어 있지 않다"),
        }
    }
}

impl Agent {
    pub fn read(text: &str, prompt: &str) -> Result<Agent, String> {
        let mut a: Agent = serde_json::from_str(text).map_err(|e| format!("정의의 꼴이 아님: {e}"))?;
        a.prompt = prompt.trim().into();
        a.proper()?;
        Ok(a)
    }

    fn proper(&self) -> Result<(), String> {
        if !named(&self.id) {
            return Err("id 는 소문자와 숫자와 `-` 로 40자까지".into());
        }
        if self.role.trim().is_empty() || self.role.chars().count() > 200 {
            return Err("role 은 200자까지의 설명".into());
        }
        if self.prompt.is_empty() || self.prompt.chars().count() > PROMPT {
            return Err(format!("prompt.md 는 {PROMPT}자까지이고 비어 있으면 안 됨"));
        }
        if let Some(c) = self.context.iter().find(|c| !CONTEXT.contains(&c.as_str())) {
            return Err(format!("모르는 문맥 `{}` (있는 것: {})", c.escape_debug(), CONTEXT.join(", ")));
        }
        if !self.context.iter().any(|c| c == "@task") {
            return Err("context 에 @task 가 있어야 함. 없으면 무엇을 할지 모름".into());
        }
        self.needs.iter().map(|n| &n.kind).chain(self.makes.iter().map(|m| &m.kind)).chain(self.approve.iter().map(|a| &a.kind)).try_for_each(|k| kind(k))?;
        let all = tools();
        if let Some(t) = self.tools.iter().find(|t| !all.contains(t)) {
            return Err(format!("허용되지 않은 도구 `{}` (있는 것: {})", t.escape_debug(), all.join(", ")));
        }
        if self.tools.is_empty() || self.makes.is_empty() || self.writes.is_empty() {
            return Err("tools, makes, writes 는 비어 있으면 안 됨".into());
        }
        once("needs", &self.needs.iter().map(|n| &n.kind).collect::<Vec<_>>())?;
        once("tools", &self.tools)?;
        once("writes", &self.writes)?;
        once("approve", &self.approve.iter().map(|a| &a.kind).collect::<Vec<_>>())?;
        for m in &self.makes {
            let places = registry::places(&m.kind);
            if !places.iter().any(|p| m.at.text().starts_with(p)) {
                return Err(format!("{} 은(는) {} 에 있어야 함 ({} 이(가) 아니라)", m.kind, places.join(" 나 "), m.at));
            }
            if !self.writes.iter().any(|w| m.at.within(w)) {
                return Err(format!("만드는 자리 {} 에 쓸 권한이 writes 에 없음", m.at));
            }
            // 만든 것에 다시 기대면 작업의 순서를 정할 수 없다
            if self.needs.iter().any(|n| n.kind == m.kind) {
                return Err(format!("`{}` 을(를) 필요로 하면서 만듦: 순서를 정할 수 없음. 보고 만들 파일은 작업의 reads 에 적는다", m.kind));
            }
        }
        self.done.iter().try_for_each(|c| c.proper()).map_err(|e| format!("done: {e}"))?;
        for a in &self.approve {
            if !judged(&a.kind) {
                return Err(format!("`{}` 은(는) 사람이 승인하는 종류가 아님", a.kind));
            }
            if !self.makes.iter().any(|m| m.kind == a.kind) {
                return Err(format!("만들지 않는 `{}` 의 승인을 요구함", a.kind));
            }
        }
        limits(self.fail.tries, self.fail.minutes, self.fail.cost_usd).map_err(|e| format!("fail: {e}"))
    }

    pub fn makes(&self, kind: &str) -> bool {
        self.makes.iter().any(|m| m.kind == kind)
    }
}

fn named(s: &str) -> bool {
    (1..=40).contains(&s.len()) && s.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-') && !s.starts_with('-')
}

impl Task {
    pub fn read(text: &str) -> Result<Task, String> {
        let t: Task = serde_json::from_str(text).map_err(|e| format!("작업의 꼴이 아님: {e}"))?;
        t.proper()?;
        Ok(t)
    }

    fn proper(&self) -> Result<(), String> {
        if self.id == 0 {
            return Err("id 는 1 부터".into());
        }
        if self.goal.trim().is_empty() || self.goal.chars().count() > GOAL {
            return Err(format!("goal 은 {GOAL}자까지이고 비어 있으면 안 됨"));
        }
        if self.writes.is_empty() {
            return Err("writes 는 비어 있으면 안 됨".into());
        }
        if self.after.contains(&self.id) {
            return Err("after 에 자기 자신이 있음".into());
        }
        once("after", &self.after)?;
        once("writes", &self.writes)?;
        self.approve.iter().try_for_each(|k| kind(k))?;
        self.done.iter().try_for_each(|c| c.proper()).map_err(|e| format!("done: {e}"))?;
        limits(self.limit.tries, self.limit.minutes, self.limit.cost_usd).map_err(|e| format!("limit: {e}"))
    }
}

impl Policy {
    pub fn read(text: &str) -> Result<Policy, String> {
        let p: Policy = serde_json::from_str(text).map_err(|e| format!("정책의 꼴이 아님: {e}"))?;
        let all = tools();
        if let Some(t) = p.tools.iter().find(|t| !all.contains(t)) {
            return Err(format!("모르는 도구 `{}`", t.escape_debug()));
        }
        limits(p.limit.tries, p.limit.minutes, p.limit.cost_usd)?;
        Ok(p)
    }
}

/// 실제 권한: 정의 ∩ 작업 ∩ 정책
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Permit {
    pub writes: Vec<Pattern>,
    pub tools: Vec<String>,
    /// 정의에는 있지만 정책이 막은 도구
    pub refused: Vec<String>,
    pub limit: Limit,
    pub then: Then,
    pub done: Vec<Check>,
    /// 승인을 기다려야 하는 종류
    pub approve: Vec<Approve>,
}

impl Permit {
    /// 작업이 정의나 정책보다 넓은 것을 바라면 시작하기 전에 거절한다
    pub fn of(a: &Agent, t: &Task, p: &Policy) -> Result<Permit, String> {
        for w in &t.writes {
            if !a.writes.iter().any(|x| w.within(x)) {
                return Err(format!("작업이 정의보다 넓은 쓰기를 바람: {w} ({} 이(가) 쓸 수 있는 곳: {})", a.id, list(&a.writes)));
            }
            if !p.writes.iter().any(|x| w.within(x)) {
                return Err(format!("정책이 허락하지 않는 쓰기: {w} (허락하는 곳: {})", list(&p.writes)));
            }
        }
        if !a.makes.iter().any(|m| t.writes.iter().any(|w| w.meets(&m.at))) {
            return Err(format!("이 쓰기 범위({})로는 {} 이(가) 만드는 것을 아무것도 만들 수 없음", list(&t.writes), a.id));
        }
        let over = |what: &str, mine: f64, his: f64, who: &str| if mine > his { Err(format!("작업의 {what} 한도 {mine} 이(가) {who}의 {his} 보다 큼")) } else { Ok(()) };
        for (who, tries, minutes, cost) in [("정의", a.fail.tries, a.fail.minutes, a.fail.cost_usd), ("정책", p.limit.tries, p.limit.minutes, p.limit.cost_usd)] {
            over("tries", t.limit.tries as f64, tries as f64, who)?;
            over("minutes", t.limit.minutes as f64, minutes as f64, who)?;
            over("cost_usd", t.limit.cost_usd, cost, who)?;
        }
        if let Some(k) = t.approve.as_ref().filter(|k| !a.makes(k)) {
            return Err(format!("{} 이(가) 만들지 않는 `{k}` 의 승인을 요구함", a.id));
        }
        if let Some(k) = t.approve.as_ref().filter(|k| !judged(k)) {
            return Err(format!("`{k}` 은(는) 사람이 승인하는 종류가 아님"));
        }
        let (tools, refused): (Vec<String>, Vec<String>) = a.tools.iter().cloned().partition(|x| p.tools.contains(x));
        if tools.is_empty() {
            return Err("정책이 이 정의의 도구를 모두 막음".into());
        }
        let mut done = a.done.clone();
        done.extend(t.done.iter().filter(|c| !a.done.contains(c)).cloned());
        if done.is_empty() {
            return Err("done 이 비어 있음. AI의 말만으로 끝낼 수 없으므로 기계가 볼 것이 하나는 있어야 함".into());
        }
        // 대장은 이 종류들을 전체 검수로만 통과시킨다
        if let Some(m) = a.makes.iter().find(|m| registry::proven(&m.kind) && t.writes.iter().any(|w| w.meets(&m.at))).filter(|_| !done.contains(&Check::Check {})) {
            return Err(format!("`{}` 을(를) 만들려면 done 에 {{\"check\": \"check\"}} 가 있어야 함", m.kind));
        }
        let mut approve: Vec<Approve> = a.approve.iter().filter(|x| t.approve.as_ref() != Some(&x.kind)).cloned().collect();
        approve.extend(t.approve.iter().map(|k| Approve { kind: k.clone(), when: When::Always }));
        Ok(Permit { writes: t.writes.clone(), tools, refused, limit: t.limit, then: a.fail.then, done, approve })
    }

    pub fn has(&self, tool: &str) -> bool {
        self.tools.iter().any(|t| t == tool)
    }
    pub fn holds(&self, path: &str) -> bool {
        self.writes.iter().any(|w| w.holds(path))
    }
    /// 이 결과물이 승인을 기다려야 하는가
    pub fn waits(&self, kind: &str, first: bool) -> bool {
        self.approve.iter().any(|a| a.kind == kind && (a.when == When::Always || first))
    }
}

pub fn list(v: &[Pattern]) -> String {
    v.iter().map(|p| p.text()).collect::<Vec<_>>().join(", ")
}

/// 프로젝트에 적힌 계약 전부. 잘못된 것은 까닭과 함께 남아서, 그것을 쓰는 작업만 막는다
#[derive(Clone, Debug, Default)]
pub struct Contracts {
    pub agents: BTreeMap<String, Result<Agent, String>>,
    pub tasks: BTreeMap<u32, Result<Task, String>>,
    pub policy: Policy,
}

impl Contracts {
    pub fn read(f: &Fence) -> Result<Contracts, String> {
        let policy = if f.has(POLICY) { at(POLICY, Policy::read(&f.text(POLICY, MOST)?))? } else { Policy::default() };
        let mut agents: BTreeMap<String, Result<Agent, String>> = BTreeMap::new();
        for d in f.list(AGENTS, "")? {
            let path = format!("{AGENTS}/{d}/agent.json");
            let one = || {
                let a = Agent::read(&f.text(&path, MOST)?, &f.text(&format!("{AGENTS}/{d}/prompt.md"), MOST)?)?;
                // 폴더의 이름이 곧 id 이므로 같은 id 가 둘일 수 없다
                if a.id == d {
                    Ok(a)
                } else {
                    Err(format!("id `{}` 이(가) 폴더의 이름과 다름{}", a.id, if f.has(&format!("{AGENTS}/{}/agent.json", a.id)) { ". 그 id 의 정의는 따로 있음 (중복)" } else { "" }))
                }
            };
            agents.insert(d.clone(), at(&path, one()));
        }
        let mut tasks = BTreeMap::new();
        for d in f.list(TASKS, "")? {
            let Some(k) = d.parse::<u32>().ok().filter(|k| *k > 0 && k.to_string() == d) else { return Err(format!("{TASKS}/{d}: 작업 폴더의 이름은 번호여야 함")) };
            let path = format!("{TASKS}/{k}/task.json");
            let one = || {
                let t = Task::read(&f.text(&path, MOST)?)?;
                if t.id == k {
                    Ok(t)
                } else {
                    Err(format!("id {} 이(가) 폴더의 번호와 다름", t.id))
                }
            };
            tasks.insert(k, at(&path, one()));
        }
        Ok(Contracts { agents, tasks, policy })
    }

    pub fn agent(&self, id: &str) -> Result<&Agent, String> {
        match self.agents.get(id) {
            Some(Ok(a)) => Ok(a),
            Some(Err(e)) => Err(e.clone()),
            None => Err(format!("`{}` 라는 정의가 없음 ({AGENTS}/ 에 있는 것: {})", id.escape_debug(), self.agents.keys().cloned().collect::<Vec<_>>().join(", "))),
        }
    }

    pub fn task(&self, k: u32) -> Result<&Task, String> {
        self.tasks.get(&k).ok_or(format!("{k}번 작업이 없음"))?.as_ref().map_err(|e| e.clone())
    }

    pub fn permit(&self, t: &Task) -> Result<Permit, String> {
        if let Some(k) = t.after.iter().find(|k| !self.tasks.contains_key(k)) {
            return Err(format!("after 에 적은 {k}번 작업이 없음"));
        }
        Permit::of(self.agent(&t.role)?, t, &self.policy)
    }

    /// 맡긴 것이 그대로인지 보는 값. 정의, 역할 글, 작업, 정책 가운데 하나라도 바뀌면 달라진다
    pub fn seal(&self, k: u32) -> Result<String, String> {
        let t = self.task(k)?;
        let a = self.agent(&t.role)?;
        Ok(sha256(serde_json::to_string(&(t, a, &a.prompt, &self.policy)).unwrap().as_bytes()))
    }

    /// 정의들이 종류로 서로 기대어 도는 고리: `sprite → animation → sprite`. 둘 다 작업이 있으면 순서를 정할 수 없게 된다
    pub fn loops(&self) -> Vec<Vec<String>> {
        let mut next: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
        for a in self.agents.values().filter_map(|a| a.as_ref().ok()) {
            for m in &a.makes {
                next.entry(&m.kind).or_default().extend(a.needs.iter().map(|n| n.kind.as_str()));
            }
        }
        ring(&next).into_iter().map(|r| r.into_iter().map(String::from).collect()).collect()
    }
}

/// 돌아오는 길들. 길마다 하나씩, 시작한 곳으로 끝난다
pub fn ring<K: Ord + Copy>(next: &BTreeMap<K, BTreeSet<K>>) -> Vec<Vec<K>> {
    fn go<K: Ord + Copy>(k: K, next: &BTreeMap<K, BTreeSet<K>>, path: &mut Vec<K>, done: &mut BTreeSet<K>, out: &mut Vec<Vec<K>>) {
        if let Some(i) = path.iter().position(|p| *p == k) {
            out.push(path[i..].iter().copied().chain([k]).collect());
        } else if !done.contains(&k) {
            path.push(k);
            next.get(&k).into_iter().flatten().for_each(|n| go(*n, next, path, done, out));
            path.pop();
            done.insert(k);
        }
    }
    let (mut done, mut out) = (BTreeSet::new(), vec![]);
    next.keys().for_each(|k| go(*k, next, &mut vec![], &mut done, &mut out));
    out
}

/// 새 작업. 적지 않은 것은 정의를 따른다
#[derive(Clone, Debug, Default)]
pub struct New {
    pub role: String,
    pub goal: String,
    pub reads: Vec<Pattern>,
    pub writes: Vec<Pattern>,
    pub after: Vec<u32>,
    pub done: Vec<Check>,
    pub approve: Option<String>,
}

/// 작업을 적고 번호를 돌려준다. 권한이 맞지 않으면 적지 않는다. 적는 것은 맡기는 것이 아니다
pub fn create(f: &Fence, new: New) -> Result<u32, String> {
    let c = Contracts::read(f)?;
    let a = c.agent(&new.role)?;
    let (fail, most) = (a.fail, c.policy.limit);
    let limit = Limit { tries: fail.tries.min(most.tries), minutes: fail.minutes.min(most.minutes), cost_usd: fail.cost_usd.min(most.cost_usd) };
    let writes = if new.writes.is_empty() { a.writes.iter().filter(|w| c.policy.writes.iter().any(|p| w.within(p))).cloned().collect() } else { new.writes };
    let mut t =
        Task { id: c.tasks.keys().last().map_or(1, |k| k + 1), role: new.role, goal: new.goal.trim().into(), reads: new.reads, writes, after: new.after, done: new.done, approve: new.approve, limit };
    loop {
        t.proper()?;
        c.permit(&t)?;
        let path = format!("{TASKS}/{}/task.json", t.id);
        let text = serde_json::to_string_pretty(&t).unwrap() + "\n";
        ledger::by_person(f, &path, text.as_bytes());
        if f.create(&path, text.as_bytes())? {
            return Ok(t.id);
        }
        t.id += 1;
    }
}
