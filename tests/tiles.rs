//! 움직이는 타일과 이어지는 지형의 회귀 시험.
//!
//! 답은 엔진과 다른 방법으로 계산한다. 엔진은 모양마다 그림을 미리 만들어 두고 번호로 고르고,
//! 여기서는 점마다 그 점이 속한 쪽과 이웃을 직접 본다. 그림은 점마다 색이 달라서 한 점만 어긋나도 드러난다.

mod common;
use common::*;
use moru::session::Session;
use moru::sim::{Rng, Trace};
use moru::watch;
use serde_json::json;

type P2 = (i64, i64);

/// 그림 n 장을 가로로 늘어놓은 PNG. 점마다 (그림, x, y) 가 색에 적혀 있고, 빈 점도 있다
fn film(n: usize, (w, h): P2) -> (usize, usize, Vec<[u8; 4]>) {
    let (w, h) = (w as usize, h as usize);
    let px = (0..n * w * h).map(|i| (i % (n * w), i / (n * w))).map(|(x, y)| [(x / w + 1) as u8, (x % w) as u8, y as u8, if (x + y * 3) % 7 == 0 { 0 } else { 255 }]).collect();
    (n * w, h, px)
}
/// 그 그림의 그 점. 빈 점이면 없다
fn dot(pic: i64, w: i64, x: i64, y: i64) -> Option<u32> {
    ((pic * w + x + y * 3) % 7 != 0).then_some(((pic + 1) << 16 | x << 8 | y) as u32)
}
fn cuts(n: usize, (w, h): P2) -> String {
    (0..n as i64).map(|i| format!("sprite p{i} = \"film.png\" cut ({}, 0, {w}, {h}) ", i * w)).collect()
}

/// 칸을 하나씩 돌며 점마다 답을 적는다. `pick(칸 x, 칸 y, 오른쪽 반인가, 아래 반인가)` 가 그림의 번호를 준다
struct Plain {
    screen: P2,
    cells: P2,
    right: P2,
    down: P2,
    pic: P2,
}
impl Plain {
    fn paint(&self, at: P2, pick: impl Fn(i64, i64, bool, bool) -> Option<i64>) -> Vec<u32> {
        let ((sw, sh), (w, h), (r, d), (pw, ph)) = (self.screen, self.cells, (self.right, self.down), self.pic);
        let area = r.0 * d.1 - r.1 * d.0;
        let xs = [0, r.0, d.0, r.0 + d.0];
        let (left, wide) = (*xs.iter().min().unwrap(), xs.iter().max().unwrap() - xs.iter().min().unwrap());
        let bottom = [0, r.1, d.1, r.1 + d.1].into_iter().max().unwrap();
        let mut out = vec![0; (sw * sh) as usize];
        for (cx, cy) in (0..h).flat_map(|y| (0..w).map(move |x| (x, y))) {
            let (ox, oy) = (left + (wide - pw).div_euclid(2), bottom - ph);
            for (px, py) in (0..ph).flat_map(|y| (0..pw).map(move |x| (x, y))) {
                let (x, y) = (at.0 + cx * r.0 + cy * d.0 + ox + px, at.1 + cx * r.1 + cy * d.1 + oy + py);
                if x < 0 || y < 0 || x >= sw || y >= sh {
                    continue;
                }
                // 점의 한가운데를 칸의 두 변으로 나눈 비율 (u, v). 반을 넘으면 오른쪽, 아래쪽이다
                let (mx, my) = ((ox + px) as f64 + 0.5, (oy + py) as f64 + 0.5);
                let u = (mx * d.1 as f64 - my * d.0 as f64) / area as f64;
                let v = (r.0 as f64 * my - r.1 as f64 * mx) / area as f64;
                if let Some(c) = pick(cx, cy, u >= 0.5 - 1e-9, v >= 0.5 - 1e-9).and_then(|n| dot(n, pw, px, py)) {
                    out[(y * sw + x) as usize] = c;
                }
            }
        }
        out
    }
}

