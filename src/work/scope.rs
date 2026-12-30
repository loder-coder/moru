//! 어디에 쓸 수 있는가. 경로의 꼴(`art/*.png`)과, 어떤 정의로도 얻을 수 없는 자리.
//!
//! 허락은 까다롭게, 금지는 너그럽게 맞춘다: 허락은 대소문자까지 같아야 하고, 금지는 대소문자가 달라도 막는다.

use crate::fence;
use serde::{Deserialize, Serialize};
use std::fmt;

/// 프로젝트 안의 경로들을 가리키는 꼴. `*` 는 이름 안에서, `**` 는 맨 끝에서 그 아래 전부를 뜻한다.
/// 첫 폴더는 늘 글자로 적혀 있다. 그래서 프로젝트의 맨 위(`spec.lock`)를 가리키는 꼴은 만들 수 없다
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Pattern(String);

impl TryFrom<String> for Pattern {
    type Error = String;
    fn try_from(s: String) -> Result<Pattern, String> {
        Pattern::new(&s)
    }
}
impl From<Pattern> for String {
    fn from(p: Pattern) -> String {
        p.0
    }
}
impl fmt::Display for Pattern {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl Pattern {
    pub fn new(s: &str) -> Result<Pattern, String> {
        let no = |m: &str| Err(format!("`{}`: {m}", s.escape_debug()));
        let v: Vec<&str> = s.split('/').collect();
        if v.len() < 2 || v.iter().any(|p| p.is_empty()) {
            return no("폴더로 시작하는 경로여야 함 (art/hero.png, art/*.png)");
        }
        if v[0].contains('*') {
            return no("첫 폴더는 글자로 적어야 함");
        }
        if let Some(why) = guarded(&s.replace('*', "x")) {
            return no(why);
        }
        for (i, p) in v.iter().enumerate() {
            if *p == "**" && i + 1 == v.len() {
                continue;
            }
            if p.contains("**") {
                return no("`**` 는 맨 끝에만 쓸 수 있음");
            }
            // AI 도구의 권한 문법에서 뜻이 있는 글자는 받지 않는다. 우리가 읽은 뜻과 그쪽이 읽은 뜻이 달라진다
            if let Some(c) = p.chars().find(|c| !(c.is_alphanumeric() || "_-. *".contains(*c))) {
                return no(&format!("쓸 수 없는 글자 `{}`", c.escape_debug()));
            }
            if p.starts_with('.') {
                return no("점으로 시작하는 이름에는 권한을 줄 수 없음");
            }
            fence::name(&p.replace('*', "x"))?;
        }
        Ok(Pattern(s.into()))
    }

    pub fn text(&self) -> &str {
        &self.0
    }

    /// 꼴이 아니라 파일 하나를 가리키는가
    pub fn exact(&self) -> bool {
        !self.0.contains('*')
    }

    /// 이 경로가 꼴에 맞는가. 디스크에 적힌 이름 그대로여야 한다
    pub fn holds(&self, path: &str) -> bool {
        !path.contains('*') && !path.split('/').any(|p| p.starts_with('.')) && inside(path, &self.0) && guarded(path).is_none()
    }

    /// 이 꼴이 뜻하는 경로가 모두 저 꼴 안인가. 모르겠으면 아니라고 한다
    pub fn within(&self, wide: &Pattern) -> bool {
        inside(&self.0, &wide.0)
    }

