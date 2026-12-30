//! 조율자: 계약을 읽어 순서를 정하고, 실행기에 맡기고, 끝나면 스스로 확인하고, 다음을 정한다.
//!
//! 정하는 데에 AI 도 사람의 해석도 없다. 상태는 모두 파일에 있고, 여기 있는 것은 지금 도는 시도뿐이다.
//! 승인을 적는 길은 여기에 없다. 사람의 승인을 기다려야 하면 기다린다고 할 뿐이다.

use super::brief::{self, Brief};
use super::clean::Clean;
use super::contract::{list, Contracts, Permit, Task, Then, TASKS};
use super::guard::{self, DERIVED};
use super::judge::{self, claims, Evidence, Report, Scene, Status};
use super::plan::{arrows, cycle, gist, End, Is, Made, Next, Record, Sight, Stand, Try};
use super::runtime::{AgentRuntime, Event, Order, Ready};
use super::tree::{self, Change, How, Tree, RUNS};
use crate::fence::Fence;
use crate::project::{self, diags};
use crate::registry::{self, Input, Shelf};
use crate::review::{self, Told};
use crate::{fence, ledger};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fs::File;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::mpsc::RecvTimeoutError;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

const LOCK: &str = ".moru/runs/lock";
/// 남겨 두는 시도의 수
const KEEP_RUNS: usize = 50;
/// 기록 하나의 크기
const LOG: usize = 8 << 20;
/// 다 했다고 한 뒤에 스스로 꺼지기를 기다리는 시간
const LEAVE: Duration = Duration::from_secs(10);

/// 지금 하는 일. 화면에 보이는 것이고, 어디에도 적지 않는다
#[derive(Clone, Debug, Serialize)]
pub struct Live {
    pub task: u32,
    pub agent: String,
    pub run: String,
    pub is: Is,
    /// 이번에 맡긴 것 가운데 몇 번째 시도인가
    pub turn: u32,
    pub tries: u32,
    pub text: String,
    pub tools: Vec<String>,
    pub files: Vec<Change>,
    pub checks: Vec<Evidence>,
    pub cost_usd: Option<f64>,
    pub seconds: u64,
}

pub struct Coordinator {
    dir: PathBuf,
    runtime: Arc<dyn AgentRuntime>,
    pub model: Option<String>,
    /// 사람이 보고 맡긴 계약 (`Contracts::seal`). 시작할 때 다르면 하지 않는다. `only` 와 함께 쓴다
    pub seen: Option<String>,
    /// 이만큼 아무 말이 없으면 멈춘 것으로 본다
    pub silence: Duration,
    pub tell: Box<dyn Fn(&Live) + Send + Sync>,
    pub stop: Arc<AtomicBool>,
}

/// 끝난 작업들. 까닭은 상태에 있다
pub type Ends = Vec<(u32, Stand)>;

/// 시작하기 전의 모습
#[derive(Serialize, Deserialize)]
struct Before {
    tree: Tree,
    /// 결과물의 이름과 내용. 소스를 읽을 수 없었으면 없다
    things: Option<BTreeMap<String, (String, String)>>,
}

/// AI 가 어떻게 끝났는가
enum Over {
    Reported(Option<Value>),
    Broke(String),
    Stopped,
}

struct Heard {
    over: Over,
    text: String,
    /// 답까지 받은 도구들
    used: Vec<String>,
    cost: Option<f64>,
}

/// 적힌 것에서 읽은 지금
pub struct Now {
    pub c: Contracts,
    pub records: BTreeMap<u32, Record>,
    pub shelf: Option<Shelf>,
    pub reviews: Vec<Told>,
    pub live: Option<(u32, Is)>,
}

impl Now {
    pub fn read(f: &Fence, dir: &Path) -> Result<Now, String> {
        let c = Contracts::read(f)?;
        let shelf = project::open(dir)?.ok().map(|p| Shelf::new(Input::of(&p)?, ledger::read(f)?.unwrap_or_default())).transpose()?;
        Now::with(f, c, shelf)
    }
    /// 결과물을 이미 셈했으면 그것으로
    pub fn with(f: &Fence, c: Contracts, shelf: Option<Shelf>) -> Result<Now, String> {
        let mut records = BTreeMap::new();
        for k in c.tasks.keys() {
            records.insert(*k, Record::read(f, *k)?);
        }
        // 다른 곳(Studio 나 다른 터미널)에서 일하는 중이면, 끝나지 않은 시도는 꺼진 것이 아니라 도는 것이다
        let open = records.iter().find(|r| r.1.tries.last().is_some_and(|t| t.end.is_none())).map(|r| *r.0);
        let live = open.filter(|_| busy(f)).map(|k| (k, Is::Running));
        Ok(Now { c, records, shelf, reviews: review::all(f)?, live })
    }
    pub fn sight(&self) -> Sight<'_> {
        Sight { c: &self.c, records: &self.records, shelf: self.shelf.as_ref(), reviews: &self.reviews, live: self.live }
    }
}