/// 이어지는 지형의 답. pics 는 4, 5, 16
fn terrain(grid: &[i64], (w, h): P2, with: &[i64], bounded: bool, pics: usize) -> impl Fn(i64, i64, bool, bool) -> Option<i64> {
    let (grid, with) = (grid.to_vec(), with.to_vec());
    move |x, y, right, low| {
        let on = |dx: i64, dy: i64| if (0..w).contains(&(x + dx)) && (0..h).contains(&(y + dy)) { with.contains(&grid[((y + dy) * w + x + dx) as usize]) } else { !bounded };
        if grid[(y * w + x) as usize] != 1 {
            return None;
        }
        if pics == 16 {
            return Some(on(0, -1) as i64 + on(1, 0) as i64 * 2 + on(0, 1) as i64 * 4 + on(-1, 0) as i64 * 8);
        }
        let (dx, dy) = (if right { 1 } else { -1 }, if low { 1 } else { -1 });
        Some(match (on(dx, 0), on(0, dy)) {
            (false, false) => 0,
            (false, true) => 1,
            (true, false) => 2,
            (true, true) if pics == 5 && !on(dx, dy) => 4,
            (true, true) => 3,
        })
    }
}

/// 칸의 모양: 오른쪽, 아래, 그림의 크기
const SHAPES: [(P2, P2, P2); 7] =
    [((8, 0), (0, 8), (8, 8)), ((8, 0), (0, 8), (8, 13)), ((7, 0), (0, 5), (7, 5)), ((9, 0), (0, 6), (5, 9)), ((8, 4), (-8, 4), (16, 8)), ((6, 2), (-2, 5), (9, 7)), ((-6, 2), (1, 4), (7, 7))];

/// 이어지는 지형은 점마다 "이 쪽의 두 변과 모서리" 를 본 것과 같다. 칸의 모양, 그림의 크기와 수, 맵의 끝, 함께 이어지는 칸과 상관없이
#[test]
fn joined_terrain_matches_its_neighbours() {
    let mut r = Rng(3);
    let mut seen = std::collections::BTreeSet::new();
    for (right, down, pic) in SHAPES {
        for pics in [4usize, 5, 16] {
            for bounded in [false, true] {
                for with in [vec![1], vec![1, 2]] {
                    let (w, h) = (9i64, 7i64);
                    let grid: Vec<i64> = (0..w * h).map(|_| if r.below(100) < 62 { 1 } else { r.below(3) as i64 * 2 }).collect();
                    let rows: String = grid.chunks(w as usize).map(|v| format!("\"{}\" ", v.iter().map(|n| ['.', '#', 'D', 'x', 'y'][*n as usize]).collect::<String>())).collect();
                    let names = (0..pics).map(|i| format!("p{i}")).collect::<Vec<_>>().join(", ");
                    let tail = format!("{} {}", if with.len() > 1 { "with 'D'" } else { "" }, if bounded { "bounded" } else { "" });
                    let (fw, fh, px) = film(pics, pic);
                    // 바뀌지 않는 맵, 바뀌지 않는 표, 게임이 바꾸는 배열이 모두 같은 그림이어야 한다
                    let src = format!(
                        "game \"지형\" {{ screen 96 64 }} {} map land {{ {rows} }} data fixed[63]: int[0 to 4] = {g} array live[63]: int[0 to 4] = 0
                         state {{ which: int[0 to 2] = 0 x: int[-99 to 99] = 0 y: int[-99 to 99] = 0 }}
                         tiles a = land right {right:?} down {down:?} {{ '#' = join [{names}] {tail} }}
                         tiles b = fixed wide 9 right {right:?} down {down:?} {{ 1 = join [{names}] {} }}
                         tiles c = live wide 9 right {right:?} down {down:?} {{ 1 = join [{names}] {} }}
                         start {{ for i in 0 to 62 {{ live[i] = fixed[i] }} }} tick {{ }}
                         draw {{ if which == 0 {{ tiles(a, x, y) }} if which == 1 {{ tiles(b, x, y) }} if which == 2 {{ tiles(c, x, y) }} }}",
                        cuts(pics, pic),
                        tail.replace("'D'", "2"),
                        tail.replace("'D'", "2"),
                        g = list(grid.iter().copied()),
                    );
                    let g = with_art("film.png", fw, fh, px, &src);
                    let plain = Plain { screen: (96, 64), cells: (w, h), right, down, pic };
                    for at in [(40, 8), (12, 3), (60, 20)] {
                        let want = plain.paint(at, terrain(&grid, (w, h), &with, bounded, pics));
                        for which in 0..3 {
                            assert!(g.view(&format!("which={which}, x={}, y={}", at.0, at.1)).px == want, "{right:?} {down:?} {pic:?} {pics} {bounded} {with:?} {at:?} {which}");
                        }
                        seen.insert(want);
                    }
                }
            }
        }
    }
    assert!(seen.len() > 200, "{}", seen.len());
}

