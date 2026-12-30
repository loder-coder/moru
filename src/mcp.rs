//! MCP 서버: AI 도구가 게임을 켜 둔 채 보고 조작한다. 표준 입출력으로 한 줄에 JSON 하나.
//!
//! 규격의 두 시대를 모두 받는다: 요청마다 판을 적는 2026-07-28, 그리고 initialize 로 시작하는 그 전 판.
//! 여기에는 얇은 껍데기만 있다. 하는 일은 session, project, art 가 한다. **승인(accept)은 일부러 없다.**
//! "조건까지 가기", "마지막 몇 장면", "값이 바뀔 때마다"라는 도구의 꼴은 pyxel-mcp(MIT)를 참고했다. 코드는 옮기지 않았다.

use crate::fence::Fence;
use crate::plays::Keeper;
use crate::project::{self, Level};
use crate::render::Canvas;
use crate::session::{Session, Setup};
use crate::sim::{self, Trace};
use crate::snap::Img;
use crate::watch::{self, Qa};
use crate::work::scope::Pattern;
use crate::{art, candidates, help, ir, ledger, picture, registry, review};
use serde_json::{json, Map, Value};
use std::collections::HashMap;
use std::io::{BufRead, Write};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::PathBuf;
use std::sync::mpsc::channel;
use std::sync::{Arc, Mutex};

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
값이 왜 바뀌었는지는 game_events, 화면의 이상한 점은 game_inspect 에 묻는다. \
한 판을 마치면 game_metrics 로 눈으로 놓친 것(보이지 않는 원소, 반응 없는 키, 바뀌었는데 그대로인 화면)을 찾는다. \
소스를 고쳤으면 game_start 의 again 으로 같은 입력을 새 코드에서 다시 돌려 본다. \
사람이 남긴 수정 요청과 주석은 notes 로 읽고, 고친 뒤 note_answer 로 답한다. \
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
    /// 자리를 내주고 닫힌 게임. 입력은 작으므로 남겨 두고, `again` 으로 다시 켤 수 있다
    closed: Vec<(String, Setup, Trace)>,
    plays: Keeper,
    made: usize,
    /// 묶음 요청은 2025-03-26 판에만 있다. 그 판으로 인사했는가
    batches: bool,
    limits: Option<Limits>,
}

/// 인자의 종류와 받아들이는 범위. 스키마와 검사가 모두 여기서 나온다
#[derive(Clone, Copy)]
enum Kind {
    /// 글자 수의 상한
    Text(usize),
    Choice(&'static [&'static str]),
    Int(i64, i64),
    Num(f64, f64),
    Flag,
    /// 이름들의 배열
    Names,
}
use Kind::*;

/// JSON 의 수로 틀림없이 나를 수 있는 정수의 끝
const BIG: i64 = (1 << 53) - 1;
/// 이름들의 배열에 넣을 수 있는 수와 이름 하나의 길이
const NAMES: usize = 64;
const NAME: usize = 64;
/// 답 하나의 글자 수. 넘으면 AI의 문맥을 다 써 버린다
const ANSWER: usize = 40_000;
/// 그림의 긴 변(점)과 파일 크기. 이보다 크면 받는 쪽에서 줄이거나 거절한다
const EDGE: usize = 1568;
const PICTURE: usize = 3_500_000;

/// 이름, 종류, 설명, 꼭 필요한가
type Arg = (&'static str, Kind, &'static str, bool);

struct Tool {
    name: &'static str,
    title: &'static str,
    about: &'static str,
    /// 파일을 바꾸지 않는가
    reads: bool,
    args: &'static [Arg],
    run: fn(&mut Server, &Args) -> Answer,
}

const GAME: Arg = ("game", Text(NAME), "game_start 가 준 이름(g1, g2 ..). 하나만 켜져 있으면 없어도 된다", false);
const LOOK: Arg = ("look", Names, "보고 싶은 state, array, pool, map 의 이름들. 상태가 큰 게임에서는 꼭 고른다", false);

