//! 연 프로젝트 하나. 파일은 엔진의 울타리(Fence)를 지나서만 읽는다.
//!
//! 프로젝트를 여는 것은 그 폴더의 `src/` `spec/` `art/` 와 `spec.lock` 을 읽어 검수하고 VM 에서 돌리는 것까지다.
//! 게임에는 파일이나 네트워크에 닿는 길이 없고, 폴더에 든 스크립트나 설정은 실행하지 않는다.
//! 여는 것만으로는 아무것도 쓰지 않는다. 쓰는 것은 사람의 답(거절과 수정 요청과 주석은 `.moru/reviews/` 에, 승인은
//! 확인 창을 지난 뒤 엔진의 승인 함수가 `spec.lock` 과 대장에), 그리고 [검수하기] 를 눌렀을 때 `moru check` 와 같은 기록이다.

use crate::consent::{self, Asked, Target};
use crate::crew::{Crew, Runtime};
use moru::approval::Proposal;
use moru::fence::Fence;
use moru::project::{self, verify, Level, Project};
use moru::registry::{self, Found, Input};
use moru::review::{self, Answer, Review};
use moru::work::contract::{AGENTS, POLICY, TASKS};
use moru::{candidates, ledger};
use serde_json::{json, Value};
use std::fs;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

/// 보여 줄 글 하나의 크기
const TEXT: u64 = 4 << 20;

pub struct Folder {
    pub dir: PathBuf,
    fence: Fence,
}

/// 검수한 결과
pub struct Checked {
    /// `moru check --fast --json` 과 같다
    pub check: Value,
    /// 승인 영역에 보일 것
    pub approval: Value,
    pub asked: Option<Asked>,
    pub project: Option<Project>,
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

    /// 다시 검수해야 하는 파일들
    pub fn stamp(&self) -> Stamp {
        let art = self.list("art", "").unwrap_or_default();
        self.seen(self.files().unwrap_or_default().into_iter().chain(art).chain(["spec.lock".into()]))
    }

    /// 대장을 다시 셈해야 하는 파일들. 게임의 검수와는 상관없다
    pub fn book(&self) -> Stamp {
        let list = |d: &str| self.list(d, "").unwrap_or_default();
        let sets = list(candidates::FOLDER).into_iter().flat_map(|d| list(&d));
        self.seen([ledger::FILE.to_string()].into_iter().chain(list(review::FOLDER)).chain(sets).chain(list("design")).chain(list("proof/play")))
    }

    /// 작업의 처지를 다시 셈해야 하는 파일들
    pub fn staff(&self) -> Stamp {
        let list = |d: &str| self.list(d, "").unwrap_or_default();
        let inside = [AGENTS, TASKS].into_iter().flat_map(list).collect::<Vec<_>>();
        self.seen([POLICY.to_string()].into_iter().chain(inside.iter().flat_map(|d| list(d))))
    }

    pub fn crew(&self, p: Option<&Project>, runtime: &Runtime) -> Result<Arc<Crew>, String> {
        let made = catch_unwind(AssertUnwindSafe(|| Crew::of(&self.dir, &self.fence, p, runtime)));
        made.unwrap_or(Err("작업을 셈하다가 엔진 안에서 문제가 생겼습니다".into())).map(Arc::new)
    }

    fn seen(&self, all: impl Iterator<Item = String>) -> Stamp {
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
    pub fn check(&self) -> Checked {
        let p = match self.load() {
            Ok(p) => p,
            Err(check) => return Checked { check, approval: consent::unreadable(), asked: None, project: None },
        };
        let v = verify(&p, Level::Fast);
        let check = v.json(&p.p);
        match Proposal::of(p.clone()) {
            Ok(ask) => {
                let asked = Asked::of(ask, &v, &self.name());
                Checked { check, approval: asked.view.clone(), asked: Some(asked), project: Some(p) }
            }
            Err(e) => Checked { check, approval: json!({ "is": "failed", "can": false, "why": [format!("승인 기록을 읽을 수 없습니다: {e}")] }), asked: None, project: Some(p) },
        }
    }

    /// 거절이나 수정 요청을 적는다
    pub fn refuse(&self, to: Target, answer: Answer, say: &str) -> Result<u32, String> {
        self.keep(&Review { candidate: to.candidate, ..review::plain(&to.of, to.version, &to.hash, answer, say)? })
    }
    pub fn keep(&self, r: &Review) -> Result<u32, String> {
        review::add(&self.fence, r)
    }

    /// 대장을 쓰기 시작한다. 아무것도 승인하지 않는다
    pub fn begin(&self) -> Result<(), String> {
        let p = self.load().map_err(|_| "소스에 오류가 있어 대장을 시작할 수 없습니다")?;
        registry::record(&p, None, None).map(|_| ())
    }

    /// `moru check` 와 같은 검수를 하고 기록한다. 목표마다 30초까지 걸린다
    pub fn inspect(&self) -> Result<(Input, Found, bool), String> {
        let p = self.load().map_err(|_| "소스에 오류가 있어 검수할 수 없습니다")?;
        let input = Input::of(&p)?;
        let v = verify(&p, Level::Full);
        v.save(&p).map_err(|e| format!("검수 결과를 남기지 못함: {e}"))?;
        let found = if ledger::read(&self.fence)?.is_some_and(|l| registry::begun(&l)) { registry::record(&p, Some(v.ok()), None)?.1 } else { Found::new() };
        Ok((input, found, v.ok()))
    }

    pub fn fence(&self) -> &Fence {
        &self.fence
    }
}
