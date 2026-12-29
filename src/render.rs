//! 화면: 소프트웨어 프레임버퍼, 도트 글꼴, PNG 저장. 그리기는 게임 상태에 영향을 주지 않는다.

use crate::ir::{Blend, Draw, SpriteD};
use std::collections::HashMap;
use std::sync::OnceLock;

/// 갈무리11 (OFL 1.1, assets/OFL.txt). 형식: 높이 u8, 개수 u16, {글자 u16, 폭 u8, 줄 u16 × 높이}*
static FONT: &[u8] = include_bytes!("../assets/font.bin");

pub struct Font {
    pub h: usize,
    glyphs: HashMap<u16, (u8, &'static [u8])>,
}

pub fn font() -> &'static Font {
    static F: OnceLock<Font> = OnceLock::new();
    F.get_or_init(|| {
        let h = FONT[0] as usize;
        let n = u16::from_le_bytes([FONT[1], FONT[2]]) as usize;
        let size = 3 + h * 2;
        let glyphs = (0..n)
            .map(|i| {
                let g = &FONT[3 + i * size..3 + (i + 1) * size];
                (u16::from_le_bytes([g[0], g[1]]), (g[2], &g[3..]))
            })
            .collect();
        Font { h, glyphs }
    })
}

/// 그림에서 보이는 만큼: 그림 안의 줄과 칸, 화면에서 시작하는 자리
struct Part {
    rows: std::ops::Range<usize>,
    cols: std::ops::Range<usize>,
    at: usize,
    wide: usize,
}

/// 보이는 점마다 f(이미 있는 색, 그림의 점) 을 적는다. 어떻게 섞을지는 그림마다 한 번만 고르고, 방식마다 짧은 반복이 따로 만들어진다
#[inline(never)]
fn each(px: &mut [u32], s: &SpriteD, part: Part, flip: bool, f: impl Fn(u32, u32) -> u32 + Copy) {
    let w = s.w as usize;
    let lines = s.px.chunks_exact(w).skip(part.rows.start).take(part.rows.len()).zip(px[part.at..].chunks_mut(part.wide));
    let n = part.cols.len();
    if flip {
        lines.for_each(|(src, out)| out[..n].iter_mut().zip(src[part.cols.clone()].iter().rev()).for_each(|(d, p)| *d = f(*d, *p)));
    } else {
        lines.for_each(|(src, out)| out[..n].iter_mut().zip(&src[part.cols.clone()]).for_each(|(d, p)| *d = f(*d, *p)));
    }
}

impl Font {
    fn glyph(&self, c: char) -> (u8, &'static [u8]) {
        let get = |c: char| self.glyphs.get(&(c as u32 as u16)).copied();
        get(c).or_else(|| get('?')).unwrap_or((6, &[]))
    }
    pub fn width(&self, s: &str) -> i64 {
        s.chars().map(|c| self.glyph(c).0 as i64).sum()
    }
}

/// 무엇을 어디에 칠하는가와 따로, 어떻게 칠하는가
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Style {
    /// 이 안에만 칠한다: 왼쪽, 위, 오른쪽, 아래 (끝은 넣지 않는다)
    pub clip: [i64; 4],
    /// 있으면 모든 점을 이 색으로
    pub ink: Option<u32>,
    /// 이미 칠한 것과 섞는 방식과 세기. Alpha 에 255 면 그냥 덮는다
    pub blend: Blend,
    pub alpha: u8,
}
impl Style {
    pub fn plain(clip: [i64; 4]) -> Style {
        Style { clip, ink: None, blend: Blend::Alpha, alpha: 255 }
    }
}

