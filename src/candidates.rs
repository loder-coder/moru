//! 후보(.moru/candidates/<이름>/): 고르기 전의 그림이나 소스. 게임에는 섞이지 않는다.
//!
//! 견주는 것은 그림만이 아니다. 후보를 넣은 게임을 메모리에서 만들어 **같은 입력**으로 돌리고 같은 틱의 화면을 본다.
//! 고르는 것은 사람뿐이다. 고르면 `art/` 나 `src/` 에 들어가고, 있던 것과 고르지 않은 것은 모두 여기 남는다.

use crate::fence::{self, Fence};
use crate::ledger;
use crate::project::{self, Project};
use crate::registry::{self, Ask};
use crate::review::{self, Moment};
use crate::session::Session;
use crate::sha::sha256;
use crate::view::Image;
use crate::{art, picture, watch};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

pub const FOLDER: &str = ".moru/candidates";
const SET: &str = "set.json";
const MOST: u64 = 32 << 20;
pub const LETTERS: [&str; 4] = ["A", "B", "C", "D"];

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Choice {
    pub file: String,
    pub hash: String,
    #[serde(default)]
    pub say: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub by: Option<Value>,
    /// 그림이면 고를 때 art/assets.json 에 적을 것
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<Value>,
}

/// 사람이 골라 넣은 것
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Picked {
    pub choice: String,
    pub hash: String,
    pub at: String,
    pub via: String,
    /// 그때 있던 것을 남긴 파일
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub was: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Set {
    /// 무엇을 바꿀 후보인가: art/hero.png, src/level.moru
    pub of: String,
    pub at: String,
    pub choices: BTreeMap<String, Choice>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub picked: Vec<Picked>,
}

fn folder(name: &str) -> Result<String, String> {
    if fence::name(name)?.starts_with('.') {
        return Err(format!("`{name}`: 점으로 시작하지 않는 이름을 쓴다"));
    }
    Ok(format!("{FOLDER}/{name}"))
}

/// 후보가 될 수 있는 파일인가
fn target(of: &str) -> Result<(), String> {
    let ok = match of.split_once('/') {
        Some(("art", n)) => fence::name(n).is_ok() && n.ends_with(".png"),
        Some(("src", n)) => fence::name(n).is_ok() && n.ends_with(".moru"),
        _ => false,
    };
    ok.then_some(()).ok_or(format!("`{}`: 후보는 art/이름.png 나 src/이름.moru 에만 둘 수 있음", of.escape_debug()))
}

pub fn one(f: &Fence, name: &str) -> Result<Set, String> {
    let path = format!("{}/{SET}", folder(name)?);
    let s: Set = serde_json::from_str(&f.text(&path, MOST)?).map_err(|e| format!("{path} 를 읽을 수 없음: {e}"))?;
    target(&s.of)?;
    Ok(s)
}

/// 묶음들과 그 이름. 읽을 수 없는 것은 까닭
pub type All = Vec<(String, Result<Set, String>)>;

/// 이름 순서대로 모두. 읽지 못하는 것은 까닭과 함께
pub fn all(f: &Fence) -> Result<All, String> {
    let names = f.list(FOLDER, "")?.into_iter().filter(|n| f.has(&format!("{FOLDER}/{n}/{SET}")));
    Ok(names.map(|n| (n.clone(), one(f, &n))).collect())
}

/// 후보의 내용. 적힌 해시와 다르면 주지 않는다
pub fn bytes(f: &Fence, name: &str, set: &Set, letter: &str) -> Result<Vec<u8>, String> {
    let c = set.choices.get(letter).ok_or(format!("{name} 에 후보 {letter} 이(가) 없음"))?;
    let b = f.read(&format!("{}/{}", folder(name)?, fence::name(&c.file)?), MOST)?;
    if sha256(&b) != c.hash {
        return Err(format!("후보 {name}/{letter} 의 파일이 적힌 것과 다름"));
    }
    Ok(b)
}

/// 지금 쓰는 것. 아직 없으면 None
fn current(f: &Fence, of: &str) -> Result<Option<Vec<u8>>, String> {
    f.has(of).then(|| f.read(of, MOST)).transpose()
}

/// 이 파일을 그 내용으로 바꾼 게임. 디스크는 건드리지 않는다
fn swapped(dir: &Path, of: &str, bytes: &[u8]) -> Result<Project, String> {
    let f = Fence::new(dir)?;
    let (mut files, mut art) = (project::files(&f)?, picture::folder(&f)?);
    if let Some(n) = of.strip_prefix("art/") {
        art.insert(n.into(), picture::decode(bytes));
    } else {
        let text = String::from_utf8(bytes.to_vec()).map_err(|_| "UTF-8 글이 아님")?;
        files.retain(|x| x.0 != of);
        // 있던 자리의 순서대로 놓아야 같은 게임이다
        files.push((of.into(), text, false));
        files.sort_by(|a, b| (a.2, &a.0).cmp(&(b.2, &b.0)));
    }
    project::made(dir, &files, art).map_err(|e| format!("이 후보를 넣으면 컴파일되지 않음{}", project::diags(&e)))
}

/// 후보를 넣은 게임
pub fn applied(dir: &Path, name: &str, letter: &str) -> Result<Project, String> {
    let f = Fence::new(dir)?;
    let set = one(&f, name)?;
    swapped(dir, &set.of, &bytes(&f, name, &set, letter)?)
}

/// 새 후보
pub struct New<'a> {
    pub of: &'a str,
    pub bytes: &'a [u8],
    pub say: &'a str,
    pub by: Option<Value>,
    pub origin: Option<Value>,
}

