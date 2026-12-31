//! 승인할 것을 사람에게 보이는 말로 바꾼다: 화면의 승인 영역에 보일 것과, Windows 의 확인 창에 적을 글과 그림.
//!
//! 셈은 모두 여기서 한다. 웹 화면은 받은 것을 그리기만 하고, 확인 창은 웹 화면을 거치지 않고 이 글을 바로 보인다.
//! 그래서 웹 화면이 거짓을 그려도 사람은 확인 창에서 진짜를 본다.

use crate::crew::Plan;
use moru::approval::{self, Proposal};
use moru::candidates::Pick;
use moru::fence::Fence;
use moru::project::{Project, Verdict};
use moru::registry::{self, Ask};
use moru::review::Close;
use moru::view::{view, Image, View};
use moru::{ledger, past};
use serde_json::{json, Value};
use std::sync::Arc;

/// 확인 창에 적을 것
#[derive(Clone, Debug, PartialEq)]
pub struct Letter {
    pub head: String,
    pub body: String,
    /// 이 말에 표시해야 승인 단추가 눌린다
    pub agree: String,
    /// 그 단추에 적을 말
    pub yes: &'static str,
    /// 나란히 보일 그림들과 그 이름. 웹 화면이 그린 것이 아니라 파일에서 바로 읽은 것이다
    pub pictures: Vec<(String, Image)>,
}

/// 사람에게 물을 수 있는 것 하나. 승인하는 길은 이것들뿐이고, 모두 확인 창을 지난다 (desk::approve)
#[derive(Clone)]
pub enum Subject {
    Spec(Arc<Asked>),
    /// 결과물 하나와 소스에 적힌 글
    Thing(Box<Ask>, String),
    /// 후보 하나를 골라 넣는다
    Pick(Box<Pick>),
    /// 주석 하나를 닫는다. 지킬 곳이 달라졌으면 그 말
    Close(Box<Close>, Option<String>),
    /// 후보 묶음 전체. 거절할 수만 있다
    Set {
        name: String,
        of: String,
        hash: String,
    },
    /// 작업 하나를 AI 에게 맡긴다. 승인이 아니라 파일을 쓸 힘을 주는 것이라 같은 창에서 묻는다
    Work(Box<Plan>),
}

/// 거절이나 수정 요청이 무엇에 대한 것인가
pub struct Target {
    pub of: String,
    pub version: Option<u64>,
    pub hash: String,
    pub candidate: Option<String>,
}

impl Subject {
    /// 보인 것 전부의 해시. 화면은 이것으로만 가리킨다
    pub fn id(&self) -> String {
        match self {
            Subject::Spec(a) => a.proposal.id.clone(),
            Subject::Thing(a, _) => a.id.clone(),
            Subject::Pick(p) => p.id.clone(),
            Subject::Close(c, _) => c.id(),
            Subject::Set { hash, .. } => hash.clone(),
            Subject::Work(p) => p.id(),
        }
    }

    /// 물을 수 없는 까닭
    pub fn why(&self) -> Option<String> {
        match self {
            Subject::Spec(a) => a.why.first().cloned(),
            Subject::Thing(a, _) => a.why.first().cloned(),
            Subject::Pick(p) => p.why.first().cloned(),
            Subject::Work(p) => p.why.first().cloned(),
            Subject::Close(..) => None,
            Subject::Set { .. } => Some("후보는 하나씩 고릅니다".into()),
        }
    }

    pub fn target(&self) -> Option<Target> {
        Some(match self {
            Subject::Spec(a) => Target { of: approval::SPEC.into(), version: None, hash: a.proposal.id.clone(), candidate: None },
            Subject::Thing(a, _) => Target { of: a.name.clone(), version: Some(a.version), hash: a.thing.hash.clone(), candidate: None },
            Subject::Pick(p) => Target { of: p.set.of.clone(), version: None, hash: p.choice().hash.clone(), candidate: Some(format!("{}/{}", p.name, p.letter)) },
            Subject::Set { name, of, hash } => Target { of: of.clone(), version: None, hash: hash.clone(), candidate: Some(name.clone()) },
            Subject::Close(..) | Subject::Work(_) => return None,
        })
    }

    /// 확인 창에 적을 것. `heard`: 이 소리를 이번에 들려준 적이 있는가
    pub fn letter(&self, heard: &dyn Fn(&str) -> bool) -> Letter {
        match self {
            Subject::Spec(a) => a.letter.clone(),
            Subject::Thing(a, text) => thing(a, text, heard),
            Subject::Pick(p) => pick(p),
            Subject::Close(c, lost) => close(c, lost.as_deref()),
            Subject::Work(p) => p.letter(),
            Subject::Set { .. } => Letter { head: String::new(), body: String::new(), agree: String::new(), yes: "", pictures: vec![] },
        }
    }