/// v / 255 를 반올림한 값. 16비트 자리 둘을 한꺼번에 하고, 자리마다 255 * 255 까지 넘치지 않는다
#[inline(always)]
fn div255(v: u32) -> u32 {
    let v = v + 0x0080_0080;
    ((v + (v >> 8 & 0x00ff_00ff)) >> 8) & 0x00ff_00ff
}
/// 색 셋을 빨강과 파랑, 초록으로 나누어 셈한다. 위의 여덟 비트는 보지 않는다
#[inline(always)]
fn over(d: u32, s: u32, a: u32) -> u32 {
    let b = 255 - a;
    let rb = div255((s & 0xff_00ff) * a + (d & 0xff_00ff) * b);
    rb | div255((s >> 8 & 0xff) * a + (d >> 8 & 0xff) * b) << 8
}
#[inline(always)]
fn add(d: u32, s: u32, a: u32) -> u32 {
    // 255 를 넘은 자리는 255 로
    let full = |v: u32| (v | ((v >> 8 & 0x0001_0001) * 255)) & 0x00ff_00ff;
    let rb = full((d & 0xff_00ff) + div255((s & 0xff_00ff) * a));
    rb | full((d >> 8 & 0xff) + div255((s >> 8 & 0xff) * a)) << 8
}
/// 세기 a, b (0~255) 를 곱한 것
pub fn dim(a: u8, b: u8) -> u8 {
    div255(a as u32 * b as u32) as u8
}

/// 그리기 하나가 화면에 남긴 것
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Mark {
    /// 화면 안에 칠한 점
    pub wrote: u32,
    /// 그 가운데 아직 덮이지 않은 점. 비치는 것 아래에 있는 점은 덮인 것이 아니다
    pub visible: u32,
    /// 그 점들의 네모: 왼쪽, 위, 오른쪽, 아래 (끝도 들어간다)
    pub area: Option<[i64; 4]>,
}

/// 어느 점을 누가 칠했는지 보는 눈. 위의 것부터 거꾸로 보이면 무엇이 가려졌는지 안다
struct Trace {
    me: u32,
    /// 점마다 마지막으로 칠한 그리기와 그 세기
    last: Vec<(u32, u8)>,
    mark: Mark,
}

pub struct Canvas {
    pub w: i64,
    pub h: i64,
    pub px: Vec<u32>,
    style: Style,
    /// 있으면 색 대신 번호를 칠한다: 비치지 않게 처음 덮은 그리기
    trace: Option<Trace>,
    /// 아무것도 칠하지 않는다. 무엇을 그리는지만 알고 싶을 때
    blind: bool,
}

impl Canvas {
    pub fn new(w: i64, h: i64) -> Canvas {
        Canvas { w, h, px: vec![0; (w * h) as usize], style: Style::plain([0, 0, w, h]), trace: None, blind: false }
    }
    /// 어느 점을 누가 칠했는지 보는 화면
    pub fn traced(w: i64, h: i64) -> Canvas {
        Canvas { trace: Some(Trace { me: 0, last: vec![(0, 0); (w * h) as usize], mark: Mark::default() }), ..Canvas::new(w, h) }
    }
    /// 점이 없는 화면. 그리기를 불러도 칠하지 않는다
    pub fn blind(w: i64, h: i64) -> Canvas {
        Canvas { w, h, px: vec![], style: Style::plain([0, 0, w, h]), trace: None, blind: true }
    }
    /// traced 에서 칠한다. id 는 1부터이고 저마다 다르다
    pub fn mark(&mut self, id: u32, d: Draw, a: &[i64; 5], text: &str, style: &Style, sprites: &[SpriteD]) -> Mark {
        let t = self.trace.as_mut().expect("traced");
        (t.me, t.mark) = (id, Mark::default());
        self.paint(d, a, text, style, sprites);
        self.trace.as_ref().unwrap().mark
    }
    /// 그 점을 마지막으로 칠한 그리기와 그 세기 (0~255)
    pub fn touched(&self, i: usize) -> (u32, u8) {
        self.trace.as_ref().map_or((0, 0), |t| t.last[i])
    }