const TOOLS: &[Tool] = &[
    Tool {
        name: "game_start",
        title: "게임 켜기",
        about: "게임을 켠다. 가장 먼저 부른다. 그 게임이 쓰는 키(keys), 목표(goals), 맵의 크기, 처음 상태를 알려 준다. 대개 제목 화면에서 시작하므로 keys 의 Start 나 A 를 눌러야 놀이가 시작된다. 부를 때마다 새 게임(g1, g2 ..)이 생기고 넷까지 함께 켜 둔다",
        reads: true,
        args: &[
            ("input", Text(200_000), "켜자마자 줄 입력. 꼴은 game_step 과 같다", false),
            ("seed", Int(-BIG, BIG), "무작위의 씨앗 (기본 1). 같은 씨앗과 입력이면 언제나 똑같다", false),
            ("save", Text(4_000), "켤 때 저장되어 있던 값: best=10", false),
            ("set", Text(4_000), "켠 뒤 바꿔 넣을 값: mode=Over, score=40, board[3]=1. 가기 어려운 화면을 **볼 때만** 쓴다. 이렇게 켠 게임에서 일어난 일은 실제로 일어난다는 증거가 아니고, 기록으로 남길 수도 없다", false),
            ("again", Text(NAME), "이 게임의 씨앗, 값, 지금까지의 입력을 **지금의 소스**에서 다시 돌린다. 고친 뒤에 쓴다. 자리가 모자라 닫힌 게임도 된다", false),
            LOOK,
        ],
        run: Server::start,
    },
    Tool {
        name: "game_step",
        title: "입력을 주며 가기",
        about: "입력을 주며 앞으로 간다. 그사이에 바뀐 값([전, 뒤]), 난 소리, 닿은 목표, 깨진 규칙을 알려 준다. 멈춘 까닭(stopped)은 end(입력을 다 씀), until(조건이 참), violation(규칙이 깨짐) 가운데 하나다",
        reads: true,
        args: &[
            ("input", Text(200_000), "쉼표로 이은 `키*틱수`: `Right*30, Right+A*1, _*10`. _ 는 아무것도 안 누름, 마우스는 Click@120:80*1. 키: Left Right Up Down A B Start Select Click. 틱 수를 빼면 1틱이다. 키를 새로 누른 것으로 치려면 그 앞에 뗀 틱이 있어야 한다: `A*1, _*1, A*1`. 한 번에 36000틱까지", true),
            ("until", Text(2_000), "이 moru 식이 참이 되면 멈춘다: hp < 2 or mode == Mode.Over. 한 틱 간 뒤부터 보므로 input 의 틱 수가 상한이다. 입력(held, pressed)은 쓸 수 없다", false),
            LOOK,
            ("log", Names, "바뀔 때마다 틱과 함께 적을 state 의 이름들 (60번까지)", false),
            GAME,
        ],
        run: Server::step,
    },
    Tool { name: "game_state", title: "상태 보기", about: "지금의 틱, 상태, 음악, 닿은 목표. look 이 없으면 상태 전부. 게임은 가지 않는다", reads: true, args: &[LOOK, GAME], run: Server::state },
    Tool {
        name: "game_shot",
        title: "화면 보기",
        about: "지금 화면을 그림으로 본다. last 를 주면 지나온 장면 여럿을 왼쪽 위부터 시간 순으로 늘어놓는다 (움직임 확인). 도트가 보이도록 정수 배로 키운 그림이므로 화면의 좌표는 답에 적힌 배율로 나눈다",
        reads: true,
        args: &[("last", Int(1, 8), "장면 수 (기본 1)", false), ("every", Int(1, 600), "장면 사이의 틱 (기본 8)", false), GAME],
        run: Server::shot,
    },
    Tool {
        name: "game_goto",
        title: "되감기",
        about: "지나온 아무 틱으로 간다(되감기). 다시 앞으로 갈 수도 있다. 거기서 game_step 을 하면 그 뒤의 옛 입력은 버려진다. 버리기 아까운 플레이는 먼저 game_save_trace 로 남긴다",
        reads: true,
        args: &[("tick", Int(0, TOTAL as i64), "갈 틱. 지금까지 간 틱(farthest_tick) 이하", true), LOOK, GAME],
        run: Server::goto,
    },
    Tool {
        name: "game_events",
        title: "일어난 일",
        about: "지나온 구간에서 일어난 일을 틱 순으로 알려 준다: 생김(spawn), 사라짐(kill), 값의 오르내림(up, down, change), 소리, 누른 키, 닿은 목표. 일마다 어느 줄(at)이 했고 어떤 조건(because) 때문이며 그때 어느 원소를 보고 있었는지(near)가 붙는다. 왜 체력이 줄었는지, 왜 목표에 닿지 않는지 알아볼 때 쓴다. 엔진이 입력을 다시 돌려 얻은 사실이다",
        reads: true,
        args: &[
            ("from", Int(0, TOTAL as i64), "이 틱 다음부터 (빼면 마지막 600틱)", false),
            ("to", Int(0, TOTAL as i64), "이 틱까지 (빼면 지금)", false),
            ("only", Names, "이 이름들만: hp, foes, foes.x, foes[2], \"sound hit\", \"key A\". 너무 자주 바뀌어 빠진 값도 이름을 대면 보인다", false),
            ("limit", Int(1, 200), "몇 개까지 (기본 40)", false),
            GAME,
        ],
        run: Server::events,
    },
    Tool {
        name: "game_metrics",
        title: "플레이의 지표",
        about: "지나온 구간을 수로 요약한다. engine 은 어느 게임에나 있는 사실: 목표와 거기까지의 가까움, 값의 최저와 최고, enum 마다 머문 틱, 생기고 사라진 수, 키를 누른 뒤 상태와 화면이 바뀌기까지의 틱(1이면 바로. 늦거나 반응이 없었으면 함께 눌린 키도), 아무 일도 없던 가장 긴 때, 살아 있는데 화면에 보이지 않은 원소, 바뀌었는데 화면이 그대로인 순간, 효과음이 몇이나 겹치고 잘렸는지. named 는 qa.json 이 이름 붙인 것의 수. look_here 는 그 가운데 먼저 살펴볼 곳이다. 결함이라는 뜻은 아니므로 game_events 와 game_shot 으로 확인한다",
        reads: true,
        args: &[
            ("from", Int(0, TOTAL as i64), "이 틱 다음부터 (빼면 처음부터)", false),
            ("to", Int(0, TOTAL as i64), "이 틱까지 (빼면 지금)", false),
            ("names", Names, "이번에만 셀 것을 `이름: 꼴` 로: \"맞음: hp down\", \"끝남: mode -> Over\", \"잡음: foes kill\", \"먹음: score up\"", false),
            GAME,
        ],
        run: Server::metrics,
    },
    Tool {
        name: "game_inspect",
        title: "들여다보기",
        about: "지금 순간을 들여다본다. what 이면 그것의 값, 화면의 어디에 그려져 있는지(가려졌거나 화면 밖이면 그렇다고), 최근에 겪은 일. x, y 이면 그 점의 색과 그 점을 칠한 것들을 위에서부터, 섞인 점이면 무엇 위에 얼마나 섞였는지도 (blend.strength 는 적힌 세기, mixed.strength_here 는 그림의 투명도까지 곱해 그 점에 쓰인 세기, 둘 다 %. game_shot 에서 이상한 것을 보았을 때). 둘 다 없으면 화면을 이루는 것들의 목록",
        reads: true,
        args: &[
            ("what", Text(200), "foes[2], foes, hp, board, 맵과 타일 층(칸의 크기, 막힌 칸, 도는 칸의 지금 장(0부터)과 머무는 틱), 효과음과 음악의 이름(선언과 파형을 잰 것. 들은 것이 아니다), mixer(음량)", false),
            ("x", Int(0, 1919), "화면의 점 (그림의 좌표를 배율로 나눈 것)", false),
            ("y", Int(0, 1079), "화면의 점", false),
            ("w", Int(1, 1920), "h 와 함께 주면 점이 아니라 상자: 그 안을 칠한 그리기 모두와 소스의 줄, 원소의 이름", false),
            ("h", Int(1, 1080), "상자의 높이", false),
            GAME,
        ],
        run: Server::inspect,
    },
    Tool {
        name: "game_compare",
        title: "두 플레이 견주기",
        about: "두 플레이가 몇 틱부터 무엇이 달라지는지. 고친 뒤 game_start 의 again 으로 같은 입력을 돌려 놓고 옛 게임과 견주면, 고친 것이 무엇을 바꾸었는지 알 수 있다",
        reads: true,
        args: &[("a", Text(NAME), "g1 같은 켜 둔 게임, 또는 play/이름 같은 남긴 기록 (지금의 소스로 돌린다)", true), ("b", Text(NAME), "견줄 다른 것", true)],
        run: Server::compare,
    },
    Tool {
        name: "game_save_trace",
        title: "플레이 남기기",
        about: "여기까지의 입력을 남긴다. name 이면 proof/play/ 에 기록 파일로 (사람이 `moru run --replay play/이름` 으로 본다), expect 이면 spec 에 넣을 scenario 문장으로. 남기지 않은 플레이는 proof/play/auto/ 에 저절로 남지만(되감고 다시 하며 버린 갈래, save 나 set 으로 켠 게임은 빼고), 이름과 판단이 붙지 않으므로 뜻있는 것은 직접 남긴다. 답의 look_here 는 엔진이 이 플레이를 다시 돌려 찾은 살펴볼 곳이다",
        reads: false,
        args: &[
            ("name", Text(NAME), "기록이나 시나리오의 이름. 글자, 수, _, - 만", true),
            ("expect", Text(2_000), "지금 참이어야 하는 moru 식. 주면 scenario 를 만들고 실제로 돌려 확인한다", false),
            ("intent", Text(NAME), "scenario 가 맡을 intent 이름", false),
            ("note", Text(4_000), "이 플레이에서 네가 보고 판단한 것 (이상한 화면, 어색한 움직임, 결함으로 의심되는 것). 엔진이 잰 사실과 따로 proof/play/이름.report.json 에 남고, 검수에는 쓰이지 않는다", false),
            ("replace", Flag, "같은 이름의 기록이 있을 때 바꾼다", false),
            GAME,
        ],
        run: Server::save_trace,
    },
    Tool {
        name: "check",
        title: "검수",
        about: "검수: 증명, 시나리오, 의도. fast 가 아니면 퍼징과 목표 찾기까지 하고 proof/ 에 남긴다 (목표마다 30초까지 걸린다)",
        reads: false,
        args: &[("fast", Flag, "고치는 동안에는 true: 증명과 시나리오만", false)],
        run: Server::check,
    },
    Tool { name: "explain", title: "오류 설명", about: "진단 코드의 뜻과 고치는 방향", reads: true, args: &[("code", Text(8), "V01 같은 코드", true)], run: Server::explain },
    Tool {
        name: "guide",
        title: "안내",
        about: "안내를 읽는다. language: .moru 언어 전부, work: 게임을 만드는 순서",
        reads: true,
        args: &[("topic", Choice(&["language", "work"]), "읽을 것", true)],
        run: Server::guide,
    },
    Tool { name: "art_check", title: "그림 검사", about: "art/ 의 그림을 검사하고 출처와 라이선스 기록을 확인한다", reads: true, args: &[], run: Server::art_check },
    Tool {
        name: "art_import",
        title: "그림 넣기",
        about: "프로젝트 안에 있는 그림을 진짜 도트로 고쳐 art/ 에 넣고 결과를 보여 준다. 출처와 라이선스는 짐작하지 말고, 모르면 비워 두고 사용자에게 묻는다",
        reads: false,
        args: &[
            ("file", Text(1_024), "PNG 파일의 위치. 프로젝트 폴더에서 시작하는 경로: raw/hero.png. 프로젝트 밖의 파일은 읽지 않는다", true),
            ("name", Text(NAME), "art/ 에 넣을 이름 (폴더 없이)", true),
            ("size", Text(16), "32x32 꼴 (1024 이하)", false),
            ("colors", Int(1, 64), "색의 수 (기본 16)", false),
            ("palette", Text(1_000), "이 색만 쓴다: #1a1c2c,#f4f4f4", false),
            ("cell", Num(1.0, 512.0), "원본에서 도트 하나의 크기. 저절로 찾은 것이 틀렸을 때", false),
            ("key", Text(16), "배경색: auto, none, #ff00ff", false),
            ("source", Text(500), "어디서 왔는가", false),
            ("license", Text(200), "라이선스", false),
            ("replace", Flag, "이미 있는 그림을 바꾼다. 먼저 사용자에게 묻는다", false),
            ("candidate", Text(NAME), "art/ 에 넣지 않고 이 이름의 후보로 둔다. 같은 크기로 2~4개를 두면 사람이 Studio 에서 게임에 넣은 모습까지 견주어 고른다", false),
            ("say", Text(4_000), "후보일 때: 다른 것과 무엇이 다른가", false),
        ],
        run: Server::art_import,
    },
    Tool {
        name: "candidate_add",
        title: "소스 후보 두기",
        about: "규칙이나 맵, 소리를 다르게 한 소스 파일을 후보로 둔다. src/ 는 바뀌지 않고, 사람이 같은 입력으로 돌린 결과를 견주어 고른다. 그림의 후보는 art_import 의 candidate 로 둔다",
        reads: false,
        args: &[
            ("name", Text(NAME), "후보 묶음의 이름: jump-height", true),
            ("of", Text(200), "바꿀 파일: src/level.moru", true),
            ("text", Text(1_000_000), "그 파일을 바꿀 글 전부", true),
            ("say", Text(4_000), "다른 것과 무엇이 다른가", false),
        ],
        run: Server::candidate_add,
    },
    Tool {
        name: "notes",
        title: "사람의 말",
        about: "사람이 남긴 거절의 까닭, 수정 요청, 화면의 한 곳에 단 주석 가운데 아직 닫지 않은 것. 게임 화면에 단 것에는 그 순간(moment)이 있어 game_start 에 seed 와 save 와 input 을 그대로 주면 똑같이 열리고, drawn_by 는 상자 안을 그린 소스의 줄이다. keep 은 바꾸지 말라는 곳이다. 일을 시작하기 전에 먼저 읽는다",
        reads: true,
        args: &[("all", Flag, "사람이 닫은 것까지", false)],
        run: Server::notes,
    },
    Tool {
        name: "note_answer",
        title: "주석에 답하기",
        about: "주석 하나를 고친 뒤 무엇을 어떻게 고쳤는지 답한다. 답한 것(answered)이 되고, 닫는 것은 사람이 보고 한다",
        reads: false,
        args: &[("review", Int(1, 1_000_000), "답의 번호", true), ("note", Int(1, 1_000), "그 안의 주석 번호", true), ("say", Text(4_000), "무엇을 어떻게 고쳤는가. 고치지 못했으면 그 까닭", true)],
        run: Server::note_answer,
    },
];

