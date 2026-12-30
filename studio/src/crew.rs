//! AI 에게 맡기는 작업: 화면에 보일 목록, 맡기기 전에 확인 창에 보일 글, 그리고 맡긴 뒤의 소식.
//!
//! 순서를 정하고 확인하는 것은 모두 엔진의 조율자(moru::work)다. 웹 화면은 작업을 적을 수는 있어도 맡기지는 못한다.
//! 맡기는 것은 파일을 쓸 힘을 주는 일이므로, 승인과 똑같이 Windows 의 확인 창을 지난다 (desk::approve).

use crate::consent::{inset, line, plain, Letter, Subject};
use moru::fence::Fence;
use moru::ledger;
use moru::project::Project;
use moru::registry::{Input, Shelf};
use moru::work::claude::Claude;
use moru::work::contract::{list, Agent, Contracts, New, Permit, Task};
use moru::work::coordinator::{self, Coordinator, Live, Now};
use moru::work::plan::{arrows, cycle, Is, Stand};
use moru::work::runtime::{AgentRuntime, Order, Ready, Run};
use moru::work::scope::Pattern;
use moru::work::tree::RUNS;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// 화면에 소식을 보내는 사이
const NEWS: Duration = Duration::from_millis(200);
/// 창을 닫을 때, 멈춘 뒤의 확인이 끝나기를 기다리는 시간
const LEAVE: Duration = Duration::from_secs(20);

/// 이 컴퓨터에 설치된 Claude Code. 물을 때마다 다시 찾는다. 그동안 설치하거나 로그인했을 수 있다
pub struct Installed;

fn find() -> Result<Claude, String> {
    // 일하는 AI 의 MCP 서버도 이 실행 파일이 한다 (main.rs 의 `mcp`)
    Claude::find(std::env::current_exe().map_err(|e| e.to_string())?)
}

impl AgentRuntime for Installed {
    fn available(&self) -> Result<Ready, String> {
        find()?.available()
    }
    fn start(&self, order: &Order) -> Result<Run, String> {
        find()?.start(order)
    }
}

/// 쓸 수 있는 실행기인가. 없으면 아직 묻는 중이다
pub type Runtime = Option<Result<Ready, String>>;

/// 맡기려는 작업 하나. 확인 창에 보인 그대로만 시작한다
#[derive(Clone)]
pub struct Plan {
    dir: PathBuf,
    task: Task,
    agent: Agent,
    permit: Permit,
    /// 보인 계약의 봉인. 시작할 때 다르면 조율자가 하지 않는다
    seal: String,
    said: Vec<String>,
    /// 앞의 시도들의 수와, 다시 맡기는 까닭
    tries: usize,
    last: Vec<String>,
    ready: Option<Ready>,
    pub why: Vec<String>,
}

impl Plan {
    pub fn id(&self) -> String {
        moru::sha::sha256(json!(["work", self.dir, self.task.id, self.seal, self.said, self.tries]).to_string().as_bytes())
    }
    pub fn task(&self) -> u32 {
        self.task.id
    }

    pub fn letter(&self) -> Letter {
        let (t, a, p) = (&self.task, &self.agent, &self.permit);
        let r = self.ready.as_ref();
        let name = r.map_or("Claude Code", |r| &r.name);
        let mut b = format!("{}\n\n할 일:\n        {}\n", plain(&self.dir.display().to_string()), inset(&t.goal));
        if !self.last.is_empty() {
            b += &format!("\n앞의 시도 {}번이 끝난 까닭:\n", self.tries);
            self.last.iter().for_each(|w| b += &format!("  - {}\n", inset(w)));
        }
        if !self.said.is_empty() {
            b += "\n덧붙인 말:\n";
            self.said.iter().for_each(|w| b += &format!("  - {}\n", inset(w)));
        }
        b += &format!("\n맡는 이: {} ({})\n", line(&a.id), line(&a.role));
        b += &format!("쓸 수 있는 곳: {}\n", line(&list(&p.writes)));
        if !t.reads.is_empty() {
            b += &format!("보라고 짚어 준 것: {}\n", line(&list(&t.reads)));
        }
        b += &format!("도구: {}\n", line(&p.tools.join(", ")));
        if !p.refused.is_empty() {
            b += &format!("정책이 막은 도구: {}\n", line(&p.refused.join(", ")));
        }
        b += &format!("한도: 시도 {}번, 모두 {}분\n", p.limit.tries, p.limit.minutes);
        b += &match r {
            Some(r) if r.billed => format!("돈: 쓴 만큼 돈이 나가는 로그인입니다. 정가로 ${} 까지만 씁니다\n", p.limit.cost_usd),
            _ => "돈: 구독으로 로그인되어 있습니다. 구독의 사용량을 씁니다 (한도를 넘긴 뒤의 추가 사용을 켜 두었으면 돈이 나갈 수 있습니다)\n".to_string(),
        };
        b += "\n끝난 뒤에 기계가 다시 확인하는 것:\n";
        p.done.iter().for_each(|c| b += &format!("  - {}\n", inset(&c.words())));
        b += &format!(
            "\n맡기면:\n  - 이 컴퓨터의 {name} 이(가) 켜지고, 할 일과 읽은 파일의 내용이 그쪽 서버로 간다\n  - 셸과 웹은 쓸 수 없다. 위의 자리 밖을 고치면 그 시도는 실패다\n  - 만든 것은 승인되지 않는다. 결과물의 승인은 따로 한다\n  - 하는 동안 언제든 멈출 수 있고, 이미 바뀐 파일은 남는다\n"
        );
        b += &format!("\n이 정의의 지침 (.moru/agents/{}/prompt.md):\n        {}\n", line(&a.id), inset(a.prompt.trim()));
        Letter {
            head: format!("{}번 작업을 AI에게 맡길까요?", t.id), body: b, agree: "할 일과 쓸 수 있는 곳을 보았고, 맡기겠습니다".into(), yes: "맡기기", pictures: vec![]
        }
    }
}

