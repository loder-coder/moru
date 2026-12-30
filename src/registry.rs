//! 결과물 대장의 셈: 무엇이 결과물이고, 무엇에 기대고, 지금 어떤 상태인가. 적힌 것은 ledger.rs 에 있다.
//!
//! 결과물은 파일이 아니라 **선언** 하나다 (맵, 소리, system ...). 이름은 자리에서 나온다: `map cave`, `art/hero.png`, `spec`.
//! const, state, fn 처럼 작은 선언은 따로 세지 않고, 그것을 쓰는 결과물의 내용에 넣는다. 그래서 상수를 고치면
//! 그 상수를 쓰는 것만 바뀐 것이 된다. 다른 결과물을 쓰는 것은 내용이 아니라 의존(needs)이다.
//!
//! 상태는 어디에도 적지 않는다. 언제나 지금의 내용과 대장에서 셈한다. Shelf 는 바뀐 것에 닿는 것만 다시 셈하지만,
//! 처음부터 셈한 것과 늘 같아야 한다 (tests/registry.rs 가 아무렇게나 고치며 견준다).

use crate::fence::Fence;
use crate::ledger::{self, Entry, Ledger, Yes};
use crate::project::{Lock, Project};
use crate::review::{self, Answer};
use crate::session::{Session, Setup};
use crate::sha::sha256;
use crate::sim::Trace;
use crate::snap::Img;
use crate::syntax::{lex, Parser, Piece};
use crate::{approval, picture};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::path::PathBuf;

const DESIGN: &str = "design";
const PLAYS: &str = "proof/play";
pub const PALETTE: &str = "design/palette.json";
const MOST: u64 = 16 << 20;

/// 종류와 사람에게 말할 이름
pub const KINDS: [(&str, &str); 13] = [
    ("gdd", "기획서"),
    ("art-bible", "아트 바이블"),
    ("palette", "팔레트"),
    ("spec", "명세"),
    ("sprite", "스프라이트"),
    ("animation", "애니메이션"),
    ("tileset", "타일셋"),
    ("map", "맵"),
    ("sound", "소리"),
    ("music", "음악"),
    ("vfx", "화면 효과"),
    ("code", "코드"),
    ("playtest", "플레이 기록"),
];

/// 사람이 보거나 듣고 정해야 하는 종류. 코드와 플레이 기록은 기계의 검수로 충분하다
pub fn judged(kind: &str) -> bool {
    !matches!(kind, "code" | "playtest")
}

/// 이 종류의 결과물이 있을 수 있는 폴더들. 대장이 자리에서 종류를 셈하는 것(`kind_of`, `kind_of_file`)과 짝이다
pub fn places(kind: &str) -> &'static [&'static str] {
    match kind {
        "gdd" | "art-bible" => &["design/"],
        "palette" => &["design/", "src/"],
        "spec" => &["spec/"],
        "sprite" => &["art/", "src/"],
        "playtest" => &["proof/play/"],
        _ => &["src/"],
    }
}

/// `moru check` 를 다 해야 통과했는지 알 수 있는 종류
pub fn proven(kind: &str) -> bool {
    matches!(kind, "map" | "code" | "vfx" | "spec" | "playtest")
}

/// 셈에 들어가는 것 전부
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Input {
    /// src/ 의 파일과 글
    pub sources: BTreeMap<String, String>,
    /// art/*.png, design/*, proof/play/*.trace 와 바이트의 해시
    pub files: BTreeMap<String, String>,
    /// 명세의 해시와, spec.lock 이 그것과 같은가
    pub spec: Option<(String, bool)>,
    /// 사람이 거절한 것: 이름마다 내용의 해시와 답의 번호
    pub refused: BTreeMap<String, Vec<(String, u32)>>,
}

impl Input {
    pub fn of(p: &Project) -> Result<Input, String> {
        let f = Fence::new(&p.dir)?;
        let mut files = BTreeMap::new();
        for (folder, ending) in [("art", ".png"), (DESIGN, ".md"), (DESIGN, ".json"), (PLAYS, ".trace")] {
            for n in f.list(folder, ending)? {
                let path = format!("{folder}/{n}");
                let hash = sha256(&f.read(&path, MOST)?);
                files.insert(path, hash);
            }
        }
        let sources = p.src.names.iter().cloned().zip(p.src.texts.iter().cloned()).filter(|s| s.0.starts_with("src/")).collect();
        let mut refused: BTreeMap<String, Vec<(String, u32)>> = BTreeMap::new();
        for (k, r) in review::all(&f)? {
            // 후보를 거절한 것은 지금 쓰는 것을 거절한 것이 아니다
            if let Some(r) = r.ok().filter(|r| r.answer == Answer::Reject && r.candidate.is_none()) {
                refused.entry(r.of).or_default().push((r.hash, k));
            }
        }
        Ok(Input { sources, files, spec: Some((p.contract_hash(), matches!(p.lock(), Lock::Same))), refused })
    }
}

