//! 결과물 대장(.moru/artifacts.json)의 꼴과, 읽고 쓰는 법. 상태는 적지 않는다: 셈하는 것은 registry.rs 다.
//!
//! 사람의 승인도 여기에 이력으로 남는다. 지금 승인되어 있는지는 적지 않고, 지금 내용의 해시가 승인받은 적이
//! 있는지로 안다. 그래서 옛 내용으로 돌아가면 옛 승인이 되살아난다. 명세만은 `spec.lock` 이 정하고 여기는 언제였는지만 적는다.

use crate::fence::Fence;
use crate::sha::sha256;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

pub const FOLDER: &str = ".moru";
pub const FILE: &str = ".moru/artifacts.json";
pub const BUSY: &str = ".moru/artifacts.busy";
const MOST: u64 = 32 << 20;

/// 사람이 한 번 승인한 것
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Yes {
    /// 승인한 내용
    pub hash: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<u64>,
    /// 2026-12-29T14:08:25Z
    pub at: String,
    /// 어디서 눌렀는가: terminal, studio
    pub via: String,
    /// 그때까지의 마지막 답의 번호 (.moru/reviews). 이보다 뒤에 같은 내용을 거절했으면 승인이 아니다
    #[serde(default, skip_serializing_if = "none")]
    pub after: u32,
    /// 명세를 승인할 때의 소스 파일들. 그 뒤로 무엇이 바뀌었는지 말하는 데 쓴다
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub files: BTreeMap<String, String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    pub kind: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub at: Vec<String>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub hash: String,
    /// 내용의 해시가 바뀔 때만 오른다
    #[serde(default, skip_serializing_if = "nothing")]
    pub version: u64,
    /// 만든 이: {"agent": "animator", "task": 12}. 모르면 없다
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub by: Option<serde_json::Value>,
    /// 마지막으로 확인할 때 기대고 있던 것들과 그때의 버전
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub needs: BTreeMap<String, u64>,
    /// 기계가 통과시킨 내용
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub checked: Option<String>,
    /// 플레이 기록이 닿은 목표들. 다시 돌렸을 때 여기에 닿지 못하면 실패다
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub reached: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub approved: Vec<Yes>,
}

fn nothing(n: &u64) -> bool {
    *n == 0
}
fn none(n: &u32) -> bool {
    *n == 0
}

pub type Ledger = BTreeMap<String, Entry>;

/// 대장. 아직 없으면 None 이고, 있는데 읽을 수 없으면 오류다 (새로 써서 지워 버리지 않는다)
pub fn read(f: &Fence) -> Result<Option<Ledger>, String> {
    if !f.has(FILE) {
        return Ok(None);
    }
    serde_json::from_str(&f.text(FILE, MOST)?).map(Some).map_err(|e| format!("{FILE} 를 읽을 수 없음: {e}"))
}

