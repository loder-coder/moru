//! MCP 서버: AI 도구가 게임을 켜 둔 채 보고 조작한다. 표준 입출력으로 한 줄에 JSON 하나.
//!
//! 규격의 두 시대를 모두 받는다: 요청마다 판을 적는 2026-07-28, 그리고 initialize 로 시작하는 그 전 판.
//! 여기에는 얇은 껍데기만 있다. 하는 일은 session, project, art 가 한다. **승인(accept)은 일부러 없다.**
//! "조건까지 가기", "마지막 몇 장면", "값이 바뀔 때마다"라는 도구의 꼴은 pyxel-mcp(MIT)를 참고했다. 코드는 옮기지 않았다.

use crate::project::{self, Level};
use crate::render::Canvas;
use crate::session::{Session, Setup};
use crate::sim::{self, Trace};
use crate::snap::Img;
use crate::{art, help, ir, picture};
use serde_json::{json, Map, Value};
use std::io::{BufRead, Write};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::PathBuf;

const MODERN: &str = "2026-07-28";
const LEGACY: [&str; 4] = ["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];
/// 한 번에 갈 수 있는 틱과 한 게임의 전체 틱
const STEP: u64 = 36_000;
const TOTAL: u64 = 1_000_000;
/// 함께 켜 둘 수 있는 게임
const GAMES: usize = 4;

const INSTRUCTIONS: &str = "\
moru 2D 게임을 켜 둔 채 보고 조작한다. game_start 로 켜고, game_step 으로 입력을 주며 가고, game_shot 으로 화면을 본다. \
1초는 보통 60틱이다. 긴 구간은 until 조건을 붙여 한 번에 간다. 잘못 갔으면 game_goto 로 되감아 다르게 해 본다. \
소스를 고쳤으면 game_start 의 again 으로 같은 입력을 새 코드에서 다시 돌려 본다. \
.moru 를 쓰기 전에는 guide 로 언어를 읽는다. 명세 승인은 사람만 하며 여기에는 그 도구가 없다.";

/// 사람이 쓰는 자판. 화면의 글은 이 이름으로 적혀 있다 (ir::KEYS 의 순서)
const HUMAN: [&str; 9] = ["←", "→", "↑", "↓", "Z / Space", "X", "Enter", "Shift", "마우스 왼쪽"];

enum Out {
    Text(String),
    Picture(Vec<u8>),
}

type Answer = Result<Vec<Out>, String>;

pub struct Server {
    dir: PathBuf,
    games: Vec<(String, Session)>,
    made: usize,
}

struct Tool {
    name: &'static str,
    about: &'static str,
    /// 읽기만 하는가
    reads: bool,
    /// 이름, 종류, 설명, 꼭 필요한가
    args: &'static [(&'static str, &'static str, &'static str, bool)],
    run: fn(&mut Server, &Args) -> Answer,
}

const GAME: (&str, &str, &str, bool) = ("game", "string", "game_start 가 준 이름. 하나만 켜져 있으면 없어도 된다", false);
const LOOK: (&str, &str, &str, bool) = ("look", "names", "보고 싶은 state, array, pool, map 의 이름들", false);