/// 지금 있는 결과물 하나
#[derive(Clone, Debug, PartialEq)]
pub struct Thing {
    pub kind: &'static str,
    /// art/hero.png, src/level.moru
    pub file: String,
    /// 선언이면 첫 줄과 마지막 줄
    pub lines: Option<(u32, u32)>,
    pub hash: String,
    pub needs: BTreeSet<String>,
    /// 내용에 들어간 작은 선언들: 이름과 정규 문장
    pub with: BTreeMap<String, String>,
    /// 자기 자신의 정규 문장
    pub text: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Is {
    Changed,
    Stale,
    Unchecked,
    ApprovalRequired,
    Good,
}

impl Is {
    pub fn word(self) -> &'static str {
        ["changed", "stale", "unchecked", "approval_required", "good"][self as usize]
    }
}

/// 셈한 상태. 기계의 검수와 사람의 승인은 따로 답한다
#[derive(Clone, Debug, PartialEq)]
pub struct State {
    pub is: Is,
    /// 대장에 적힌 내용과 다르다 (아직 없는 것도)
    pub changed: bool,
    /// 확인한 뒤에 바뀐, 기대는 것들
    pub stale: Vec<String>,
    /// 지금 내용이 기계의 검수를 통과했는가
    pub checked: bool,
    /// 승인이 필요 없으면 None
    pub approved: Option<bool>,
    /// 서로 기대어 돌고 있으면 그 고리
    pub ring: Vec<String>,
}

/// 결과물의 목록과 상태. update 로 바뀐 것만 다시 셈한다
#[derive(Clone, Default)]
pub struct Shelf {
    input: Input,
    ledger: Ledger,
    /// 이름 → 파일과 조각
    pieces: BTreeMap<String, (String, Piece)>,
    pub things: BTreeMap<String, Thing>,
    /// 셈하면서 찾아본 이름들. 여기 있는 것이 바뀌거나 생기면 다시 셈한다
    asked: BTreeMap<String, BTreeSet<String>>,
    pub states: BTreeMap<String, State>,
    rings: Vec<Vec<String>>,
}

/// `kind_of` 를 말로. 맡은 AI 가 무엇을 만들어도 되는지 알게 한다
pub const WORDS: &str =
    "src/ 의 선언은 sprite, map, music, palette 가 저마다 그 종류이고, sound 와 mixer 는 sound, anim 은 animation, tiles 는 tileset, draw 는 vfx, system 과 start 와 tick 과 game 은 code 다";

fn kind_of(p: &Piece) -> Option<&'static str> {
    Some(match p.word {
        "map" => "map",
        "sound" | "mixer" => "sound",
        "music" => "music",
        "palette" => "palette",
        "anim" => "animation",
        "tiles" => "tileset",
        "draw" => "vfx",
        "system" | "start" | "tick" | "game" => "code",
        // 파일을 가리키기만 하는 스프라이트는 작은 선언이다. 결과물은 그 파일이다
        "sprite" if !p.refs.iter().any(|r| r.starts_with('"')) => "sprite",
        _ => return None,
    })
}

fn name_of(p: &Piece) -> String {
    if p.word == p.name {
        p.name.clone()
    } else {
        format!("{} {}", p.word, p.name)
    }
}

fn kind_of_file(path: &str) -> &'static str {
    let name = path.rsplit('/').next().unwrap().to_lowercase();
    match path.split('/').next() {
        Some("art") => "sprite",
        Some("proof") => "playtest",
        _ if name.contains("palette") && name.ends_with(".json") => "palette",
        _ if name.starts_with("art") => "art-bible",
        _ => "gdd",
    }
}

fn read(name: &str, text: &str) -> Result<Vec<Piece>, String> {
    let bad = |d: crate::diag::Diag| format!("{name}: {}", d.message);
    let mut p = Parser::new(lex(0, text).map_err(bad)?);
    p.file(false).map_err(bad)?;
    Ok(p.pieces())
}

impl Shelf {
    /// 처음부터 셈한다
    pub fn new(input: Input, ledger: Ledger) -> Result<Shelf, String> {
        let mut s = Shelf::default();
        s.update(input, ledger)?;
        Ok(s)
    }

