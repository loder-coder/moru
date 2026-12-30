//! 프로젝트 하나의 검수: 읽기 → 증명 → 실행 확인 → 의도 추적 → 명세 잠금 → 판정.

use crate::approval::Change;
use crate::code::{compile, Code};
use crate::diag::{Diag, Loc, Sources};
use crate::fence::Fence;
use crate::ir::*;
use crate::sim::{self, Trace};
use crate::vc::{self, Obl, Status};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

#[derive(Clone)]
pub struct Project {
    pub dir: PathBuf,
    pub src: Sources,
    pub p: Program,
    pub art: crate::check::Art,
}

/// 소스 파일 하나의 크기
const SOURCE: u64 = 4 << 20;

/// 소스와 명세의 파일들: (이름, 글, 명세인가)
pub fn files(f: &Fence) -> Result<Vec<(String, String, bool)>, String> {
    let mut v = vec![];
    for (sub, spec) in [("src", false), ("spec", true)] {
        for n in f.list(sub, ".moru")? {
            let name = format!("{sub}/{n}");
            let text = f.text(&name, SOURCE)?;
            v.push((name, text, spec));
        }
    }
    Ok(v)
}

pub fn open(dir: &Path) -> Result<Result<Project, Vec<Diag>>, String> {
    let src = dir.join("src");
    if let Err(e) = std::fs::read_dir(&src) {
        return Err(format!("{}: {e}\nmoru 프로젝트가 아닙니다. `moru new 이름` 으로 만드세요.", src.display()));
    }
    let f = Fence::new(dir)?;
    let art = crate::picture::folder(&f)?;
    Ok(made(dir, &files(&f)?, art))
}

/// 디스크에 없는 내용으로 프로젝트를 만든다: 옛 판이나 후보를 넣어 볼 때. 파일은 (이름, 글, 명세인가)
pub fn made(dir: &Path, files: &[(String, String, bool)], art: crate::check::Art) -> Result<Project, Vec<Diag>> {
    let (src, p) = crate::check::load(files, &art);
    p.map(|p| Project { dir: dir.into(), src, p, art })
}

/// 입력 기록 하나의 크기
const TRACE: u64 = 64 << 20;

// ── 명세 잠금 ──

pub enum Lock {
    None,
    Same,
    Changed(Vec<String>),
}

/// 기록 파일의 글: 씨앗 한 줄, 입력 한 줄
pub fn record(t: &Trace) -> String {
    format!("seed {}\n{}\n", t.seed, t.show())
}

/// 디스크의 spec.lock. 없으면 None
pub(crate) fn lock_bytes(dir: &Path) -> Result<Option<Vec<u8>>, String> {
    let f = Fence::new(dir)?;
    if f.has("spec.lock") {
        f.read("spec.lock", SOURCE).map(Some)
    } else {
        Ok(None)
    }
}

/// 승인 대상 전체의 해시. 띄어쓰기를 고르게 한 JSON 으로 낸다
pub(crate) fn contract_hash(c: &BTreeMap<String, String>) -> String {
    crate::sha::sha256(serde_json::to_string(c).unwrap().as_bytes())
}

impl Project {
    /// 승인 대상: 의도, 규칙 문장, 규칙이 쓰는 이름들의 뜻, 그리고 증명 없이 믿는 것.
    /// 상수 하나만 고쳐도 규칙의 뜻이 달라지고, assume 하나면 무엇이든 증명되므로 함께 잠근다.
    pub(crate) fn contract(&self) -> BTreeMap<String, String> {
        let p = &self.p;
        let mut m = BTreeMap::new();
        for i in &p.intents {
            m.insert(format!("intent {}", i.id), format!("{}{}", i.text, if i.manual { " (사람 확인)" } else { "" }));
        }
        p.rules.iter().for_each(|r| drop(m.insert(format!("rule {}", r.name), r.text.clone())));
        p.goals.iter().for_each(|r| drop(m.insert(format!("goal {}", r.name), r.text.clone())));
        p.scenarios.iter().for_each(|r| drop(m.insert(format!("scenario {}", r.name), r.text.clone())));
        p.vocab.iter().for_each(|(k, v)| drop(m.insert(format!("뜻 {k}"), v.clone())));
        for (l, why) in self.axioms() {
            let line = self.src.texts[l.file as usize].lines().nth(l.line as usize - 1).unwrap_or("").trim();
            m.insert(format!("증명 없이 믿음 `{line}`"), why);
        }
        m
    }

    pub(crate) fn contract_hash(&self) -> String {
        contract_hash(&self.contract())
    }