/// 혼자만 일하게 하는 잠금. 이 프로그램이 꺼지면 운영체제가 푼다
fn lock(f: &Fence) -> Result<Option<File>, String> {
    let at = f.folder(RUNS)?;
    // 시도의 기록과 옛 내용은 이 컴퓨터에만 둔다. .gitignore 에 적지 않은 프로젝트에서도
    if !at.join(".gitignore").exists() {
        std::fs::write(at.join(".gitignore"), "*\n").map_err(|e| format!("{RUNS}: {e}"))?;
    }
    let at = at.join("lock");
    let file = File::options().read(true).write(true).create(true).truncate(false).open(at).map_err(|e| format!("{LOCK}: {e}"))?;
    match file.try_lock() {
        Ok(()) => Ok(Some(file)),
        Err(std::fs::TryLockError::WouldBlock) => Ok(None),
        Err(std::fs::TryLockError::Error(e)) => Err(format!("{LOCK}: {e}")),
    }
}

/// 이 프로젝트에서 누가 일하고 있는가
pub fn busy(f: &Fence) -> bool {
    f.has(LOCK) && matches!(lock(f), Ok(None))
}

/// 사람이 이 작업에 해 주는 말. 다음 시도에 넘긴다
pub fn say(f: &Fence, k: u32, text: &str) -> Result<(), String> {
    let text = review::said(text)?;
    if text.is_empty() {
        return Err("할 말이 비어 있음".into());
    }
    Contracts::read(f)?.task(k)?;
    Record::say(f, k, text)
}

/// 시도 하나가 바꾼 파일을 그 전으로 되돌린다. 그 뒤에 또 바뀐 것은 두고 알린다
pub fn undo(f: &Fence, run: &str) -> Result<Vec<String>, String> {
    let Some(_lock) = lock(f)? else { return Err("일하는 중에는 되돌릴 수 없음".into()) };
    let (k, n) = run.split_once('-').and_then(|(k, n)| Some((k.parse::<u32>().ok()?, n.parse::<u32>().ok()?))).ok_or("시도의 이름은 12-1 처럼 적는다")?;
    let rec = Record::read(f, k)?;
    let t = rec.tries.iter().find(|t| t.n == n).ok_or(format!("{run} 라는 시도가 없음"))?;
    let read = |name: &str| f.text(&format!("{RUNS}/{run}/{name}"), 64 << 20).map_err(|_| format!("{run} 의 기록이 이 컴퓨터에 없어 되돌릴 수 없음"));
    let before: Before = serde_json::from_str(&read("before.json")?).map_err(|e| e.to_string())?;
    let after: Tree = serde_json::from_str(&read("after.json")?).map_err(|e| e.to_string())?;
    Ok(back(f, &before.tree, &after, &t.files))
}

/// 바뀐 것들을 되돌리고, 되돌리지 못한 것을 돌려준다
fn back(f: &Fence, before: &Tree, after: &Tree, files: &[Change]) -> Vec<String> {
    let paths: BTreeSet<&str> = files.iter().flat_map(|c| c.paths()).collect();
    paths.into_iter().filter_map(|p| tree::restore(f, before, after, p).err()).collect()
}

struct Log<'a> {
    file: Option<File>,
    text: String,
    clean: &'a Clean,
}
impl Log<'_> {
    fn put(&mut self, v: Value) {
        let mut v = self.clean.value(&v);
        v["at"] = ledger::now().into();
        let line = v.to_string() + "\n";
        if self.text.len() + line.len() <= LOG {
            // 적지 못해도 하던 일은 한다. 끝날 때 견주어 다시 적는다
            let _ = self.file.as_mut().map(|f| f.write_all(line.as_bytes()));
            self.text += &line;
        }
    }
}

/// 기록의 끝부분을 사람과 AI 가 읽기 좋게
pub fn tail(log: &str, most: usize) -> Vec<String> {
    let short = |s: &str| s.chars().take(300).collect::<String>().replace('\n', " ");
    let mut out: VecDeque<String> = VecDeque::new();
    for v in log.lines().filter_map(|l| serde_json::from_str::<Value>(l).ok()) {
        let line = match v["event"].as_str().unwrap_or("") {
            "text" => short(v["text"].as_str().unwrap_or("")),
            "tool_call" => format!("[{}] {}", v["tool"].as_str().unwrap_or("?"), short(&v["input"].to_string())),
            "tool_result" if v["ok"] == false => format!("  실패: {}", short(v["text"].as_str().unwrap_or(""))),
            "warning" | "error" => format!("! {}", short(v["text"].as_str().unwrap_or(""))),
            _ => continue,
        };
        out.push_back(line);
        if out.len() > most {
            out.pop_front();
        }
    }
    out.into()
}