/// 게임이 칸을 바꾸면 이웃한 칸들도 그 틱에 바로 다시 이어진다. 되감으면 그때의 모양이다
#[test]
fn terrain_follows_a_changing_board() {
    let (w, h, pic) = (8i64, 6i64, (8i64, 8i64));
    let (fw, fh, px) = film(5, pic);
    let g = with_art(
        "film.png",
        fw,
        fh,
        px,
        &format!(
            "game \"판\" {{ screen 64 48 }} {} array land[48]: int[0 to 2] = 1 state {{ n: int[0 to 47] = 0 }}
             system dig writes land, n {{ land[n] = (land[n] + 1) % 3  n = (n + 19) % 48 }} tick {{ dig }}
             tiles ground = land wide 8 size 8 {{ 1 = join [p0, p1, p2, p3, p4] with 2 bounded }} draw {{ tiles(ground) }}",
            cuts(5, pic)
        ),
    );
    g.proved();
    let mut s = g.open();
    s.step(&vec![Default::default(); 150], None, &mut |_, _| {});
    let plain = Plain { screen: (64, 48), cells: (w, h), right: (8, 0), down: (0, 8), pic };
    let mut land = vec![1i64; 48];
    let ticks: Vec<u32> = (0..=150).collect();
    let real = s.frames(&ticks);
    let mut n = 0;
    for (t, c) in real.iter().enumerate() {
        assert!(c.px == plain.paint((0, 0), terrain(&land, (w, h), &[1, 2], true, 5)), "{t}틱");
        land[n] = (land[n] + 1) % 3;
        n = (n + 19) % 48;
    }
    for t in [97, 3, 150, 0, 41] {
        s.goto(t).unwrap();
        assert!(s.frames(&[t])[0].px == real[t as usize].px, "{t}틱으로 되감음");
    }
}

/// 흩뿌린 그림은 씨앗과 자리로만 정해진다. 판이 바뀌어도, 카메라가 움직여도, 다른 컴퓨터에서도 같다
#[test]
fn scattered_pictures_depend_on_the_seed_only() {
    let game = |pick: &str| {
        format!(
            "game \"흩뿌림\" {{ screen 160 160 }} sprite a {{ \"R\" }} sprite b {{ \"G\" }} sprite c {{ \"B\" }} data land[25600]: int[0 to 1] = 1 array live[25600]: int[0 to 1] = 1
             state {{ dx: int[0 to 159] = 0 which: bool = false }} tiles g = land wide 160 size 1 {{ 1 = {pick} }} tiles h = live wide 160 size 1 {{ 1 = {pick} }} tick {{ }}
             draw {{ if which {{ tiles(g, 0 - dx, 0) }} else {{ tiles(h, 0 - dx, 0) }} }}"
        )
    };
    let g = Game::new(&game("[a, b, c] seed 7"));
    let c = g.view("");
    let colors = [0xb13e53u32, 0x38b764, 0x3b5dc9];
    let letter = |p: &u32| colors.iter().position(|c| c == p).map_or('?', |i| ['a', 'b', 'c'][i]);
    // 엔진을 고쳐도 이미 만든 게임의 풀밭이 바뀌면 안 된다
    let first: String = c.px[..40].iter().map(letter).collect();
    assert_eq!(first, PINNED);
    for k in colors {
        let n = c.px.iter().filter(|p| **p == k).count();
        assert!((8200..8870).contains(&n), "고르지 않음: {n}");
    }
    // 가로, 세로, 대각선의 이웃과 같을 확률도 셋 가운데 하나다: 줄무늬가 없다
    for (dx, dy) in [(1, 0), (0, 1), (1, 1), (-1, 1), (2, 0), (0, 2)] {
        let all: Vec<_> = (0..158i64).flat_map(|y| (2..158i64).map(move |x| (x, y))).collect();
        let same = all.iter().filter(|(x, y)| at(&c, *x, *y) == at(&c, x + dx, y + dy)).count() as f64 / all.len() as f64;
        assert!((same - 1.0 / 3.0).abs() < 0.015, "{dx} {dy}: {same}");
    }
    assert!(g.view("which=true").px == c.px);
    let moved = g.view("dx=60, which=true");
    assert!((0..100).all(|x| (0..160).all(|y| at(&moved, x, y) == at(&c, x + 60, y))));
    assert!(Game::new(&game("[a, b, c] seed 8")).view("").px != c.px);
}
const PINNED: &str = "aaabcbcaaccbbbbcbccababbbcbbacacbcccbbba";