    /// 사람이 확인 창에서 좋다고 한 뒤에만 부른다. 저마다 디스크를 다시 읽어, 보인 것과 다르면 적지 않는다
    pub fn accept(&self, via: &str) -> Result<String, String> {
        match self {
            Subject::Spec(a) => a.proposal.accept(via).map(|a| a.note.unwrap_or("승인했습니다".into())),
            Subject::Thing(a, _) => a.accept(via).map(|_| format!("승인했습니다: {}", a.name)),
            Subject::Pick(p) => p.accept(via).map(|n| n.unwrap_or(format!("{} 을(를) 넣고 승인했습니다: {}/{}", p.set.of, p.name, p.letter))),
            Subject::Close(c, _) => c.accept().map(|_| format!("닫았습니다: {}번 답의 {}번", c.review, c.note.n)),
            Subject::Set { .. } => Err("후보는 하나씩 고릅니다".into()),
            Subject::Work(_) => Err("맡기는 것은 승인이 아닙니다".into()),
        }
    }
}

fn kind(k: &str) -> &'static str {
    registry::KINDS.iter().find(|x| x.0 == k).map_or("결과물", |x| x.1)
}

/// 한 줄로 만든 이름. 창의 제목 줄에 넣는다
pub fn line(s: &str) -> String {
    plain(s).replace('\n', " ")
}

fn thing(a: &Ask, text: &str, heard: &dyn Fn(&str) -> bool) -> Letter {
    let t = &a.thing;
    let at = t.lines.map_or(t.file.clone(), |l| format!("{}:{}", t.file, l.0));
    let mut b = format!("{}\n\n{} · {} · {}판\n", plain(&a.dir().display().to_string()), kind(t.kind), plain(&at), a.version);
    b += &match &a.last {
        None => "처음 하는 승인입니다.\n".to_string(),
        Some(y) => format!("전에 승인한 것은 {}판입니다 ({}).\n", y.version.map_or("?".into(), |v| v.to_string()), y.at),
    };
    // 전에 승인한 내용이 git 에 있으면 그것도 보인다
    let f = Fence::new(a.dir()).ok();
    let old = a.last.as_ref().filter(|y| y.hash != t.hash).and_then(|y| {
        let f = f.as_ref()?;
        let l = ledger::read(f).ok()??;
        past::versions(f, &l, &a.name, &t.hash).ok()?.into_iter().find(|v| v.hash == y.hash)
    });
    if !text.is_empty() {
        if let Some((_, was)) = old.as_ref().and_then(|v| past::thing(f.as_ref()?, &v.commit, &a.name).ok()) {
            b += &format!("\n전에 승인한 것:\n        {}\n", inset(&was));
        }
        b += &format!("\n지금 것:\n        {}\n", inset(text));
        if !t.with.is_empty() {
            b += "\n함께 승인되는 작은 선언:\n";
            t.with.iter().for_each(|(n, x)| b += &format!("  - {}: {}\n", line(n), inset(x)));
        }
    }
    if !t.needs.is_empty() {
        b += &format!("\n기대는 것 (이 승인에 들어가지 않습니다): {}\n", line(&t.needs.iter().cloned().collect::<Vec<_>>().join(", ")));
    }
    let sound = matches!(t.kind, "sound" | "music");
    if sound && !heard(&t.hash) {
        b += "\n주의: 이 소리를 Studio 에서 아직 들려주지 않았습니다. 그만두고 [들어 보기]를 먼저 누르세요.\n";
    }
    b += "\n기계의 검수는 통과했습니다. 좋은지는 기계가 알 수 없습니다.\n\n승인하면:\n  - 이 결과물의 지금 내용만 승인된다\n  - 내용이 바뀌면 승인은 저절로 풀린다\n";
    let mut pictures = vec![];
    let now = moru::project::open(a.dir()).ok().and_then(|p| p.ok());
    if let (Some(f), Some(p)) = (&f, &now) {
        let was = old.as_ref().and_then(|v| view(&past::project(f, p, &v.commit).ok()?, &a.name));
        pictures.extend(was.and_then(|v| strip("전에 승인한 것", v)));
        pictures.extend(view(p, &a.name).and_then(|v| strip("지금 것", v)));
    }
    let agree = if sound { "이 소리를 들어 보았고, 원하는 소리가 맞습니다" } else { "이 결과물을 보았고, 원하는 것이 맞습니다" };
    Letter { head: format!("{} `{}` 을(를) 승인할까요?", kind(t.kind), line(&a.name)), body: b, agree: agree.into(), yes: "승인", pictures }
}