    /// 가로로 이어진 점들을 저마다의 세기로 칠했다고 적는다. `a` 는 왼쪽에서 k 번째 점의 세기다.
    /// 보이지 않는 점(0)은 칠한 것이 아니고, 같은 점을 두 번 칠해도 한 번이다
    fn note_row(&mut self, x0: i64, x1: i64, y: i64, a: impl Fn(usize) -> u32) {
        let at = (y * self.w + x0) as usize..(y * self.w + x1) as usize;
        let solid = self.style.blend == Blend::Alpha;
        let t = self.trace.as_mut().unwrap();
        let me = t.me;
        let (mut wrote, mut seen, mut lo, mut hi) = (0, 0, i64::MAX, -1);
        for (k, (last, px)) in t.last[at.clone()].iter_mut().zip(&mut self.px[at]).enumerate() {
            let a = a(k);
            if a == 0 {
                continue;
            }
            if last.0 != me {
                *last = (me, a as u8);
                wrote += 1;
                if *px == 0 {
                    seen += 1;
                    lo = lo.min(k as i64);
                    hi = k as i64;
                }
            }
            if solid && a == 255 && *px == 0 {
                *px = me;
            }
        }
        t.mark.wrote += wrote;
        t.mark.visible += seen;
        if seen > 0 {
            let (l, r) = (x0 + lo, x0 + hi);
            let v = t.mark.area.get_or_insert([l, y, r, y]);
            *v = [v[0].min(l), v[1].min(y), v[2].max(r), v[3].max(y)];
        }
    }

    fn rect(&mut self, x: i64, y: i64, w: i64, h: i64, c: u32) {
        let [l, t, r, b] = self.style.clip;
        let (x0, x1) = (x.max(l), x.saturating_add(w).min(r));
        let (y0, y1) = (y.max(t), y.saturating_add(h).min(b));
        if x0 >= x1 || y0 >= y1 {
            return;
        }
        let a = self.style.alpha as u32;
        if self.trace.is_some() {
            (y0..y1).for_each(|y| self.note_row(x0, x1, y, |_| a));
            return;
        }
        let n = (x1 - x0) as usize;
        let rows = self.px[(y0 * self.w + x0) as usize..].chunks_mut(self.w as usize).take((y1 - y0) as usize).map(|r| &mut r[..n]);
        match self.style.blend {
            Blend::Alpha if a == 255 => rows.for_each(|r| r.fill(c)),
            Blend::Alpha => rows.flatten().for_each(|d| *d = over(*d, c, a)),
            Blend::Additive => rows.flatten().for_each(|d| *d = add(*d, c, a)),
        }
    }

    /// 스프라이트. 보이는 줄과 칸만 옮긴다
    fn blit(&mut self, s: &SpriteD, x: i64, y: i64, flip: bool) {
        let [l, t, r, b] = self.style.clip;
        let (x0, x1) = (x.max(l), (x + s.w).min(r));
        let (y0, y1) = (y.max(t), (y + s.h).min(b));
        if x0 >= x1 || y0 >= y1 {
            return;
        }
        let (a, z) = if flip { (x + s.w - x1, x + s.w - x0) } else { (x0 - x, x1 - x) };
        let see = Part { rows: (y0 - y) as usize..(y1 - y) as usize, cols: a as usize..z as usize, at: (y0 * self.w + x0) as usize, wide: self.w as usize };
        let (ink, blend, alpha) = (self.style.ink, self.style.blend, self.style.alpha as u32);
        // 점의 맨 앞 여덟 비트는 투명한 정도다. 완전히 투명한 점은 세기가 저절로 0 이 된다
        let part = move |p: u32| div255((255 - (p >> 24)) * alpha);
        if self.trace.is_some() {
            for (k, row) in see.rows.enumerate() {
                let src = &s.px[row * s.w as usize..][see.cols.clone()];
                self.note_row(x0, x1, y0 + k as i64, |i| part(src[if flip { src.len() - 1 - i } else { i }]));
            }
            return;
        }
        let px = &mut self.px[..];
        match (blend, ink) {
            (Blend::Alpha, None) if !s.soft && alpha == 255 => each(px, s, see, flip, |d, p| if p == u32::MAX { d } else { p }),
            (Blend::Alpha, Some(c)) if !s.soft && alpha == 255 => each(px, s, see, flip, move |d, p| if p == u32::MAX { d } else { c }),
            (Blend::Alpha, None) => each(px, s, see, flip, move |d, p| over(d, p, part(p))),
            (Blend::Alpha, Some(c)) => each(px, s, see, flip, move |d, p| over(d, c, part(p))),
            (Blend::Additive, None) => each(px, s, see, flip, move |d, p| add(d, p, part(p))),
            (Blend::Additive, Some(c)) => each(px, s, see, flip, move |d, p| add(d, c, part(p))),
        }
    }