impl Coordinator {
    pub fn new(dir: &Path, runtime: Arc<dyn AgentRuntime>) -> Coordinator {
        Coordinator { dir: dir.into(), runtime, model: None, seen: None, silence: Duration::from_secs(300), tell: Box::new(|_| {}), stop: Arc::default() }
    }

    /// 준비된 작업을 하나씩 한다. `only` 가 있으면 그 작업만이고, 막혔던 것도 다시 맡긴다. 할 수 있는 것이 없어질 때까지 한다
    pub fn work(&self, only: Option<u32>) -> Result<Ends, String> {
        let f = &Fence::new(&self.dir)?;
        let Some(_lock) = lock(f)? else { return Err("이 프로젝트에서 이미 다른 작업을 하는 중".into()) };
        ledger::forget_marks();
        self.close_open(f)?;
        let first = Now::read(f, &self.dir)?;
        if let Some(r) = cycle(&first.c) {
            return Err(format!("작업들이 서로 기다려서 시작할 수 없음: {}", arrows(&r)));
        }
        only.map_or(Ok(()), |k| first.c.task(k).map(|_| ()))?;
        if first.shelf.as_ref().is_some_and(|s| !s.begun()) {
            return Err("결과물 대장을 아직 쓰지 않는 프로젝트임. 만든 것을 적고 승인받을 곳이 있어야 함: `moru artifacts --begin` 이나 Studio 의 결과물 화면에서 시작한다".into());
        }
        // 맡길 때 본 것과 같은 계약으로만 한다
        let seals: BTreeMap<u32, String> = first.c.tasks.keys().filter_map(|k| Some((*k, first.c.seal(*k).ok()?))).collect();
        if let (Some(k), Some(seen)) = (only, &self.seen) {
            if seals.get(&k) != Some(seen) {
                return Err("보고 맡긴 것과 지금의 것이 다름: 그 사이에 정의나 작업이나 정책이 바뀜. 다시 보고 맡긴다".into());
            }
        }
        let mut ready: Option<Ready> = None;
        // 이번에 손댄 작업과, 이번에 더 하지 않을 작업
        let (mut rounds, mut over): (BTreeMap<u32, u32>, BTreeSet<u32>) = Default::default();
        while !self.stop.load(SeqCst) {
            let now = Now::read(f, &self.dir)?;
            let stands = now.sight().stands();
            let may = |k: &u32, s: &Stand| match s.is {
                Is::Ready | Is::Retry => only.is_none_or(|o| o == *k),
                // 막힌 것은 사람이 그 작업을 짚어 다시 맡길 때만
                Is::Blocked | Is::Skipped => only == Some(*k) && !rounds.contains_key(k) && now.c.task(*k).and_then(|t| now.c.permit(t)).is_ok() && now.records[k].tries.last().is_some(),
                _ => false,
            };
            let Some(k) = stands.iter().filter(|(k, s)| !over.contains(k) && may(k, s)).map(|(k, _)| *k).next() else { break };
            if seals.get(&k) != now.c.seal(k).ok().as_ref() {
                over.insert(k);
                self.refuse(f, k, "맡긴 뒤에 정의나 작업이나 정책이 바뀜. 다시 보고 맡긴다")?;
                continue;
            }
            let (t, permit) = (now.c.task(k)?, now.c.permit(now.c.task(k)?)?);
            // 실행기는 정말 시작할 것이 있을 때만 찾는다
            if ready.is_none() {
                ready = Some(self.runtime.available()?);
            }
            let r = ready.as_ref().unwrap();
            if r.billed && permit.limit.cost_usd == 0.0 {
                over.insert(k);
                self.refuse(f, k, &format!("{} 이(가) 쓴 만큼 돈이 나가는 로그인인데 이 작업의 비용 한도(cost_usd)가 0 임", r.name))?;
                continue;
            }
            let round = *rounds.entry(k).or_insert_with(|| now.records[&k].tries.last().map_or(1, |t| t.round + 1));
            let done = self.attempt(f, &now, t, &permit, round);
            if let Err(e) = &done {
                self.refuse(f, k, &format!("조율자가 이어 갈 수 없음: {e}"))?;
            }
            if !matches!(done, Ok(Next::Retry)) {
                over.insert(k);
            }
            tree::tidy(f, KEEP_RUNS)?;
        }
        let stands = Now::read(f, &self.dir)?.sight().stands();
        Ok(stands.into_iter().filter(|(k, _)| only.is_none_or(|o| o == *k)).collect())
    }

