//! 배포판: 실행기 뒤에 바이트코드를 붙인 파일 하나.

use crate::code::{compile, Code};
use crate::fence;
use crate::project::{self, Level, Project, Verdict};
use crate::{ledger, registry};
use std::path::Path;

const MAGIC: &[u8; 8] = b"MORUGAME";

/// 지금 실행 중인 파일에 게임이 붙어 있으면 꺼낸다
pub fn payload() -> Option<Code> {
    unpack(&std::fs::read(std::env::current_exe().ok()?).ok()?)
}

pub fn unpack(b: &[u8]) -> Option<Code> {
    let rest = b.strip_suffix(MAGIC)?;
    let (rest, len) = rest.split_at(rest.len() - 8);
    let len = u64::from_le_bytes(len.try_into().unwrap()) as usize;
    serde_json::from_slice(&rest[rest.len() - len..]).ok()
}

pub fn pack(mut exe: Vec<u8>, code: &Code) -> Vec<u8> {
    // 콘솔 창이 뜨지 않도록 PE 서브시스템을 GUI(2)로 바꾼다
    if exe.starts_with(b"MZ") {
        let pe = u32::from_le_bytes(exe[0x3c..0x40].try_into().unwrap()) as usize;
        exe[pe + 4 + 20 + 68] = 2;
    }
    let code = serde_json::to_vec(code).unwrap();
    exe.extend(&code);
    exe.extend((code.len() as u64).to_le_bytes());
    exe.extend(MAGIC);
    exe
}

/// 검수를 통과한 뒤에도 결과물 때문에 막히는 까닭들. 대장을 쓰지 않는 프로젝트는 전과 똑같다
fn gate(p: &Project) -> Result<Vec<String>, String> {
    let book = ledger::read(&fence::Fence::new(&p.dir)?)?;
    if !book.is_some_and(|l| registry::begun(&l)) {
        return Ok(vec![]);
    }
    let (shelf, found) = registry::record(p, Some(true), None)?;
    registry::blocked(p, &shelf, &found)
}

/// 전부 검수하고, 통과했고 사람이 승인한 명세일 때만 만든다. 결과물 대장을 쓰면 결과물도 모두 준비되어야 한다.
/// `runner` 는 게임을 붙일 실행기(moru.exe)다.
pub fn build(p: &Project, runner: &Path, to: &Path) -> Result<Verdict, (Verdict, String)> {
    let v = project::verify(p, Level::Full);
    if let Err(e) = v.save(p) {
        return Err((v, format!("검수 결과를 남기지 못함: {e}")));
    }
    if !v.ok() {
        return Err((v, "검수를 통과하지 않은 게임은 배포판을 만들지 않습니다.".into()));
    }
    if v.locked != "승인됨" {
        let m = format!("명세가 {} 상태입니다. 사람이 `moru contract` 로 확인하고 `moru accept` 를 실행해야 합니다.", v.locked);
        return Err((v, m));
    }
    // 결과물 대장을 쓰는 프로젝트면 결과물마다 본다
    match gate(p) {
        Ok(v) if v.is_empty() => {}
        Ok(why) => return Err((v, format!("결과물 {}가지가 아직 준비되지 않아 배포판을 만들지 않습니다:\n  {}", why.len(), why.join("\n  ")))),
        Err(e) => return Err((v, e)),
    }
    let made = std::fs::read(runner).and_then(|exe| fence::replace(to, &pack(exe, &compile(&p.p, false))));
    match made {
        Ok(()) => Ok(v),
        Err(e) => Err((v, format!("{}: {e}", to.display()))),
    }
}