    /// 승인된 명세. 없거나 읽을 수 없으면 None
    pub(crate) fn locked(&self) -> Option<BTreeMap<String, String>> {
        let s = Fence::new(&self.dir).and_then(|f| f.text("spec.lock", SOURCE)).ok()?;
        Some(serde_json::from_str(&s).unwrap_or_default())
    }

    /// 승인된 명세(spec.lock 의 내용)와 다른 곳들
    pub(crate) fn changes(&self, lock: Option<&[u8]>) -> Vec<Change> {
        let old: BTreeMap<String, String> = lock.and_then(|b| serde_json::from_slice(b).ok()).unwrap_or_default();
        let new = self.contract();
        let mut d: Vec<Change> = new.iter().filter(|(k, v)| old.get(*k) != Some(v)).map(|(k, v)| Change { what: k.clone(), old: old.get(k).cloned(), new: Some(v.clone()) }).collect();
        d.extend(old.into_iter().filter(|o| !new.contains_key(&o.0)).map(|(k, v)| Change { what: k, old: Some(v), new: None }));
        d
    }

    pub fn lock(&self) -> Lock {
        let Ok(s) = Fence::new(&self.dir).and_then(|f| f.text("spec.lock", SOURCE)) else { return Lock::None };
        let d = self.changes(Some(s.as_bytes()));
        if d.is_empty() {
            Lock::Same
        } else {
            Lock::Changed(d.iter().map(|c| c.to_string()).collect())
        }
    }

    pub fn accept(&self) -> Result<(), String> {
        let s = serde_json::to_string_pretty(&self.contract()).unwrap() + "\n";
        let f = Fence::new(&self.dir)?;
        crate::ledger::by_person(&f, "spec.lock", s.as_bytes());
        f.write("spec.lock", s.as_bytes())
    }

    pub fn trace(&self, goal: &str) -> Option<Trace> {
        let s = Fence::new(&self.dir).ok()?.text(&format!("proof/{goal}.trace"), TRACE).ok()?;
        let (seed, rest) = s.split_once('\n')?;
        Trace::parse(seed.strip_prefix("seed ")?.trim().parse().ok()?, rest.trim()).ok()
    }

    pub fn save_trace(&self, goal: &str, t: &Trace) -> Result<(), String> {
        Fence::new(&self.dir)?.write(&format!("proof/{goal}.trace"), record(t).as_bytes())
    }

    /// 모든 assume: 증명 없이 믿는 것
    pub fn axioms(&self) -> Vec<(Loc, String)> {
        let mut v = vec![];
        let p = &self.p;
        let bodies = p.systems.iter().map(|s| &s.body).chain(p.actions.iter().map(|a| &a.body)).chain([&p.start, &p.draw]);
        bodies.for_each(|b| {
            stmts(&b.stmts, &mut |s| {
                if let S::Assume(_, why) = &s.k {
                    v.push((s.loc, why.clone()));
                }
            })
        });
        v
    }
}

// ── 판정 ──

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Level {
    /// 증명과 시나리오만 (개발 중)
    Fast,
    Full,
}