    /// 시작하지 못했거나 이어 가지 못한 까닭을 남긴다
    fn refuse(&self, f: &Fence, k: u32, why: &str) -> Result<(), String> {
        let mut rec = Record::read(f, k)?;
        if rec.tries.last().is_none_or(|t| t.end.is_some()) {
            let (n, round) = rec.tries.last().map_or((1, 1), |t| (t.n + 1, t.round + 1));
            rec.tries.push(fresh(n, round, last(&review::all(f)?)));
        }
        let t = rec.tries.last_mut().unwrap();
        (t.end, t.next, t.why) = (Some(End::Failed), Some(Next::Ask), vec![why.into()]);
        rec.write(f, k)
    }

    /// 지난번에 조율자가 갑자기 꺼졌으면, 끝나지 않은 시도를 닫고 그 뒤로 바뀐 것을 알린다.
    /// 그 사이에 사람이 고쳤을 수 있으므로 되돌리지는 않는다
    fn close_open(&self, f: &Fence) -> Result<(), String> {
        for k in Contracts::read(f)?.tasks.into_keys() {
            let mut rec = Record::read(f, k)?;
            let Some(t) = rec.tries.last_mut().filter(|t| t.end.is_none()) else { continue };
            let run = format!("{RUNS}/{k}-{}", t.n);
            let mut why = vec!["조율자가 끝나기 전에 꺼짐".to_string()];
            match f.text(&format!("{run}/before.json"), 64 << 20).ok().and_then(|b| serde_json::from_str::<Before>(&b).ok()) {
                Some(b) => {
                    let now = Tree::take(f, &[&run, LOCK, tree::KEPT])?;
                    let _ = f.write(&format!("{run}/after.json"), serde_json::to_string(&now).unwrap().as_bytes());
                    // 조율자가 적는 것은 뺀다
                    let ours = [format!("{TASKS}/{k}/state.json"), format!("{TASKS}/{k}/result.json"), ledger::FILE.into()];
                    t.files = b.tree.changes(&now).into_iter().filter(|c| !ours.contains(&c.path)).collect();
                    if !t.files.is_empty() {
                        why.push(format!("그 뒤로 바뀐 파일이 {}개 있음 (직접 고친 것일 수도 있으므로 그대로 둠). 되돌리려면 moru tasks --undo {k}-{}", t.files.len(), t.n));
                    }
                }
                None => why.push("시작하기 전의 모습이 남아 있지 않아 무엇이 바뀌었는지 모름".into()),
            }
            (t.end, t.next, t.why) = (Some(End::Failed), Some(Next::Ask), why);
            rec.write(f, k)?;
        }
        Ok(())
    }