impl Kind {
    /// 맞지 않으면 무엇이어야 하는지
    fn check(self, v: &Value) -> Result<(), String> {
        let long = |s: &str, most: usize| if s.chars().count() > most { Err(format!("{most}자 이하여야 함 (준 것은 {}자)", s.chars().count())) } else { Ok(()) };
        match self {
            Text(most) => long(v.as_str().ok_or("글자(string)여야 함")?, most),
            Choice(of) => v.as_str().filter(|s| of.contains(s)).map(|_| ()).ok_or(format!("{} 가운데 하나여야 함", of.join(", "))),
            Int(lo, hi) => {
                let n = whole(v).ok_or("정수여야 함")?;
                if (lo..=hi).contains(&n) {
                    Ok(())
                } else {
                    Err(format!("{lo} 부터 {hi} 까지여야 함 (준 것은 {n})"))
                }
            }
            Num(lo, hi) => {
                let n = v.as_f64().ok_or("수여야 함")?;
                if (lo..=hi).contains(&n) {
                    Ok(())
                } else {
                    Err(format!("{lo} 부터 {hi} 까지여야 함 (준 것은 {n})"))
                }
            }
            Flag => v.as_bool().map(|_| ()).ok_or("true 나 false 여야 함".into()),
            Names => {
                let a = v.as_array().filter(|a| a.iter().all(|x| x.is_string())).ok_or("글자들의 배열이어야 함: [\"hp\", \"score\"]")?;
                if a.len() > NAMES {
                    return Err(format!("{NAMES}개 이하여야 함"));
                }
                a.iter().try_for_each(|x| long(x.as_str().unwrap(), NAME))
            }
        }
    }
    fn schema(self) -> Value {
        match self {
            Text(most) => json!({ "type": "string", "maxLength": most }),
            Choice(of) => json!({ "type": "string", "enum": of }),
            Int(lo, hi) => json!({ "type": "integer", "minimum": lo, "maximum": hi }),
            Num(lo, hi) => json!({ "type": "number", "minimum": lo, "maximum": hi }),
            Flag => json!({ "type": "boolean" }),
            Names => json!({ "type": "array", "items": { "type": "string", "maxLength": NAME }, "maxItems": NAMES }),
        }
    }
}

