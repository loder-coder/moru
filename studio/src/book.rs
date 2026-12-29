//! 결과물 대장을 화면에 보일 꼴로: 목록, 사람의 답, 후보, 그리고 저마다 사람에게 물을 수 있는 것.
//!
//! 셈은 모두 엔진(registry, review, candidates)이 한다. 여기서는 모아서 이름표(id)를 붙인다. 화면은 이 이름표로만
//! 무엇을 말하는지 가리킬 수 있고, 이름표가 없는 것에는 닿지 못한다.

use crate::consent::Subject;
use moru::fence::Fence;
use moru::project::Project;
use moru::registry::{self, Ask, Found, Input, Shelf};
use moru::review::{self, Close, State};
use moru::{candidates, ledger};
use serde_json::{json, Value};
use std::collections::BTreeMap;

/// 화면에 올릴 후보 묶음의 수. 넣어서 컴파일해 보므로 끝없이 하지 않는다
const SETS: usize = 20;

pub struct Book {
    pub project: Project,
    pub shelf: Shelf,
    pub view: Value,
    /// 이름표마다 그것이 가리키는 것
    pub asks: BTreeMap<String, Subject>,
}

/// 마지막으로 다 한 검수와 그때의 내용
pub type Full = Option<(Input, Found)>;

impl Book {
    /// `shelf` 는 바로 앞의 것이다. 바뀐 것만 다시 셈한다
    pub fn of(p: &Project, mut shelf: Shelf, full: &Full) -> Result<Book, String> {
        let f = Fence::new(&p.dir)?;
        let input = Input::of(p)?;
        shelf.update(input.clone(), ledger::read(&f)?.unwrap_or_default())?;
        let mut found = registry::examine(p, &shelf, None)?.0;
        if let Some((_, old)) = full.as_ref().filter(|x| x.0 == input) {
            for (n, r) in old {
                found.entry(n.clone()).or_insert_with(|| r.clone());
            }
        }
        let mut asks = BTreeMap::new();
        let mut put = |s: Subject| {
            let id = s.id();
            asks.insert(id.clone(), s);
            id
        };
        let mut rows = registry::list(&shelf, Some(&found));
        for r in &mut rows {
            let name = r["name"].as_str().unwrap().to_string();
            if let Ok(ask) = Ask::of(p, &shelf, &name) {
                r["ask"] = json!({ "id": ask.id, "why": ask.why });
                put(Subject::Thing(Box::new(ask), shelf.written(&name)));
            }
        }

        let all = review::all(&f)?;
        let lost = review::lost(p, &all);
        let mut reviews = vec![];
        for (k, r) in &all {
            let r = match r {
                Ok(r) => r,
                Err(e) => {
                    reviews.push(json!({ "review": k, "trouble": e }));
                    continue;
                }
            };
            let mut o = serde_json::to_value(r).unwrap();
            o["review"] = (*k).into();
            for (n, v) in r.notes.iter().zip(o["notes"].as_array_mut().unwrap()) {
                if let Some(l) = lost.iter().find(|l| (l.review, l.n) == (*k, n.n)) {
                    v["lost"] = l.why.clone().into();
                }
                if n.state != State::Closed {
                    let c = Close { dir: p.dir.clone(), review: *k, of: r.of.clone(), note: n.clone() };
                    let lost = lost.iter().find(|l| (l.review, l.n) == (*k, n.n)).map(|l| l.why.clone());
                    v["close"] = put(Subject::Close(Box::new(c), lost)).into();
                }
            }
            reviews.push(o);
        }

        let mut sets = candidates::list(&f)?;
        // 새로 모은 것부터
        sets.sort_by(|a, b| b["at"].as_str().cmp(&a["at"].as_str()));
        sets.truncate(SETS);
        for s in sets.iter_mut().filter(|s| s["trouble"].is_null()) {
            let (name, of) = (s["name"].as_str().unwrap().to_string(), s["of"].as_str().unwrap().to_string());
            for c in s["choices"].as_array_mut().unwrap() {
                match candidates::Pick::of(&p.dir, &name, c["letter"].as_str().unwrap()) {
                    Ok(pick) => {
                        c["why"] = json!(pick.why);
                        c["id"] = put(Subject::Pick(Box::new(pick))).into();
                    }
                    Err(e) => c["why"] = json!([e]),
                }
            }
            let set = Subject::Set { name, of, hash: moru::sha::sha256(s.to_string().as_bytes()) };
            s["id"] = put(set).into();
        }

        let ready = if shelf.begun() { Some(registry::blocked(p, &shelf, &found)?.len()) } else { None };
        let kinds: Vec<Value> = registry::KINDS.iter().map(|k| json!([k.0, k.1])).collect();
        let view = json!({ "begun": shelf.begun(), "rows": rows, "reviews": reviews, "sets": sets, "waiting": ready, "kinds": kinds });
        Ok(Book { project: p.clone(), shelf, view, asks })
    }
}
