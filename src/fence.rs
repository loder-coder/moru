//! 울타리: 프로젝트 폴더 밖의 파일을 읽거나 쓰지 않게 한다.
//!
//! 두 번 본다. 먼저 적힌 경로의 꼴을 본다. 네트워크 경로는 **열어 보는 것만으로** 남의 컴퓨터에 접속하므로
//! 파일 시스템에 묻기 전에 걸러야 한다. 그다음 링크를 모두 따라간 진짜 위치가 프로젝트 안인지 본다.
//!
//! 쓸 때는 옆에 새 파일을 만들어 이름을 바꿔 끼운다. 그 자리에 링크가 있어도 링크가 가리키는 파일이 아니라
//! 링크 자신이 바뀌고, 쓰다가 꺼져도 옛 파일이 남는다.
//!
//! 막지 못하는 것: 같은 컴퓨터의 다른 프로그램이 검사와 쓰기 사이에 폴더를 링크로 바꿔치기하는 것.
//! 그럴 수 있는 프로그램은 이미 그 파일을 직접 고칠 수 있다.

use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

/// 경로 전체와 이름 하나의 길이
const PATH: usize = 1024;
const NAME: usize = 200;

pub struct Fence {
    /// 링크를 모두 따라간 프로젝트 폴더
    root: PathBuf,
}

/// Windows 가 장치로 여기는 이름. 확장자가 붙어도 마찬가지다
fn device(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or("").trim_end().to_uppercase();
    let port = |p: &str| stem.strip_prefix(p).is_some_and(|n| matches!(n, "0" | "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"));
    matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$") || port("COM") || port("LPT")
}

/// 폴더 없이 이름 하나로 쓸 수 있는가. 어느 운영체제에서 만들었든 Windows 에서도 열려야 한다
pub fn name(s: &str) -> Result<&str, String> {
    let shown: String = s.chars().take(40).collect();
    let why = if s.is_empty() || s == "." || s == ".." {
        "이름이 아님"
    } else if s.chars().count() > NAME {
        "너무 긴 이름"
    } else if s.contains(['/', '\\']) {
        "폴더 없이 이름만 적는다"
    } else if s.chars().any(|c| c.is_control() || "<>:\"|?*".contains(c)) {
        "이름에 쓸 수 없는 글자가 있음"
    } else if s.ends_with(['.', ' ']) || s.starts_with(' ') {
        "이름이 점이나 빈칸으로 끝남"
    } else if device(s) {
        "Windows 의 장치 이름"
    } else {
        return Ok(s);
    };
    Err(format!("`{}`: {why}", shown.escape_debug()))
}

/// 프로젝트 폴더에서 시작하는 경로를 이름들로 나눈다. 파일 시스템에는 묻지 않는다
pub(crate) fn parts(s: &str) -> Result<Vec<&str>, String> {
    let shown: String = s.chars().take(80).collect();
    let no = |why: &str| Err(format!("`{}`: {why}", shown.escape_debug()));
    if s.chars().count() > PATH {
        return no("너무 긴 경로");
    }
    if s.starts_with(['/', '\\']) || s.contains(':') {
        return no("프로젝트 밖의 파일. 프로젝트 폴더에서 시작하는 경로만 쓴다 (raw/hero.png)");
    }
    let v: Vec<&str> = s.split(['/', '\\']).filter(|p| !p.is_empty() && *p != ".").collect();
    if v.contains(&"..") {
        return no("프로젝트 밖으로 나가는 경로 (`..` 은 쓸 수 없음)");
    }
    if v.is_empty() {
        return no("파일의 경로가 아님");
    }
    v.iter().try_for_each(|p| name(p).map(|_| ()))?;
    Ok(v)
}

fn said(p: &str, e: std::io::Error) -> String {
    format!("{p}: {e}")
}

