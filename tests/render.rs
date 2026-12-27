//! 렌더링과 애니메이션의 회귀 시험: 정렬, 카메라, 타일, 애니메이션, 효과.
//!
//! 답은 엔진과 다른 방법으로 계산한다. 엔진은 줄을 세워 차례로 칠하고, 여기서는 점마다 맨 위에 올 것을 직접 고른다.
//! 게임 소스는 시험이 만들어 임시 폴더에서 켠다.

mod common;
use common::*;
use moru::project::{self, Level};
use moru::render::Canvas;
use moru::session::Session;
use moru::sim::{Rng, Trace};
use moru::watch::{self, Qa};

const SCREEN: (i64, i64) = (96, 64);

/// 정렬할 네모 하나: x, y, w, h, 층, 깊이
type Block = [i64; 6];

fn blocks(r: &mut Rng, n: usize) -> Vec<Block> {
    let mut near = |lo: i64, hi: i64| lo + r.below((hi - lo + 1) as u64) as i64;
    // 깊이는 좁은 범위에서 뽑아 같은 값이 많게 한다. 자리는 화면 밖까지
    (0..n).map(|_| [near(-20, 100), near(-20, 70), near(0, 24), near(0, 24), near(-1, 1), near(-3, 3)]).collect()
}

/// 점마다 (층, 깊이, 순서) 가 가장 큰 것의 번호 + 1
fn on_top(v: &[(Block, (i64, i64))], from: (i64, i64)) -> Vec<u32> {
    let (w, h) = SCREEN;
    let covers = |b: &Block, x: i64, y: i64| x >= b[0] && y >= b[1] && x < b[0] + b[2] && y < b[1] + b[3];
    (0..w * h)
        .map(|i| {
            let (x, y) = (i % w + from.0, i / w + from.1);
            v.iter().enumerate().filter(|(_, (b, _))| covers(b, x, y)).max_by_key(|(n, (_, k))| (k.0, k.1, *n)).map_or(0, |(n, _)| n as u32 + 1)
        })
        .collect()
}

/// 네모들을 표로 가진 게임. draw 는 부르는 쪽이 쓴다
fn table(v: &[Block], rest: &str) -> String {
    let col = |i: usize| list(v.iter().map(|b| b[i]));
    let n = v.len();
    let data: String = ["bx", "by", "bw", "bh", "bl", "bd"].iter().enumerate().map(|(i, k)| format!("data {k}[{n}]: int[-1000 to 1000] = {}\n", col(i))).collect();
    format!("game \"정렬\" {{ screen {} {} }}\nconst LAST = {}\n{data}{rest}", SCREEN.0, SCREEN.1, n - 1)
}

#[test]
fn sorting_matches_the_topmost_of_every_dot() {
    let mut r = Rng(7);
    for round in 0..12 {
        let v = blocks(&mut r, 40);
        // 층과 깊이를 적은 것, 깊이만, 아무것도 적지 않은 것(아래 끝이 깊이)
        for (body, key) in [
            ("layer bl[i] { depth bd[i] { DRAW } }", (|b: &Block| (b[4], b[5])) as fn(&Block) -> (i64, i64)),
            ("depth bd[i] { layer bl[i] { DRAW } }", |b| (b[4], b[5])),
            ("depth bd[i] { DRAW }", |b| (0, b[5])),
            ("DRAW", |b| (0, b[1] + b[3])),
        ] {
            let body = body.replace("DRAW", "rect(bx[i], by[i], bw[i], bh[i], i + 1)");
            let g = Game::new(&table(&v, &format!("tick {{ }}\ndraw {{ background(#000000)  sorted {{ for i in 0 to LAST {{ {body} }} }} }}")));
            let want = on_top(&v.iter().map(|b| (*b, key(b))).collect::<Vec<_>>(), (0, 0));
            assert!(g.view("").px == want, "{round}: {body}");
        }
    }
}

