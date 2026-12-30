//! 명령줄의 `agents`, `tasks`, `work`. 셈하고 맡기는 것은 모두 work/ 가 한다.

use crate::{die, fence, only_a_person, yes_or_die, Args};
use moru::work::claude::Claude;
use moru::work::contract::{self, list, Contracts, New};
use moru::work::coordinator::{self, Coordinator, Live, Now};
use moru::work::plan::{Is, Record, Stand};
use moru::work::tree::RUNS;
use serde_json::json;
use std::path::PathBuf;
use std::process::exit;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::{Arc, Mutex};
use std::time::Duration;

fn or_die<T>(r: Result<T, String>) -> T {
    r.unwrap_or_else(|e| die(&e))
}

/// 에이전트의 정의들
pub fn agents(a: &Args) {
    let c = or_die(Contracts::read(&fence(&a.dir())));
    if a.has("json") {
        let one = |(id, r): (&String, &Result<contract::Agent, String>)| match r {
            Ok(x) => serde_json::to_value(x).unwrap(),
            Err(e) => json!({ "id": id, "error": e }),
        };
        return println!("{}", serde_json::to_string_pretty(&json!({ "agents": c.agents.iter().map(one).collect::<Vec<_>>(), "policy": c.policy, "loops": c.loops() })).unwrap());
    }
    if c.agents.is_empty() {
        return println!("정의가 없습니다. {}/<id>/ 에 agent.json 과 prompt.md 를 둡니다", contract::AGENTS);
    }
    for (id, r) in &c.agents {
        match r {
            Err(e) => println!("{id}  쓸 수 없음\n    {e}"),
            Ok(x) => {
                println!("{id}  {}", x.role);
                println!("    만드는 것: {}", x.makes.iter().map(|m| format!("{} ({})", m.kind, m.at)).collect::<Vec<_>>().join(", "));
                println!("    쓰는 곳: {}\n    도구: {}", list(&x.writes), x.tools.join(", "));
            }
        }
    }
    for l in c.loops() {
        println!("주의: 종류가 돌아서 이어짐: {}. 이 정의들로 작업을 만들면 순서를 정하지 못할 수 있습니다", l.join(" → "));
    }
}

/// 작업의 목록과, 만들기와, 기록과, 되돌리기
pub fn tasks(a: &Args) {
    let (dir, f) = (a.dir(), fence(&a.dir()));
    if let Some(role) = a.get("agent") {
        let after = a.all("after").flat_map(|s| s.split(',')).map(|n| n.trim().parse().unwrap_or_else(|_| die("--after 에는 작업의 번호를 적습니다: --after 1,2"))).collect();
        let new = New {
            role: role.into(),
            goal: a.get("goal").unwrap_or_else(|| die("--goal 에 할 일을 적습니다")).into(),
            reads: a.patterns("reads"),
            writes: a.patterns("writes"),
            after,
            done: vec![],
            approve: a.get("approve").map(String::from),
        };
        let k = or_die(contract::create(&f, new));
        return println!("{k}번 작업을 적었습니다 ({}/{k}/task.json). 맡기려면 moru work --task {k}", contract::TASKS);
    }
    if let Some(run) = a.get("log") {
        let text = or_die(f.text(&format!("{RUNS}/{run}/log.jsonl"), 32 << 20).map_err(|_| format!("{run} 의 기록이 이 컴퓨터에 없습니다")));
        if a.has("json") {
            return print!("{text}");
        }
        return coordinator::tail(&text, 200).iter().for_each(|l| println!("{l}"));
    }
    if let Some(run) = a.get("undo") {
        only_a_person("moru tasks --undo");
        println!("{run} 시도가 바꾼 파일을 그 전으로 되돌립니다. 그 뒤에 또 바뀐 파일은 그대로 둡니다. 할까요? (y)");
        yes_or_die();
        let left = or_die(coordinator::undo(&f, run));
        left.iter().for_each(|l| println!("  {l}"));
        return println!("되돌렸습니다{}", if left.is_empty() { "" } else { " (위의 것은 빼고)" });
    }
    let now = or_die(Now::read(&f, &dir));
    let stands = now.sight().stands();
    if a.has("json") {
        let one = |(k, s): (&u32, &Stand)| json!({ "id": k, "task": now.c.task(*k).ok(), "state": s.is, "why": s.why, "on": s.on, "tries": now.records[k].tries });
        return println!("{}", serde_json::to_string_pretty(&stands.iter().map(one).collect::<Vec<_>>()).unwrap());
    }
    if stands.is_empty() {
        return println!("작업이 없습니다. 만들려면 moru tasks --agent <id> --goal \"할 일\"");
    }
    shown(&now, stands.iter().map(|(k, s)| (*k, s)));
}