    /// 시도 하나: 기준을 남기고, 맡기고, 견주고, 확인하고, 적는다
    fn attempt(&self, f: &Fence, now: &Now, t: &Task, permit: &Permit, round: u32) -> Result<Next, String> {
        let began = Instant::now();
        let a = now.c.agent(&t.role)?;
        let mut rec = now.records[&t.id].clone();
        let n = rec.tries.last().map_or(1, |t| t.n + 1);
        let (name, run) = (format!("{}-{n}", t.id), format!("{RUNS}/{}-{n}", t.id));
        let last_log = rec.tries.last().and_then(|l| f.text(&format!("{RUNS}/{}-{}/log.jsonl", t.id, l.n), LOG as u64 * 2).ok());
        let last_result = f.text(&format!("{TASKS}/{}/result.json", t.id), 16 << 20).ok().and_then(|r| serde_json::from_str::<Value>(&r).ok());
        let evidence = last_result.and_then(|r| serde_json::from_value(r["evidence"].clone()).ok()).unwrap_or_default();
        let brief = Brief { c: &now.c, a, t, p: permit, rec: &rec, shelf: now.shelf.as_ref(), reviews: &now.reviews, last: last_log.map(|l| (evidence, tail(&l, 20))) };
        let ask = brief.ask();

        let (spent, paid) = rec.round(round).fold((0.0, 0.0), |s, t| (s.0 + t.seconds, s.1 + t.cost_usd.unwrap_or(0.0)));
        let turn = rec.round(round).count() as u32 + 1;
        let time = Duration::from_secs(permit.limit.minutes as u64 * 60).saturating_sub(Duration::from_secs_f64(spent));
        let money = (permit.limit.cost_usd > 0.0).then(|| (permit.limit.cost_usd - paid).max(0.0));

        rec.tries.push(fresh(n, round, last(&now.reviews)));
        rec.write(f, t.id)?;
        let at = f.folder(&run)?;
        let skip = [run.as_str(), LOCK, tree::KEPT];
        let since = SystemTime::now();
        let before = Tree::take(f, &skip)?;
        before.keep(f)?;
        let things = now.shelf.as_ref().map(|s| s.things.iter().map(|(n, t)| (n.clone(), (t.kind.to_string(), t.hash.clone()))).collect());
        let before = Before { tree: before, things };
        f.write(&format!("{run}/before.json"), serde_json::to_string(&before).unwrap().as_bytes())?;

        let system = brief::system(a, permit);
        let order = Order {
            dir: f.root().to_path_buf(),
            run: at.clone(),
            system,
            ask,
            tools: permit.tools.clone(),
            writes: permit.writes.clone(),
            report: judge::schema(),
            model: self.model.clone(),
            cost_usd: money,
        };
        let live = Live {
            task: t.id,
            agent: a.id.clone(),
            run: name,
            is: Is::Running,
            turn,
            tries: permit.limit.tries,
            text: String::new(),
            tools: vec![],
            files: vec![],
            checks: vec![],
            cost_usd: None,
            seconds: 0,
        };
        let clean = Clean::new(&self.dir);
        let mut log = Log { file: File::options().create(true).append(true).open(at.join("log.jsonl")).ok(), text: String::new(), clean: &clean };
        log.put(json!({ "event": "ordered", "task": t.id, "agent": a.id, "round": round, "turn": turn, "tools": permit.tools, "refused": permit.refused, "writes": list(&permit.writes), "done": permit.done, "ask": order.ask }));
        let mut live = live;
        let heard = self.listen(&order, time, money, &mut log, &mut live);

        // 여기부터는 AI 가 없다
        live.is = Is::Checking;
        (self.tell)(&live);
        let after = Tree::take(f, &skip)?;
        f.write(&format!("{run}/after.json"), serde_json::to_string(&after).unwrap().as_bytes())?;
        after.keep(f)?;
        let mut sorted = guard::sort(f, permit, &before.tree, &after, since)?;
        for p in DERIVED {
            if before.tree.0.get(p) != after.0.get(p) {
                let _ = tree::restore(f, &before.tree, &after, p);
            }
        }
        drop(log.file.take());
        if f.text(&format!("{run}/log.jsonl"), LOG as u64 * 2).ok().as_ref() != Some(&log.text) {
            f.write(&format!("{run}/log.jsonl"), log.text.as_bytes())?;
            sorted.bad.push((Change { how: How::Edited, path: format!("{run}/log.jsonl"), from: None, linked: false }, "실행 기록이 바뀜. 다시 적음".into()));
        }
        log.file = File::options().append(true).open(at.join("log.jsonl")).ok();
        live.files = sorted.mine.iter().chain(sorted.bad.iter().map(|b| &b.0)).cloned().collect();
        (self.tell)(&live);

        let base = rec.tries.iter().rposition(|t| t.end == Some(End::Passed)).map_or(0, |i| i + 1);
        let base = rec
            .tries
            .get(base)
            .filter(|b| b.n != n)
            .and_then(|b| f.text(&format!("{RUNS}/{}-{}/before.json", t.id, b.n), 64 << 20).ok())
            .and_then(|b| serde_json::from_str::<Before>(&b).ok())
            .unwrap_or(before);

        let mut v = Verdict { evidence: vec![], made: vec![], why: vec![], questions: vec![], guesses: vec![], status: Status::Failed };
        let end = if !sorted.bad.is_empty() {
            v.why = sorted.bad.iter().map(|b| b.1.clone()).collect();
            v.why.push("하면 안 되는 자리가 바뀌어 이번 시도는 실패임. 저절로 다시 하지 않음 (그 사이에 직접 고친 것이면 그대로 두고 다시 맡기면 된다)".into());
            End::Violated
        } else {
            match heard.over {
                Over::Stopped => {
                    v.why.push("사람이 멈춤".into());
                    End::Cancelled
                }
                Over::Broke(why) => {
                    v.why.push(why);
                    End::Failed
                }
                Over::Reported(r) => self.verdict(f, now, t, permit, &base, r, &heard.used, &heard.text, &mut v, &mut live)?,
            }
        };
        for all in [&mut v.why, &mut v.questions, &mut v.guesses] {
            all.iter_mut().for_each(|w| *w = clean.text(w));
        }
        for e in &v.evidence {
            log.put(json!({ "event": "checked", "evidence": e }));
        }

        let seconds = began.elapsed().as_secs_f64();
        let same = rec.round(round).filter(|t| t.end.is_some()).last().is_some_and(|l| l.end == Some(end) && l.why.first().map(|w| gist(w)) == v.why.first().map(|w| gist(w)));
        let next = match end {
            End::Passed => Next::Finish,
            End::Cancelled | End::Asked | End::Violated => Next::Ask,
            End::Failed => {
                let left = turn < permit.limit.tries && seconds + spent < permit.limit.minutes as f64 * 60.0 && money.is_none_or(|m| heard.cost.unwrap_or(0.0) < m);
                if left && !same {
                    Next::Retry
                } else {
                    v.why.push(if same {
                        "같은 까닭으로 거듭 실패해서 멈춤".into()
                    } else {
                        format!("한도에 닿아 멈춤 (시도 {turn}/{}, {}분, 비용 한도 {})", permit.limit.tries, permit.limit.minutes, permit.limit.cost_usd)
                    });
                    self.last_resort(f, now, t, permit, &rec, &base, &sorted.mine, &skip, &mut v)?
                }
            }
        };
        let tr = rec.tries.last_mut().unwrap();
        tr.files = sorted.mine;
        tr.files.extend(sorted.bad.into_iter().map(|b| b.0));
        (tr.end, tr.next, tr.seconds, tr.cost_usd) = (Some(end), Some(next), seconds, heard.cost);
        (tr.why, tr.questions, tr.guesses, tr.made) = (v.why.clone(), v.questions, v.guesses, v.made.clone());
        if end == End::Passed {
            // 여기까지의 답은 이 결과를 보기 전의 것이다
            tr.reviews = last(&review::all(f)?);
        }
        let tr = tr.clone();
        let result = json!({
            "task": t.id, "agent": a.id, "run": live.run, "status": v.status, "files": tr.files, "made": tr.made, "evidence": v.evidence,
            "why": tr.why, "guesses": rec.guesses(), "questions": tr.questions,
            "seconds": (seconds * 10.0).round() / 10.0, "cost_usd": tr.cost_usd,
        });
        f.write(&format!("{TASKS}/{}/result.json", t.id), (serde_json::to_string_pretty(&result).unwrap() + "\n").as_bytes())?;
        log.put(json!({ "event": "ended", "end": end, "next": next, "why": tr.why, "files": tr.files, "made": tr.made, "seconds": seconds }));
        rec.write(f, t.id)?;
        Ok(next)
    }