    /// 바뀐 것에 닿는 것만 다시 셈한다. 소스를 읽을 수 없으면 아무것도 바꾸지 않는다
    pub fn update(&mut self, input: Input, ledger: Ledger) -> Result<(), String> {
        let differs = |n: &&String| self.input.sources.get(*n) != input.sources.get(*n);
        let touched: BTreeSet<String> = self.input.sources.keys().chain(input.sources.keys()).filter(differs).cloned().collect();
        let mut new = vec![];
        for n in touched.iter().filter_map(|n| input.sources.get_key_value(n)) {
            new.extend(read(n.0, n.1)?.into_iter().map(|p| (p.name.clone(), (n.0.clone(), p))));
        }
        // 여기서부터는 실패하지 않는다. 옮겨 간 선언이 사라지지 않게 먼저 모두 뺀다
        let mut changed: BTreeSet<String> = BTreeSet::new();
        let old: Vec<String> = self.pieces.iter().filter(|p| touched.contains(&p.1 .0)).map(|p| p.0.clone()).collect();
        let old: BTreeMap<String, (String, Piece)> = old.into_iter().map(|n| (n.clone(), self.pieces.remove(&n).unwrap())).collect();
        self.pieces.extend(new);
        let refused: Vec<String> = self.input.refused.keys().chain(input.refused.keys()).filter(|n| self.input.refused.get(*n) != input.refused.get(*n)).cloned().collect();
        let here = |n: &String| self.pieces.get(n).filter(|p| touched.contains(&p.0));
        changed.extend(old.keys().chain(self.pieces.keys()).filter(|n| old.get(*n) != here(n)).cloned());
        changed.extend(self.input.files.keys().chain(input.files.keys()).filter(|n| self.input.files.get(*n) != input.files.get(*n)).cloned());
        if self.input.spec != input.spec {
            changed.insert(approval::SPEC.into());
        }
        self.input = input;

        // 지금 있는 결과물들
        let mut live: BTreeMap<String, Option<String>> = self.pieces.iter().filter(|p| kind_of(&p.1 .1).is_some()).map(|(n, p)| (name_of(&p.1), Some(n.clone()))).collect();
        live.extend(self.input.files.keys().map(|n| (n.clone(), None)));
        if self.input.spec.is_some() {
            live.insert(approval::SPEC.into(), None);
        }
        let mut dirty: BTreeSet<String> = self.things.keys().filter(|n| !live.contains_key(*n)).cloned().collect();
        for n in &dirty {
            self.things.remove(n);
            self.asked.remove(n);
            self.states.remove(n);
        }
        let again = |n: &str, piece: &Option<String>| {
            let asked = self.asked.get(n);
            asked.is_none_or(|a| a.iter().any(|w| changed.contains(w))) || piece.as_ref().is_some_and(|p| changed.contains(p)) || changed.contains(n)
        };
        let todo: Vec<(String, Option<String>)> = live.into_iter().filter(|(n, p)| again(n, p)).collect();
        for (n, piece) in todo {
            let (thing, asked) = self.thing(&n, piece.as_deref());
            if self.things.get(&n) != Some(&thing) {
                dirty.insert(n.clone());
            }
            self.asked.insert(n.clone(), asked);
            self.things.insert(n, thing);
        }
        // 플레이 기록은 게임을 이루는 것 모두에 기댄다
        let all: BTreeSet<String> = self.things.iter().filter(|t| matches!(t.1.kind, "code" | "map" | "animation" | "tileset")).map(|t| t.0.clone()).collect();
        for (n, t) in self.things.iter_mut().filter(|t| t.1.kind == "playtest" && t.1.needs != all) {
            t.needs = all.clone();
            dirty.insert(n.clone());
        }

        dirty.extend(refused);
        dirty.extend(self.ledger.keys().chain(ledger.keys()).filter(|n| self.ledger.get(*n) != ledger.get(*n)).cloned());
        self.ledger = ledger;
        let was = std::mem::replace(&mut self.rings, rings(&self.things));
        dirty.extend(was.into_iter().chain(self.rings.iter().cloned()).flatten());
        if changed.contains(approval::SPEC) {
            dirty.insert(approval::SPEC.into());
        }
        let near: Vec<String> = self.things.iter().filter(|(n, t)| dirty.contains(*n) || t.needs.iter().any(|w| dirty.contains(w))).map(|t| t.0.clone()).collect();
        for n in near {
            let s = self.state(&n);
            self.states.insert(n, s);
        }
        Ok(())
    }

