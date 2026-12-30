//! moru: AI가 쓰고, 기계가 검수하고, 사람은 의도만 확인하는 2D 게임 언어.

mod working;

use fence::Fence;
use moru::*;
use project::{Level, Lock, Project};
use serde_json::json;
use session::{Session, Setup};
use std::path::{Path, PathBuf};
use std::process::exit;
use work::scope::Pattern;

const USAGE: &str = "\
moru — AI가 쓰고 기계가 검수하는 2D 게임 언어

  moru new <폴더>              새 프로젝트 (AI용 안내와 git 저장소 포함)
  moru check [폴더]            전체 검수. 결과는 proof/ 에 남는다
        --fast                 증명과 시나리오만 (고치는 동안)
        --json                 AI용 JSON 출력
  moru run [폴더]              창에서 플레이 (키보드, 마우스, 게임패드)
        --replay <goal>        목표 증거 영상을 재생한 뒤 이어서 플레이
  moru build [폴더] [-o x.exe] 배포용 실행 파일 (검수 통과 + 명세 승인 필요)
  moru contract [폴더]         사람이 읽을 계약만 보기
  moru accept [폴더]           지금 명세를 승인 (사람이 실행)
        --of \"map cave\"        대장의 결과물 하나를 승인
        --pick hero/A          후보 하나를 골라 넣는다 (있던 것은 후보 폴더에 남는다)
        --close 3.1            3번 답의 1번 주석을 보았으므로 닫는다
  moru artifacts [폴더]        결과물 대장: 무엇이 바뀌었고, 검수와 승인이 필요한가
        --json                 AI용 JSON 출력
        --begin                대장을 쓰기 시작한다. 그 뒤로는 결과물마다 승인해야 배포판을 만든다
        --agent <이름> --task <n>   check 와 함께: 이번에 바뀐 것을 만든 이
  moru reviews [폴더]          사람이 남긴 거절, 수정 요청, 주석
        --json                 AI용 JSON 출력
        --answer 3.1 --say \"…\"  고친 뒤의 답. 닫는 것은 사람이 한다
  moru candidate <파일> --of art/hero.png [-o 이름] [--say \"…\"]
                               그림이나 소스를 후보로 둔다. 게임에는 섞이지 않는다
  moru agents [폴더]           .moru/agents/ 의 에이전트 정의: 무엇을 만들고 어디에 쓸 수 있는가
  moru tasks [폴더]            작업과 그 상태. --json 으로 AI용 출력
        --agent <id> --goal \"할 일\" [--writes art/coin.png] [--reads 경로] [--after 1,2] [--approve sprite]
                               작업을 적는다 (맡기지는 않는다)
        --log 12-1             12번 작업 첫 시도의 기록
        --undo 12-1            그 시도가 바꾼 파일을 되돌린다 (사람이 실행)
  moru work [폴더]             준비된 작업을 설치된 Claude Code 에 맡기고 결과를 확인한다. Ctrl+C 로 멈춘다
        --task <n>             이 작업만. 막힌 것도 다시 맡긴다
        --say \"…\"            물어본 것의 답이나 덧붙일 말   --model <이름>
  moru audit [폴더]            코드를 일부러 망가뜨려 명세의 빈틈 찾기
        --all                  작은 변이까지 모두 보기
        --max <n>              변이 수 상한 (기본 300)
  moru sim [폴더]              창 없이 실행하고 상태를 JSON으로 출력
  moru shot [폴더] [-o x.png]  창 없이 실행하고 화면을 저장
        --input \"Start*1, Right+A*30, _*10, Click@50:60*1\"
        --until \"gems == 5\"    조건이 참이 되면 멈춘다
        --replay <goal>  --tick <n>  --seed <n>  --save \"best=10\"
        --set \"mode=Over, score=40, board[3]=1\"   시작한 뒤 값을 바꾸고 이어 간다
  moru sound [폴더]            효과음과 음악의 길이, 크기, 음높이를 잰다
        -o <폴더>              들어 볼 수 있게 WAV 로도 저장 (좋은 소리인지는 사람이 듣고 정한다)
        --presets              게임 대신 준비된 효과음 열 가지: 옛것과 새것을 번갈아 듣는 WAV 와 청취 안내
  moru mcp [폴더]              AI 도구가 게임을 켜 둔 채 보고 조작하게 하는 MCP 서버
  moru art                     art/ 의 그림을 검사하고 출처 기록을 확인
  moru art <그림.png>          만들어 온 그림을 진짜 도트로 고쳐 art/ 에 넣기
        -o 이름  --size 32x32  --colors 16  --palette \"#1a1c2c,#f4f4f4\"  --cell 8.5
        --key auto|none|#ff00ff  배경색   --source \"만든 곳\"  --license \"CC0-1.0\"  --replace
  moru explain [코드]          진단 코드 설명
  moru licenses                moru 에 들어 있는 다른 사람의 코드와 글꼴
";

struct Args {
    pos: Vec<String>,
    opt: Vec<(String, String)>,
}

impl Args {
    fn get(&self, k: &str) -> Option<&str> {
        self.opt.iter().find(|o| o.0 == k).map(|o| o.1.as_str())
    }
    fn has(&self, k: &str) -> bool {
        self.get(k).is_some()
    }
    fn dir(&self) -> PathBuf {
        PathBuf::from(self.pos.first().map_or(".", |s| s.as_str()))
    }
    fn all<'a>(&'a self, k: &'a str) -> impl Iterator<Item = &'a str> {
        self.opt.iter().filter(move |o| o.0 == k).map(|o| o.1.as_str())
    }
    fn patterns(&self, k: &str) -> Vec<Pattern> {
        self.all(k).map(|p| Pattern::new(p).unwrap_or_else(|e| die(&format!("--{k} {e}")))).collect()
    }
    /// 작업을 맡은 AI 에게 줄 MCP 서버의 울타리
    fn limits(&self) -> Option<mcp::Limits> {
        let only = self.get("only")?.split(',').map(String::from).collect();
        Some(mcp::Limits { only, writes: self.patterns("writes") })
    }
    fn num(&self, k: &str, default: i64) -> i64 {
        match self.get(k) {
            None => default,
            Some(s) => s.parse().unwrap_or_else(|_| die(&format!("--{k} 에는 숫자가 필요합니다"))),
        }
    }
}

fn die(m: &str) -> ! {
    eprintln!("{m}");
    exit(2)
}

fn parse_args(v: impl Iterator<Item = String>) -> Args {
    let mut a = Args { pos: vec![], opt: vec![] };
    let mut v = v.peekable();
    while let Some(s) = v.next() {
        let Some(k) = s.strip_prefix("--").or_else(|| s.strip_prefix('-')) else {
            a.pos.push(s);
            continue;
        };
        let value = match k {
            "json" | "fast" | "all" | "replace" | "presets" | "begin" => String::new(),
            "pick" | "close" | "answer" | "say" | "of" | "agent" | "task" | "o" | "input" | "until" | "replay" | "tick" | "seed" | "save" | "set" | "max" | "size" | "colors" | "palette" | "cell"
            | "key" | "source" | "license" | "only" | "writes" | "reads" | "goal" | "after" | "approve" | "undo" | "log" | "model" => {
                v.next().unwrap_or_else(|| die(&format!("{s} 뒤에 값이 필요합니다")))
            }
            _ => die(&format!("모르는 옵션 {s}\n\n{USAGE}")),
        };
        a.opt.push((k.into(), value));
    }
    a
}

/// 프로젝트를 연다. 문법·의미 오류가 있으면 출력하고 끝낸다.
fn open(a: &Args) -> Project {
    match project::open(&a.dir()) {
        Err(e) => die(&e),
        Ok(Ok(p)) => p,
        Ok(Err(ds)) => {
            if a.has("json") {
                println!("{}", serde_json::to_string_pretty(&json!({ "status": "INVALID", "errors": ds })).unwrap());
            } else {
                println!("INVALID — 오류 {}개{}", ds.len(), project::diags(&ds));
            }
            exit(1)
        }
    }
}

fn main() {
    if let Some(c) = bundle::payload() {
        if let Err(e) = play::play(&c, "", None, play::save_path(&c.title)) {
            die(&e);
        }
        return;
    }
    let mut args = std::env::args().skip(1);
    let cmd = args.next().unwrap_or_default();
    let a = parse_args(args);
    match cmd.as_str() {
        "new" => new(&a),
        "check" => {
            let p = open(&a);
            let level = if a.has("fast") { Level::Fast } else { Level::Full };
            let v = project::verify(&p, level);
            let mut book = None;
            if level == Level::Full {
                v.save(&p).unwrap_or_else(|e| eprintln!("검수 결과를 남기지 못함: {e}"));
                // 대장을 쓰는 프로젝트면 결과물도 검수해 적는다. 쓰지 않으면 전과 똑같다
                if ledger::read(&fence(&p.dir)).unwrap_or_else(|e| die(&e)).is_some_and(|l| registry::begun(&l)) {
                    book = Some(registry::record(&p, Some(v.ok()), by(&a)).unwrap_or_else(|e| die(&e)));
                }
            }
            let failed = book.as_ref().is_some_and(|b| b.1.values().any(|r| r.is_err()));
            if a.has("json") {
                let mut j = v.json(&p.p);
                if let Some((shelf, found)) = &book {
                    j["artifacts"] = registry::list(shelf, Some(found)).into();
                }
                println!("{}", serde_json::to_string_pretty(&j).unwrap());
            } else {
                print!("{}", v.text(&p.p));
                if let Some((shelf, found)) = &book {
                    println!("\n결과물 대장");
                    shown(shelf, Some(found), false);
                }
            }
            exit(if v.errors.is_empty() && !failed { 0 } else { 1 });
        }
        "run" => {
            let p = open(&a);
            let trace = a.get("replay").map(|g| p.trace(g).unwrap_or_else(|| die(&format!("proof/{g}.trace 가 없습니다. 먼저 moru check 를 실행하세요."))));
            // 검수 전에도 시험해 볼 수 있지만, 안전 검사를 켜고 창에 표시한다
            let checked = code::compile(&p.p, true);
            let kept = play::save_in(&fence(&p.dir)).unwrap_or_else(|e| die(&e));
            if let Err(e) = play::play(&checked, " [개발 실행 — 검사 켜짐]", trace, kept) {
                die(&format!("실행이 멈췄습니다: {e}"));
            }
        }
        "build" => build(&a),
        "contract" => {
            let p = open(&a);
            let v = project::verify(&p, Level::Fast);
            println!("{}", v.report(&p.p).split("\n## 숫자").next().unwrap());
        }
        "accept" if a.has("of") => accept_one(&a),
        "accept" if a.has("pick") => accept_pick(&a),
        "accept" if a.has("close") => close_note(&a),
        "reviews" => reviews(&a),
        "candidate" => candidate(&a),
        "accept" => accept(&a),
        "agents" => working::agents(&a),
        "tasks" => working::tasks(&a),
        "work" => working::work(&a),
        "artifacts" => artifacts(&a),
        "audit" => run_audit(&a),
        "sim" | "shot" => simulate(&a, cmd == "shot"),
        "sound" if a.has("presets") => presets(&a),
        "sound" => sounds(&a),
        "mcp" => mcp::serve(a.dir(), a.limits()),
        "art" => art_command(&a),
        "licenses" => println!("{}\n\n{}\n\n{}", include_str!("../THIRD_PARTY_NOTICES.md"), include_str!("../assets/OFL.txt"), include_str!("../assets/CRATES.txt")),
        "explain" => {
            let want = a.pos.first();
            for (c, m, h) in help::CODES.iter().filter(|c| want.is_none_or(|w| w.eq_ignore_ascii_case(c.0))) {
                println!("{c}  {m}\n      {h}");
            }
        }
        _ => print!("{USAGE}"),
    }
}

fn fence(dir: &Path) -> Fence {
    Fence::new(dir).unwrap_or_else(|e| die(&e))
}

/// 프로젝트 밖의 파일은 사람이 터미널에서 허락할 때만 다룬다. 네트워크 경로는 열어 보기 전에 묻는다
fn outside(f: &Fence, path: &Path, what: &str) {
    let text = path.to_string_lossy();
    let far = text.starts_with("\\\\") || text.starts_with("//");
    if !far && (f.holds(path) || std::fs::symlink_metadata(path).is_err()) {
        return;
    }
    if !std::io::IsTerminal::is_terminal(&std::io::stdin()) {
        die(&format!("{text}: 프로젝트 밖의 파일입니다. {what}려면 사람이 터미널 창에서 직접 실행하거나, 파일을 프로젝트 안으로 옮기세요."));
    }
    println!("{text}: 프로젝트 밖의 파일입니다. {what}려면 y 를 입력하세요:");
    let mut s = String::new();
    let _ = std::io::stdin().read_line(&mut s);
    if s.trim() != "y" {
        die("그만두었습니다.");
    }
}

/// 결과를 쓸 자리. 같은 종류의 파일만 덮어쓴다: 이름을 잘못 적어 소스를 지우는 일을 막는다
fn output(f: &Fence, path: &Path, kind: &[u8], what: &str) {
    outside(f, path, "덮어쓰");
    if path.is_file() && !std::fs::read(path).is_ok_and(|b| b.starts_with(kind)) {
        die(&format!("{}: 이미 있는 파일이 {what}이(가) 아니라 덮어쓰지 않습니다.", path.display()));
    }
}

fn art_command(a: &Args) {
    if !Path::new("src").is_dir() {
        die("게임 폴더 안에서 실행하세요 (src/ 가 있는 곳).");
    }
    let f = fence(Path::new("."));
    let Some(from) = a.pos.first() else {
        let all = art::check(&f).unwrap_or_else(|e| die(&e));
        for (name, shown, bad) in &all {
            println!("{name}  {shown}{}", bad.iter().map(|b| format!("\n    {b}")).collect::<String>());
        }
        return println!("그림 {}개, 손볼 곳 {}개", all.len(), all.iter().map(|x| x.2.len()).sum::<usize>());
    };
    let (o, size) = art::options(&|k| a.get(k).map(String::from)).unwrap_or_else(|e| die(&e));
    let path = Path::new(from);
    let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let file = path.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let i = art::Import { name: a.get("o").unwrap_or(&stem), from: &file, source: a.get("source"), license: a.get("license"), size, replace: a.has("replace") };
    outside(&f, path, "읽어 art/ 에 넣으");
    let bytes = fence::load(path, from, picture::MOST).unwrap_or_else(|e| die(&e));
    let (img, r) = art::import(&f, &bytes, &o, &i).unwrap_or_else(|e| die(&e));
    let name = i.name.strip_suffix(".png").unwrap_or(i.name);
    println!(
        "art/{name}.png  {}x{}  색 {}  (칸 {:.2}, 맞음 {:.0}%{})",
        img.w,
        img.h,
        r.palette.len(),
        r.cell,
        r.fit * 100.0,
        r.key.map_or(String::new(), |k| format!(", 배경 #{:02x}{:02x}{:02x} 지움", k[0], k[1], k[2]))
    );
    if r.fit < 0.85 {
        println!("    칸 안의 색이 고르지 않습니다. 원래 도트 그림이 아니거나 칸 크기를 잘못 찾았습니다. 결과를 보고, 틀렸으면 --cell 로 정하세요.");
    }
    println!("    sprite 이름 = \"{name}.png\"");
}

fn new(a: &Args) {
    let Some(name) = a.pos.first() else { die("moru new <폴더>") };
    let repo = scaffold::create(Path::new(name)).unwrap_or_else(|e| die(&e));
    println!("{name} 을(를) 만들었습니다{}. 지금은 견본 게임이 들어 있습니다.\n", if repo { " (git 저장소 포함)" } else { "" });
    println!("  cd \"{name}\"\n  moru run        견본을 해 본다\n  claude          만들고 싶은 게임을 말한다. 견본은 새 게임으로 바뀐다");
}

// AI가 도구로 실행하면 표준 입력이 단말이 아니다. 자물쇠는 아니지만 실수로 승인하는 일은 막는다
fn only_a_person(what: &str) {
    if !std::io::IsTerminal::is_terminal(&std::io::stdin()) {
        die(&format!("`{what}` 는 사람이 터미널 창에서 직접 실행해야 합니다."));
    }
}

fn yes_or_die() {
    let mut s = String::new();
    let _ = std::io::stdin().read_line(&mut s);
    if s.trim() != "y" {
        die("승인하지 않았습니다.");
    }
}

fn shelf(p: &Project) -> registry::Shelf {
    let book = ledger::read(&fence(&p.dir)).unwrap_or_else(|e| die(&e)).unwrap_or_default();
    registry::Input::of(p).and_then(|i| registry::Shelf::new(i, book)).unwrap_or_else(|e| die(&e))
}

/// 결과물 하나를 승인한다. 한꺼번에 승인하는 길은 없다
fn accept_one(a: &Args) {
    only_a_person("moru accept");
    let (p, name) = (open(a), a.get("of").unwrap());
    if name == approval::SPEC {
        return accept(a);
    }
    let s = shelf(&p);
    let ask = registry::Ask::of(&p, &s, name).unwrap_or_else(|e| die(&e));
    if let Some(why) = ask.why.first() {
        die(why);
    }
    println!("{name}  ({}, {}판)\n", ask.thing.file, ask.version);
    if !ask.thing.text.is_empty() {
        println!("  {}", ask.thing.text);
        ask.thing.with.iter().for_each(|(n, t)| println!("  {n}: {t}"));
        println!();
    }
    println!("기계의 검수는 통과했습니다. 보고 들은 것이 원하는 것이 맞으면 y 를 입력하세요:");
    yes_or_die();
    ask.accept("terminal").unwrap_or_else(|e| die(&e));
    println!("승인했습니다: {name}");
}

/// 후보 하나를 골라 넣는다
fn accept_pick(a: &Args) {
    only_a_person("moru accept");
    let (name, letter) = a.get("pick").unwrap().split_once('/').unwrap_or_else(|| die("--pick hero/A 꼴로 적습니다"));
    let pick = candidates::Pick::of(&a.dir(), name, letter).unwrap_or_else(|e| die(&e));
    if let Some(why) = pick.why.first() {
        die(why);
    }
    println!("후보 {name}/{letter} 을(를) {} 에 넣습니다. {}", pick.set.of, pick.choice().say);
    println!("있던 것은 {}/{name}/ 에 남습니다. 맞으면 y 를 입력하세요:", candidates::FOLDER);
    yes_or_die();
    let note = pick.accept("terminal").unwrap_or_else(|e| die(&e));
    println!("{}", note.unwrap_or("넣고 승인했습니다.".into()));
}

/// `3.1`: 3번 답의 1번 주석
fn numbered(s: &str) -> (u32, u32) {
    s.split_once('.').and_then(|(a, b)| Some((a.parse().ok()?, b.parse().ok()?))).unwrap_or_else(|| die("3.1 꼴로 적습니다 (3번 답의 1번 주석)"))
}

fn close_note(a: &Args) {
    only_a_person("moru accept");
    let (k, n) = numbered(a.get("close").unwrap());
    let c = review::Close::of(&open(a), k, n).unwrap_or_else(|e| die(&e));
    println!("{}: {}\n답: {}\n\n고쳐진 것을 직접 보았으면 y 를 입력하세요:", c.of, c.note.say, c.note.reply.as_deref().unwrap_or("(아직 없음)"));
    yes_or_die();
    c.accept().unwrap_or_else(|e| die(&e));
    println!("닫았습니다.");
}

fn reviews(a: &Args) {
    let f = fence(&a.dir());
    if let Some(at) = a.get("answer") {
        let (k, n) = numbered(at);
        review::reply(&f, k, n, a.get("say").unwrap_or("")).unwrap_or_else(|e| die(&e));
        return println!("답했습니다. 닫는 것은 사람이 합니다.");
    }
    let all = review::all(&f).unwrap_or_else(|e| die(&e));
    if a.has("json") {
        let one = |(k, r): &(u32, Result<review::Review, String>)| match r {
            Ok(r) => json!({ "review": k, "is": r }),
            Err(e) => json!({ "review": k, "trouble": e }),
        };
        return println!("{}", serde_json::to_string_pretty(&all.iter().map(one).collect::<Vec<_>>()).unwrap());
    }
    for (k, r) in &all {
        match r {
            Err(e) => println!("{k}  {e}"),
            Ok(r) => {
                let answer = match r.answer {
                    review::Answer::Approve => "승인",
                    review::Answer::Reject => "거절",
                    review::Answer::Change => "수정 요청",
                };
                println!("{k}  {answer}  {}  {}", r.candidate.as_ref().map_or(r.of.clone(), |c| format!("{} (후보 {c})", r.of)), r.at);
                for n in &r.notes {
                    let state = match n.state {
                        review::State::Open => "열림",
                        review::State::Answered => "답함",
                        review::State::Closed => "닫음",
                    };
                    println!("    {k}.{}  {state}{}  {}", n.n, if n.keep { "  지킬 곳" } else { "" }, n.say.replace('\n', "\n        "));
                    n.reply.iter().for_each(|r| println!("        답: {}", r.replace('\n', "\n        ")));
                }
            }
        }
    }
    println!("답 {}개", all.len());
}

fn candidate(a: &Args) {
    let (Some(from), Some(of)) = (a.pos.first(), a.get("of")) else { die("moru candidate <파일> --of art/hero.png") };
    if !Path::new("src").is_dir() {
        die("게임 폴더 안에서 실행하세요 (src/ 가 있는 곳).");
    }
    let f = fence(Path::new("."));
    outside(&f, Path::new(from), "읽어 후보로 두");
    let bytes = fence::load(Path::new(from), from, picture::MOST).unwrap_or_else(|e| die(&e));
    let stem = Path::new(of).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let name = a.get("o").unwrap_or(&stem);
    let letter = candidates::add(Path::new("."), name, candidates::New { of, bytes: &bytes, say: a.get("say").unwrap_or(""), by: by(a), origin: None }).unwrap_or_else(|e| die(&e));
    println!("후보 {name}/{letter}. 사람이 Studio 에서 견주어 고르거나 moru accept --pick {name}/{letter} 로 넣습니다.");
}

/// 이번에 바뀐 것을 만든 이. 말해 주지 않으면 모른다고 둔다
fn by(a: &Args) -> Option<serde_json::Value> {
    let agent = a.get("agent")?;
    Some(match a.get("task").and_then(|t| t.parse::<u64>().ok()) {
        Some(t) => json!({ "agent": agent, "task": t }),
        None => json!({ "agent": agent }),
    })
}

/// 대장을 사람이 읽게. 좋은 것은 수만 말한다
fn shown(s: &registry::Shelf, found: Option<&registry::Found>, all: bool) {
    let rows = registry::list(s, found);
    let word = |r: &serde_json::Value| match r["state"].as_str().unwrap() {
        "changed" => "바뀜",
        "stale" => "낡음",
        "unchecked" => "확인 전",
        "approval_required" => "승인 필요",
        _ => "좋음",
    };
    for r in rows.iter().filter(|r| all || r["state"] != "good") {
        let why: Vec<&str> = r["why"].as_array().unwrap().iter().filter_map(|w| w.as_str()).collect();
        let version = r["version"].as_u64().map_or("새것".into(), |v| format!("{v}판"));
        println!("  {}  {}  {version}{}", word(r), r["name"].as_str().unwrap(), if why.is_empty() { String::new() } else { format!("  {}", why.join(" · ")) });
    }
    println!("  좋음 {} / 모두 {}", rows.iter().filter(|r| r["state"] == "good").count(), rows.len());
}

fn artifacts(a: &Args) {
    let p = open(a);
    let mut s = shelf(&p);
    if a.has("begin") && !s.begun() {
        s = registry::record(&p, None, by(a)).unwrap_or_else(|e| die(&e)).0;
        println!("결과물 대장을 시작했습니다 (.moru/artifacts.json). 이제 moru check 가 결과물도 검수하고, 결과물마다 승인해야 배포판을 만듭니다.\n");
    }
    if a.has("json") {
        return println!("{}", serde_json::to_string_pretty(&json!({ "begun": s.begun(), "artifacts": registry::list(&s, None) })).unwrap());
    }
    for (k, l) in review::all(&fence(&p.dir)).unwrap_or_else(|e| die(&e)).iter().filter_map(|(k, r)| Some((k, r.as_ref().ok()?))) {
        let open = l.notes.iter().filter(|n| n.state != review::State::Closed).count();
        if open > 0 {
            println!("답 {k} ({}) 에 닫지 않은 주석 {open}개. moru reviews 로 봅니다", l.of);
        }
    }
    if !s.begun() {
        println!("아직 결과물 대장을 쓰지 않습니다. 시작하려면 moru artifacts --begin\n");
    }
    shown(&s, None, true);
}

fn accept(a: &Args) {
    only_a_person("moru accept");
    let ask = approval::Proposal::of(open(a)).unwrap_or_else(|e| die(&e));
    let p = &ask.project;
    match p.lock() {
        Lock::Same => return println!("이미 승인된 명세와 같습니다."),
        Lock::Changed(d) => println!("승인된 명세에서 바뀐 것:\n  {}\n", d.join("\n  ")),
        Lock::None => {
            println!("의도와 규칙:\n");
            p.p.intents.iter().for_each(|i| println!("  {}: {}", i.id, i.text));
            println!();
            let texts = p.p.rules.iter().map(|r| &r.text).chain(p.p.goals.iter().map(|g| &g.text)).chain(p.p.scenarios.iter().map(|s| &s.text));
            texts.for_each(|t| println!("  {t}"));
            println!("\n규칙에 쓰인 이름의 뜻:\n");
            p.p.vocab.iter().for_each(|(k, v)| println!("  {k}: {v}"));
            for (l, why) in p.axioms() {
                println!("\n  증명 없이 믿음: {} — {why}", p.src.at(l));
            }
            println!();
        }
    }
    println!("이 명세가 원하는 게임이 맞으면 y 를 입력하세요:");
    yes_or_die();
    let done = ask.accept("terminal").unwrap_or_else(|e| die(&e));
    println!("승인했습니다 (spec.lock).");
    done.note.iter().for_each(|n| println!("{n}"));
}

fn run_audit(a: &Args) {
    let p = open(a);
    let v = project::verify(&p, Level::Full);
    if !v.ok() {
        println!("{}", v.text(&p.p));
        die("먼저 moru check 를 통과해야 감사할 수 있습니다.");
    }
    let witness: Vec<_> = p.p.goals.iter().map(|g| p.trace(&g.name)).collect();
    let (ms, total) = audit::audit(&p.p, &witness, a.num("max", 300).max(1) as usize, |i, n| {
        if i % if std::io::IsTerminal::is_terminal(&std::io::stderr()) { 10 } else { 50 } == 0 {
            eprintln!("  {i}/{n}");
        }
    });
    let live: Vec<_> = ms.iter().filter(|m| m.killed.is_none()).collect();
    let line = |m: &audit::Mutant| p.src.texts[m.loc.file as usize].lines().nth(m.loc.line as usize - 1).unwrap_or("").trim().to_string();
    if a.has("json") {
        let v: Vec<_> = live.iter().map(|m| json!({ "at": p.src.at(m.loc), "in": m.unit, "big": m.big(), "change": m.what, "source": line(m) })).collect();
        println!("{}", serde_json::to_string_pretty(&json!({ "tried": ms.len(), "sites": total, "caught": ms.len() - live.len(), "survived": v })).unwrap());
        return;
    }
    println!("변이 {}개 중 {}개를 알아챔 (전체 자리 {total}개)", ms.len(), ms.len() - live.len());
    let mut by = std::collections::BTreeMap::new();
    ms.iter().filter_map(|m| m.killed.as_ref()).for_each(|k| *by.entry(k).or_insert(0) += 1);
    by.iter().for_each(|(k, n)| println!("  {n:4}  {k}"));
    let mut units = std::collections::BTreeMap::new();
    for m in &ms {
        let n: &mut (usize, usize) = units.entry(&m.unit).or_default();
        n.0 += m.killed.is_some() as usize;
        n.1 += 1;
    }
    println!("\n알아챈 비율 (낮을수록 명세가 덜 보는 곳):");
    units.iter().for_each(|(k, n)| println!("  {:3}%  {k} ({}/{})", n.0 * 100 / n.1, n.0, n.1));
    println!("\n통째로 없어져도 명세가 모르는 것 — 의도와 관련 있으면 rule/scenario 를 더한다:");
    let show = |m: &&audit::Mutant| println!("  {}  {} ({})   | {}", p.src.at(m.loc), m.what, m.unit, line(m));
    live.iter().copied().filter(|m| m.big() || a.has("all")).for_each(|m| show(&m));
    let small = live.iter().filter(|m| !m.big()).count();
    if small > 0 && !a.has("all") {
        println!("\n그 밖에 수나 연산자가 조금 바뀐 변이 {small}개가 살아남음 (--all 로 보기)");
    }
}

fn simulate(a: &Args, shot: bool) {
    let p = open(a);
    let mut t = match a.get("replay") {
        Some(g) => p.trace(g).unwrap_or_else(|| die(&format!("proof/{g}.trace 가 없습니다"))),
        None => sim::Trace::parse(a.num("seed", 1), a.get("input").unwrap_or("")).unwrap_or_else(|e| die(&e)),
    };
    if a.has("tick") {
        t.fit(a.num("tick", 0).clamp(0, u32::MAX as i64) as u32);
    }
    let text = |k| a.get(k).unwrap_or("").to_string();
    let mut s = Session::of(p, Setup { seed: t.seed, save: text("save"), set: text("set") }).unwrap_or_else(|e| die(&e));
    let until = a.get("until").map(|u| s.condition(u).unwrap_or_else(|e| die(&e)));
    s.step(&t.inputs().collect::<Vec<_>>(), until.as_ref(), &mut |_, _| {});
    let mut out = json!({ "tick": s.tick(), "music": s.music(), "state": s.look(&[]).unwrap() });
    if let Some(v) = s.violation() {
        out["violation"] = v;
    }
    if shot {
        let file = a.get("o").unwrap_or("shot.png");
        output(&fence(&s.pr.dir), Path::new(file), b"\x89PNG", "그림");
        fence::replace(Path::new(file), &s.frames(&[s.tick()])[0].png(2)).unwrap_or_else(|e| die(&format!("{file}: {e}")));
        out["image"] = file.into();
    }
    println!("{}", serde_json::to_string_pretty(&out).unwrap());
    exit(s.broken.is_some() as i32);
}

fn sounds(a: &Args) {
    let p = open(a);
    let f = fence(&p.dir);
    // 가운데에서만 나고 되울리지 않는 소리는 한 줄(mono)로 충분하다
    let wide = |s: &ir::Shape| (!sound::render(s).side.is_empty() || s.wet > 0).then(|| sound::wav_wide(&sound::listen(s)));
    let effects = p.p.sounds.iter().map(|s| (&s.name, sound::measure(&s.shape), wide(&s.shape).unwrap_or_else(|| sound::wav(&sound::sound(&s.shape)))));
    let songs = p.p.musics.iter().map(|m| (&m.name, sound::music(m))).map(|(n, v)| (n, sound::facts(&v), sound::wav(&v)));
    let to = a.get("o").map(PathBuf::from);
    if let Some(d) = &to {
        outside(&f, d, "소리를 저장하");
        std::fs::create_dir_all(d).unwrap_or_else(|e| die(&format!("{}: {e}", d.display())));
    }
    for (name, facts, wav) in effects.chain(songs) {
        println!("{name}  {facts}");
        if let Some(d) = &to {
            let file = d.join(format!("{name}.wav"));
            output(&f, &file, b"RIFF", "소리");
            fence::replace(&file, &wav).unwrap_or_else(|e| die(&format!("{}: {e}", file.display())));
        }
    }
    println!("{HEAR}");
}
const HEAR: &str = "\n기계가 잰 것은 모양뿐입니다. 듣기 좋은지, 게임에 어울리는지는 사람이 들어야 압니다.";

/// 준비된 효과음의 옛것과 새것. 게임이 없어도 된다
fn presets(a: &Args) {
    for ((name, new), (_, old)) in sound::PRESETS.iter().zip(&sound::CLASSIC) {
        println!("{name}\n  옛것  {}\n  새것  {}", sound::measure(old), sound::measure(new));
    }
    if let Some(to) = a.get("o").map(PathBuf::from) {
        outside(&fence(Path::new(".")), &to, "소리를 저장하");
        for d in ["old", "new", "ab"].map(|d| to.join(d)) {
            std::fs::create_dir_all(&d).unwrap_or_else(|e| die(&format!("{}: {e}", d.display())));
        }
        // 여기서부터는 허락받은 그 폴더 안에만 쓴다
        let f = fence(&to);
        for (name, data) in sound::audition() {
            let file = to.join(&name);
            // 안내에는 사람이 들은 것을 적는다. 적은 것을 지우지 않는다
            if name == sound::GUIDE && std::fs::read(&file).is_ok_and(|b| b != data) {
                println!("\n{}: 이미 있어 그대로 두었습니다. 새 안내가 필요하면 그 파일의 이름을 바꾸고 다시 실행하세요.", file.display());
                continue;
            }
            output(&f, &file, if name == sound::GUIDE { "\u{feff}moru".as_bytes() } else { b"RIFF" }, "소리");
            fence::replace(&file, &data).unwrap_or_else(|e| die(&format!("{}: {e}", file.display())));
        }
        println!("\n{} 에 저장했습니다. \"{}\" 를 먼저 여세요.", to.display(), sound::GUIDE);
    }
    println!("{HEAR}");
}

fn build(a: &Args) {
    let p = open(a);
    let name = a.get("o").map_or_else(|| p.dir.join("game.exe"), PathBuf::from);
    output(&fence(&p.dir), &name, b"MZ", "실행 파일");
    match bundle::build(&p, &std::env::current_exe().unwrap(), &name) {
        Ok(v) => println!("{} ({}) — 증명 {}/{}", name.display(), v.status, v.proved(), v.obls.len()),
        Err((v, why)) => {
            if !v.ok() {
                print!("{}", v.text(&p.p));
                die(&format!("\n{why}"));
            }
            v.changes.iter().for_each(|c| println!("  {c}"));
            die(&why)
        }
    }
}