impl Fence {
    pub fn new(dir: &Path) -> Result<Fence, String> {
        let root = fs::canonicalize(dir).map_err(|e| said(&dir.display().to_string(), e))?;
        if root.is_dir() {
            Ok(Fence { root })
        } else {
            Err(format!("{}: 폴더가 아님", dir.display()))
        }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// 링크를 모두 따라간 위치가 프로젝트 안이면 그 위치
    fn real(&self, path: &Path, shown: &str) -> Result<PathBuf, String> {
        let real = fs::canonicalize(path).map_err(|e| said(shown, e))?;
        if real.starts_with(&self.root) {
            Ok(real)
        } else {
            Err(format!("{shown}: 프로젝트 밖을 가리키는 링크"))
        }
    }

    /// 이 경로가 프로젝트 안의 있는 파일인가. 명령줄에서 사람이 적은 경로를 볼 때 쓴다
    pub fn holds(&self, path: &Path) -> bool {
        fs::canonicalize(path).is_ok_and(|p| p.starts_with(&self.root))
    }

    /// 그 자리에 무엇이든 있는가. 밖을 가리키는 링크도 있는 것이다 (읽으면 오류가 난다)
    pub fn has(&self, path: &str) -> bool {
        parts(path).is_ok_and(|v| fs::symlink_metadata(v.iter().fold(self.root.clone(), |d, p| d.join(p))).is_ok())
    }

    /// 고친 지 얼마나 되었는가
    pub fn age(&self, path: &str) -> Option<std::time::Duration> {
        let at = parts(path).ok()?.iter().fold(self.root.clone(), |d, p| d.join(p));
        fs::symlink_metadata(at).ok()?.modified().ok()?.elapsed().ok()
    }

    /// 프로젝트 안의 파일을 읽는다. `most` 보다 크면 읽지 않는다
    pub fn read(&self, path: &str, most: u64) -> Result<Vec<u8>, String> {
        let at = parts(path)?.iter().fold(self.root.clone(), |d, p| d.join(p));
        let real = self.real(&at, path)?;
        load(&real, path, most)
    }

    pub fn text(&self, path: &str, most: u64) -> Result<String, String> {
        String::from_utf8(self.read(path, most)?).map_err(|_| format!("{path}: UTF-8 글이 아님"))
    }

    /// 폴더 안의 이름들 (순서대로). 폴더가 없으면 비었고, 밖을 가리키면 오류다
    pub fn list(&self, folder: &str, ending: &str) -> Result<Vec<String>, String> {
        let at = parts(folder)?.iter().fold(self.root.clone(), |d, p| d.join(p));
        if fs::symlink_metadata(&at).is_err() {
            return Ok(vec![]);
        }
        let real = self.real(&at, folder)?;
        let all = fs::read_dir(real).map_err(|e| said(folder, e))?;
        let mut v: Vec<String> = all.filter_map(|e| e.ok()?.file_name().into_string().ok()).filter(|n| n.len() > ending.len() && n.to_lowercase().ends_with(ending)).collect();
        v.sort();
        Ok(v)
    }

    /// 쓸 폴더를 한 단계씩 만들며 내려간다. 이미 있는 것이 밖을 가리키면 거기서 멈춘다
    pub fn folder(&self, folder: &str) -> Result<PathBuf, String> {
        let mut at = self.root.clone();
        for p in parts(folder)? {
            at.push(p);
            if fs::symlink_metadata(&at).is_err() {
                // 다른 쪽이 먼저 만들었으면 그것을 검사한다
                if let Err(e) = fs::create_dir(&at) {
                    if e.kind() != std::io::ErrorKind::AlreadyExists {
                        return Err(said(folder, e));
                    }
                }
            }
            at = self.real(&at, folder)?;
            if !at.is_dir() {
                return Err(format!("{folder}: 폴더가 있어야 할 자리에 파일이 있음"));
            }
        }
        Ok(at)
    }

    /// 프로젝트 안에 쓴다. 폴더가 없으면 만든다
    pub fn write(&self, path: &str, bytes: &[u8]) -> Result<(), String> {
        let mut p = parts(path)?;
        let file = p.pop().unwrap();
        let dir = if p.is_empty() { self.root.clone() } else { self.folder(&p.join("/"))? };
        replace(&dir.join(file), bytes).map_err(|e| said(path, e))
    }

    /// 프로젝트 안의 파일 하나를 지운다. 링크이면 가리키는 것이 아니라 링크가 지워진다
    pub fn remove(&self, path: &str) -> Result<(), String> {
        let mut p = parts(path)?;
        let file = p.pop().unwrap();
        let dir = self.real(&p.iter().fold(self.root.clone(), |d, p| d.join(p)), path)?;
        fs::remove_file(dir.join(file)).map_err(|e| said(path, e))
    }

    /// 아직 없는 이름에만 쓴다. 이미 있으면 거짓.
    /// 다 적은 파일에 그 이름을 하나 더 붙인다. 이름 붙이기는 이미 있으면 실패하므로 여럿이 겨루어도 하나만 되고,
    /// 빈 파일이나 반만 적힌 파일이 그 이름으로 보이는 때가 없다
    pub fn create(&self, path: &str, bytes: &[u8]) -> Result<bool, String> {
        let mut p = parts(path)?;
        let file = p.pop().unwrap();
        let to = if p.is_empty() { self.root.clone() } else { self.folder(&p.join("/"))? }.join(file);
        if fs::symlink_metadata(&to).is_ok_and(|m| !m.is_dir()) {
            return Ok(false);
        }
        let tmp = spare(&to);
        let made = fill(&tmp, bytes).and_then(|_| match fs::hard_link(&tmp, &to) {
            // 이름을 더 붙일 수 없는 디스크(FAT)에서는 이름부터 차지하고 적는다
            Err(e) if e.kind() != std::io::ErrorKind::AlreadyExists && fs::symlink_metadata(&to).is_err() => fill(&to, bytes),
            r => r,
        });
        let _ = fs::remove_file(&tmp);
        match made {
            Ok(()) => Ok(true),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => Ok(false),
            Err(e) => Err(said(path, e)),
        }
    }
}

/// 크기를 재며 읽는다
pub fn load(path: &Path, shown: &str, most: u64) -> Result<Vec<u8>, String> {
    // 장치나 파이프는 여는 것만으로 멈출 수 있다
    if !fs::metadata(path).map_err(|e| said(shown, e))?.is_file() {
        return Err(format!("{shown}: 파일이 아님"));
    }
    let f = fs::File::open(path).map_err(|e| said(shown, e))?;
    let mut v = vec![];
    f.take(most + 1).read_to_end(&mut v).map_err(|e| said(shown, e))?;
    if v.len() as u64 > most {
        Err(format!("{shown}: 너무 큼 ({}KB 까지)", most / 1024))
    } else {
        Ok(v)
    }
}

/// 새 파일을 만들어 이름을 바꿔 끼운다. 링크를 따라가 쓰지 않는다.
/// 이름을 바꾸기 전에 내용을 디스크로 내린다. 그러지 않으면 정전 뒤에 이름만 바뀌고 내용은 빈 파일이 남을 수 있다
pub fn replace(to: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if fs::symlink_metadata(to).is_ok_and(|m| m.is_dir()) {
        return Err(std::io::Error::other("같은 이름의 폴더가 있음"));
    }
    let tmp = spare(to);
    let made = fill(&tmp, bytes).and_then(|_| swap(&tmp, to));
    if made.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    made
}

/// 이름을 바꿔 끼운다. Windows 는 다른 프로그램(백신, Studio, 조율자)이 그 파일을 읽는 동안에는 거절한다.
/// 바쁠 때 0.6초까지 붙들고 있는 것을 보았으므로 1.5초까지 다시 해 본다
fn swap(tmp: &Path, to: &Path) -> std::io::Result<()> {
    use std::time::{Duration, Instant};
    let (began, mut wait) = (Instant::now(), 2);
    loop {
        match fs::rename(tmp, to) {
            // 5: 액세스 거부, 32: 다른 프로그램이 쓰는 중
            Err(e) if cfg!(windows) && matches!(e.raw_os_error(), Some(5 | 32)) && began.elapsed() < Duration::from_millis(1500) && !fs::metadata(to).is_ok_and(|m| m.permissions().readonly()) => {
                std::thread::sleep(Duration::from_millis(wait));
                wait = (wait * 2).min(50);
            }
            r => return r,
        }
    }
}

/// 옆에 잠시 둘 이름. 같은 이름을 둘이 쓰지 않는다
fn spare(to: &Path) -> PathBuf {
    use std::sync::atomic::{AtomicU32, Ordering};
    static N: AtomicU32 = AtomicU32::new(0);
    to.with_file_name(format!(".moru-{}-{}.tmp", std::process::id(), N.fetch_add(1, Ordering::Relaxed)))
}

/// 없던 이름에 적고 디스크까지 내린다
fn fill(at: &Path, bytes: &[u8]) -> std::io::Result<()> {
    fs::OpenOptions::new().write(true).create_new(true).open(at).and_then(|mut f| f.write_all(bytes).and_then(|_| if bytes.is_empty() { Ok(()) } else { f.sync_all() }))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 다른 프로그램이 잠깐 붙들고 있는 파일도 바꿔 끼운다. 놓지 않으면 옛것을 그대로 두고 그렇다고 말한다
    #[cfg(windows)]
    #[test]
    fn a_file_being_read_can_still_be_replaced() {
        use std::os::windows::fs::OpenOptionsExt;
        let d = std::env::temp_dir().join(format!("moru-swap-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        let at = d.join("a.json");
        fs::write(&at, "옛것").unwrap();
        // 1: 읽는 것만 함께 하겠다는 것. 이름을 바꾸는 것은 막힌다
        let hold = || fs::OpenOptions::new().read(true).share_mode(1).open(&at).unwrap();
        let held = hold();
        assert!(replace(&at, "새것".as_bytes()).is_err());
        assert_eq!((fs::read_to_string(&at).unwrap().as_str(), fs::read_dir(&d).unwrap().count()), ("옛것", 1));
        let t = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(60));
            drop(held);
        });
        replace(&at, "새것".as_bytes()).unwrap();
        t.join().unwrap();
        assert_eq!(fs::read_to_string(&at).unwrap(), "새것");
        fs::remove_dir_all(&d).unwrap();
    }