/// 도는 타일이 있는 판. 물은 [3, 5, 2] 틱씩 세 장, 횃불은 4틱씩 두 장
fn pond(when: &str, rest: &str) -> Game {
    let (fw, fh, px) = film(8, (8, 8));
    with_art(
        "film.png",
        fw,
        fh,
        px,
        &format!(
            "game \"물가\" {{ screen 96 64 }} {} map land {{ \"~~#*~~#*~~#*~~#*\" \"#~~#*~~#*~~#*~~#\" \"~~~~~~~~~~~~~~~~\" \"*..*..*..*..*..*\" \"~#~#~#~#~#~#~#~#\" \"~~~~****~~~~****\" \"................\" \"~..............~\" }}
             state {{ x: int[0 to 200] = 0  calm: bool = false }} camera view {{ follow: (x, 0) at: (0, 0) snap: true }}
             anim water {when} {{ flow = [p0, p1, p2] every [3, 5, 2]  still = [p3] once }} anim torch {{ burn = [p4, p5] every 4  left = flip burn }}
             tiles ground = land size 8 {{ '~' = water.flow  '#' = p6 }}  tiles lights = land size 8 {{ '*' = torch.left }}
             system go writes x, calm {{ x = (x + 3) % 160  if x == 60 {{ calm = not calm }} }} {rest}",
            cuts(8, (8, 8))
        ),
    )
}
const LAND: [&str; 8] = ["~~#*~~#*~~#*~~#*", "#~~#*~~#*~~#*~~#", "~~~~~~~~~~~~~~~~", "*..*..*..*..*..*", "~#~#~#~#~#~#~#~#", "~~~~****~~~~****", "................", "~..............~"];

/// 물의 나이가 a 틱, 횃불이 b 틱일 때의 화면
fn pond_at(water: i64, torch: i64, camera: i64) -> Vec<u32> {
    let flow = [0, 0, 0, 1, 1, 1, 1, 1, 2, 2][(water % 10) as usize];
    let burn = 4 + torch / 4 % 2;
    let mut out = vec![0; 96 * 64];
    for (i, o) in out.iter_mut().enumerate() {
        let (x, y) = (i as i64 % 96 + camera, i as i64 / 96);
        let Some(c) = LAND[(y / 8) as usize].as_bytes().get((x / 8) as usize) else { continue };
        *o = match c {
            b'~' => dot(flow, 8, x % 8, y % 8),
            b'#' => dot(6, 8, x % 8, y % 8),
            // 뒤집힌 클립
            b'*' => dot(burn, 8, 7 - x % 8, y % 8),
            _ => None,
        }
        .unwrap_or(0);
    }
    out
}

