//! 기록에 남기기 전에 씻는다. 이 컴퓨터의 경로와 열쇠처럼 보이는 글자는 기록에 남지 않는다.

use serde_json::Value;
use std::path::Path;

pub struct Clean {
    /// 찾을 글자와 바꿀 글자. 긴 것부터
    places: Vec<(String, &'static str)>,
}

/// 글 하나의 길이
const LONG: usize = 4000;

/// 열쇠의 앞머리들. 뒤에 글자가 이만큼 이어지면 열쇠로 본다
const KEYS: [(&str, usize); 14] = [
    ("sk-", 16),
    ("sk_", 16),
    ("rk_", 16),
    ("ghp_", 16),
    ("gho_", 16),
    ("ghs_", 16),
    ("github_pat_", 16),
    ("glpat-", 16),
    ("xoxb-", 10),
    ("xoxp-", 10),
    ("AKIA", 16),
    ("AIza", 20),
    ("eyJ", 30),
    ("Bearer ", 16),
];

impl Clean {
    pub fn new(dir: &Path) -> Clean {
        let mut places = vec![];
        let mut add = |p: String, to: &'static str| {
            let p = p.trim_start_matches(r"\\?\").trim_end_matches(['/', '\\']).to_string();
            if p.len() > 3 {
                places.extend([p.replace('\\', "/"), p.replace('\\', r"\\"), p].map(|p| (p, to)));
            }
        };
        add(dir.display().to_string(), ".");
        dir.canonicalize().into_iter().for_each(|d| add(d.display().to_string(), "."));
        // 임시 폴더의 이름은 짧은 꼴(ABCDEF~1)일 때가 있다
        add(std::env::temp_dir().display().to_string(), "(임시)");
        ["USERPROFILE", "HOME"].iter().filter_map(std::env::var_os).for_each(|h| add(Path::new(&h).display().to_string(), "~"));
        // 같은 것은 한 번만. 프로젝트가 집 안에 있으면 프로젝트가 먼저다
        places.sort_by(|a, b| b.0.len().cmp(&a.0.len()).then(a.cmp(b)));
        places.dedup();
        Clean { places }
    }

    pub fn text(&self, s: &str) -> String {
        let mut s = s.to_string();
        for (from, to) in &self.places {
            s = swap(&s, from, to);
        }
        for (k, n) in KEYS {
            s = hide(&s, k, n);
        }
        if s.contains("PRIVATE KEY-----") {
            s = "(가림: 개인 열쇠)".into();
        }
        let long = s.chars().count();
        if long > LONG {
            s = s.chars().take(LONG).collect::<String>() + &format!(" .. ({long}자)");
        }
        s
    }

    pub fn value(&self, v: &Value) -> Value {
        match v {
            Value::String(s) => self.text(s).into(),
            Value::Array(a) => a.iter().map(|v| self.value(v)).collect(),
            Value::Object(m) => m.iter().map(|(k, v)| (self.text(k), self.value(v))).collect::<serde_json::Map<_, _>>().into(),
            v => v.clone(),
        }
    }
}

/// 대소문자를 가리지 않고 바꾼다. Windows 의 경로는 그렇게 적힌다
fn swap(s: &str, from: &str, to: &str) -> String {
    // 아스키만 접으므로 자리가 밀리지 않는다
    let (low, want) = (s.to_ascii_lowercase(), from.to_ascii_lowercase());
    let (mut out, mut at) = (String::new(), 0);
    while let Some(i) = low[at..].find(&want) {
        out += &s[at..at + i];
        out += to;
        at += i + want.len();
    }
    out + &s[at..]
}

fn hide(s: &str, key: &str, least: usize) -> String {
    let (mut out, mut at) = (String::new(), 0);
    while let Some(i) = s[at..].find(key) {
        let from = at + i;
        let tail = &s[from + key.len()..];
        let n: usize = tail.chars().take_while(|c| c.is_ascii_alphanumeric() || "_-./+=".contains(*c)).map(|c| c.len_utf8()).sum();
        let starts = !s[..from].chars().next_back().is_some_and(|c| c.is_ascii_alphanumeric());
        out += &s[at..from];
        if n >= least && starts {
            out += "(가림)";
        } else {
            out += &s[from..from + key.len() + n];
        }
        at = from + key.len() + n;
    }
    out + &s[at..]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_personal_is_written() {
        let c = Clean {
            places: vec![(r"C:\Users\kim\game".into(), "."), (r"C:\\Users\\kim\\game".into(), "."), ("C:/Users/kim/game".into(), "."), (r"C:\Users\kim".into(), "~"), ("C:/Users/kim".into(), "~")],
        };
        for (from, to) in [
            (r"C:\Users\kim\game\art\한글.png", r".\art\한글.png"),
            ("c:/users/KIM/game/src/a.moru 를 고침", "./src/a.moru 를 고침"),
            (r#"{"p":"C:\\Users\\kim\\game\\x"}"#, r#"{"p":".\\x"}"#),
            ("C:/Users/kim/.config", "~/.config"),
            ("Authorization: Bearer abcdefghijklmnopqrstuvwxyz", "Authorization: (가림)"),
            ("AKIAABCDEFGHIJKLMNOP", "(가림)"),
            ("ask-me-anything-please-now task-force-of-the-year", "ask-me-anything-please-now task-force-of-the-year"),
            ("sk-short", "sk-short"),
        ] {
            assert_eq!(c.text(from), to);
        }
        // 열쇠처럼 생긴 글자를 저장소에 그대로 적어 두지 않는다
        assert_eq!(c.text(&format!("열쇠는 sk-ant-{} 이다", "a1".repeat(20))), "열쇠는 (가림) 이다");
        assert_eq!(c.value(&serde_json::json!({ "a": ["C:/Users/kim/game/x", 3] })), serde_json::json!({ "a": ["./x", 3] }));
        assert!(c.text(&"가".repeat(5000)).ends_with(".. (5000자)"));
        assert!(!c.text("-----BEGIN RSA PRIVATE KEY-----\nabc").contains("abc"));
    }
}
