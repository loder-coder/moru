//! 장르 시험: 같은 엔진으로 탑다운, 플랫포머, 쿼터뷰가 되는가.
//!
//! 규칙과 충돌은 증명으로, 카메라·정렬·애니메이션은 실제 화면의 점으로 확인한다.
//! 그리기 문법이 늘어 게임의 draw 를 고쳐 써도 이 시험은 그대로 통과해야 한다.

use moru::project::{self, Level};
use moru::render::Canvas;
use moru::session::{Session, Setup};
use moru::sim::Trace;
use moru::watch::{self, Qa};
use serde_json::Value;
use std::path::PathBuf;

const BROWN: u32 = 0x8a5a3c;
const PINK: u32 = 0xff9bb3;
const BLACK: u32 = 0x1a1c2c;
const RED: u32 = 0xb13e53;
const NAVY: u32 = 0x29366f;
const ORANGE: u32 = 0xef7d57;
const YELLOW: u32 = 0xffcd75;
const VIOLET: u32 = 0x5d275d;
const TEAL: u32 = 0x257179;
const SKY: u32 = 0x41a6f6;

fn dir(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("genres").join(name)
}
fn open(name: &str, set: &str) -> Session {
    Session::open(&dir(name), Setup { set: set.into(), ..Setup::default() }).unwrap_or_else(|e| panic!("{e}"))
}
/// 값을 바꿔 넣은 순간의 화면
fn view(name: &str, set: &str) -> Canvas {
    open(name, set).frames(&[0]).remove(0)
}
fn at(c: &Canvas, x: i64, y: i64) -> u32 {
    c.px[(y * c.w + x) as usize]
}

type Box4 = (i64, i64, i64, i64);

/// 상자 안에서 주인공의 색인 점만 남긴다
fn hero(c: &Canvas, b: Box4, colors: &[u32]) -> Vec<u32> {
    let all = (b.1..b.1 + b.3).flat_map(|y| (b.0..b.0 + b.2).map(move |x| (x, y)));
    all.map(|(x, y)| at(c, x, y)).map(|p| if colors.contains(&p) { p } else { 0 }).collect()
}

/// `b` 가 `a` 를 (dx, dy) 만큼 옮겨 본 화면과 다른 점의 수. 움직이는 것이 있는 상자는 뺀다
fn moved(a: &Canvas, b: &Canvas, dx: i64, dy: i64, skip: &[Box4], look: impl Fn(u32, u32) -> bool) -> (usize, usize) {
    let hidden = |x: i64, y: i64| skip.iter().any(|s| x >= s.0 && y >= s.1 && x < s.0 + s.2 && y < s.1 + s.3);
    let (mut bad, mut seen) = (0, 0);
    for y in 0..a.h {
        for x in 0..a.w {
            let (u, v) = (x + dx, y + dy);
            if (0..a.w).contains(&u) && (0..a.h).contains(&v) && !hidden(x, y) && !hidden(u, v) && look(at(a, u, v), at(b, x, y)) {
                seen += 1;
                bad += (at(a, u, v) != at(b, x, y)) as usize;
            }
        }
    }
    (bad, seen)
}

/// 전부 증명되고, 끝까지 깰 수 있는 기록이 저장소에 있다
fn verified(name: &str) {
    let p = project::open(&dir(name)).unwrap().unwrap_or_else(|e| panic!("{}", project::diags(&e)));
    let v = project::verify(&p, Level::Full);
    assert!(v.ok(), "{}", v.text(&p.p));
    assert!(v.goals.iter().all(|g| g.2), "{name}: 목표 기록(proof/*.trace)이 저장소에 있어야 한다");
}