/// 도는 타일은 틱으로만 움직인다. 카메라와 상관없고, 층이 달라도 같은 장이며, 되감으면 같은 장이다
#[test]
fn moving_tiles_follow_the_game_clock() {
    let g = pond("", "tick { go } draw { in view { tiles(ground) tiles(lights) } }");
    g.proved();
    let mut s = g.open();
    s.step(&vec![Default::default(); 300], None, &mut |_, _| {});
    let camera = |s: &Session| s.look(&["view".into()]).unwrap()["view"]["x"].as_i64().unwrap();
    let ticks: Vec<u32> = (0..=300).collect();
    let real = s.frames(&ticks);
    for t in (0..=300u32).rev().step_by(7).chain([0, 1, 2, 3, 8, 10]) {
        s.goto(t).unwrap();
        assert!(real[t as usize].px == pond_at(t as i64, t as i64, camera(&s)), "{t}틱");
        assert!(s.frames(&[t])[0].px == real[t as usize].px, "{t}틱으로 되감음");
        // AI 가 묻는 지금 장도 화면과 같다
        let now = s.tiles("ground").unwrap()["moving"]["water.flow"].clone();
        assert!(
            now["frame"] == [0, 0, 0, 1, 1, 1, 1, 1, 2, 2][(t % 10) as usize]
                && now["frames"] == 3
                && now["this_frame_stays"] == [3, 5, 2][now["frame"].as_u64().unwrap() as usize]
                && now["tiles"].as_array().unwrap().contains(&json!("~")),
            "{t} {now}"
        );
    }
}

/// anim 의 when 은 타일에도 듣는다. 게임이 쓰는 빠르기나 반짝임은 타일을 건드리지 않는다
#[test]
fn moving_tiles_can_be_paused_and_keep_their_own_speed() {
    let g = pond("when not calm", "tick { go } draw { in view { tiles(ground) tiles(lights) } }");
    let mut s = g.open();
    let (mut water, mut x, mut calm) = (0, 0, false);
    for t in 0..=200i64 {
        assert!(s.frames(&[t as u32])[0].px == pond_at(water, t, x), "{t}틱");
        s.step(&[Default::default()], None, &mut |_, _| {});
        // 재생은 다른 system 보다 먼저 돈다: 이 틱이 시작될 때의 값을 본다
        water += !calm as i64;
        x = (x + 3) % 160;
        calm ^= x == 60;
    }
    let g = pond("", "state { hero: torch = torch.burn } system fast writes hero { hero.speed = 300  flash hero #ffffff for 5  blink hero for 9 } tick { go fast } draw { in view { tiles(ground) tiles(lights) } image(hero, 200, 0) }");
    g.proved();
    let mut s = g.open();
    s.step(&vec![Default::default(); 90], None, &mut |_, _| {});
    for t in [1, 7, 33, 90u32] {
        s.goto(t).unwrap();
        assert!(s.frames(&[t])[0].px == pond_at(t as i64, t as i64, (t as i64 * 3) % 160), "{t}틱");
    }
}