/// 정수. JSON 에서는 3.0 도 정수다
fn whole(v: &Value) -> Option<i64> {
    v.as_i64().or_else(|| v.as_f64().filter(|f| f.fract() == 0.0 && f.abs() <= BIG as f64).map(|f| f as i64))
}

/// 도구에 준 인자. 모르는 이름, 틀린 종류, 범위 밖의 값은 미리 걸러 낸다
struct Args(Map<String, Value>);

impl Args {
    fn check(t: &Tool, mut m: Map<String, Value>) -> Result<Args, String> {
        m.retain(|_, v| !v.is_null());
        for (k, v) in &m {
            let known = || t.args.iter().map(|a| a.0).collect::<Vec<_>>().join(", ");
            let kind = t.args.iter().find(|a| a.0 == k).ok_or_else(|| format!("모르는 인자 `{k}` (있는 것: {})", known()))?.1;
            kind.check(v).map_err(|e| format!("`{k}`: {e}"))?;
        }
        match t.args.iter().find(|a| a.3 && !m.contains_key(a.0)) {
            Some(a) => Err(format!("`{}` 이(가) 필요함: {}", a.0, a.2)),
            None => Ok(Args(m)),
        }
    }
    fn text(&self, k: &str) -> Option<&str> {
        self.0.get(k)?.as_str()
    }
    fn num(&self, k: &str, default: i64) -> i64 {
        self.0.get(k).and_then(whole).unwrap_or(default)
    }
    fn tick(&self, k: &str) -> Option<u32> {
        self.0.get(k).and_then(whole).map(|n| n as u32)
    }
    fn on(&self, k: &str) -> bool {
        self.0.get(k).and_then(|v| v.as_bool()).unwrap_or(false)
    }
    fn names(&self, k: &str) -> Vec<String> {
        self.0.get(k).and_then(|v| v.as_array()).map_or(vec![], |a| a.iter().filter_map(|x| Some(x.as_str()?.to_string())).collect())
    }
}

fn text(v: &Value) -> Answer {
    let s = v.to_string();
    match s.chars().count() {
        n if n > ANSWER => Err(format!("답이 너무 김 ({n}자, 상한 {ANSWER}자). look 으로 볼 것을 고르거나 나누어 간다")),
        _ => Ok(vec![Out::Text(s)]),
    }
}

/// 상태가 너무 크면 이름과 크기만 알려 준다. 켜거나 되감은 일까지 헛되이 하지 않는다
fn fit(state: Value) -> Value {
    if state.to_string().chars().count() <= ANSWER / 2 {
        return state;
    }
    let size = |v: &Value| v.as_array().map_or_else(|| if v.is_object() { "큼".into() } else { v.clone() }, |a| a.len().into());
    json!({ "too_big": "상태가 커서 이름과 원소의 수만 보임. look 으로 볼 것을 고른다", "sizes": state.as_object().unwrap().iter().map(|(k, v)| (k.clone(), size(v))).collect::<Map<_, _>>() })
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

/// 도구의 이름들
pub fn names() -> impl Iterator<Item = &'static str> {
    TOOLS.iter().map(|t| t.name)
}

/// 작업을 맡은 AI 에게 줄 때의 울타리. 이 도구들만 보이고 불리며, 이 자리에만 쓴다
#[derive(Clone, Debug, Default)]
pub struct Limits {
    pub only: Vec<String>,
    pub writes: Vec<Pattern>,
}

impl Limits {
    /// 이 폴더를 이 울타리로 열라는 인자. `worker` 가 도로 읽는다
    pub fn args(&self, dir: String) -> Vec<String> {
        let mut a = vec!["mcp".to_string(), dir, "--only".into(), self.only.join(",")];
        a.extend(self.writes.iter().flat_map(|w| ["--writes".to_string(), w.text().into()]));
        a
    }
}

/// `args` 로 만든 인자 (첫 `mcp` 는 빼고). 명령줄을 따로 읽지 않는 Studio 가 일하는 AI 의 서버로 켜질 때 쓴다. 울타리가 없으면 켜지 않는다
pub fn worker(args: &[String]) -> Result<(PathBuf, Limits), String> {
    let [dir, more @ ..] = args else { return Err("폴더가 없음".into()) };
    let mut l = Limits::default();
    for p in more.chunks(2) {
        match p {
            [k, v] if k == "--only" => l.only = v.split(',').map(String::from).collect(),
            [k, v] if k == "--writes" => l.writes.push(Pattern::new(v)?),
            _ => return Err(format!("모르는 인자: {}", p[0])),
        }
    }
    if l.only.is_empty() {
        return Err("--only 가 없음".into());
    }
    Ok((dir.into(), l))
}

impl Server {
    pub fn new(dir: PathBuf) -> Server {
        Server { plays: Keeper::new(dir.clone()), dir, games: vec![], closed: vec![], made: 0, batches: false, limits: None }
    }

    fn open_to(&self, tool: &str) -> bool {
        self.limits.as_ref().is_none_or(|l| l.only.iter().any(|t| t == tool))
    }

    /// 도구가 이 파일을 써도 되는가
    fn may_write(&self, path: &str) -> Result<(), String> {
        match &self.limits {
            Some(l) if !l.writes.iter().any(|w| w.holds(path)) => Err(format!("{path}: 이 작업의 쓰기 범위 밖")),
            _ => Ok(()),
        }
    }

    fn game(&mut self, a: &Args) -> Result<&mut Session, String> {
        let i = self.which(a)?;
        Ok(&mut self.games[i].1)
    }

    /// 게임이 간 뒤에 그 입력을 적어 둔다. 되감을 때는 부르지 않으므로 멀리 간 것이 남는다. 입력만으로 다시 돌릴 수 없는 것은 남겨도 거짓 기록이 된다
    fn heard(&self, i: usize) {
        let (name, s) = &self.games[i];
        if s.setup.plain() {
            self.plays.heard(name, s.trace());
        }
    }