pub struct Verdict {
    pub status: &'static str,
    pub errors: Vec<Diag>,
    pub warnings: Vec<Diag>,
    pub obls: Vec<Obl>,
    pub goals: Vec<(String, Option<u32>, bool)>,
    pub scenarios: Vec<(String, bool, u32)>,
    pub fuzz_ticks: u64,
    pub worst: u64,
    /// (의도, 검증 수단들, 상태)
    pub intents: Vec<(String, Vec<String>, &'static str)>,
    pub locked: &'static str,
    pub changes: Vec<String>,
    pub axioms: Vec<(String, String)>,
    pub seconds: f64,
}

impl Verdict {
    pub fn ok(&self) -> bool {
        self.status.starts_with("VERIFIED")
    }
    pub fn proved(&self) -> usize {
        self.obls.iter().filter(|o| o.ok()).count()
    }
}

pub const TRUSTED: &[&str] = &[
    "src/kernel.rs — 증명서 검사기 (작고 독립적, 증명기는 신뢰하지 않음)",
    "src/vc.rs, src/check.rs — 코드를 증명 의무로 옮기는 과정 (퍼징으로 시험할 뿐 증명되지 않음)",
    "src/code.rs, src/vm.rs — 바이트코드 생성과 실행 (같은 방법으로 시험)",
    "Rust 컴파일러, 운영체제, 그래픽·소리 장치",
];

/// 틱당 이보다 많은 명령은 60fps가 어려울 수 있다
const BUDGET: u64 = 3_000_000;

/// 목표 하나를 찾는 시간. 컴퓨터가 바쁘면 같은 시간에 덜 찾는다. 찾은 기록은 저장되어 다음부터는 바로 확인한다
const SEARCH: Duration = Duration::from_secs(30);

pub fn verify(pr: &Project, level: Level) -> Verdict {
    let t0 = Instant::now();
    let p = &pr.p;
    let obls = vc::verify_all(p);
    let c: Code = compile(p, true);
    let mut errors: Vec<Diag> = vec![];
    let mut warnings = vec![];
    let mut seen = vec![false; p.rules.len()];
    let mut found = vec![];

    let mut scenarios = vec![];
    for (i, s) in p.scenarios.iter().enumerate() {
        let r = sim::scenario(p, &c, i, &mut seen);
        scenarios.push((s.name.clone(), r.error.is_none(), r.ticks));
        errors.extend(r.error);
        found.extend(r.found);
    }
    let mut fuzz_ticks = 0;
    if level == Level::Full || obls.iter().any(|o| !o.ok()) {
        let (f, n) = sim::fuzz(p, &c, if level == Level::Full { 60 } else { 24 }, 3000, &mut seen);
        found.extend(f);
        fuzz_ticks = n;
    }
    let mut goals = vec![];
    if level == Level::Full {
        for (g, d) in p.goals.iter().enumerate() {
            let old = pr.trace(&d.name);
            if let Some(n) = old.as_ref().and_then(|t| sim::replay(&c, g, d.within, t, &mut seen)) {
                goals.push((d.name.clone(), Some(n), true));
                continue;
            }
            let threads = std::thread::available_parallelism().map_or(4, |n| n.get()) as u64;
            let effort = sim::Effort { time: SEARCH, ticks: u64::MAX, threads };
            let r = sim::search(p, &c, g, effort, old.as_ref());
            let stopped = r.broken.is_some();
            found.extend(r.broken);
            // 찾은 기록도 검사기(replay)를 통과해야 증거다
            match r.trace.and_then(|t| sim::replay(&c, g, d.within, &t, &mut seen).map(|n| (n, t))) {
                Some((n, t)) => {
                    let _ = pr.save_trace(&d.name, &t);
                    goals.push((d.name.clone(), Some(n), false));
                }
                None => {
                    goals.push((d.name.clone(), None, false));
                    let m = if stopped {
                        format!("goal `{}`: 탐색이 다른 위반에 막혀 멈춤. 그 위반부터 고친다", d.name)
                    } else {
                        let near = r.near.map_or(String::new(), |(a, b)| format!(", toward 는 {a} 에서 시작해 {b} 까지 감"));
                        format!("goal `{}`: {}틱 안에 닿는 입력을 {}초 동안 찾지 못함 ({}틱 탐색{near})", d.name, d.within, SEARCH.as_secs(), r.ticks)
                    };
                    errors.push(Diag::new("G01", d.loc, m).hint(crate::help::hint("G01")));
                }
            }
        }
    }

    // 정적 실패에 실제 재현을 붙인다
    let mut used = vec![false; found.len()];
    for o in obls.iter().filter(|o| !o.ok()) {
        let mut d = o.diag();
        for (f, u) in found.iter().zip(&mut used) {
            if sim::same_place(o, &f.v) {
                *u = true;
                d.reproduced = Some(f.json());
                break;
            }
        }
        if d.reproduced.is_none() && matches!(o.status, Status::Failed) {
            d.context = d.context.map(|c| format!("{c} — 무작위 실행에서는 재현되지 않음. 반례의 상태가 실제로 불가능하다면 그것을 막는 always 규칙이 빠진 것"));
        }
        errors.push(d);
    }
    // 증명이 전부 통과했는데 실행이 깨졌다면 검증기가 틀린 것이다
    let sound = obls.iter().all(|o| o.ok());
    for (f, u) in found.iter().zip(used) {
        if u {
            continue;
        }
        let code = if f.v.code == "A01" {
            "A01"
        } else if sound {
            "X01"
        } else {
            continue; // 다른 실패의 여파일 수 있다
        };
        let mut d = Diag::new(code, f.v.loc, f.v.what.clone()).hint(crate::help::hint(code));
        d.reproduced = Some(f.json());
        errors.push(d);
    }
    if level == Level::Full && errors.is_empty() {
        for (r, s) in p.rules.iter().zip(&seen) {
            if !s {
                let m = format!("규칙 `{}` 의 전제가 실행에서 한 번도 참이 아니었음", r.name);
                warnings.push(Diag::new("W01", r.loc, m).hint(crate::help::hint("W01")));
            }
        }
    }
    if c.worst > BUDGET {
        let m = format!("틱당 최악 {} 명령 (권장 {BUDGET} 이하)", c.worst);
        warnings.push(Diag::new("W02", Loc::default(), m).hint(crate::help::hint("W02")));
    }

    // 의도 추적
    let mut intents = vec![];
    for i in &p.intents {
        let mut by = vec![];
        let has = |v: &Vec<String>| v.contains(&i.id);
        by.extend(p.rules.iter().filter(|r| has(&r.intents)).map(|r| format!("rule {}", r.name)));
        by.extend(p.goals.iter().filter(|r| has(&r.intents)).map(|r| format!("goal {}", r.name)));
        by.extend(p.scenarios.iter().filter(|r| has(&r.intents)).map(|r| format!("scenario {}", r.name)));
        let bad_rule = |n: &str| obls.iter().any(|o| !o.ok() && o.rule.as_deref() == Some(n));
        let broken = by.iter().any(|b| match b.split_once(' ').unwrap() {
            ("rule", n) => bad_rule(n),
            ("goal", n) => goals.iter().any(|g| g.0 == n && g.1.is_none()),
            (_, n) => scenarios.iter().any(|s| s.0 == n && !s.1),
        });
        let state = if broken {
            "실패"
        } else if i.manual {
            "사람 확인"
        } else if by.is_empty() {
            errors.push(Diag::new("I01", i.loc, format!("intent {} 을(를) 검증하는 것이 없음: \"{}\"", i.id, i.text)).hint(crate::help::hint("I01")));
            "빠짐"
        } else {
            "검증됨"
        };
        intents.push((i.id.clone(), by, state));
    }

    let (locked, changes) = match pr.lock() {
        Lock::None => ("미승인", vec![]),
        Lock::Same => ("승인됨", vec![]),
        Lock::Changed(d) => {
            warnings.push(Diag::new("L01", Loc::default(), format!("승인된 명세와 다름 ({}곳)", d.len())).hint(crate::help::hint("L01")));
            ("승인 뒤 바뀜", d)
        }
    };
    let axioms: Vec<_> = pr.axioms().into_iter().map(|(l, w)| (pr.src.at(l), w)).collect();
    let status = if !errors.is_empty() || !sound {
        "FAILED"
    } else if level == Level::Fast {
        "PARTIAL"
    } else if axioms.is_empty() {
        "VERIFIED"
    } else {
        "VERIFIED_WITH_ASSUMPTIONS"
    };
    errors.iter_mut().chain(&mut warnings).for_each(|d| pr.src.fill(d));
    Verdict { status, errors, warnings, obls, goals, scenarios, fuzz_ticks, worst: c.worst, intents, locked, changes, axioms, seconds: t0.elapsed().as_secs_f64() }
}

impl Verdict {
    pub fn json(&self, p: &Program) -> Value {
        json!({
            "status": self.status,
            "errors": self.errors,
            "warnings": self.warnings,
            "proof": {
                "obligations": self.obls.len(),
                "proved": self.proved(),
                "certificate_nodes": self.obls.iter().map(|o| if let Status::Proved { nodes } = o.status { nodes } else { 0 }).sum::<usize>(),
            },
            "scenarios": self.scenarios.iter().map(|s| json!({ "name": s.0, "ok": s.1, "ticks": s.2 })).collect::<Vec<_>>(),
            "goals": self.goals.iter().map(|g| json!({ "name": g.0, "reached_at": g.1, "from_saved_witness": g.2 })).collect::<Vec<_>>(),
            "fuzz_ticks": self.fuzz_ticks,
            "worst_ops_per_tick": self.worst,
            "intents": self.intents.iter().zip(&p.intents).map(|(i, d)| json!({ "id": i.0, "text": d.text, "by": i.1, "state": i.2 })).collect::<Vec<_>>(),
            "axioms": self.axioms.iter().map(|a| json!({ "at": a.0, "why": a.1 })).collect::<Vec<_>>(),
            "spec": { "state": self.locked, "changes": self.changes },
            "trusted": TRUSTED,
            "seconds": (self.seconds * 100.0).round() / 100.0,
        })
    }

