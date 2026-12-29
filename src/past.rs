//! git 에 남은 옛 내용을 읽는다. 옛 판을 따로 베껴 두지 않으려고 여기서 찾는다.
//!
//! **git 을 실행하지 않는다.** 남이 준 폴더의 .git/config 는 다른 프로그램을 켜게 할 수 있다(core.fsmonitor, gpg.program,
//! 원격의 uploadpack ...). 그래서 객체 파일을 직접 읽는다. 읽는 것은 울타리 안의 .git 폴더뿐이고, 프로젝트보다 위에 있는
//! 저장소나 다른 곳을 가리키는 .git 파일(worktree, submodule)은 따라가지 않는다. SHA-256 저장소도 읽지 않는다.

use crate::fence::Fence;
use crate::ledger::Ledger;
use crate::project::{self, Project};
use crate::registry::{Input, Shelf, Thing};
use crate::sha::sha256;
use std::collections::BTreeMap;
use std::io::Read;

type Id = [u8; 20];

/// 객체 하나와 묶음 하나의 크기
const OBJECT: usize = 64 << 20;
const PACK: u64 = 512 << 20;
/// 거슬러 올라갈 커밋과, 모을 판의 수
const COMMITS: usize = 2000;
const MOST: usize = 30;

fn hex(id: &Id) -> String {
    id.iter().fold(String::new(), |s, b| s + &format!("{b:02x}"))
}

fn id(s: &str) -> Option<Id> {
    let v: Vec<u8> = (0..40).step_by(2).map(|i| s.get(i..i + 2).and_then(|x| u8::from_str_radix(x, 16).ok())).collect::<Option<_>>()?;
    (s.len() == 40).then(|| v.try_into().unwrap())
}

fn inflate(b: &[u8], most: usize) -> Result<Vec<u8>, String> {
    let mut v = vec![];
    flate2::read::ZlibDecoder::new(b).take(most as u64 + 1).read_to_end(&mut v).map_err(|e| format!("압축이 깨짐: {e}"))?;
    if v.len() > most {
        return Err("너무 큼".into());
    }
    Ok(v)
}

/// 차이(delta)의 길이 하나
fn length(b: &[u8], at: &mut usize) -> Option<usize> {
    let (mut n, mut shift) = (0usize, 0);
    loop {
        let c = *b.get(*at)?;
        *at += 1;
        n |= ((c & 127) as usize).checked_shl(shift)?;
        shift += 7;
        if c < 128 {
            return Some(n);
        }
    }
}

/// 바탕에 차이를 입힌다
fn patch(base: &[u8], d: &[u8]) -> Option<Vec<u8>> {
    let mut at = 0;
    let (from, to) = (length(d, &mut at)?, length(d, &mut at)?);
    if from != base.len() || to > OBJECT {
        return None;
    }
    let mut out = Vec::with_capacity(to);
    while at < d.len() {
        let c = d[at];
        at += 1;
        if c & 128 != 0 {
            let mut v = [0usize; 7];
            for (_, v) in v.iter_mut().enumerate().filter(|(i, _)| c >> i & 1 == 1) {
                *v = *d.get(at)? as usize;
                at += 1;
            }
            let start = v[0] | v[1] << 8 | v[2] << 16 | v[3] << 24;
            let len = match v[4] | v[5] << 8 | v[6] << 16 {
                0 => 0x10000,
                n => n,
            };
            out.extend(base.get(start..start.checked_add(len)?)?);
        } else {
            out.extend(d.get(at..at + c as usize)?);
            at += c as usize;
        }
        if c == 0 || out.len() > to {
            return None;
        }
    }
    (out.len() == to).then_some(out)
}

struct Pack {
    index: Vec<u8>,
    name: String,
    /// 처음 쓸 때 읽는다
    bytes: Option<Vec<u8>>,
}

pub struct Git<'f> {
    fence: &'f Fence,
    packs: Vec<Pack>,
}

fn word(b: &[u8], at: usize) -> Option<usize> {
    Some(u32::from_be_bytes(b.get(at..at + 4)?.try_into().unwrap()) as usize)
}