    /// 실행기의 말을 듣는다. 어떻게 끝나든 돌아올 때는 꺼져 있다
    fn listen(&self, order: &Order, time: Duration, money: Option<f64>, log: &mut Log, live: &mut Live) -> Heard {
        let mut h = Heard { over: Over::Broke("보고 없이 끝남 (비정상 종료)".into()), text: String::new(), used: vec![], cost: None };
        let mut run = match self.runtime.start(order) {
            Ok(r) => r,
            Err(e) => {
                log.put(json!({ "event": "error", "text": e }));
                h.over = Over::Broke(format!("실행기를 켜지 못함: {}", log.clean.text(&e)));
                return h;
            }
        };
        let began = Instant::now();
        let (mut last, mut ended, mut calls): (Instant, Option<Instant>, BTreeMap<String, String>) = (began, None, BTreeMap::new());
        (self.tell)(live);
        loop {
            match ended {
                Some(e) if e.elapsed() > LEAVE => break,
                Some(_) => {}
                None => {
                    if let Some(o) = self.halt(began.elapsed() >= time, last.elapsed(), money.is_some_and(|m| h.cost.is_some_and(|c| c >= m))) {
                        h.over = o;
                        break;
                    }
                }
            }
            let e = match run.events.recv_timeout(Duration::from_millis(50)) {
                Ok(e) => e,
                Err(RecvTimeoutError::Timeout) => {
                    // 시계는 말이 없어도 간다
                    if live.seconds != began.elapsed().as_secs() {
                        live.seconds = began.elapsed().as_secs();
                        (self.tell)(live);
                    }
                    continue;
                }
                Err(RecvTimeoutError::Disconnected) => break,
            };
            last = Instant::now();
            if e != Event::Alive {
                log.put(serde_json::to_value(&e).unwrap());
            }
            match e {
                Event::Text { text } => {
                    live.text = log.clean.text(&text);
                    h.text = live.text.clone();
                }
                Event::ToolCall { id, tool, .. } => {
                    live.tools.push(tool.clone());
                    calls.insert(id, tool);
                }
                Event::ToolResult { id, ok: true, .. } => h.used.extend(calls.get(&id).cloned()),
                Event::Usage { cost_usd, .. } => {
                    h.cost = cost_usd.or(h.cost);
                    live.cost_usd = h.cost;
                }
                Event::Completed { text, report } => {
                    if !text.is_empty() {
                        live.text = log.clean.text(&text);
                        h.text = live.text.clone();
                    }
                    (h.over, ended) = (Over::Reported(report), Some(last));
                }
                Event::Error { text } => (h.over, ended) = (Over::Broke(log.clean.text(&text)), Some(last)),
                Event::Cancelled => (h.over, ended) = (Over::Broke("실행기가 스스로 멈춤".into()), Some(last)),
                _ => {}
            }
            (self.tell)(live);
        }
        (run.stop)();
        // 멈추는 사이에 나온 말도 남긴다
        for e in run.events.try_iter().take(1000).filter(|e| *e != Event::Alive) {
            log.put(serde_json::to_value(&e).unwrap());
        }
        h
    }