    pub fn text(&self, p: &Program) -> String {
        let mut s = format!("{} — {}\n", p.title, self.status);
        let mut line = |k: &str, v: String| s += &format!("  {k}  {v}\n");
        line("증명", format!("{}/{} 의무", self.proved(), self.obls.len()));
        let good = self.scenarios.iter().filter(|x| x.1).count();
        line("실행", format!("시나리오 {good}/{}, 퍼징 {}틱", self.scenarios.len(), self.fuzz_ticks));
        for (n, at, old) in &self.goals {
            line(
                "목표",
                match at {
                    Some(t) => format!("{n}: {t}틱에 도달{}", if *old { " (저장된 증거 재확인)" } else { "" }),
                    None => format!("{n}: 도달 못 함"),
                },
            );
        }
        line("속도", format!("틱당 최악 {} 명령", self.worst));
        for (id, by, st) in &self.intents {
            line("의도", format!("[{st}] {id}{}", if by.is_empty() { String::new() } else { format!(" ← {}", by.join(", ")) }));
        }
        line("공리", if self.axioms.is_empty() { "없음".into() } else { self.axioms.iter().map(|a| format!("{} \"{}\"", a.0, a.1)).collect::<Vec<_>>().join("; ") });
        line("명세", self.locked.to_string());
        self.changes.iter().for_each(|c| line("    ", c.clone()));
        line("시간", format!("{:.1}초", self.seconds));
        s + &diags(&self.errors) + &diags(&self.warnings)
    }