impl Pack {
    /// 이 객체가 묶음의 어디에 있는가 (index 판 2)
    fn find(&self, id: &Id) -> Option<usize> {
        let b = &self.index;
        let fan = |i: usize| word(b, 8 + i * 4);
        let all = fan(255)?;
        let (mut lo, mut hi) = (if id[0] == 0 { 0 } else { fan(id[0] as usize - 1)? }, fan(id[0] as usize)?);
        while lo < hi {
            let mid = (lo + hi) / 2;
            match b.get(1032 + mid * 20..1052 + mid * 20)?.cmp(&id[..]) {
                std::cmp::Ordering::Less => lo = mid + 1,
                std::cmp::Ordering::Greater => hi = mid,
                std::cmp::Ordering::Equal => {
                    let near = 1032 + all * 24;
                    let v = word(b, near + mid * 4)?;
                    if v >> 31 == 0 {
                        return Some(v);
                    }
                    let far = near + all * 4 + (v & 0x7fff_ffff) * 8;
                    return Some(word(b, far)? << 32 | word(b, far + 4)?);
                }
            }
        }
        None
    }
}

impl Git<'_> {
    pub fn open(fence: &Fence) -> Result<Git<'_>, String> {
        if !fence.has(".git/HEAD") {
            return Err("이 폴더에 git 저장소가 없어 옛 내용을 찾을 수 없음".into());
        }
        let mut packs = vec![];
        for n in fence.list(".git/objects/pack", ".idx")? {
            let index = fence.read(&format!(".git/objects/pack/{n}"), PACK)?;
            if index.get(..8) == Some(&[0xff, b't', b'O', b'c', 0, 0, 0, 2]) {
                packs.push(Pack { index, name: n.trim_end_matches(".idx").into(), bytes: None });
            }
        }
        Ok(Git { fence, packs })
    }

    /// 지금 가지의 마지막 커밋. 아직 하나도 없으면 None
    fn head(&self) -> Result<Option<Id>, String> {
        let s = self.fence.text(".git/HEAD", 4096)?;
        let Some(name) = s.trim().strip_prefix("ref: ") else { return Ok(id(s.trim())) };
        if self.fence.has(&format!(".git/{name}")) {
            return Ok(id(self.fence.text(&format!(".git/{name}"), 4096)?.trim()));
        }
        if !self.fence.has(".git/packed-refs") {
            return Ok(None);
        }
        let all = self.fence.text(".git/packed-refs", 16 << 20)?;
        Ok(all.lines().filter_map(|l| l.split_once(' ')).find(|l| l.1 == name).and_then(|l| id(l.0)))
    }

    /// 객체의 갈래(commit, tree, blob)와 내용
    fn object(&mut self, id: &Id) -> Result<(String, Vec<u8>), String> {
        let h = hex(id);
        let loose = format!(".git/objects/{}/{}", &h[..2], &h[2..]);
        if self.fence.has(&loose) {
            let v = inflate(&self.fence.read(&loose, OBJECT as u64)?, OBJECT)?;
            let end = v.iter().position(|b| *b == 0).ok_or("객체의 머리가 없음")?;
            let kind = String::from_utf8_lossy(&v[..end]).split(' ').next().unwrap().to_string();
            return Ok((kind, v[end + 1..].to_vec()));
        }
        let (i, at) = (0..self.packs.len()).find_map(|i| Some((i, self.packs[i].find(id)?))).ok_or(format!("git 에 {} 이(가) 없음", &h[..10]))?;
        self.packed(i, at, 0)
    }

    fn packed(&mut self, i: usize, at: usize, deep: usize) -> Result<(String, Vec<u8>), String> {
        let bad = || "git 의 묶음을 읽을 수 없음".to_string();
        if self.packs[i].bytes.is_none() {
            let name = format!(".git/objects/pack/{}.pack", self.packs[i].name);
            self.packs[i].bytes = Some(self.fence.read(&name, PACK)?);
        }
        let b = self.packs[i].bytes.as_ref().unwrap();
        let mut p = at;
        let first = *b.get(p).ok_or_else(bad)?;
        while b.get(p).ok_or_else(bad)? & 128 != 0 {
            p += 1;
        }
        p += 1;
        let whole = |k: &str, p: usize| Ok((k.to_string(), inflate(b.get(p..).ok_or_else(bad)?, OBJECT)?));
        match first >> 4 & 7 {
            1 => whole("commit", p),
            2 => whole("tree", p),
            3 => whole("blob", p),
            4 => whole("tag", p),
            // 바탕이 같은 묶음의 앞쪽에 있다
            6 if deep < 4096 => {
                let mut c = *b.get(p).ok_or_else(bad)?;
                let mut back = (c & 127) as usize;
                while c & 128 != 0 {
                    p += 1;
                    c = *b.get(p).ok_or_else(bad)?;
                    back = (back + 1).checked_shl(7).ok_or_else(bad)? | (c & 127) as usize;
                }
                let d = inflate(&b[p + 1..], OBJECT)?;
                let base = at.checked_sub(back).filter(|_| back > 0).ok_or_else(bad)?;
                let (k, base) = self.packed(i, base, deep + 1)?;
                Ok((k, patch(&base, &d).ok_or_else(bad)?))
            }
            // 바탕을 이름으로 가리킨다
            7 if deep < 4096 => {
                let of: Id = b.get(p..p + 20).ok_or_else(bad)?.try_into().unwrap();
                let d = inflate(&b[p + 20..], OBJECT)?;
                let (j, at) = (0..self.packs.len()).find_map(|j| Some((j, self.packs[j].find(&of)?))).ok_or_else(bad)?;
                let (k, base) = self.packed(j, at, deep + 1)?;
                Ok((k, patch(&base, &d).ok_or_else(bad)?))
            }
            _ => Err(bad()),
        }
    }

    /// 폴더의 내용: 이름, 폴더인가, 객체
    fn tree(&mut self, id: &Id) -> Result<Vec<(String, bool, Id)>, String> {
        let (_, b) = self.object(id)?;
        let (mut at, mut out) = (0, vec![]);
        while at < b.len() {
            let end = at + b[at..].iter().position(|c| *c == 0).ok_or("git 의 폴더를 읽을 수 없음")?;
            let head = String::from_utf8_lossy(&b[at..end]).to_string();
            let (mode, name) = head.split_once(' ').ok_or("git 의 폴더를 읽을 수 없음")?;
            let of: Id = b.get(end + 1..end + 21).ok_or("git 의 폴더를 읽을 수 없음")?.try_into().unwrap();
            // 링크와 submodule 은 내용으로 치지 않는다
            if mode == "40000" || mode.starts_with("100") {
                out.push((name.to_string(), mode == "40000", of));
            }
            at = end + 21;
        }
        Ok(out)
    }

    fn at(&mut self, tree: &Id, name: &str) -> Result<Option<Id>, String> {
        let mut now = *tree;
        for part in name.split('/') {
            match self.tree(&now)?.into_iter().find(|e| e.0 == part) {
                Some(e) => now = e.2,
                None => return Ok(None),
            }
        }
        Ok(Some(now))
    }

    fn texts(&mut self, tree: &Id, folder: &str) -> Result<Vec<(String, Vec<u8>)>, String> {
        let Some(t) = self.at(tree, folder)? else { return Ok(vec![]) };
        let all = self.tree(&t)?;
        all.into_iter().filter(|e| !e.1).map(|e| Ok((format!("{folder}/{}", e.0), self.object(&e.2)?.1))).collect()
    }

    /// 새것부터: 커밋, 그 폴더, 때(초), 첫 줄
    fn commits(&mut self) -> Result<Vec<(Id, Id, u64, String)>, String> {
        let mut out = vec![];
        let mut now = self.head()?;
        while let Some(c) = now.filter(|_| out.len() < COMMITS) {
            let (kind, b) = self.object(&c)?;
            if kind != "commit" {
                return Err("git 의 커밋이 아님".into());
            }
            let s = String::from_utf8_lossy(&b);
            let (head, said) = s.split_once("\n\n").unwrap_or((&s, ""));
            let get = |k: &str| head.lines().find_map(|l| l.strip_prefix(k));
            let tree = get("tree ").and_then(id).ok_or("git 의 커밋을 읽을 수 없음")?;
            let when = get("committer ").and_then(|l| l.rsplit(' ').nth(1)?.parse().ok()).unwrap_or(0);
            out.push((c, tree, when, said.lines().next().unwrap_or("").to_string()));
            // 합친 커밋은 받은 쪽만 따라간다
            now = get("parent ").and_then(id);
        }
        Ok(out)
    }
}