    /// 여기서 멈춰야 하는가
    fn halt(&self, late: bool, quiet: Duration, costly: bool) -> Option<Over> {
        if self.stop.load(SeqCst) {
            Some(Over::Stopped)
        } else if late {
            Some(Over::Broke("시간 한도를 넘김".into()))
        } else if quiet >= self.silence {
            Some(Over::Broke(format!("{}초 동안 아무 응답이 없음", self.silence.as_secs_f32())))
        } else if costly {
            Some(Over::Broke("비용 한도를 넘김".into()))
        } else {
            None
        }
    }

    /// 보고를 믿지 않고 직접 본다
    #[allow(clippy::too_many_arguments)]
    fn verdict(&self, f: &Fence, now: &Now, t: &Task, permit: &Permit, base: &Before, report: Option<Value>, used: &[String], text: &str, v: &mut Verdict, live: &mut Live) -> Result<End, String> {
        let a = now.c.agent(&t.role)?;
        let r: Report = match report.ok_or("보고가 없음".to_string()).and_then(|r| serde_json::from_value(r).map_err(|e| format!("보고의 꼴이 아님: {e}"))) {
            Ok(r) => r,
            Err(e) => {
                v.why.push(e);
                return Ok(End::Failed);
            }
        };
        v.evidence = claims(&r, &a.id, used);
        (v.guesses, v.questions) = (r.guesses, r.questions);
        match r.status {
            Status::Blocked if v.questions.iter().any(|q| !q.trim().is_empty()) => {
                v.why.push("사람의 답을 기다림".into());
                v.status = Status::Blocked;
                return Ok(End::Asked);
            }
            Status::Blocked => {
                v.why.push("막혔다고 하면서 무엇을 묻는지 적지 않음".into());
                return Ok(End::Failed);
            }
            Status::Failed => {
                v.why.push(format!("AI 가 하지 못했다고 함: {}", text.chars().take(1000).collect::<String>()));
                return Ok(End::Failed);
            }
            Status::Done => {}
        }
        let tree = Tree::take(f, &[RUNS])?;
        let gone: Vec<String> = r.files.iter().map(|p| self.plain(f, p)).filter(|p| fence::parts(p).is_err() || !tree.0.contains_key(p)).collect();
        if !gone.is_empty() {
            v.why.push(format!("만들었다고 보고한 파일이 없음: {}", gone.join(", ")));
            return Ok(End::Failed);
        }
        let p = match project::open(&self.dir)? {
            Ok(p) => p,
            Err(ds) => {
                v.why.push(format!("소스에 오류가 있음:{}", diags(&ds[..ds.len().min(5)])));
                return Ok(End::Failed);
            }
        };
        let shelf = Shelf::new(Input::of(&p)?, ledger::read(f)?.unwrap_or_default())?;
        // 이 작업이 만든 것: 시작하기 전과 내용이 다르고, 쓸 수 있는 자리에 있는 것
        let old = base.things.as_ref();
        let changed: BTreeSet<String> = base.tree.changes(&tree).iter().flat_map(|c| c.paths().map(String::from).collect::<Vec<_>>()).collect();
        let made: Vec<String> =
            shelf.things.iter().filter(|(n, x)| old.is_none_or(|o| o.get(*n).is_none_or(|w| w.1 != x.hash)) && changed.contains(&x.file) && permit.holds(&x.file)).map(|x| x.0.clone()).collect();
        if made.is_empty() {
            v.why.push("만들거나 고친 결과물이 없음".into());
            return Ok(End::Failed);
        }
        for n in &made {
            let x = &shelf.things[n];
            if !a.makes.iter().any(|m| m.kind == x.kind && m.at.holds(&x.file)) {
                v.why.push(format!("만들기로 하지 않은 것을 만들거나 고침: {n} ({}, {})", x.kind, x.file));
            }
        }
        for (n, (kind, _)) in old.into_iter().flatten().filter(|(n, _)| !shelf.things.contains_key(*n)) {
            if !a.makes(kind) {
                v.why.push(format!("맡지 않은 것을 없앰: {n} ({kind})"));
            }
        }
        if !v.why.is_empty() {
            return Ok(End::Failed);
        }
        let mut scene = Scene { p: &p, f, shelf: &shelf, now: &tree, made: &made, full: None };
        let mut full = None;
        for c in &permit.done {
            v.evidence.extend(scene.judge(c));
            full = full.or(scene.full.as_ref().map(|v| v.ok()));
            live.checks = v.evidence.clone();
            (self.tell)(live);
        }
        // 대장에 적는 것은 조율자다. 만든 이도 AI 의 말이 아니라 맡긴 것으로 적는다
        let (shelf, found) = registry::record(&p, full, Some(json!({ "agent": a.id, "task": t.id })))?;
        for n in &made {
            let r = found.get(n).cloned().unwrap_or(Err("검수하지 않음".into()));
            let detail = r.clone().err().unwrap_or_default();
            v.evidence.push(Evidence { kind: judge::Kind::Ran, what: format!("결과물 검수: {n}"), ok: Some(r.is_ok()), by: "moru".into(), detail, claimed: None });
        }
        live.checks = v.evidence.clone();
        (self.tell)(live);
        v.why.extend(v.evidence.iter().filter(|e| e.ok == Some(false)).map(|e| format!("{}: {}", e.what, e.detail.trim())));
        if !v.why.is_empty() {
            return Ok(End::Failed);
        }
        v.made = made
            .iter()
            .map(|n| {
                let (x, e) = (&shelf.things[n], shelf.entry(n));
                let approved = shelf.states[n].approved == Some(true) || x.kind == "spec" && self.locked(&p);
                let waits = !approved && permit.waits(x.kind, e.is_none_or(|e| e.approved.is_empty()));
                Made { name: n.clone(), kind: x.kind.into(), hash: x.hash.clone(), version: e.map_or(0, |e| e.version), waits }
            })
            .collect();
        v.status = Status::Done;
        Ok(End::Passed)
    }