    /// 사람이 읽는 검수 보고서
    pub fn report(&self, p: &Program) -> String {
        let mut s = format!("# {} 검수 보고서\n\n판정: **{}**\n\n", p.title, self.status);
        s += "코드(src/)는 읽지 않아도 됩니다. 아래 의도와 규칙이 원하는 게임과 맞는지만 확인하면 됩니다.\n\n## 의도와 검증 수단\n\n";
        for ((_, by, st), d) in self.intents.iter().zip(&p.intents) {
            s += &format!("- **{}** — {st}\n", d.text);
            for b in by {
                let (k, n) = b.split_once(' ').unwrap();
                let t = match k {
                    "rule" => p.rules.iter().find(|r| r.name == n).map(|r| (&r.text, "모든 입력과 모든 시점에 대해 증명")),
                    "goal" => p.goals.iter().find(|r| r.name == n).map(|r| (&r.text, "실제 입력 기록으로 확인")),
                    _ => p.scenarios.iter().find(|r| r.name == n).map(|r| (&r.text, "정해진 입력으로 확인")),
                };
                if let Some((t, how)) = t {
                    if t.contains('\n') {
                        s += &format!("  - {how}\n\n    ```moru\n    {}\n    ```\n", t.replace('\n', "\n    "));
                    } else {
                        s += &format!("  - `{t}` ({how})\n");
                    }
                }
            }
        }
        s += "\n## 규칙에 쓰인 이름의 뜻\n\n";
        p.vocab.iter().for_each(|(k, v)| s += &format!("- `{k}`: `{v}`\n"));
        s += "\n## 증명 없이 믿는 것\n\n";
        if self.axioms.is_empty() {
            s += "- 게임 코드에는 없음\n";
        }
        self.axioms.iter().for_each(|a| s += &format!("- **{}**: {}\n", a.0, a.1));
        TRUSTED.iter().for_each(|t| s += &format!("- {t}\n"));
        s += "\n## 숫자\n\n";
        s += &format!("- 증명 의무 {}개 중 {}개 통과\n- 퍼징 {}틱\n- 틱당 최악 실행량 {} 명령\n", self.obls.len(), self.proved(), self.fuzz_ticks, self.worst);
        for (n, at, _) in &self.goals {
            if let Some(t) = at {
                s += &format!("- 목표 `{n}`: {t}틱에 도달 (`moru run --replay {n}` 으로 볼 수 있음)\n");
            }
        }
        s += &format!("- 명세 상태: {}\n", self.locked);
        s
    }

    pub fn save(&self, pr: &Project) -> Result<(), String> {
        let f = Fence::new(&pr.dir)?;
        f.write("proof/verdict.json", (serde_json::to_string_pretty(&self.json(&pr.p)).unwrap() + "\n").as_bytes())?;
        f.write("proof/REPORT.md", self.report(&pr.p).as_bytes())
    }
}

pub fn diags(v: &[Diag]) -> String {
    let mut s = String::new();
    for d in v {
        s += &format!("\n{} {} {}\n", d.code, d.at, d.message);
        let mut line = |k: &str, v: String| s += &format!("    {k}: {v}\n");
        if !d.source.is_empty() {
            line("코드", d.source.clone());
        }
        if let Some(c) = &d.context {
            line("위치", c.clone());
        }
        if let Some(c) = &d.counterexample {
            line("반례", c.to_string());
        }
        if let Some(c) = &d.reproduced {
            line("재현", c.to_string());
        }
        if !d.hint.is_empty() {
            line("방향", d.hint.clone());
        }
    }
    s
}
