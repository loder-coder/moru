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
    let mut s = open(name, "");
    let t = s.pr.trace(goal).unwrap();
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
