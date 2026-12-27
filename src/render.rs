//! 화면: 소프트웨어 프레임버퍼, 도트 글꼴, PNG 저장. 그리기는 게임 상태에 영향을 주지 않는다.

use crate::ir::{Draw, SpriteD};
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

impl Font {
    fn glyph(&self, c: char) -> (u8, &'static [u8]) {
        let get = |c: char| self.glyphs.get(&(c as u32 as u16)).copied();
        get(c).or_else(|| get('?')).unwrap_or((6, &[]))
    }
    pub fn width(&self, s: &str) -> i64 {
        s.chars().map(|c| self.glyph(c).0 as i64).sum()
    }
}

pub struct Canvas {
    pub w: i64,
    pub h: i64,
    pub px: Vec<u32>,
    /// 있으면 색 대신 몇 번째 그리기인지를 칠하고(1부터), 그리기마다 처음에 칠한 점의 수를 센다
    pub owners: Option<Vec<u32>>,
}

impl Canvas {
    pub fn new(w: i64, h: i64) -> Canvas {
        Canvas { w, h, px: vec![0; (w * h) as usize], owners: None }
    }
    /// 어느 점을 누가 칠했는지 보는 화면
    pub fn traced(w: i64, h: i64) -> Canvas {
        Canvas { owners: Some(vec![]), ..Canvas::new(w, h) }
    }

    fn fill(&mut self, from: i64, to: i64, c: u32) {
        let row = &mut self.px[from as usize..to as usize];
        match &mut self.owners {
            None => row.fill(c),
            Some(v) => {
                let me = v.len() as u32;
                // 한 그리기가 같은 점을 두 번 칠해도 한 번으로 센다
                *v.last_mut().unwrap() += row.iter().filter(|p| **p != me).count() as u32;
                row.fill(me);
            }
        }
    }

    fn rect(&mut self, x: i64, y: i64, w: i64, h: i64, c: u32) {
        let (x0, x1) = (x.clamp(0, self.w), x.saturating_add(w).clamp(0, self.w));
        let (y0, y1) = (y.clamp(0, self.h), y.saturating_add(h).clamp(0, self.h));
        if x0 < x1 {
            for y in y0..y1 {
                self.fill(y * self.w + x0, y * self.w + x1, c);
            }
        }
    }

    fn dot(&mut self, x: i64, y: i64, c: u32) {
        if x >= 0 && y >= 0 && x < self.w && y < self.h {
            self.fill(y * self.w + x, y * self.w + x + 1, c);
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

    pub fn command(&mut self, d: Draw, a: &[i64; 5], text: &str, sprites: &[SpriteD]) {
        // 화면 밖 멀리의 좌표도 안전하게
        let v = a.map(|x| x.clamp(-1 << 30, 1 << 30));
        let col = |i: usize| a[i] as u32 & 0xffffff;
        if let Some(v) = &mut self.owners {
            v.push(0);
        }
        match d {
            Draw::Background => self.fill(0, self.w * self.h, col(0)),
            Draw::Rect => self.rect(v[0], v[1], v[2], v[3], col(4)),
            Draw::Frame => {
                let (x, y, w, h, c) = (v[0], v[1], v[2], v[3], col(4));
                if w > 0 && h > 0 {
                    self.rect(x, y, w, 1, c);
                    self.rect(x, y + h - 1, w, 1, c);
                    self.rect(x, y, 1, h, c);
                    self.rect(x + w - 1, y, 1, h, c);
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
                    self.dot(x + (x2 - x) * i / n, y + (y2 - y) * i / n, c);
                }
            }
            Draw::Image(s) => {
                let s = &sprites[s];
                for r in 0..s.h {
                    for i in 0..s.w {
                        let p = s.px[(r * s.w + if v[2] != 0 { s.w - 1 - i } else { i }) as usize];
                        if p != u32::MAX {
                            self.dot(v[0] + i, v[1] + r, p);
                        }
                    }
                }
            }
            Draw::Text => self.text(v[0], v[1], text, col(2), v[3].clamp(1, 8)),
            Draw::Centered => {
                let size = v[2].clamp(1, 8);
                let x = (self.w - font().width(text) * size) / 2;
                self.text(x, v[0], text, col(1), size);
            }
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