/// 후보를 더하고 글자를 돌려준다. 그림은 크기가 같아야 하고, 소스는 넣어서 컴파일되어야 한다
pub fn add(dir: &Path, name: &str, new: New) -> Result<String, String> {
    let f = Fence::new(dir)?;
    let at = folder(name)?;
    target(new.of)?;
    let say = review::said(new.say)?;
    let art = new.of.starts_with("art/");
    if art {
        registry::drawing(&f, new.bytes)?;
    }
    swapped(dir, new.of, new.bytes)?;
    ledger::alone(&f, || {
        let mut set = if f.has(&format!("{at}/{SET}")) { one(&f, name)? } else { Set { of: new.of.into(), at: ledger::now(), choices: BTreeMap::new(), picked: vec![] } };
        if set.of != new.of {
            return Err(format!("{name} 은(는) {} 의 후보들임. 다른 이름을 쓴다", set.of));
        }
        let hash = sha256(new.bytes);
        if let Some((l, _)) = set.choices.iter().find(|c| c.1.hash == hash) {
            return Err(format!("후보 {l} 와(과) 똑같음"));
        }
        if art {
            let size = |b: &[u8]| picture::read(b, 1024).map(|i| (i.w, i.h));
            let mine = size(new.bytes)?;
            let mut others = vec![];
            for l in set.choices.keys() {
                others.push((format!("후보 {l}"), size(&bytes(&f, name, &set, l)?)?));
            }
            // 지금 그림이 망가져 읽을 수 없으면 견줄 크기가 없다
            others.extend(current(&f, new.of)?.and_then(|b| Some(("지금 것".to_string(), size(&b).ok()?))));
            if let Some((who, (w, h))) = others.iter().find(|o| o.1 != mine) {
                return Err(format!("크기가 다름: {}x{} 인데 {who} 은(는) {w}x{h}. 같은 크기여야 견줄 수 있음", mine.0, mine.1));
            }
        }
        let letter = LETTERS.iter().find(|l| !set.choices.contains_key(**l)).ok_or(format!("{name} 에는 이미 후보가 {}개 있음. 다른 이름으로 새로 모은다", LETTERS.len()))?;
        let file = format!("{letter}.{}", if art { "png" } else { "moru" });
        f.write(&format!("{at}/{file}"), new.bytes)?;
        set.choices.insert(letter.to_string(), Choice { file, hash, say, by: new.by, origin: new.origin });
        save(&f, name, &set, false)?;
        Ok(letter.to_string())
    })
}

fn save(f: &Fence, name: &str, set: &Set, person: bool) -> Result<(), String> {
    let (path, text) = (format!("{}/{SET}", folder(name)?), serde_json::to_string_pretty(set).unwrap() + "\n");
    if person {
        // 후보는 AI 도 더한다. 사람의 것은 고른 이력이다
        ledger::by_person(f, &path, &serde_json::to_vec(&set.picked).unwrap());
    }
    f.write(&path, text.as_bytes())
}