    pub fn text(&mut self, x: i64, y: i64, s: &str, c: u32, size: i64) {
        let f = font();
        let (mut cx, mut cy) = (x, y);
        for ch in s.chars() {
            if ch == '\n' {
                cx = x;
                cy += (f.h as i64 + 1) * size;
                continue;
            }
            let (w, rows) = f.glyph(ch);
            for (r, b) in rows.chunks(2).enumerate() {
                let bits = u16::from_le_bytes([b[0], b[1]]);
                for i in 0..16 {
                    if bits >> (15 - i) & 1 == 1 {
                        self.rect(cx + i * size, cy + r as i64 * size, size, size, c);
                    }
                }
            }
            cx += w as i64 * size;
        }
    }

    /// 그리기 하나. 좌표는 화면의 점이다. 한 그리기는 같은 점을 두 번 칠하지 않는다: 두 번 섞이면 진해진다
    pub fn paint(&mut self, d: Draw, a: &[i64; 5], text: &str, style: &Style, sprites: &[SpriteD]) {
        if style.alpha == 0 || self.blind {
            return;
        }
        self.style = *style;
        // 화면 밖 멀리의 좌표도 안전하게
        let v = a.map(|x| x.clamp(-1 << 30, 1 << 30));
        let ink = style.ink;
        let col = |i: usize| ink.unwrap_or(a[i] as u32 & 0xffffff);
        match d {
            Draw::Background => self.rect(0, 0, self.w, self.h, col(0)),
            Draw::Rect => self.rect(v[0], v[1], v[2], v[3], col(4)),
            Draw::Frame => {
                let (x, y, w, h, c) = (v[0], v[1], v[2], v[3], col(4));
                // 모서리는 가로줄에만 있다
                if w > 0 && h > 0 {
                    self.rect(x, y, w, 1, c);
                    self.rect(x, y + h - 1, w, (h > 1) as i64, c);
                    self.rect(x, y + 1, 1, h - 2, c);
                    self.rect(x + w - 1, y + 1, (w > 1) as i64, h - 2, c);
                }
            }
            Draw::Circle => {
                let (x, y, r, c) = (v[0], v[1], v[2].min(4096), col(3));
                for dy in -r..=r {
                    let mut dx = ((r * r + r - dy * dy) as f64).max(0.0).sqrt() as i64;
                    while dx > r {
                        dx -= 1;
                    }
                    self.rect(x - dx, y + dy, 2 * dx + 1, 1, c);
                }
            }
            Draw::Line => {
                let (x, y, x2, y2, c) = (v[0], v[1], v[2], v[3], col(4));
                let n = (x2 - x).abs().max((y2 - y).abs()).max(1);
                for i in 0..=n.min(8192) {
                    self.rect(x + (x2 - x) * i / n, y + (y2 - y) * i / n, 1, 1, c);
                }
            }
            Draw::Image(s) => self.blit(&sprites[s], v[0], v[1], v[2] != 0),
            Draw::Text => self.text(v[0], v[1], text, col(2), v[3].clamp(1, 8)),
            Draw::Centered => {
                let size = v[2].clamp(1, 8);
                let [l, _, r, _] = style.clip;
                self.text((l + r - font().width(text) * size) / 2, v[0], text, col(1), size);
            }
            // 장면(scene.rs)이 그림이나 네모로 바꾸어 준다
            Draw::Tiles(_) | Draw::Pick => {}
        }
    }