#[derive(Default)]
pub struct Crew {
    pub view: Value,
    pub asks: BTreeMap<String, Subject>,
}

impl Crew {
    /// `p` 는 읽을 수 있는 소스다
    pub fn of(dir: &Path, f: &Fence, p: Option<&Project>, runtime: &Runtime) -> Result<Crew, String> {
        let c = Contracts::read(f)?;
        let shelf = p.map(|p| Shelf::new(Input::of(p)?, ledger::read(f)?.unwrap_or_default())).transpose()?;
        let now = Now::with(f, c, shelf)?;
        let stands = now.sight().stands();
        let ring = cycle(&now.c);
        let begun = now.shelf.as_ref().is_some_and(|s| s.begun());
        let agents: Vec<Value> = now
            .c
            .agents
            .iter()
            .map(|(id, a)| match a {
                Ok(a) => json!({ "id": id, "role": a.role, "writes": list(&a.writes), "tools": a.tools }),
                Err(e) => json!({ "id": id, "trouble": e }),
            })
            .collect();
        let mut asks = BTreeMap::new();
        let mut tasks = vec![];
        for (k, s) in &stands {
            let rec = &now.records[k];
            let last = rec.tries.last();
            let mut o = json!({ "task": k, "is": s.is, "word": s.is.word(), "why": s.why, "on": s.on, "tries": rec.tries.len(), "said": rec.said });
            if let Some(l) = last {
                o["run"] = format!("{k}-{}", l.n).into();
                o["files"] = l.files.iter().map(|c| c.words()).collect();
                o["made"] = json!(l.made);
                o["asked"] = json!(!l.questions.is_empty());
                o["guesses"] = json!(rec.guesses());
                o["seconds"] = l.seconds.into();
            }
            if let Ok(t) = now.c.task(*k) {
                (o["agent"], o["goal"], o["writes"]) = (t.role.clone().into(), t.goal.clone().into(), list(&t.writes).into());
                if let (true, Ok(permit), Ok(a)) = (startable(s, last.is_some()), now.c.permit(t), now.c.agent(&t.role)) {
                    let mut why = vec![];
                    if let Some(r) = &ring {
                        why.push(format!("작업들이 서로 기다림: {}", arrows(r)));
                    }
                    if p.is_some() && !begun {
                        why.push("결과물 대장을 시작해야 맡길 수 있습니다 (왼쪽의 결과물 → 대장 시작)".into());
                    }
                    match runtime {
                        None => why.push("Claude Code 를 찾는 중입니다".into()),
                        Some(Err(e)) => why.push(e.clone()),
                        Some(Ok(r)) if r.billed && permit.limit.cost_usd == 0.0 => why.push(format!("{} 이(가) 쓴 만큼 돈이 나가는 로그인인데 이 작업의 비용 한도(cost_usd)가 0 입니다", r.name)),
                        Some(Ok(_)) => {}
                    }
                    let plan = Plan {
                        dir: dir.into(),
                        task: t.clone(),
                        agent: a.clone(),
                        permit,
                        seal: now.c.seal(*k)?,
                        said: rec.said.clone(),
                        tries: rec.tries.len(),
                        last: if last.is_some() { s.why.clone() } else { vec![] },
                        ready: runtime.as_ref().and_then(|r| r.as_ref().ok()).cloned(),
                        why,
                    };
                    o["ask"] = json!({ "id": plan.id(), "why": plan.why });
                    asks.insert(plan.id(), Subject::Work(Box::new(plan)));
                }
            }
            tasks.push(o);
        }
        Ok(Crew { view: json!({ "agents": agents, "tasks": tasks }), asks })
    }
}

