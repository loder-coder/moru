//! 끝났는지 보는 것. AI 의 보고는 말일 뿐이고, 통과시키는 것은 여기서 직접 돌린 결과뿐이다.
//!
//! 증거에는 다섯 가지가 있다. proved 는 증명기, ran 은 여기서 돌린 것, seen 은 이번에 정말 부른 관찰 도구, approved 는 사람에게서만 나온다.
//! AI 가 스스로 proved 나 approved 라고 적으면 judged(의견)로 내려 적고, 그렇게 주장했다는 것을 함께 남긴다.

use super::contract::Check;
use super::scope::Pattern;
use super::tree::Tree;
use crate::code::compile;
use crate::fence::Fence;
use crate::project::{self, diags, Level, Project, Verdict};
use crate::registry::{self, Shelf};
use crate::{art, picture, sim, view};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::time::Duration;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Proved,
    Ran,
    Seen,
    Judged,
    Approved,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Evidence {
    pub kind: Kind,
    pub what: String,
    /// 확인한 것이면 통과했는가. AI 의 말에는 없다
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ok: Option<bool>,
    /// "moru" 이거나 정의의 id
    pub by: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub detail: String,
    /// AI 가 이렇게 주장했지만 받아들이지 않은 종류
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub claimed: Option<Kind>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    Done,
    Failed,
    /// 사람의 답이 있어야 이어 갈 수 있다. 실패가 아니다
    Blocked,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Claim {
    pub kind: Kind,
    pub what: String,
    #[serde(default)]
    pub log: Option<String>,
    #[serde(default)]
    pub file: Option<String>,
}

/// AI 의 보고
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Report {
    pub status: Status,
    pub files: Vec<String>,
    #[serde(default)]
    pub evidence: Vec<Claim>,
    #[serde(default)]
    pub guesses: Vec<String>,
    #[serde(default)]
    pub questions: Vec<String>,
}

/// AI 에게 청하는 보고의 꼴. 증명과 승인은 적을 칸이 없다
pub fn schema() -> Value {
    let texts = |about: &str| json!({ "type": "array", "items": { "type": "string" }, "description": about });
    json!({
        "type": "object",
        "additionalProperties": false,
        "required": ["status", "files", "evidence", "guesses", "questions"],
        "properties": {
            "status": { "enum": ["done", "failed", "blocked"], "description": "done: 만들 것을 다 만들었다 (확인과 승인은 그 뒤에 다른 이가 한다). failed: 만들지 못했다. blocked: 사람의 답을 듣지 않고는 만들 수 없다 (questions 에 적는다)" },
            "files": texts("이번에 정말 만들거나 고친 파일. 프로젝트 폴더에서 시작하는 경로"),
            "evidence": {
                "type": "array",
                "description": "무엇을 보고 다 되었다고 생각하는가. 기계의 확인은 따로 다시 한다",
                "items": {
                    "type": "object",
                    "additionalProperties": false,
                    "required": ["kind", "what"],
                    "properties": { "kind": { "enum": ["ran", "seen", "judged"], "description": "ran: 도구를 돌림. seen: 화면이나 상태를 봄. judged: 내 의견" }, "what": { "type": "string" } },
                },
            },
            "guesses": texts("요청에 없어서 짐작으로 정한 것과, 요청과 조금이라도 다르게 한 것. 사람에게 그대로 보인다"),
            "questions": texts("blocked 일 때 사람에게 물을 것. 승인해 달라는 말은 적지 않는다"),
        },
    })
}

/// 게임을 보거나 듣는 도구
const EYES: [&str; 8] = ["moru:game_shot", "moru:game_state", "moru:game_step", "moru:game_inspect", "moru:game_events", "moru:game_metrics", "moru:game_compare", "moru:art_check"];

/// AI 의 주장을 증거로 옮긴다. `used` 는 이번에 정말 부르고 답을 받은 도구들이다
pub fn claims(r: &Report, who: &str, used: &[String]) -> Vec<Evidence> {
    let one = |c: &Claim| {
        let real = c.kind == Kind::Seen && used.iter().any(|u| EYES.contains(&u.as_str()));
        let kind = if real { Kind::Seen } else { Kind::Judged };
        let claimed = (kind != c.kind).then_some(c.kind);
        let detail = match claimed {
            Some(Kind::Proved | Kind::Approved) => "AI 가 적을 수 없는 증거라 의견으로 내림",
            Some(Kind::Seen) => "이번에 화면이나 그림을 보는 도구를 쓰지 않아 의견으로 내림",
            Some(_) => "다시 돌린 것만 인정하므로 의견으로 내림",
            None => "",
        };
        Evidence { kind, what: c.what.chars().take(500).collect(), ok: None, by: who.into(), detail: detail.into(), claimed }
    };
    r.evidence.iter().take(50).map(one).collect()
}

/// 확인할 때 보는 것들
pub struct Scene<'a> {
    pub p: &'a Project,
    pub f: &'a Fence,
    pub shelf: &'a Shelf,
    /// 지금 있는 파일들
    pub now: &'a Tree,
    /// 이 작업이 만들거나 고친 결과물의 이름
    pub made: &'a [String],
    /// 전체 검수는 오래 걸리므로 한 번만 한다
    pub full: Option<Verdict>,
}