    /// 결과물 하나를 셈한다. 찾아본 이름들을 함께 준다
    fn thing(&self, name: &str, piece: Option<&str>) -> (Thing, BTreeSet<String>) {
        let mut asked = BTreeSet::new();
        let mut needs = BTreeSet::new();
        let Some((file, p)) = piece.map(|p| &self.pieces[p]) else {
            let spec = name == approval::SPEC;
            let (kind, hash) = if spec { ("spec", self.input.spec.clone().unwrap().0) } else { (kind_of_file(name), self.input.files[name].clone()) };
            // 그림은 정한 색만 써야 한다. 그래서 팔레트가 바뀌면 다시 확인한다
            if name.starts_with("art/") {
                asked.insert(PALETTE.to_string());
                needs.extend(self.input.files.contains_key(PALETTE).then(|| PALETTE.to_string()));
            }
            let file = if spec { "spec/".into() } else { name.to_string() };
            return (Thing { kind, file, lines: None, hash, needs, with: BTreeMap::new(), text: String::new() }, asked);
        };
        let mut with = BTreeMap::new();
        let mut todo: Vec<&str> = p.refs.iter().map(|r| r.as_str()).collect();
        if p.word == "palette" {
            asked.insert(PALETTE.to_string());
            needs.extend(self.input.files.contains_key(PALETTE).then(|| PALETTE.to_string()));
        }
        while let Some(r) = todo.pop() {
            let path = r.strip_prefix('"').and_then(|r| r.strip_suffix('"')).map(|f| format!("art/{f}"));
            if !asked.insert(path.clone().unwrap_or(r.to_string())) {
                continue;
            }
            if let Some(path) = path {
                needs.extend(self.input.files.contains_key(&path).then_some(path));
            } else if let Some((_, q)) = self.pieces.get(r).filter(|q| q.1.name != p.name) {
                if kind_of(q).is_some() {
                    needs.insert(name_of(q));
                } else {
                    with.insert(if q.word == "color" { q.name.clone() } else { format!("{} {}", q.word, q.name) }, q.text.clone());
                    todo.extend(q.refs.iter().map(|r| r.as_str()));
                }
            }
        }
        let all = with.iter().fold(p.text.clone(), |s, (n, t)| s + "\n" + n + "\t" + t);
        let thing = Thing { kind: kind_of(p).unwrap(), file: file.clone(), lines: Some((p.from.line, p.to)), hash: sha256(all.as_bytes()), needs, with, text: p.text.clone() };
        (thing, asked)
    }

    fn state(&self, name: &str) -> State {
        let t = &self.things[name];
        let e = self.ledger.get(name);
        let changed = e.is_none_or(|e| e.hash != t.hash);
        // 기대는 것의 지금 버전: 내용이 대장과 다르면 아직 버전이 없는 새것이다
        let version = |n: &String| self.things.get(n).and_then(|t| self.ledger.get(n).filter(|e| e.hash == t.hash).map(|e| e.version));
        let was = |n: &String| e.and_then(|e| e.needs.get(n).copied());
        // 한 번도 통과한 적이 없으면 낡을 것도 없다. 확인 전일 뿐이다
        let mut stale: Vec<String> = vec![];
        if let Some(e) = e.filter(|e| e.checked.is_some()) {
            stale.extend(t.needs.iter().filter(|n| was(n).is_none() || version(n) != was(n)).cloned());
            stale.extend(e.needs.keys().filter(|n| !t.needs.contains(*n)).cloned());
            stale.sort();
        }
        let checked = e.is_some_and(|e| e.checked.as_ref() == Some(&t.hash));
        let approved = match t.kind {
            "spec" => Some(self.input.spec.as_ref().is_some_and(|s| s.1)),
            k => judged(k).then(|| self.yes(name).is_some()),
        };
        let ring = self.rings.iter().find(|r| r.iter().any(|n| n == name)).cloned().unwrap_or_default();
        let is = if changed {
            Is::Changed
        } else if !stale.is_empty() || !ring.is_empty() {
            Is::Stale
        } else if !checked {
            Is::Unchecked
        } else if approved == Some(false) {
            Is::ApprovalRequired
        } else {
            Is::Good
        };
        State { is, changed, stale, checked, approved, ring }
    }

    /// 지금 내용을 승인한 기록. 옛 내용으로 돌아가면 옛 승인이 나온다. 승인한 뒤에 거절했으면 승인이 아니다
    pub fn yes(&self, name: &str) -> Option<&Yes> {
        let t = self.things.get(name)?;
        let yes = self.ledger.get(name)?.approved.iter().rev().find(|y| y.hash == t.hash)?;
        self.no(name).is_none_or(|k| k <= yes.after).then_some(yes)
    }

    /// 선언이면 소스에 적힌 그대로의 글
    pub fn written(&self, name: &str) -> String {
        let Some((t, (a, b))) = self.things.get(name).and_then(|t| Some((t, t.lines?))) else { return String::new() };
        let all = self.input.sources.get(&t.file).map_or("", |s| s.as_str());
        all.lines().skip(a as usize - 1).take((b + 1 - a) as usize).collect::<Vec<_>>().join("\n")
    }

    /// 지금 내용을 거절한 마지막 답의 번호
    pub fn no(&self, name: &str) -> Option<u32> {
        let t = self.things.get(name)?;
        self.input.refused.get(name)?.iter().filter(|r| r.0 == t.hash).map(|r| r.1).max()
    }

