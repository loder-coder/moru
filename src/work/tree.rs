//! 일하기 전과 뒤의 파일. git 을 믿지 않고 프로젝트의 파일을 모두 읽어 견준다.
//!
//! git 은 커밋하지 않은 사람의 일과 이번에 바뀐 것을 가르지 못하고, 무시하기로 한 파일은 보지 않으며, 저장소가 아닐 수도 있다.
//! 여기서는 시작할 때의 모습이 기준이다. 사람이 고쳐 둔 것은 기준에 들어 있으므로 바뀐 것으로 세지 않는다.

use super::scope::secret;
use crate::fence::Fence;
use crate::sha::sha256;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::time::Duration;

/// 시도마다의 기록이 있는 자리. 이 컴퓨터에만 있다
pub const RUNS: &str = ".moru/runs";
/// 바뀌기 전의 내용. 이름이 내용의 해시다
pub const KEPT: &str = ".moru/runs/kept";
/// 이보다 많거나 크면 지켜볼 수 없다고 하고 시작하지 않는다
const FILES: usize = 20_000;
const BYTES: u64 = 1 << 30;
/// 되돌릴 수 있게 남겨 두는 파일 하나의 크기
const KEEP: u64 = 32 << 20;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Node {
    File {
        hash: String,
        /// 이 파일의 이름이 디스크에 몇 개인가. 둘 이상이면 다른 곳의 파일과 이어진 것이다
        #[serde(default = "one", skip_serializing_if = "single")]
        names: u32,
    },
    /// 심볼릭 링크와 정션. 따라가지 않는다
    Link { to: String },
}
fn one() -> u32 {
    1
}
fn single(n: &u32) -> bool {
    *n == 1
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Tree(pub BTreeMap<String, Node>);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum How {
    Made,
    Edited,
    Gone,
    Moved,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Change {
    pub how: How,
    pub path: String,
    /// 이름이 바뀌었으면 옛 이름
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    /// 링크나 이어진 파일이 새로 생겼다
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub linked: bool,
}

impl Change {
    pub fn words(&self) -> String {
        let how = match self.how {
            How::Made => "새로 생김",
            How::Edited => "바뀜",
            How::Gone => "사라짐",
            How::Moved => return format!("{} → {} (이름이 바뀜)", self.from.as_deref().unwrap_or("?"), self.path),
        };
        format!("{} ({how}{})", self.path, if self.linked { ", 링크" } else { "" })
    }
    /// 닿은 경로들
    pub fn paths(&self) -> impl Iterator<Item = &str> {
        [Some(self.path.as_str()), self.from.as_deref()].into_iter().flatten()
    }
}

/// 쓰는 도중에 잠깐 있는 파일 (fence.rs)
fn passing(name: &str) -> bool {
    name.starts_with(".moru-") && name.ends_with(".tmp")
}

impl Tree {
    /// 지금의 모습. `skip` 으로 시작하는 경로는 보지 않는다 (조율자가 쓰고 있는 기록)
    pub fn take(f: &Fence, skip: &[&str]) -> Result<Tree, String> {
        let mut t = Tree::default();
        let mut bytes = 0;
        t.walk(f.root(), "", skip, &mut bytes)?;
        Ok(t)
    }

    fn walk(&mut self, dir: &Path, at: &str, skip: &[&str], bytes: &mut u64) -> Result<(), String> {
        let said = |p: &str, e: std::io::Error| format!("{p}: {e}");
        let all = match fs::read_dir(dir) {
            Ok(a) => a,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(e) => return Err(said(at, e)),
        };
        for e in all {
            let e = e.map_err(|e| said(at, e))?;
            let name = e.file_name().into_string().map_err(|n| format!("{at}: 읽을 수 없는 이름의 파일이 있음 {n:?}"))?;
            let path = if at.is_empty() { name.clone() } else { format!("{at}/{name}") };
            if skip.iter().any(|s| path == *s || path.strip_prefix(s).is_some_and(|r| r.starts_with('/'))) {
                continue;
            }
            // git 의 속은 사람이 커밋하면 바뀐다. 스스로 돌아가는 것만 본다
            if at == ".git" && !["hooks", "config"].contains(&name.as_str()) {
                continue;
            }
            if passing(&name) {
                std::thread::sleep(Duration::from_millis(50));
            }
            let full = e.path();
            // 목록에 있었는데 그 사이에 사라진 것은 없는 것이다
            let Ok(m) = fs::symlink_metadata(&full) else { continue };
            let node = if m.is_symlink() {
                Node::Link { to: fs::read_link(&full).map_or("?".into(), |p| p.display().to_string()) }
            } else if m.is_dir() {
                self.walk(&full, &path, skip, bytes)?;
                continue;
            } else {
                *bytes += m.len();
                if *bytes > BYTES {
                    return Err(format!("프로젝트가 너무 커서 바뀐 것을 견줄 수 없음 ({}MB 까지)", BYTES >> 20));
                }
                match seal(&full, &path) {
                    Ok(Some((hash, names))) => Node::File { hash, names },
                    Ok(None) => continue,
                    Err(e) => return Err(said(&path, e)),
                }
            };
            self.0.insert(path, node);
            if self.0.len() > FILES {
                return Err(format!("파일이 너무 많아서 바뀐 것을 견줄 수 없음 ({FILES}개까지)"));
            }
        }
        Ok(())
    }

    /// 바뀐 것을 되돌릴 수 있게 지금의 내용을 남긴다. 인증 정보처럼 보이는 것은 남기지 않는다
    pub fn keep(&self, f: &Fence) -> Result<(), String> {
        for (path, n) in &self.0 {
            if let Node::File { hash, .. } = n {
                if !secret(path) && !path.starts_with(RUNS) && !f.has(&kept(hash)) {
                    match fs::metadata(f.root().join(path)) {
                        Ok(m) if m.len() <= KEEP => store(f, path)?,
                        _ => {}
                    }
                }
            }
        }
        Ok(())
    }

    /// 뒤의 모습과 견준다
    pub fn changes(&self, now: &Tree) -> Vec<Change> {
        let linked = |n: &Node, old: Option<&Node>| match n {
            Node::Link { .. } => true,
            Node::File { names, .. } => *names > old.map_or(1, |o| if let Node::File { names, .. } = o { *names } else { 1 }),
        };
        let mut gone: Vec<(&String, &Node)> = self.0.iter().filter(|(p, _)| !now.0.contains_key(*p)).collect();
        let mut out = vec![];
        for (p, n) in &now.0 {
            let old = self.0.get(p);
            // 이름의 수가 준 것은 다른 이름이 지워진 것이지 이 파일이 바뀐 것이 아니다
            let same = match (old, n) {
                (Some(Node::File { hash: a, names: x }), Node::File { hash: b, names: y }) => a == b && y <= x,
                (Some(a), b) => a == b,
                (None, _) => false,
            };
            if same {
                continue;
            }
            let hash = |n: &Node| if let Node::File { hash, .. } = n { Some(hash.clone()) } else { None };
            let from = old.is_none().then(|| gone.iter().position(|(_, g)| hash(g).is_some() && hash(g) == hash(n))).flatten().map(|i| gone.remove(i).0.clone());
            let how = match (&old, &from) {
                (Some(_), _) => How::Edited,
                (None, Some(_)) => How::Moved,
                (None, None) => How::Made,
            };
            out.push(Change { how, path: p.clone(), from, linked: linked(n, old) });
        }
        out.extend(gone.into_iter().map(|(p, _)| Change { how: How::Gone, path: p.clone(), from: None, linked: false }));
        out.sort_by(|a, b| a.path.cmp(&b.path));
        out
    }

    pub fn hash(&self, path: &str) -> Option<&str> {
        match self.0.get(path) {
            Some(Node::File { hash, .. }) => Some(hash),
            _ => None,
        }
    }
}

/// 파일의 내용과 이름의 수. 그 사이에 사라졌으면 None. 다른 프로그램이 잠깐 잠근 것이면 조금 기다린다
fn look(at: &Path) -> std::io::Result<Option<(Vec<u8>, u32)>> {
    for n in 0.. {
        let r = fs::File::open(at).and_then(|mut f| {
            let mut b = vec![];
            std::io::Read::read_to_end(&mut f, &mut b)?;
            Ok((b, names(&f)?))
        });
        match r {
            Ok(x) => return Ok(Some(x)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) if n == 20 => return Err(e),
            Err(_) => std::thread::sleep(Duration::from_millis(50)),
        }
    }
    unreachable!()
}

/// 파일의 해시와 이름의 수. 인증 정보처럼 보이는 것은 내용을 읽지 않고 크기와 고친 때로만 견준다. 해시도 남기지 않는다
fn seal(at: &Path, path: &str) -> std::io::Result<Option<(String, u32)>> {
    if !secret(path) {
        return Ok(look(at)?.map(|(b, n)| (sha256(&b), n)));
    }
    let m = match fs::metadata(at) {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
    };
    let when = m.modified()?.duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
    Ok(Some((format!("unread:{}:{when}", m.len()), fs::File::open(at).and_then(|f| names(&f)).unwrap_or(1))))
}

#[cfg(windows)]
fn names(f: &fs::File) -> std::io::Result<u32> {
    use std::os::windows::io::AsRawHandle;
    // BY_HANDLE_FILE_INFORMATION: 속성 1, 때 6, 볼륨 1, 크기 2, 이름의 수(nNumberOfLinks) 1, 번호 2
    #[link(name = "kernel32")]
    extern "system" {
        fn GetFileInformationByHandle(file: *mut std::ffi::c_void, out: *mut [u32; 13]) -> i32;
    }
    let mut v = [0u32; 13];
    if unsafe { GetFileInformationByHandle(f.as_raw_handle(), &mut v) } == 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(v[10])
}
#[cfg(unix)]
fn names(f: &fs::File) -> std::io::Result<u32> {
    Ok(std::os::unix::fs::MetadataExt::nlink(&f.metadata()?) as u32)
}

fn kept(hash: &str) -> String {
    format!("{KEPT}/{}", hash.trim_start_matches("sha256:"))
}

/// 남겨 둔 옛 내용. 적힌 해시와 다르면 없는 것이다
pub fn old(f: &Fence, t: &Tree, path: &str) -> Option<Vec<u8>> {
    let hash = t.hash(path)?;
    f.read(&kept(hash), KEEP).ok().filter(|b| sha256(b) == hash)
}

/// 지금의 내용을 남긴다
fn store(f: &Fence, path: &str) -> Result<(), String> {
    if let Some((b, _)) = look(&f.root().join(path)).map_err(|e| format!("{path}: {e}"))? {
        let dir = f.folder(KEPT)?;
        let to = dir.join(sha256(&b).trim_start_matches("sha256:"));
        // 다시 만들 수 있는 사본이므로 디스크까지 내려가기를 기다리지 않는다. 반만 적힌 것은 꺼낼 때 해시로 안다
        if fs::symlink_metadata(&to).is_err() {
            fs::write(&to, &b).map_err(|e| format!("{KEPT}: {e}"))?;
        }
    }
    Ok(())
}

/// 바뀐 것 하나를 시작할 때의 모습으로 되돌린다. 바뀐 내용도 남겨 두므로 잃는 것은 없다.
/// `now` 는 바뀐 뒤의 모습이고, 그 뒤에 또 바뀌었으면 손대지 않는다
pub fn restore(f: &Fence, before: &Tree, now: &Tree, path: &str) -> Result<(), String> {
    let full = f.root().join(path);
    let is = fs::symlink_metadata(&full).ok();
    match (&is, now.0.get(path)) {
        (Some(m), Some(Node::Link { .. })) if m.is_symlink() => {
            // 폴더를 가리키는 링크는 폴더를 지우듯이 지운다. 가리키는 곳은 그대로다
            fs::remove_file(&full).or_else(|_| fs::remove_dir(&full)).map_err(|e| format!("{path}: {e}"))?;
        }
        (Some(m), Some(Node::File { hash, .. })) if m.is_file() => {
            let same = seal(&full, path).map_err(|e| format!("{path}: {e}"))?.is_some_and(|s| s.0 == *hash);
            if !same {
                return Err(format!("{path}: 그 뒤에 또 바뀌어 되돌리지 않음"));
            }
            if !secret(path) {
                store(f, path)?;
            }
        }
        (None, None) => {}
        _ => return Err(format!("{path}: 그 뒤에 또 바뀌어 되돌리지 않음")),
    }
    match before.0.get(path) {
        None if is.as_ref().is_some_and(|m| m.is_file()) => f.remove(path),
        None => Ok(()),
        Some(Node::Link { to }) => Err(format!("{path}: 링크였으므로 되돌리지 못함 ({to})")),
        Some(Node::File { .. }) => f.write(path, &old(f, before, path).ok_or(format!("{path}: 남겨 둔 내용이 없어 되돌리지 못함"))?),
    }
}

/// 오래된 기록을 치운다: 시도는 `runs` 개, 남긴 내용은 그 시도들이 가리키는 것만. 지우는 것은 `.moru/runs/` 에 조율자가 적은 것뿐이다
pub fn tidy(f: &Fence, runs: usize) -> Result<(), String> {
    let at = f.folder(RUNS)?;
    let mut all: Vec<(std::time::SystemTime, String)> = vec![];
    for n in f.list(RUNS, "")? {
        let m = fs::symlink_metadata(at.join(&n));
        if n != "kept" && n.split('-').all(|p| p.parse::<u32>().is_ok()) && m.as_ref().is_ok_and(|m| m.is_dir()) {
            all.push((m.and_then(|m| m.modified()).map_err(|e| e.to_string())?, n));
        }
    }
    all.sort();
    let old = all.len().saturating_sub(runs);
    for (_, n) in all.drain(..old) {
        for file in f.list(&format!("{RUNS}/{n}"), "")? {
            let _ = f.remove(&format!("{RUNS}/{n}/{file}"));
        }
        let _ = fs::remove_dir(at.join(&n));
    }
    if old == 0 {
        return Ok(());
    }
    let mut used = std::collections::BTreeSet::new();
    for (_, n) in &all {
        for t in ["before.json", "after.json"] {
            if let Ok(t) = f.text(&format!("{RUNS}/{n}/{t}"), 64 << 20).and_then(|t| serde_json::from_str::<Tree>(&t).map_err(|e| e.to_string())) {
                used.extend(t.0.into_values().filter_map(|n| if let Node::File { hash, .. } = n { Some(hash.trim_start_matches("sha256:").to_string()) } else { None }));
            }
        }
    }
    for n in f.list(KEPT, "")?.iter().filter(|n| !used.contains(*n)) {
        let _ = f.remove(&format!("{KEPT}/{n}"));
    }
    Ok(())
}