/// 저장된 클리어 기록에서 잰 지표. 장르마다 다른 이름은 그 게임의 qa.json 에만 있다
fn measured(name: &str, goal: &str) -> (Session, Value) {
    // 기록에 적힌 씨앗으로 돌려야 그 기록이다
    let t = open(name, "").pr.trace(goal).unwrap();
    let mut s = Session::open(&dir(name), Setup { seed: t.seed, ..Setup::default() }).unwrap();
    s.step(&t.inputs().collect::<Vec<_>>(), None, &mut |_, _| {});
    let v = watch::metrics(&s, None, None, &Qa::read(&dir(name)).unwrap()).unwrap();
    let e = &v["engine"];
    assert!(e["goals"][goal]["reached_at"] == s.tick() && v.get("violation").is_none(), "{v}");
    assert!(v["named"]["pairs"].as_array().unwrap().iter().all(|p| p["missed"] == 0), "{v}");
    assert!(e["screen"]["changed_but_screen_same"].get("mode").is_none(), "끝나는 순간이 화면에 보여야 한다: {v}");
    // 멀쩡한 게임의 멀쩡한 플레이에서는 살펴볼 곳이 없다 (맞은 적의 깜빡임도 말하지 않는다)
    assert_eq!(v["look_here"], serde_json::json!([]), "{name}");
    // 방향키만 눌렀으면 그 틱에 반응한다. A 는 뛰는 중이면 듣지 않는 것이 맞다
    let ways = e["keys"].as_object().unwrap().iter().filter(|k| k.0 != "A").filter_map(|k| k.1["not_at_once"].as_array());
    assert!(ways.flatten().filter(|x| x["held_with"].as_array().unwrap().is_empty()).all(|x| x["state_change"] == 1), "{v}");
    (s, v)
}

/// 키를 누르고 있는 동안의 주인공 그림들: (그림, 이어진 틱). 화면에서의 자리는 틱마다 다를 수 있다
fn walk(name: &str, set: &str, keys: &str, n: u32, place: impl Fn(&Session) -> Box4, colors: &[u32]) -> Vec<(Vec<u32>, u32)> {
    let mut s = open(name, set);
    let mut out: Vec<(Vec<u32>, u32)> = vec![];
    for i in Trace::parse(1, &format!("{keys}*{n}")).unwrap().inputs() {
        s.step(&[i], None, &mut |_, _| {});
        let p = hero(&s.frames(&[s.tick()])[0], place(&s), colors);
        match out.last_mut().filter(|l| l.0 == p) {
            Some(l) => l.1 += 1,
            None => out.push((p, 1)),
        }
    }
    out
}

fn mirror(v: &[u32], w: usize) -> Vec<u32> {
    v.chunks(w).flat_map(|r| r.iter().rev().copied()).collect()
}

/// 걷기는 그림 두 장이 8틱씩 번갈고, 반대쪽은 거울처럼 뒤집히고, 멈추면 처음 그림이다
fn two_step(right: &[(Vec<u32>, u32)], left: &[(Vec<u32>, u32)], w: usize) {
    for v in [right, left] {
        assert!(v.len() >= 5 && v[0].0 != v[1].0, "그림 {}번 바뀜", v.len());
        assert!(v[1..v.len() - 1].iter().all(|f| f.1 == 8), "{:?}", v.iter().map(|f| f.1).collect::<Vec<_>>());
        assert!(v.windows(3).all(|f| f[0].0 == f[2].0));
    }
    assert!(right.iter().zip(left).all(|(r, l)| mirror(&r.0, w) == l.0));
}

fn num(s: &Session, k: &str) -> i64 {
    s.look(&[k.into()]).unwrap()[k].as_i64().unwrap()
}