    /// 화면에 그려진 그림이 어느 결과물에서 왔는가. 그림의 이름은 `hero`, `hero.walk[2]`, `walls[위 왼쪽]` 꼴이다
    pub fn owners(&self, sprite: &str) -> Vec<String> {
        let base = sprite.split(['.', '[']).next().unwrap_or("");
        let Some((_, p)) = self.pieces.get(base) else { return vec![] };
        let files = p.refs.iter().filter_map(|r| Some(format!("art/{}", r.strip_prefix('"')?.strip_suffix('"')?))).filter(|f| self.input.files.contains_key(f));
        kind_of(p).map(|_| name_of(p)).into_iter().chain(files).collect()
    }

    pub fn entry(&self, name: &str) -> Option<&Entry> {
        self.ledger.get(name)
    }

    /// 대장을 쓰고 있는가. 명세의 승인 이력만 있는 것은 아직 쓰는 것이 아니다
    pub fn begun(&self) -> bool {
        begun(&self.ledger)
    }
}

pub fn begun(l: &Ledger) -> bool {
    l.keys().any(|n| n != approval::SPEC)
}

/// 서로 기대어 도는 고리들. 소스에서 셈한 의존에는 생기지 않아야 한다
fn rings(things: &BTreeMap<String, Thing>) -> Vec<Vec<String>> {
    fn go<'a>(n: &'a str, things: &'a BTreeMap<String, Thing>, path: &mut Vec<&'a str>, done: &mut HashSet<&'a str>, out: &mut Vec<Vec<String>>) {
        if let Some(i) = path.iter().position(|p| *p == n) {
            out.push(path[i..].iter().map(|s| s.to_string()).collect());
        } else if !done.contains(n) {
            path.push(n);
            things.get(n).into_iter().flat_map(|t| &t.needs).for_each(|m| go(m, things, path, done, out));
            path.pop();
            done.insert(n);
        }
    }
    let (mut done, mut out) = (HashSet::new(), vec![]);
    things.keys().for_each(|n| go(n, things, &mut vec![], &mut done, &mut out));
    out
}

// ---- 기계의 검수. 막는 것은 확실한 것뿐이다. 색이 너무 많다거나 출처가 없다는 것은 `moru art` 가 알린다

/// 결과물마다: 통과했는가. 아직 볼 수 없는 것(명세와 코드는 `moru check` 를 다 해야 안다)은 없다
pub type Found = BTreeMap<String, Result<(), String>>;

/// 다시 돌린 플레이 기록이 닿은 목표들
pub type Reached = BTreeMap<String, Vec<String>>;

/// 색을 적은 글에서 #rrggbb 를 모두 찾는다. 꼴은 정하지 않는다 (목록이어도, 이름을 붙여도 된다)
fn colors(v: &Value, out: &mut BTreeSet<[u8; 3]>) {
    match v {
        Value::String(s) => {
            if let Some(n) = s.strip_prefix('#').filter(|h| h.len() == 6).and_then(|h| u32::from_str_radix(h, 16).ok()) {
                out.insert([(n >> 16) as u8, (n >> 8) as u8, n as u8]);
            }
        }
        Value::Array(a) => a.iter().for_each(|v| colors(v, out)),
        Value::Object(o) => o.values().for_each(|v| colors(v, out)),
        _ => {}
    }
}

/// PNG 하나의 검수: 읽을 수 있고, 비어 있지 않고, 정한 색만 쓰는가
pub fn drawing(f: &Fence, bytes: &[u8]) -> Result<(), String> {
    let only = f.has(PALETTE).then(|| palette(f)).transpose()?;
    let img = picture::read(bytes, 1024)?;
    if img.px.iter().all(|p| p[3] == 0) {
        return Err("전부 투명함".into());
    }
    only.map_or(Ok(()), |only| within(outside(&img, &only)))
}

fn within(n: usize) -> Result<(), String> {
    if n == 0 {
        Ok(())
    } else {
        Err(format!("{PALETTE} 에 없는 색 {n}가지"))
    }
}

pub(crate) fn palette(f: &Fence) -> Result<BTreeSet<[u8; 3]>, String> {
    let mut v = BTreeSet::new();
    colors(&serde_json::from_str(&f.text(PALETTE, MOST)?).map_err(|e| format!("{PALETTE} 를 읽을 수 없음: {e}"))?, &mut v);
    if v.is_empty() {
        return Err(format!("{PALETTE} 에 #rrggbb 꼴의 색이 없음"));
    }
    Ok(v)
}

fn outside(img: &Img, only: &BTreeSet<[u8; 3]>) -> usize {
    img.px.iter().filter(|p| p[3] > 0).map(|p| [p[0], p[1], p[2]]).filter(|c| !only.contains(c)).collect::<BTreeSet<_>>().len()
}