    /// 이미 있는 이름에는 쓰지 않고, 여럿이 함께 차지하려 해도 하나만 된다.
    #[test]
    fn a_new_file_never_replaces_another() {
        let d = std::env::temp_dir().join(format!("moru-create-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        let f = Fence::new(&d).unwrap();
        for n in 0..40 {
            let to = format!("a/b/{n}.txt");
            let who: Vec<bool> = std::thread::scope(|s| {
                let all: Vec<_> = (0..4).map(|i| (i, &f, &to)).map(|(i, f, to)| s.spawn(move || f.create(to, format!("{i}").as_bytes()).unwrap())).collect();
                all.into_iter().map(|t| t.join().unwrap()).collect()
            });
            assert_eq!(who.iter().filter(|w| **w).count(), 1, "{who:?}");
            assert_eq!(f.text(&to, 9).unwrap(), who.iter().position(|w| *w).unwrap().to_string());
        }
        // 폴더가 있는 자리는 Windows 에서는 오류, 다른 곳에서는 이미 있음이다
        assert!(f.create("../x", b"").is_err() && f.create("a/b", b"") != Ok(true));
        f.remove("a/b/7.txt").unwrap();
        assert!(f.list("a/b", ".txt").unwrap().len() == 39 && f.remove("a/b/7.txt").is_err() && f.remove("../x").is_err() && f.remove("a/b").is_err());
        fs::remove_dir_all(&d).unwrap();
    }

    /// 새 파일은 다 적힌 채로 나타난다. 빈 파일이 먼저 보이면 그 틈에 다른 이가 끼어들거나 반만 읽는다.
    #[test]
    fn a_new_file_appears_whole() {
        let d = std::env::temp_dir().join(format!("moru-whole-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        let f = Fence::new(&d).unwrap();
        let text = vec![b'x'; 40_000];
        for n in 0..60 {
            let to = format!("{n}.txt");
            std::thread::scope(|s| {
                let seen = s.spawn(|| loop {
                    if let Ok(b) = fs::read(d.join(&to)) {
                        break b.len();
                    }
                });
                assert_eq!(f.create(&to, &text), Ok(true));
                assert_eq!(seen.join().unwrap(), text.len());
            });
        }
        assert!(f.list("", ".tmp").unwrap_or_default().is_empty() && fs::read_dir(&d).unwrap().count() == 60);
        fs::remove_dir_all(&d).unwrap();
    }

    /// 파일 시스템에 묻기 전에 걸러야 하는 꼴들
    #[test]
    fn paths_that_leave_are_refused_by_shape() {
        let bad = [
            "",
            ".",
            "/",
            "\\",
            "..",
            "../x",
            "..\\x",
            "a/../../x",
            "a\\..\\..\\x",
            "a/..\\../x",
            "./../x",
            "../../secret.txt",
            "/etc/passwd",
            "\\Windows\\x",
            "C:/x",
            "C:\\x",
            "c:x",
            "C:",
            "\\\\server\\share\\x",
            "//server/share/x",
            "\\\\?\\C:\\x",
            "\\\\.\\PhysicalDrive0",
            "file:///C:/x",
            "a.png:hidden",
            "a.png::$DATA",
            "NUL",
            "nul.png",
            "art/CON",
            "a/com1.png",
            "LPT9",
            "COM¹",
            "x.",
            "x ",
            "a./b",
            "a /b",
            "a\0b",
            "a\nb",
            "a*b",
            "a|b",
            "<a>",
        ];
        for b in bad {
            assert!(parts(b).is_err(), "{b:?}");
        }
        assert!(parts(&"a".repeat(NAME + 1)).is_err() && parts(&"a/".repeat(PATH)).is_err());
        for (good, n) in [
            ("a.png", 1),
            ("raw/hero.png", 2),
            ("raw\\hero.png", 2),
            ("./raw//hero.png", 2),
            ("그림/주인공 1.png", 2),
            ("console.png", 1),
            ("com10.png", 1),
            ("a..b", 1),
            (".gitignore", 1),
            ("%2e%2e/x", 2),
            ("‥/x", 2),
        ] {
            assert_eq!(parts(good).map(|p| p.len()), Ok(n), "{good}");
        }
        for b in ["a/b", "a\\b", "..", "x:y", "aux"] {
            assert!(name(b).is_err(), "{b}");
        }
    }
}
