//! 바뀐 파일을 갈래짓는다: 허락한 자리의 것, 엔진이 쓰는 것, 사람이 한 것, 그리고 하면 안 되는 것.
//!
//! 엔진이 쓰는 파일이라고 내용을 믿지는 않는다. 대장은 시작할 때로 되돌린 다음 사람이 한 승인만 다시 얹고,
//! 답과 후보는 AI 가 적을 수 있는 칸만 바뀌었는지 본다. 보호하는 자리가 바뀌었으면 되돌린다.

use super::contract::Permit;
use super::scope::{guarded, secret};
use super::tree::{self, Change, Node, Tree};
use crate::candidates::{self, Set};
use crate::fence::Fence;
use crate::ledger::{self, was_person, Ledger};
use crate::review::{self, Review};
use crate::sha::sha256;
use serde_json::Value;
use std::collections::BTreeMap;
use std::time::SystemTime;

#[derive(Debug, Default)]
pub struct Sorted {
    /// 허락한 자리에서 바뀐 것
    pub mine: Vec<Change>,
    /// 하면 안 되는 것과 까닭
    pub bad: Vec<(Change, String)>,
    /// 사람이 그 사이에 한 것
    pub person: Vec<Change>,
}

#[derive(PartialEq)]
enum Zone {
    Mine,
    Engine,
    Person,
    Bad(&'static str),
}

struct Look<'a> {
    f: &'a Fence,
    permit: &'a Permit,
    before: &'a Tree,
    now: &'a Tree,
    since: SystemTime,
}

pub fn sort(f: &Fence, permit: &Permit, before: &Tree, now: &Tree, since: SystemTime) -> Result<Sorted, String> {
    let look = Look { f, permit, before, now, since };
    let mut out = Sorted::default();
    for c in before.changes(now) {
        let zones: Vec<(String, Zone)> = c.paths().map(|p| (p.to_string(), look.zone(p, &c))).collect();
        let bad: Vec<(String, &str)> = zones.iter().filter_map(|(p, z)| if let Zone::Bad(why) = z { Some((p.clone(), *why)) } else { None }).collect();
        if let Some((_, why)) = bad.first() {
            // 사람의 권한이 걸린 자리는 되돌린다. 그 밖의 것은 사람이 그 사이에 고친 것일 수 있으므로 알리기만 한다
            let undone: Vec<String> =
                bad.iter().filter(|(p, _)| guarded(p).is_some()).map(|(p, _)| tree::restore(f, before, now, p).map_or_else(|e| format!("되돌리지 못함: {e}"), |_| look.saved(p))).collect();
            let more = if undone.is_empty() { String::new() } else { format!(". {}", undone.join(", ")) };
            out.bad.push((c.clone(), format!("{}: {why}{more}", c.words())));
        } else if zones.iter().any(|z| z.1 == Zone::Mine) {
            out.mine.push(c);
        } else if zones.iter().any(|z| z.1 == Zone::Person) {
            out.person.push(c);
        }
    }
    if let Some(c) = look.ledger()? {
        out.bad.push(c);
    }
    Ok(out)
}

