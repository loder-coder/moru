//! 장면: 게임이 말한 그리기를 화면에 칠할 순서와 자리로 바꾼다. 카메라, 깊이 정렬, 타일이 여기서 만난다.
//!
//! 게임의 상태는 읽지도 바꾸지도 않는다. 받는 것은 그리기 명령의 값뿐이고, 내는 것은 화면의 점 좌표로 된
//! 명령(Paint)이다. 정렬에 쓰는 깊이는 언제나 **카메라를 빼기 전의** 값이라 카메라가 어디 있든 순서가 같다.

use crate::code::{FlowL, LayerL};
use crate::ir::{Draw, Pic, Scope, SpriteD};
use crate::render::{dim, font, Canvas, Style};
use crate::vm::{Seen, What};

/// 화면에 칠할 것 하나. 좌표는 화면의 점
#[derive(Clone, Debug, PartialEq)]
pub struct Paint {
    pub draw: Draw,
    pub args: [i64; 5],
    pub text: String,
    pub style: Style,
    /// 타일이면 층의 번호와 칸
    pub tile: Option<(u16, u16, u16)>,
    /// 줄을 섰으면 층과 깊이
    pub rank: Option<[i64; 2]>,
}

/// 지금 열려 있는 묶음들이 정한 것
#[derive(Clone, Copy)]
struct Pen {
    /// 화면의 왼쪽 위에 오는 좌표
    from: [i64; 2],
    style: Style,
    layer: i64,
    /// 없으면 그림의 아래 끝
    depth: Option<i64>,
    sorting: bool,
}

/// 어느 문장이 무엇을 돌며 그렸는가. 지켜볼 때만 있다
pub type Whence = (Vec<u32>, Vec<u32>);

/// 그릴 것 하나: 명령, 값, 글자, 타일이면 그 칸
type Shape<'a> = (Draw, [i64; 5], &'a str, Option<(u16, u16, u16)>);

/// 한 장을 그리는 동안의 자리. 장마다 새로 만들지 않고 다시 쓴다
#[derive(Default)]
pub struct Scene {
    pens: Vec<Pen>,
    /// 정렬을 기다리는 그림들
    queue: Vec<(Paint, Option<Whence>)>,
    /// 층, 깊이, 순서를 수 하나로 이은 것. 마지막 32비트가 queue 의 번호라서 같은 값이 없다
    keys: Vec<u128>,
}

/// 층이 먼저, 다음이 깊이, 둘 다 같으면 먼저 그린 것이 아래
fn key(layer: i64, depth: i64, n: usize) -> u128 {
    let layer = layer.clamp(i32::MIN as i64, i32::MAX as i64) as i32 as u32 ^ 1 << 31;
    (layer as u128) << 96 | ((depth as u64 ^ 1 << 63) as u128) << 32 | n as u128
}

/// 좌표 (x, y) 가 인자의 어디에 있는가
fn shift(d: Draw, a: &mut [i64; 5], [x, y]: [i64; 2]) {
    match d {
        Draw::Background => {}
        Draw::Centered => a[0] = a[0].saturating_sub(y),
        _ => {
            a[0] = a[0].saturating_sub(x);
            a[1] = a[1].saturating_sub(y);
            if d == Draw::Line {
                a[2] = a[2].saturating_sub(x);
                a[3] = a[3].saturating_sub(y);
            }
        }
    }
}

/// 차지하는 네모: 왼쪽, 위, 오른쪽, 아래. 배경은 끝이 없다
fn span(d: Draw, a: &[i64; 5], text: &str, sprites: &[SpriteD]) -> [i64; 4] {
    let of = |x: i64, y: i64, w: i64, h: i64| [x, y, x.saturating_add(w), y.saturating_add(h)];
    // 글자는 줄마다 높이 + 1
    let tall = |size: i64| {
        let n = text.matches('\n').count() as i64;
        (font().h as i64 * (n + 1) + n) * size.clamp(1, 8)
    };
    match d {
        Draw::Background | Draw::Tiles(_) | Draw::Pick => [i64::MIN, i64::MIN, i64::MAX, i64::MAX],
        Draw::Rect | Draw::Frame => of(a[0], a[1], a[2], a[3]),
        Draw::Circle => [a[0].saturating_sub(a[2]), a[1].saturating_sub(a[2]), a[0].saturating_add(a[2]).saturating_add(1), a[1].saturating_add(a[2]).saturating_add(1)],
        Draw::Line => [a[0].min(a[2]), a[1].min(a[3]), a[0].max(a[2]).saturating_add(1), a[1].max(a[3]).saturating_add(1)],
        Draw::Image(s) => of(a[0], a[1], sprites[s].w, sprites[s].h),
        Draw::Text => of(a[0], a[1], font().width(text) * a[3].clamp(1, 8), tall(a[3])),
        Draw::Centered => [i64::MIN, a[0], i64::MAX, a[0].saturating_add(tall(a[2]))],
    }
}

