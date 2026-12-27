//! moru: AI가 쓰고, 기계가 검수하고, 사람은 의도만 확인하는 2D 게임 언어.

mod art;
mod audit;
mod check;
mod code;
mod diag;
mod help;
mod ir;
mod kernel;
mod picture;
mod play;
mod project;
mod render;
mod sim;
mod snap;
mod solver;
mod syntax;
mod vc;
mod vm;

#[cfg(test)]
mod tests;

use project::{Level, Lock, Project};
use serde_json::json;
use std::path::{Path, PathBuf};
use std::process::exit;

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
  moru audit [폴더]            코드를 일부러 망가뜨려 명세의 빈틈 찾기
        --all                  작은 변이까지 모두 보기
        --max <n>              변이 수 상한 (기본 300)
  moru sim [폴더]              창 없이 실행하고 상태를 JSON으로 출력
  moru shot [폴더] [-o x.png]  창 없이 실행하고 화면을 저장
        --input \"Start*1, Right+A*30, _*10, Click@50:60*1\"
        --replay <goal>  --tick <n>  --seed <n>  --save \"best=10\"
        --set \"mode=Over, score=40, board[3]=1\"   시작한 뒤 값을 바꾸고 이어 간다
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
            "json" | "fast" | "all" | "replace" => String::new(),
            "o" | "input" | "replay" | "tick" | "seed" | "save" | "set" | "max" | "size" | "colors" | "palette" | "cell" | "key" | "source" | "license" => v.next().unwrap_or_else(|| die(&format!("{s} 뒤에 값이 필요합니다"))),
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
    if let Some(c) = payload() {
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
            if level == Level::Full {
                v.save(&p);
            }
            if a.has("json") {
                println!("{}", serde_json::to_string_pretty(&v.json(&p.p)).unwrap());
            } else {
                print!("{}", v.text(&p.p));
            }
            exit(if v.errors.is_empty() { 0 } else { 1 });
        }
        "run" => {
            let p = open(&a);
            let trace = a.get("replay").map(|g| p.trace(g).unwrap_or_else(|| die(&format!("proof/{g}.trace 가 없습니다. 먼저 moru check 를 실행하세요."))));
            // 검수 전에도 시험해 볼 수 있지만, 안전 검사를 켜고 창에 표시한다
            let checked = code::compile(&p.p, true);
            if let Err(e) = play::play(&checked, " [개발 실행 — 검사 켜짐]", trace, p.dir.join("proof/play.save.json")) {
                die(&format!("실행이 멈췄습니다: {e}"));
            }
        }
        "build" => build(&a),
        "contract" => {
            let p = open(&a);
            let v = project::verify(&p, Level::Fast);
            println!("{}", v.report(&p.p).split("\n## 숫자").next().unwrap());
        }
        "accept" => accept(&a),
        "audit" => run_audit(&a),
        "sim" | "shot" => simulate(&a, cmd == "shot"),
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

