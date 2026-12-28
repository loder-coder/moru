//! 연 프로젝트 하나. 파일은 엔진의 울타리(Fence)를 지나서만 읽는다.
//!
//! 프로젝트를 여는 것은 그 폴더의 `src/` `spec/` `art/` 와 `spec.lock` 을 읽어 검수하고 VM 에서 돌리는 것까지다.
//! 게임에는 파일이나 네트워크에 닿는 길이 없고, 폴더에 든 스크립트나 설정은 실행하지 않는다.
//! 여기서는 아무것도 쓰지 않는다. 승인은 사람이 터미널에서 `moru accept` 로 하며, Studio 에는 그 길이 없다.

use moru::fence::Fence;
use moru::project::{self, verify, Level, Project};
use serde_json::{json, Value};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// 보여 줄 글 하나의 크기
const TEXT: u64 = 4 << 20;

pub struct Folder {
    pub dir: PathBuf,
    fence: Fence,
}

/// 검수에 쓰이는 파일마다 이름, 크기, 고친 때
pub type Stamp = Vec<(String, u64, Option<SystemTime>)>;

impl Folder {
    pub fn open(dir: &Path) -> Result<Folder, String> {
        let dir = std::path::absolute(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        let f = Folder { fence: Fence::new(&dir)?, dir };
        if f.files()?.iter().any(|n| n.starts_with("src/")) {
            Ok(f)
        } else {
            Err(format!("{}: Moru 프로젝트가 아닙니다. `src` 폴더에 .moru 파일이 있어야 합니다. 새 프로젝트는 `moru new 이름` 으로 만듭니다", f.dir.display()))
        }
    }

    pub fn name(&self) -> String {
        self.dir.file_name().map_or_else(|| self.dir.display().to_string(), |n| n.to_string_lossy().into())
    }

    fn list(&self, folder: &str, ending: &str) -> Result<Vec<String>, String> {
        Ok(self.fence.list(folder, ending)?.into_iter().map(|n| format!("{folder}/{n}")).collect())
    }

    /// 소스와 명세의 파일들: `src/game.moru`
    pub fn files(&self) -> Result<Vec<String>, String> {
        Ok([self.list("src", ".moru")?, self.list("spec", ".moru")?].concat())
    }

    /// 목록에 있는 파일의 글
    pub fn text(&self, file: &str) -> Result<String, String> {
        if self.files()?.iter().any(|f| f == file) {
            self.fence.text(file, TEXT)
        } else {
            Err(format!("`{}`: 이 프로젝트의 소스나 명세가 아님", file.escape_debug()))
        }
    }

    pub fn stamp(&self) -> Stamp {
        let art = self.list("art", "").unwrap_or_default();
        let all = self.files().unwrap_or_default().into_iter().chain(art).chain(["spec.lock".into()]);
        let one = |n: String| {
            let path = self.dir.join(&n);
            let m = self.fence.holds(&path).then(|| fs::metadata(path).ok())??;
            Some((n, m.len(), m.modified().ok()))
        };
        all.filter_map(one).collect()
    }

    /// 소스를 읽는다. 오류는 `moru check --json` 과 같은 꼴이다
    pub fn load(&self) -> Result<Project, Value> {
        match project::open(&self.dir) {
            Ok(Ok(p)) => Ok(p),
            Ok(Err(errors)) => Err(json!({ "status": "INVALID", "errors": errors })),
            Err(e) => Err(json!({ "status": "INVALID", "errors": [{ "message": e }] })),
        }
    }

    /// 증명하고 시나리오를 돌린다 (`moru check --fast` 와 같은 검수). 목표 찾기와 퍼징은 하지 않으므로 최종 판정이 아니다
    pub fn check(&self) -> (Value, Option<Project>) {
        match self.load() {
            Ok(p) => (verify(&p, Level::Fast).json(&p.p), Some(p)),
            Err(e) => (e, None),
        }
    }
}