#[test]
fn topdown() {
    verified("topdown");
    let (_, v) = measured("topdown", "can_win");
    let n = &v["named"]["names"];
    // 둘씩 맞아야 사라지는 적 셋: 한 번은 닳고 한 번은 사라진다
    assert!(n["적을 잡음"]["times"] == 3 && n["적이 맞음"]["times"] == 3 && n["이김"]["times"] == 1 && n["끝남"]["times"] == 0, "{v}");
    assert_eq!(n["맞음"]["times"].as_i64().unwrap(), 5 - v["engine"]["states"]["hp"]["to"].as_i64().unwrap_or(5));
    let hero_colors = [BROWN, PINK, BLACK, RED, NAVY];
    // 카메라의 약속: 주인공이 가운데, 세계의 끝에서는 멈춘다
    let place = |x: i64, y: i64| (x - (x + 5 - 80).clamp(0, 160), y - 8 - (y - 60).clamp(0, 120), 10, 14);
    let v = |x: i64, y: i64| view("topdown", &format!("x={x}, y={y}"));
    let any = |_, _| true;
    let (hud, body) = ((0, 0, 40, 10), place(150, 120));
    let (bad, seen) = moved(&v(150, 120), &v(157, 125), 7, 5, &[hud, body], any);
    assert!(bad == 0 && seen > 15_000, "{bad}/{seen}");
    let (bad, seen) = moved(&v(20, 20), &v(26, 24), 0, 0, &[hud, place(20, 20), place(26, 24)], any);
    assert!(bad == 0 && seen > 15_000, "{bad}/{seen}");
    // 정렬: 나무 (8, 8) 의 뒤에 서면 가려지고, 앞에 서면 나무를 가린다
    let alone = hero(&v(100, 120), place(100, 120), &hero_colors);
    let near = |x, y| hero(&v(x, y), place(x, y), &hero_colors);
    let same = |v: &[u32]| alone.iter().zip(v).filter(|(a, b)| **a != 0 && a == b).count();
    let all = alone.iter().filter(|p| **p != 0).count();
    assert_eq!(same(&near(131, 144)), all, "앞에 섰는데 가려짐");
    let behind = near(131, 121);
    assert!(behind[70..].iter().all(|p| *p == 0) && behind[..70] == alone[..70], "허리 아래(7줄부터)만 나뭇잎에 가려져야 한다");
    // 걷기: 네 방향이 서로 다른 그림이고, 좌우는 거울이다
    let on = |s: &Session| place(num(s, "x"), num(s, "y"));
    let go = |k: &str| walk("topdown", "x=100, y=100", k, 40, on, &hero_colors);
    let (r, l, u, d) = (go("Right"), go("Left"), go("Up"), go("Down"));
    two_step(&r, &l, 10);
    assert!(u[0].0 != d[0].0 && u[0].0 != r[0].0 && d[0].0 != r[0].0 && u[0].0 != u[1].0 && d[0].0 != d[1].0);
}

#[test]
fn platformer() {
    verified("platformer");
    let (s, v) = measured("platformer", "can_clear");
    let n = &v["named"]["names"];
    assert!(n["깸"]["times"] == 1 && n["뛴 수"]["times"].as_u64().unwrap() > 0 && n["뛴 수"]["times"] == v["engine"]["sounds"]["jump"], "{v}");
    assert_eq!(n["떨어짐"]["times"].as_i64().unwrap(), num(&s, "falls"));
    let hero_colors = [BROWN, PINK, BLACK, ORANGE, NAVY];
    let place = |x: i64, y: i64| (x - (x + 5 - 80).clamp(0, 480), y, 10, 14);
    let v = |x: i64| view("platformer", &format!("x={x}, y=20"));
    let (a, b) = (v(300), v(320));
    let skip = [place(300, 20)];
    // 카메라와 시차: 땅은 20, 뒷산은 그 절반만 움직인다
    let far = |p: u32| p == SKY || p == TEAL;
    let (bad, seen) = moved(&a, &b, 20, 0, &skip, |p, q| !far(p) || !far(q));
    assert!(bad == 0 && seen > 2_000, "땅 {bad}/{seen}");
    let (bad, seen) = moved(&a, &b, 10, 0, &skip, |p, q| far(p) && far(q));
    assert!(bad == 0 && seen > 5_000, "뒷산 {bad}/{seen}");
    // 애니메이션 상태: 서기, 달리기 두 장, 점프가 서로 다르고 상태를 따라 바뀐다
    let on = |s: &Session| place(num(s, "x"), num(s, "y"));
    let start = "x=100, y=82, ground=true";
    let (r, l) = (walk("platformer", start, "Right", 40, on, &hero_colors), walk("platformer", start, "Left", 40, on, &hero_colors));
    two_step(&r, &l, 10);
    let still = walk("platformer", start, "_", 10, on, &hero_colors);
    assert!(still.len() == 1 && still[0].0 != r[0].0 && still[0].0 != r[1].0);
    let hop = walk("platformer", start, "A", 60, on, &hero_colors);
    assert!(hop.len() == 2 && hop[1].0 == still[0].0 && hop[0].0 != r[0].0 && hop[0].0 != r[1].0, "뛰었다가 선다");
}

