//! 멈추고 살펴보기: 게임의 한 순간을 붙들어 두고, 상자를 치고, 주석을 달고, 새 코드로 같은 순간을 다시 연다.
//!
//! 순간은 씨앗과 입력과 틱으로 적으므로 똑같이 다시 열린다. 상자가 무엇인지는 엔진이 답한다(watch::region).

use crate::preview::Preview;
use moru::project::Project;
use moru::registry::Shelf;
use moru::review::{self, Answer, Moment, Note, Review};
use moru::session::Session;
use moru::{ledger, watch};
use serde::Deserialize;
use serde_json::{json, Value};

pub struct Still {
    s: Session,
    /// 옛 주석을 보러 연 것이면 그 답의 번호
    pub review: Option<u32>,
}

/// 화면이 넘기는 주석 하나. 무엇이 그렸는지와 지킬 점들은 넘기지 못하고 엔진이 적는다
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Said {
    #[serde(rename = "box")]
    pub area: Option<[i64; 4]>,
    #[serde(default)]
    pub keep: bool,
    #[serde(default)]
    pub say: String,
    #[serde(default)]
    pub clip: Option<String>,
    #[serde(default)]
    pub frame: Vec<u32>,
}

/// 받은 주석들을 다듬는다
pub fn notes(all: Vec<Said>) -> Result<Vec<Note>, String> {
    if all.is_empty() || all.len() > review::NOTES {
        return Err(format!("주석은 하나부터 {}개까지", review::NOTES));
    }
    let one = |(i, s): (usize, Said)| {
        let say = review::said(&s.say)?;
        if say.is_empty() && !s.keep {
            return Err(format!("{}번에 무엇을 고칠지 적어 주세요", i + 1));
        }
        if s.keep && s.area.is_none() {
            return Err(format!("{}번: 지킬 곳은 상자로 가리켜야 합니다", i + 1));
        }
        let clip = s.clip.map(|c| review::said(&c)).transpose()?;
        Ok(Note { n: i as u32 + 1, area: s.area, keep: s.keep, say, clip, frame: s.frame.into_iter().take(256).collect(), ..Note::default() })
    };
    all.into_iter().enumerate().map(one).collect()
}

impl Still {
    pub fn of(s: Session) -> Still {
        Still { s, review: None }
    }
    /// 적힌 순간을 지금의 코드로 다시 연다
    pub fn open(p: Project, m: &Moment, review: Option<u32>) -> Result<Still, String> {
        Ok(Still { s: m.open(p)?, review })
    }
    pub fn moment(&self) -> Result<Moment, String> {
        Moment::of(&self.s)
    }

    pub fn json(&self) -> Value {
        json!({ "is": "still", "tick": self.s.tick(), "last": self.s.last(), "fps": self.s.c.fps, "review": self.review, "moment": self.moment().ok() })
    }
    pub fn show(&self, to: &Preview) {
        let cv = self.s.frames(&[self.s.tick()]).remove(0);
        to.show(self.s.tick(), cv.w as u32, cv.h as u32, &cv.px);
    }
    pub fn goto(&mut self, tick: u32) -> Result<(), String> {
        self.s.goto(tick)
    }

    /// 상자 안을 그린 것들. 그림이면 어느 결과물인지까지
    pub fn point(&self, shelf: &Shelf, area: [i64; 4]) -> Result<Vec<Value>, String> {
        let mut all = watch::region(&self.s, area)?;
        for o in &mut all {
            let mut made = o["sprite"].as_str().map(|s| shelf.owners(s)).unwrap_or_default();
            if let Some(l) = o["draw"].as_str().and_then(|d| d.strip_prefix("tile ")) {
                made.extend(shelf.owners(l));
            }
            if made.is_empty() {
                made.push("draw".into());
            }
            o["made"] = made.into();
        }
        Ok(all)
    }

    /// 주석들을 이 순간에 대한 답으로 만든다. `of` 는 지금 있는 결과물이어야 한다
    pub fn write(&self, shelf: &Shelf, of: &str, answer: Answer, all: Vec<Said>) -> Result<Review, String> {
        let t = shelf.things.get(of).ok_or(format!("`{}` 라는 결과물이 없음", of.escape_debug()))?;
        let mut notes = notes(all)?;
        for n in &mut notes {
            if let Some(a) = n.area {
                n.drawn_by = self.point(shelf, a)?;
            }
        }
        let version = shelf.entry(of).map(|e| e.version);
        let mut r = Review { of: of.into(), version, hash: t.hash.clone(), answer, at: ledger::now(), candidate: None, moment: Some(self.moment()?), notes };
        review::seal(&self.s.pr, &mut r)?;
        Ok(r)
    }
}