/// 물가처럼 이어지면서 도는 지형. 이웃한 칸이 언제나 같은 장이라 이음매가 맞는다
#[test]
fn joined_terrain_can_move() {
    let pic = (8, 8);
    let (fw, fh, px) = film(15, pic);
    let clip = |i: usize| (0..3).map(|k| format!("p{}", i + k * 5)).collect::<Vec<_>>().join(", ");
    let game = |clips: &str, join: &str| {
        format!(
            "game \"물가\" {{ screen 72 56 }} {} map land {{ \"~~~..~~~~\" \"~~~..~..~\" \"..~~~~~~~\" \"~.~.~..~~\" \"~~~~~~~~~\" \"....~....\" \"~~~~~~~.~\" }}
             anim pond {{ {clips} }} tiles water = land size 8 {{ '~' = join [{join}] bounded }} tick {{ }} draw {{ tiles(water) }}",
            cuts(15, pic)
        )
    };
    let clips: String = ["alone", "tall", "wide", "full", "nook"].iter().enumerate().map(|(i, n)| format!("{n} = [{}] every [2, 4, 3] ", clip(i))).collect();
    let g = with_art("film.png", fw, fh, px.clone(), &game(&clips, "pond.alone, pond.tall, pond.wide, pond.full, pond.nook"));
    g.proved();
    let mut s = g.open();
    s.step(&[Default::default(); 40], None, &mut |_, _| {});
    let rows = ["~~~..~~~~", "~~~..~..~", "..~~~~~~~", "~.~.~..~~", "~~~~~~~~~", "....~....", "~~~~~~~.~"];
    let grid: Vec<i64> = rows.iter().flat_map(|r| r.bytes().map(|b| (b == b'~') as i64)).collect();
    let plain = Plain { screen: (72, 56), cells: (9, 7), right: (8, 0), down: (0, 8), pic };
    let mut looks = std::collections::BTreeSet::new();
    for (t, c) in s.frames(&(0..=40).collect::<Vec<_>>()).into_iter().enumerate() {
        let frame = [0, 0, 1, 1, 1, 1, 2, 2, 2][t % 9];
        let shape = terrain(&grid, (9, 7), &[1], true, 5);
        assert!(c.px == plain.paint((0, 0), |x, y, r, l| shape(x, y, r, l).map(|n| n + frame * 5)), "{t}틱");
        looks.insert(c.px);
    }
    assert_eq!(looks.len(), 3);
    // 재생은 하나뿐이다. 모양마다 하나씩 만들면 상태가 헛되이 는다
    let v = s.tiles("water").unwrap();
    assert!(v["moving"].as_object().unwrap().len() == 1 && v["moving"]["pond.alone"]["frames"] == 3, "{v}");
    assert!(v["pictures"]["~"] == json!({ "join": "pond.alone, pond.tall, pond.wide, pond.full, pond.nook", "connects_with": ["~"], "map_edge": "끊김", "looks_at": "네 변과 네 모서리" }), "{v}");
    // 움직이지 않는 그림을 섞어도 된다: 가운데만 도는 물
    let g = with_art("film.png", fw, fh, px, &game(&clips, "p0, p1, p2, pond.full, p4"));
    let mut s = g.open();
    s.step(&[Default::default(); 20], None, &mut |_, _| {});
    for (t, c) in s.frames(&(0..=20).collect::<Vec<_>>()).into_iter().enumerate() {
        let frame = [0, 0, 1, 1, 1, 1, 2, 2, 2][t % 9];
        let shape = terrain(&grid, (9, 7), &[1], true, 5);
        assert!(c.px == plain.paint((0, 0), |x, y, r, l| shape(x, y, r, l).map(|n| if n == 3 { 3 + frame * 5 } else { n })), "{t}틱");
    }
}

/// 화면에 있는 칸만 그린다. 맵이 아무리 커도 그리는 수가 같다
#[test]
fn only_visible_cells_are_drawn() {
    let row = |n: usize| format!("\"{}\" ", "~#".repeat(n / 2));
    let game = |n: usize| {
        let (fw, fh, px) = film(8, (8, 8));
        with_art(
            "film.png",
            fw,
            fh,
            px,
            &format!(
                "game \"큰 맵\" {{ screen 96 64 }} {} map land {{ {} }} anim water {{ flow = [p0, p1] }} state {{ x: int[0 to 9999] = 40 }} camera view {{ follow: (x, x) snap: true }}
                 tiles g = land size 8 {{ '~' = water.flow '#' = join [p2, p3, p4, p5] }} tick {{ }} draw {{ in view {{ tiles(g) }} }}",
                cuts(8, (8, 8)),
                row(n).repeat(n)
            ),
        )
    };
    let count = |g: &Game, x: i64| {
        let mut vm_draws = 0;
        let s = g.set(&format!("x={x}"));
        let v = watch::inspect(&s, None, None).unwrap();
        for d in v["drawn_in_order"].as_array().unwrap() {
            vm_draws += d["tiles"].as_u64().or(d["times"].as_u64()).unwrap_or(1);
        }
        vm_draws
    };
    let (small, big) = (game(24), game(256));
    assert!(small.view("x=88").px == big.view("x=88").px);
    assert!(count(&big, 88) == count(&small, 88) && count(&big, 88) <= 13 * 9, "{} {}", count(&big, 88), count(&small, 88));
}