/// 애니메이션이면 쓰인 그림을 모두 한 줄로 늘어놓는다. 첫 장만 보이면 나머지는 보지 않고 승인하게 된다
fn strip(name: &str, v: View) -> Option<(String, Image)> {
    let n = v.images.len();
    if n < 2 {
        return Some((name.into(), v.images.into_iter().next()?));
    }
    let h = v.images.iter().map(|i| i.h).max()?;
    let w = v.images.iter().map(|i| i.w + 1).sum::<i64>() - 1;
    let mut out = Image { w, h, px: vec![0xff00_0000; (w * h) as usize] };
    let mut at = 0;
    for i in &v.images {
        for (y, row) in i.px.chunks(i.w as usize).enumerate() {
            let to = y * w as usize + at;
            out.px[to..to + row.len()].copy_from_slice(row);
        }
        at += i.w as usize + 1;
    }
    Some((format!("{name} (그림 {n}장)"), out))
}

fn pick(p: &Pick) -> Letter {
    let c = p.choice();
    let art = p.set.of.starts_with("art/");
    let mut b = format!("{}\n\n{} 을(를) 후보 {} 의 {} (으)로 바꿉니다.\n", plain(&p.dir().display().to_string()), plain(&p.set.of), line(&p.name), p.letter);
    if !c.say.is_empty() {
        b += &format!("\n만든 쪽의 설명:\n        {}\n", inset(&c.say));
    }
    b += &format!("\n승인하면:\n  - {} 이(가) 바뀐다\n  - 있던 것은 후보 폴더에 남고, 고르지 않은 후보도 지우지 않는다\n", plain(&p.set.of));
    b += if art {
        "  - 이 그림이 승인된다. 이 그림에 기대는 다른 결과물은 승인되지 않는다\n"
    } else {
        "  - 이 파일의 맵, 소리, 음악은 승인되지 않는다. 검수한 뒤에 하나씩 승인한다\n"
    };
    let [now, new] = p.pictures();
    let pictures = [("지금 것".to_string(), now), (format!("후보 {}", p.letter), new)].into_iter().filter_map(|(n, i)| Some((n, i?))).collect();
    Letter { head: format!("후보 `{}/{}` 을(를) 고를까요?", line(&p.name), p.letter), body: b, agree: "견주어 보았고, 이것으로 정합니다".into(), yes: "고르기", pictures }
}

fn close(c: &Close, lost: Option<&str>) -> Letter {
    let mut b = format!("{}\n\n{} 에 남긴 말:\n        {}\n", plain(&c.dir.display().to_string()), plain(&c.of), inset(&c.note.say));
    b += &match &c.note.reply {
        Some(r) => format!("\nAI 의 답:\n        {}\n", inset(r)),
        None => "\nAI 의 답은 아직 없습니다.\n".into(),
    };
    if c.note.keep {
        b += &match lost {
            Some(why) => format!("\n주의: 바꾸지 말라고 한 곳입니다. 그런데 {}.\n닫으면 달라진 지금의 모습을 받아들이는 것이고, 더는 지켜보지 않습니다.\n", plain(why)),
            None => "\n바꾸지 말라고 한 곳이고, 지금은 그대로입니다. 닫으면 더는 지켜보지 않습니다.\n".into(),
        };
    }
    Letter { head: format!("{}번 답의 {}번 주석을 닫을까요?", c.review, c.note.n), body: b, agree: "고쳐진 것을 직접 보았습니다".into(), yes: "닫기", pictures: vec![] }
}

/// 검수를 마친 명세 하나
pub struct Asked {
    pub proposal: Proposal,
    /// 화면에 보일 것
    pub view: Value,
    /// 비었으면 승인할 수 있다
    pub why: Vec<String>,
    pub letter: Letter,
}

/// 소스를 읽을 수 없을 때
pub fn unreadable() -> Value {
    json!({ "is": "failed", "can": false, "why": ["소스를 읽을 수 없어 명세를 견줄 수 없습니다"] })
}

/// 기계가 보지 않은 것. 승인하는 사람이 알아야 한다
fn unchecked(p: &Proposal, v: &Verdict) -> Vec<String> {
    let p = &p.project.p;
    let mut out = vec![];
    if !p.goals.is_empty() {
        out.push(format!("목표 {}개에 정말 닿을 수 있는지 (moru check 가 찾아본다)", p.goals.len()));
    }
    out.push("무작위로 오래 돌려 보기 (moru check 가 한다)".into());
    out.extend(p.intents.iter().filter(|i| i.manual).map(|i| format!("사람이 확인할 의도 {}: {}", i.id, i.text)));
    out.extend(v.axioms.iter().map(|a| format!("증명 없이 믿는 것 {}: {}", a.0, a.1)));
    out.push("그림, 소리, 재미. 규칙에 적지 않은 모든 것".into());
    out
}