const TOOLS: &[Tool] = &[
    Tool {
        name: "game_start",
        about: "게임을 켠다. 쓰는 키, 목표, 처음 상태를 알려 준다. 새 게임마다 이름(g1, g2 ..)이 생겨 여러 개를 나란히 비교할 수 있다",
        reads: true,
        args: &[
            ("input", "string", "켜자마자 줄 입력. 꼴은 game_step 과 같다", false),
            ("seed", "integer", "무작위의 씨앗 (기본 1). 같은 씨앗과 입력이면 언제나 똑같다", false),
            ("save", "string", "켤 때 저장되어 있던 값: best=10", false),
            ("set", "string", "켠 뒤 바꿔 넣을 값: mode=Over, score=40, board[3]=1. 가기 어려운 화면을 볼 때만 쓴다", false),
            ("again", "string", "이 게임의 씨앗, 값, 지금까지의 입력을 지금의 소스에서 다시 돌린다. 고친 뒤에 쓴다", false),
            LOOK,
        ],
        run: Server::start,
    },
    Tool {
        name: "game_step",
        about: "입력을 주며 간다. 그사이에 바뀐 값([전, 뒤]), 난 소리, 닿은 목표, 깨진 규칙을 알려 준다",
        reads: true,
        args: &[
            ("input", "string", "`Right*30, Right+A*1, _*10` 처럼 키와 틱 수. _ 는 아무것도 안 누름, 마우스는 Click@120:80*1. 키: Left Right Up Down A B Start Select Click", true),
            ("until", "string", "이 moru 식이 참이 되면 멈춘다: hp < 2 or mode == Mode.Over. 한 틱 간 뒤부터 본다. input 의 틱 수가 상한이다", false),
            LOOK,
            ("log", "names", "바뀔 때마다 틱과 함께 적을 state 의 이름들", false),
            GAME,
        ],
        run: Server::step,
    },
    Tool { name: "game_state", about: "지금의 틱, 상태, 닿은 목표. look 이 없으면 상태 전부", reads: true, args: &[LOOK, GAME], run: Server::state },
    Tool {
        name: "game_shot",
        about: "지금 화면을 그림으로 본다. last 를 주면 지나온 장면 여럿을 한 장에 늘어놓는다 (움직임 확인)",
        reads: true,
        args: &[("last", "integer", "장면 수 1~8 (기본 1)", false), ("every", "integer", "장면 사이의 틱 (기본 8)", false), GAME],
        run: Server::shot,
    },
    Tool { name: "game_goto", about: "지나온 아무 틱으로 간다(되감기). 거기서 game_step 을 하면 그 뒤의 옛 입력은 버려진다", reads: true, args: &[("tick", "integer", "갈 틱", true), LOOK, GAME], run: Server::goto },
    Tool {
        name: "game_save_trace",
        about: "여기까지의 입력을 남긴다. name 이면 proof/play/ 에 기록 파일로 (사람이 `moru run --replay play/이름` 으로 본다), expect 이면 spec 에 넣을 scenario 문장으로",
        reads: false,
        args: &[
            ("name", "string", "기록이나 시나리오의 이름", true),
            ("expect", "string", "지금 참이어야 하는 moru 식. 주면 scenario 를 만들고 실제로 돌려 확인한다", false),
            ("intent", "string", "scenario 가 맡을 intent 이름", false),
            GAME,
        ],
        run: Server::save_trace,
    },
    Tool {
        name: "check",
        about: "검수: 증명, 시나리오, 의도. fast 가 아니면 퍼징과 목표 찾기까지 하고 proof/ 에 남긴다 (수십 초)",
        reads: false,
        args: &[("fast", "boolean", "고치는 동안에는 true", false)],
        run: Server::check,
    },
    Tool { name: "explain", about: "진단 코드의 뜻과 고치는 방향", reads: true, args: &[("code", "string", "V01 같은 코드", true)], run: Server::explain },
    Tool {
        name: "guide",
        about: "안내를 읽는다. language: .moru 언어 전부, work: 게임을 만드는 순서",
        reads: true,
        args: &[("topic", "string", "language 또는 work", true)],
        run: Server::guide,
    },
    Tool { name: "art_check", about: "art/ 의 그림을 검사하고 출처와 라이선스 기록을 확인한다", reads: true, args: &[], run: Server::art_check },
    Tool {
        name: "art_import",
        about: "만들어 온 그림을 진짜 도트로 고쳐 art/ 에 넣고 결과를 보여 준다. 출처와 라이선스는 짐작하지 말고, 모르면 비워 두고 사용자에게 묻는다",
        reads: false,
        args: &[
            ("file", "string", "그림 파일의 위치", true),
            ("name", "string", "art/ 에 넣을 이름", true),
            ("size", "string", "32x32 꼴", false),
            ("colors", "integer", "색의 수 (기본 16)", false),
            ("palette", "string", "이 색만 쓴다: #1a1c2c,#f4f4f4", false),
            ("cell", "number", "원본에서 도트 하나의 크기. 저절로 찾은 것이 틀렸을 때", false),
            ("key", "string", "배경색: auto, none, #ff00ff", false),
            ("source", "string", "어디서 왔는가", false),
            ("license", "string", "라이선스", false),
            ("replace", "boolean", "이미 있는 그림을 바꾼다. 먼저 사용자에게 묻는다", false),
        ],
        run: Server::art_import,
    },
];

/// 도구에 준 인자. 모르는 이름과 틀린 종류는 미리 걸러 낸다
struct Args(Map<String, Value>);