/// 결과물의 옛 내용 하나
#[derive(Clone, Debug, PartialEq)]
pub struct Past {
    /// 그 내용이 처음 들어온 커밋
    pub commit: String,
    pub at: String,
    pub said: String,
    pub hash: String,
    /// 그때 승인했던 내용인가, 그리고 몇 번째 판이었나
    pub approved: bool,
    pub version: Option<u64>,
}

/// git 에 남은 이 결과물의 옛 내용들, 새것부터. 지금 내용과 같은 것은 뺀다
pub fn versions(f: &Fence, l: &Ledger, name: &str, now: &str) -> Result<Vec<Past>, String> {
    let mut g = Git::open(f)?;
    let file = name.contains('/');
    let mut out: Vec<Past> = vec![];
    let mut last: Option<(Id, Option<String>)> = None;
    for (c, tree, when, said) in g.commits()? {
        let Some(of) = g.at(&tree, if file { name } else { "src" })? else { continue };
        let hash = match &last {
            Some((same, h)) if *same == of => h.clone(),
            _ if file => Some(sha256(&g.object(&of)?.1)),
            // 그때의 소스를 읽을 수 없으면 그 판은 건너뛴다
            _ => source(&mut g, &tree)?.and_then(|s| Some(s.things.get(name)?.hash.clone())),
        };
        last = Some((of, hash.clone()));
        let Some(hash) = hash else { continue };
        let yes = l.get(name).and_then(|e| e.approved.iter().rev().find(|y| y.hash == hash));
        let p = Past { commit: hex(&c), at: crate::ledger::stamp(when), said, approved: yes.is_some(), version: yes.and_then(|y| y.version), hash };
        match out.iter().position(|x| x.hash == p.hash) {
            // 더 오래된 커밋에도 있으면 그때 들어온 것이다
            Some(i) => out[i] = p,
            None if out.len() == MOST => break,
            None => out.push(p),
        }
    }
    out.retain(|p| p.hash != now);
    Ok(out)
}