    pub fn png(&self, scale: i64) -> Vec<u8> {
        let (w, h) = ((self.w * scale) as u32, (self.h * scale) as u32);
        let mut raw = Vec::with_capacity((h * (w * 3 + 1)) as usize);
        for y in 0..self.h {
            let mut row = vec![0u8];
            for x in 0..self.w {
                let p = self.px[(y * self.w + x) as usize];
                for _ in 0..scale {
                    row.extend([(p >> 16) as u8, (p >> 8) as u8, p as u8]);
                }
            }
            for _ in 0..scale {
                raw.extend(&row);
            }
        }
        let mut z = vec![0x78, 0x01];
        let mut blocks = raw.chunks(65535).peekable();
        while let Some(b) = blocks.next() {
            z.push(blocks.peek().is_none() as u8);
            z.extend((b.len() as u16).to_le_bytes());
            z.extend((!(b.len() as u16)).to_le_bytes());
            z.extend(b);
        }
        let (mut a, mut b) = (1u32, 0u32);
        for x in &raw {
            a = (a + *x as u32) % 65521;
            b = (b + a) % 65521;
        }
        z.extend((b << 16 | a).to_be_bytes());
        let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
        let mut chunk = |kind: &[u8], data: &[u8]| {
            out.extend((data.len() as u32).to_be_bytes());
            let mut body = kind.to_vec();
            body.extend(data);
            let mut crc = !0u32;
            for b in &body {
                crc ^= *b as u32;
                for _ in 0..8 {
                    crc = if crc & 1 != 0 { crc >> 1 ^ 0xEDB88320 } else { crc >> 1 };
                }
            }
            out.extend(&body);
            out.extend((!crc).to_be_bytes());
        };
        let mut head = vec![];
        head.extend(w.to_be_bytes());
        head.extend(h.to_be_bytes());
        head.extend([8, 2, 0, 0, 0]);
        chunk(b"IHDR", &head);
        chunk(b"IDAT", &z);
        chunk(b"IEND", &[]);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 모든 색과 모든 세기에서, 실수로 셈해 반올림한 것과 같다. 색 셋이 서로 넘어가지 않게 저마다 다른 값을 넣는다
    #[test]
    fn mixing_is_exact_for_every_color_and_strength() {
        let pack = |v: [u32; 3]| v[0] << 16 | v[1] << 8 | v[2];
        for a in 0..=255u32 {
            for d in 0..=255u32 {
                for s in (0..=255u32).step_by(if a % 51 == 0 { 1 } else { 15 }) {
                    let (ds, ss) = ([d, 255 - d, d ^ 0x5a], [s, s ^ 0xff, 255 - s / 2]);
                    let want = |f: &dyn Fn(u32, u32) -> u32| pack([0, 1, 2].map(|i| f(ds[i], ss[i])));
                    // 합이 홀수인 수의 배수로 나뉘므로 꼭 절반인 일은 없다: 정수로 반올림해도 답은 하나다
                    let round = |x: u32| (2 * x + 255) / 510;
                    // 그림의 맨 앞 여덟 비트는 색이 아니다
                    let top = 0x7f00_0000;
                    assert_eq!(over(pack(ds), pack(ss) | top, a), want(&|d, s| round(s * a + d * (255 - a))), "{a} {d} {s}");
                    assert_eq!(add(pack(ds), pack(ss) | top, a), want(&|d, s| (d + round(s * a)).min(255)), "{a} {d} {s}");
                }
            }
        }
        for (a, b) in (0..=255u32).flat_map(|a| (0..=255u32).map(move |b| (a, b))) {
            assert_eq!(dim(a as u8, b as u8) as u32, (2 * a * b + 255) / 510);
        }
    }
}