    fn which(&self, a: &Args) -> Result<usize, String> {
        let open: Vec<String> = self.games.iter().map(|g| g.0.clone()).collect();
        let i = match a.text("game") {
            None if open.len() == 1 => Some(0),
            None if open.is_empty() => return Err("켜 둔 게임이 없음. game_start 로 켠다".into()),
            None => return Err(format!("game 을 정한다: {}", open.join(", "))),
            Some(g) => open.iter().position(|o| o == g),
        };
        i.ok_or_else(|| format!("그런 게임이 없음 (켜 둔 것: {}). 서버가 다시 켜졌거나 {GAMES}개를 넘어 닫혔을 수 있다", open.join(", ")))
    }

    fn start(&mut self, a: &Args) -> Answer {
        let (setup, mut t) = match a.text("again") {
            Some(g) => match self.closed.iter().find(|c| c.0 == g) {
                Some(c) => (c.1.clone(), c.2.clone()),
                None => {
                    let of = Args(Map::from_iter([("game".to_string(), g.into())]));
                    let s = self.game(&of)?;
                    (s.setup.clone(), s.trace())
                }
            },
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
            "maps": p.maps.iter().filter(|m| !crate::ir::made(&m.name)).map(|m| (m.name.clone(), json!([m.w, m.h]))).collect::<Map<_, _>>(),
            "mouse": mouse,
            "goals": p.goals.iter().map(|g| (g.name.clone(), Value::from(g.text.clone()))).collect::<Map<_, _>>(),
            "tick": s.tick(),
            "state": fit(s.look(&look)?),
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
        self.heard(self.games.len() - 1);
        if self.games.len() > GAMES {
            let (name, s) = self.games.remove(0);
            all["closed"] = name.clone().into();
            all["closed_note"] = format!("{GAMES}개까지만 켜 둔다. 입력은 남아 있어 again: \"{name}\" 으로 다시 켤 수 있다").into();
            self.closed.push((name, s.setup.clone(), s.trace()));
        }
        text(&all)
    }

    fn step(&mut self, a: &Args) -> Answer {
        let i = self.which(a)?;
        let s = &mut self.games[i].1;
        if s.broken.is_some() {
            return Err(format!("규칙이 깨져 멈춘 게임이다: {}. game_goto 로 그 전으로 가거나, 고친 뒤 game_start 의 again 으로 다시 돌린다", s.violation().unwrap()));
        }
        let t = trace(1, a.text("input").unwrap(), s.tick())?;
        let r = s.play(&t, a.text("until"), &a.names("look"), &a.names("log"));
        self.heard(i);
        let mut o = r?;
        if self.games[i].1.stale() {
            o["stale"] = "켠 뒤에 소스가 바뀌었다. 이 게임은 옛 코드로 돌고 있다. game_start 의 again 으로 새 코드에서 다시 돌린다".into();
        }
        text(&o)
    }

    fn state(&mut self, a: &Args) -> Answer {
        let s = self.game(a)?;
        let mut o = json!({ "tick": s.tick(), "farthest_tick": s.last(), "music": s.music(), "goals_reached": s.reached(), "state": fit(s.look(&a.names("look"))?) });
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
        let (img, zoom) = sheet(&s.frames(&ticks));
        let png = picture::write(&img);
        if png.len() > PICTURE {
            return Err(format!("그림이 너무 큼 ({}KB). last 를 줄인다", png.len() / 1024));
        }
        let which = if ticks.len() == 1 { format!("{}틱", ticks[0]) } else { format!("왼쪽 위부터 {ticks:?} 틱") };
        Ok(vec![Out::Picture(png), Out::Text(format!("{which}. 화면 {}x{}, {zoom}", s.c.w, s.c.h))])
    }

    fn goto(&mut self, a: &Args) -> Answer {
        let s = self.game(a)?;
        s.goto(a.num("tick", 0) as u32)?;
        self.state(a)
    }

    fn save_trace(&mut self, a: &Args) -> Answer {
        let plays = self.plays.clone();
        let name = a.text("name").unwrap();
        if a.text("expect").is_none() {
            self.may_write(&format!("proof/play/{name}.trace"))?;
            a.text("note").map_or(Ok(()), |_| self.may_write(&format!("proof/play/{name}.report.json")))?;
        }
        let s = self.game(a)?;
        match a.text("expect") {
            None => {
                let kept = s.keep(name, a.on("replace"))?;
                plays.named(name, s.trace());
                let mut o = json!({ "file": format!("proof/{kept}.trace"), "ticks": s.tick(), "watch": format!("moru run --replay {kept}") });
                let engine = Qa::read(&s.pr.dir).and_then(|qa| watch::metrics(s, None, None, &qa)).unwrap_or_else(|e| json!({ "not_measured": e }));
                // 잰 것을 파일에만 적어 두면 AI는 모르고 지나간다
                if engine["look_here"].as_array().is_some_and(|x| !x.is_empty()) {
                    o["look_here"] = engine["look_here"].clone();
                    o["look_here_note"] = "엔진이 이 플레이에서 찾은 살펴볼 곳. 결함인지는 game_events, game_inspect, game_shot 으로 확인한다".into();
                }
                if let Some(note) = a.text("note") {
                    // 엔진이 잰 것과 AI가 말한 것을 섞지 않는다
                    let r = json!({
                        "measured": { "by": "moru 가 입력을 다시 돌려 잰 사실", "ticks": s.tick(), "seed": s.setup.seed, "metrics": engine },
                        "judged": { "by": "AI 의 판단. 확인된 사실이 아니며 검수에 쓰이지 않는다", "note": note },
                    });
                    let to = format!("proof/{kept}.report.json");
                    Fence::new(&s.pr.dir)?.write(&to, (serde_json::to_string_pretty(&r).unwrap() + "\n").as_bytes())?;
                    o["report"] = to.into();
                }
                text(&o)
            }
            Some(e) => {
                let t = s.scenario(name, a.text("intent").unwrap_or("의도_이름"), e)?;
                if t.chars().count() > ANSWER {
                    return Err("입력이 너무 잘게 나뉘어 scenario 로 적기에는 김. expect 없이 기록 파일로 남긴다".into());
                }
                Ok(vec![Out::Text(t), Out::Text("돌려서 통과를 확인했다. spec/ 에 넣으면 사람이 다시 승인해야 한다.".into())])
            }
        }
    }

    fn events(&mut self, a: &Args) -> Answer {
        let s = self.game(a)?;
        // 답이 너무 길면 줄여서 다시 묻게 하는 대신 줄여서 답한다
        let mut limit = a.num("limit", 40) as usize;
        loop {
            let v = watch::events(s, a.tick("from"), a.tick("to"), &a.names("only"), limit)?;
            if limit == 1 || v.to_string().chars().count() <= ANSWER {
                return text(&v);
            }
            limit /= 2;
        }
    }

    fn metrics(&mut self, a: &Args) -> Answer {
        let s = self.game(a)?;
        let mut qa = Qa::read(&s.pr.dir)?;
        qa.add(&a.names("names"))?;
        text(&watch::metrics(s, a.tick("from"), a.tick("to"), &qa)?)
    }

    fn inspect(&mut self, a: &Args) -> Answer {
        let at = match (a.tick("x"), a.tick("y")) {
            (Some(x), Some(y)) => Some((x as i64, y as i64)),
            (None, None) => None,
            _ => return Err("x 와 y 는 함께 준다".into()),
        };
        match (at, a.tick("w"), a.tick("h")) {
            (Some((x, y)), Some(w), Some(h)) => {
                let s = self.game(a)?;
                return text(&json!({ "tick": s.tick(), "box": [x, y, w, h], "painted_by_top_first": watch::region(s, [x, y, w as i64, h as i64])? }));
            }
            (_, None, None) => {}
            _ => return Err("w 와 h 는 x, y 와 함께 준다".into()),
        }
        text(&watch::inspect(self.game(a)?, a.text("what"), at)?)
    }

    fn notes(&mut self, a: &Args) -> Answer {
        let f = Fence::new(&self.dir)?;
        let mut out = vec![];
        let lost = match project::open(&self.dir)? {
            Ok(p) => review::lost(&p, &review::all(&f)?),
            Err(_) => vec![],
        };
        for (k, r) in review::all(&f)? {
            let mut r = match r {
                Ok(r) => r,
                Err(e) => {
                    out.push(json!({ "review": k, "trouble": e }));
                    continue;
                }
            };
            r.notes.retain(|n| a.on("all") || n.state != review::State::Closed);
            if r.notes.is_empty() {
                continue;
            }
            let mut o = serde_json::to_value(&r).unwrap();
            o["review"] = k.into();
            for n in o["notes"].as_array_mut().unwrap() {
                if let Some(l) = lost.iter().find(|l| l.review == k && n["n"] == l.n) {
                    n["keep_broken"] = l.why.clone().into();
                }
            }
            out.push(o);
        }
        text(&json!({ "open": out }))
    }

    fn note_answer(&mut self, a: &Args) -> Answer {
        let (k, n) = (a.num("review", 0) as u32, a.num("note", 0) as u32);
        review::reply(&Fence::new(&self.dir)?, k, n, a.text("say").unwrap())?;
        text(&json!({ "answered": [k, n], "note": "사람이 보고 닫는다" }))
    }

    fn candidate_add(&mut self, a: &Args) -> Answer {
        let of = a.text("of").unwrap();
        if !of.starts_with("src/") {
            return Err("소스만. 그림의 후보는 art_import 의 candidate 로 둔다".into());
        }
        let new = candidates::New { of, bytes: a.text("text").unwrap().as_bytes(), say: a.text("say").unwrap_or(""), by: Some(json!({ "agent": "mcp" })), origin: None };
        let name = a.text("name").unwrap();
        let letter = candidates::add(&self.dir, name, new)?;
        text(&json!({ "candidate": format!("{name}/{letter}"), "note": "사람이 고르기 전에는 게임에 들어가지 않는다" }))
    }

    fn compare(&mut self, a: &Args) -> Answer {
        let open = |n: &str| match self.games.iter().find(|g| g.0 == n) {
            Some(_) => Ok(None),
            None if n.starts_with("play/") => {
                let mut s = Session::open(&self.dir, Setup::default()).map_err(|e| e.to_string())?;
                let t = s.pr.trace(n).ok_or(format!("proof/{n}.trace 가 없거나 읽을 수 없음"))?;
                if t.seed != 1 {
                    s = Session::open(&self.dir, Setup { seed: t.seed, ..Setup::default() }).map_err(|e| e.to_string())?;
                }
                if t.len() as u64 > TOTAL {
                    return Err(format!("{n}: {TOTAL}틱보다 긴 기록"));
                }
                s.step(&t.inputs().collect::<Vec<_>>(), None, &mut |_, _| {});
                Ok(Some(s))
            }
            None => Err(format!("`{n}`: 켜 둔 게임도 남긴 기록도 아님 (켜 둔 것: {})", self.games.iter().map(|g| g.0.as_str()).collect::<Vec<_>>().join(", "))),
        };
        let names = [a.text("a").unwrap(), a.text("b").unwrap()];
        let made = [open(names[0])?, open(names[1])?];
        let get = |i: usize| made[i].as_ref().unwrap_or_else(|| &self.games.iter().find(|g| g.0 == names[i]).unwrap().1);
        text(&watch::compare(get(0), get(1))?)
    }

    fn check(&mut self, a: &Args) -> Answer {
        let p = match project::open(&self.dir)? {
            Ok(p) => p,
            Err(ds) => return text(&json!({ "status": "INVALID", "errors": ds })),
        };
        let level = if a.on("fast") { Level::Fast } else { Level::Full };
        let v = project::verify(&p, level);
        let mut o = v.json(&p.p);
        if let Some(e) = (level == Level::Full).then(|| v.save(&p).err()).flatten() {
            o["not_saved"] = e.into();
        }
        // 대장을 쓰는 프로젝트면 결과물도 검수해 적는다. 승인은 적지 않는다
        if level == Level::Full && ledger::read(&Fence::new(&self.dir)?)?.is_some_and(|l| registry::begun(&l)) {
            let (shelf, found) = registry::record(&p, Some(v.ok()), None)?;
            o["artifacts_not_ready"] = registry::blocked(&p, &shelf, &found)?.into();
        }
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
            _ => Ok(vec![Out::Text(include_str!("../skill/SKILL.md").into())]),
        }
    }