    /// 두 꼴이 함께 뜻하는 경로가 있는가
    pub fn meets(&self, other: &Pattern) -> bool {
        let (a, b): (Vec<&str>, Vec<&str>) = (self.0.split('/').collect(), other.0.split('/').collect());
        for i in 0.. {
            match (a.get(i), b.get(i)) {
                (None, None) => return true,
                (Some(&"**"), Some(_)) | (Some(_), Some(&"**")) => return true,
                (Some(x), Some(y)) if meet(x, y) => {}
                _ => return false,
            }
        }
        unreachable!()
    }
}

/// `narrow` 의 `*` 는 `wide` 의 `*` 만 받는다. 그래서 좁은 쪽이 꼴이어도 답이 맞다
fn inside(narrow: &str, wide: &str) -> bool {
    let (a, b): (Vec<&str>, Vec<&str>) = (narrow.split('/').collect(), wide.split('/').collect());
    let deep = b.last() == Some(&"**");
    let fixed = if deep { &b[..b.len() - 1] } else { &b[..] };
    if if deep { a.len() <= fixed.len() } else { a.len() != fixed.len() || a.last() == Some(&"**") } {
        return false;
    }
    a.iter().zip(fixed).all(|(x, y)| *x != "**" && glob(x, y))
}

/// 이름 하나가 꼴에 맞는가
fn glob(name: &str, wide: &str) -> bool {
    let mut parts = wide.split('*');
    let first = parts.next().unwrap();
    let Some(mut rest) = name.strip_prefix(first) else { return false };
    let mut parts: Vec<&str> = parts.collect();
    let Some(last) = parts.pop() else { return rest.is_empty() };
    for p in parts {
        let Some(at) = rest.find(p) else { return false };
        rest = &rest[at + p.len()..];
    }
    rest.ends_with(last)
}

/// `*` 가 양쪽에 있어도 함께 맞는 이름이 있는가
fn meet(a: &str, b: &str) -> bool {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    let mut ok = vec![vec![false; b.len() + 1]; a.len() + 1];
    for i in (0..=a.len()).rev() {
        for j in (0..=b.len()).rev() {
            ok[i][j] = match (a.get(i), b.get(j)) {
                (None, None) => true,
                (Some('*'), y) => ok[i + 1][j] || y.is_some() && ok[i][j + 1],
                (x, Some('*')) => ok[i][j + 1] || x.is_some() && ok[i + 1][j],
                (Some(x), Some(y)) => x == y && ok[i + 1][j + 1],
                _ => false,
            };
        }
    }
    ok[0][0]
}

/// 어떤 에이전트도 쓸 수 없는 자리면 까닭. 여기가 바뀌면 되돌린다
pub fn guarded(path: &str) -> Option<&'static str> {
    let low = path.to_lowercase();
    let first = low.split('/').next().unwrap_or("");
    if first == "spec.lock" {
        return Some("명세의 승인은 사람만 한다");
    }
    if first == ".moru" {
        return Some("승인 기록, 정의, 정책, 실행 기록이 있는 자리");
    }
    if first == ".git" {
        return Some("git 이 스스로 돌리는 스크립트와 설정이 있는 자리");
    }
    if [".claude", ".mcp.json", "claude.md", "agents.md"].contains(&first) {
        return Some("AI 도구의 권한과 안내가 있는 자리");
    }
    secret(path).then_some("인증 정보처럼 보이는 파일")
}

/// AI 도구에 읽지 말라고 넘길 꼴들. `secret` 과 짝이다
pub const SECRETS: [&str; 12] =
    ["**/.env", "**/.env.*", "**/*.pem", "**/*.key", "**/*.pfx", "**/*.p12", "**/*.keystore", "**/id_rsa*", "**/id_ed25519*", "**/credentials*.json", "**/.npmrc", "**/.netrc"];

