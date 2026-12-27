//! 화면 한 장을 그리는 시간을 잰다: `cargo bench --bench render` (1분 안쪽).
//! 한 부분만 재려면 `-- tiles`, `-- maps`, `-- entities`, `-- mixed`, `-- games`.
//! 다른 판의 장르 게임과 견주려면 그 폴더를 준다: `-- games C:/옛것/genres`.
//!
//! 틱마다 카메라가 움직이며 한 장씩 그린다. 창에 띄우는 시간은 빠지고, 틱(애니메이션과 카메라의 계산)은 따로 적는다.
//! 같은 것을 세 번 재서 평균은 가운데 값과 가장 작은/큰 값을 함께 적는다. 결과는 docs/RENDERING_ARCHITECTURE.md 에 옮긴다.
//! 시간은 컴퓨터마다 다르므로 CI 에서는 돌지 않는다. 그림이 맞는지는 tests/render.rs 가 지킨다.

use moru::code::{compile, Code};
use moru::project;
use moru::render::Canvas;
use moru::vm::{Input, Vm};
use std::alloc::{GlobalAlloc, Layout, System};
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::time::Instant;

struct Count;
static CALLS: AtomicUsize = AtomicUsize::new(0);
unsafe impl GlobalAlloc for Count {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        CALLS.fetch_add(1, Relaxed);
        System.alloc(l)
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        System.dealloc(p, l)
    }
}
#[global_allocator]
static A: Count = Count;

/// 480x270 화면의 게임. 땅은 `cell` 점짜리 칸을 `layers` 겹으로 빈틈없이, 나무는 칸 여섯에 하나꼴로 개체와 함께 줄을 선다
struct Scene {
    map: usize,
    cell: i64,
    layers: usize,
    trees: bool,
    entities: usize,
    /// 땅을 엔진의 tiles 가 아니라 draw 의 반복문으로 그린다 (보이는 칸만 돈다)
    by_hand: bool,
}