#[test]
fn quarter_view() {
    verified("quarter");
    let (_, v) = measured("quarter", "can_win");
    assert!(v["named"]["names"]["보석을 주움"]["times"] == 3 && v["engine"]["sounds"]["pick"] == 3 && v["engine"]["pools"]["gems"]["killed"] == 3, "{v}");
    let hero_colors = [YELLOW, PINK, BLACK, VIOLET, NAVY];
    // 월드의 (x, y) 가 화면에서 서는 자리
    let place = |x: i64, y: i64| {
        let (hx, hy) = (x - y, (x + y).div_euclid(2));
        (hx - 4 - (hx - 80).clamp(-160, 0), hy - 5 - (hy - 60).clamp(-30, 60), 8, 12)
    };
    let v = |x: i64, y: i64| view("quarter", &format!("x={x}, y={y}"));
    // 카메라: 월드에서 (+6, -4) 는 화면에서 (+10, +1)
    let (bad, seen) = moved(&v(70, 90), &v(76, 86), 10, 1, &[place(70, 90)], |_, _| true);
    assert!(bad == 0 && seen > 15_000, "{bad}/{seen}");
    // 깊이: 맵의 모든 자리에서, 화면의 점마다 "앞에 있는 기둥에 덮이는가"를 따로 계산한 답과 같아야 한다.
    // 게임은 숫자 하나(x + y)로 줄을 세우고, 여기서는 상자끼리 어느 쪽이 앞인지 직접 비교한다
    let alone = hero(&v(100, 120), place(100, 120), &hero_colors);
    let level = open("quarter", "").look(&["level".into()]).unwrap()["level"].clone();
    let solid = |cx: i64, cy: i64| level[cy as usize].as_str().unwrap().as_bytes()[cx as usize] == b'#';
    let pillars: Vec<(i64, i64)> = (0..100).map(|i| (i % 10, i / 10)).filter(|c| solid(c.0, c.1)).collect();
    // 기둥 그림의 세로줄 u 는 위쪽 마름모의 꼭대기부터 24점 아래의 바닥까지
    let covers = |u: i64, v: i64| {
        (0..32).contains(&u) && {
            let top = (14 - u.min(31 - u) + 1).max(0) / 2;
            (top..=15 - top + 24).contains(&v)
        }
    };
    let (mut places, mut part, mut none) = (0, 0, 0);
    for (x, y) in (0..400).map(|i| (i % 20 * 8, i / 20 * 8)).filter(|p| p.0 <= 152 && p.1 <= 152) {
        if pillars.iter().any(|c| x + 7 >= c.0 * 16 && x <= c.0 * 16 + 15 && y + 7 >= c.1 * 16 && y <= c.1 * 16 + 15) {
            continue;
        }
        let b = place(x, y);
        let (sx, sy) = (x - y - 4, (x + y) / 2 - 5);
        let hidden = |i: i64| pillars.iter().any(|c| (c.0 * 16 > x + 7 || c.1 * 16 > y + 7) && covers(sx + i % 8 - (c.0 - c.1) * 16 + 16, sy + i / 8 - (c.0 + c.1) * 8 + 24));
        let want: Vec<u32> = alone.iter().enumerate().map(|(i, p)| if hidden(i as i64) { 0 } else { *p }).collect();
        // 화면 밖으로 나가는 자리와 보석이 겹치는 자리는 빼고 본다
        if b.0 < 0 || b.1 < 0 || b.0 + 8 > 160 || b.1 + 12 > 120 || [(148, 20), (20, 132), (132, 148)].iter().any(|g: &(i64, i64)| (g.0 - x).abs() < 16 && (g.1 - y).abs() < 16) {
            continue;
        }
        assert!(hero(&v(x, y), b, &hero_colors) == want, "({x}, {y}) 의 가려짐이 다름");
        places += 1;
        part += (want != alone && want.iter().any(|p| *p != 0)) as i32;
        none += want.iter().all(|p| *p == 0) as i32;
    }
    println!("자리 {places}곳, 일부 가려짐 {part}, 전부 가려짐 {none}");
    assert!(places > 200 && part > 30 && none > 5);
    // 걷기: 화면의 오른쪽 아래와 왼쪽 아래는 서로 거울이고, 위로 가면 등을 보인다
    let on = |s: &Session| place(num(s, "x"), num(s, "y"));
    let go = |k: &str| walk("quarter", "x=152, y=152", k, 40, on, &hero_colors);
    let (r, l, u) = (go("Right"), go("Left"), go("Up"));
    two_step(&r, &l, 8);
    assert!(u[0].0 != r[0].0 && u[0].0 != u[1].0);
}