    fn art_check(&mut self, _: &Args) -> Answer {
        let all = art::check(&Fence::new(&self.dir)?)?;
        text(&all.into_iter().map(|(n, shown, bad)| (n, json!({ "is": shown, "fix": bad }))).collect::<Map<_, _>>().into())
    }

    fn art_import(&mut self, a: &Args) -> Answer {
        let get = |k: &str| a.0.get(k).filter(|v| !v.is_null()).map(|v| v.as_str().map_or_else(|| v.to_string(), String::from));
        let (o, size) = art::options(&get)?;
        let f = Fence::new(&self.dir)?;
        let file = a.text("file").unwrap();
        let bytes =
            f.read(file, picture::MOST).map_err(|e| format!("{e}\n프로젝트 밖의 그림은 사용자가 프로젝트 안으로 옮기거나, 터미널에서 직접 `moru art 파일` 을 실행해야 한다. 대신 우회하지 않는다"))?;
        let from = file.rsplit(['/', '\\']).next().unwrap().to_string();
        let name = a.text("name").unwrap();
        let i = art::Import { name, from: &from, source: a.text("source"), license: a.text("license"), size, replace: a.on("replace") };
        if let Some(set) = a.text("candidate") {
            if !self.open_to("candidate_add") {
                return Err("이 작업에서는 후보를 둘 수 없음".into());
            }
            let (img, r, origin) = art::clean(&bytes, &o, &i)?;
            let of = format!("art/{}.png", name.strip_suffix(".png").unwrap_or(name));
            let new = candidates::New { of: &of, bytes: &picture::write(&img), say: a.text("say").unwrap_or(""), by: Some(json!({ "agent": "mcp" })), origin: Some(origin) };
            let letter = candidates::add(&self.dir, set, new)?;
            let o = json!({ "candidate": format!("{set}/{letter}"), "of": of, "size": [img.w, img.h], "colors": r.palette.len(), "fit": r.fit, "doubtful": r.fit < 0.85, "note": "사람이 고르기 전에는 게임에 들어가지 않는다" });
            return Ok(vec![Out::Picture(picture::write(&grow(&img, (512 / img.w.max(img.h)).clamp(1, 16)))), Out::Text(o.to_string())]);
        }
        self.may_write(&format!("art/{}.png", name.strip_suffix(".png").unwrap_or(name)))?;
        let (img, r) = art::import(&f, &bytes, &o, &i)?;
        let o = json!({ "sprite": format!("{}.png", name.strip_suffix(".png").unwrap_or(name)), "size": [img.w, img.h], "colors": r.palette.len(), "cell": r.cell, "fit": r.fit, "doubtful": r.fit < 0.85 });
        Ok(vec![Out::Picture(picture::write(&grow(&img, (512 / img.w.max(img.h)).clamp(1, 16)))), Out::Text(o.to_string())])
    }
}

