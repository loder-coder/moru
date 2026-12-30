//! 사람의 승인. 터미널의 `moru accept` 와 Studio 의 승인이 모두 여기를 지나 같은 것을 적는다.
//!
//! 사람에게 보인 것과 적히는 것이 같은 값이다: 먼저 Proposal 을 만들고, 그것을 보이고, 답을 받은 뒤 **그것을** 적는다.
//! 묻는 사이에 파일이 바뀌었으면 적지 않는다. 적은 뒤에는 디스크에서 다시 읽어 정말 승인되었는지 본다.
//!
//! 누가 답했는지는 여기서 알 수 없다. 사람에게 묻는 것은 부르는 쪽의 일이다: 터미널은 단말에서 `y` 를 받고,
//! Studio 는 웹 화면이 아니라 Windows 의 창에서 받는다. MCP 에는 이 파일을 부르는 길이 없다.

use crate::fence::Fence;
use crate::ledger::{self, Entry, Yes};
use crate::project::{self, Lock, Project};
use crate::sha::sha256;
use std::collections::BTreeMap;
use std::fmt;

/// 대장에서 명세의 이름
pub const SPEC: &str = "spec";

/// 승인된 명세와 지금 명세의 다른 점 하나
#[derive(Clone, Debug, PartialEq, serde::Serialize)]
pub struct Change {
    /// "rule dead_is_over", "뜻 GOAL"
    pub what: String,
    pub old: Option<String>,
    pub new: Option<String>,
}

impl Change {
    pub fn how(&self) -> &'static str {
        match (&self.old, &self.new) {
            (None, _) => "추가",
            (_, None) => "삭제",
            _ => "변경",
        }
    }
    /// 사람에게 말할 종류와 이름
    pub fn kind(&self) -> (&'static str, &str) {
        let (k, name) = self.what.split_once(' ').unwrap_or((&self.what, ""));
        // 상수의 뜻은 수(들)뿐이다
        let number = |v: &Option<String>| v.as_ref().is_none_or(|v| !v.is_empty() && v.chars().all(|c| c.is_ascii_digit() || "-,".contains(c)));
        match k {
            "intent" => ("의도", name),
            "rule" => ("규칙", name),
            "goal" => ("목표", name),
            "scenario" => ("시나리오", name),
            "뜻" if number(&self.old) && number(&self.new) => ("상수", name),
            "뜻" => ("이름의 뜻", name),
            _ => ("증명 없이 믿는 것", self.what.trim_start_matches("증명 없이 믿음 ")),
        }
    }
}

impl fmt::Display for Change {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        let Change { what, old, new } = self;
        match (old, new) {
            (Some(o), Some(n)) => write!(f, "변경 {what}: {o}  ⇒  {n}"),
            (None, Some(n)) => write!(f, "추가 {what}: {n}"),
            (Some(o), None) => write!(f, "삭제 {what}: {o}"),
            (None, None) => Ok(()),
        }
    }
}

/// 승인을 기다리는 명세
pub struct Proposal {
    pub project: Project,
    pub changes: Vec<Change>,
    /// 승인한 적이 없는가
    pub first: bool,
    /// 이것을 만들 때의 spec.lock
    lock: Option<Vec<u8>>,
    /// 보인 것 전부의 해시: 명세, 소스와 그림, 그때의 spec.lock
    pub id: String,
}

/// 승인이 적혔다
#[derive(Debug)]
pub struct Accepted {
    /// 승인은 되었으나 알려야 할 것
    pub note: Option<String>,
}

impl Proposal {
    pub fn of(project: Project) -> Result<Proposal, String> {
        let lock = project::lock_bytes(&project.dir)?;
        let changes = project.changes(lock.as_deref());
        let mut art: Vec<_> = project.art.iter().map(|(n, p)| format!("{n} {}", picture(p))).collect();
        art.sort();
        let all = serde_json::to_string(&(project.contract(), &project.src.names, &project.src.texts, art, lock.as_deref().map(sha256))).unwrap();
        Ok(Proposal { changes, first: lock.is_none(), lock, id: sha256(all.as_bytes()), project })
    }