/// 견줄 때 나란히 놓는 것 하나. `지금` 은 지금 쓰는 것이다
pub struct Shown {
    pub name: String,
    /// 그림이면 그림만
    pub picture: Option<Image>,
    /// 같은 입력으로 같은 틱까지 간 게임의 화면
    pub screen: Result<Image, String>,
    /// 지금 것과 무엇이 달라졌는가 (game_compare 와 같은 답)
    pub apart: Option<Value>,
}

/// 지금 것과 후보들을 같은 입력으로 돌려 나란히 놓는다. 순간을 말하지 않으면 켠 직후의 첫 틱이다
pub fn compare(dir: &Path, name: &str, at: Option<&Moment>) -> Result<Vec<Shown>, String> {
    let f = Fence::new(dir)?;
    let set = one(&f, name)?;
    let first = Moment { seed: 1, input: "_*1".into(), tick: 1, save: String::new(), code: String::new() };
    let at = at.unwrap_or(&first);
    let mut all: Vec<(String, Result<Vec<u8>, String>)> = vec![];
    if let Some(b) = current(&f, &set.of)? {
        all.push(("지금".into(), Ok(b)));
    }
    all.extend(set.choices.keys().map(|l| (l.clone(), bytes(&f, name, &set, l))));
    let mut now: Option<Session> = None;
    let mut out = vec![];
    for (who, b) in all {
        let game = b.clone().and_then(|b| swapped(dir, &set.of, &b)).and_then(|p| at.open(p));
        let picture = b.ok().filter(|_| set.of.starts_with("art/")).and_then(|b| picture::decode(&b).ok()).map(|(w, h, px)| Image { w, h, px });
        let screen = game.as_ref().map(|s| Image::from(&s.frames(&[s.tick()]).remove(0))).map_err(|e| e.clone());
        let apart = match (&now, &game) {
            (Some(a), Ok(b)) => Some(watch::compare(a, b)?),
            _ => None,
        };
        if who == "지금" {
            now = game.ok();
        }
        out.push(Shown { name: who, picture, screen, apart });
    }
    Ok(out)
}

/// 사람에게 물을 것: 이 후보를 골라 넣는다
#[derive(Clone, Debug)]
pub struct Pick {
    dir: PathBuf,
    pub name: String,
    pub letter: String,
    pub set: Set,
    /// 바꾸기 전의 것의 해시
    pub now: Option<String>,
    /// 비었으면 고를 수 있다
    pub why: Vec<String>,
    pub id: String,
}

impl Pick {
    pub fn of(dir: &Path, name: &str, letter: &str) -> Result<Pick, String> {
        let f = Fence::new(dir)?;
        let set = one(&f, name)?;
        let now = current(&f, &set.of)?.map(|b| sha256(&b));
        let c = set.choices.get(letter).ok_or(format!("{name} 에 후보 {letter} 이(가) 없음"))?;
        let mut why = vec![];
        if let Err(e) = bytes(&f, name, &set, letter).and_then(|b| swapped(dir, &set.of, &b).and_then(|_| if set.of.starts_with("art/") { registry::drawing(&f, &b) } else { Ok(()) })) {
            why.push(e);
        } else if now.as_ref() == Some(&c.hash) {
            why.push("지금 쓰는 것과 같습니다".into());
        }
        let id = sha256(serde_json::to_string(&("pick", name, letter, &set, &now)).unwrap().as_bytes());
        Ok(Pick { dir: dir.into(), name: name.into(), letter: letter.into(), set, now, why, id })
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }
    pub fn choice(&self) -> &Choice {
        &self.set.choices[&self.letter]
    }

    /// 지금 쓰는 그림과 고를 그림
    pub fn pictures(&self) -> [Option<Image>; 2] {
        let read = |b: Vec<u8>| picture::decode(&b).ok().map(|(w, h, px)| Image { w, h, px });
        let Some(f) = Fence::new(&self.dir).ok().filter(|_| self.set.of.starts_with("art/")) else { return [None, None] };
        [current(&f, &self.set.of).ok().flatten().and_then(read), bytes(&f, &self.name, &self.set, &self.letter).ok().and_then(read)]
    }