/// 플레이 기록을 지금의 코드에서 다시 돌린다: 닿은 목표들
pub(crate) fn replay(p: &Project, f: &Fence, path: &str) -> Result<Vec<String>, String> {
    let text = f.text(path, MOST)?;
    let (seed, rest) = text.split_once('\n').ok_or("기록의 꼴이 아님")?;
    let seed = seed.strip_prefix("seed ").and_then(|s| s.trim().parse().ok()).ok_or("첫 줄에 seed 가 없음")?;
    let t = Trace::parse(seed, rest.trim())?;
    let mut s = Session::of(p.clone(), Setup { seed, ..Setup::default() })?;
    s.step(&t.inputs().collect::<Vec<_>>(), None, &mut |_, _| {});
    match s.violation() {
        Some(v) => Err(format!("{}틱에 규칙이나 안전 검사가 깨짐: {}", s.tick(), v["what"].as_str().unwrap_or(""))),
        None => Ok(s.reached().keys().cloned().collect()),
    }
}

/// 지금 있는 결과물들을 검수한다. `full` 은 `moru check` 를 다 한 결과이고, 하지 않았으면 None 이다
pub fn examine(p: &Project, shelf: &Shelf, full: Option<bool>) -> Result<(Found, Reached), String> {
    let f = Fence::new(&p.dir)?;
    let only = shelf.things.contains_key(PALETTE).then(|| palette(&f));
    let (mut found, mut reached) = (Found::new(), Reached::new());
    for (n, t) in &shelf.things {
        let r = match t.kind {
            "map" | "code" | "vfx" | "spec" => match full {
                None => continue,
                Some(true) => Ok(()),
                Some(false) => Err("moru check 를 통과하지 못함".into()),
            },
            "playtest" => match full {
                None => continue,
                Some(_) => replay(p, &f, n).and_then(|now| {
                    // 전에 닿던 목표에 이제 닿지 못하면 실패다. 기록이 바뀌었으면 새로 센다
                    let e = shelf.entry(n).filter(|e| e.hash == t.hash);
                    let lost: Vec<_> = e.into_iter().flat_map(|e| &e.reached).filter(|g| !now.contains(g)).cloned().collect();
                    reached.insert(n.clone(), now);
                    if lost.is_empty() {
                        Ok(())
                    } else {
                        Err(format!("전에 닿던 목표에 닿지 못함: {}", lost.join(", ")))
                    }
                }),
            },
            "sprite" if t.lines.is_none() => f.read(n, picture::MOST).and_then(|b| drawing(&f, &b)),
            "palette" if t.lines.is_none() => only.clone().map_or(Ok(()), |r| r.map(|_| ())),
            "palette" => match &only {
                Some(Ok(only)) => {
                    let mut used = BTreeSet::new();
                    let hex = |t: &str| colors(&t.rsplit(' ').next().unwrap_or("").into(), &mut used);
                    shelf.pieces.values().filter(|p| p.1.word == "color").map(|p| p.1.text.as_str()).for_each(hex);
                    within(used.difference(only).count())
                }
                Some(Err(e)) => Err(e.clone()),
                None => Ok(()),
            },
            "gdd" | "art-bible" => f.text(n, MOST).and_then(|s| if s.trim().is_empty() { Err("비어 있음".into()) } else { Ok(()) }),
            // 나머지 선언은 컴파일된 것으로 검수가 끝난다. 좋은지는 사람이 보고 듣는다
            _ => Ok(()),
        };
        found.insert(n.clone(), r);
    }
    Ok((found, reached))
}

fn heard(kind: &str) -> bool {
    matches!(kind, "sound" | "music")
}

fn needs(t: &Thing, versions: &BTreeMap<String, u64>) -> BTreeMap<String, u64> {
    t.needs.iter().map(|m| (m.clone(), versions.get(m).copied().unwrap_or(0))).collect()
}

/// 검수한 결과를 대장에 적는다. 내용이 바뀐 것은 버전을 올린다. **승인은 건드리지 않는다.**
pub fn settle(shelf: &Shelf, ledger: &mut Ledger, found: &Found, reached: &Reached, by: Option<Value>) {
    for (n, t) in &shelf.things {
        let e = ledger.entry(n.clone()).or_default();
        if e.hash != t.hash {
            (e.hash, e.version, e.by) = (t.hash.clone(), e.version + 1, by.clone());
            e.reached.clear();
        }
        (e.kind, e.at) = (t.kind.into(), vec![if t.lines.is_some() { format!("{}#{n}", t.file) } else { t.file.clone() }]);
    }
    let versions: BTreeMap<String, u64> = ledger.iter().map(|(n, e)| (n.clone(), e.version)).collect();
    for (n, t) in &shelf.things {
        let e = ledger.get_mut(n).unwrap();
        if found.get(n) == Some(&Ok(())) {
            // 내용은 그대로인데 기대는 것이 바뀐 소리는 기계가 아니라 사람이 다시 듣는다 (accept 가 적는다)
            if !heard(t.kind) || e.checked.as_ref() != Some(&t.hash) {
                e.needs = needs(t, &versions);
            }
            e.checked = Some(t.hash.clone());
            if let Some(r) = reached.get(n).filter(|_| e.reached.is_empty()) {
                e.reached = r.clone();
            }
        } else if found.contains_key(n) {
            // 통과하던 내용이 이제 통과하지 못한다
            e.checked = None;
        }
    }
}