    /// 승인할 것이 있는가. 규칙이 하나도 없는 명세도 처음 한 번은 승인한다
    pub fn pending(&self) -> bool {
        self.first || !self.changes.is_empty()
    }

    /// 사람이 좋다고 한 뒤에 부른다
    pub fn accept(&self, via: &str) -> Result<Accepted, String> {
        if !self.pending() {
            return Err("이미 승인된 명세와 같음".into());
        }
        let now = match project::open(&self.project.dir)? {
            Ok(p) => Proposal::of(p)?,
            Err(_) => return Err("확인하는 동안 소스가 바뀌어 읽을 수 없게 됨. 승인하지 않음".into()),
        };
        if now.lock != self.lock {
            return Err("확인하는 동안 다른 곳에서 승인 기록(spec.lock)이 바뀜. 승인하지 않음".into());
        }
        if now.id != self.id {
            return Err("확인하는 동안 파일이 바뀜. 승인하지 않음. 바뀐 것을 다시 보고 승인하세요".into());
        }
        self.project.accept()?;
        // 여기서부터는 디스크에 있는 것이 사실이다
        let again = project::open(&self.project.dir)?.map_err(|_| "승인을 적은 뒤 소스를 다시 읽지 못함")?;
        if !matches!(again.lock(), Lock::Same) {
            return Err("승인을 적었으나 그 사이에 명세가 또 바뀜. 지금의 명세는 승인되지 않았음".into());
        }
        // 이력을 남기지 못해도 승인은 spec.lock 에 이미 되었다
        let note = self.keep(via).err().map(|e| format!("승인은 되었으나 언제 승인했는지를 대장에 적지 못함: {e}"));
        Ok(Accepted { note })
    }

    fn keep(&self, via: &str) -> Result<(), String> {
        let p = &self.project;
        let yes = Yes { hash: p.contract_hash(), version: None, at: ledger::now(), via: via.into(), after: 0, files: files(p) };
        let f = Fence::new(&p.dir)?;
        ledger::edit(&f, |all| {
            let e = all.entry(SPEC.into()).or_insert_with(|| Entry { kind: SPEC.into(), at: vec!["spec/".into()], ..Entry::default() });
            let (path, bytes) = ledger::yes_mark(SPEC, &yes);
            ledger::by_person(&f, &path, &bytes);
            e.approved.push(yes);
            Ok(())
        })
    }
}

fn picture(p: &crate::check::Picture) -> String {
    match p {
        Ok((w, h, px)) => format!("{w}x{h} {}", sha256(&px.iter().flat_map(|p| p.to_le_bytes()).collect::<Vec<_>>())),
        Err(e) => e.clone(),
    }
}

/// 소스와 명세의 파일마다 해시
fn files(p: &Project) -> BTreeMap<String, String> {
    p.src.names.iter().zip(&p.src.texts).map(|(n, t)| (n.clone(), sha256(t.as_bytes()))).collect()
}

/// 지금의 spec.lock 을 적은 승인. 옛 moru 로 승인했거나 파일을 손으로 고쳤으면 없다
pub fn last(p: &Project) -> Result<Option<Yes>, String> {
    let f = Fence::new(&p.dir)?;
    let Some(lock) = p.locked() else { return Ok(None) };
    let hash = project::contract_hash(&lock);
    Ok(ledger::read(&f)?.and_then(|all| all.get(SPEC)?.approved.iter().rev().find(|y| y.hash == hash).cloned()))
}

/// 승인한 뒤로 바뀐 파일: 추가, 변경, 삭제와 이름
pub fn moved(p: &Project, since: &Yes) -> Vec<(&'static str, String)> {
    let now = files(p);
    let mut v: Vec<_> = now
        .iter()
        .filter_map(|(n, h)| match since.files.get(n) {
            None => Some(("추가", n.clone())),
            Some(o) if o != h => Some(("변경", n.clone())),
            _ => None,
        })
        .collect();
    v.extend(since.files.keys().filter(|n| !now.contains_key(*n)).map(|n| ("삭제", n.clone())));
    v
}