/// lo < t * step + from < hi 인 정수 t 의 처음과 끝. 없으면 처음이 더 크다
fn between(step: i64, from: i64, lo: i64, hi: i64) -> (i64, i64) {
    match step.signum() {
        0 if lo < from && from < hi => (i64::MIN, i64::MAX),
        0 => (1, 0),
        1 => ((lo - from).div_euclid(step) + 1, (hi - from - 1).div_euclid(step)),
        _ => between(-step, -from, -hi, -lo),
    }
}

impl Scene {
    pub fn open(&mut self, cv: &Canvas) {
        self.pens.clear();
        self.queue.clear();
        self.keys.clear();
        self.pens.push(Pen { from: [0, 0], style: Style::plain([0, 0, cv.w, cv.h]), layer: 0, depth: None, sorting: false });
    }

    /// 묶음을 연다. 묶음은 언제나 바르게 겹친다 (문법이 그렇고, draw 에는 부르거나 빠져나가는 문장이 없다)
    pub fn begin(&mut self, s: Scope, v: [i64; 2]) {
        let mut p = *self.pens.last().unwrap();
        match s {
            Scope::View([x, y, w, h]) => {
                let [x, y, w, h] = [x, y, w, h].map(i64::from);
                p.from = [v[0].saturating_sub(x), v[1].saturating_sub(y)];
                let [l, t, r, b] = p.style.clip;
                p.style.clip = [l.max(x), t.max(y), r.min(x + w), b.min(y + h)];
            }
            Scope::Sorted => (p.sorting, p.layer, p.depth) = (true, 0, None),
            Scope::Depth => p.depth = Some(v[0]),
            Scope::Layer => p.layer = v[0],
            Scope::Flash if v[1] != 0 => p.style.ink = Some(v[0] as u32 & 0xffffff),
            Scope::Blend(b) => {
                p.style.blend = b;
                // 퍼센트를 255 로 고친 뒤 바깥의 세기와 곱한다
                p.style.alpha = dim(p.style.alpha, ((v[0].clamp(0, 100) * 255 + 50) / 100) as u8);
            }
            Scope::Flash | Scope::Made => {}
        }
        self.pens.push(p);
    }

    /// 묶음을 닫는다. 정렬 묶음이면 줄을 세워 칠한다
    pub fn end(&mut self, cv: &mut Canvas, sprites: &[SpriteD], mut watch: Option<&mut Vec<Seen>>) {
        let sorting = self.pens.pop().unwrap().sorting;
        if !sorting || self.pens.last().unwrap().sorting {
            return;
        }
        self.keys.sort_unstable();
        for k in &self.keys {
            let (p, from) = &mut self.queue[*k as u32 as usize];
            if let (Some(w), Some((lines, near))) = (&mut watch, from.take()) {
                w.push(Seen { what: What::Draw(Box::new(p.clone())), lines, near });
            }
            cv.paint(p.draw, &p.args, &p.text, &p.style, sprites);
        }
        self.queue.clear();
        self.keys.clear();
    }

    /// 그리기 하나. 정렬 묶음 안이면 기다리고 아니면 바로 칠한다
    #[allow(clippy::too_many_arguments)]
    pub fn put(&mut self, cv: &mut Canvas, sprites: &[SpriteD], mut d: Draw, mut a: [i64; 5], text: &str, whence: Option<Whence>, watch: Option<&mut Vec<Seen>>) {
        if d == Draw::Pick {
            (d, a[2]) = (Draw::Image((a[3] >> 1) as usize), a[2] ^ (a[3] & 1));
        }
        let foot = if self.pens.last().unwrap().sorting { span(d, &a, text, sprites)[3] } else { 0 };
        self.lay(cv, sprites, (d, a, text, None), foot, whence, watch);
    }