/// `moru check` 가 끝난 뒤: 결과물을 검수해 대장에 적고, 통과하지 못한 것들을 돌려준다
pub fn record(p: &Project, full: Option<bool>, by: Option<Value>) -> Result<(Shelf, Found), String> {
    let f = Fence::new(&p.dir)?;
    let shelf = Shelf::new(Input::of(p)?, ledger::read(&f)?.unwrap_or_default())?;
    let (found, reached) = examine(p, &shelf, full)?;
    let now = ledger::edit(&f, |l| {
        settle(&shelf, l, &found, &reached, by);
        Ok(l.clone())
    })?;
    Ok((Shelf::new(Input::of(p)?, now)?, found))
}

// ---- 사람의 승인

/// 승인을 기다리는 결과물 하나. 명세는 approval.rs 의 Proposal 이 맡는다
#[derive(Clone, Debug)]
pub struct Ask {
    dir: PathBuf,
    pub name: String,
    pub thing: Thing,
    pub version: u64,
    /// 전에 승인한 적이 있으면 그 마지막
    pub last: Option<Yes>,
    /// 비었으면 승인할 수 있다
    pub why: Vec<String>,
    /// 보인 것의 해시
    pub id: String,
}

impl Ask {
    pub fn of(p: &Project, shelf: &Shelf, name: &str) -> Result<Ask, String> {
        let thing = shelf.things.get(name).ok_or(format!("`{name}` 라는 결과물이 없음"))?.clone();
        if thing.kind == "spec" {
            return Err("명세는 명세의 승인으로 한다".into());
        }
        let s = &shelf.states[name];
        let e = shelf.entry(name);
        let mut why = vec![];
        if !judged(thing.kind) {
            why.push("사람의 승인이 필요하지 않은 종류입니다. 기계의 검수로 충분합니다".to_string());
        } else if !shelf.begun() {
            why.push("결과물 대장을 아직 쓰지 않습니다".into());
        } else if s.changed {
            why.push("내용이 바뀐 뒤에 아직 검수하지 않았습니다".into());
        } else if !s.checked {
            why.push("기계의 검수를 통과하지 못했습니다".into());
        } else if !s.stale.is_empty() && !heard(thing.kind) {
            why.push(format!("기대는 것이 바뀌었습니다. 먼저 검수하세요: {}", s.stale.join(", ")));
        } else if s.approved == Some(true) && s.stale.is_empty() {
            why.push("이미 승인된 내용과 같습니다".into());
        }
        let seen = (name, &thing.hash, &thing.needs, e.map(|e| (e.version, &e.checked, &e.needs)));
        let id = sha256(serde_json::to_string(&seen).unwrap().as_bytes());
        Ok(Ask { dir: p.dir.clone(), name: name.into(), version: e.map_or(0, |e| e.version), last: e.and_then(|e| e.approved.last().cloned()), thing, why, id })
    }

    pub fn dir(&self) -> &std::path::Path {
        &self.dir
    }

    /// 사람이 좋다고 한 뒤에 부른다. 디스크를 다시 읽어, 보인 것과 다르면 적지 않는다
    pub fn accept(&self, via: &str) -> Result<(), String> {
        if let Some(why) = self.why.first() {
            return Err(why.clone());
        }
        // 이보다 뒤의 거절만 이 승인을 뒤집는다
        let after = review::all(&Fence::new(&self.dir)?)?.last().map_or(0, |r| r.0);
        let read = || -> Result<(Project, Shelf), String> {
            let p = crate::project::open(&self.dir)?.map_err(|_| "확인하는 동안 소스가 바뀌어 읽을 수 없게 됨. 승인하지 않음")?;
            let shelf = Shelf::new(Input::of(&p)?, ledger::read(&Fence::new(&p.dir)?)?.unwrap_or_default())?;
            Ok((p, shelf))
        };
        let (p, shelf) = read()?;
        let now = Ask::of(&p, &shelf, &self.name)?;
        if now.id != self.id {
            return Err("확인하는 동안 이 결과물이 바뀜. 승인하지 않음. 바뀐 것을 다시 보고 승인하세요".into());
        }
        // 그 사이에 다른 창에서 승인했으면 또 적지 않는다
        if let Some(why) = now.why.first() {
            return Err(why.clone());
        }
        let f = Fence::new(&self.dir)?;
        ledger::edit(&f, |l| {
            let versions: BTreeMap<String, u64> = l.iter().map(|(n, e)| (n.clone(), e.version)).collect();
            let e = l.get_mut(&self.name).filter(|e| e.hash == self.thing.hash && e.version == self.version).ok_or("확인하는 동안 대장이 바뀜. 승인하지 않음")?;
            e.needs = needs(&self.thing, &versions);
            let yes = Yes { hash: self.thing.hash.clone(), version: Some(self.version), at: ledger::now(), via: via.into(), after, files: BTreeMap::new() };
            let (path, bytes) = ledger::yes_mark(&self.name, &yes);
            ledger::by_person(&f, &path, &bytes);
            e.approved.push(yes);
            Ok(())
        })?;
        let (_, shelf) = read()?;
        if shelf.yes(&self.name).is_none() {
            return Err("승인을 적었으나 그 사이에 내용이 또 바뀜. 지금의 내용은 승인되지 않았음".into());
        }
        Ok(())
    }
}