fn art_command(a: &Args) {
    let dir = Path::new("art");
    if !Path::new("src").is_dir() {
        die("게임 폴더 안에서 실행하세요 (src/ 가 있는 곳).");
    }
    let Some(from) = a.pos.first() else {
        let all = art::check(dir).unwrap_or_else(|e| die(&e));
        for (name, shown, bad) in &all {
            println!("{name}  {shown}{}", bad.iter().map(|b| format!("\n    {b}")).collect::<String>());
        }
        return println!("그림 {}개, 손볼 곳 {}개", all.len(), all.iter().map(|x| x.2.len()).sum::<usize>());
    };
    let color = |s: &str| {
        let h = s.trim().trim_start_matches('#');
        let n = u32::from_str_radix(h, 16).ok().filter(|_| h.len() == 6).unwrap_or_else(|| die(&format!("`{s}`: 색은 #rrggbb")));
        [(n >> 16) as u8, (n >> 8) as u8, n as u8]
    };
    let size = a.get("size").map(|s| {
        let v = s.split_once('x').and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?)));
        v.filter(|v: &(usize, usize)| (1..=1024).contains(&v.0) && (1..=1024).contains(&v.1)).unwrap_or_else(|| die("--size 32x32 꼴이어야 함 (1024 이하)"))
    });
    let o = snap::Options {
        colors: a.num("colors", 16).clamp(1, 64) as usize,
        palette: a.get("palette").map_or(vec![], |s| s.split(',').map(color).collect()),
        cell: a.get("cell").map(|s| s.parse().unwrap_or_else(|_| die("--cell 에는 숫자가 필요합니다"))),
        key: match a.get("key") {
            None | Some("auto") => snap::Key::Auto,
            Some("none") => snap::Key::None,
            Some(c) => snap::Key::Color(color(c)),
        },
    };
    let path = Path::new(from);
    let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let file = path.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let i = art::Import { name: a.get("o").unwrap_or(&stem), from: &file, source: a.get("source"), license: a.get("license"), size, replace: a.has("replace") };
    let bytes = std::fs::read(path).unwrap_or_else(|e| die(&format!("{from}: {e}")));
    let (img, r) = art::import(dir, &bytes, &o, &i).unwrap_or_else(|e| die(&e));
    let name = i.name.strip_suffix(".png").unwrap_or(i.name);
    println!("art/{name}.png  {}x{}  색 {}  (칸 {:.2}, 맞음 {:.0}%{})", img.w, img.h, r.palette.len(), r.cell, r.fit * 100.0, r.key.map_or(String::new(), |k| format!(", 배경 #{:02x}{:02x}{:02x} 지움", k[0], k[1], k[2])));
    if r.fit < 0.85 {
        println!("    칸 안의 색이 고르지 않습니다. 원래 도트 그림이 아니거나 칸 크기를 잘못 찾았습니다. 결과를 보고, 틀렸으면 --cell 로 정하세요.");
    }
    println!("    sprite 이름 = \"{name}.png\"");
}

fn new(a: &Args) {
    let Some(name) = a.pos.first() else { die("moru new <폴더>") };
    let dir = Path::new(name);
    if dir.exists() && dir.read_dir().is_ok_and(|mut d| d.next().is_some()) {
        die(&format!("{name} 이(가) 비어 있지 않습니다"));
    }
    let files = [
        ("src/game.moru", include_str!("../template/src/game.moru")),
        ("spec/spec.moru", include_str!("../template/spec/spec.moru")),
        ("AGENTS.md", include_str!("../template/AGENTS.md")),
        ("CLAUDE.md", include_str!("../template/CLAUDE.md")),
        (".gitignore", include_str!("../template/gitignore")),
        (".claude/settings.json", include_str!("../template/.claude/settings.json")),
        (".claude/skills/moru/SKILL.md", include_str!("../skill/SKILL.md")),
        (".claude/skills/moru/LANGUAGE.md", include_str!("../docs/LANGUAGE.md")),
    ];
    for (f, text) in files {
        let path = dir.join(f);
        let done = std::fs::create_dir_all(path.parent().unwrap()).and_then(|_| std::fs::write(&path, text));
        done.unwrap_or_else(|e| die(&format!("{}: {e}", path.display())));
    }
    // 승인된 명세가 언제 어떻게 바뀌었는지 남도록 저장소로 시작한다. git이 없거나 이미 저장소 안이면 그대로 둔다
    let git = |args: &[&str]| std::process::Command::new("git").args(args).current_dir(dir).output().is_ok_and(|o| o.status.success());
    let repo = !git(&["rev-parse", "--is-inside-work-tree"]) && git(&["init", "-q"]);
    println!("{name} 을(를) 만들었습니다{}. 지금은 견본 게임이 들어 있습니다.\n", if repo { " (git 저장소 포함)" } else { "" });
    println!("  cd \"{name}\"\n  moru run        견본을 해 본다\n  claude          만들고 싶은 게임을 말한다. 견본은 새 게임으로 바뀐다");
}