fn source(g: &mut Git, tree: &Id) -> Result<Option<Shelf>, String> {
    let all = g.texts(tree, "src")?.into_iter().filter(|f| f.0.ends_with(".moru"));
    let sources: Option<BTreeMap<String, String>> = all.map(|(n, b)| Some((n, String::from_utf8(b).ok()?))).collect();
    Ok(sources.and_then(|sources| Shelf::new(Input { sources, ..Input::default() }, Ledger::new()).ok()))
}

/// 그 커밋에 있던 결과물 하나와, 그때 소스에 적혀 있던 그대로의 글
pub fn thing(f: &Fence, commit: &str, name: &str) -> Result<(Thing, String), String> {
    let mut g = Git::open(f)?;
    let (_, tree, ..) = g.commits()?.into_iter().find(|c| hex(&c.0) == commit).ok_or("그런 커밋이 없음")?;
    let s = source(&mut g, &tree)?.ok_or("그때의 소스를 읽을 수 없음")?;
    let t = s.things.get(name).ok_or("그때는 없던 결과물")?.clone();
    let text = s.written(name);
    Ok((t, text))
}

/// 그 커밋의 프로젝트를 통째로. 소스가 지금의 moru 로 컴파일되지 않으면 오류다
pub fn project(f: &Fence, p: &Project, commit: &str) -> Result<Project, String> {
    let mut g = Git::open(f)?;
    let (_, tree, ..) = g.commits()?.into_iter().find(|c| hex(&c.0) == commit).ok_or("그런 커밋이 없음")?;
    let mut files = vec![];
    for (folder, spec) in [("src", false), ("spec", true)] {
        for (n, b) in g.texts(&tree, folder)?.into_iter().filter(|f| f.0.ends_with(".moru")) {
            files.push((n.clone(), String::from_utf8(b).map_err(|_| format!("{n}: UTF-8 글이 아님"))?, spec));
        }
    }
    let art = g.texts(&tree, "art")?.into_iter().filter(|f| f.0.ends_with(".png")).map(|(n, b)| (n["art/".len()..].to_string(), crate::picture::decode(&b))).collect();
    project::made(&p.dir, &files, art).map_err(|e| format!("그때의 소스는 지금의 moru 로 읽을 수 없음{}", project::diags(&e)))
}