fn after(p: &Proposal) -> Vec<String> {
    let n = p.project.p.rules.len() + p.project.p.goals.len() + p.project.p.scenarios.len();
    vec![
        format!("지금의 의도 {}개, 규칙과 목표와 시나리오 {n}개, 거기 쓰인 이름의 뜻이 spec.lock 에 적힌다", p.project.p.intents.len()),
        "moru build 가 이 명세로 배포판을 만들 수 있게 된다. 검수는 그때 처음부터 다시 한다".into(),
        "명세만 승인된다. 그림, 소리, 맵 같은 결과물은 승인되지 않는다".into(),
        "명세의 뜻이 다시 바뀌면 승인은 저절로 풀린다".into(),
    ]
}

/// 보이지 않는 글자나 글의 방향을 뒤집는 글자로 다른 말처럼 보이게 하지 못한다
pub fn plain(s: &str) -> String {
    let odd = |c: char| {
        c != '\n' && (c.is_control() || matches!(c, '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}' | '\u{ad}' | '\u{115f}' | '\u{1160}' | '\u{3164}'))
    };
    s.chars().flat_map(|c| if odd(c) { c.escape_unicode().collect::<Vec<_>>() } else { vec![c] }).collect()
}

/// 여러 줄인 글은 들여 써서, 프로젝트의 글이 창의 말처럼 보이지 않게 한다
pub fn inset(s: &str) -> String {
    plain(s).replace('\n', "\n        ")
}

/// 언제 승인했는지와 그 뒤로 바뀐 파일을 적는다. 대장에 있는 것이라 소스와 명세가 그대로여도 달라진다
pub fn lately(view: &mut Value, p: &Project) {
    let (last, trouble) = match approval::last(p) {
        Ok(y) => (y, None),
        Err(e) => (None, Some(e)),
    };
    let files = last.as_ref().map(|y| approval::moved(p, y));
    view["files"] = json!(files.map(|v| v.iter().map(|(how, n)| json!({ "how": how, "name": n })).collect::<Vec<_>>()));
    view["last"] = json!(last.map(|y| json!({ "at": y.at, "via": y.via })));
    view["trouble"] = json!(trouble);
}

impl Asked {
    pub fn of(proposal: Proposal, v: &Verdict, name: &str) -> Asked {
        let p = &proposal;
        let sound = v.status != "FAILED";
        let good = v.scenarios.iter().filter(|s| s.1).count();
        let checked = format!("증명 {}/{} · 시나리오 {good}/{}{}", v.proved(), v.obls.len(), v.scenarios.len(), if sound { "" } else { " · 통과하지 못함" });
        let mut why = vec![];
        if !p.pending() {
            why.push("승인한 명세와 같아서 승인할 것이 없습니다".to_string());
        } else if !sound {
            why.push(format!("기계의 검수를 통과하지 못했습니다 (문제 {}개)", v.errors.len()));
        }
        let (unchecked, after) = (unchecked(p, v), after(p));
        let is = match (p.pending(), sound, p.first) {
            (false, ..) => "approved",
            (_, false, _) => "failed",
            (_, _, true) => "needed",
            _ => "changed",
        };
        let change = |c: &approval::Change| json!({ "how": c.how(), "kind": c.kind().0, "name": c.kind().1, "old": c.old, "new": c.new });
        let mut view = json!({
            "is": is, "id": p.id, "can": why.is_empty(), "why": why, "first": p.first,
            "changes": p.changes.iter().map(change).collect::<Vec<_>>(),
            "checked": checked, "unchecked": unchecked, "after": after,
        });
        lately(&mut view, &p.project);

        let mut b = format!("{}\n", plain(&p.project.dir.display().to_string()));
        b += &if p.first {
            format!("\n처음 하는 승인입니다. 명세 전체 {}가지:\n", p.changes.len())
        } else {
            format!("\n승인한 명세에서 {}곳이 바뀌었습니다:\n", p.changes.len())
        };
        for (i, c) in p.changes.iter().enumerate() {
            let (kind, name) = c.kind();
            b += &format!("\n{:>3}. {} · {kind} {}\n", i + 1, c.how(), inset(name));
            match (&c.old, &c.new) {
                (Some(o), Some(n)) => b += &format!("    전: {}\n    후: {}\n", inset(o), inset(n)),
                (o, n) => b += &format!("        {}\n", inset(o.as_ref().or(n.as_ref()).unwrap())),
            }
        }
        b += &format!("\n기계의 검수: {checked} (빠른 검수)\n\n기계가 검수하지 않은 것:\n");
        unchecked.iter().for_each(|s| b += &format!("  - {}\n", inset(s)));
        b += "\n승인하면:\n";
        after.iter().for_each(|s| b += &format!("  - {s}\n"));
        let letter = Letter {
            head: format!("`{}` 의 명세를 승인할까요?", line(name)), body: b, agree: "위에 적힌 것을 끝까지 보았고, 원하는 게임이 맞습니다".into(), yes: "승인", pictures: vec![]
        };
        Asked { view, why, letter, proposal }
    }
}
