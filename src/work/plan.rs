//! 작업들의 순서와 상태. 적힌 것(계약, 시도의 기록, 대장, 사람의 답)에서 셈할 뿐, 상태를 따로 적지 않는다.
//!
//! 기대는 것은 둘로 안다: 작업의 `after`, 그리고 정의의 `needs` 와 다른 정의의 `makes` 가 같은 종류인가. 역할의 이름은 보지 않는다.

use super::contract::{ring, Contracts, Need, Task, TASKS};
use super::tree::Change;
use crate::fence::Fence;
use crate::ledger;
use crate::registry::Shelf;
use crate::review::{self, Answer, Told};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Is {
    /// 앞의 작업이나 승인을 기다린다
    Waiting,
    Ready,
    Running,
    /// AI 는 끝났고 조율자가 확인하는 중
    Checking,
    Done,
    /// 기계의 확인은 통과했고 사람의 승인만 남았다
    ApprovalRequired,
    /// 실패했거나 사람이 고쳐 달라고 해서 다시 할 차례
    Retry,
    /// 사람이 보아야 한다
    Blocked,
    /// 없어도 되는 작업이라 건너뛰었다
    Skipped,
}

impl Is {
    pub fn word(self) -> &'static str {
        match self {
            Is::Waiting => "기다림",
            Is::Ready => "준비됨",
            Is::Running => "하는 중",
            Is::Checking => "확인하는 중",
            Is::Done => "끝남",
            Is::ApprovalRequired => "승인 필요",
            Is::Retry => "다시 해야 함",
            Is::Blocked => "막힘",
            Is::Skipped => "건너뜀",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Stand {
    pub is: Is,
    pub why: Vec<String>,
    /// 끝나기를 기다리는 작업들
    pub on: Vec<u32>,
}

/// 시도 하나가 어떻게 끝났는가
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum End {
    Passed,
    Failed,
    /// AI 가 사람에게 물었다
    Asked,
    /// 쓰면 안 되는 곳을 건드렸다
    Violated,
    Cancelled,
}

/// 그래서 다음은
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Next {
    Finish,
    Retry,
    Ask,
    Skip,
}

/// 만든 결과물
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Made {
    pub name: String,
    pub kind: String,
    pub hash: String,
    pub version: u64,
    /// 사람의 승인을 기다린다
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub waits: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Try {
    pub n: u32,
    /// 몇 번째로 맡긴 것인가. 한도는 맡길 때마다 새로 센다
    pub round: u32,
    pub began: String,
    /// 없으면 끝나기 전에 조율자가 꺼진 것이다
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end: Option<End>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next: Option<Next>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub why: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub questions: Vec<String>,
    /// AI 가 짐작으로 정했거나 시킨 것과 다르게 했다고 한 것. 기계는 이것이 맞는지 모른다
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub guesses: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<Change>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub made: Vec<Made>,
    #[serde(default)]
    pub seconds: f64,
    /// 정가로 친 값
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cost_usd: Option<f64>,
    /// 끝났을 때까지의 마지막 답의 번호. 이보다 뒤의 답은 이 결과를 보고 한 것이다
    #[serde(default)]
    pub reviews: u32,
}

/// 같은 까닭인지 견줄 때 쓰는 글. 목표는 시간으로 끊어 찾으므로 몇 틱을 보았는지는 할 때마다 다르다. 그것만 다르면 같은 까닭이다
pub fn gist(why: &str) -> String {
    let parts: Vec<&str> = why.split("틱 탐색").collect();
    let (end, heads) = parts.split_last().unwrap();
    heads.iter().map(|h| h.trim_end_matches(|c: char| c.is_ascii_digit()).to_string() + "틱 탐색").collect::<String>() + end
}

/// `.moru/tasks/<id>/state.json`: 이 작업에 일어난 일
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Record {
    pub tries: Vec<Try>,
    /// 사람이 이 작업에 해 준 말. 다음 시도에 넘긴다. 조율자의 기록과 섞이지 않게 `said.json` 에 따로 둔다
    #[serde(skip)]
    pub said: Vec<String>,
}

pub fn path(k: u32) -> String {
    format!("{TASKS}/{k}/state.json")
}

/// 있으면 읽고, 없으면 빈 것
fn load<T: serde::de::DeserializeOwned + Default>(f: &Fence, path: &str) -> Result<T, String> {
    if !f.has(path) {
        return Ok(T::default());
    }
    serde_json::from_str(&f.text(path, 16 << 20)?).map_err(|e| format!("{path} 를 읽을 수 없음: {e}"))
}

impl Record {
    /// 지금의 결과에 들어 있는 짐작 전부. 앞의 실패한 시도에서 정한 것도 파일에 그대로 남아 있다
    pub fn guesses(&self) -> Vec<&str> {
        let old = self.tries.len().saturating_sub(1);
        let from = self.tries[..old].iter().rposition(|t| t.end == Some(End::Passed)).map_or(0, |i| i + 1);
        let mut all: Vec<&str> = vec![];
        for g in self.tries[from..].iter().flat_map(|t| &t.guesses).filter(|g| !g.trim().is_empty()) {
            if !all.contains(&g.as_str()) {
                all.push(g);
            }
        }
        all
    }

    pub fn read(f: &Fence, k: u32) -> Result<Record, String> {
        Ok(Record { said: load(f, &format!("{TASKS}/{k}/said.json"))?, ..load(f, &path(k))? })
    }
    /// 사람의 말을 더한다. 일하는 중에 적어도 다음 시도에 간다
    pub fn say(f: &Fence, k: u32, text: String) -> Result<(), String> {
        let path = format!("{TASKS}/{k}/said.json");
        let mut said: Vec<String> = load(f, &path)?;
        said.push(text);
        let text = serde_json::to_string_pretty(&said).unwrap() + "\n";
        ledger::by_person(f, &path, text.as_bytes());
        f.write(&path, text.as_bytes())
    }
    pub fn write(&self, f: &Fence, k: u32) -> Result<(), String> {
        f.write(&path(k), (serde_json::to_string_pretty(self).unwrap() + "\n").as_bytes())
    }
    /// 이번에 맡긴 뒤로의 시도들
    pub fn round(&self, r: u32) -> impl Iterator<Item = &Try> {
        self.tries.iter().filter(move |t| t.round == r)
    }
}

/// 이 작업이 기다려야 하는 다른 작업들과 까닭
pub fn on(c: &Contracts, t: &Task) -> BTreeMap<u32, String> {
    let mut v: BTreeMap<u32, String> = t.after.iter().map(|k| (*k, "after".to_string())).collect();
    let Ok(a) = c.agent(&t.role) else { return v };
    for (k, u) in c.tasks.iter().filter_map(|(k, u)| Some((k, u.as_ref().ok()?))).filter(|(k, _)| **k != t.id) {
        if let Some(n) = a.needs.iter().find(|n| can_make(c, u, &n.kind)) {
            v.entry(*k).or_insert(n.kind.clone());
        }
    }
    v
}

/// 이 작업이 이 종류를 만들 수 있는가
fn can_make(c: &Contracts, t: &Task, kind: &str) -> bool {
    c.agent(&t.role).is_ok_and(|a| a.makes.iter().any(|m| m.kind == kind && t.writes.iter().any(|w| w.meets(&m.at))))
}

/// 서로 기대어 도는 길. 있으면 아무것도 시작하지 않는다
pub fn cycle(c: &Contracts) -> Option<Vec<u32>> {
    let next: BTreeMap<u32, BTreeSet<u32>> = c.tasks.iter().filter_map(|(k, t)| Some((*k, on(c, t.as_ref().ok()?).into_keys().collect()))).collect();
    ring(&next).into_iter().next()
}

pub fn arrows(ring: &[u32]) -> String {
    ring.iter().map(|k| format!("{k}번")).collect::<Vec<_>>().join(" → ")
}

/// 이 작업에 넘길, 필요한 종류의 결과물들. 아직 갖추어지지 않았으면 까닭.
/// 작업이 읽을 것으로 적은 것이 있으면 그것들이 모두, 아니면 그 종류 가운데 하나라도 있으면 된다
pub fn supplies(t: &Task, n: &Need, shelf: &Shelf) -> Result<Vec<String>, String> {
    let all: Vec<_> = shelf.things.iter().filter(|x| x.1.kind == n.kind).collect();
    let named: Vec<_> = all.iter().filter(|x| t.reads.iter().any(|r| r.holds(&x.1.file))).copied().collect();
    let good = |x: &&(&String, &crate::registry::Thing)| {
        let s = &shelf.states[x.0];
        !n.approved || s.approved.unwrap_or(s.checked && !s.changed)
    };
    let (from, each) = if named.is_empty() { (all, false) } else { (named, true) };
    let ok: Vec<String> = from.iter().filter(good).map(|x| x.0.clone()).collect();
    if from.is_empty() {
        Err(format!("{} 이(가) 아직 없음", n.kind))
    } else if ok.is_empty() || each && ok.len() < from.len() {
        let left: Vec<&str> = from.iter().filter(|x| !good(x)).map(|x| x.0.as_str()).collect();
        Err(format!("{} 의 승인을 기다림: {}", n.kind, left.join(", ")))
    } else {
        Ok(ok)
    }
}

/// 이 시도의 결과를 보고 사람이 거절하거나 고쳐 달라고 한 것들
pub fn sent_back(t: &Try, reviews: &[Told]) -> Vec<u32> {
    let about = |r: &review::Review| {
        r.candidate.is_none() && r.answer != Answer::Approve && t.made.iter().any(|m| m.name == r.of && m.hash == r.hash) && r.notes.iter().any(|n| n.state != review::State::Closed)
    };
    reviews.iter().filter(|(k, r)| *k > t.reviews && r.as_ref().is_ok_and(about)).map(|(k, _)| *k).collect()
}

/// 셈에 들어가는 것
pub struct Sight<'a> {
    pub c: &'a Contracts,
    pub records: &'a BTreeMap<u32, Record>,
    /// 소스를 읽을 수 없으면 없다
    pub shelf: Option<&'a Shelf>,
    pub reviews: &'a [Told],
    /// 지금 하고 있는 작업
    pub live: Option<(u32, Is)>,
}

impl Sight<'_> {
    pub fn stands(&self) -> BTreeMap<u32, Stand> {
        let stuck = cycle(self.c);
        let mut out: BTreeMap<u32, Stand> = self.c.tasks.keys().map(|k| (*k, self.own(*k))).collect();
        let finished: BTreeMap<u32, Is> = out.iter().map(|(k, s)| (*k, s.is)).collect();
        for (k, t) in self.c.tasks.iter().filter_map(|(k, t)| Some((k, t.as_ref().ok()?))) {
            let s = out.get_mut(k).unwrap();
            if let Some(r) = stuck.as_ref().filter(|r| r.contains(k)) {
                *s = Stand { is: Is::Blocked, why: vec![format!("서로 기다리는 작업들: {}", arrows(r))], on: vec![] };
            } else if s.is == Is::Ready {
                *s = self.may_start(t, &finished);
            }
        }
        out
    }

    /// 다른 작업을 보지 않고 아는 것. 시작한 적이 없으면 Ready 다
    fn own(&self, k: u32) -> Stand {
        let say = |is, why: Vec<String>| Stand { is, why, on: vec![] };
        if let Some((_, is)) = self.live.filter(|l| l.0 == k) {
            return say(is, vec![]);
        }
        let t = match self.c.task(k).and_then(|t| self.c.permit(t).map(|_| t)) {
            Ok(t) => t,
            Err(e) => return say(Is::Blocked, vec![e]),
        };
        let none = Record::default();
        let Some(last) = self.records.get(&t.id).unwrap_or(&none).tries.last() else { return say(Is::Ready, vec![]) };
        match (last.end, last.next) {
            (None, _) => say(Is::Blocked, vec![format!("{}번째 시도가 끝나기 전에 조율자가 꺼짐. 다시 맡기면 바뀐 파일부터 확인한다", last.n)]),
            (Some(End::Passed), _) => {
                let back = sent_back(last, self.reviews);
                if !back.is_empty() {
                    let list: Vec<String> = back.iter().map(|k| format!("{k}번")).collect();
                    return say(Is::Retry, vec![format!("사람이 고쳐 달라고 함 (답 {})", list.join(", "))]);
                }
                let left: Vec<String> = last.made.iter().filter(|m| m.waits && !self.approved(m)).map(|m| m.name.clone()).collect();
                if left.is_empty() {
                    say(Is::Done, vec![])
                } else {
                    say(Is::ApprovalRequired, vec![format!("사람의 승인을 기다림: {}", left.join(", "))])
                }
            }
            (_, Some(Next::Skip)) => say(Is::Skipped, last.why.clone()),
            (_, Some(Next::Retry)) => say(Is::Retry, last.why.clone()),
            _ => say(Is::Blocked, last.why.iter().chain(&last.questions).cloned().collect()),
        }
    }

    /// 그때 만든 바로 그 내용이 승인된 적이 있으면 끝난 것이다. 뒤에 다른 작업이 고쳤어도 이 작업은 끝났다
    fn approved(&self, m: &Made) -> bool {
        let Some(s) = self.shelf else { return false };
        if m.kind == "spec" {
            return s.states.get(&m.name).is_some_and(|x| x.approved == Some(true)) || s.entry(&m.name).is_some_and(|e| e.approved.iter().any(|y| y.hash == m.hash));
        }
        s.entry(&m.name).is_some_and(|e| e.approved.iter().any(|y| y.hash == m.hash))
    }

    fn may_start(&self, t: &Task, is: &BTreeMap<u32, Is>) -> Stand {
        let on = on(self.c, t);
        let left: Vec<u32> = on.keys().filter(|k| !matches!(is.get(k), Some(Is::Done | Is::Skipped))).copied().collect();
        if !left.is_empty() {
            let why = left.iter().map(|k| {
                let how = match is.get(k) {
                    Some(Is::ApprovalRequired) => "사람의 승인을 기다림",
                    Some(Is::Blocked) => "막혀 있음",
                    Some(Is::Retry) => "다시 해야 함",
                    _ => "아직 끝나지 않음",
                };
                format!("{k}번 작업이 {how}")
            });
            return Stand { is: Is::Waiting, why: why.collect(), on: left };
        }
        let Some(shelf) = self.shelf else { return Stand { is: Is::Waiting, why: vec!["소스에 오류가 있어 결과물을 셈할 수 없음".into()], on: vec![] } };
        let Ok(a) = self.c.agent(&t.role) else { unreachable!("permit 이 이미 보았다") };
        let mut why = vec![];
        for n in &a.needs {
            if let Err(e) = supplies(t, n, shelf) {
                // 만들 작업도 없고 있는 것도 없으면 기다려도 오지 않는다
                if !shelf.things.values().any(|x| x.kind == n.kind) {
                    return Stand { is: Is::Blocked, why: vec![format!("{e}. 그것을 만드는 작업도 없음")], on: vec![] };
                }
                why.push(e);
            }
        }
        Stand { is: if why.is_empty() { Is::Ready } else { Is::Waiting }, why, on: vec![] }
    }

    /// 건너뛰어도 되는가. 아직 끝나지 않은 작업이 이것을 기다리면 안 된다.
    /// 종류로만 기다리는 작업은, 그 종류가 이미 갖추어져 있으면 이것이 없어도 된다
    pub fn may_skip(&self, k: u32) -> Result<(), String> {
        let is = self.stands();
        for (n, t) in self.c.tasks.iter().filter_map(|(n, t)| Some((n, t.as_ref().ok()?))).filter(|(n, _)| **n != k && !matches!(is[n].is, Is::Done | Is::Skipped)) {
            let Some(why) = on(self.c, t).remove(&k) else { continue };
            let other = |kind: &str| {
                let need = self.c.agent(&t.role).ok()?.needs.iter().find(|x| x.kind == kind)?.clone();
                supplies(t, &need, self.shelf?).ok()
            };
            if t.after.contains(&k) || other(&why).is_none() {
                return Err(format!("{n}번 작업이 이것을 기다리므로 건너뛸 수 없음"));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::gist;

    #[test]
    fn only_the_count_of_a_search_is_left_out() {
        let goal = |n: u64, far: u32| format!("moru check: 목표 1/2\nG01 `can_win`: 14400틱 안에 닿는 입력을 30초 동안 찾지 못함 ({n}틱 탐색, toward 는 0 에서 시작해 {far} 까지 감)");
        assert_eq!(gist(&goal(7409191, 160)), gist(&goal(14434641, 160)));
        // 더 가까이 갔거나 증명이 늘었으면 나아진 것이다
        assert_ne!(gist(&goal(7409191, 160)), gist(&goal(7409191, 220)));
        assert_ne!(gist("증명 180/184"), gist("증명 183/184"));
        assert_eq!(gist("소스에 오류가 있음"), "소스에 오류가 있음");
    }
}