// ── 겉모습과 소리가 모두 있는 장르 게임 (*_fx). 규칙의 증명은 위의 셋과 똑같이 받는다 ──

/// d 위에 s 를 a(0~1) 만큼 섞은 색. 엔진과 따로 실수로 셈한다. 두 번 반올림한 만큼(1)은 다를 수 있다
fn near(additive: bool, d: u32, s: u32, a: f64, got: u32) -> bool {
    [16, 8, 0].iter().all(|k| {
        let (d, s, g) = ((d >> k & 255) as f64, (s >> k & 255) as f64, (got >> k & 255) as f64);
        ((if additive { (d + s * a).min(255.0) } else { d + (s - d) * a }) - g).abs() <= 1.5
    })
}
fn color(v: &Value) -> u32 {
    u32::from_str_radix(&v.as_str().unwrap()[1..], 16).unwrap()
}
/// 그 점을 칠한 것들. 위에서부터
fn painted(s: &Session, x: i64, y: i64) -> Vec<Value> {
    watch::inspect(s, None, Some((x, y))).unwrap()["painted_by_top_first"].as_array().unwrap().clone()
}
fn names(v: &[Value]) -> Vec<&str> {
    v.iter().map(|d| d["draw"].as_str().unwrap()).collect()
}
/// 도는 타일이 한 바퀴 도는 동안의 장들: (장, 이어진 틱). 되감아도 같은 화면인지도 본다
fn loops(name: &str, layer: &str, clip: &str, ticks: u32) -> Vec<(i64, u32)> {
    let mut s = open(name, "");
    s.step(&vec![Default::default(); ticks as usize], None, &mut |_, _| {});
    let first = s.frames(&(0..=ticks).collect::<Vec<_>>());
    let mut out: Vec<(i64, u32)> = vec![];
    for t in 0..=ticks {
        s.goto(t).unwrap();
        let n = s.tiles(layer).unwrap()["moving"][clip]["frame"].as_i64().unwrap();
        match out.last_mut().filter(|l| l.0 == n) {
            Some(l) => l.1 += 1,
            None => out.push((n, 1)),
        }
    }
    for t in [ticks / 2, 3, ticks, 0] {
        s.goto(t).unwrap();
        assert!(s.frames(&[t])[0].px == first[t as usize].px, "{name}: {t}틱으로 되감음");
    }
    out
}