    fn locked(&self, p: &project::Project) -> bool {
        matches!(p.lock(), project::Lock::Same)
    }

    /// AI 는 경로를 여러 꼴로 적는다
    fn plain(&self, f: &Fence, path: &str) -> String {
        let p = path.trim().replace('\\', "/");
        let root = f.root().display().to_string().trim_start_matches(r"\\?\").replace('\\', "/") + "/";
        let p = if p.to_lowercase().starts_with(&root.to_lowercase()) { p.get(root.len()..).unwrap_or(&p).to_string() } else { p };
        p.strip_prefix("./").unwrap_or(&p).to_string()
    }

    /// 더 해 볼 수 없을 때. 건너뛰어도 되면 한 일을 되돌리고 건너뛴다. 아니면 사람에게 보인다.
    /// 소스가 읽히지 않는 채로 두면 상관없는 다른 작업까지 멈추므로, 그때는 되돌린다
    #[allow(clippy::too_many_arguments)]
    fn last_resort(&self, f: &Fence, now: &Now, t: &Task, permit: &Permit, rec: &Record, base: &Before, mine: &[Change], skip: &[&str], v: &mut Verdict) -> Result<Next, String> {
        let skips = permit.then == Then::Skip;
        let may = if skips { now.sight().may_skip(t.id) } else { Ok(()) };
        let broken = base.things.is_some() && project::open(&self.dir)?.is_err();
        if let Err(e) = &may {
            v.why.push(e.clone());
        }
        if !broken && (!skips || may.is_err()) {
            return Ok(Next::Ask);
        }
        // 이번에 이 작업이 바꾼 것만 되돌린다
        let from = rec.tries.iter().rposition(|t| t.end == Some(End::Passed)).map_or(0, |i| i + 1);
        let files: Vec<Change> = rec.tries[from..].iter().flat_map(|t| &t.files).chain(mine).filter(|c| c.paths().all(|p| permit.holds(p))).cloned().collect();
        let left = back(f, &base.tree, &Tree::take(f, skip)?, &files);
        v.why.push(if left.is_empty() { format!("고친 것을 되돌림 (내용은 {} 에 남음)", tree::KEPT) } else { format!("되돌리지 못한 것: {}", left.join(", ")) });
        Ok(if skips && may.is_ok() && left.is_empty() { Next::Skip } else { Next::Ask })
    }
}

/// 확인한 것
struct Verdict {
    status: Status,
    evidence: Vec<Evidence>,
    made: Vec<Made>,
    why: Vec<String>,
    questions: Vec<String>,
    guesses: Vec<String>,
}

fn fresh(n: u32, round: u32, reviews: u32) -> Try {
    Try { n, round, began: ledger::now(), end: None, next: None, why: vec![], questions: vec![], guesses: vec![], files: vec![], made: vec![], seconds: 0.0, cost_usd: None, reviews }
}
fn last(all: &[Told]) -> u32 {
    all.last().map_or(0, |r| r.0)
}