fn accept(a: &Args) {
    // AI가 도구로 실행하면 표준 입력이 단말이 아니다. 자물쇠는 아니지만 실수로 승인하는 일은 막는다
    if !std::io::IsTerminal::is_terminal(&std::io::stdin()) {
        die("승인은 사람이 터미널 창에서 직접 `moru accept` 를 실행해야 합니다.");
    }
    let p = open(a);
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
    let mut s = String::new();
    let _ = std::io::stdin().read_line(&mut s);
    if s.trim() != "y" {
        die("승인하지 않았습니다.");
    }
    p.accept().unwrap_or_else(|e| die(&e));
    println!("승인했습니다 (spec.lock).");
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

/// "score=40, mode=Over, board[3]=1" → (메모리 자리, 값, 이름)
fn places(p: &ir::Program, s: &str) -> Vec<(usize, i64, String)> {
    let one = |x: &str| -> Result<(usize, i64, String), String> {
        let (k, v) = x.split_once('=').ok_or(format!("`{x}`: `이름=값` 꼴이어야 함"))?;
        let (k, v) = (k.trim(), v.trim());
        let (name, i) = match k.strip_suffix(']').and_then(|k| k.split_once('[')) {
            Some((n, i)) => (n.trim(), Some(i.trim().parse::<usize>().map_err(|_| format!("`{k}`: 첨자는 수여야 함"))?)),
            None => (k, None),
        };
        let (at, ty) = match (p.states.iter().position(|d| d.name == name), p.arrays.iter().position(|d| !d.konst && d.name == name), i) {
            (Some(n), _, None) => (code::STATE as usize + n, p.states[n].ty),
            (_, Some(n), Some(i)) if i < p.arrays[n].init.len() => {
                let before: usize = p.arrays[..n].iter().filter(|d| !d.konst).map(|d| d.init.len()).sum();
                (code::STATE as usize + p.states.len() + before + i, p.arrays[n].ty)
            }
            _ => return Err(format!("`{k}`: 그런 state 나 array 의 칸이 없음")),
        };
        let n = match ty.kind {
            ir::Kind::Bool => ["false", "true"].iter().position(|x| *x == v).map(|x| x as i64),
            ir::Kind::Enum(e) => p.enums[e].variants.iter().position(|x| x == v.rsplit('.').next().unwrap()).map(|x| x as i64),
            _ => v.parse().ok().filter(|n| (ty.lo..=ty.hi).contains(n)),
        };
        Ok((at, n.ok_or(format!("`{k}` 에 `{v}` 을(를) 넣을 수 없음 (범위나 이름이 맞지 않음)"))?, name.to_string()))
    };
    s.split(',').map(|x| one(x).unwrap_or_else(|e| die(&e))).collect()
}

fn simulate(a: &Args, shot: bool) {
    let p = open(a);
    let c = code::compile(&p.p, true);
    let mut t = match a.get("replay") {
        Some(g) => p.trace(g).unwrap_or_else(|| die(&format!("proof/{g}.trace 가 없습니다"))),
        None => sim::Trace::parse(a.num("seed", 1), a.get("input").unwrap_or("")).unwrap_or_else(|e| die(&e)),
    };
    if let Some(n) = a.get("tick") {
        let n: u32 = n.parse().unwrap_or_else(|_| die("--tick 에는 숫자가 필요합니다"));
        let last = t.runs.last().map_or(vm::Input::default(), |r| vm::Input { keys: 0, ..r.0 });
        let have = t.len();
        if have < n {
            t.push(last, n - have);
        }
        let all: Vec<_> = t.inputs().take(n as usize).collect();
        t.runs.clear();
        all.into_iter().for_each(|i| t.push(i, 1));
    }
    let mut m = vm::Vm::new(&c, t.seed, true);
    if let Some(s) = a.get("save") {
        for (at, v, name) in places(&p.p, s) {
            if !p.p.states.iter().any(|d| d.saved && d.name == name) {
                die(&format!("`{name}` 은(는) save 에 있는 값이 아님"));
            }
            m.load(&[(name, v)]);
            debug_assert_eq!(m.mem[at], v);
        }
    }
    let mut bad = m.begin().err();
    if let Some(s) = a.get("set") {
        places(&p.p, s).into_iter().for_each(|(at, v, _)| m.mem[at] = v);
    }
    let mut n = 0;
    for i in t.inputs() {
        if bad.is_some() {
            break;
        }
        bad = m.tick(i).err();
        n += 1;
    }
    let mut out = json!({ "tick": n, "music": m.music.map(|i| &c.musics[i as usize].name), "state": sim::dump(&p.p, &c, &m.mem) });
    if let Some(v) = &bad {
        out["violation"] = json!({ "code": v.code, "what": v.what, "unit": v.unit, "at": p.src.at(v.loc) });
    }
    if shot {
        let mut cv = render::Canvas::new(c.w, c.h);
        let _ = m.draw(&mut cv);
        let file = a.get("o").unwrap_or("shot.png");
        std::fs::write(file, cv.png(2)).unwrap_or_else(|e| die(&format!("{file}: {e}")));
        out["image"] = file.into();
    }
    println!("{}", serde_json::to_string_pretty(&out).unwrap());
    exit(bad.is_some() as i32);
}

// ── 배포판: 실행기 뒤에 바이트코드를 붙인 파일 하나 ──

const MAGIC: &[u8; 8] = b"MORUGAME";

fn payload() -> Option<code::Code> {
    unpack(&std::fs::read(std::env::current_exe().ok()?).ok()?)
}

fn unpack(b: &[u8]) -> Option<code::Code> {
    let rest = b.strip_suffix(MAGIC)?;
    let (rest, len) = rest.split_at(rest.len() - 8);
    let len = u64::from_le_bytes(len.try_into().unwrap()) as usize;
    serde_json::from_slice(&rest[rest.len() - len..]).ok()
}

fn pack(mut exe: Vec<u8>, code: &code::Code) -> Vec<u8> {
    // 콘솔 창이 뜨지 않도록 PE 서브시스템을 GUI(2)로 바꾼다
    if exe.starts_with(b"MZ") {
        let pe = u32::from_le_bytes(exe[0x3c..0x40].try_into().unwrap()) as usize;
        exe[pe + 4 + 20 + 68] = 2;
    }
    let code = serde_json::to_vec(code).unwrap();
    exe.extend(&code);
    exe.extend((code.len() as u64).to_le_bytes());
    exe.extend(MAGIC);
    exe
}

fn build(a: &Args) {
    let p = open(a);
    let v = project::verify(&p, Level::Full);
    v.save(&p);
    if !v.ok() {
        print!("{}", v.text(&p.p));
        die("\n검수를 통과하지 않은 게임은 배포판을 만들지 않습니다.");
    }
    if v.locked != "승인됨" {
        v.changes.iter().for_each(|c| println!("  {c}"));
        die(&format!("명세가 {} 상태입니다. 사람이 `moru contract` 로 확인하고 `moru accept` 를 실행해야 합니다.", v.locked));
    }
    let exe = pack(std::fs::read(std::env::current_exe().unwrap()).unwrap(), &code::compile(&p.p, false));
    let name = a.get("o").map_or_else(|| p.dir.join("game.exe"), PathBuf::from);
    std::fs::write(&name, exe).unwrap_or_else(|e| die(&format!("{}: {e}", name.display())));
    println!("{} ({}) — 증명 {}/{}", name.display(), v.status, v.proved(), v.obls.len());
}
