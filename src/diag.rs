//! 진단: AI가 읽고 바로 고칠 수 있도록 코드·위치·이유·반례·고칠 방향을 구조로 준다.

use serde::Serialize;
use serde_json::Value;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, serde::Deserialize)]
pub struct Loc {
    pub file: u16,
    pub line: u32,
    pub col: u32,
}

#[derive(Clone, Debug, Serialize)]
pub struct Diag {
    pub code: &'static str,
    #[serde(skip)]
    pub loc: Loc,
    pub at: String,
    pub message: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub source: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub context: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub counterexample: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reproduced: Option<Value>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub hint: String,
}

impl Diag {
    pub fn new(code: &'static str, loc: Loc, message: impl Into<String>) -> Diag {
        Diag {
            code,
            loc,
            at: String::new(),
            message: message.into(),
            source: String::new(),
            context: None,
            counterexample: None,
            reproduced: None,
            hint: String::new(),
        }
    }
    pub fn hint(mut self, h: impl Into<String>) -> Diag {
        self.hint = h.into();
        self
    }
}

/// 원본 파일들. 진단에 줄 내용을 붙인다.
#[derive(Clone, Default)]
pub struct Sources {
    pub names: Vec<String>,
    pub texts: Vec<String>,
}

impl Sources {
    pub fn at(&self, l: Loc) -> String {
        match self.names.get(l.file as usize) {
            Some(n) if l.line > 0 => format!("{n}:{}:{}", l.line, l.col),
            _ => String::new(),
        }
    }
    pub fn fill(&self, d: &mut Diag) {
        d.at = self.at(d.loc);
        if d.loc.line > 0 {
            if let Some(t) = self.texts.get(d.loc.file as usize) {
                d.source = t.lines().nth(d.loc.line as usize - 1).unwrap_or("").trim().to_string();
            }
        }
    }
}