fn shown<'a>(now: &Now, all: impl Iterator<Item = (u32, &'a Stand)>) {
    for (k, s) in all {
        let t = now.c.task(k).ok();
        println!("{k}  {}  {}  {}", s.is.word(), t.map_or("?", |t| &t.role), t.map_or(String::new(), |t| t.goal.lines().next().unwrap_or("").chars().take(60).collect()));
        s.why.iter().for_each(|w| println!("    {}", w.replace('\n', "\n    ")));
        now.records[&k].guesses().iter().for_each(|g| println!("    AI 의 짐작: {}", g.replace('\n', "\n    ")));
        if let Some(l) = now.records[&k].tries.last() {
            l.made.iter().for_each(|m| println!("    만든 것: {} 버전 {}{}", m.name, m.version, if m.waits { " (승인 필요)" } else { "" }));
        }
    }
}

static STOP: AtomicBool = AtomicBool::new(false);

/// 처음 누른 Ctrl+C 는 하던 일을 멈추고 바뀐 것을 확인하게 하고, 두 번째는 바로 끈다. 바로 꺼져도 AI 는 함께 꺼진다
#[cfg(windows)]
fn on_stop() {
    unsafe extern "system" fn hear(_: u32) -> i32 {
        !STOP.swap(true, SeqCst) as i32
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn SetConsoleCtrlHandler(f: unsafe extern "system" fn(u32) -> i32, add: i32) -> i32;
    }
    unsafe { SetConsoleCtrlHandler(hear, 1) };
}
#[cfg(unix)]
fn on_stop() {
    extern "C" fn hear(n: i32) {
        if STOP.swap(true, SeqCst) {
            unsafe { _exit(128 + n) }
        }
    }
    extern "C" {
        fn signal(n: i32, f: extern "C" fn(i32)) -> usize;
        fn _exit(code: i32) -> !;
    }
    unsafe { signal(2, hear) };
}

/// 준비된 작업을 맡긴다
pub fn work(a: &Args) {
    let (dir, f) = (a.dir(), fence(&a.dir()));
    let only: Option<u32> = a.get("task").map(|n| n.parse().unwrap_or_else(|_| die("--task 에는 작업의 번호를 적습니다")));
    if let Some(s) = a.get("say") {
        or_die(coordinator::say(&f, only.unwrap_or_else(|| die("--say 는 --task 와 함께 씁니다")), s));
    }
    let me: PathBuf = std::env::current_exe().unwrap_or_else(|e| die(&e.to_string()));
    let mut boss = Coordinator::new(&dir, Arc::new(or_die(Claude::find(me))));
    boss.model = a.get("model").map(String::from);
    let last: Mutex<Option<Live>> = Mutex::new(None);
    boss.tell = Box::new(move |v| told(&mut last.lock().unwrap(), v));
    on_stop();
    let stop = boss.stop.clone();
    std::thread::spawn(move || loop {
        if STOP.load(SeqCst) {
            stop.store(true, SeqCst);
            return eprintln!("멈추는 중. 바뀐 파일을 확인합니다 (한 번 더 누르면 바로 끕니다)");
        }
        std::thread::sleep(Duration::from_millis(50));
    });
    let ends = or_die(boss.work(only));
    let now = or_die(Now::read(&f, &dir));
    println!();
    shown(&now, ends.iter().map(|(k, s)| (*k, s)));
    let ask: Vec<u32> = ends.iter().filter(|(_, s)| s.is == Is::ApprovalRequired).map(|e| e.0).collect();
    if !ask.is_empty() {
        println!("\n만든 것을 보고 승인하거나 고쳐 달라고 합니다: Studio 의 결과물 화면, 또는 moru accept --of \"이름\"");
    }
    let cost: f64 = ends.iter().flat_map(|(k, _)| Record::read(&f, *k).unwrap_or_default().tries.last().and_then(|t| t.cost_usd)).sum();
    if cost > 0.0 {
        println!("마지막 시도들의 사용량을 정가로 치면 ${cost:.4} (구독으로 로그인했으면 따로 나가는 돈은 아님)");
    }
    if ends.iter().any(|(_, s)| matches!(s.is, Is::Blocked | Is::Retry)) {
        exit(1);
    }
}

/// 달라진 것만 한 줄씩
fn told(last: &mut Option<Live>, v: &Live) {
    let old = last.as_ref().filter(|l| l.run == v.run);
    if old.is_none() {
        println!("── {}번 작업, {} ({}번째 시도, {}번까지)", v.task, v.agent, v.turn, v.tries);
    }
    v.tools.iter().skip(old.map_or(0, |l| l.tools.len())).for_each(|t| println!("  [{t}]"));
    if !v.text.is_empty() && old.is_none_or(|l| l.text != v.text) {
        println!("  {}", v.text.replace('\n', "\n  "));
    }
    if v.is != Is::Running && old.is_none_or(|l| l.is != v.is) {
        println!("  {}", v.is.word());
    }
    if !v.files.is_empty() && old.is_none_or(|l| l.files.is_empty()) {
        v.files.iter().for_each(|c| println!("  {}", c.words()));
    }
    for e in v.checks.iter().skip(old.map_or(0, |l| l.checks.len())).filter(|e| e.ok.is_some()) {
        println!("  {} {}{}", if e.ok == Some(true) { "통과" } else { "실패" }, e.what, if e.detail.is_empty() { String::new() } else { format!(": {}", e.detail.trim().replace('\n', "\n    ")) });
    }
    *last = Some(v.clone());
}
