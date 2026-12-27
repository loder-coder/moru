//! 배포판: 실행기 뒤에 바이트코드를 붙인 파일 하나.

use crate::code::{compile, Code};
use crate::fence;
use crate::project::{self, Level, Project, Verdict};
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

/// 전부 검수하고, 통과했고 사람이 승인한 명세일 때만 만든다.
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
    let made = std::fs::read(runner).and_then(|exe| fence::replace(to, &pack(exe, &compile(&p.p, false))));
    match made {
        Ok(()) => Ok(v),
        Err(e) => Err((v, format!("{}: {e}", to.display()))),
    }
}