impl Args {
    fn check(t: &Tool, v: &Value) -> Result<Args, String> {
        let m = match v {
            Value::Null => Map::new(),
            Value::Object(m) => m.clone(),
            _ => return Err("arguments 는 객체여야 함".into()),
        };
        for (k, v) in &m {
            let known = || t.args.iter().map(|a| a.0).collect::<Vec<_>>().join(", ");
            let kind = t.args.iter().find(|a| a.0 == k).ok_or_else(|| format!("모르는 인자 `{k}` (있는 것: {})", known()))?.1;
            let good = match kind {
                "string" => v.is_string(),
                "integer" => v.is_i64(),
                "number" => v.is_number(),
                "boolean" => v.is_boolean(),
                _ => v.as_array().is_some_and(|a| a.iter().all(|x| x.is_string())),
            };
            if !good && !v.is_null() {
                return Err(format!("`{k}` 은(는) {} 이어야 함", if kind == "names" { "글자들의 배열" } else { kind }));
            }
        }
        match t.args.iter().find(|a| a.3 && m.get(a.0).is_none_or(|v| v.is_null())) {
            Some(a) => Err(format!("`{}` 이(가) 필요함: {}", a.0, a.2)),
            None => Ok(Args(m)),
        }
    }
    fn text(&self, k: &str) -> Option<&str> {
        self.0.get(k)?.as_str()
    }
    fn num(&self, k: &str, default: i64) -> i64 {
        self.0.get(k).and_then(|v| v.as_i64()).unwrap_or(default)
    }
    fn on(&self, k: &str) -> bool {
        self.0.get(k).and_then(|v| v.as_bool()).unwrap_or(false)
    }
    fn names(&self, k: &str) -> Vec<String> {
        self.0.get(k).and_then(|v| v.as_array()).map_or(vec![], |a| a.iter().filter_map(|x| Some(x.as_str()?.to_string())).collect())
    }
}

fn text(v: &Value) -> Answer {
    Ok(vec![Out::Text(v.to_string())])
}

/// 입력을 읽고, 너무 길면 돌리기 전에 막는다
fn trace(seed: i64, s: &str, have: u32) -> Result<Trace, String> {
    let t = Trace::parse(seed, s)?;
    let n: u64 = t.runs.iter().map(|r| r.1 as u64).sum();
    match n {
        0 => Err("input 이 비었음. 기다리려면 _*60".into()),
        _ if n > STEP => Err(format!("한 번에 {STEP}틱까지 (준 것은 {n}틱). until 을 붙여 나누어 간다")),
        _ if n + have as u64 > TOTAL => Err(format!("한 게임은 {TOTAL}틱까지. game_start 로 새로 켠다")),
        _ => Ok(t),
    }
}

impl Server {
    pub fn new(dir: PathBuf) -> Server {
        Server { dir, games: vec![], made: 0 }
    }

    fn game(&mut self, a: &Args) -> Result<&mut Session, String> {
        let open: Vec<String> = self.games.iter().map(|g| g.0.clone()).collect();
        let i = match a.text("game") {
            None if open.len() == 1 => Some(0),
            None if open.is_empty() => return Err("켜 둔 게임이 없음. game_start 로 켠다".into()),
            None => return Err(format!("game 을 정한다: {}", open.join(", "))),
            Some(g) => open.iter().position(|o| o == g),
        };
        let i = i.ok_or_else(|| format!("그런 게임이 없음 (켜 둔 것: {}). 서버가 다시 켜졌거나 {GAMES}개를 넘어 닫혔을 수 있다", open.join(", ")))?;
        Ok(&mut self.games[i].1)
    }

