//! 결과물 대장의 시험. 셈(해시, 의존, 상태)은 글만으로, 적고 승인하는 것은 진짜 폴더에서 본다.
//!
//! 셈이 맞는지는 아무렇게나 고치고 되돌리기를 되풀이하며, 바뀐 것만 다시 셈한 것이 처음부터 셈한 것과 늘 같은지로 본다.

use moru::ledger::{self, Entry, Ledger, Yes};
use moru::project::{self, Project};
use moru::registry::{self, settle, Ask, Found, Input, Is, Reached, Shelf};
use moru::sha::sha256;
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

const GAME: &str = "game \"대장\" { screen 32 32 }
const SPEED = 2
const COLD = 5
palette { a: #102030, b: #405060, c: #708090 }
state { x: int[0 to 31] = 0  heat: int[0 to 9] = 0 }
map cave { \"#..#\" \"....\" }
sprite rock { \"ab\" \"ba\" }
sprite leaf { \"cc\" }
sprite hero = \"hero.png\"
sound pick { preset: Pickup }
music theme { tempo: 90, triangle: \"C4 - E4 -\" }
fn step(v: int[0 to 31]) -> int[0 to 31] = min(v + SPEED, 31)
tiles walls = cave size 8 { '#' = rock }
system walk writes x { if held(Key.Right) { x = step(x) } }
system cool writes heat { heat = clamp(COLD - 1, 0, 9)  if cave[0, 0] == '#' { play pick } }
tick { walk cool }
draw { background(#000000) tiles(walls) image(hero, x, 8) image(leaf, 0, 0) }";

fn input(src: &str) -> Input {
    let sources = BTreeMap::from([("src/game.moru".to_string(), src.to_string())]);
    let files = BTreeMap::from([("art/hero.png".to_string(), sha256(b"hero")), ("design/game.md".into(), sha256(b"gdd")), ("proof/play/a.trace".into(), sha256(b"a"))]);
    Input { sources, files, spec: Some((sha256(b"spec"), false)), refused: BTreeMap::new() }
}

fn shelf(src: &str) -> Shelf {
    Shelf::new(input(src), Ledger::new()).unwrap()
}

/// 두 소스 사이에서 해시가 달라진 것들
fn changed(a: &str, b: &str) -> Vec<String> {
    let (a, b) = (shelf(a), shelf(b));
    let all: BTreeSet<&String> = a.things.keys().chain(b.things.keys()).collect();
    all.into_iter().filter(|n| a.things.get(*n).map(|t| &t.hash) != b.things.get(*n).map(|t| &t.hash)).cloned().collect()
}

fn needs(s: &Shelf, n: &str) -> Vec<String> {
    s.things[n].needs.iter().cloned().collect()
}

#[test]
fn declarations_are_artifacts_with_needs_found_by_the_compiler() {
    let s = shelf(GAME);
    let kinds: Vec<_> = s.things.iter().map(|(n, t)| (n.as_str(), t.kind)).collect();
    let want = [
        ("art/hero.png", "sprite"),
        ("design/game.md", "gdd"),
        ("draw", "vfx"),
        ("game", "code"),
        ("map cave", "map"),
        ("music theme", "music"),
        ("palette", "palette"),
        ("proof/play/a.trace", "playtest"),
        ("sound pick", "sound"),
        ("spec", "spec"),
        ("sprite leaf", "sprite"),
        ("sprite rock", "sprite"),
        ("system cool", "code"),
        ("system walk", "code"),
        ("tick", "code"),
        ("tiles walls", "tileset"),
    ];
    assert_eq!(kinds, want);
    assert_eq!(needs(&s, "sprite rock"), ["palette"]);
    assert_eq!(needs(&s, "tiles walls"), ["map cave", "sprite rock"]);
    assert_eq!(needs(&s, "system cool"), ["map cave", "sound pick"]);
    assert_eq!(needs(&s, "tick"), ["system cool", "system walk"]);
    // 파일을 가리키는 스프라이트는 거쳐 갈 뿐이다
    assert_eq!(needs(&s, "draw"), ["art/hero.png", "game", "sprite leaf", "tiles walls"]);
    // 작은 선언은 내용에 들어간다. fn 이 쓰는 상수까지
    assert_eq!(s.things["system walk"].with.keys().collect::<Vec<_>>(), ["const SPEED", "fn step", "state x"]);
    assert_eq!(s.things["system walk"].lines, Some((14, 14)));
    assert!(!needs(&s, "proof/play/a.trace").contains(&"draw".to_string()) && needs(&s, "proof/play/a.trace").contains(&"system walk".to_string()));
}

#[test]
fn only_real_changes_change_the_hash() {
    // 공백, 줄바꿈, 주석, 순서, 파일을 나누는 것은 내용이 아니다
    assert!(changed(GAME, &GAME.replace("system", "// 설명\n\n   system").replace(" + ", "  +\n ")).is_empty());
    let (head, tail) = GAME.split_once("map cave").unwrap();
    let mut two = input(head);
    two.sources.insert("src/level.moru".into(), format!("map cave{tail}"));
    let (one, two) = (shelf(GAME), Shelf::new(two, Ledger::new()).unwrap());
    assert!(one.things.iter().all(|(n, t)| two.things[n].hash == t.hash && two.things[n].needs == t.needs));
    // 상수를 고치면 그것을 쓰는 것만
    assert_eq!(changed(GAME, &GAME.replace("SPEED = 2", "SPEED = 3")), ["system walk"]);
    assert_eq!(changed(GAME, &GAME.replace("COLD = 5", "COLD = 6")), ["system cool"]);
    assert_eq!(changed(GAME, &GAME.replace("heat: int[0 to 9] = 0", "heat: int[0 to 9] = 1")), ["system cool"]);
    // 보이는 색이 달라진 그림만. 다른 그림은 팔레트에 기댈 뿐이다
    assert_eq!(changed(GAME, &GAME.replace("#708090", "#708091")), ["palette", "sprite leaf"]);
    assert_eq!(changed(GAME, &GAME.replace("\"....\"", "\"...#\"")), ["map cave"]);
    assert_eq!(changed(GAME, &GAME.replace("tempo: 90", "tempo: 91")), ["music theme"]);
    assert_eq!(changed(GAME, &GAME.replace("Pickup", "Laser")), ["sound pick"]);
    assert_eq!(changed(GAME, &GAME.replace("min(v + SPEED, 31)", "max(v + SPEED, 31)")), ["system walk"]);
    // 이름을 바꾸면 새 결과물이다
    assert_eq!(changed(GAME, &GAME.replace("theme", "night")), ["music night", "music theme"]);
}

/// 모두 검수를 통과했다고 치고 적는다
fn pass(input: &Input, l: &mut Ledger) {
    let s = Shelf::new(input.clone(), l.clone()).unwrap();
    let found: Found = s.things.keys().map(|n| (n.clone(), Ok(()))).collect();
    settle(&s, l, &found, &Reached::new(), None);
}

fn approve(l: &mut Ledger, n: &str) {
    let e = l.get_mut(n).unwrap();
    e.approved.push(Yes { hash: e.hash.clone(), version: Some(e.version), at: "2026-12-29T00:00:00Z".into(), via: "terminal".into(), after: 0, files: BTreeMap::new() });
}

fn is(input: &Input, l: &Ledger, n: &str) -> (Is, Vec<String>) {
    let s = Shelf::new(input.clone(), l.clone()).unwrap();
    (s.states[n].is, s.states[n].stale.clone())
}

#[test]
fn a_change_spreads_one_step_and_stops_where_nothing_changed() {
    let (mut l, a) = (Ledger::new(), input(GAME));
    assert_eq!(is(&a, &l, "sprite rock"), (Is::Changed, vec![]));
    pass(&a, &mut l);
    assert!(l.values().all(|e| e.version == 1 && e.checked.as_ref() == Some(&e.hash)));
    assert_eq!((is(&a, &l, "system walk").0, is(&a, &l, "sprite rock").0), (Is::Good, Is::ApprovalRequired));
    for n in ["palette", "sprite rock", "sprite leaf", "tiles walls", "map cave"] {
        approve(&mut l, n);
        assert_eq!(is(&a, &l, n), (Is::Good, vec![]), "{n}");
    }
    // 다시 검수해도 버전은 그대로다
    let before = l.clone();
    pass(&a, &mut l);
    assert_eq!(l, before);

    // palette → rock, leaf → tiles walls
    let b = input(&GAME.replace("#708090", "#708091"));
    assert_eq!(is(&b, &l, "palette").0, Is::Changed);
    assert_eq!(is(&b, &l, "sprite rock"), (Is::Stale, vec!["palette".to_string()]));
    assert_eq!(is(&b, &l, "tiles walls"), (Is::Good, vec![]), "한 단계만 퍼진다");
    pass(&b, &mut l);
    // rock 은 그 색을 쓰지 않으므로 내용이 그대로다. 버전도 승인도 그대로이고 거기서 멈춘다
    assert_eq!((l["sprite rock"].version, l["sprite rock"].needs["palette"], is(&b, &l, "sprite rock").0), (1, 2, Is::Good));
    assert_eq!(is(&b, &l, "tiles walls"), (Is::Good, vec![]));
    // leaf 는 보이는 것이 바뀌었으므로 다시 승인받는다. 그것을 쓰는 draw 는 이번에 함께 확인되었다
    assert_eq!((l["sprite leaf"].version, is(&b, &l, "sprite leaf").0), (2, Is::ApprovalRequired));
    assert_eq!(l["draw"].needs["sprite leaf"], 2);

    // 되돌리면 새 버전이지만 옛 승인이 살아난다
    pass(&a, &mut l);
    assert_eq!((l["sprite leaf"].version, is(&a, &l, "sprite leaf").0, is(&a, &l, "palette").0), (3, Is::Good, Is::Good));
    assert_eq!(l["sprite leaf"].approved.len(), 1, "승인을 겹쳐 적지 않는다");
}

#[test]
fn failing_and_changed_sounds_wait_for_the_right_one() {
    let (mut l, a) = (Ledger::new(), input(GAME));
    pass(&a, &mut l);
    let s = Shelf::new(a.clone(), l.clone()).unwrap();
    settle(&s, &mut l, &Found::from([("map cave".to_string(), Err("깨짐".into()))]), &Reached::new(), None);
    assert_eq!(is(&a, &l, "map cave").0, Is::Unchecked);
    // 만든 이는 내용이 바뀐 것에만 적힌다
    let b = input(&GAME.replace("Pickup", "Laser"));
    let s = Shelf::new(b.clone(), l.clone()).unwrap();
    settle(&s, &mut l, &Found::new(), &Reached::new(), Some(serde_json::json!({ "agent": "composer", "task": 3 })));
    assert_eq!((l["sound pick"].by.as_ref().unwrap()["agent"].as_str(), l["music theme"].by.as_ref()), (Some("composer"), None));
    assert_eq!(is(&b, &l, "sound pick").0, Is::Unchecked);
}

struct Rng(u64);
impl Rng {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % n as u64) as usize
    }
}

/// 아무렇게나 고치고, 옮기고, 지우고, 되돌리고, 적고, 승인하면서: 바뀐 것만 셈한 것 = 처음부터 셈한 것
#[test]
fn updating_equals_starting_over() {
    let parts: Vec<Vec<&str>> = vec![
        vec!["const SPEED = 2", "const SPEED = 3", "const SPEED = COLD", "// 없음"],
        vec!["const COLD = 5", "const COLD = 6"],
        vec!["palette { a: #102030, b: #405060 }", "palette { a: #102030, b: #405061 }", "palette { b: #405060 }", ""],
        vec!["map cave { \"#..#\" }", "map cave { \"#.##\" }", "map  cave {\n \"#..#\" } // 말", ""],
        vec!["sprite rock { \"ab\" }", "sprite rock { \"bb\" }", "sprite rock = \"hero.png\"", "sprite rock = \"new.png\"", ""],
        vec!["sprite hero = \"hero.png\"", "sprite hero { \"a\" }", ""],
        vec!["anim run { go = [rock, hero] every 4 }", "anim run { go = \"hero.png\" cut (0, 0, 8, 8) frames 2 every 4 }", "anim run { go = [hero] every 5 }", ""],
        vec!["sound pick { preset: Pickup }", "sound pick { freq: COLD * 100 }", "sound pick { freq: SPEED }", ""],
        vec!["fn step(v: int[0 to 9]) -> int[0 to 9] = v + SPEED", "fn step(v: int[0 to 9]) -> int[0 to 9] = v + COLD", "fn step(v: int[0 to 9]) -> int[0 to 9] = back(v)", ""],
        vec!["fn back(v: int[0 to 9]) -> int[0 to 9] = v - 1", "fn back(v: int[0 to 9]) -> int[0 to 9] = step(v)", "system back writes x { x = 0 }", ""],
        vec!["state { x: int[0 to 9] = 0  y: run = run.go }", "state { x: int[0 to COLD] = 0  y: run = run.go }", "state { y: run = run.go }", "save { x: int[0 to 9] = 0 }"],
        vec!["system walk writes x { x = step(x) }", "system walk writes x { x = step(x) play pick }", "system walk writes x { if cave[0, 0] == '#' { x = 1 } }", "// system walk"],
        vec!["tick { walk back }", "tick { walk }", "tick { }"],
        vec!["draw { image(rock, x, 0) }", "draw { image(y, 0, 0) image(hero, 0, 0) }", "draw { }"],
    ];
    let files = ["art/hero.png", "art/new.png", "design/palette.json", "design/art.md", "proof/play/a.trace", "proof/play/b.trace"];
    let mut compared = 0;
    for seed in 1..=60u64 {
        let mut r = Rng(seed * 0x9E37_79B9_7F4A_7C15);
        // 조각마다: 몇 번째 꼴이고 어느 파일에 있는가
        let mut at: Vec<(usize, usize)> = parts.iter().map(|_| (0, 0)).collect();
        let mut now = Input { spec: Some((sha256(b"0"), false)), ..Input::default() };
        let (mut l, mut fast, mut past) = (Ledger::new(), Shelf::default(), vec![]);
        for _ in 0..120 {
            for _ in 0..=r.below(2) {
                match r.below(12) {
                    0..=5 => {
                        let i = r.below(parts.len());
                        at[i] = (r.below(parts[i].len()), r.below(3));
                    }
                    6 | 7 => {
                        let f = files[r.below(files.len())].to_string();
                        if r.below(3) == 0 {
                            now.files.remove(&f);
                        } else {
                            now.files.insert(f, sha256(&[r.below(3) as u8]));
                        }
                    }
                    8 => now.spec = Some((sha256(&[r.below(2) as u8]), r.below(2) == 0)),
                    9 if !past.is_empty() => (at, now) = Vec::swap_remove(&mut past, 0),
                    10 => {
                        // 검수: 어떤 것은 통과하고 어떤 것은 떨어지고 어떤 것은 보지 않는다
                        let s = Shelf::new(now.clone(), l.clone()).unwrap();
                        let found = s.things.keys().filter_map(|n| Some((n.clone(), [Some(Ok(())), Some(Ok(())), Some(Err("x".into())), None][r.below(4)].clone()?))).collect();
                        settle(&s, &mut l, &found, &Reached::new(), None);
                    }
                    _ => {
                        let names: Vec<String> = l.keys().cloned().collect();
                        if !names.is_empty() {
                            approve(&mut l, &names[r.below(names.len())]);
                        }
                    }
                }
            }
            now.sources = (0..3)
                .map(|f| (format!("src/{f}.moru"), parts.iter().zip(&at).filter(|(_, a)| a.1 == f).map(|(p, a)| p[a.0]).collect::<Vec<_>>().join("\n")))
                .filter(|s| r.below(9) > 0 || !s.1.is_empty())
                .collect();
            if r.below(6) == 0 {
                past.push((at.clone(), now.clone()));
            }
            fast.update(now.clone(), l.clone()).unwrap();
            let whole = Shelf::new(now.clone(), l.clone()).unwrap();
            assert_eq!(fast.things, whole.things, "씨앗 {seed}");
            assert_eq!(fast.states, whole.states, "씨앗 {seed}");
            compared += whole.states.len();
        }
    }
    println!("견준 상태 {compared}");
    assert!(compared > 50_000);
}

/// 소스에서 셈한 의존은 돌지 않지만, 돌더라도 멈추지 않고 드러난다
#[test]
fn a_ring_is_found_and_never_good() {
    let src = "map a { \".\" }\nsystem one writes x { x = two }\nsystem two writes x { x = one }\nsystem out writes x { x = one }\ntick { out }";
    let (mut l, i) = (Ledger::new(), input(src));
    pass(&i, &mut l);
    let s = Shelf::new(i.clone(), l.clone()).unwrap();
    assert_eq!((s.states["system one"].is, s.states["system two"].ring.len(), s.states["system out"].is), (Is::Stale, 2, Is::Good));
    // 고리가 풀리면 바뀐 것만 셈해도 풀린다
    let mut fast = s;
    let j = input(&src.replace("{ x = one }\nsystem out", "{ x = 1 }\nsystem out"));
    fast.update(j.clone(), l.clone()).unwrap();
    assert_eq!(fast.states, Shelf::new(j, l).unwrap().states);
    assert!(fast.states.values().all(|s| s.ring.is_empty()));
}

// ---- 진짜 폴더에서

struct Temp(PathBuf);
impl Temp {
    fn new(tag: &str) -> Temp {
        let t = Temp(std::env::temp_dir().join(format!("moru-registry-{tag}-{}", std::process::id())));
        let _ = std::fs::remove_dir_all(&t.0);
        t.put("src/game.moru", GAME.as_bytes());
        t.put("spec/spec.moru", b"intent STAY \"in\"\nrule inside for STAY: always x <= 31\ngoal warm for STAY: reach x >= 10 within 60");
        t.paint(&[[16, 32, 48, 255], [64, 80, 96, 255]]);
        t
    }
    fn put(&self, path: &str, bytes: &[u8]) {
        std::fs::create_dir_all(self.0.join(path).parent().unwrap()).unwrap();
        std::fs::write(self.0.join(path), bytes).unwrap();
    }
    fn paint(&self, px: &[[u8; 4]]) {
        self.put("art/hero.png", &moru::picture::write(&moru::snap::Img { w: px.len(), h: 1, px: px.to_vec() }));
    }
    fn open(&self) -> Project {
        project::open(&self.0).unwrap().unwrap_or_else(|e| panic!("{}", project::diags(&e)))
    }
    fn check(&self, full: bool) -> (Shelf, Found) {
        registry::record(&self.open(), Some(full), None).unwrap()
    }
    fn shelf(&self) -> Shelf {
        let f = moru::fence::Fence::new(&self.0).unwrap();
        Shelf::new(Input::of(&self.open()).unwrap(), ledger::read(&f).unwrap().unwrap_or_default()).unwrap()
    }
    fn ask(&self, n: &str) -> Ask {
        Ask::of(&self.open(), &self.shelf(), n).unwrap()
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn pictures_are_checked_against_the_palette_file() {
    let t = Temp::new("palette");
    let (s, found) = t.check(true);
    assert!(s.begun() && found["art/hero.png"] == Ok(()) && s.things["art/hero.png"].needs.is_empty());
    assert_eq!(s.things["art/hero.png"].hash, sha256(&std::fs::read(t.0.join("art/hero.png")).unwrap()), "파일은 바이트로");
    t.put("design/palette.json", br##"{ "night": ["#102030", "#405060"], "stone": "#708090" }"##);
    let (s, found) = t.check(true);
    assert!(found.values().all(|r| r.is_ok()), "{found:?}");
    assert_eq!((needs(&s, "art/hero.png"), needs(&s, "palette")), (vec!["design/palette.json".to_string()], vec!["design/palette.json".to_string()]));
    t.put("design/palette.json", br##"["#102030", "#708090"]"##);
    assert_eq!(t.shelf().states["art/hero.png"].stale, ["design/palette.json"]);
    let (s, found) = t.check(true);
    assert_eq!(found["art/hero.png"], Err("design/palette.json 에 없는 색 1가지".into()));
    assert!(found["palette"].is_err() && !s.states["art/hero.png"].checked && s.states["sprite leaf"].checked);
    for bad in ["{}", "[", "[\"red\"]"] {
        t.put("design/palette.json", bad.as_bytes());
        assert!(t.check(true).1["design/palette.json"].is_err(), "{bad}");
    }
}

#[test]
fn playtests_are_replayed_and_must_still_arrive() {
    let t = Temp::new("replay");
    t.put("proof/play/far.trace", b"seed 1\nRight*20\n");
    let (s, found) = t.check(true);
    assert_eq!(found["proof/play/far.trace"], Ok(()));
    assert_eq!(s.entry("proof/play/far.trace").unwrap().reached, ["warm"]);
    // 느려지면 같은 입력으로 닿지 못한다
    t.put("src/game.moru", GAME.replace("v + SPEED", "v + SPEED / 2 * 0").as_bytes());
    let (s, found) = t.check(true);
    assert_eq!(found["proof/play/far.trace"], Err("전에 닿던 목표에 닿지 못함: warm".into()));
    assert_eq!(s.states["proof/play/far.trace"].is, Is::Unchecked);
    // 기록을 새로 하면 새로 센다
    t.put("proof/play/far.trace", b"seed 1\nRight*21\n");
    assert_eq!(t.check(true).1["proof/play/far.trace"], Ok(()));
    t.put("proof/play/far.trace", "seed 1\nJump*3\n".as_bytes());
    assert!(t.check(true).1["proof/play/far.trace"].is_err());
    // moru check 를 하지 않았으면 다시 돌리지도 않는다
    assert!(!registry::record(&t.open(), None, None).unwrap().1.contains_key("proof/play/far.trace"));
}

/// 결과물 하나의 승인: 검수를 통과한, 보인 그대로의 내용만. 옛 내용으로 돌아가면 살아난다
#[test]
fn one_artifact_is_approved_at_a_time() {
    let t = Temp::new("one");
    assert!(t.ask("map cave").why[0].contains("아직 쓰지 않습니다"));
    t.check(false);
    assert!(t.ask("map cave").why[0].contains("통과하지 못했습니다"));
    t.check(true);
    assert!(t.ask("system walk").why[0].contains("필요하지 않은 종류"));
    assert!(Ask::of(&t.open(), &t.shelf(), "없는 것").is_err() && Ask::of(&t.open(), &t.shelf(), "spec").is_err());
    let ask = t.ask("map cave");
    ask.accept("terminal").unwrap();
    let s = t.shelf();
    assert_eq!((s.states["map cave"].is, s.yes("map cave").unwrap().version), (Is::Good, Some(1)));
    let approved = s.states.iter().filter(|s| s.1.approved == Some(true)).count();
    assert_eq!(approved, 1, "다른 것까지 승인됨");
    // 같은 창으로 두 번 승인해도 이력은 하나다
    assert!(ask.accept("terminal").unwrap_err().contains("이미 승인된"));
    assert_eq!(t.shelf().entry("map cave").unwrap().approved.len(), 1);

    // 묻는 사이에 바뀌면 적지 않는다. 상관없는 것이 바뀐 것은 괜찮다
    let ask = t.ask("sound pick");
    t.put("src/game.moru", GAME.replace("Pickup", "Laser").as_bytes());
    assert!(ask.accept("studio").unwrap_err().contains("바뀜"));
    t.put("src/game.moru", GAME.replace("tempo: 90", "tempo: 99").as_bytes());
    ask.accept("studio").unwrap();
    assert!(t.ask("music theme").why[0].contains("검수하지 않았습니다"));

    // 바꾸고, 승인받고, 되돌린다
    let new = GAME.replace("\"....\"", "\"..#.\"");
    t.put("src/game.moru", new.as_bytes());
    assert_eq!(t.shelf().states["map cave"].is, Is::Changed);
    t.check(true);
    assert_eq!(t.shelf().states["map cave"].is, Is::ApprovalRequired);
    t.put("src/game.moru", GAME.as_bytes());
    let (s, _) = t.check(true);
    assert_eq!((s.states["map cave"].is, s.entry("map cave").unwrap().version, s.entry("map cave").unwrap().approved.len()), (Is::Good, 3, 1));
    // 명세의 승인은 여전히 spec.lock 이 정한다
    assert_eq!(s.states["spec"].approved, Some(false));
    moru::approval::Proposal::of(t.open()).unwrap().accept("terminal").unwrap();
    assert_eq!(t.shelf().states["spec"].is, Is::Good);
}

#[test]
fn a_ledger_keeps_only_what_is_needed() {
    let e = Entry { kind: "map".into(), version: 1, hash: "sha256:0".into(), ..Entry::default() };
    assert_eq!(serde_json::to_string(&e).unwrap(), r#"{"kind":"map","hash":"sha256:0","version":1}"#);
}