    /// 타일 층에서 보이는 칸들만. `mem` 은 게임이 바꾸는 배열을 읽는 데 쓴다
    #[allow(clippy::too_many_arguments)]
    pub fn tiles(&mut self, cv: &mut Canvas, sprites: &[SpriteD], (l, flows): (&LayerL, &[FlowL]), no: u16, mem: &[i64], at: [i64; 2], whence: Option<Whence>, mut watch: Option<&mut Vec<Seen>>) {
        let pen = *self.pens.last().unwrap();
        let clip = pen.style.clip;
        // 칸의 꼭짓점이 이 사이(끝은 빼고)에 있어야 보인다. 멀리 있어도 넘치지 않게 자른다
        let far = |n: i64| n.clamp(-1 << 40, 1 << 40);
        let edge = [0, 1].map(|a| {
            let base = far(pen.from[a].saturating_sub(at[a]));
            (base + clip[a] - l.reach[a + 2], base + clip[a + 2] - l.reach[a])
        });
        for y in 0..l.h {
            let of = |a: usize| between(l.right[a], y * l.down[a], edge[a].0, edge[a].1);
            let (p, q) = (of(0), of(1));
            for x in p.0.max(q.0).max(0)..=p.1.min(q.1).min(l.w - 1) {
                let Some(pic) = l.pic(x, y, mem) else { continue };
                let corner = [0, 1].map(|a| at[a].saturating_add(x * l.right[a] + y * l.down[a]));
                let image = |s: usize, flip: i64| {
                    let [dx, dy] = l.place(sprites[s].w, sprites[s].h);
                    (Draw::Image(s), [corner[0].saturating_add(dx), corner[1].saturating_add(dy), flip, 0, 0])
                };
                let (d, a) = match pic {
                    Pic::Sprite(s) => image(s, 0),
                    Pic::Flow(f) => {
                        let n = flows[f].pics[mem[flows[f].at as usize] as usize];
                        image((n >> 1) as usize, n & 1)
                    }
                    Pic::Color(c) => (Draw::Rect, [corner[0], corner[1], l.right[0], l.down[1], c as i64]),
                };
                // 네모 칸은 아래 변, 마름모 칸은 가운데의 가장 넓은 줄이 땅에 닿는 자리다
                let foot = corner[1].saturating_add(l.right[1].max(l.down[1]));
                self.lay(cv, sprites, (d, a, "", Some((no, x as u16, y as u16))), foot, whence.clone(), watch.as_deref_mut());
            }
        }
    }

    /// 세계의 자리에 하나를 놓는다. foot 은 깊이를 따로 정하지 않았을 때의 깊이
    fn lay(&mut self, cv: &mut Canvas, sprites: &[SpriteD], (d, mut a, text, tile): Shape, foot: i64, whence: Option<Whence>, watch: Option<&mut Vec<Seen>>) {
        let pen = self.pens.last().unwrap();
        let depth = pen.depth.unwrap_or(foot);
        shift(d, &mut a, pen.from);
        let [l, t, r, b] = pen.style.clip;
        let [x0, y0, x1, y1] = span(d, &a, text, sprites);
        // 보이지 않는 것은 줄에 세우지도 않는다. 지켜볼 때는 "화면 밖에 그렸다" 도 알아야 하므로 남긴다
        if whence.is_none() && (x0 >= r || y0 >= b || x1 <= l || y1 <= t) {
            return;
        }
        if pen.sorting {
            self.keys.push(key(pen.layer, depth, self.queue.len()));
            self.queue.push((Paint { draw: d, args: a, text: text.into(), style: pen.style, tile, rank: Some([pen.layer, depth]) }, whence));
            return;
        }
        if let (Some(w), Some((lines, near))) = (watch, whence) {
            w.push(Seen { what: What::Draw(Box::new(Paint { draw: d, args: a, text: text.into(), style: pen.style, tile, rank: None })), lines, near });
        }
        cv.paint(d, &a, text, &pen.style, sprites);
    }
}