fn grow(i: &Img, by: usize) -> Img {
    let px = (0..i.w * i.h * by * by).map(|n| i.px[n / (i.w * by) / by * i.w + n % (i.w * by) / by]).collect();
    Img { w: i.w * by, h: i.h * by, px }
}

/// 장면들을 시간 순으로 늘어놓는다. 긴 변이 EDGE 를 넘지 않게 줄을 나누고, 도트가 보이도록 정수 배로 키운다
fn sheet(v: &[Canvas]) -> (Img, String) {
    const GAP: usize = 4;
    let (w, h) = (v[0].w as usize, v[0].h as usize);
    let size = |cols: usize| (cols * (w + GAP) - GAP, v.len().div_ceil(cols) * (h + GAP) - GAP);
    // 넷씩이 보기 좋다. 넘치면 가장 덜 넘치는 줄 수로
    let long = |cols: usize| size(cols).0.max(size(cols).1);
    let cols = Some(v.len().min(4)).filter(|c| long(*c) <= EDGE).unwrap_or_else(|| (1..=v.len()).min_by_key(|c| long(*c)).unwrap());
    let (tw, th) = size(cols);
    let mut i = Img { w: tw, h: th, px: vec![[128, 128, 128, 255]; tw * th] };
    for (n, c) in v.iter().enumerate() {
        let (x0, y0) = (n % cols * (w + GAP), n / cols * (h + GAP));
        for y in 0..h {
            for x in 0..w {
                let p = c.px[y * w + x];
                i.px[(y0 + y) * tw + x0 + x] = [(p >> 16) as u8, (p >> 8) as u8, p as u8, 255];
            }
        }
    }
    let by = tw.max(th).div_ceil(EDGE);
    if by > 1 {
        return (shrink(&i, by), format!("{by}분의 1 로 줄인 그림"));
    }
    let by = (1200 / tw.max(th)).clamp(1, 3);
    (grow(&i, by), format!("{by}배로 키운 그림"))
}

/// 네모마다 평균을 낸다
fn shrink(i: &Img, by: usize) -> Img {
    let (w, h) = (i.w.div_ceil(by), i.h.div_ceil(by));
    let one = |n: usize| {
        let (x0, y0) = (n % w * by, n / w * by);
        let all: Vec<_> = (y0..(y0 + by).min(i.h)).flat_map(|y| (x0..(x0 + by).min(i.w)).map(move |x| i.px[y * i.w + x])).collect();
        std::array::from_fn(|c| (all.iter().map(|p| p[c] as usize).sum::<usize>() / all.len()) as u8)
    };
    Img { w, h, px: (0..w * h).map(one).collect() }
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
    let one = |a: &Arg| {
        let mut v = a.1.schema();
        v["description"] = a.2.into();
        (a.0.to_string(), v)
    };
    let need: Vec<&str> = t.args.iter().filter(|a| a.3).map(|a| a.0).collect();
    json!({
        "name": t.name,
        "title": t.title,
        "description": t.about,
        "inputSchema": { "type": "object", "properties": t.args.iter().map(one).collect::<Map<_, _>>(), "required": need, "additionalProperties": false },
        "annotations": { "title": t.title, "readOnlyHint": t.reads, "destructiveHint": !t.reads && t.args.iter().any(|a| a.0 == "replace"), "openWorldHint": false },
    })
}

/// 규격을 어긴 요청. 도구가 일을 하다 실패한 것과는 다르다
const PARSE: i64 = -32700;
const INVALID: i64 = -32600;
const METHOD: i64 = -32601;
const PARAMS: i64 = -32602;
const VERSION: i64 = -32022;

impl Server {
    fn call(&mut self, params: &Value) -> Result<Value, (i64, String)> {
        let name = params["name"].as_str().ok_or((PARAMS, "name 이 필요함".to_string()))?;
        let known = || TOOLS.iter().map(|t| t.name).filter(|t| self.open_to(t)).collect::<Vec<_>>().join(", ");
        let t = TOOLS.iter().find(|t| t.name == name && self.open_to(name)).ok_or_else(|| (PARAMS, format!("모르는 도구 `{name}` (있는 것: {})", known())))?;
        let given = match params.get("arguments") {
            None | Some(Value::Null) => Map::new(),
            Some(Value::Object(m)) => m.clone(),
            Some(_) => return Err((PARAMS, "arguments 는 객체여야 함".into())),
        };
        // moru 의 결함이 서버를 죽이면 켜 둔 게임을 모두 잃는다
        let run = AssertUnwindSafe(|| Args::check(t, given).and_then(|a| (t.run)(self, &a)));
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
        match serde_json::from_str::<Value>(line.trim_start_matches('\u{feff}')) {
            Err(e) => Some(fail(&Value::Null, PARSE, &format!("JSON 이 아님: {e}"))),
            Ok(Value::Array(all)) if self.batches && !all.is_empty() => {
                let v: Vec<Value> = all.iter().filter_map(|q| self.one(q)).collect();
                (!v.is_empty()).then(|| v.into())
            }
            Ok(q) => self.one(&q),
        }
    }