    fn start(&mut self, a: &Args) -> Answer {
        let (setup, mut t) = match a.text("again") {
            Some(g) => {
                let of = Args(Map::from_iter([("game".to_string(), g.into())]));
                let s = self.game(&of)?;
                (s.setup.clone(), s.trace())
            }
            None => (Setup { seed: a.num("seed", 1), save: a.text("save").unwrap_or("").into(), set: a.text("set").unwrap_or("").into() }, Trace::default()),
        };
        if let Some(i) = a.text("input") {
            let more = trace(setup.seed, i, t.runs.iter().map(|r| r.1).sum())?;
            t.runs.extend(more.runs);
        }
        let mut s = Session::open(&self.dir, setup).map_err(|e| e.as_str().map_or_else(|| e.to_string(), String::from))?;
        let look = a.names("look");
        s.look(&look)?;
        let played = if t.runs.is_empty() { None } else { Some(s.play(&t, None, &[], &[])?) };
        let p = &s.pr.p;
        let (keys, mouse) = sim::used_inputs(p);
        let mut o = json!({
            "title": p.title,
            "screen": [s.c.w, s.c.h],
            "ticks_per_second": s.c.fps,
            "keys": keys.iter().map(|k| (ir::KEYS[*k as usize].to_string(), Value::from(HUMAN[*k as usize]))).collect::<Map<_, _>>(),
            "maps": p.maps.iter().map(|m| (m.name.clone(), json!([m.w, m.h]))).collect::<Map<_, _>>(),
            "mouse": mouse,
            "goals": p.goals.iter().map(|g| (g.name.clone(), Value::from(g.text.clone()))).collect::<Map<_, _>>(),
            "tick": s.tick(),
            "state": s.look(&look)?,
        });
        if let Some(mut r) = played {
            for k in ["stopped", "sounds", "goals_reached", "violation"] {
                if let Some(v) = r.get_mut(k) {
                    o[k] = v.take();
                }
            }
        } else if let Some(v) = s.violation() {
            o["violation"] = v;
        }
        self.made += 1;
        let name = format!("g{}", self.made);
        let mut all = json!({ "game": name });
        all.as_object_mut().unwrap().append(o.as_object_mut().unwrap());
        self.games.push((name, s));
        if self.games.len() > GAMES {
            all["closed"] = self.games.remove(0).0.into();
        }
        text(&all)
    }

    fn step(&mut self, a: &Args) -> Answer {
        let s = self.game(a)?;
        if s.broken.is_some() {
            return Err(format!("규칙이 깨져 멈춘 게임이다: {}. game_goto 로 그 전으로 가거나, 고친 뒤 game_start 의 again 으로 다시 돌린다", s.violation().unwrap()));
        }
        let t = trace(1, a.text("input").unwrap(), s.tick())?;
        let mut o = s.play(&t, a.text("until"), &a.names("look"), &a.names("log"))?;
        if s.stale() {
            o["stale"] = "켠 뒤에 소스가 바뀌었다. 이 게임은 옛 코드로 돌고 있다. game_start 의 again 으로 새 코드에서 다시 돌린다".into();
        }
        text(&o)
    }

    fn state(&mut self, a: &Args) -> Answer {
        let s = self.game(a)?;
        let mut o = json!({ "tick": s.tick(), "farthest_tick": s.last(), "music": s.music(), "goals_reached": s.reached(), "state": s.look(&a.names("look"))? });
        if let Some(v) = s.violation() {
            o["violation"] = v;
        }
        text(&o)
    }

    fn shot(&mut self, a: &Args) -> Answer {
        let s = self.game(a)?;
        let (n, every) = (a.num("last", 1).clamp(1, 8) as u32, a.num("every", 8).clamp(1, 600) as u32);
        let mut ticks: Vec<u32> = (0..n).rev().filter_map(|i| s.tick().checked_sub(i * every)).collect();
        ticks.dedup();
        let img = sheet(&s.frames(&ticks));
        let note = if ticks.len() == 1 { format!("{}틱", ticks[0]) } else { format!("왼쪽 위부터 {ticks:?} 틱") };
        Ok(vec![Out::Picture(picture::write(&img)), Out::Text(note)])
    }

    fn goto(&mut self, a: &Args) -> Answer {
        let s = self.game(a)?;
        s.goto(u32::try_from(a.num("tick", 0)).map_err(|_| "tick 은 0 이상")?)?;
        self.state(a)
    }

    fn save_trace(&mut self, a: &Args) -> Answer {
        let s = self.game(a)?;
        let name = a.text("name").unwrap();
        match a.text("expect") {
            None => {
                let kept = s.keep(name)?;
                text(&json!({ "file": format!("proof/{kept}.trace"), "ticks": s.tick(), "watch": format!("moru run --replay {kept}") }))
            }
            Some(e) => {
                let t = s.scenario(name, a.text("intent").unwrap_or("의도_이름"), e)?;
                Ok(vec![Out::Text(t), Out::Text("돌려서 통과를 확인했다. spec/ 에 넣으면 사람이 다시 승인해야 한다.".into())])
            }
        }
    }

    fn check(&mut self, a: &Args) -> Answer {
        let p = match project::open(&self.dir)? {
            Ok(p) => p,
            Err(ds) => return text(&json!({ "status": "INVALID", "errors": ds })),
        };
        let level = if a.on("fast") { Level::Fast } else { Level::Full };
        let v = project::verify(&p, level);
        if level == Level::Full {
            v.save(&p);
        }
        let mut o = v.json(&p.p);
        // 언제나 같은 글과 너무 긴 목록은 뺀다. 전부는 proof/verdict.json 에 있다
        o.as_object_mut().unwrap().remove("trusted");
        if let Some(e) = o["errors"].as_array_mut().filter(|e| e.len() > 10) {
            let more = e.len() - 10;
            e.truncate(10);
            o["more_errors"] = more.into();
        }
        text(&o)
    }