#[test]
fn tile_mistakes_are_explained() {
    let with = |decl: &str| {
        Game::errors(&format!(
            "game \"x\" {{ screen 32 32 }} sprite a {{ \"RR\" \"RR\" }} sprite b {{ \"GG\" \"GG\" }} sprite big {{ \"GGG\" \"GGG\" }} map level {{ \"#.\" \"D#\" }} array live[4]: int[0 to 9] = 0
             anim w {{ flow = [a, b]  slow = [a, b] every 9  long = [a, b, a]  end = [a, b] once }} anim v {{ flow = [a, b] }} const seed = 3 const bounded = 4
             tiles g = {decl} tick {{ }} draw {{ tiles(g) }}"
        ))
    };
    for ok in [
        "level size 2 { '#' = join [a, a, a, a] with 'D' bounded solid  'D' = a }",
        "level size 2 { '#' = join [w.flow, a, b, w.flow, w.flow] }",
        "level size 2 { '#', 'D' = [w.flow, w.slow, #red] seed 5 solid }",
        // seed, bounded 를 이름으로 쓰던 게임
        "live wide 2 size 2 { 1 = [a, b] seed = b bounded = a }",
        "live wide 2 size 2 { 1 = [a, b] seed seed  bounded = a }",
    ] {
        assert!(with(ok).is_empty(), "{ok}: {:?}", with(ok));
    }
    for (decl, code) in [
        ("level size 2 { '#' = join [a, a, a] }", "E015"),
        ("level size 2 { '#' = join [] }", "E002"),
        ("level size 2 { '#' = join [a, a, a, #red] }", "E015"),
        ("level size 2 { '#' = join [a, a, a, big] }", "E013"),
        ("level size 2 { '#' = join [w.flow, w.slow, a, a] }", "E015"),
        ("level size 2 { '#' = join [w.flow, w.long, a, a] }", "E015"),
        ("level size 2 { '#' = join [w.flow, v.flow, a, a] }", "E015"),
        ("level size 2 { '#' = join [a, a, a, a] with 'DD' }", "E001"),
        ("level size 2 { '#' = w.end }", "E015"),
        ("level size 2 { '#' = w.none }", "E010"),
        ("level size 2 { '#' = nope.flow }", "E010"),
        ("level size 2 { '#' = a.flow }", "E016"),
        ("level size 2 { '#' = w }", "E016"),
        ("level size 2 { '#' = join a }", "E002"),
    ] {
        assert_eq!(with(decl).first().map(|s| s.as_str()), Some(code), "{decl}: {:?}", with(decl));
    }
}

/// 무엇이 어느 칸을 왜 그렇게 그렸는지 AI 가 물을 수 있다
#[test]
fn an_ai_can_ask_about_a_tile() {
    let g = pond("", "tick { go } draw { in view { tiles(ground) tiles(lights) } }");
    let mut s = g.open();
    s.step(&Trace::parse(1, "_*4").unwrap().inputs().collect::<Vec<_>>(), None, &mut |_, _| {});
    let v = watch::inspect(&s, None, Some((10, 20))).unwrap();
    let top = &v["painted_by_top_first"][0];
    assert!(top["draw"] == "tile ground[2, 2] image p1", "{v}");
    let v = watch::inspect(&s, Some("land"), None).unwrap();
    assert!(v["tiles"]["ground"]["moving"]["water.flow"]["frame"] == 1 && v["tiles"]["lights"]["moving"]["torch.left"]["frame"] == 1, "{v}");
}

/// 안내서의 게임은 검수를 통과하고, 적힌 대로 보이고 들린다
#[test]
fn the_guide_example_looks_and_sounds() {
    let doc = include_str!("../docs/LANGUAGE.md").replace("\r\n", "\n");
    let src = doc.split("```moru 소리와 빛\n").nth(1).unwrap().split("```").next().unwrap();
    let g = Game::new(src);
    g.proved();
    let mut s = g.open();
    let v = s.play(&Trace::parse(1, "Down*1, _*1, Right*40").unwrap(), None, &["mixer".into(), "taken".into()], &[]).unwrap();
    assert!(v["sounds"]["pick"]["times"] == 1 && v["sounds"]["step"]["times"] == 1, "{v}");
    assert!(v["look"]["taken"] == true && v["look"]["mixer"] == serde_json::json!({ "master": 100, "music": 40, "sfx": 100 }), "{v}");
    let n = s.tick();
    let c = s.frames(&[n - 1, n]).pop().unwrap();
    let shadow = at(&c, 71, 41);
    assert!(shadow != 0 && shadow != 0x38b764 && shadow != 0xa7f070, "그림자는 풀과 섞인다: {shadow:06x}");
}