// ---- 배포판을 만들어도 되는가

/// 대장을 쓰는 프로젝트에서 아직 막히는 까닭들. 비었으면 만들 수 있다.
/// 프로젝트를 통째로 승인하는 길은 없다. 결과물마다 지금 내용이 검수와 승인을 모두 지나야 한다
pub fn blocked(p: &Project, shelf: &Shelf, found: &Found) -> Result<Vec<String>, String> {
    let mut out = vec![];
    for r in list(shelf, Some(found)).iter().filter(|r| r["state"] != "good") {
        let why: Vec<&str> = r["why"].as_array().unwrap().iter().filter_map(|w| w.as_str()).collect();
        let word = match r["state"].as_str().unwrap() {
            "changed" => "검수한 뒤에 바뀜",
            "stale" => "낡음",
            "unchecked" => "검수를 통과하지 않음",
            _ => "승인 필요",
        };
        out.push(format!("{} — {word}{}{}", r["name"].as_str().unwrap(), if why.is_empty() { "" } else { ": " }, why.join(" · ")));
    }
    let all = review::all(&Fence::new(&p.dir)?)?;
    out.extend(all.iter().filter_map(|(k, r)| Some(format!("{}/{k}.json — {}", review::FOLDER, r.as_ref().err()?))));
    out.extend(review::lost(p, &all).iter().map(|l| format!("{} — 지켜 달라던 곳을 사람이 다시 봐야 함 ({}번 답의 {}번): {}", l.of, l.review, l.n, l.why)));
    Ok(out)
}

// ---- 보이기

/// 사람과 AI 에게 보일 목록. 명령줄(--json)과 Studio 가 같은 것을 쓴다
pub fn list(shelf: &Shelf, found: Option<&Found>) -> Vec<Value> {
    let one = |(n, t): (&String, &Thing)| {
        let (s, e) = (&shelf.states[n], shelf.entry(n));
        let now = |m: &String| shelf.entry(m).map(|e| e.version);
        let needs: Vec<Value> = t.needs.iter().map(|m| json!({ "name": m, "was": e.and_then(|e| e.needs.get(m)), "now": now(m), "stale": s.stale.contains(m) })).collect();
        let fault = found.and_then(|f| f.get(n)).and_then(|r| r.as_ref().err());
        let mut why = vec![];
        if s.changed {
            why.push(if e.is_none_or(|e| e.version == 0) { "아직 대장에 없음".to_string() } else { "대장에 적힌 뒤로 내용이 바뀜".into() });
        }
        why.extend((!s.changed && !s.stale.is_empty()).then(|| format!("기대는 것이 바뀜: {}", s.stale.join(", "))));
        why.extend((!s.ring.is_empty()).then(|| format!("서로 기대고 있음: {}", s.ring.join(" → "))));
        why.extend(fault.map(|f| format!("검수 실패: {f}")));
        why.extend((s.approved == Some(false)).then(|| match (shelf.no(n), e.is_some_and(|e| !e.approved.is_empty())) {
            (Some(k), _) => format!("사람이 거절함 ({k}번 답)"),
            (_, true) => "승인한 내용과 다름".to_string(),
            _ => "사람이 아직 승인하지 않음".into(),
        }));
        json!({
            "name": n, "kind": t.kind, "at": t.file, "line": t.lines.map(|l| l.0), "hash": t.hash, "version": e.map(|e| e.version), "by": e.and_then(|e| e.by.clone()),
            "state": s.is.word(), "checked": s.checked && !s.changed, "failed": fault.is_some(), "approved": s.approved, "refused": shelf.no(n).filter(|_| s.approved == Some(false)),
            "approval": shelf.yes(n).map(|y| json!({ "at": y.at, "via": y.via, "version": y.version })), "needs": needs, "why": why,
        })
    };
    shelf.things.iter().map(one).collect()
}