    fn explain(&mut self, a: &Args) -> Answer {
        let want = a.text("code").unwrap();
        let c = help::CODES.iter().find(|c| c.0.eq_ignore_ascii_case(want)).ok_or(format!("모르는 코드 {want}"))?;
        Ok(vec![Out::Text(format!("{}  {}\n{}", c.0, c.1, c.2))])
    }

    fn guide(&mut self, a: &Args) -> Answer {
        match a.text("topic").unwrap() {
            "language" => Ok(vec![Out::Text(include_str!("../docs/LANGUAGE.md").into())]),
            "work" => Ok(vec![Out::Text(include_str!("../skill/SKILL.md").into())]),
            _ => Err("topic 은 language 또는 work".into()),
        }
    }

    fn art_check(&mut self, _: &Args) -> Answer {
        let all = art::check(&self.dir.join("art"))?;
        text(&all.into_iter().map(|(n, shown, bad)| (n, json!({ "is": shown, "fix": bad }))).collect::<Map<_, _>>().into())
    }

    fn art_import(&mut self, a: &Args) -> Answer {
        let get = |k: &str| a.0.get(k).filter(|v| !v.is_null()).map(|v| v.as_str().map_or_else(|| v.to_string(), String::from));
        let (o, size) = art::options(&get)?;
        let file = self.dir.join(a.text("file").unwrap());
        let from = file.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        let bytes = std::fs::read(&file).map_err(|e| format!("{}: {e}", file.display()))?;
        let name = a.text("name").unwrap();
        let i = art::Import { name, from: &from, source: a.text("source"), license: a.text("license"), size, replace: a.on("replace") };
        let (img, r) = art::import(&self.dir.join("art"), &bytes, &o, &i)?;
        let o = json!({ "sprite": format!("{}.png", name.strip_suffix(".png").unwrap_or(name)), "size": [img.w, img.h], "colors": r.palette.len(), "cell": r.cell, "fit": r.fit, "doubtful": r.fit < 0.85 });
        Ok(vec![Out::Picture(picture::write(&grow(&img, (512 / img.w.max(img.h)).clamp(1, 16)))), Out::Text(o.to_string())])
    }
}

fn grow(i: &Img, by: usize) -> Img {
    let px = (0..i.w * i.h * by * by).map(|n| i.px[n / (i.w * by) / by * i.w + n % (i.w * by) / by]).collect();
    Img { w: i.w * by, h: i.h * by, px }
}

/// 장면들을 넷씩 한 줄로. 도트가 보이도록 정수 배로 키운다
fn sheet(v: &[Canvas]) -> Img {
    const GAP: usize = 4;
    let (w, h) = (v[0].w as usize, v[0].h as usize);
    let cols = v.len().min(4);
    let (tw, th) = (cols * (w + GAP) - GAP, v.len().div_ceil(4) * (h + GAP) - GAP);
    let mut i = Img { w: tw, h: th, px: vec![[128, 128, 128, 255]; tw * th] };
    for (n, c) in v.iter().enumerate() {
        let (x0, y0) = (n % 4 * (w + GAP), n / 4 * (h + GAP));
        for y in 0..h {
            for x in 0..w {
                let p = c.px[y * w + x];
                i.px[(y0 + y) * tw + x0 + x] = [(p >> 16) as u8, (p >> 8) as u8, p as u8, 255];
            }
        }
    }
    let by = (1200 / tw.max(th)).clamp(1, 3);
    grow(&i, by)
}

fn base64(b: &[u8]) -> String {
    const T: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut s = String::with_capacity(b.len().div_ceil(3) * 4);
    for c in b.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        (0..4).for_each(|i| s.push(if i <= c.len() { T[(n >> (18 - 6 * i) & 63) as usize] as char } else { '=' }));
    }
    s
}

fn schema(t: &Tool) -> Value {
    let one = |a: &(&str, &str, &str, bool)| {
        let v = if a.1 == "names" { json!({ "type": "array", "items": { "type": "string" }, "description": a.2 }) } else { json!({ "type": a.1, "description": a.2 }) };
        (a.0.to_string(), v)
    };
    let need: Vec<&str> = t.args.iter().filter(|a| a.3).map(|a| a.0).collect();
    json!({
        "name": t.name,
        "description": t.about,
        "inputSchema": { "type": "object", "properties": t.args.iter().map(one).collect::<Map<_, _>>(), "required": need, "additionalProperties": false },
        "annotations": { "readOnlyHint": t.reads, "openWorldHint": false },
    })
}