    fn one(&mut self, q: &Value) -> Option<Value> {
        let good = |i: &&Value| i.is_string() || i.is_i64() || i.is_u64();
        let id = q.get("id");
        let back = id.filter(good).unwrap_or(&Value::Null);
        let Some(method) = q["method"].as_str().filter(|_| q["jsonrpc"] == "2.0") else {
            // 우리는 아무것도 묻지 않으므로 답이 올 일이 없다. 와도 답하지 않는다
            let reply = q.get("result").is_some() || q.get("error").is_some();
            return (!reply).then(|| fail(back, INVALID, "JSON-RPC 2.0 요청이 아님"));
        };
        let id = id?;
        if !good(&id) {
            return Some(fail(&Value::Null, INVALID, "id 는 글자나 정수여야 함"));
        }
        let none = Value::Object(Map::new());
        let params = match q.get("params") {
            None => &none,
            Some(p) if p.is_object() => p,
            Some(_) => return Some(fail(id, PARAMS, "params 는 객체여야 함")),
        };
        // 요청마다 판을 적는 것이 새 규격이다. 적혀 있지 않으면 initialize 로 시작한 옛 규격으로 본다
        let meta = |k: &str| params.get("_meta").and_then(|m| m.get(format!("io.modelcontextprotocol/{k}"))).filter(|v| !v.is_null());
        let modern = match meta("protocolVersion") {
            Some(v) if *v != MODERN => {
                let mut e = fail(id, VERSION, "Unsupported protocol version");
                e["error"]["data"] = json!({ "supported": [MODERN], "requested": v.as_str().map_or_else(|| v.to_string(), String::from) });
                return Some(e);
            }
            v => v.is_some(),
        };
        if (modern || method == "server/discover") && !(modern && meta("clientCapabilities").is_some_and(|c| c.is_object())) {
            return Some(fail(id, PARAMS, "_meta 에 io.modelcontextprotocol/protocolVersion 과 io.modelcontextprotocol/clientCapabilities 가 필요함"));
        }
        let me = json!({ "name": "moru", "title": "moru 2D 게임 엔진", "version": env!("CARGO_PKG_VERSION") });
        let result = match method {
            "server/discover" => Ok(json!({ "supportedVersions": [MODERN], "capabilities": { "tools": {} }, "instructions": INSTRUCTIONS, "ttlMs": 3_600_000, "cacheScope": "private" })),
            "initialize" if !modern => {
                let want = params["protocolVersion"].as_str().unwrap_or("");
                let v = LEGACY.iter().find(|v| **v == want).unwrap_or(&LEGACY[0]);
                self.batches = *v == "2025-03-26";
                Ok(json!({ "protocolVersion": v, "capabilities": { "tools": {} }, "serverInfo": me, "instructions": INSTRUCTIONS }))
            }
            "ping" if !modern => Ok(json!({})),
            "tools/list" if params.get("cursor").is_some_and(|c| !c.is_null()) => Err((PARAMS, "목록은 한 번에 다 준다. cursor 를 준 적이 없음".into())),
            "tools/list" => {
                let mut r = json!({ "tools": TOOLS.iter().filter(|t| self.open_to(t.name)).map(schema).collect::<Vec<_>>() });
                if modern {
                    r["ttlMs"] = 3_600_000.into();
                    r["cacheScope"] = "private".into();
                }
                Ok(r)
            }
            "tools/call" => self.call(params),
            _ => Err((METHOD, format!("모르는 메서드 {method}"))),
        };
        Some(match result {
            Err((code, m)) => fail(id, code, &m),
            Ok(mut r) => {
                if modern {
                    r["resultType"] = "complete".into();
                    r["_meta"] = json!({ "io.modelcontextprotocol/serverInfo": me });
                }
                json!({ "jsonrpc": "2.0", "id": id, "result": r })
            }
        })
    }
}

fn fail(id: &Value, code: i64, m: &str) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": m } })
}

/// 아직 답하지 않은 요청들. 취소되면 참이 된다
type Waiting = Arc<Mutex<HashMap<String, bool>>>;

/// 요청의 id 와, 취소 알림이면 취소할 id
fn ids(line: &str) -> (Option<String>, Option<String>) {
    let Ok(q) = serde_json::from_str::<Value>(line) else { return (None, None) };
    let stop = Some(&q["params"]["requestId"]).filter(|i| q["method"] == "notifications/cancelled" && !i.is_null());
    (q.get("id").filter(|i| !i.is_null()).map(|i| i.to_string()), stop.map(|i| i.to_string()))
}

/// 표준 입력이 닫힐 때까지 답한다. 표준 출력에는 규격의 말만 나가고, 그 밖의 것은 표준 오류로 간다.
///
/// 읽기는 따로 한다: 긴 일을 하는 동안에도 취소를 알아듣는다. 하던 일을 끊지는 않지만 답은 보내지 않고,
/// 아직 시작하지 않은 일은 시작하지 않는다. 플레이를 적어 두는 것도 따로 한다: 긴 검수가 도는 중에 꺼져도 남는다.
pub fn serve(dir: PathBuf, limits: Option<Limits>) {
    let waiting: Waiting = Arc::default();
    let (to, lines) = channel::<String>();
    let heard = waiting.clone();
    let mut s = Server { limits, ..Server::new(dir) };
    let plays = s.plays.clone();
    let (busy, over) = channel::<()>();
    std::thread::spawn(move || {
        let mut input = std::io::stdin().lock();
        let mut line = vec![];
        while input.read_until(b'\n', &mut line).is_ok_and(|n| n > 0) {
            let text = String::from_utf8_lossy(&line).trim().to_string();
            line.clear();
            let (id, stop) = ids(&text);
            let mut w = heard.lock().unwrap();
            if let Some(gone) = stop.and_then(|i| w.get_mut(&i)) {
                *gone = true;
            }
            id.map(|i| w.insert(i, false));
            drop(w);
            if !text.is_empty() && to.send(text).is_err() {
                break;
            }
        }
    });
    std::thread::spawn(move || plays.watch(over));
    let mut out = std::io::stdout().lock();
    for text in lines {
        let id = ids(&text).0;
        let gone = |i: &String| waiting.lock().unwrap().get(i) == Some(&true);
        let skip = id.as_ref().is_some_and(gone);
        let v = if skip { None } else { s.answer(&text) };
        let late = id.as_ref().is_some_and(gone);
        id.map(|i| waiting.lock().unwrap().remove(&i));
        if let Some(v) = v.filter(|_| !late) {
            if writeln!(out, "{v}").and_then(|_| out.flush()).is_err() {
                break;
            }
        }
    }
    drop(busy);
    // 받는 쪽이 이미 떠났을 수 있으므로 말하지 못해도 멈추지 않는다
    if let Err(e) = s.plays.write() {
        let _ = writeln!(std::io::stderr(), "남기지 않은 플레이를 적지 못함: {e}");
    }
}