    /// 사람이 좋다고 한 뒤에 부른다. 넣고, 대장을 쓰는 프로젝트의 그림이면 그 그림을 승인한다. 알려야 할 것을 돌려준다
    pub fn accept(&self, via: &str) -> Result<Option<String>, String> {
        let f = Fence::new(&self.dir)?;
        if let Some(why) = self.why.first() {
            return Err(why.clone());
        }
        ledger::alone(&f, || {
            let now = Pick::of(&self.dir, &self.name, &self.letter)?;
            if now.id != self.id {
                return Err("확인하는 동안 후보나 지금 쓰는 것이 바뀜. 넣지 않음".to_string());
            }
            let new = bytes(&f, &self.name, &self.set, &self.letter)?;
            // 있던 것을 먼저 남긴다. 아직 커밋하지 않은 것이면 다른 곳에 없다
            let was = match current(&f, &self.set.of)? {
                None => None,
                Some(b) => Some(self.keep(&f, &b)?),
            };
            ledger::by_person(&f, &self.set.of, &new);
            f.write(&self.set.of, &new)?;
            if let Some(n) = self.set.of.strip_prefix("art/") {
                art::note(&f, n, self.choice().origin.as_ref().unwrap_or(&json!({ "from": format!("{FOLDER}/{}/{}", self.name, self.choice().file), "source": null, "license": null })))?;
                let list = format!("art/{}", art::LIST);
                ledger::by_person(&f, &list, &f.read(&list, MOST)?);
            }
            let mut set = self.set.clone();
            set.picked.push(Picked { choice: self.letter.clone(), hash: self.choice().hash.clone(), at: ledger::now(), via: via.into(), was });
            save(&f, &self.name, &set, true)
        })?;
        // 디스크에 있는 것이 사실이다
        if current(&f, &self.set.of)?.map(|b| sha256(&b)).as_ref() != Some(&self.choice().hash) {
            return Err("넣었으나 그 사이에 파일이 또 바뀜".into());
        }
        if !self.set.of.starts_with("art/") {
            return Ok(Some("넣었습니다. 바뀐 맵이나 소리는 검수한 뒤에 하나씩 승인해야 합니다".into()));
        }
        if !ledger::read(&f)?.is_some_and(|l| registry::begun(&l)) {
            return Ok(Some("넣었습니다. 결과물 대장을 쓰지 않으므로 승인 이력은 후보 폴더에만 남습니다".into()));
        }
        let yes = || -> Result<(), String> {
            let p = project::open(&self.dir)?.map_err(|_| "소스를 읽을 수 없음")?;
            let (shelf, _) = registry::record(&p, None, self.choice().by.clone())?;
            let ask = Ask::of(&p, &shelf, &self.set.of)?;
            // 옛 내용으로 돌아간 것이면 이미 승인되어 있다
            if ask.thing.hash != self.choice().hash {
                return Err("그 사이에 파일이 또 바뀜".into());
            }
            if shelf.yes(&self.set.of).is_some() {
                return Ok(());
            }
            ask.accept(via)
        };
        Ok(yes().err().map(|e| format!("넣었지만 승인은 적지 못했습니다: {e}")))
    }

    /// 있던 것을 후보 폴더에 남긴다. 이미 남긴 것이면 그 이름을 돌려준다
    fn keep(&self, f: &Fence, b: &[u8]) -> Result<String, String> {
        let at = folder(&self.name)?;
        if let Some(c) = self.set.choices.values().find(|c| c.hash == sha256(b)) {
            return Ok(c.file.clone());
        }
        let ending = self.set.of.rsplit('.').next().unwrap();
        for k in 1.. {
            let file = format!("was-{k}.{ending}");
            let path = format!("{at}/{file}");
            if f.has(&path) {
                if f.read(&path, MOST)? == b {
                    return Ok(file);
                }
            } else {
                ledger::by_person(f, &path, b);
                if f.create(&path, b)? {
                    return Ok(file);
                }
            }
        }
        unreachable!()
    }
}

/// 사람과 AI 에게 보일 목록
pub fn list(f: &Fence) -> Result<Vec<Value>, String> {
    let show = |(n, s): (String, Result<Set, String>)| match s {
        Err(e) => json!({ "name": n, "trouble": e }),
        Ok(s) => {
            let choices: Vec<Value> = s.choices.iter().map(|(l, c)| json!({ "letter": l, "say": c.say, "by": c.by })).collect();
            json!({ "name": n, "of": s.of, "at": s.at, "choices": choices, "picked": s.picked.last() })
        }
    };
    Ok(all(f)?.into_iter().map(show).collect())
}