impl Scene {
    fn source(&self) -> String {
        let (n, cell, world) = (self.map, self.cell, self.map as i64 * self.cell);
        let art = |w: i64, h: i64, f: &dyn Fn(i64, i64) -> char| (0..h).map(|y| format!("\"{}\" ", (0..w).map(|x| f(x, y)).collect::<String>())).collect::<String>();
        let rows: String = (0..n).map(|y| format!("\"{}\"\n", (0..n).map(|x| if (x * 7 + y * 13) % 6 == 0 { 'T' } else { '.' }).collect::<String>())).collect();
        let ground: String = (0..self.layers).map(|i| format!("tiles ground{i} = level size {cell} {{ '.', 'T' = [grass, moss] }}\n")).collect();
        let draw: String = if self.by_hand {
            format!(
                "for ty in view.y / {cell} to view.y / {cell} + 270 / {cell} + 1 {{ for tx in view.x / {cell} to view.x / {cell} + 480 / {cell} + 1 {{
                   if tx >= 0 and ty >= 0 and tx < {n} and ty < {n} {{ if (tx + ty) % 2 == 0 {{ image(grass, tx * {cell} - view.x, ty * {cell} - view.y) }} else {{ image(moss, tx * {cell} - view.x, ty * {cell} - view.y) }} }} }} }}"
            )
        } else {
            (0..self.layers).map(|i| format!("in view {{ tiles(ground{i}) }} ")).collect()
        };
        let entities = self.entities.max(1);
        format!(
            "game \"그리기\" {{ screen 480 270 fps 60 }}
map level {{ {rows} }}
sprite grass {{ {} }}
sprite moss {{ {} }}
sprite tree {{ {} }}
sprite man0 {{ {} }}
sprite man1 {{ {} }}
anim walk {{ right = [man0, man1] every 8  left = flip right }}
{ground}tiles trees = level size {cell} {{ 'T' = tree }}
state {{ born: bool = false  x: int[0 to {world}] = {}  y: int[0 to {world}] = {}  t: int[0 to 100000] = 0 }}
pool ones[{entities}] {{ x: int[0 to {world}]  y: int[0 to {world}]  look: walk }}
camera view {{ follow: (x, y)  bounds: (0, 0, {world}, {world}) }}
// 개체는 언제나 화면 안에 있다: 카메라와 함께 움직인다
system birth when not born writes born, ones, random {{ born = true
  for i in 1 to {} {{ spawn ones {{ x: clamp(x + rand(-230 to 230), 0, {world}), y: clamp(y + rand(-120 to 120), 0, {world}), look: if i % 2 == 0 then walk.left else walk.right }} else {{ }} }} }}
system go writes x, y, t, ones {{ t = min(t + 1, 100000)
  let d = if t / 120 % 2 == 0 then 1 else -1
  x = clamp(x + d, 0, {world})  y = clamp(y + d, 0, {world})
  for o in ones {{ o.x = clamp(o.x + d, 0, {world})  o.y = clamp(o.y + d, 0, {world}) }} }}
tick {{ birth go }}
draw {{ background(#black) {draw}
  in view {{ sorted {{ {} for o in ones {{ image(o.look, o.x - 8, o.y - 16) }} }} }} }}",
            art(cell, cell, &|x, y| if (x * 3 + y * 5) % 11 == 0 { 'L' } else { 'G' }),
            art(cell, cell, &|x, y| if (x * 5 + y * 3) % 13 == 0 { 'G' } else { 'T' }),
            art(cell, cell * 3 / 2, &|x, y| if y < cell || (x - cell / 2).abs() < 3 { 'U' } else { '.' }),
            art(16, 16, &|x, y| if (x - 8).abs() + (y - 8).abs() < 9 { 'R' } else { '.' }),
            art(16, 16, &|x, y| if (x - 8).abs() + (y - 7).abs() < 9 { 'O' } else { '.' }),
            world / 2,
            world / 2,
            self.entities,
            if self.trees { "tiles(trees)" } else { "" },
        )
    }
}

/// (평균, p95, p99) 마이크로초
fn stats(mut v: Vec<f64>) -> [f64; 3] {
    v.sort_by(f64::total_cmp);
    let at = |p: f64| v[((v.len() as f64 * p) as usize).min(v.len() - 1)];
    [v.iter().sum::<f64>() / v.len() as f64, at(0.95), at(0.99)]
}

fn measure(name: &str, visible: &str, c: &Code, keys: u16, frames: usize) {
    const ROUNDS: usize = 3;
    let mut rounds: Vec<([f64; 3], f64, usize)> = vec![];
    for _ in 0..ROUNDS {
        let mut vm = Vm::new(c, 1, true);
        vm.begin().unwrap();
        let mut cv = Canvas::new(c.w, c.h);
        let input = Input { keys, mx: 0, my: 0 };
        let (mut draws, mut ticks) = (Vec::with_capacity(frames), Vec::with_capacity(frames));
        let mut calls = 0;
        for i in 0..frames + 60 {
            let t = Instant::now();
            vm.tick(input).unwrap_or_else(|v| panic!("{name}: {}", v.what));
            let tick = t.elapsed().as_secs_f64() * 1e6;
            let before = CALLS.load(Relaxed);
            let t = Instant::now();
            vm.draw(&mut cv).unwrap_or_else(|v| panic!("{name}: {}", v.what));
            let draw = t.elapsed().as_secs_f64() * 1e6;
            if i >= 60 {
                calls += CALLS.load(Relaxed) - before;
                draws.push(draw);
                ticks.push(tick);
            }
        }
        rounds.push((stats(draws), stats(ticks)[0], calls));
    }
    rounds.sort_by(|a, b| a.0[0].total_cmp(&b.0[0]));
    let mid = &rounds[ROUNDS / 2];
    let span = (rounds[0].0[0], rounds[ROUNDS - 1].0[0]);
    let ms = |us: f64| format!("{:.3}", us / 1e3);
    println!("| {name} | {visible} | {} ({}~{}) | {} | {} | {} | {:.1} |", ms(mid.0[0]), ms(span.0), ms(span.1), ms(mid.0[1]), ms(mid.0[2]), ms(mid.1), mid.2 as f64 / frames as f64);
}

