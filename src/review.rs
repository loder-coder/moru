//! 사람의 답(.moru/reviews/<번호>.json): 거절, 수정 요청, 그리고 화면의 한 곳에 단 주석.
//!
//! 여기에 적는 것은 허락이 아니다. 거절과 수정 요청은 무엇도 통과시키지 않으므로 승인처럼 따로 묻지 않는다.
//! 주석은 open → answered → closed 로 간다. AI 는 고치고 답할 수 있지만(answered) 닫을 수는 없다.
//!
//! `keep` 은 "여기는 바꾸지 마"다. 그때의 점들을 해시로 적어 두고, 지금의 것으로 다시 그려 하나라도 다르면 알린다.

use crate::fence::Fence;
use crate::ledger;
use crate::project::Project;
use crate::session::{Session, Setup};
use crate::sha::sha256;
use crate::sim::Trace;
use crate::view;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::PathBuf;

pub const FOLDER: &str = ".moru/reviews";
const MOST: u64 = 4 << 20;
/// 글 하나의 글자 수
pub const SAY: usize = 4000;
/// 한 번에 다는 주석과, 다시 여는 순간의 길이 (틱)
pub const NOTES: usize = 100;
const LONG: u32 = 500_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Answer {
    Approve,
    Reject,
    Change,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum State {
    #[default]
    Open,
    /// AI 가 고쳤다고 한 것. 사람이 아직 보지 않았다
    Answered,
    Closed,
}

/// 게임의 한 순간. 게임은 결정적이므로 이것만 있으면 똑같이 다시 열린다
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Moment {
    pub seed: i64,
    /// `Right*30, A*1` (moru shot --input 과 같은 꼴)
    pub input: String,
    pub tick: u32,
    /// 켤 때 저장되어 있던 값
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub save: String,
    /// 그때의 소스. 코드가 바뀌면 같은 입력이라도 다른 순간이 된다
    pub code: String,
}

/// 소스 전부의 해시
pub fn code(p: &Project) -> String {
    sha256(serde_json::to_string(&(&p.src.names, &p.src.texts)).unwrap().as_bytes())
}

impl Moment {
    /// 켜 둔 게임의 지금
    pub fn of(s: &Session) -> Result<Moment, String> {
        if !s.setup.set.is_empty() {
            return Err("값을 바꿔 넣고 켠 게임의 순간은 남길 수 없음".into());
        }
        Ok(Moment { seed: s.setup.seed, input: s.trace().show(), tick: s.tick(), save: s.setup.save.clone(), code: code(&s.pr) })
    }

    /// 같은 입력으로 다시 연다. 다른 코드에서는 다른 순간일 수 있고, 거기까지 가지 못할 수도 있다
    pub fn open(&self, p: Project) -> Result<Session, String> {
        let t = Trace::parse(self.seed, &self.input)?;
        // 길이를 먼저 본다. `_*4000000000` 한 줄로 메모리를 다 쓰지 못한다
        let long: u64 = t.runs.iter().map(|r| r.1 as u64).sum();
        if long != self.tick as u64 || self.tick > LONG {
            return Err(format!("순간의 기록이 맞지 않거나 너무 김 ({LONG}틱까지)"));
        }
        let mut s = Session::of(p, Setup { seed: self.seed, save: self.save.clone(), set: String::new() })?;
        s.step(&t.inputs().collect::<Vec<_>>(), None, &mut |_, _| {});
        if s.tick() < self.tick {
            return Err(format!("지금의 코드로는 {}틱에서 멈춰 {}틱에 가지 못함", s.tick(), self.tick));
        }
        Ok(s)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Note {
    pub n: u32,
    /// 애니메이션이면 어느 클립의 몇 번째 장들인가 (0부터)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clip: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub frame: Vec<u32>,
    /// 도트 좌표의 상자: x, y, 폭, 높이
    #[serde(default, rename = "box", skip_serializing_if = "Option::is_none")]
    pub area: Option<[i64; 4]>,
    /// "여기는 바꾸지 마"
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub keep: bool,
    /// 지켜 달라고 한 때의 점들
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pixels: Option<String>,
    #[serde(default)]
    pub say: String,
    #[serde(default)]
    pub state: State,
    /// AI 의 답
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reply: Option<String>,
    /// 사람이 닫은 때
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub closed: Option<String>,
    /// 상자 안을 그린 것들과 소스의 줄 (엔진이 적는다)
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub drawn_by: Vec<Value>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Review {
    pub of: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<u64>,
    /// 보고 있던 내용
    pub hash: String,
    pub answer: Answer,
    pub at: String,
    /// 후보에 대한 답이면 어느 것인가: `hero` 는 모두, `hero/A` 는 하나
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub candidate: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub moment: Option<Moment>,
    pub notes: Vec<Note>,
}

/// 사람이 적은 글을 다듬는다. 줄바꿈 말고는 보이지 않는 글자를 받지 않는다
pub fn said(s: &str) -> Result<String, String> {
    let s: String = s.replace("\r\n", "\n").chars().filter(|c| *c == '\n' || !c.is_control()).collect();
    let s = s.trim().to_string();
    if s.chars().count() > SAY {
        return Err(format!("글이 너무 김 ({SAY}자까지)"));
    }
    Ok(s)
}

/// 답과 그 번호. 읽을 수 없는 것은 까닭
pub type Told = (u32, Result<Review, String>);

/// 번호 순서대로 모두. 읽지 못하는 것은 까닭과 함께
pub fn all(f: &Fence) -> Result<Vec<Told>, String> {
    let number = |n: &String| n.strip_suffix(".json")?.parse::<u32>().ok().filter(|k| format!("{k}.json") == *n);
    let mut v: Vec<u32> = f.list(FOLDER, ".json")?.iter().filter_map(number).collect();
    v.sort();
    Ok(v.into_iter().map(|k| (k, one(f, k))).collect())
}

pub fn one(f: &Fence, k: u32) -> Result<Review, String> {
    let name = format!("{FOLDER}/{k}.json");
    serde_json::from_str(&f.text(&name, MOST)?).map_err(|e| format!("{name} 를 읽을 수 없음: {e}"))
}

fn json(r: &Review) -> Vec<u8> {
    (serde_json::to_string_pretty(r).unwrap() + "\n").into_bytes()
}

/// AI 가 답할 수 있는 칸을 비운 것. 나머지는 사람만 적는다
pub fn bare(r: &Review) -> Vec<u8> {
    let mut r = r.clone();
    for n in &mut r.notes {
        n.reply = None;
        if n.state == State::Answered {
            n.state = State::Open;
        }
    }
    json(&r)
}

/// 새로 적고 번호를 돌려준다. 있는 것은 덮지 않는다
pub fn add(f: &Fence, r: &Review) -> Result<u32, String> {
    let mut k = all(f)?.last().map_or(1, |x| x.0 + 1);
    loop {
        let path = format!("{FOLDER}/{k}.json");
        ledger::by_person(f, &path, &bare(r));
        if f.create(&path, &json(r))? {
            return Ok(k);
        }
        k += 1;
    }
}

/// 거절이나 수정 요청 한 줄. 까닭이 없으면 다음에 무엇을 고칠지 알 수 없으므로 꼭 받는다
pub fn plain(of: &str, version: Option<u64>, hash: &str, answer: Answer, say: &str) -> Result<Review, String> {
    let say = said(say)?;
    if say.is_empty() {
        return Err("까닭을 적어 주세요. 다음에 고칠 때 그대로 전해집니다".into());
    }
    Ok(Review { of: of.into(), version, hash: hash.into(), answer, at: ledger::now(), candidate: None, moment: None, notes: vec![Note { n: 1, say, ..Note::default() }] })
}

/// 번호 하나를 고쳐 쓴다
fn change<T>(f: &Fence, k: u32, n: u32, person: bool, how: impl FnOnce(&mut Note) -> Result<T, String>) -> Result<T, String> {
    ledger::alone(f, || {
        let mut r = one(f, k)?;
        let note = r.notes.iter_mut().find(|x| x.n == n).ok_or(format!("{FOLDER}/{k}.json 에 {n}번이 없음"))?;
        let out = how(note)?;
        let path = format!("{FOLDER}/{k}.json");
        if person {
            ledger::by_person(f, &path, &bare(&r));
        }
        f.write(&path, &json(&r))?;
        Ok(out)
    })
}

/// AI 의 답. 고쳤다고 말할 수 있을 뿐이고, 닫힌 것을 다시 열지도 닫지도 못한다
pub fn reply(f: &Fence, k: u32, n: u32, say: &str) -> Result<(), String> {
    let say = said(say)?;
    if say.is_empty() {
        return Err("무엇을 어떻게 고쳤는지 적는다".into());
    }
    change(f, k, n, false, |note| {
        if note.state == State::Closed {
            return Err("사람이 이미 닫은 주석".into());
        }
        (note.reply, note.state) = (Some(say), State::Answered);
        Ok(())
    })
}

/// 사람에게 보이고 닫을 주석 하나. 닫는 것은 확인 창이나 터미널을 지나서만 한다
#[derive(Clone, Debug, PartialEq)]
pub struct Close {
    pub dir: PathBuf,
    pub review: u32,
    pub of: String,
    pub note: Note,
}

impl Close {
    pub fn of(p: &Project, k: u32, n: u32) -> Result<Close, String> {
        let r = one(&Fence::new(&p.dir)?, k)?;
        let note = r.notes.into_iter().find(|x| x.n == n).ok_or(format!("{k}번 답에 {n}번 주석이 없음"))?;
        Ok(Close { dir: p.dir.clone(), review: k, of: r.of, note })
    }
    pub fn id(&self) -> String {
        sha256(serde_json::to_string(&("close", self.review, &self.of, &self.note)).unwrap().as_bytes())
    }
    /// 사람이 좋다고 한 뒤에 부른다. 보인 것과 다르면 닫지 않는다
    pub fn accept(&self) -> Result<(), String> {
        change(&Fence::new(&self.dir)?, self.review, self.note.n, true, |now| {
            if *now != self.note {
                return Err("확인하는 동안 이 주석이 바뀜. 닫지 않음".into());
            }
            if now.state == State::Closed {
                return Err("이미 닫은 주석".into());
            }
            (now.state, now.closed) = (State::Closed, Some(ledger::now()));
            Ok(())
        })
    }
}

/// 화면이나 그림의 한 상자의 점들. 크기까지 넣는다
pub fn crop(w: i64, h: i64, px: &[u32], [x, y, bw, bh]: [i64; 4]) -> Result<String, String> {
    if x < 0 || y < 0 || bw < 1 || bh < 1 || x.saturating_add(bw) > w || y.saturating_add(bh) > h {
        return Err(format!("상자가 {w}x{h} 밖으로 나감"));
    }
    let rows = (y..y + bh).flat_map(|r| &px[(r * w + x) as usize..(r * w + x + bw) as usize]);
    Ok(sha256(&bw.to_le_bytes().into_iter().chain(rows.flat_map(|p| p.to_le_bytes())).collect::<Vec<_>>()))
}

/// 주석이 가리키는 곳의 지금 점들. 게임의 순간이면 다시 돌려서, 그림이면 그 장들에서
fn now(p: &Project, r: &Review, n: &Note, open: &mut Option<Result<Session, String>>) -> Result<String, String> {
    let area = n.area.ok_or("상자가 없음")?;
    if let Some(m) = &r.moment {
        let s = open.get_or_insert_with(|| m.open(p.clone())).as_ref().map_err(|e| e.clone())?;
        let cv = s.frames(&[s.tick()]).remove(0);
        return crop(cv.w, cv.h, &cv.px, area);
    }
    let v = view::view(p, &r.of).ok_or(format!("`{}` 이(가) 없거나 그림이 아님", r.of))?;
    let mut all = vec![];
    for i in v.shown(n.clip.as_deref(), &n.frame)? {
        all.push(crop(i.w, i.h, &i.px, area)?);
    }
    Ok(sha256(all.concat().as_bytes()))
}

/// 답을 적기 전에 지켜 달라는 곳들의 점을 적는다. 보고 있던 것(`p`)에서 읽는다
pub fn seal(p: &Project, r: &mut Review) -> Result<(), String> {
    let mut open = None;
    for i in 0..r.notes.len() {
        if r.notes[i].keep {
            r.notes[i].pixels = Some(now(p, r, &r.notes[i], &mut open)?);
        }
    }
    Ok(())
}

/// 지켜 달라던 곳이 달라졌다
#[derive(Clone, Debug, PartialEq)]
pub struct Lost {
    pub review: u32,
    pub n: u32,
    pub of: String,
    pub why: String,
}

/// 아직 닫지 않은 keep 을 모두 다시 본다. 볼 수 없는 것도 달라진 것으로 친다: 사람이 봐야 한다
pub fn lost(p: &Project, all: &[Told]) -> Vec<Lost> {
    let mut out = vec![];
    for (k, r) in all.iter().filter_map(|(k, r)| Some((*k, r.as_ref().ok()?))) {
        let mut open = None;
        for n in r.notes.iter().filter(|n| n.keep && n.state != State::Closed) {
            let why = match now(p, r, n, &mut open) {
                Ok(h) if Some(&h) == n.pixels.as_ref() => continue,
                Ok(_) => "점이 달라짐".to_string(),
                Err(e) => format!("다시 볼 수 없음: {e}"),
            };
            out.push(Lost { review: k, n: n.n, of: r.of.clone(), why });
        }
    }
    out
}