/// 지금 맡길 수 있는 처지인가. 막힌 것은 앞의 시도가 있을 때만 다시 맡긴다
fn startable(s: &Stand, tried: bool) -> bool {
    match s.is {
        Is::Ready | Is::Retry => true,
        Is::Blocked | Is::Skipped => tried,
        _ => false,
    }
}

/// 작업을 적는다. 맡기지는 않는다. `writes` 는 쉼표로 나눈 자리들이고, 비었으면 정의가 허락하는 모든 자리다
pub fn create(f: &Fence, agent: &str, goal: &str, writes: &str) -> Result<u32, String> {
    let writes = writes.split(',').map(str::trim).filter(|w| !w.is_empty()).map(Pattern::new).collect::<Result<_, _>>()?;
    moru::work::contract::create(f, New { role: agent.into(), goal: goal.into(), writes, ..New::default() })
}

/// 시도 하나의 기록: 실행기가 한 일과, 조율자가 확인한 것
pub fn log(f: &Fence, run: &str) -> Result<Value, String> {
    let (k, n) = run.split_once('-').and_then(|(k, n)| Some((k.parse::<u32>().ok()?, n.parse::<u32>().ok()?))).ok_or("시도의 이름이 아님")?;
    let text = f.text(&format!("{RUNS}/{k}-{n}/log.jsonl"), 32 << 20).map_err(|_| "이 시도의 기록이 이 컴퓨터에 없습니다")?;
    let checks: Vec<Value> = text.lines().filter_map(|l| serde_json::from_str::<Value>(l).ok()).filter(|v| v["event"] == "checked").map(|v| v["evidence"].clone()).collect();
    Ok(json!({ "lines": coordinator::tail(&text, 200), "checks": checks }))
}

/// 맡긴 일 하나
pub struct Job {
    stop: Arc<AtomicBool>,
    hand: JoinHandle<()>,
}

impl Job {
    /// 작업을 시작한다. `news` 는 하는 동안의 소식을, `over` 는 끝을 받는다
    pub fn start(p: &Plan, runtime: Arc<dyn AgentRuntime>, news: impl Fn(Value) + Send + Sync + 'static, over: impl FnOnce(Result<(), String>) + Send + 'static) -> Job {
        let mut boss = Coordinator::new(&p.dir, runtime);
        let (stop, k) = (boss.stop.clone(), p.task.id);
        boss.seen = Some(p.seal.clone());
        // 조율자는 소식을 두고 가기만 하고, 보내는 것은 아래의 줄기가 한다. 말이 몰려도 화면이 밀리지 않고, 마지막 말을 빠뜨리지 않는다
        let latest: Arc<Mutex<(u64, Value)>> = Arc::new(Mutex::new((0, json!({ "task": k, "agent": p.agent.id, "is": Is::Running, "word": Is::Running.word() }))));
        let put = latest.clone();
        boss.tell = Box::new(move |v| {
            let mut l = put.lock().unwrap_or_else(|e| e.into_inner());
            *l = (l.0 + 1, view(v));
        });
        let hand = std::thread::spawn(move || {
            let began = Instant::now();
            let work = std::thread::spawn(move || catch_unwind(AssertUnwindSafe(|| boss.work(Some(k)))).unwrap_or(Err("일하다가 엔진 안에서 문제가 생겼습니다".into())));
            let mut sent = None;
            while !work.is_finished() {
                let (n, mut v) = latest.lock().unwrap_or_else(|e| e.into_inner()).clone();
                let now = (n, began.elapsed().as_secs());
                if sent != Some(now) {
                    v["seconds"] = now.1.into();
                    news(v);
                    sent = Some(now);
                }
                std::thread::sleep(NEWS);
            }
            over(work.join().unwrap_or(Err("일하던 줄기가 사라졌습니다".into())).map(|_| ()));
        });
        Job { stop, hand }
    }

    pub fn stop(&self) {
        self.stop.store(true, SeqCst);
    }
    pub fn over(&self) -> bool {
        self.hand.is_finished()
    }
    /// 멈추고, 바뀐 파일의 확인까지 끝나기를 기다린다
    pub fn leave(self) {
        self.stop();
        let end = Instant::now() + LEAVE;
        while !self.over() && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

fn view(v: &Live) -> Value {
    let mut o = serde_json::to_value(v).unwrap();
    o["word"] = v.is.word().into();
    o["files"] = v.files.iter().map(|c| c.words()).collect();
    o
}