impl Look<'_> {
    fn saved(&self, path: &str) -> String {
        match self.now.hash(path) {
            // 키처럼 보이는 것은 내용을 읽지도 남기지도 않는다
            Some(_) if secret(path) => "시작할 때로 되돌림".into(),
            Some(h) => format!("시작할 때로 되돌림 (바뀐 내용은 {}/{})", tree::KEPT, h.trim_start_matches("sha256:")),
            None => "시작할 때로 되돌림".into(),
        }
    }

    fn zone(&self, path: &str, c: &Change) -> Zone {
        if c.linked && self.now.0.contains_key(path) {
            return Zone::Bad("링크나 다른 파일과 이어진 파일은 만들 수 없음");
        }
        if self.now.hash(path).is_some_and(|h| was_person(self.f, path, h, self.since)) {
            return Zone::Person;
        }
        let known = path == ledger::FILE || path == ledger::BUSY;
        // 대장은 따로 본다
        if known || self.derived(path) {
            return Zone::Engine;
        }
        if let Some(z) = self.review(path).or_else(|| self.candidate(path)) {
            return z;
        }
        if path == ".git/config" && self.only_branches() {
            return Zone::Person;
        }
        if path == "art/assets.json" && self.permit.has("moru:art_import") && self.only_ours() {
            return Zone::Engine;
        }
        if self.permit.holds(path) {
            return Zone::Mine;
        }
        Zone::Bad(guarded(path).unwrap_or("허락한 쓰기 범위 밖"))
    }

    /// 검수와 플레이가 저절로 쓰는 것. 조율자는 이것을 증거로 쓰지 않고 직접 다시 돌린다
    fn derived(&self, path: &str) -> bool {
        let goal = path.strip_prefix("proof/").is_some_and(|n| !n.contains('/') && n.ends_with(".trace"));
        goal || DERIVED.contains(&path) || path == "proof/play.save.json" || path.starts_with("proof/play/auto/")
    }

    fn text(&self, path: &str) -> Option<Vec<u8>> {
        self.f.read(path, 32 << 20).ok()
    }
    fn old(&self, path: &str) -> Option<Vec<u8>> {
        tree::old(self.f, self.before, path)
    }

    /// 답: AI 는 주석에 답하기만 한다
    fn review(&self, path: &str) -> Option<Zone> {
        path.strip_prefix(review::FOLDER)?.strip_prefix('/')?;
        let read = |b: Vec<u8>| serde_json::from_slice::<Review>(&b).ok().map(|r| review::bare(&r));
        let (now, old) = (self.text(path).and_then(read), self.old(path).and_then(read));
        let kept = now.is_some_and(|n| old.as_ref() == Some(&n) || was_person(self.f, path, &sha256(&n), self.since));
        Some(if kept && self.permit.has("moru:note_answer") { Zone::Engine } else { Zone::Bad("사람의 답은 사람만 적음") })
    }

    /// 후보: AI 는 더하기만 한다. 고르는 것은 사람이다
    fn candidate(&self, path: &str) -> Option<Zone> {
        let (name, file) = path.strip_prefix(candidates::FOLDER)?.strip_prefix('/')?.split_once('/')?;
        let at = format!("{}/{name}/set.json", candidates::FOLDER);
        let read = |b: Vec<u8>| serde_json::from_slice::<Set>(&b).ok();
        let Some(now) = self.text(&at).and_then(read) else { return Some(Zone::Bad("후보의 목록이 망가짐")) };
        let old = self.old(&at).and_then(read);
        let picks = serde_json::to_vec(&now.picked).unwrap();
        let same = old.as_ref().map_or(now.picked.is_empty(), |o| o.picked == now.picked) || was_person(self.f, &at, &sha256(&picks), self.since);
        let grown = old.as_ref().is_none_or(|o| o.of == now.of && o.choices.iter().all(|(l, c)| now.choices.get(l) == Some(c)));
        let listed = file == "set.json" || !self.before.0.contains_key(path) && now.choices.values().any(|c| c.file == file && Some(c.hash.as_str()) == self.now.hash(path));
        Some(match (same && grown && listed, self.permit.has("moru:candidate_add")) {
            (true, true) => Zone::Engine,
            (true, false) if !same => Zone::Person,
            _ => Zone::Bad("후보는 더하기만 할 수 있고, 고르는 것은 사람만 함"),
        })
    }

    /// 가지와 원격만 바뀌었으면 그 사이에 사람이 git 을 쓴 것이다. 스스로 돌아가는 설정(hooksPath, fsmonitor)이 바뀌었으면 아니다
    fn only_branches(&self) -> bool {
        let rest = |b: Vec<u8>| {
            let mut skip = false;
            let keep = |l: &&str| {
                if l.trim_start().starts_with('[') {
                    skip = l.trim_start().starts_with("[branch ");
                }
                !skip
            };
            String::from_utf8_lossy(&b).lines().filter(keep).map(String::from).collect::<Vec<_>>()
        };
        matches!((self.old(".git/config").map(rest), self.text(".git/config").map(rest)), (Some(a), Some(b)) if a == b)
    }

    /// 출처 기록에서 이번에 쓴 그림의 것만 바뀌었는가
    fn only_ours(&self) -> bool {
        let read = |b: Option<Vec<u8>>| b.map_or(Some(BTreeMap::new()), |b| serde_json::from_slice::<BTreeMap<String, Value>>(&b).ok());
        let (Some(old), Some(now)) = (read(self.old("art/assets.json")), read(self.text("art/assets.json"))) else { return false };
        old.keys().chain(now.keys()).filter(|n| old.get(*n) != now.get(*n)).all(|n| self.permit.holds(&format!("art/{n}")))
    }

    /// 대장을 시작할 때로 되돌리고, 그 사이에 사람이 한 승인만 얹는다. 표가 없는 승인이 있으면 그것을 돌려준다
    fn ledger(&self) -> Result<Option<(Change, String)>, String> {
        let path = ledger::FILE;
        if self.before.0.get(path) == self.now.0.get(path) {
            return Ok(None);
        }
        let old: Option<Ledger> = self.old(path).and_then(|b| serde_json::from_slice(&b).ok());
        if self.before.0.contains_key(path) && old.is_none() {
            return Err(format!("{path} 의 옛 내용을 찾을 수 없음"));
        }
        let old = old.unwrap_or_default();
        let change = |how: &str| {
            let c = Change { how: tree::How::Edited, path: path.into(), from: None, linked: false };
            Ok(Some((c, format!("{path}: {how}. 시작할 때로 되돌림"))))
        };
        if !matches!(self.now.0.get(path), Some(Node::File { .. })) || ledger::read(self.f).is_err() {
            self.f.write(path, (serde_json::to_string_pretty(&old).unwrap() + "\n").as_bytes())?;
            return change("승인 기록이 사라지거나 망가짐");
        }
        let forged = ledger::edit(self.f, |all| {
            let mut made = old.clone();
            let mut forged = vec![];
            for (name, e) in all.iter() {
                let had = old.get(name).map_or(&[][..], |o| &o.approved);
                for y in e.approved.iter().filter(|y| !had.contains(y)) {
                    let (mark, bytes) = ledger::yes_mark(name, y);
                    if was_person(self.f, &mark, &sha256(&bytes), self.since) {
                        let to = made.entry(name.clone()).or_insert_with(|| ledger::Entry { approved: vec![], ..e.clone() });
                        to.approved.push(y.clone());
                    } else {
                        forged.push(name.clone());
                    }
                }
            }
            *all = made;
            Ok(forged)
        })?;
        if forged.is_empty() {
            Ok(None)
        } else {
            change(&format!("사람이 하지 않은 승인이 적힘 ({})", forged.join(", ")))
        }
    }
}

/// 검수가 쓰는 보고서. 믿지 않으므로 시작할 때로 되돌리고, 검수하면 조율자가 새로 쓴다
pub const DERIVED: [&str; 2] = ["proof/verdict.json", "proof/REPORT.md"];