fn one(kind: Kind, what: String, r: Result<String, String>) -> Evidence {
    let (ok, detail) = match r {
        Ok(d) => (true, d),
        Err(d) => (false, d),
    };
    Evidence { kind, what, ok: Some(ok), by: "moru".into(), detail, claimed: None }
}

/// 목표 하나를 찾는 시간
const SEARCH: Duration = Duration::from_secs(30);

impl Scene<'_> {
    pub fn judge(&mut self, c: &Check) -> Vec<Evidence> {
        let what = c.words();
        let r = match c {
            Check::Check {} => return self.check(),
            Check::Goal { of } => self.goal(of),
            Check::Replay { of, goal } => registry::replay(self.p, self.f, of).and_then(|now| match goal {
                Some(g) if !now.contains(g) => Err(format!("목표 `{g}` 에 닿지 않음 (닿은 것: {})", if now.is_empty() { "없음".into() } else { now.join(", ") })),
                _ => Ok(if now.is_empty() { "규칙이 깨지지 않음".into() } else { format!("닿은 목표: {}", now.join(", ")) }),
            }),
            Check::ArtClean { of } => self.clean(of.as_deref()),
            Check::Palette { of } => self.palette(of.as_deref().filter(|o| *o != "palette")),
            Check::Size { of, width, height } => self.size(of, (*width as i64, *height as i64)),
            Check::Exists { of } => self.exists(of),
        };
        vec![one(Kind::Ran, what, r)]
    }

    fn check(&mut self) -> Vec<Evidence> {
        let v = project::verify(self.p, Level::Full);
        // 기록하지 못한 것은 통과하지 못한 것이 아니다
        let kept = v.save(self.p).err().map_or(String::new(), |e| format!(" (proof/ 에 적지 못함: {e})"));
        let bad = v.errors.len();
        let said = diags(&v.errors[..bad.min(5)]);
        let proof = format!("증명 {}/{}", v.proved(), v.obls.len());
        let runs = format!(
            "시나리오 {}/{}, 퍼징 {}틱, 목표 {}/{}",
            v.scenarios.iter().filter(|s| s.1).count(),
            v.scenarios.len(),
            v.fuzz_ticks,
            v.goals.iter().filter(|g| g.1.is_some()).count(),
            v.goals.len()
        );
        let all = v.proved() == v.obls.len();
        let out = vec![
            one(Kind::Proved, "모든 입력에 대한 증명".into(), if all { Ok(proof) } else { Err(format!("{proof}{said}")) }),
            one(Kind::Ran, "moru check".into(), if v.ok() { Ok(runs + &kept) } else { Err(format!("{runs}, 오류 {bad}개{}", if all { said } else { String::new() })) }),
        ];
        self.full = Some(v);
        out
    }

    fn goal(&self, name: &str) -> Result<String, String> {
        let p = &self.p.p;
        let g = p.goals.iter().position(|g| g.name == name).ok_or(format!("목표 `{name}` 이(가) 명세에 없음"))?;
        let c = compile(p, true);
        let mut seen = vec![false; p.rules.len()];
        let within = p.goals[g].within;
        let old = self.p.trace(name);
        if let Some(n) = old.as_ref().and_then(|t| sim::replay(&c, g, within, t, &mut seen)) {
            return Ok(format!("{n}틱에 닿음 (남아 있던 기록으로)"));
        }
        let threads = std::thread::available_parallelism().map_or(4, |n| n.get()) as u64;
        let r = sim::search(p, &c, g, sim::Effort { time: SEARCH, ticks: u64::MAX, threads }, old.as_ref());
        match r.trace.and_then(|t| sim::replay(&c, g, within, &t, &mut seen).map(|n| (n, t))) {
            Some((n, t)) => {
                let _ = self.p.save_trace(name, &t);
                Ok(format!("{n}틱에 닿음 (새로 찾음)"))
            }
            None if r.broken.is_some() => Err("찾다가 규칙이나 안전 검사가 깨짐".into()),
            None => Err(format!("{}초 동안 닿는 입력을 찾지 못함", SEARCH.as_secs())),
        }
    }

    /// `of` 가 가리키는 파일들. 꼴이 아니라 이름이면 없어도 하나로 친다
    fn files(&self, of: &str) -> Vec<String> {
        match Pattern::new(of) {
            Ok(p) if p.exact() => vec![of.into()],
            Ok(p) => self.now.0.keys().filter(|k| p.holds(k)).cloned().collect(),
            Err(_) => vec![],
        }
    }

    /// 볼 그림들: 적었으면 그것, 아니면 이번에 만든 것
    fn pictures(&self, of: Option<&str>) -> Result<Vec<String>, String> {
        let v: Vec<String> = match of {
            Some(o) if o.contains('/') => self.files(o),
            Some(o) => vec![o.into()],
            None => self.made.iter().filter(|m| m.starts_with("art/") || m.starts_with("sprite ") || m.starts_with("anim ")).cloned().collect(),
        };
        if v.is_empty() {
            Err("볼 그림이 없음".into())
        } else {
            Ok(v)
        }
    }

    fn image(&self, name: &str) -> Result<view::View, String> {
        if let Some(v) = view::view(self.p, name) {
            return Ok(v);
        }
        if !name.contains('/') {
            return Err(format!("{name} 이라는 그림이 없음"));
        }
        let i = picture::read(&self.f.read(name, picture::MOST)?, 1024).map_err(|e| format!("{name}: {e}"))?;
        let px = i.px.iter().map(|p| (255 - p[3] as u32) << 24 | (p[0] as u32) << 16 | (p[1] as u32) << 8 | p[2] as u32).collect();
        Ok(view::View { images: vec![view::Image { w: i.w as i64, h: i.h as i64, px }], clips: vec![] })
    }

    fn clean(&self, of: Option<&str>) -> Result<String, String> {
        let names = self.pictures(of)?;
        let all = art::check(self.f)?;
        let mut bad = vec![];
        for n in &names {
            match n.strip_prefix("art/") {
                Some(file) => match all.iter().find(|a| a.0 == file) {
                    Some(a) => bad.extend(a.2.iter().map(|b| format!("{n}: {b}"))),
                    None => bad.push(format!("{n}: 그림이 없음")),
                },
                // 소스에 찍은 그림은 컴파일러가 이미 읽었다. 보이는 점이 있는지만 본다
                None if self.image(n)?.images.iter().all(|i| i.px.iter().all(|p| p >> 24 == 255)) => bad.push(format!("{n}: 전부 투명함")),
                None => {}
            }
        }
        if bad.is_empty() {
            Ok(names.join(", "))
        } else {
            Err(bad.join("\n"))
        }
    }

    fn palette(&self, of: Option<&str>) -> Result<String, String> {
        if !self.f.has(registry::PALETTE) {
            return Err(format!("{} 가 없음", registry::PALETTE));
        }
        let only = registry::palette(self.f)?;
        let names = self.pictures(of)?;
        let mut bad = vec![];
        for n in &names {
            let mut out: Vec<[u8; 3]> =
                self.image(n)?.images.iter().flat_map(|i| &i.px).filter(|p| **p >> 24 != 255).map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8]).filter(|c| !only.contains(c)).collect();
            out.sort();
            out.dedup();
            if !out.is_empty() {
                let hex: Vec<String> = out.iter().take(6).map(|c| format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2])).collect();
                bad.push(format!("{n}: 없는 색 {}가지 ({}{})", out.len(), hex.join(" "), if out.len() > 6 { " .." } else { "" }));
            }
        }
        if bad.is_empty() {
            Ok(names.join(", "))
        } else {
            Err(bad.join("\n"))
        }
    }

    fn size(&self, of: &str, want: (i64, i64)) -> Result<String, String> {
        let names = self.pictures(Some(of)).map_err(|_| format!("{of} 에 맞는 그림이 없음"))?;
        let mut bad = vec![];
        for n in &names {
            let v = self.image(n)?;
            bad.extend(v.images.iter().find(|i| (i.w, i.h) != want).map(|i| format!("{n}: {}x{} 여야 하는데 {}x{}", want.0, want.1, i.w, i.h)));
        }
        if bad.is_empty() {
            Ok(names.join(", "))
        } else {
            Err(bad.join("\n"))
        }
    }

    fn exists(&self, of: &str) -> Result<String, String> {
        if !of.contains('/') {
            return self.shelf.things.contains_key(of).then(|| of.to_string()).ok_or(format!("{of} 이라는 결과물이 없음"));
        }
        let names = self.files(of);
        for n in &names {
            if self.now.hash(n).is_none() {
                return Err(format!("{n} 이(가) 없음"));
            }
            if self.f.read(n, 256 << 20)?.is_empty() {
                return Err(format!("{n} 이(가) 비어 있음"));
            }
        }
        if names.is_empty() {
            Err(format!("{of} 에 맞는 파일이 없음"))
        } else {
            Ok(names.join(", "))
        }
    }
}