fn main() {
    let mut words = std::env::args().skip(1).filter(|a| !a.starts_with('-'));
    let (part, folder) = (words.next(), words.next());
    let want = |p: &str| part.as_deref().is_none_or(|w| w == p);
    let tmp = std::env::temp_dir().join(format!("moru-draw-{}", std::process::id()));
    let build = |s: &Scene| {
        std::fs::create_dir_all(tmp.join("src")).unwrap();
        std::fs::write(tmp.join("src/game.moru"), s.source()).unwrap();
        let p = project::open(&tmp).unwrap().unwrap_or_else(|e| panic!("{}", project::diags(&e)));
        compile(&p.p, true)
    };
    let head = |t: &str| println!("\n### {t}\n\n| 장면 | 보이는 것 | 그리기 평균 ms (세 번의 범위) | p95 | p99 | 틱 평균 ms | 장마다 할당 |\n|---|---|--:|--:|--:|--:|--:|");
    let base = Scene { map: 128, cell: 16, layers: 1, trees: false, entities: 0, by_hand: false };
    // 화면에 걸치는 칸의 수 (끝에 반쯤 걸친 칸까지)
    let seen = |cell: i64, layers: usize| (480 / cell + 1) * (270 / cell + (270 % cell > 0) as i64 + 1) * layers as i64;
    let tiles = |cell, layers| (Scene { cell, layers, ..base }, format!("타일 {}", seen(cell, layers)));
    if want("tiles") {
        head("타일");
        let (s, v) = tiles(16, 1);
        measure("16점 칸 한 겹", &v, &build(&s), 0, 1500);
        measure("같은 화면을 draw 의 반복문으로", &v, &build(&Scene { by_hand: true, ..s }), 0, 1000);
        let (s, v) = tiles(8, 1);
        measure("8점 칸 한 겹", &v, &build(&s), 0, 1000);
        let (s, v) = tiles(8, 5);
        measure("8점 칸 다섯 겹", &v, &build(&s), 0, 500);
    }
    if want("maps") {
        head("맵의 크기 (16점 칸, 보이는 칸은 같다)");
        for map in [64, 128, 256] {
            measure(&format!("{map}x{map} = {}칸", map * map), "타일 558", &build(&Scene { map, ..base }), 0, 1000);
        }
    }
    if want("entities") {
        head("애니메이션하는 개체 (16x16, 정렬)");
        for entities in [64, 128, 512] {
            measure(&format!("개체 {entities}"), &format!("개체 {entities}"), &build(&Scene { layers: 0, entities, ..base }), 0, 1000);
        }
    }
    if want("mixed") {
        head("타일 + 나무(정렬) + 개체(정렬)");
        for (cell, layers, entities) in [(16, 1, 64), (16, 1, 128), (16, 1, 512), (8, 1, 128), (8, 5, 512)] {
            let (s, v) = tiles(cell, layers);
            measure(&format!("{v}, 개체 {entities}"), &format!("{v} + 나무 {} + 개체 {entities}", seen(cell, 1) / 6), &build(&Scene { trees: true, entities, ..s }), 0, 500);
        }
    }
    if want("games") {
        head("진짜 게임 (160x120)");
        for g in ["topdown", "platformer", "quarter"] {
            let from = folder.as_ref().map_or(Path::new(env!("CARGO_MANIFEST_DIR")).join("genres"), |f| f.into());
            let p = project::open(&from.join(g)).unwrap().unwrap_or_else(|_| panic!("{g}"));
            measure(g, "-", &compile(&p.p, true), 1 << 1, 3000);
        }
    }
    let _ = std::fs::remove_dir_all(&tmp);
}