#[test]
fn topdown_with_looks() {
    verified("topdown_fx");
    let (_, v) = measured("topdown_fx", "can_win");
    let heard = &v["engine"]["sounds"];
    // 둘씩 맞아야 사라지는 적 셋: 맞을 때마다 소리가 나고, 사라질 때는 터지는 소리가 더 난다
    assert!(heard["hit"] == 6 && heard["slain"] == 3 && heard["won"] == 1 && v["named"]["names"]["적을 잡음"]["times"] == 3, "{v}");
    assert_eq!(v["engine"]["mixing"]["had_no_room"], 0);
    // 이어지는 지형: 칸마다 이웃을 보고 고른다. 물의 왼쪽 위 끝, 마루로 이어지는 길, 횃불 옆의 벽
    let s = open("topdown_fx", "x=60, y=100");
    let tile = |x: i64, y: i64| {
        let (cx, cy) = ((60 + 5 - 80).clamp(0, 160), (100 - 60i64).clamp(0, 120));
        names(&painted(&s, x * 16 + 8 - cx, y * 16 + 8 - cy)).join(" / ")
    };
    assert!(tile(2, 3).starts_with("tile ground[2, 3] image ground.~[E S SE].0") || tile(2, 3).contains("ground.~[E S SE]"), "{}", tile(2, 3));
    assert!(tile(3, 3).contains("ground.~[N E S W NE SE SW]"), "안쪽 모서리: {}", tile(3, 3));
    assert!(tile(7, 7).contains("ground.=[E S]"), "{}", tile(7, 7));
    // 물은 네 장이 10틱씩, 모든 칸이 함께 돈다
    assert_eq!(loops("topdown_fx", "ground", "water.alone", 45), [(0, 10), (1, 10), (2, 10), (3, 10), (0, 6)]);
    // 그림자: 발 아래의 땅이 어두워지고, 서 있는 것은 그림자에 물들지 않는다
    let at_feet = painted(&s, 65, 100 + 5 - 40);
    assert!(at_feet[0]["draw"] == "image shadow" && at_feet[0]["blend"] == serde_json::json!({ "mode": "Alpha", "strength": 45 }), "{at_feet:?}");
    let a = at_feet[0]["mixed"]["strength_here"].as_f64().unwrap() / 100.0;
    assert!(a > 0.4 && near(false, color(&at_feet[1]["color"]), 0, a + 0.004, color(&at_feet[0]["color"])), "{at_feet:?}");
    // 불빛: 횃불 둘레가 밝아지기만 한다. 멀어지면 닿지 않는다
    let s = open("topdown_fx", "x=170, y=56");
    let (cx, cy) = (170 + 5 - 80, 0);
    let mut last = 256;
    for far in [0i64, 8, 16, 24] {
        let v = painted(&s, 152 + far - cx, 72 - cy);
        let light = v.iter().find(|d| d["draw"] == "image light").unwrap();
        assert!(light["blend"]["mode"] == "Additive", "{light}");
        let (over, now) = (color(&light["mixed"]["over"]), color(&light["color"]));
        let glow = (now >> 16) - (over >> 16);
        assert!([16, 8, 0].iter().all(|k| now >> k & 255 >= over >> k & 255) && (glow < last || now >> 16 == 255), "{far}: {glow}");
        last = glow.max(1);
    }
    assert!(!names(&painted(&s, 100, 110)).contains(&"image light"));
    // 비치는 그림자 아래에 있다고 적이 가려진 것은 아니다
    assert!(v["engine"]["screen"]["alive_but_unseen"].get("foes").is_none_or(|f| f["unseen"].get("covered").is_none()), "{v}");
}

#[test]
fn platformer_with_looks() {
    verified("platformer_fx");
    let (_, v) = measured("platformer_fx", "can_clear");
    let (n, heard) = (&v["named"]["names"], &v["engine"]["sounds"]);
    assert!(n["깸"]["times"] == 1 && n["뛴 수"]["times"] == heard["jump"] && heard["thud"].as_u64().unwrap() >= heard["jump"].as_u64().unwrap() && heard["arrive"] == 1, "{v}");
    assert_eq!(loops("platformer_fx", "fire", "lava.alone", 40), [(0, 9), (1, 9), (2, 9), (3, 9), (0, 5)]);
    // 용암에 빠지면: 폭발하는 소리와 빛, 서른 틱 뒤에 처음 자리
    let mut s = open("platformer_fx", "x=443, y=96");
    let go = |s: &mut Session, t: &str| s.step(&Trace::parse(1, t).unwrap().inputs().collect::<Vec<_>>(), None, &mut |_, _| {});
    go(&mut s, "_*18");
    let fell = watch::events(&s, Some(0), None, &["falls".into(), "sound boom".into(), "burnt".into()], 50).unwrap();
    assert!(fell["events"].as_array().unwrap().iter().any(|e| e["what"] == "sound boom"), "{fell}");
    let v = painted(&s, 80, 112);
    let blast = v.iter().find(|d| d["draw"].as_str().unwrap().contains("blast.boom")).unwrap_or_else(|| panic!("{v:?}"));
    assert!(blast["blend"]["mode"] == "Additive" && color(&blast["color"]) >> 16 >= color(&blast["mixed"]["over"]) >> 16, "{v:?}");
    go(&mut s, "_*40");
    assert!(num(&s, "x") == 24 && num(&s, "falls") == 1 && num(&s, "burnt") == 0);
    // 내려설 때의 먼지는 비친다
    let mut s = open("platformer_fx", "");
    go(&mut s, "_*6, A*1, _*60");
    let landed = watch::events(&s, Some(8), None, &["sound thud".into()], 9).unwrap()["events"][0]["tick"].as_u64().unwrap() as u32;
    s.goto(landed + 1).unwrap();
    let all = watch::inspect(&s, Some("puffs"), None).unwrap();
    assert!(all["now"]["all"][0]["drawn"][0]["blend"] == serde_json::json!({ "mode": "Alpha", "strength": 80 }), "{all}");
    // 음악의 크기: 음악만 바뀌고, 다시 틀지 않으며, 게임의 일에는 닿지 않는다
    let (mut a, mut b) = (open("platformer_fx", ""), open("platformer_fx", ""));
    go(&mut a, "Right*20, Right+Down*1, Right*10, Right+Down*1, Right*30");
    go(&mut b, "Right*62");
    let mix = |s: &Session| s.look(&["mixer".into()]).unwrap()["mixer"].clone();
    assert!(mix(&a) == serde_json::json!({ "master": 100, "music": 20, "sfx": 85 }) && mix(&b)["music"] == 60);
    assert!(num(&a, "x") == num(&b, "x") && num(&a, "y") == num(&b, "y"));
    let e = watch::events(&a, Some(0), None, &["music theme".into(), "volume music".into(), "sound softer".into()], 50).unwrap();
    let e: Vec<&str> = e["events"].as_array().unwrap().iter().map(|e| e["what"].as_str().unwrap()).collect();
    assert_eq!((e.iter().filter(|w| **w == "music theme").count(), e.iter().filter(|w| **w == "volume music").count(), e.iter().filter(|w| **w == "sound softer").count()), (1, 2, 2), "{e:?}");
}