impl Server {
    fn call(&mut self, params: &Value) -> Result<Value, (i64, String)> {
        let name = params["name"].as_str().unwrap_or("");
        let t = TOOLS.iter().find(|t| t.name == name).ok_or((-32602, format!("모르는 도구 `{name}`")))?;
        // moru 의 결함이 서버를 죽이면 켜 둔 게임을 모두 잃는다
        let run = AssertUnwindSafe(|| Args::check(t, &params["arguments"]).and_then(|a| (t.run)(self, &a)));
        let r = catch_unwind(run).unwrap_or_else(|_| Err("moru 의 결함으로 도구가 멈췄다. 우회하지 말고 사용자에게 알린다".into()));
        let bad = r.is_err();
        let one = |o: Out| match o {
            Out::Text(s) => json!({ "type": "text", "text": s }),
            Out::Picture(b) => json!({ "type": "image", "data": base64(&b), "mimeType": "image/png" }),
        };
        Ok(json!({ "content": r.unwrap_or_else(|e| vec![Out::Text(e)]).into_iter().map(one).collect::<Vec<_>>(), "isError": bad }))
    }

    /// 한 줄에 답한다. 알림에는 답이 없다
    pub fn answer(&mut self, line: &str) -> Option<Value> {
        let fail = |id: &Value, code: i64, m: &str| json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": m } });
        let Ok(q) = serde_json::from_str::<Value>(line) else { return Some(fail(&Value::Null, -32700, "JSON 이 아님")) };
        let Some(method) = q["method"].as_str() else { return Some(fail(&q["id"], -32600, "요청이 아님")) };
        let id = q.get("id").filter(|i| !i.is_null())?;
        let params = &q["params"];
        let version = params["_meta"]["io.modelcontextprotocol/protocolVersion"].as_str();
        if let Some(v) = version.filter(|v| *v != MODERN) {
            let mut e = fail(id, -32022, "Unsupported protocol version");
            e["error"]["data"] = json!({ "supported": [MODERN], "requested": v });
            return Some(e);
        }
        let me = json!({ "name": "moru", "version": env!("CARGO_PKG_VERSION") });
        let result = match method {
            "server/discover" => Ok(json!({ "supportedVersions": [MODERN], "capabilities": { "tools": {} }, "instructions": INSTRUCTIONS, "ttlMs": 3_600_000, "cacheScope": "private" })),
            "initialize" => {
                let want = params["protocolVersion"].as_str().unwrap_or("");
                let v = LEGACY.iter().find(|v| **v == want).unwrap_or(&LEGACY[0]);
                Ok(json!({ "protocolVersion": v, "capabilities": { "tools": {} }, "serverInfo": me, "instructions": INSTRUCTIONS }))
            }
            "ping" => Ok(json!({})),
            "tools/list" => {
                let mut r = json!({ "tools": TOOLS.iter().map(schema).collect::<Vec<_>>() });
                if version.is_some() {
                    r["ttlMs"] = 3_600_000.into();
                    r["cacheScope"] = "private".into();
                }
                Ok(r)
            }
            "tools/call" => self.call(params),
            _ => Err((-32601, format!("모르는 메서드 {method}"))),
        };
        Some(match result {
            Err((code, m)) => fail(id, code, &m),
            Ok(mut r) => {
                if version.is_some() {
                    r["resultType"] = "complete".into();
                    r["_meta"] = json!({ "io.modelcontextprotocol/serverInfo": me });
                }
                json!({ "jsonrpc": "2.0", "id": id, "result": r })
            }
        })
    }
}

/// 표준 입력이 닫힐 때까지 답한다
pub fn serve(dir: PathBuf) {
    let mut s = Server::new(dir);
    let (mut input, mut out) = (std::io::stdin().lock(), std::io::stdout().lock());
    let mut line = vec![];
    while input.read_until(b'\n', &mut line).is_ok_and(|n| n > 0) {
        let text = String::from_utf8_lossy(&line).trim().to_string();
        line.clear();
        if text.is_empty() {
            continue;
        }
        if let Some(v) = s.answer(&text) {
            if writeln!(out, "{v}").and_then(|_| out.flush()).is_err() {
                break;
            }
        }
    }
}