/// `.moru` 의 파일을 읽어 고치는 일은 한 번에 하나씩 한다. 명령줄과 Studio 가 함께 고쳐도 한쪽의 답이 사라지지 않게
pub fn alone<T>(f: &Fence, work: impl FnOnce() -> Result<T, String>) -> Result<T, String> {
    let end = Instant::now() + Duration::from_secs(5);
    loop {
        // Windows 는 막 지운 파일을 다시 만들려 하면 "이미 있음"이 아니라 거절한다. 그것도 잠시 뒤에 다시 해 본다
        let why = match f.create(BUSY, b"") {
            Ok(true) => break,
            Ok(false) => format!("다른 moru 가 {FOLDER} 를 쓰는 중"),
            Err(e) => e,
        };
        // 고치다가 꺼진 것이 남긴 표시는 치운다. 고치는 일은 몇 밀리초면 끝난다
        if f.age(BUSY).is_some_and(|a| a > Duration::from_secs(30)) {
            let _ = f.remove(BUSY);
        } else if Instant::now() > end {
            return Err(why);
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    let done = work();
    let _ = f.remove(BUSY);
    done
}

/// 대장을 읽어 고치고 쓴다
pub fn edit<T>(f: &Fence, change: impl FnOnce(&mut Ledger) -> Result<T, String>) -> Result<T, String> {
    alone(f, || {
        let mut all = read(f)?.unwrap_or_default();
        let before = all.clone();
        let out = change(&mut all)?;
        if all != before || !f.has(FILE) {
            f.write(FILE, (serde_json::to_string_pretty(&all).unwrap() + "\n").as_bytes())?;
        }
        Ok(out)
    })
}

// ---- 사람이 한 일의 표
//
// AI 가 일하는 동안에도 사람은 승인하고 거절한다. 그때 `spec.lock` 이나 `.moru/` 가 바뀐 것이 사람이 한 일인지 AI 가 파일을 고친 것인지
// 파일만 보아서는 알 수 없다. 그래서 사람의 확인을 지난 함수들이 "이 파일을 이 내용으로"라는 표를 프로젝트 밖에 남긴다.
// AI 에게 준 도구는 프로젝트 밖에 쓰지 못한다. 셸을 가진 프로그램이 흉내 내는 것은 막지 못한다 (docs/SECURITY_MODEL.md)

fn mark(f: &Fence, path: &str, hash: &str) -> std::path::PathBuf {
    let name = sha256(serde_json::to_string(&(f.root(), path, hash)).unwrap().as_bytes());
    std::env::temp_dir().join("moru-by-person").join(name.trim_start_matches("sha256:"))
}

/// 사람이 엔진을 통해 `path` 를 이 내용으로 바꾼다. 쓰기 바로 전에 부른다. 표를 남기지 못해도 하던 일은 한다 (일하는 AI 가 없으면 쓰이지 않는다)
pub fn by_person(f: &Fence, path: &str, bytes: &[u8]) {
    let at = mark(f, path, &sha256(bytes));
    let _ = std::fs::create_dir_all(at.parent().unwrap()).and_then(|_| std::fs::write(at, b""));
}

/// 이 내용은 `since` 뒤에 사람이 적은 것인가
pub fn was_person(f: &Fence, path: &str, hash: &str, since: SystemTime) -> bool {
    // 파일 시스템의 시각은 조금 거칠다
    std::fs::metadata(mark(f, path, hash)).and_then(|m| m.modified()).is_ok_and(|t| t + Duration::from_secs(2) >= since)
}

/// 하루 지난 표를 치운다
pub fn forget_marks() {
    let old = |e: &std::fs::DirEntry| e.metadata().and_then(|m| m.modified()).is_ok_and(|t| t.elapsed().is_ok_and(|a| a > Duration::from_secs(86_400)));
    for e in std::fs::read_dir(std::env::temp_dir().join("moru-by-person")).into_iter().flatten().flatten().filter(old) {
        let _ = std::fs::remove_file(e.path());
    }
}

/// 승인 기록 하나의 표. 대장은 엔진도 적으므로 파일이 아니라 승인마다 표를 남긴다
pub fn yes_mark(name: &str, y: &Yes) -> (String, Vec<u8>) {
    (format!("{FILE}#{name}"), serde_json::to_vec(y).unwrap())
}

/// 지금 (UTC): 2026-12-29T14:08:25Z
pub fn now() -> String {
    stamp(SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs()))
}

/// 1970년부터의 초를 때로
pub fn stamp(secs: u64) -> String {
    let (day, s) = ((secs / 86400) as i64, secs % 86400);
    // 3월에 시작하는 해로 세면 윤날이 해의 끝에 온다 (Howard Hinnant 의 civil_from_days)
    let z = day + 719_468;
    let era = z / 146_097;
    let doe = z % 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let (d, m) = (doy - (153 * mp + 2) / 5 + 1, if mp < 10 { mp + 3 } else { mp - 9 });
    let y = yoe + era * 400 + (m <= 2) as i64;
    format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z", s / 3600, s / 60 % 60, s % 60)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_are_right() {
        for (s, want) in [
            (0, "1970-01-01T00:00:00Z"),
            (951_782_399, "2000-02-28T23:59:59Z"),
            (951_782_400, "2000-02-29T00:00:00Z"),
            (1_735_689_599, "2024-12-31T23:59:59Z"),
            (1_798_553_305, "2026-12-29T14:08:25Z"),
            (4_107_542_400, "2100-03-01T00:00:00Z"),
        ] {
            assert_eq!(stamp(s), want);
        }
    }

    /// 여럿이 함께 적어도 하나도 사라지지 않고, 망가진 대장은 덮어쓰지 않는다
    #[test]
    fn writers_take_turns() {
        let d = std::env::temp_dir().join(format!("moru-ledger-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let f = Fence::new(&d).unwrap();
        assert_eq!(read(&f), Ok(None));
        std::thread::scope(|s| {
            for w in 0..4 {
                let f = &f;
                s.spawn(move || {
                    for n in 0..15 {
                        edit(f, |l| Ok(l.insert(format!("{w}-{n}"), Entry { kind: "map".into(), version: 1, ..Entry::default() }))).unwrap();
                    }
                });
            }
        });
        assert_eq!(read(&f).unwrap().unwrap().len(), 60);
        assert!(!f.has(BUSY));
        assert!(edit(&f, |_| Err::<(), _>("그만".into())).is_err() && !f.has(BUSY));
        std::fs::write(d.join(FILE), "{ 망가짐").unwrap();
        assert!(edit(&f, |l| Ok(l.pop_first())).is_err());
        assert_eq!(std::fs::read_to_string(d.join(FILE)).unwrap(), "{ 망가짐");
        std::fs::remove_dir_all(&d).unwrap();
    }
}