const TREE: &str = "sprite tree { \"GGGG\" \"GGGG\" \"GGGG\" \"GGGG\" \"GGGG\" \"GGGG\" \".UU.\" \".UU.\" }
sprite man { \"RR\" \"RR\" \"RR\" \"RR\" }
sprite foe { \"BB\" \"BB\" \"BB\" \"BB\" }";
const GREEN: u32 = 0x38b764;
const RED: u32 = 0xb13e53;
const BLUE: u32 = 0x3b5dc9;

/// 나무는 (20, 20)~(24, 28) 이고 밑동이 28 이다
#[test]
fn walking_around_a_tree() {
    let game = |first: &str, then: &str| {
        Game::new(&format!(
            "game \"나무\" {{ screen 64 64 }} {TREE} state {{ x: int[-9 to 70] = 21  y: int[-9 to 70] = 0  fx: int[-9 to 70] = 40  fy: int[-9 to 70] = 40 }} tick {{ }}
            draw {{ background(#black)  sorted {{ {first} {then} image(foe, fx, fy) }} }}"
        ))
    };
    // 소스에 적은 순서는 상관이 없다
    for g in [game("image(tree, 20, 20)", "image(man, x, y)"), game("image(man, x, y)", "image(tree, 20, 20)")] {
        // 발(y + 4)이 밑동보다 위면 가려진다
        for y in 17..=23 {
            let c = g.view(&format!("y={y}"));
            assert!((y.max(20)..(y + 4).min(26)).all(|v| at(&c, 21, v) == GREEN), "y={y} 에서는 나무 뒤");
        }
        for y in 25..=30 {
            let c = g.view(&format!("y={y}"));
            assert!((y..y + 4).all(|v| at(&c, 21, v) == RED && at(&c, 22, v) == RED), "y={y} 에서는 나무 앞");
        }
        // 두 캐릭터: 아래에 선 쪽이 앞. 나무와는 따로
        for (y, fy, top) in [(40, 42, BLUE), (42, 40, RED)] {
            assert_eq!(at(&g.view(&format!("x=41, y={y}, fx=40, fy={fy}")), 41, 43), top);
        }
        // 화면의 끝에 걸린 것도 같은 순서로 보인다
        for (x, y, fx, fy) in [(-1, -2, -1, -3), (63, 62, 63, 61), (-1, 62, -1, 61), (63, -2, 63, -3)] {
            let c = g.view(&format!("x={x}, y={y}, fx={fx}, fy={fy}"));
            assert_eq!(at(&c, x.clamp(0, 63), y.clamp(0, 63)), RED, "({x}, {y})");
        }
    }
    // 발끝의 높이가 같으면 나중에 그린 것이 위. 몇 번을 그려도 같다
    let (a, b) = (game("image(tree, 20, 20)", "image(man, x, y)"), game("image(man, x, y)", "image(tree, 20, 20)"));
    assert_eq!((at(&a.view("y=24"), 21, 25), at(&b.view("y=24"), 21, 25)), (RED, GREEN));
    let s = a.set("y=24");
    assert!((0..20).all(|_| s.frames(&[0])[0].px == a.view("y=24").px));
}

/// 원소의 자리(번호)가 같은 깊이의 순서를 정한다. 다른 원소가 사라져도 남은 것의 순서는 그대로다
#[test]
fn equal_depth_is_stable_while_others_come_and_go() {
    let g = Game::new(
        "game \"풀\" { screen 32 16 } pool ones[6] { x: int[0 to 31]  c: int[0 to 16777215] } state { t: int[0 to 9] = 0 }
        start { for i in 0 to 5 { spawn ones { x: 4 + i, c: i + 1 } else { } } }
        system s writes ones, t { t = min(t + 1, 9)  for o in ones { if o.id == 1 or o.id == 4 { if t == 3 { kill o } } } }
        tick { s } draw { background(#000000)  sorted { for o in ones { rect(o.x, 4, 8, 8, o.c) } } }",
    );
    let mut s = g.open();
    let row = |s: &Session| (0..32).map(|x| at(&s.frames(&[s.tick()])[0], x, 5)).collect::<Vec<_>>();
    assert_eq!(row(&s)[4..17], [1, 2, 3, 4, 5, 6, 6, 6, 6, 6, 6, 6, 6]);
    s.step(&Trace::parse(1, "_*3").unwrap().inputs().collect::<Vec<_>>(), None, &mut |_, _| {});
    assert_eq!(row(&s)[4..17], [1, 1, 3, 4, 4, 6, 6, 6, 6, 6, 6, 6, 6]);
}

#[test]
fn sorting_words_in_the_wrong_place() {
    let draw = |b: &str| Game::errors(&format!("game \"x\" {{ screen 32 32 }} state {{ depth: int[0 to 9] = 1  layer: int[0 to 9] = 1 }} tick {{ }} draw {{ {b} }}"));
    assert!(draw("sorted { depth depth + 1 { layer layer { rect(0, 0, 1, 1, #red) } } }").is_empty());
    for bad in ["depth 1 { }", "layer 1 { }", "sorted { sorted { } }", "sorted { background(#red) }", "sorted { depth true { } }"] {
        assert_eq!(draw(bad).len(), 1, "{bad}");
    }
    assert_eq!(Game::errors("game \"x\" { screen 32 32 } system s { sorted { } } tick { s } draw { }"), ["E019"]);
    // 이 낱말들을 이름으로 쓰던 게임은 그대로 돈다
    let g = Game::new(
        "game \"x\" { screen 32 32 } state { depth: int[0 to 9] = 1  sorted: int[0 to 9] = 0 } array layer[3]: int[0 to 9] = 0
        system s writes depth, layer, sorted { depth = 3  depth += 1  layer[1] = depth  layer[2] -= 0  sorted = 5 } tick { s } draw { rect(depth, sorted, 1, 1, #red) }",
    );
    g.proved();
}

// ── 카메라 ──

/// 세계에 흩어진 네모들을 카메라로 본다. 그리기 명령마다 하나씩
const WORLD: &str = "const W = 300 const H = 200
state { x: int[-400 to 700] = 150  y: int[-400 to 600] = 100  hurt: int[0 to 200] = 0  cut: bool = false }
sprite man { \"RR\" \"RW\" \"RR\" }
tick { go }
system go writes x, y, hurt {
  if held(Key.Right) { x = min(x + 3, 700) } if held(Key.Left) { x = max(x - 3, -400) }
  if held(Key.Down) { y = min(y + 3, 600) } if held(Key.Up) { y = max(y - 3, -400) }
  if hurt > 0 { hurt -= 1 }
}";
const SCENE: &str = "for i in 0 to 14 { for j in 0 to 9 { rect(i * 20, j * 20, 19, 19, i * 4000 + j * 90 + 77) } }
  frame(33, 41, 60, 50, #red) circle(160, 90, 17, #lime) line(10, 180, 280, 20, #white) text(120, 60, #yellow, \"가 {x}\", 2) image(man, x - 1, y - 1, x > 150)";

fn world(fields: &str, draw: &str) -> Game {
    Game::new(&format!("game \"세계\" {{ screen 96 64 }}\n{WORLD}\ncamera view {{ {fields} }}\ndraw {{ background(#black)  {draw} }}"))
}
fn camera(s: &Session) -> (i64, i64) {
    let v = s.look(&["view".into()]).unwrap();
    (v["view"]["x"].as_i64().unwrap(), v["view"]["y"].as_i64().unwrap())
}
fn go(s: &mut Session, keys: &str) {
    s.step(&Trace::parse(1, keys).unwrap().inputs().collect::<Vec<_>>(), None, &mut |_, _| {});
    assert!(s.violation().is_none(), "{:?}", s.violation());
}

/// 카메라로 본 화면은 큰 화면에 그대로 그린 세계를 오려 낸 것과 같다: 모든 그리기 명령에서
#[test]
fn the_view_is_a_cutout_of_the_world() {
    let whole = Game::new(&format!("game \"전체\" {{ screen 300 200 }}\n{WORLD}\ndraw {{ background(#black)  {SCENE} }}"));
    let g = world("follow: (x, y)  bounds: (0, 0, W, H)", &format!("in view {{ {SCENE} }}"));
    g.proved();
    let mut r = Rng(3);
    for i in 0..60 {
        let (x, y) = if i < 4 { ([-400, 700][i % 2], [-400, 600][i / 2]) } else { (r.below(300) as i64, r.below(200) as i64) };
        let set = format!("x={x}, y={y}");
        let (cx, cy) = ((x - 48).clamp(0, 300 - 96), (y - 32).clamp(0, 200 - 64));
        assert_eq!(camera(&g.set(&set)), (cx, cy), "{set}");
        let (all, seen) = (whole.view(&set), g.view(&set));
        assert!((0..96 * 64).all(|i| at(&seen, i % 96, i / 96) == at(&all, i % 96 + cx, i / 96 + cy)), "{set}");
    }
}

/// 정렬은 카메라의 자리와 상관이 없고, 카메라 밖의 것은 순서에 아무 일도 하지 않는다
#[test]
fn sorting_does_not_depend_on_the_camera() {
    let mut r = Rng(21);
    for _ in 0..6 {
        let v = blocks(&mut r, 60);
        let g = Game::new(&table(
            &v,
            "state { x: int[-99 to 199] = 0 y: int[-99 to 199] = 0 } tick { } camera view { follow: (x, y) }
             draw { background(#000000)  in view { sorted { for i in 0 to LAST { layer bl[i] { if i % 2 == 0 { rect(bx[i], by[i], bw[i], bh[i], i + 1) } else { depth bd[i] { rect(bx[i], by[i], bw[i], bh[i], i + 1) } } } } } } }",
        ));
        let keyed: Vec<_> = v.iter().enumerate().map(|(i, b)| (*b, (b[4], if i % 2 == 0 { b[1] + b[3] } else { b[5] }))).collect();
        for _ in 0..8 {
            let (x, y) = (r.below(140) as i64 - 20, r.below(100) as i64 - 20);
            assert!(g.view(&format!("x={x}, y={y}")).px == on_top(&keyed, (x - 48, y - 32)));
        }
    }
}

#[test]
fn the_camera_follows_as_told() {
    // 바로: 켠 순간부터 주인공이 한가운데
    let g = world("follow: (x, y)", "in view { }");
    let mut s = g.open();
    assert_eq!(camera(&s), (150 - 48, 100 - 32));
    go(&mut s, "Right*10, Up*5");
    assert_eq!(camera(&s), (180 - 48, 85 - 32));
    // 화면의 다른 자리에 두기, 한 축만
    assert_eq!(camera(&world("follow: (x, 32)  at: (20, 32)", "").open()), (130, 0));
    // 봐주는 네모: 폭 20이면 가운데에서 10까지는 카메라가 서 있다
    let g = world("follow: (x, y)  dead: (20, 0)", "");
    let mut s = g.open();
    go(&mut s, "Right*3");
    assert_eq!(camera(&s).0, 102);
    go(&mut s, "Right*4");
    assert_eq!(camera(&s).0, 171 - 48 - 10);
    go(&mut s, "Left*6");
    assert_eq!(camera(&s).0, 171 - 48 - 10, "반대로 돌아설 때도 20만큼 봐준다");
    go(&mut s, "Left*2");
    assert_eq!(camera(&s).0, 147 - 48 + 10);
    // 가장 빠른 걸음: 한 틱에 2
    let g = world("follow: (x, y)  speed: (2, 5)", "");
    g.proved();
    let mut s = g.open();
    go(&mut s, "Right+Down*10");
    assert_eq!(camera(&s), (102 + 20, 98), "세로는 5까지 가므로 놓치지 않는다");
    go(&mut s, "_*4");
    assert_eq!(camera(&s).0, 102 + 28);
    go(&mut s, "_*30");
    assert_eq!(camera(&s).0, 132, "따라잡으면 선다");
    go(&mut s, "Left+Up*10");
    assert_eq!(camera(&s), (132 - 20, 68), "돌아올 때도 같은 빠르기");
    // 부드럽게: 남은 거리의 1/8씩, 올림이라 끝까지 간다. 넘어가지도 되돌아오지도 않는다
    let g = world("follow: (x, y)  ease: 8", "");
    g.proved();
    let mut s = g.set("x=150, y=100");
    go(&mut s, "Right+Up*20");
    let mut last = camera(&s);
    for _ in 0..60 {
        go(&mut s, "_*1");
        let now = camera(&s);
        let left = (210 - 48 - last.0, last.1 - (40 - 32));
        assert_eq!((now.0 - last.0, last.1 - now.1), ((left.0 + 7) / 8, (left.1 + 7) / 8));
        last = now;
    }
    assert_eq!(last, (162, 8));
    // 바로 옮기기
    let g = world("follow: (x, y)  speed: 1  snap: held(Key.B)", "");
    let mut s = g.open();
    go(&mut s, "Right*20");
    assert_eq!(camera(&s).0, 122);
    go(&mut s, "B*1");
    assert_eq!(camera(&s).0, 210 - 48);
}

#[test]
fn the_camera_stays_in_bounds() {
    // 어떤 입력에도 세계의 끝을 넘지 않는다. 부드럽게 따라가는 중에도
    let g = world("follow: (x, y)  bounds: (-50, 10, 300, 90)  dead: 30  ease: 6  speed: 4", "");
    g.proved();
    let mut r = Rng(5);
    let mut s = g.open();
    for _ in 0..200 {
        let k = ["Left", "Right", "Up", "Down", "Left+Up", "Right+Down", "_"][r.below(7) as usize];
        go(&mut s, &format!("{k}*{}", 1 + r.below(40)));
        let (x, y) = camera(&s);
        assert!((-50..=250 - 96).contains(&x) && (10..=100 - 64).contains(&y), "({x}, {y})");
    }
    // 세계가 화면보다 작으면 가운데에 둔다
    assert_eq!(camera(&world("follow: (x, y)  bounds: (0, 0, 40, 30)", "").open()), (-28, -17));
}

#[test]
fn far_things_move_less() {
    let g =
        world("follow: (x, 32)", "in view by 1/2 { rect(100, 10, 4, 4, #red) }  in view by (3/2, 0) { rect(250, 30, 4, 4, #lime) }  in view { rect(150, 50, 4, 4, #white) }  rect(1, 1, 2, 2, #blue)");
    let find = |c: &Canvas, y: i64, p: u32| (0..96).find(|x| at(c, *x, y) == p);
    for x in [130, 150, 151, 170] {
        let (c, cam) = (g.view(&format!("x={x}")), x - 48);
        assert_eq!(find(&c, 11, RED), Some(100 - cam / 2));
        assert_eq!(find(&c, 31, 0xa7f070), Some(250 - cam * 3 / 2).filter(|v| *v < 96));
        assert_eq!(find(&c, 51, 0xf4f4f4), Some(150 - cam));
        assert_eq!(at(&c, 1, 1), BLUE, "묶음 밖은 화면의 좌표다");
    }
}

#[test]
fn shaking_ends_and_touches_nothing() {
    let g = world("follow: (x, y)  shake: hurt / 8", "in view { rect(150, 100, 1, 1, #red) }");
    g.proved();
    let mut s = g.set("hurt=80");
    let (mut seen, mut far) = (std::collections::BTreeSet::new(), 0);
    for t in 0..100 {
        go(&mut s, "_*1");
        // 카메라의 자리에는 흔들림이 들어가지 않는다
        assert_eq!(camera(&s), (102, 68));
        let c = &s.frames(&[s.tick()])[0];
        let p = c.px.iter().position(|p| *p == RED).unwrap() as i64;
        let (dx, dy, size) = (p % 96 - 48, p / 96 - 32, (80 - t - 1).max(0) / 8);
        assert!(dx.abs() <= size && dy.abs() <= size, "{t}: ({dx}, {dy}) > {size}");
        far = far.max(dx.abs());
        seen.insert((dx, dy));
    }
    assert!(seen.len() > 20 && far >= 7, "흔들려야 한다: {} {far}", seen.len());
    // 되감아도, 다시 켜도 같은 흔들림이다
    let end: Vec<_> = s.frames(&(0..=100).collect::<Vec<_>>()).into_iter().map(|c| c.px).collect();
    let mut again = g.set("hurt=80");
    go(&mut again, "_*100");
    s.goto(40).unwrap();
    assert!(s.frames(&[40])[0].px == end[40] && again.frames(&[40, 77]).into_iter().map(|c| c.px).eq([end[40].clone(), end[77].clone()]));
}

/// 창이 둘이면 화면도 둘이다. 서로의 자리를 넘지 않는다
#[test]
fn two_windows() {
    let with = |last: &str| {
        Game::new(&format!(
            "game \"둘\" {{ screen 96 64 }}\n{WORLD}\ncamera left {{ follow: (x, y)  window: (0, 0, 47, 64) }}\ncamera right {{ follow: (100, 100)  window: (49, 10, 47, 40) }}
            draw {{ background(#black)  in left {{ {SCENE} }}  in right {{ {SCENE} {last} }}  }}"
        ))
        .view("")
    };
    let whole = Game::new(&format!("game \"전체\" {{ screen 300 200 }}\n{WORLD}\ndraw {{ background(#black)  {SCENE} }}")).view("");
    // 둘째 창의 한가운데 (49 + 23, 10 + 20) 에 세계의 (100, 100) 이 온다. background 도 창 안만 칠한다
    let (seen, filled) = (with(""), with("background(#blue)"));
    for (x, y) in (0..96 * 64).map(|i| (i % 96, i / 96)) {
        let (a, b) = match x {
            0..47 => (at(&whole, x + 150 - 23, y + 100 - 32), None),
            49.. if (10..50).contains(&y) => (at(&whole, x + 100 - 72, y + 100 - 30), Some(BLUE)),
            _ => (0x1a1c2c, None),
        };
        assert_eq!((at(&seen, x, y), at(&filled, x, y)), (a, b.unwrap_or(a)), "({x}, {y})");
    }
}

#[test]
fn camera_words_in_the_wrong_place() {
    let with = |cam: &str, draw: &str| Game::errors(&format!("game \"x\" {{ screen 32 32 }} state {{ x: int[0 to 9] = 1 }} camera view {{ {cam} }} tick {{ }} draw {{ {draw} }}"));
    let ok = "follow: (x, 0)";
    assert!(with(ok, "in view { rect(view.x, view.y, 1, 1, #red) }").is_empty());
    for (cam, draw) in [
        ("", ""),
        ("follow: x", ""),
        ("follow: (x, 0) follow: (x, 0)", ""),
        ("follow: (x, 0) zoom: 2", ""),
        ("follow: (x, true)", ""),
        ("follow: (x, rand(0 to 3))", ""),
        ("follow: (x, 0) ease: 0", ""),
        ("follow: (x, 0) window: (0, 0, 33, 32)", ""),
        ("follow: (x, 0) snap: 3", ""),
        (ok, "in view { in view { } }"),
        (ok, "in x { }"),
        (ok, "in nowhere { }"),
        (ok, "in view by 1/0 { }"),
        (ok, "rect(view.z, 0, 1, 1, #red)"),
    ] {
        assert_eq!(with(cam, draw).len(), 1, "{cam} / {draw}: {:?}", with(cam, draw));
    }
    // 게임이 카메라의 자리를 바꿀 수 없다. 읽는 것은 된다: 마우스가 가리키는 세계의 자리
    let sys = |b: &str| Game::errors(&format!("game \"x\" {{ screen 32 32 }} state {{ x: int[0 to 999] = 1 }} camera view {{ follow: (x, 0) }} system s writes x {{ {b} }} tick {{ s }} draw {{ }}"));
    assert_eq!(sys("view.x = 3  x = 1"), ["E019"]);
    assert!(sys("x = clamp(mouse_x + view.x, 0, 999)").is_empty());
    assert_eq!(Game::errors("game \"x\" { screen 32 32 } camera view { follow: (0, 0) } fn f() -> int[0 to 9] = view.x tick { } draw { }"), ["E019"]);
}

// ── 타일 ──

/// 칸보다 큰 그림(나무), 칸만 한 그림(바위), 작은 그림(풀), 색
const TILES: &str = "sprite rock { \"GGGGG\" \"GUUUG\" \"GUWUG\" \"GGGGG\" }
sprite pine { \"..G..\" \".GGG.\" \"GGGGG\" \"GGWGG\" \"..U..\" \"..U..\" \"..U..\" }
sprite wide { \"RRRRRRRRR\" \"RWWWWWWWR\" }
sprite g0 { \"L\" } sprite g1 { \"BB\" }";
/// 위의 그림 이름, 폭, 높이
const PICS: [(&str, i64, i64); 5] = [("rock", 5, 4), ("pine", 5, 7), ("wide", 9, 2), ("g0", 1, 1), ("g1", 2, 1)];

/// w x h 맵. 백에 full 칸만 차 있다
fn map(r: &mut Rng, w: usize, h: usize, full: u64) -> String {
    let row = |r: &mut Rng| (0..w).map(|_| if r.below(100) < full { b"#Tw,"[r.below(4) as usize] as char } else { '.' }).collect::<String>();
    (0..h).map(|_| format!("\"{}\"\n", row(r))).collect()
}

/// 타일 층은 "모든 칸을 하나씩 도는 반복문" 과 같은 화면을 낸다. 맵의 크기, 칸의 모양, 카메라의 자리와 상관없이
#[test]
fn tiles_match_a_loop_over_every_cell() {
    let mut r = Rng(11);
    // 칸의 모양: 오른쪽으로 한 칸, 아래로 한 칸
    for (w, h, full, right, down) in [
        (30, 20, 70, (5, 0), (0, 4)),
        (30, 20, 100, (8, 0), (0, 3)),
        (24, 24, 60, (8, 4), (-8, 4)),
        (20, 26, 60, (7, -3), (2, 5)),
        (26, 20, 60, (-6, 2), (1, 4)),
        (64, 64, 50, (5, 0), (0, 4)),
        (128, 128, 2, (8, 4), (-8, 4)),
        (256, 256, 1, (5, 0), (0, 4)),
    ] {
        let corners = [(0, 0), right, down, (right.0 + down.0, right.1 + down.1)];
        let (l, rr) = (corners.iter().map(|c| c.0).min().unwrap(), corners.iter().map(|c| c.0).max().unwrap());
        let b = corners.iter().map(|c| c.1).max().unwrap();
        // 아래 가운데에 맞춘 자리
        let draw = |i: usize| {
            let (n, pw, ph) = PICS[i];
            format!("image({n}, i * {} + j * {} + {}, i * {} + j * {} + {})", right.0, down.0, l + (rr - l - pw).div_euclid(2), right.1, down.1, b - ph)
        };
        let head = format!(
            "game \"타일\" {{ screen 96 64 }} {TILES} map level {{ {} }} state {{ x: int[-9999 to 9999] = 0  y: int[-9999 to 9999] = 0 }} tick {{ }} camera view {{ follow: (x, y) }}",
            map(&mut r, w, h, full)
        );
        let new = Game::new(&format!(
            "{head} tiles ground = level right ({}, {}) down ({}, {}) {{ '#' = rock 'T' = pine 'w' = wide ',' = [g0, g1] }} draw {{ background(#black) in view {{ tiles(ground) }} }}",
            right.0, right.1, down.0, down.1
        ));
        let old = Game::new(&format!(
            "{head} draw {{ background(#black) in view {{ for j in 0 to {} {{ for i in 0 to {} {{
               if level[i, j] == '#' {{ {} }} if level[i, j] == 'T' {{ {} }} if level[i, j] == 'w' {{ {} }}
               if level[i, j] == ',' {{ if (i + j) % 2 == 0 {{ {} }} else {{ {} }} }} }} }} }} }}",
            h - 1,
            w - 1,
            draw(0),
            draw(1),
            draw(2),
            draw(3),
            draw(4)
        ));
        let mut seen = std::collections::BTreeSet::new();
        for i in 0..12 {
            // 세계의 꼭짓점들과 그 사이의 아무 칸
            let (cx, cy) = if i < 4 { ([0, w as i64][i % 2], [0, h as i64][i / 2]) } else { (r.below(w as u64) as i64, r.below(h as u64) as i64) };
            let set = format!("x={}, y={}", cx * right.0 + cy * down.0 + r.below(7) as i64, cx * right.1 + cy * down.1 + r.below(7) as i64);
            let (a, b) = (new.view(&set), old.view(&set));
            assert!(a.px == b.px, "{w}x{h} {right:?} {down:?} {set}");
            seen.insert(a.px);
        }
        assert!(seen.len() > 6, "{w}x{h}: 화면이 거의 비었다");
    }
}

/// 게임이 바꾸는 배열, 겹친 층, 색 칸, 옮겨 그리기
#[test]
fn tiles_over_a_living_board() {
    let g = Game::new(
        "game \"판\" { screen 64 48 } enum Cell { None, Red, Blue } array board[24]: Cell = Cell.None  state { x: int[-20 to 60] = 3 }
        data under[24]: int[-5 to 5] = [1, 0, 0, 0, 0, 0,  0, -5, 0, 0, 0, 0,  0, 0, 1, 0, 0, 0,  0, 0, 0, 0, 0, 1]
        tiles back = under wide 6 size (8, 6) { 1 = #white  -5 = #lime }
        tiles front = board wide 6 size (8, 6) { Cell.Red = #red  Cell.Blue = #blue }
        start { board[7] = Cell.Red } system s writes board { if pressed(Key.A) { board[7] = Cell.Blue  board[14] = Cell.Red } } tick { s }
        draw { background(#black) tiles(back, x, 5) tiles(front, x, 5) }",
    );
    g.proved();
    const WHITE: u32 = 0xf4f4f4;
    const LIME: u32 = 0xa7f070;
    let mut s = g.open();
    let dots = |s: &Session| {
        let c = s.frames(&[s.tick()]).remove(0);
        let of = |i: i64| at(&c, 3 + i % 6 * 8 + 4, 5 + i / 6 * 6 + 3);
        // 칸을 빈틈없이, 넘치지 않게 채운다
        assert_eq!(c.px.iter().filter(|p| **p == WHITE).count() % 48, 0);
        (of(0), of(1), of(7), of(14), of(23))
    };
    assert_eq!(dots(&s), (WHITE, 0x1a1c2c, RED, WHITE, WHITE));
    go(&mut s, "A*1");
    assert_eq!(dots(&s), (WHITE, 0x1a1c2c, BLUE, RED, WHITE));
    s.goto(0).unwrap();
    assert_eq!(dots(&s).2, RED, "되감으면 판도 되돌아간다");
    assert_eq!(at(&g.view("x=-4, board[7]=Cell.None"), 5, 13), LIME);
}

/// 타일도 캐릭터와 한 줄로 선다. 나무 타일의 밑동보다 아래에 서면 앞, 위에 서면 뒤
#[test]
fn a_character_among_tiles() {
    let g = Game::new(&format!(
        "game \"숲\" {{ screen 64 48 }} {TILES} sprite man {{ \"RR\" \"RR\" \"RR\" }} map level {{ \"......\" \"..T...\" \"......\" }}
        state {{ x: int[0 to 60] = 0 y: int[0 to 40] = 0 }} tick {{ }} camera view {{ follow: (32, 24) }}
        tiles floor = level size 10 {{ '.', 'T' = #slate }} tiles wood = level size 10 {{ 'T' = pine solid }}
        draw {{ background(#black) in view {{ tiles(floor) sorted {{ image(man, x, y) tiles(wood) }} }} }}"
    ));
    // 나무는 (22, 13)~(27, 20), 밑동 20
    for y in 11..=16 {
        assert_eq!(at(&g.view(&format!("x=24, y={y}")), 24, 15), GREEN, "y={y}: 나무 뒤");
    }
    for y in 18..=20 {
        assert_eq!(at(&g.view(&format!("x=24, y={y}")), 24, y), RED, "y={y}: 나무 앞");
    }
    // 나무 옆의 바닥 타일은 줄에 서지 않으므로 언제나 아래다
    assert_eq!(at(&g.view("x=12, y=8"), 12, 8), RED);
}

/// solid 는 칸을 점마다 살펴본 것과 같다. 맵 밖은 막혀 있다
#[test]
fn solid_matches_every_dot() {
    let rows = ["#..#.", "..x..", ".#...", "...##"];
    let map: String = rows.iter().map(|r| format!("\"{r}\" ")).collect();
    let cells = list(rows.concat().bytes().map(|b| match b {
        b'#' => 7,
        b'x' => -2,
        _ => 0,
    }));
    let (tw, th) = (6, 4);
    for (size, args) in [((1, 1), ""), ((5, 3), ", 5, 3"), ((6, 4), ", 6, 4"), ((13, 9), ", 13, 9")] {
        // 바뀌지 않는 맵, 상수 표, 게임이 바꾸는 배열에서
        for (decl, grid) in
            [(format!("map level {{ {map} }}"), "level"), (format!("data level[20]: int[-2 to 7] = {cells}"), "level wide 5"), (format!("array level[20]: int[-2 to 7] = {cells}"), "level wide 5")]
        {
            let ids = if decl.starts_with("map") { ("'#'", "'x'") } else { ("7", "-2") };
            let g = Game::new(&format!(
                "game \"벽\" {{ screen 64 48 }} {decl} tiles t = {grid} size ({tw}, {th}) {{ {} = #red solid  {} solid }}
                state {{ x: int[-30 to 60] = 0 y: int[-30 to 60] = 0 hit: bool = false n: int[0 to 200] = 0 }}
                system s writes x, y, hit {{ hit = solid(t, x, y{args}) if held(Key.Right) {{ x = min(x + 1, 60) }} if held(Key.Down) {{ y = min(y + 1, 60) x = -20 }} }} tick {{ s }} draw {{ }}",
                ids.0, ids.1
            ));
            g.proved();
            let wall = |x: i64, y: i64| x < 0 || y < 0 || x >= 5 * tw || y >= 4 * th || rows[(y / th) as usize].as_bytes()[(x / tw) as usize] != b'.';
            let mut s = g.set("x=-20, y=-12");
            for y in -12..22 {
                for x in -20..36 {
                    let want = (0..size.0).any(|i| (0..size.1).any(|j| wall(x + i, y + j)));
                    let now = s.look(&["x".into(), "y".into()]).unwrap();
                    assert_eq!((now["x"].as_i64(), now["y"].as_i64()), (Some(x), Some(y)));
                    go(&mut s, if x == 35 { "Down*1" } else { "Right*1" });
                    assert_eq!(s.look(&["hit".into()]).unwrap()["hit"], want, "{grid} {size:?} ({x}, {y})");
                }
            }
        }
    }
}

/// 그리기만 하는 큰 맵은 VM 의 메모리를 쓰지 않고, 큰 맵에서도 증명이 끝난다
#[test]
fn large_maps() {
    let mut r = Rng(4);
    for n in [64, 128, 256] {
        let g = Game::new(&format!(
            "game \"큰 맵\" {{ screen 480 270 }} {TILES} map level {{ {} }} tiles ground = level size 16 {{ '#' = rock solid 'T' = pine solid 'w' = wide ',' = [g0, g1] }}
            const W = {n} * 16 state {{ x: int[0 to W - 8] = 100 y: int[0 to W - 8] = 100 }}
            system s writes x {{ if not solid(ground, x, y, 8, 8) {{ x = min(x + 1, W - 8) }} }} tick {{ s }}
            camera view {{ follow: (x, y) bounds: (0, 0, width(ground), height(ground)) }} draw {{ in view {{ tiles(ground) }} }}",
            map(&mut r, n, n, 40)
        ));
        g.proved();
        let s = g.open();
        assert!(s.mem().len() < 16, "{n}: 메모리 {}칸", s.mem().len());
    }
}

#[test]
fn tile_words_in_the_wrong_place() {
    let with = |decl: &str, draw: &str| {
        Game::errors(
            &format!(
                "game \"x\" {{ screen 32 32 }} {TILES} map level {{ \"#.\" \".#\" }} array a[6]: int[0 to 9] = 0 state {{ x: int[0 to 9] = 1 hit: bool = false }} {decl}
            system s writes hit {{ hit = SOLID }} tick {{ s }} draw {{ {draw} }}"
            )
            .replace("SOLID", if draw.is_empty() { "solid(g, x, 3)" } else { "false" }),
        )
    };
    assert!(with("tiles g = level size 8 { '#' = rock solid }", "tiles(g) tiles(g, x, 3)").is_empty());
    assert!(with("tiles g = a wide 3 size 8 { 1, 2 = rock solid 3 = #red 4 solid }", "").is_empty());
    for (decl, draw) in [
        ("tiles g = level size 8 { }", "tiles(g)"),
        ("tiles g = level size 0 { '#' = rock }", "tiles(g)"),
        ("tiles g = level size 8 { '.' '#' = rock }", "tiles(g)"),
        ("tiles g = level size 8 { '#' = [] }", "tiles(g)"),
        ("tiles g = level wide 2 size 8 { '#' = rock }", "tiles(g)"),
        ("tiles g = a size 8 { 1 = rock }", "tiles(g)"),
        ("tiles g = a wide 4 size 8 { 1 = rock }", "tiles(g)"),
        ("tiles g = nowhere size 8 { 1 = rock }", "tiles(g)"),
        ("tiles g = rock size 8 { 1 = rock }", "tiles(g)"),
        ("tiles g = level size 8 { '#' = roc }", "tiles(g)"),
        ("tiles g = level size 8 { '#' = rock '#' = pine }", "tiles(g)"),
        ("tiles g = level right (8, 4) down (16, 8) { '#' = rock }", "tiles(g)"),
        ("tiles g = level right (8, 4) down (-8, 4) { '#' = #red }", "tiles(g)"),
        ("tiles g = level right (8, 4) down (-8, 4) { '#' = rock solid }", ""),
        ("tiles g = level size 8 { '#' = rock }", "tiles(g, 3)"),
        ("tiles g = level size 8 { '#' = rock }", "tiles(level)"),
        ("tiles g = level size 8 { '#' = rock }", "image(g, 0, 0)"),
        ("tiles g = level size 8 { x = rock }", "tiles(g)"),
    ] {
        assert_eq!(with(decl, draw).len(), 1, "{decl} / {draw}: {:?}", with(decl, draw));
    }
    // tiles, solid 를 이름으로 쓰던 게임은 그대로 돈다
    let g = Game::new(
        "game \"x\" { screen 32 32 } state { tiles: int[0 to 9] = 1 } fn solid(x: int[0 to 9]) -> bool = x > 3 system s writes tiles { if not solid(tiles) { tiles += 1 } } tick { s } draw { }",
    );
    g.proved();
}

// ── 애니메이션 ──

const POSES: &str = "sprite p0 { \"RK\" \"RR\" } sprite p1 { \"GK\" \"GG\" } sprite p2 { \"BK\" \"BB\" } sprite p3 { \"YK\" \"YY\" }";
const YELLOW: u32 = 0xffcd75;
const WHITE: u32 = 0xf4f4f4;

/// 시험용 장부의 클립: 이름, 장마다 (색, 틱), 한 번만, 뒤집힘
type Clip = (&'static str, &'static [(u32, i64)], bool, bool);
const CLIPS: [Clip; 5] = [
    ("idle", &[(RED, 8)], false, false),
    ("run", &[(GREEN, 3), (BLUE, 3), (YELLOW, 3)], false, false),
    ("slash", &[(RED, 4), (BLUE, 2), (GREEN, 6)], true, false),
    ("back", &[(GREEN, 3), (BLUE, 3), (YELLOW, 3)], false, true),
    ("blip", &[(BLUE, 1), (RED, 1)], true, false),
];
const HERO: &str = "anim hero { idle = [p0]  run = [p1, p2, p3] every 3  slash = [p0, p2, p1] every [4, 2, 6] once  back = flip run  blip = [p2, p0] every 1 once }";

/// 시작한 뒤 age 틱이 지났을 때: (장, 이번 틱에 새 장인가, 돌아왔는가, 끝났는가, 끝나 있는가)
fn ledger(c: &Clip, age: i64) -> (usize, bool, bool, bool, bool) {
    let total: i64 = c.1.iter().map(|f| f.1).sum();
    let at = if c.2 { age.min(total - 1) } else { age % total };
    let starts: Vec<i64> = (0..c.1.len()).map(|n| c.1[..n].iter().map(|f| f.1).sum()).collect();
    let frame = starts.iter().rposition(|s| *s <= at).unwrap();
    let entered = age > 0 && starts.contains(&at) && !(c.2 && age >= total);
    (frame, entered, entered && at == 0, c.2 && age == total, c.2 && age >= total)
}

/// 아무렇게나 눌러 클립을 바꾸고 다시 시작해도, 날마다 적은 장부와 장, 소식, 화면이 같다
#[test]
fn playback_matches_a_ledger() {
    let g = Game::new(&format!(
        "game \"재생\" {{ screen 16 16 }} {POSES} {HERO}
        state {{ look: hero = hero.idle  fresh: bool = false looped: bool = false ended: bool = false done: bool = false }}
        tick {{ news control }}
        system news writes fresh, looped, ended, done {{ fresh = look.fresh looped = look.looped ended = look.ended done = look.done }}
        system control writes look {{
          if held(Key.Left) {{ look = hero.run }} if held(Key.Right) {{ look = hero.slash }} if held(Key.Up) {{ look = hero.back }}
          if held(Key.Down) {{ look = hero.idle }} if held(Key.A) {{ look = hero.blip }} if held(Key.B) {{ restart look }}
        }}
        draw {{ background(#white) image(look, 4, 4) }}"
    ));
    g.proved();
    let mut s = g.open();
    let mut r = Rng(9);
    let (mut clip, mut age) = (0, 0);
    let keys = [("Left", 1), ("Right", 2), ("Up", 3), ("Down", 0), ("A", 4)];
    let mut hits = [0; 4];
    for t in 0..6000 {
        let press = r.below(45) as usize;
        let key = match press {
            0..5 => keys[press].0,
            5 => "B",
            _ => "_",
        };
        // 소식은 그 틱의 처음에 정해지므로, 누르기 전의 재생에서 나온다
        age += 1;
        let (_, fresh, looped, ended, done) = ledger(&CLIPS[clip], age);
        if press < 5 && keys[press].1 != clip {
            (clip, age) = (keys[press].1, 0);
        } else if press == 5 {
            age = 0;
        }
        go(&mut s, &format!("{key}*1"));
        let (frame, ..) = ledger(&CLIPS[clip], age);
        let v = s.look(&["look".into(), "look.frame".into(), "fresh".into(), "looped".into(), "ended".into(), "done".into()]).unwrap();
        let want = serde_json::json!({ "look": CLIPS[clip].0, "look.frame": frame, "fresh": fresh, "looped": looped, "ended": ended, "done": done });
        for k in ["look", "look.frame", "fresh", "looped", "ended", "done"] {
            assert_eq!(v[k], want[k], "{t}: {k} {v}");
        }
        [fresh, looped, ended, done].iter().zip(&mut hits).for_each(|(b, n)| *n += *b as i32);
        if t % 7 == 0 {
            let c = s.frames(&[s.tick()]).remove(0);
            let (body, dark) = if CLIPS[clip].3 { (5, 4) } else { (4, 5) };
            assert_eq!((at(&c, body, 4), at(&c, dark, 4)), (CLIPS[clip].1[frame].0, 0x1a1c2c), "{t}");
        }
    }
    assert!(hits.iter().all(|n| *n > 50), "소식마다 충분히 겪어야 한다: {hits:?}");
    // 되감았다가 다시 가도, 처음부터 다시 해도 같다
    let (end, tape) = (s.mem().to_vec(), s.trace());
    s.goto(1234).unwrap();
    s.goto(6000).unwrap();
    let mut again = g.open();
    again.step(&tape.inputs().collect::<Vec<_>>(), None, &mut |_, _| {});
    assert!(s.mem() == end && again.mem() == end);
}

#[test]
fn speed_scales_time_and_never_skips_a_frame() {
    let game = |every: i64| {
        Game::new(&format!(
            "game \"빠르기\" {{ screen 16 16 }} {POSES} anim hero {{ run = [p0, p1, p2, p3] every {every} }}
            state {{ look: hero = hero.run  pace: int[0 to 400] = 100  passed: int[0 to 9999] = 0 }}
            system count writes look, passed {{ look.speed = pace  if look.fresh and passed < 9999 {{ passed += 1 }} }} tick {{ count }} draw {{ image(look, 0, 0) }}"
        ))
    };
    let g = game(4);
    g.proved();
    for pace in [0, 25, 50, 75, 100, 130, 200, 399, 400] {
        let mut s = g.set(&format!("pace={pace}"));
        // 첫 틱에는 아직 원래 빠르기로 간다
        go(&mut s, "_*1");
        let mut last = 0;
        for t in 1..400 {
            let frame = s.look(&["look.frame".into()]).unwrap()["look.frame"].as_i64().unwrap();
            assert_eq!(frame, (100 + (t - 1) * pace) / 400 % 4, "빠르기 {pace}, {t}틱");
            assert!(frame == last || frame == (last + 1) % 4);
            last = frame;
            go(&mut s, "_*1");
        }
    }
    // 한 틱짜리 장을 네 배로 돌려도 한 틱에 한 장씩, 모두 거친다
    let g = game(1);
    let mut s = g.set("pace=400");
    go(&mut s, "_*100");
    let v = s.look(&["passed".into(), "look.frame".into()]).unwrap();
    assert_eq!((v["passed"].as_i64(), v["look.frame"].as_i64()), (Some(100), Some(0)));
}

/// 풀의 원소는 저마다 재생하고, 끝난 것은 그 틱에 사라진다
#[test]
fn every_element_plays_on_its_own() {
    let g = Game::new(&format!(
        "game \"불꽃\" {{ screen 64 16 }} {POSES} anim spark {{ burst = [p0, p1, p2] every [2, 3, 4] once }} pool sparks[8] {{ x: int[0 to 63]  look: spark }}
        state {{ t: int[0 to 999] = 0 gone: int[0 to 99] = 0 }}
        system light writes sparks, t {{ t = min(t + 1, 999) if t % 5 == 1 and t <= 31 {{ spawn sparks {{ x: t, look: spark.burst }} else {{ }} }} }}
        system fade writes sparks, gone {{ for s in sparks {{ if s.look.ended {{ kill s  gone = min(gone + 1, 99) }} }} }}
        tick {{ light fade }} draw {{ background(#white) for s in sparks {{ image(s.look, s.x, 0) }} }}"
    ));
    g.proved();
    let mut s = g.open();
    for t in 1..60_i64 {
        go(&mut s, "_*1");
        let v = s.look(&["sparks".into(), "gone".into()]).unwrap();
        // 5의 배수 + 1 틱에 태어나 9틱을 산다
        let born = |b: &i64| b % 5 == 1 && *b <= 31;
        let mut want: Vec<(i64, i64)> = (1..=t).filter(born).filter(|b| t - b < 9).map(|b| (b, [0, 0, 1, 1, 1, 2, 2, 2, 2][(t - b) as usize])).collect();
        let mut have: Vec<(i64, i64)> = v["sparks"].as_array().unwrap().iter().map(|e| (e["x"].as_i64().unwrap(), e["look.frame"].as_i64().unwrap())).collect();
        want.sort_unstable();
        have.sort_unstable();
        assert_eq!(have, want, "{t}틱");
        assert_eq!(v["gone"], (1..=t).filter(born).filter(|b| t - b >= 9).count());
        let c = s.frames(&[s.tick()]).remove(0);
        want.iter().for_each(|(x, f)| assert_eq!(at(&c, *x, 1), [RED, GREEN, BLUE][*f as usize]));
    }
}

/// when 이 거짓이면 장은 멈추고, 효과의 시간은 간다
#[test]
fn pausing_and_effects() {
    let g = Game::new(&format!(
        "game \"효과\" {{ screen 32 16 }} {POSES} state {{ paused: bool = false  hurt: int[0 to 9] = 0 }}
        anim hero when not paused {{ run = [p0, p1, p2] every 2 }} state {{ look: hero = hero.run }}
        system s writes paused, look, hurt {{ paused = held(Key.Start) hurt = max(hurt - 1, 0)
          if pressed(Key.A) {{ flash look #white for 5  hurt = 5 }} if pressed(Key.B) {{ blink look for 20 }} }} tick {{ s }}
        draw {{ background(#slate) image(look, 0, 0) flash #yellow when hurt > 0 {{ image(p3, 8, 0) rect(12, 0, 2, 2, #blue) }} image(p3, 20, 0) }}"
    ));
    g.proved();
    let mut s = g.open();
    let dot = |s: &Session, x: i64| at(&s.frames(&[s.tick()])[0], x, 0);
    let frame = |s: &Session| s.look(&["look.frame".into()]).unwrap()["look.frame"].as_i64().unwrap();
    let play = |s: &mut Session, k: &str, n: usize| {
        (0..n)
            .map(|_| {
                go(s, k);
                (frame(s), dot(s, 0), dot(s, 1), dot(s, 8), dot(s, 12), dot(s, 21))
            })
            .collect::<Vec<_>>()
    };
    let body = [RED, GREEN, BLUE];
    // 맞은 틱부터 5틱 동안 그림의 모든 점이 흰색. 끝나면 저절로 돌아온다
    for (i, v) in play(&mut s, "A*1", 9).iter().enumerate() {
        let on = i < 5;
        let dark = 0x1a1c2c;
        assert_eq!((v.1, v.2), if on { (WHITE, WHITE) } else { (body[v.0 as usize], dark) }, "{i}");
        // 묶음은 안의 모든 그림을 물들이고, 밖은 그대로다
        assert_eq!((v.3, v.4, v.5), if on { (YELLOW, YELLOW, dark) } else { (YELLOW, BLUE, dark) }, "{i}");
    }
    // 깜빡임: 20틱 동안 보이다 말다 하고, 끝난 뒤에는 언제나 보인다
    let v = play(&mut s, "B*1", 40);
    let seen: Vec<bool> = v.iter().map(|v| v.1 != 0x566c86).collect();
    // 남은 틱을 8로 나눈 나머지가 4 이상이면 숨는다
    assert_eq!(seen[..20], (1..=20).rev().map(|n| n % 8 < 4).collect::<Vec<_>>());
    assert!(seen[20..].iter().all(|b| *b));
    // 멈춤
    play(&mut s, "_*1", 1);
    let v = play(&mut s, "Start+A*1", 9);
    assert!(v[1..].iter().all(|x| x.0 == v[1].0), "멈춘 동안 장은 그대로");
    assert_eq!(v.iter().filter(|x| x.1 == WHITE).count(), 5, "반짝임은 멈춘 동안에도 끝난다");
    assert!(play(&mut s, "_*1", 6).iter().any(|x| x.0 != v[1].0));
}

/// 규칙은 재생의 장을 읽을 수 있고, 증명기는 그것을 증명한다
#[test]
fn rules_about_frames_are_proved() {
    let g = Game::new(&format!(
        "game \"칼\" {{ screen 16 16 }} {POSES} {HERO} state {{ look: hero = hero.idle  hits: int[0 to 9999] = 0  open: bool = false }}
        system act writes look, hits, open {{
          if look.ended {{ look = hero.idle }} if pressed(Key.A) and look == hero.idle {{ look = hero.slash }}
          open = look == hero.slash and look.frame == 1
          if open {{ hits = min(hits + 1, 9999) }}
        }} tick {{ act }} draw {{ image(look, 0, 0) }}"
    ));
    std::fs::create_dir_all(g.0.join("spec")).unwrap();
    let spec = |r: &str| std::fs::write(g.0.join("spec/a.moru"), format!("intent I1 \"칼은 둘째 장에서만 맞는다\" rule window for I1: {r} goal strike for I1: reach hits >= 2 within 200")).unwrap();
    spec("step hits > old(hits) implies look == hero.slash and look.frame == 1");
    g.proved();
    spec("step hits > old(hits) implies look.frame == 2");
    let p = project::open(&g.0).unwrap().unwrap();
    assert!(!project::verify(&p, Level::Full).ok(), "틀린 규칙은 떨어져야 한다");
}

/// 가로로 이어진 그림 파일에서 장을 오려 낸다
#[test]
fn strips_from_a_picture() {
    let g = Game::new(
        "game \"띠\" { screen 32 16 } anim a { walk = \"w.png\" cut (1, 2, 4, 3) frames 3 every 1  back = flip walk } sprite one = \"w.png\" cut (5, 2, 4, 3)
        state { look: a = a.walk } tick { } draw { background(#black) image(look, 0, 0) image(one, 10, 0) image(a.back, 20, 0) }",
    );
    let mut c = Canvas::new(16, 8);
    (0..128).for_each(|i| c.px[i] = 0x100000 + i as u32 * 7);
    let px = c.px.clone();
    std::fs::create_dir_all(g.0.join("art")).unwrap();
    std::fs::write(g.0.join("art/w.png"), c.png(1)).unwrap();
    g.proved();
    let mut s = g.open();
    for t in 0..7 {
        let v = s.frames(&[s.tick()]).remove(0);
        for (x, y) in (0..12).map(|i| (i % 4, i / 4)) {
            let of = |k: i64, x: i64| px[((y + 2) * 16 + 1 + k * 4 + x) as usize];
            assert_eq!((at(&v, x, y), at(&v, 10 + x, y), at(&v, 20 + x, y)), (of(t % 3, x), of(1, x), of(0, 3 - x)), "{t}틱 ({x}, {y})");
        }
        go(&mut s, "_*1");
    }
}

#[test]
fn animation_words_in_the_wrong_place() {
    let with = |anim: &str, sys: &str, draw: &str| {
        Game::errors(&format!(
            "game \"x\" {{ screen 32 32 }} {POSES} sprite big {{ \"RRR\" }} anim hero {{ {anim} }} state {{ look: hero = hero.a  n: int[0 to 9] = 0 }} pool q[4] {{ look: hero  x: int[0 to 9] }}
            system s writes look, n, q {{ look = hero.a  n = 1  for e in q {{ e.x = 1 }} {sys} }} tick {{ s }} draw {{ {draw} }}"
        ))
    };
    let ok = "a = [p0, p1] every 4 b = [p1] once";
    let fine =
        "for e in q { e.look = hero.b restart e.look if e.look.done { flash e.look #red for n } blink e.look for 9 e.look.speed = 10 } if look.ended or look.looped or look.fresh { n = look.frame }";
    let good = with(ok, fine, "image(look, 1, 2) image(look, 1, 2, true) image(hero.b, width(hero), height(hero)) for e in q { image(e.look, e.x, 0, look == hero.a) }");
    assert!(good.is_empty(), "{good:?}");
    for (anim, sys, draw) in [
        ("", "", ""),
        ("a = [p0] a = [p1]", "", ""),
        ("a = [p0, big]", "", ""),
        ("a = [p0, p9]", "", ""),
        ("a = [hero]", "", ""),
        ("a = [p0] every 0", "", ""),
        ("a = [p0, p1, p2] every [1, 2]", "", ""),
        ("a = flip b b = [p0]", "", ""),
        ("a = \"없음.png\" cut (0, 0, 1, 1) frames 2", "", ""),
        (ok, "look = 3", ""),
        (ok, "look.frame = 1", ""),
        (ok, "look.clock = 1", ""),
        (ok, "for e in q { e.look.frame = 1 }", ""),
        (ok, "restart n", ""),
        (ok, "flash n #red for 3", ""),
        (ok, "blink look for true", ""),
        (ok, "if look.color == 1 { }", ""),
        (ok, "if n.frame == 1 { }", ""),
        ("a = [p0]", "if look.ended { }", ""),
        (ok, "", "restart look"),
        (ok, "", "look = hero.b"),
        (ok, "", "image(n, 1, 1)"),
        (ok, "", "image(look, 1)"),
        (ok, "", "image(look, 1, 1, 1)"),
        (ok, "", "flash #red when 3 { }"),
    ] {
        // 빈 anim 은 그 이름을 쓰는 곳도 함께 틀린다
        let n = with(anim, sys, draw).len();
        assert!(n == 1 || anim.is_empty() && n > 0, "{anim} / {sys} / {draw}: {:?}", with(anim, sys, draw));
    }
    assert_eq!(Game::errors(&format!("game \"x\" {{ screen 32 32 }} {POSES} anim h {{ a = [p0] }} save {{ look: h = h.a }} tick {{ }} draw {{ }}")), ["E014"]);
    assert_eq!(Game::errors(&format!("game \"x\" {{ screen 32 32 }} {POSES} anim h {{ a = [p0] }} array look[3]: h = h.a tick {{ }} draw {{ }}")), ["E014"]);
    // 이 낱말들을 이름으로 쓰던 게임은 그대로 돈다
    let g = Game::new(
        "game \"x\" { screen 32 32 } sprite anim { \"R\" } state { flash: int[0 to 9] = 0 blink: int[0 to 9] = 0 restart: int[0 to 9] = 0 }
        system s writes flash, blink, restart { flash = min(flash + 1, 9) blink = flash restart = blink } tick { s } draw { image(anim, flash, blink) }",
    );
    g.proved();
}

/// 엔진이 가진 값은 AI 가 보는 상태, 사건, 탐색에 섞이지 않는다
#[test]
fn engine_slots_stay_out_of_reports() {
    let g = Game::new(&format!(
        "game \"숨김\" {{ screen 32 16 }} {POSES} {HERO} pool q[2] {{ look: hero }} state {{ look: hero = hero.run x: int[0 to 9] = 0 }} camera view {{ follow: (x, 0) shake: x }}
        start {{ spawn q {{ look: hero.idle }} else {{ }} }} system s writes look, x, q {{ x = min(x + 1, 9) if x == 5 {{ look = hero.slash flash look #red for 3 for e in q {{ e.look = hero.run }} }} }}
        tick {{ s }} draw {{ in view {{ image(look, 0, 0) for e in q {{ image(e.look, 4, 0) }} }} }}"
    ));
    let mut s = g.open();
    go(&mut s, "_*8");
    let v = s.look(&[]).unwrap();
    let keys: Vec<&String> = v.as_object().unwrap().keys().collect();
    for k in ["look", "look.frame", "x", "view", "q"] {
        assert!(keys.iter().any(|x| *x == k), "{k}: {keys:?}");
    }
    let text = v.to_string();
    assert!(!["clock", "news", "tint", "shake", "view."].iter().any(|w| text.contains(w)), "{text}");
}

/// 새 문법을 모두 쓴 소스를 어디에서 끊어도 검사기는 멈추지 않고 오류로 답한다
#[test]
fn cut_anywhere_the_parser_answers() {
    let src = format!(
        "game \"끊기\" {{ screen 32 16 }} {POSES} anim hero when n > 0 {{ idle = p0 run = [p1, p2] every [3, 4] once back = flip run }}
        map level {{ \"#.\" }} tiles ground = level size 8 {{ '#' = [p1, p2] solid '.' = #slate }} tiles tilt = level right (8, 4) down (-8, 4) {{ '#' = p1 }}
        pool q[2] {{ look: hero }} state {{ look: hero = hero.idle n: int[0 to 9] = 0 }}
        camera view {{ follow: (n, 0) at: (3, 4) bounds: (0, 0, width(ground), 99) dead: 3 speed: (1, 2) ease: 4 snap: n == 0 shake: n window: (0, 0, 32, 16) }}
        system s writes look, n, q {{ n = 1 look = hero.run look.speed = 50 restart look flash look #red for 3 blink look for 4
          for e in q {{ if e.look.ended and solid(ground, n, n, 3, 3) {{ e.look = hero.back restart e.look flash e.look #red for n blink e.look for n }} }} }}
        tick {{ s }} draw {{ in view by (1/2, 1) {{ sorted {{ layer 1 {{ depth n {{ tiles(ground, 1, 2) image(look, view.x, 2, true) }} }}
          for e in q {{ image(e.look, 1, 2) text(0, 0, #red, \"{{e.look.frame}} {{look.frame}}\") }} }} }} flash #red when look.done {{ tiles(tilt) }} flash n {{ }} }}"
    );
    assert!(Game::errors(&src).is_empty(), "{:?}", Game::errors(&src));
    let art = Default::default();
    let ends: Vec<usize> = src.char_indices().map(|c| c.0).collect();
    for i in ends {
        let (_, r) = moru::check::load(&[("a".into(), src[..i].into(), false)], &art);
        assert!(r.is_err(), "{i}");
    }
}

/// AI 가 화면 대신 읽는 것에 새 기능이 말로 나온다: 타일의 칸, 줄 선 까닭, 세계의 자리, 재생
#[test]
fn what_an_ai_reads_about_the_picture() {
    let g = Game::new(&format!(
        "game \"읽기\" {{ screen 64 48 }} {TILES} {POSES} {HERO} map level {{ \"......\" \"..T...\" \"......\" }}
        state {{ x: int[0 to 60] = 24 look: hero = hero.idle hits: int[0 to 9] = 0 }}
        tiles wood = level size 10 {{ 'T' = pine solid }} camera view {{ follow: (x + 8, 20) }}
        system s writes x, look, hits {{ if pressed(Key.Right) {{ x = min(x + 1, 60) }} if pressed(Key.A) and not solid(wood, x, 0) {{ look = hero.slash hits = min(hits + 1, 9) flash look #white for 3 }} }} tick {{ s }}
        draw {{ background(#black) in view {{ sorted {{ image(look, x, 15) tiles(wood) layer 2 {{ rect(x, 30, 2, 2, #blue) }} }} }} text(0, 0, #white, \"{{hits}} {{look.frame}}\") }}"
    ));
    g.proved();
    let mut s = g.open();
    go(&mut s, "A*1, _*4");
    let v = watch::inspect(&s, Some("look"), None).unwrap();
    assert_eq!((v["now"].as_str(), &v["playing"]), (Some("slash"), &serde_json::json!({ "frame": 1, "ticks_per_frame": [4, 2, 6], "loops": false, "done": false })), "{v}");
    assert_eq!(v["events_in_last_600_ticks"], 1, "재생은 사건이 아니다: {v}");
    // 카메라의 왼쪽 위는 (0, -4). 나무 (22, 13) 은 화면의 (22, 17) 이고 밑동 20 이 주인공의 발 17 보다 앞이다
    assert_eq!(watch::inspect(&s, Some("view"), None).unwrap()["now"], serde_json::json!({ "x": 0, "y": -4 }));
    let v = watch::inspect(&s, None, Some((24, 19))).unwrap();
    let top = &v["painted_by_top_first"][0];
    assert!(top["draw"] == "tile wood[2, 1] image pine" && top["sorted"] == serde_json::json!({ "layer": 0, "depth": 20 }) && v["world"]["view"] == serde_json::json!([24, 15]), "{v}");
    assert_eq!(v["painted_by_top_first"][1]["sorted"]["depth"], 17);
    go(&mut s, "_*30");
    s.goto(1).unwrap();
    let v = watch::inspect(&s, None, None).unwrap();
    let rows = v["drawn_in_order"].as_array().unwrap();
    let find = |k: &str| rows.iter().position(|r| r["draw"].as_str().unwrap().starts_with(k)).unwrap_or_else(|| panic!("{k}: {v}"));
    assert!(find("image p0") < find("tile wood") && find("tile wood") < find("rect"), "{v}");
    assert!(rows[find("image p0")]["flash"] == "#f4f4f4" && rows[find("rect")]["sorted"]["layer"] == 2, "{v}");
    // 지표와 이름표도 재생을 본다. 엔진이 만든 이름은 어디에도 없다
    s.goto(35).unwrap();
    std::fs::write(g.0.join("qa.json"), "{ \"names\": { \"벤 수\": \"look -> slash\" } }").unwrap();
    let qa = Qa::read(&g.0).unwrap();
    let v = watch::metrics(&s, None, None, &qa).unwrap();
    assert!(v["named"]["names"]["벤 수"]["times"] == 1 && v["engine"]["states"]["look"]["ticks_in"]["slash"] == 35, "{v}");
    assert_eq!(v["look_here"], serde_json::json!([]));
    let all = v.to_string() + &watch::events(&s, None, None, &[], 100).unwrap().to_string() + &s.look(&[]).unwrap().to_string();
    assert!(!["wood.solid", "clock", "(anim", "(camera", "view."].iter().any(|w| all.contains(w)), "{all}");
    assert!(s.look(&["wood.solid".into()]).is_err() && watch::events(&s, None, None, &["look.clock".into()], 9).is_err());
}

/// 규칙이 읽는 재생의 뜻이 바뀌면 승인한 명세와 달라진 것이다. 그림만 바뀌는 카메라는 규칙과 상관이 없다
#[test]
fn approval_covers_what_rules_read() {
    let vocab = |every: i64, speed: i64| {
        let g = Game::new(&format!(
            "game \"승인\" {{ screen 16 16 }} {POSES} anim hero {{ hit = [p0, p1] every {every} once }} state {{ look: hero = hero.hit n: int[0 to 9] = 0 }}
            camera view {{ follow: (n, 0) speed: {speed} }} system s writes n {{ if look.frame == 1 {{ n = 1 }} }} tick {{ s }} draw {{ image(look, 0, 0) }}"
        ));
        std::fs::create_dir_all(g.0.join("spec")).unwrap();
        std::fs::write(g.0.join("spec/a.moru"), "intent I \"늦게\" rule late for I: step n > old(n) implies look.frame == 1").unwrap();
        project::open(&g.0).unwrap().unwrap().p.vocab
    };
    let base = vocab(4, 1);
    assert!(base["hero"].contains("every 4 once"), "{base:?}");
    assert_ne!(base, vocab(5, 1));
    assert_eq!(base, vocab(4, 2));
}

/// 카메라, 애니메이션을 가진 state, 타일도 풀과 배열처럼 관찰할 수 있다
#[test]
fn an_ai_can_ask_about_the_figure_the_camera_and_the_tiles() {
    let g = Game::new(
        "game \"관찰\" { screen 48 32 }
        sprite p { \"WW\" \"WW\" }  sprite big { \"RRRR\" \"RRRR\" \"RRRR\" \"RRRR\" }
        map level { \"#..........#\" \"#..T.......#\" \"############\" }
        tiles ground = level size 8 { '#' = #slate solid  'T' = [p, big] }
        anim hero { stand = p  walk = [p, p] every 4 }
        state { x: int[0 to 90] = 20  look: hero = hero.stand  other: hero = hero.stand  off: bool = false }
        camera view { follow: (x, 0)  bounds: (0, 0, 96, 32) }
        system move writes x, look, off {
          if held(Key.Right) { x = min(x + 1, 90)  look = hero.walk }
          if pressed(Key.B) { blink look for 24 }
          off = held(Key.Up)
        }
        tick { move }
        draw { background(#black)  in view { tiles(ground)  if not off { image(look, x, 4) }  rect(40, 0, 30, 16, #red) } }",
    );
    let mut s = g.open();
    let v = s.play(&Trace::parse(1, "Right*10").unwrap(), None, &["ground".into()], &[]).unwrap();
    assert_eq!(v["changed"]["view"], serde_json::json!([{ "x": 0, "y": 0 }, { "x": 6, "y": 0 }]), "{v}");
    let tiles = serde_json::json!({ "from": "level", "cells": [12, 3], "cell_size": [8, 8], "pictures": { "#": "#566c86", "T": "p, big" }, "solid": ["#"] });
    assert_eq!(v["look"]["ground"], tiles);
    assert_eq!(moru::watch::inspect(&s, Some("level"), None).unwrap()["tiles"]["ground"], tiles);
    assert_eq!(moru::watch::inspect(&s, Some("ground"), None).unwrap()["now"], tiles);
    let look = |s: &moru::session::Session| moru::watch::inspect(s, Some("look"), None).unwrap()["drawn"].clone();
    assert_eq!(look(&s)[0]["box"], serde_json::json!([24, 4, 2, 2]));
    assert_eq!(moru::watch::inspect(&s, Some("other"), None).unwrap()["drawn"], serde_json::json!([]), "그리지 않은 것");
    // x 가 40..=68 이면 (20~48틱) 붉은 네모 뒤에 다 들어간다
    s.play(&Trace::parse(1, "Right*20").unwrap(), None, &[], &[]).unwrap();
    assert!(look(&s)[0]["unseen"].as_str().unwrap().contains("가려짐"), "{}", look(&s));
    s.play(&Trace::parse(1, "Right*30, Up*20, B, _*30").unwrap(), None, &[], &[]).unwrap();
    let m = moru::watch::metrics(&s, None, None, &Default::default()).unwrap();
    let u = &m["engine"]["screen"]["alive_but_unseen"];
    assert_eq!(u["look"]["unseen"]["covered"], serde_json::json!({ "times": 29, "longest": "look", "ticks": [20, 48] }), "{m}");
    // 끈 20틱과 깜빡임 12틱
    assert_eq!(u["look"]["unseen"]["not_drawn"]["times"], 32, "{u}");
    assert!(u.get("other").is_none(), "한 번도 그리지 않는 state 는 셀 것이 없다: {u}");
    assert_eq!(m["look_here"], serde_json::json!([]), "가려지는 것은 멀쩡한 게임에서도 흔하다");
}

/// 언어 안내의 예제는 증명까지 통과하는 게임이고, 적힌 대로 보인다
#[test]
fn the_guide_example_is_proved_and_plays() {
    let doc = include_str!("../docs/LANGUAGE.md").replace("\r\n", "\n");
    let src = doc.split("```moru 보이는 것\n").nth(1).unwrap().split("```").next().unwrap();
    let g = Game::new(src);
    g.proved();
    let mut s = g.open();
    let v = s.play(&Trace::parse(1, "Right*60").unwrap(), None, &["puffs".into(), "look".into()], &[]).unwrap();
    assert!(v["look"]["look"] == "right" && !v["look"]["puffs"].as_array().unwrap().is_empty(), "{v}");
    s.play(&Trace::parse(1, "B, _*40, B, _*2, B, _*60").unwrap(), None, &[], &[]).unwrap();
    assert_eq!(s.look(&["mode".into(), "hp".into()]).unwrap(), serde_json::json!({ "mode": "Stop", "hp": 0 }));
}

/// 함께 걸면 반짝이는 동안은 언제나 보이고, 그 뒤에 깜빡인다
#[test]
fn a_flash_is_never_hidden_by_a_blink() {
    let g = Game::new(&format!(
        "game \"둘 다\" {{ screen 16 16 }} {POSES} anim hero {{ a = p0 }} state {{ look: hero = hero.a }}
        system s writes look {{ if pressed(Key.B) {{ flash look #lime for 6  blink look for 30 }} }} tick {{ s }} draw {{ background(#black)  image(look, 0, 0) }}"
    ));
    let mut s = g.open();
    go(&mut s, "B");
    let mut seen = vec![];
    for _ in 0..32 {
        let c = &s.frames(&[s.tick()])[0];
        let any = |f: &dyn Fn(u32) -> bool| c.px.iter().any(|p| f(*p));
        let black = at(c, 15, 15);
        seen.push(if any(&|p| p == 0xa7f070) {
            'F'
        } else if any(&|p| p != black) {
            'o'
        } else {
            '.'
        });
        go(&mut s, "_");
    }
    assert_eq!(seen.iter().collect::<String>(), "FFFFFFo....oooo....oooo....ooooo");
}

// ── 섞기: 비치는 그림, blend ──

/// 엔진과 따로 셈하는 답. 색마다 실수로 셈해 반올림한다. a 는 0~255
fn mixed(additive: bool, d: u32, s: u32, a: u32) -> u32 {
    let one = |shift: u32| {
        let (d, s, a) = ((d >> shift & 255) as f64, (s >> shift & 255) as f64, a as f64 / 255.0);
        let v = if additive { d + (s * a).round() } else { s * a + d * (1.0 - a) };
        v.round().min(255.0) as u32
    };
    one(16) << 16 | one(8) << 8 | one(0)
}
fn percent(n: i64) -> u32 {
    (n as f64 * 2.55 + 1e-9).round() as u32
}

#[test]
fn png_transparency_is_kept_dot_by_dot() {
    // 가로는 투명한 정도 0~255 전부, 세로는 여러 색
    let color = |y: usize| [[255, 255, 255], [0, 0, 0], [200, 30, 90], [17, 180, 250]][y];
    let px: Vec<[u8; 4]> = (0..4 * 256).map(|i| (i / 256, i % 256)).map(|(y, a)| [color(y)[0], color(y)[1], color(y)[2], a as u8]).collect();
    let back = [0x000000u32, 0xffffff, 0x41a6f6];
    let src = "game \"비침\" { screen 260 40 } sprite soft = \"soft.png\" tick { }
        draw { background(#000000) rect(0, 10, 260, 10, #ffffff) rect(0, 20, 260, 20, #41a6f6)
          for i in 0 to 2 { image(soft, 2, i * 10 + 2) }  image(soft, 2, 32, true) }";
    let c = with_art("soft.png", 256, 4, px, src).view("");
    for y in 0..4i64 {
        let s = u32::from_be_bytes([0, color(y as usize)[0], color(y as usize)[1], color(y as usize)[2]]);
        for a in 0..256i64 {
            for (row, d) in back.iter().enumerate() {
                assert_eq!(at(&c, 2 + a, row as i64 * 10 + 2 + y), mixed(false, *d, s, a as u32), "{y} {a} {row}");
            }
            assert_eq!(at(&c, 2 + 255 - a, 32 + y), mixed(false, back[2], s, a as u32), "뒤집힌 것 {y} {a}");
        }
    }
    // 완전히 투명하면 그대로이고 불투명하면 그림 그대로다
    assert!(at(&c, 2, 2) == 0 && at(&c, 257, 2) == 0xffffff && at(&c, 257, 4) == 0xc81e5a);
}

/// 0 과 255 만 있는 그림은 예전과 똑같이 그려진다 (섞는 길을 타지 않는다)
#[test]
fn opaque_pictures_are_drawn_as_before() {
    let mut r = Rng(4);
    let px: Vec<[u8; 4]> = (0..24 * 24).map(|_| [r.below(256) as u8, r.below(256) as u8, r.below(256) as u8, if r.below(3) == 0 { 0 } else { 255 }]).collect();
    let want: Vec<Option<u32>> = px.iter().map(|p| (p[3] > 0).then(|| u32::from_be_bytes([0, p[0], p[1], p[2]]))).collect();
    let g = with_art("solid.png", 24, 24, px, "game \"불투명\" { screen 40 40 } sprite solid = \"solid.png\" tick { } draw { background(#123456) image(solid, 8, 8) }");
    let c = g.view("");
    for i in 0..24 * 24i64 {
        assert_eq!(at(&c, 8 + i % 24, 8 + i / 24), want[i as usize].unwrap_or(0x123456));
    }
    let p = project::open(&g.0).unwrap().unwrap_or_else(|e| panic!("{}", project::diags(&e))).p;
    assert!(!p.sprites[0].soft);
}

/// 모든 그리기 명령이 점마다 꼭 한 번씩만 섞인다. 두 번 섞이는 점(모서리, 겹친 글자)이 있으면 다른 색이 된다
#[test]
fn every_shape_mixes_each_dot_once() {
    const SHAPES: [&str; 14] = [
        "background(#8040c0)",
        "rect(5, 5, 20, 12, #8040c0)",
        "frame(4, 4, 30, 20, #8040c0)",
        "frame(4, 4, 1, 9, #8040c0) ",
        "frame(4, 4, 9, 1, #8040c0) frame(20, 20, 2, 2, #8040c0)",
        "circle(30, 25, 14, #8040c0)",
        "line(3, 3, 50, 31, #8040c0) ",
        "line(50, 60, 47, 4, #8040c0)",
        "text(2, 2, #8040c0, \"점 Wj가ㅏ,\", 2)",
        "centered(30, #8040c0, \"AWM\", 1)",
        "image(leaf, 9, 9, true)",
        "tiles(floor)",
        "flash #8040c0 { image(who, 20, 20) }",
        "flash #8040c0 { image(man, 20, 20, true) }",
    ];
    let game = |shape: &str, head: &str| {
        Game::new(&format!(
            "game \"한 번\" {{ screen 64 64 }} palette {{ v: #8040c0 }} sprite leaf {{ \"v.vv\" \"vvv.\" }} sprite tile {{ \"vv\" \"v.\" }} sprite man {{ \".GR\" \"G.R\" }}
            anim body {{ stand = man }} state {{ who: body = body.stand }}
            map floor_map {{ \"##.#\" \".###\" }} tiles floor = floor_map size (16, 2) {{ '#' = tile }}
            tick {{ }} draw {{ background(#204060) rect(0, 0, 64, 32, #f0a010) {head} {{ {shape} }} }}"
        ))
        .view("")
    };
    for shape in SHAPES {
        let bare = game("", "blend Alpha 0").px;
        let solid = game(shape, "blend Alpha").px;
        let hit = solid.iter().filter(|p| **p == 0x8040c0).count();
        assert!(hit > 1 && solid.iter().zip(&bare).all(|(s, b)| s == b || *s == 0x8040c0), "{shape}");
        for (mode, additive) in [("Alpha", false), ("Additive", true)] {
            for n in [0, 25, 50, 75, 100] {
                let c = game(shape, &format!("blend {mode} {n}"));
                let want: Vec<u32> = solid.iter().zip(&bare).map(|(s, b)| if *s == 0x8040c0 { mixed(additive, *b, *s, percent(n)) } else { *b }).collect();
                assert!(c.px == want, "{shape} {mode} {n}");
            }
        }
    }
}

/// 묶음이 겹치면 방식은 안쪽 것이고 세기는 곱한다. 묶음을 나오면 처음으로 돌아온다
#[test]
fn blend_groups_nest_and_end() {
    let g = Game::new(
        "game \"겹침\" { screen 64 16 } state { n: int[0 to 100] = 50 } tick { }
        draw { background(#404040)
          blend Alpha n {
            rect(0, 0, 4, 4, #ff8000)
            blend Additive { rect(4, 0, 4, 4, #ff8000) }
            blend Additive 50 { rect(8, 0, 4, 4, #ff8000)  blend Alpha 40 { rect(12, 0, 4, 4, #ff8000) } }
            rect(16, 0, 4, 4, #ff8000)
          }
          rect(20, 0, 4, 4, #ff8000)
          blend Additive { rect(24, 0, 4, 4, #ff8000) rect(24, 0, 4, 4, #ff8000) }
          rect(28, 0, 4, 4, #ff8000) }",
    );
    let (bg, c) = (0x404040, 0xff8000);
    let mul = |a: u32, b: u32| (a as f64 * b as f64 / 255.0).round() as u32;
    for n in [0i64, 1, 33, 50, 99, 100] {
        let v = g.view(&format!("n={n}"));
        let out = percent(n);
        let want = [
            mixed(false, bg, c, out),
            mixed(true, bg, c, out),
            mixed(true, bg, c, mul(out, percent(50))),
            mixed(false, bg, c, mul(mul(out, percent(50)), percent(40))),
            mixed(false, bg, c, out),
            c,
            mixed(true, mixed(true, bg, c, 255), c, 255),
            c,
        ];
        for (i, w) in want.iter().enumerate() {
            assert_eq!(at(&v, i as i64 * 4 + 1, 1), *w, "{n} {i}");
        }
    }
    g.proved();
}

/// 아무렇게나 겹친 네모들. 줄을 세우든 아니든, 답은 아래에서 위로 하나씩 섞은 것이다
#[test]
fn layers_of_blending_match_a_plain_fold() {
    let mut r = Rng(12);
    for round in 0..10 {
        let v = blocks(&mut r, 60);
        // 방식 0 불투명, 1 Alpha, 2 Additive 와 세기
        let how: Vec<(i64, i64)> = v.iter().map(|_| (r.below(3) as i64, r.below(101) as i64)).collect();
        let color: Vec<i64> = v.iter().map(|_| r.below(1 << 24) as i64).collect();
        let n = v.len();
        let data = format!(
            "data how[{n}]: int[0 to 2] = {} data force[{n}]: int[0 to 100] = {} data ink[{n}]: int[0 to 16777215] = {}\n",
            list(how.iter().map(|h| h.0)),
            list(how.iter().map(|h| h.1)),
            list(color.iter().copied())
        );
        let one = "{ let c = ink[i] if how[i] == 0 { DRAW } if how[i] == 1 { blend Alpha force[i] { DRAW } } if how[i] == 2 { blend Additive force[i] { DRAW } } }"
            .replace("DRAW", "rect(bx[i], by[i], bw[i], bh[i], c)");
        for sorted in [false, true] {
            let body = if sorted { format!("sorted {{ for i in 0 to LAST {{ layer bl[i] {{ depth bd[i] {one} }} }} }}") } else { format!("for i in 0 to LAST {one}") };
            let g = Game::new(&table(&v, &format!("{data} tick {{ }} draw {{ background(#336699) {body} }}")));
            let mut order: Vec<usize> = (0..n).collect();
            if sorted {
                order.sort_by_key(|i| (v[*i][4], v[*i][5], *i));
            }
            let (w, h) = SCREEN;
            let want: Vec<u32> = (0..w * h)
                .map(|p| {
                    let (x, y) = (p % w, p / w);
                    order.iter().filter(|i| x >= v[**i][0] && y >= v[**i][1] && x < v[**i][0] + v[**i][2] && y < v[**i][1] + v[**i][3]).fold(0x336699, |d, i| match how[*i] {
                        (0, _) => color[*i] as u32,
                        (k, a) => mixed(k == 2, d, color[*i] as u32, percent(a)),
                    })
                })
                .collect();
            assert!(g.view("").px == want, "{round} {sorted}");
        }
    }
}

#[test]
fn wrong_blends_are_explained() {
    let with = |state: &str, body: &str| Game::errors(&format!("game \"x\" {{ screen 64 64 }} state {{ n: int[0 to 200] = 0 {state} }} system s writes n {{ n = 1 }} tick {{ s }} draw {{ {body} }}"));
    assert!(with("", "blend Alpha 100 { } blend Additive { } blend Alpha min(n, 100) { rect(0, 0, 1, 1, #red) }").is_empty());
    for (body, code) in [("blend Multiply { }", "E010"), ("blend Alpha 101 { }", "E013"), ("blend Alpha -1 { }", "E013"), ("blend Alpha true { }", "E015"), ("blend Alpha rand(0 to 9) { }", "E019")] {
        assert_eq!(with("", body), [code], "{body}");
    }
    assert_eq!(Game::errors("game \"x\" { screen 64 64 } system s { blend Alpha { } } tick { s } draw { }"), ["E019"]);
    // 세기가 0~100 을 벗어날 수 있으면 증명하지 못한다
    let g = Game::new("game \"x\" { screen 64 64 } state { n: int[0 to 101] = 0 } system s writes n { n = 101 } tick { s } draw { blend Alpha n { rect(0, 0, 9, 9, #red) } }");
    let p = project::open(&g.0).unwrap().unwrap_or_else(|e| panic!("{}", project::diags(&e)));
    let v = project::verify(&p, Level::Fast);
    assert!(!v.ok() && v.text(&p.p).contains("V01") && v.text(&p.p).contains("세기"), "{}", v.text(&p.p));
    // blend 라는 이름을 쓰던 게임은 그대로 돈다
    assert!(Game::errors(
        "game \"x\" { screen 64 64 } state { blend: int[0 to 9] = 0 Alpha: int[0 to 9] = 1 } system s writes blend { blend = 1 blend += Alpha } tick { s } draw { rect(blend, 0, 1, 1, #red) }"
    )
    .is_empty());
}

/// 비치는 것 아래에 있는 것은 가려진 것이 아니다. 무엇이 무엇 위에 섞였는지 점마다 물을 수 있다
#[test]
fn the_observer_sees_through() {
    let g = Game::new(
        "game \"그림자\" { screen 64 64 } pool men[2] { x: int[0 to 60] } start { spawn men { x: 10 } else { } } tick { }
        draw { background(#204060)
          for m in men { rect(m.x, 10, 8, 8, #ff0000) }
          blend Alpha 40 { rect(8, 8, 12, 12, #000000) }
          blend Additive 50 { circle(40, 40, 6, #ffcc00) }
          blend Alpha 0 { rect(30, 0, 5, 5, #white) }
          rect(40, 8, 4, 4, #38b764)  rect(40, 8, 4, 4, #41a6f6)
          rect(50, 50, 4, 4, #29366f)  blend Additive { rect(50, 50, 4, 4, #ffcc00) } }",
    );
    let mut s = g.open();
    s.step(&Trace::parse(1, "_*5").unwrap().inputs().collect::<Vec<_>>(), None, &mut |_, _| {});
    let man = &watch::inspect(&s, Some("men[0]"), None).unwrap()["now"]["drawn"][0];
    assert!(man.get("covered_part").is_none() && man.get("unseen").is_none() && man["box"] == serde_json::json!([10, 10, 8, 8]), "{man}");
    let all = watch::inspect(&s, None, None).unwrap();
    let find = |k: &str, v: serde_json::Value| all["drawn_in_order"].as_array().unwrap().iter().find(|d| d["blend"][k] == v).cloned().unwrap_or_default();
    assert!(find("strength", 40.into())["box"] == serde_json::json!([8, 8, 12, 12]) && find("mode", "Additive".into())["draw"] == "circle", "{all}");
    assert!(find("strength", 0.into())["unseen"].as_str().unwrap().contains("세기"), "{all}");
    // 불투명한 것에 덮이면 예전처럼 가려진 것이다. 온 힘으로 더한 빛은 덮지 않는다
    assert!(all["drawn_in_order"].as_array().unwrap().iter().filter(|d| d["unseen"].as_str().is_some_and(|u| u.contains("가려짐"))).count() == 1, "{all}");
    let p = watch::inspect(&s, None, Some((12, 12))).unwrap();
    let (top, under) = (&p["painted_by_top_first"][0], &p["painted_by_top_first"][1]);
    assert!(top["blend"] == serde_json::json!({ "mode": "Alpha", "strength": 40 }) && top["mixed"] == serde_json::json!({ "over": "#ff0000", "strength_here": 40 }), "{p}");
    assert!(top["color"] == format!("#{:06x}", mixed(false, 0xff0000, 0, 102)) && p["color"] == top["color"] && under["color"] == "#ff0000" && under.get("mixed").is_none(), "{p}");
    let v = watch::metrics(&s, None, None, &Qa::default()).unwrap();
    assert!(v["engine"]["screen"]["alive_but_unseen"].as_object().unwrap().is_empty() && v["look_here"] == serde_json::json!([]), "{v}");
}

/// 화면이나 창의 끝에 걸친 그림은 걸친 만큼만, 제 점으로 나온다. 점마다 색이 달라서 한 줄이나 한 칸만 어긋나도 드러난다
#[test]
fn a_picture_cut_by_an_edge_keeps_its_own_dots() {
    const W: i64 = 7;
    const H: i64 = 5;
    let color = |x: i64, y: i64| (x * 30 + 20, y * 40 + 30, (x * y * 7 + 9) % 256);
    let dots = |soft: bool| (0..W * H).map(|i| (i % W, i / W)).map(|(x, y)| (color(x, y), if soft { (x * 36 + y) as u8 } else { 255 })).map(|((r, g, b), a)| [r as u8, g as u8, b as u8, a]).collect();
    for (soft, way) in [(false, "blend Alpha 100"), (true, "blend Alpha 100"), (false, "blend Alpha 60"), (false, "blend Additive 100"), (true, "blend Additive 100")] {
        let g = with_art(
            "p.png",
            W as usize,
            H as usize,
            dots(soft),
            &format!(
                "game \"끝\" {{ screen 24 20 }} sprite p = \"p.png\" state {{ x: int[-20 to 40] = 0  y: int[-20 to 40] = 0  back: bool = false }}
                 camera view {{ follow: (0, 0) at: (0, 0) window: (3, 4, 15, 11) }} tick {{ }}
                 draw {{ background(#141e28) {way} {{ in view {{ image(p, x, y, back) }} }} }}"
            ),
        );
        let mix = |d: i64, s: i64, a: i64| match way {
            "blend Alpha 60" => (s * a * 60 / 100 + d * (25500 - a * 60) / 100 + 127) / 255,
            "blend Alpha 100" => (s * a + d * (255 - a) + 127) / 255,
            _ => (d + (s * a + 127) / 255).min(255),
        };
        // 네 끝과 귀퉁이에 걸친 자리, 온전한 자리, 다 나간 자리
        for (x, y) in [(-3, 2), (12, 2), (4, -2), (4, 8), (-6, -4), (14, 10), (5, 3), (-7, 0), (0, 11)] {
            for back in [false, true] {
                let c = g.view(&format!("x={x}, y={y}, back={back}"));
                for (sx, sy) in (0..24 * 20).map(|i| (i % 24, i / 24)) {
                    let (px, py) = (sx - 3 - x, sy - 4 - y);
                    let inside = (3..18).contains(&sx) && (4..15).contains(&sy) && (0..W).contains(&px) && (0..H).contains(&py);
                    let base = (0x14, 0x1e, 0x28);
                    let px = if back { W - 1 - px } else { px };
                    let want = if inside {
                        let ((r, g, b), a) = (color(px, py), if soft { px * 36 + py } else { 255 });
                        (mix(base.0, r, a), mix(base.1, g, a), mix(base.2, b, a))
                    } else {
                        base
                    };
                    let got = at(&c, sx, sy) as i64;
                    let got = (got >> 16, got >> 8 & 255, got & 255);
                    // 60% 는 셈의 차례에 따라 1 까지 다를 수 있다. 정확한 답은 렌더러 안의 시험이 본다
                    let near = |a: i64, b: i64| (a - b).abs() <= (way == "blend Alpha 60") as i64;
                    assert!(near(got.0, want.0) && near(got.1, want.1) && near(got.2, want.2), "{way} soft={soft} x={x} y={y} back={back} ({sx}, {sy}): {got:?} != {want:?}");
                }
            }
        }
    }
}