#[test]
fn quarter_view_with_looks() {
    verified("quarter_fx");
    let (_, v) = measured("quarter_fx", "can_win");
    let heard = &v["engine"]["sounds"];
    assert!(heard["pick"] == 3 && heard["gone"] == 2 && heard["won"] == 1 && heard["spell"] == v["named"]["names"]["마법을 씀"]["times"], "{v}");
    assert_eq!(loops("quarter_fx", "over", "pool_water.alone", 50), [(0, 12), (1, 12), (2, 12), (3, 12), (0, 3)]);
    // 마름모 칸도 맵의 네 이웃으로 이어진다
    let s = open("quarter_fx", "x=60, y=112, cast=30");
    let place = |x: i64, y: i64| {
        let (hx, hy) = (x - y, (x + y).div_euclid(2));
        let (cx, cy) = ((60 - 112 - 80i64).clamp(-160, 0), (86 - 60i64).clamp(-30, 60));
        (hx - cx, hy - cy)
    };
    let cell = |x: i64, y: i64| {
        let (sx, sy) = place(x * 16 + 8, y * 16 + 8);
        names(&painted(&s, sx, sy)).join(" / ")
    };
    assert!(cell(4, 5).contains("over.~[N E NE]"), "{}", cell(4, 5));
    // 오른쪽만 이끼이고 아래는 기둥이다. 그 오른쪽 칸은 왼쪽과 아래가 이끼다
    assert!(cell(1, 5).contains("over.,[E]") && cell(2, 5).contains("over.,[S W]"), "{} {}", cell(1, 5), cell(2, 5));
    // 마법진은 서 있는 것 모두의 아래, 몸의 빛은 모두의 위
    let (hx, hy) = place(60, 112);
    let on_body = painted(&s, hx, hy);
    let order = names(&on_body);
    let rank = |w: &str| order.iter().position(|n| n.contains(w)).unwrap_or_else(|| panic!("{w}: {order:?}"));
    assert!(rank("aura") < rank("front0") && rank("front0") < rank("slab"), "{order:?}");
    assert!(on_body[rank("aura")]["blend"] == serde_json::json!({ "mode": "Additive", "strength": 60 }), "{on_body:?}");
    // 기둥 (5, 7) 에 가려지는 마법진: 기둥이 위에 있고 그 아래에는 마법진이 있다
    let hidden = (hx - 24..hx + 24).flat_map(|x| (hy - 6..hy + 18).map(move |y| (x, y))).filter(|(x, y)| {
        let v = painted(&s, *x, *y);
        let n = names(&v);
        let find = |w: &str| n.iter().position(|d| d.contains(w));
        find("image pillar").zip(find("rune.turn")).is_some_and(|(p, r)| p < r)
    });
    assert!(hidden.take(20).count() == 20, "마법진이 기둥 뒤로 들어가지 않음");
}