/// 인증 정보처럼 보이는 이름. 읽히지도, 남겨 두지도 않는다
pub fn secret(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or("").to_lowercase();
    SECRETS.iter().any(|s| glob(&name, s.strip_prefix("**/").unwrap()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(s: &str) -> Pattern {
        Pattern::new(s).unwrap()
    }

    #[test]
    fn only_plain_folders_can_be_granted() {
        for bad in [
            "",
            "*",
            "**",
            "a",
            "spec.lock",
            "*/x",
            "**/x",
            "/art/x",
            "art/",
            "art//x",
            "../x",
            "art/../x",
            "art/./x",
            "C:/x",
            "\\\\s\\x",
            "art\\x",
            "art/a:b",
            "art/NUL",
            "art/nul.png",
            "art/x.",
            "art/**/x",
            "art/a**",
            ".moru/x",
            ".MORU/tasks/**",
            ".git/hooks/x",
            ".claude/**",
            "art/.env",
            "art/.hidden",
            "keys/id_rsa",
            "keys/a.pem",
            "art/a,b",
            "art/(a)",
            "art/a!",
            "art/[ab].png",
            "art/{a,b}",
            "art/a\nb",
            "art/a?",
        ] {
            assert!(Pattern::new(bad).is_err(), "{bad:?}");
        }
        for good in ["art/*.png", "art/hero.png", "src/**", "design/한글 이름.md", "proof/play/*.trace", "art/a-*_b.png"] {
            assert_eq!(p(good).text(), good);
        }
    }

    #[test]
    fn a_path_fits_only_as_written() {
        assert!(p("art/*.png").holds("art/hero.png") && !p("art/*.png").holds("art/.png"));
        for no in ["art/x/hero.png", "art/hero.PNG", "Art/hero.png", "art/hero.png.exe", "art/hero", "src/hero.png", "art/*.png"] {
            assert!(!p("art/*.png").holds(no), "{no}");
        }
        assert!(p("src/**").holds("src/a/b/c.moru") && !p("src/**").holds("src") && !p("src/**").holds("srcs/a"));
        assert!(!p("src/**").holds("src/keys/a.pem") && !p("src/**").holds("src/.env"));
        assert!(p("art/a*b*c").holds("art/a1b2c") && p("art/a*b*c").holds("art/abc") && !p("art/a*b*c").holds("art/acb") && !p("art/ab*ba").holds("art/aba"));
    }

    #[test]
    fn narrower_and_overlapping() {
        for (a, b, yes) in [
            ("art/hero.png", "art/*.png", true),
            ("art/hero*.png", "art/*.png", true),
            ("art/*.png", "art/hero*.png", false),
            ("art/*", "art/*.png", false),
            ("art/*.png", "art/**", true),
            ("art/**", "art/*", false),
            ("art/**", "art/**", true),
            ("art/a/**", "art/**", true),
            ("art/**", "art/a/**", false),
            ("src/game.moru", "art/**", false),
            ("art/a*", "art/a*a*", false),
        ] {
            assert_eq!(p(a).within(&p(b)), yes, "{a} ⊂ {b}");
        }
        for (a, b, yes) in [
            ("art/*.png", "art/hero*", true),
            ("art/a*", "art/*b", true),
            ("art/a*", "art/b*", false),
            ("art/**", "art/x/y.png", true),
            ("art/x/*", "art/*", false),
            ("art/hero.png", "art/hero.png", true),
            ("src/**", "art/**", false),
        ] {
            assert_eq!((p(a).meets(&p(b)), p(b).meets(&p(a))), (yes, yes), "{a} ∩ {b}");
        }
    }

    /// 좁다고 한 꼴에 맞는 이름은 넓은 꼴에도 맞아야 한다. 아무렇게나 만든 꼴로 견준다
    #[test]
    fn within_never_lies() {
        let mut r = crate::sim::Rng(7);
        let mut word = |n: u64| {
            let mut s = String::new();
            for _ in 0..r.below(n) + 1 {
                let c = ["a", "b", "*"][r.below(3) as usize];
                // 별이 이어지면 다른 뜻이 된다
                s += if s.ends_with('*') && c == "*" { "a" } else { c };
            }
            s
        };
        let names: Vec<String> = (0..300).map(|_| word(6).replace('*', "b")).collect();
        let mut narrow = 0;
        for _ in 0..4000 {
            let (a, b) = (word(5), word(5));
            let (pa, pb) = (p(&format!("x/{a}")), p(&format!("x/{b}")));
            let both = names.iter().filter(|n| glob(n, &a) && glob(n, &b)).count();
            if pa.within(&pb) {
                narrow += 1;
                assert!(names.iter().all(|n| !glob(n, &a) || glob(n, &b)), "{a} ⊂ {b}");
            }
            assert!(both == 0 || pa.meets(&pb), "{a} ∩ {b}");
        }
        assert!(narrow > 300, "{narrow}");
    }

    #[test]
    fn some_places_are_never_granted() {
        for no in [
            "spec.lock",
            "SPEC.LOCK",
            ".moru/artifacts.json",
            ".Moru/x",
            ".git/hooks/pre-commit",
            ".claude/settings.json",
            ".mcp.json",
            "CLAUDE.md",
            "AGENTS.md",
            "a/.env",
            ".env.local",
            "k/server.PEM",
            "id_rsa.pub",
            "x/credentials-prod.json",
        ] {
            assert!(guarded(no).is_some(), "{no}");
        }
        for ok in ["spec/spec.moru", "art/key.png", "src/env.moru", "design/credentials.md", "art/spec.lock"] {
            assert!(guarded(ok).is_none(), "{ok}");
        }
    }
}
