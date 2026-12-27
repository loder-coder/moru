//! 확대된 "도트 느낌" 그림에서 원래 격자를 찾아 진짜 도트 그림으로 되돌린다.
//!
//! 격자 찾기(profile, walk, stabilize, uniform), 칸마다 다수결(resample), k-means와 OKLab 색 맞추기는
//! spritefusion-pixel-snapper 와 palette-pixel-snapper 에서 발췌해 고쳤다.
//!   https://github.com/Hugo-Dz/spritefusion-pixel-snapper
//!   https://github.com/bamboo-b/palette-pixel-snapper
//!   MIT License, Copyright (c) 2025 Hugo Duprez (전문: THIRD_PARTY_NOTICES.md)
//! 바꾼 것: image/rand 의존을 없애고 moru의 난수와 PNG를 쓴다, 투명은 처음에 둘로 나눈다(번진 가장자리를 없애려는 것이다),
//! 배경 지우기와 결과 평가를 더했다.

use crate::sim::Rng;
use std::collections::HashMap;

pub type Px = [u8; 4];
const CLEAR: Px = [0; 4];

#[derive(Clone)]
pub struct Img {
    pub w: usize,
    pub h: usize,
    pub px: Vec<Px>,
}

impl Img {
    pub fn at(&self, x: usize, y: usize) -> Px {
        self.px[y * self.w + x]
    }
}

/// 투명한 가장자리를 떼고 w×h 칸의 아래 가운데에 놓는다. 발이 바닥에 닿아 프레임끼리 높이가 맞는다
pub fn place(s: &Img, w: usize, h: usize) -> Result<Img, String> {
    let c = crop(s);
    if c.w > w || c.h > h {
        return Err(format!("그림이 {}x{} 이라 {w}x{h} 에 들어가지 않음. --size 를 키우거나, 칸 크기를 잘못 찾은 것이면 --cell 로 알려 준다", c.w, c.h));
    }
    let (x0, y0) = ((w - c.w) / 2, h - c.h);
    let mut px = vec![CLEAR; w * h];
    for y in 0..c.h {
        px[(y0 + y) * w + x0..][..c.w].copy_from_slice(&c.px[y * c.w..][..c.w]);
    }
    Ok(Img { w, h, px })
}

/// 투명한 가장자리를 뗀다
pub fn crop(s: &Img) -> Img {
    let on = || (0..s.px.len()).filter(|i| s.px[*i][3] != 0).map(|i| (i % s.w, i / s.w));
    let Some(x0) = on().map(|p| p.0).min() else { return s.clone() };
    let (x1, y0, y1) = (on().map(|p| p.0).max().unwrap(), on().map(|p| p.1).min().unwrap(), on().map(|p| p.1).max().unwrap());
    let px = (y0..=y1).flat_map(|y| s.px[y * s.w + x0..=y * s.w + x1].to_vec()).collect();
    Img { w: x1 - x0 + 1, h: y1 - y0 + 1, px }
}

pub struct Options {
    /// 남길 색의 수. palette가 있으면 쓰지 않는다
    pub colors: usize,
    pub palette: Vec<[u8; 3]>,
    /// 칸 하나의 크기를 이미 알 때
    pub cell: Option<f64>,
    pub key: Key,
}

pub enum Key {
    /// 투명한 점이 이미 있으면 그대로, 없고 네 귀퉁이 색이 같으면 그 색을 배경으로 본다
    Auto,
    None,
    Color([u8; 3]),
}

pub struct Snapped {
    pub img: Img,
    pub cell: f64,
    pub palette: Vec<[u8; 3]>,
    /// 지운 배경색
    pub key: Option<[u8; 3]>,
    /// 칸 안의 점들이 뽑힌 색과 같은 비율. 낮으면 격자를 잘못 찾았거나 원래 도트 그림이 아니다
    pub fit: f64,
}

pub fn snap(src: &Img, o: &Options) -> Result<Snapped, String> {
    if src.w < 3 || src.h < 3 {
        return Err("그림이 너무 작음 (3x3 이상)".into());
    }
    let mut img = src.clone();
    for p in &mut img.px {
        *p = if p[3] < 128 { CLEAR } else { [p[0], p[1], p[2], 255] };
    }
    let key = match o.key {
        Key::None => None,
        Key::Color(c) => Some(c),
        Key::Auto => corner(&img),
    };
    if let Some(k) = key {
        erase(&mut img, k);
    }
    let solid: Vec<[f32; 3]> = img.px.iter().filter(|p| p[3] != 0).map(|p| rgb(*p)).collect();
    if solid.is_empty() {
        return Err("투명하지 않은 점이 없음".into());
    }
    let clean = img.clone();
    paint(&mut img, &if o.palette.is_empty() { cluster(&solid, o.colors.max(1)) } else { o.palette.clone() });
    let (px, py) = profiles(&img);
    let step = match o.cell {
        Some(c) if c >= 1.0 && c <= img.w.min(img.h) as f64 => c,
        Some(c) => return Err(format!("칸 크기 {c} 이(가) 그림보다 크거나 1보다 작음")),
        None => step(&img, &px, &py),
    };
    let (cols, rows) = stabilize(&px, &py, walk(&px, step, img.w), walk(&py, step, img.h), img.w, img.h);
    let (mut out, fit) = resample(&img, &cols, &rows);
    // 격자를 알았으니 칸의 색은 원본에서 다시 읽는다. 큰 그림에서 뽑은 색에는 번진 색이 섞이고, 한 칸짜리 색(눈동자)은 묻힌다
    reread(&mut out, &clean, &cols, &rows);
    let palette = if o.palette.is_empty() { merge(&out, o.colors.max(1)) } else { o.palette.clone() };
    paint(&mut out, &palette);
    let mut used: Vec<[u8; 3]> = out.px.iter().filter(|p| p[3] != 0).map(|p| [p[0], p[1], p[2]]).collect();
    used.sort_unstable();
    used.dedup();
    Ok(Snapped { img: out, cell: step, palette: used, key, fit })
}

// ── 배경 ──

fn far(a: Px, b: [u8; 3]) -> i32 {
    (0..3).map(|i| (a[i] as i32 - b[i] as i32).abs()).max().unwrap()
}

/// 네 귀퉁이가 모두 불투명하고 색이 거의 같으면 그 색
fn corner(img: &Img) -> Option<[u8; 3]> {
    let (r, b) = (img.w - 1, img.h - 1);
    let c = [img.at(0, 0), img.at(r, 0), img.at(0, b), img.at(r, b)];
    let k = [c[0][0], c[0][1], c[0][2]];
    c.iter().all(|p| p[3] != 0 && far(*p, k) <= 24).then_some(k)
}

/// 가장자리에서 이어진 배경색만 지운다. 안쪽에 있는 같은 색(눈의 흰자 따위)은 남는다
fn erase(img: &mut Img, key: [u8; 3]) {
    let (w, h) = (img.w, img.h);
    let mut todo: Vec<usize> = (0..w).flat_map(|x| [x, (h - 1) * w + x]).chain((0..h).flat_map(|y| [y * w, y * w + w - 1])).collect();
    while let Some(i) = todo.pop() {
        if img.px[i][3] == 0 || far(img.px[i], key) > 48 {
            continue;
        }
        img.px[i] = CLEAR;
        let (x, y) = (i % w, i / w);
        if x > 0 {
            todo.push(i - 1);
        }
        if x + 1 < w {
            todo.push(i + 1);
        }
        if y > 0 {
            todo.push(i - w);
        }
        if y + 1 < h {
            todo.push(i + w);
        }
    }
}

// ── 색 (발췌) ──

fn rgb(p: Px) -> [f32; 3] {
    [p[0] as f32, p[1] as f32, p[2] as f32]
}

fn dist(a: &[f32; 3], b: &[f32; 3]) -> f32 {
    (0..3).map(|i| (a[i] - b[i]) * (a[i] - b[i])).sum()
}

/// sRGB → OKLab (Björn Ottosson). 어둡거나 짙은 색에서 눈에 보이는 차이에 훨씬 가깝다
fn oklab(c: &[f32; 3]) -> [f32; 3] {
    let f = |c: f32| if c / 255.0 <= 0.04045 { c / 255.0 / 12.92 } else { ((c / 255.0 + 0.055) / 1.055).powf(2.4) };
    let (r, g, b) = (f(c[0]), f(c[1]), f(c[2]));
    let l = (0.41222146 * r + 0.53633255 * g + 0.051445995 * b).cbrt();
    let m = (0.2119035 * r + 0.6806995 * g + 0.10739696 * b).cbrt();
    let s = (0.08830246 * r + 0.28171885 * g + 0.6299787 * b).cbrt();
    [0.21045426 * l + 0.7936178 * m - 0.004072047 * s, 1.9779985 * l - 2.4285922 * m + 0.4505937 * s, 0.025904037 * l + 0.78277177 * m - 0.80867577 * s]
}

/// 고정된 씨앗의 k-means++. 같은 그림에서는 언제나 같은 색이 나온다
fn cluster(px: &[[f32; 3]], k: usize) -> Vec<[u8; 3]> {
    // 색이 이미 적으면 그대로 쓴다. 아니면 같은 색끼리 묶어 계산을 줄인다
    let mut count: HashMap<[u8; 3], f64> = HashMap::new();
    px.iter().for_each(|p| *count.entry(p.map(|c| c as u8)).or_default() += 1.0);
    let mut all: Vec<([u8; 3], f64)> = count.into_iter().collect();
    all.sort_by_key(|c| c.0);
    if all.len() <= k {
        return all.into_iter().map(|c| c.0).collect();
    }
    let all: Vec<([f32; 3], f64)> = all.into_iter().map(|(c, n)| (c.map(|x| x as f32), n)).collect();
    let mut rng = Rng(42);
    let mut far = vec![f32::MAX; all.len()];
    let mut mid = vec![all.iter().max_by(|a, b| a.1.total_cmp(&b.1)).unwrap().0];
    while mid.len() < k {
        let last = *mid.last().unwrap();
        let mut sum = 0.0;
        for (d, c) in far.iter_mut().zip(&all) {
            *d = d.min(dist(&c.0, &last));
            sum += *d as f64 * c.1;
        }
        if sum <= 0.0 {
            break;
        }
        let mut left = rng.below(1 << 30) as f64 / (1u64 << 30) as f64 * sum;
        let pick = far.iter().zip(&all).position(|(d, c)| {
            left -= *d as f64 * c.1;
            left < 0.0
        });
        mid.push(all[pick.unwrap_or(all.len() - 1)].0);
    }
    for _ in 0..15 {
        let mut sum = vec![([0.0f64; 3], 0.0f64); mid.len()];
        for (c, n) in &all {
            let i = (0..mid.len()).min_by(|a, b| dist(c, &mid[*a]).total_cmp(&dist(c, &mid[*b]))).unwrap();
            (0..3).for_each(|j| sum[i].0[j] += c[j] as f64 * n);
            sum[i].1 += n;
        }
        let mut moved = 0.0f32;
        for (m, (s, n)) in mid.iter_mut().zip(&sum) {
            if *n > 0.0 {
                let new = s.map(|x| (x / n) as f32);
                moved = moved.max(dist(m, &new));
                *m = new;
            }
        }
        if moved < 0.01 {
            break;
        }
    }
    // 고를 색이 그림의 색보다 많으면 잡음 때문에 같은 색이 둘로 갈라진다. 눈으로 구별되지 않는 것은 합친다
    let mut own = vec![0.0; mid.len()];
    all.iter().for_each(|(c, n)| own[(0..mid.len()).min_by(|a, b| dist(c, &mid[*a]).total_cmp(&dist(c, &mid[*b]))).unwrap()] += n);
    join(mid.into_iter().zip(own).filter(|m| m.1 > 0.0).collect(), k)
}

/// OKLab에서 이보다 가까운 두 색은 나란히 놓아도 구별하기 어렵다
const SAME: f32 = 0.03;

fn paint(img: &mut Img, palette: &[[u8; 3]]) {
    let lab: Vec<[f32; 3]> = palette.iter().map(|c| oklab(&c.map(|x| x as f32))).collect();
    let mut memo: HashMap<Px, Px> = HashMap::new();
    for p in img.px.iter_mut().filter(|p| p[3] != 0) {
        *p = *memo.entry(*p).or_insert_with(|| {
            let l = oklab(&rgb(*p));
            let i = (0..lab.len()).min_by(|a, b| dist(&l, &lab[*a]).total_cmp(&dist(&l, &lab[*b]))).unwrap();
            [palette[i][0], palette[i][1], palette[i][2], 255]
        });
    }
}

// ── 격자 (발췌) ──

/// 칸 크기의 몇 배 안에서 경계를 찾는가, 그 최소 폭
const WINDOW: (f64, f64) = (0.35, 2.0);
/// 평균의 몇 배보다 약한 경계는 믿지 않는가
const WEAK: f64 = 0.5;
/// 가로세로 칸 크기가 이보다 다르면 작은 쪽을 믿는다
const SKEW: f64 = 1.8;
const MIN_CUTS: usize = 4;

/// 세로줄, 가로줄마다 색이 바뀌는 정도의 합
fn profiles(img: &Img) -> (Vec<f64>, Vec<f64>) {
    let gray = |x, y| {
        let p = img.at(x, y);
        if p[3] == 0 {
            0.0
        } else {
            0.299 * p[0] as f64 + 0.587 * p[1] as f64 + 0.114 * p[2] as f64 + 16.0
        }
    };
    let (mut c, mut r) = (vec![0.0; img.w], vec![0.0; img.h]);
    for (x, c) in c.iter_mut().enumerate().skip(1) {
        *c = (0..img.h).map(|y| f64::abs(gray(x, y) - gray(x - 1, y))).sum();
    }
    for (y, r) in r.iter_mut().enumerate().skip(1) {
        *r = (0..img.w).map(|x| f64::abs(gray(x, y) - gray(x, y - 1))).sum();
    }
    (c, r)
}

/// 칸 크기를 찾는다: 세부를 잃지 않는 가장 큰 칸.
///
/// 원본은 경계들 사이 거리의 가운데 값을 썼는데, 단색이 넓은 그림에서는 두 칸을 한 칸으로 본다.
/// 여기서는 후보마다 실제로 잘라 보고, 칸 안쪽에서 다수의 색과 다른 점이 얼마나 되는지 잰다.
/// 두 칸을 묶으면 작은 세부가 사라져 이 값이 뛰고, 반 칸으로 쪼개면 그대로다.
fn step(img: &Img, px: &[f64], py: &[f64]) -> f64 {
    let mut ids: HashMap<Px, u8> = HashMap::from([(CLEAR, 0)]);
    let id: Vec<u8> = img
        .px
        .iter()
        .map(|p| {
            let n = ids.len() as u8;
            *ids.entry(*p).or_insert(n)
        })
        .collect();
    let top = (img.w.min(img.h) as f64 / 6.0).max(4.0);
    let mut tried: Vec<(f64, f64)> = vec![];
    let mut s = 3.6;
    while s <= top {
        // 경계에 맞춰진 칸들의 실제 크기로 한 번 고쳐 잡는다
        let c = settle(px, py, settle(px, py, s, img.w, img.h), img.w, img.h);
        if tried.iter().all(|t| (t.0 - c).abs() > 0.01) {
            tried.push((c, loss(&id, ids.len(), img, &walk(px, c, img.w), &walk(py, c, img.h))));
        }
        s *= 1.06;
    }
    let least = tried.iter().map(|t| t.1).fold(f64::MAX, f64::min);
    tried.iter().filter(|t| t.1 <= least * 1.3 + 0.006).map(|t| t.0).fold(None, |a: Option<f64>, b| Some(a.map_or(b, |a| a.max(b)))).unwrap_or(1.0)
}

fn settle(px: &[f64], py: &[f64], s: f64, w: usize, h: usize) -> f64 {
    let mut gaps: Vec<usize> = vec![];
    for (p, n) in [(px, w), (py, h)] {
        let mean = p.iter().sum::<f64>() / p.len() as f64;
        let cuts = walk(p, s, n);
        gaps.extend(cuts.windows(2).filter(|c| c[1] < n && p[c[0]] > mean && p[c[1]] > mean).map(|c| c[1] - c[0]));
    }
    if gaps.len() < 4 {
        return s;
    }
    gaps.sort_unstable();
    // 가운데 절반의 평균. 크기가 들쭉날쭉해도 소수점까지 잡힌다
    let mid = &gaps[gaps.len() / 4..gaps.len() - gaps.len() / 4];
    mid.iter().sum::<usize>() as f64 / mid.len() as f64
}

/// 칸 안쪽(번진 가장자리를 뺀 곳)에서 다수의 색과 다른 점의 비율. 그림이 있는 칸만 센다
fn loss(id: &[u8], n: usize, img: &Img, cols: &[usize], rows: &[usize]) -> f64 {
    let (mut bad, mut all) = (0.0, 0.0);
    let mut count = vec![0u32; n];
    for r in rows.windows(2) {
        for c in cols.windows(2) {
            let edge = |a: usize, b: usize| ((b - a) as f64 * 0.18).ceil() as usize;
            let (ex, ey) = (edge(c[0], c[1]), edge(r[0], r[1]));
            if c[1] - c[0] < 2 * ex + 2 || r[1] - r[0] < 2 * ey + 2 {
                continue;
            }
            count.fill(0);
            for y in r[0] + ey..r[1] - ey {
                id[y * img.w + c[0] + ex..y * img.w + c[1] - ex].iter().for_each(|i| count[*i as usize] += 1);
            }
            let total: u32 = count.iter().sum();
            if count[0] == total {
                continue;
            }
            bad += (total - count.iter().max().unwrap()) as f64 * total as f64 / (total - 1) as f64;
            all += total as f64;
        }
    }
    if all == 0.0 {
        1.0
    } else {
        bad / all
    }
}

/// 가장 뚜렷한 경계에서 양쪽으로 한 칸씩 나아간다.
///
/// 원본은 그림의 왼쪽 끝을 첫 칸의 시작으로 보는데, 여백이 반 칸쯤 어긋나면 경계와 끝까지 엇갈린다.
fn walk(p: &[f64], step: f64, limit: usize) -> Vec<usize> {
    let mean = p.iter().sum::<f64>() / p.len() as f64;
    let top = (1..limit).max_by(|a, b| p[*a].total_cmp(&p[*b]).then(b.cmp(a))).unwrap();
    let mut cuts = vec![top];
    stride(step, limit - top, |d| p[top + d], mean, |d| cuts.push(top + d));
    stride(step, top, |d| p[top - d], mean, |d| cuts.push(top - d));
    cuts.extend([0, limit]);
    cuts.sort_unstable();
    cuts.dedup();
    // 양 끝에 남은 조각이 반 칸도 안 되면 옆 칸에 붙인다
    if cuts.len() > 2 && ((limit - cuts[cuts.len() - 2]) as f64) < step / 2.0 {
        cuts.remove(cuts.len() - 2);
    }
    if cuts.len() > 2 && (cuts[1] as f64) < step / 2.0 {
        cuts.remove(1);
    }
    cuts
}

/// 가까이에 뚜렷한 경계가 있으면 거기로 맞춘다. 칸 크기가 조금씩 달라도 따라간다
fn stride(step: f64, end: usize, p: impl Fn(usize) -> f64, mean: f64, mut cut: impl FnMut(usize)) {
    let window = (step * WINDOW.0).max(WINDOW.1.min(step / 2.0));
    let mut now = 0.0;
    while now + step < end as f64 {
        let want = now + step;
        let from = ((want - window).round() as usize).max(now as usize + 1);
        let to = ((want + window).round() as usize).min(end - 1);
        let off = |i: usize| (want - i as f64).abs();
        now = match (from..=to).max_by(|a, b| p(*a).total_cmp(&p(*b)).then(off(*b).total_cmp(&off(*a)))) {
            Some(i) if p(i) > mean * WEAK => i as f64,
            _ => want,
        };
        cut(now.round() as usize);
    }
}

/// 한쪽 축이 격자를 못 찾았으면 다른 축의 칸 크기로 고르게 자른다
fn stabilize(px: &[f64], py: &[f64], cols: Vec<usize>, rows: Vec<usize>, w: usize, h: usize) -> (Vec<usize>, Vec<usize>) {
    let size = |c: &[usize], n: usize| n as f64 / (c.len() - 1).max(1) as f64;
    let (a, b) = (size(&cols, w), size(&rows, h));
    let (few_a, few_b) = (cols.len() < MIN_CUTS, rows.len() < MIN_CUTS);
    let small = a.min(b);
    let cols = if a > b * SKEW || few_a && !few_b { uniform(px, w, if few_b { small } else { b }) } else { cols };
    let rows = if b > a * SKEW || few_b && !few_a { uniform(py, h, if few_a { small } else { a }) } else { rows };
    (cols, rows)
}

fn uniform(p: &[f64], limit: usize, step: f64) -> Vec<usize> {
    let n = ((limit as f64 / step).round() as usize).clamp(1, limit);
    let cell = limit as f64 / n as f64;
    let window = (cell * WINDOW.0).max(1.0);
    let mean = p.iter().sum::<f64>() / p.len() as f64;
    let mut cuts = vec![0];
    for i in 1..n {
        let want = cell * i as f64;
        let from = ((want - window).round().max(0.0) as usize).max(cuts[i - 1] + 1);
        let to = ((want + window).round() as usize).min(limit - 1);
        let best = (from..=to).max_by(|a, b| p[*a].total_cmp(&p[*b])).filter(|i| p[*i] > mean * WEAK);
        let next = best.unwrap_or(want.round() as usize).max(cuts[i - 1] + 1);
        if next >= limit {
            break;
        }
        cuts.push(next);
    }
    cuts.push(limit);
    cuts
}

/// 그림이 있는 칸마다, 번진 가장자리를 뺀 안쪽 점들의 가운데 값
fn reread(out: &mut Img, src: &Img, cols: &[usize], rows: &[usize]) {
    let inner = |a: usize, b: usize| {
        let e = ((b - a) as f64 * 0.25) as usize;
        a + e..b - e
    };
    for y in 0..out.h {
        for x in 0..out.w {
            if out.at(x, y)[3] == 0 {
                continue;
            }
            let xs = inner(cols[x], cols[x + 1]);
            let mut v: Vec<Px> = inner(rows[y], rows[y + 1]).flat_map(|j| xs.clone().map(move |i| (i, j))).map(|(i, j)| src.at(i, j)).filter(|p| p[3] != 0).collect();
            if v.is_empty() {
                continue;
            }
            let c: [u8; 3] = std::array::from_fn(|k| {
                v.sort_unstable_by_key(|p| p[k]);
                v[v.len() / 2][k]
            });
            out.px[y * out.w + x] = [c[0], c[1], c[2], 255];
        }
    }
}

/// 가장 가까운 두 색부터 합쳐 k개로 줄인다. 넓이를 따지지 않으므로 드물어도 동떨어진 색은 남는다
fn merge(img: &Img, k: usize) -> Vec<[u8; 3]> {
    let mut v: Vec<([f32; 3], f64)> = vec![];
    let mut all: Vec<Px> = img.px.iter().copied().filter(|p| p[3] != 0).collect();
    all.sort_unstable();
    for p in all {
        // 먼저 거의 같은 것끼리 모아 수를 줄인다
        let (c, lab) = (rgb(p), oklab(&rgb(p)));
        match v.iter_mut().find(|m| dist(&oklab(&m.0), &lab) < SAME * SAME / 4.0) {
            Some((m, n)) => {
                *m = std::array::from_fn(|i| ((m[i] as f64 * *n + c[i] as f64) / (*n + 1.0)) as f32);
                *n += 1.0;
            }
            None => v.push((c, 1.0)),
        }
    }
    join(v, k)
}

/// 구별되지 않는 색을 합치고, 그래도 k개보다 많으면 가까운 것부터 더 합친다
fn join(mut v: Vec<([f32; 3], f64)>, k: usize) -> Vec<[u8; 3]> {
    let mut lab: Vec<[f32; 3]> = v.iter().map(|m| oklab(&m.0)).collect();
    loop {
        let pair = (0..v.len()).flat_map(|i| (0..i).map(move |j| (i, j)));
        let near = pair.map(|(i, j)| (dist(&lab[i], &lab[j]), i, j)).min_by(|a, b| a.0.total_cmp(&b.0));
        let Some((_, i, j)) = near.filter(|n| n.0 < SAME * SAME || v.len() > k) else { break };
        let ((a, n), (b, m)) = (v.remove(i), v[j]);
        lab.remove(i);
        v[j] = (std::array::from_fn(|c| ((a[c] as f64 * n + b[c] as f64 * m) / (n + m)) as f32), n + m);
        lab[j] = oklab(&v[j].0);
    }
    let mut out: Vec<[u8; 3]> = v.iter().map(|m| m.0.map(|x| x.round() as u8)).collect();
    out.sort_unstable();
    out.dedup();
    out
}

/// 칸마다 가장 많은 색 하나. (그림, 칸 안의 점이 그 색과 같은 비율)
fn resample(img: &Img, cols: &[usize], rows: &[usize]) -> (Img, f64) {
    let (w, h) = (cols.len() - 1, rows.len() - 1);
    let (mut px, mut same) = (Vec::with_capacity(w * h), 0usize);
    for r in rows.windows(2) {
        for c in cols.windows(2) {
            let mut n: HashMap<Px, usize> = HashMap::new();
            for y in r[0]..r[1] {
                for x in c[0]..c[1] {
                    *n.entry(img.at(x, y)).or_default() += 1;
                }
            }
            let (p, k) = n.into_iter().max_by(|a, b| a.1.cmp(&b.1).then(b.0.cmp(&a.0))).unwrap();
            px.push(p);
            same += k;
        }
    }
    (Img { w, h, px }, same as f64 / (img.w * img.h) as f64)
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// 좌우 대칭의 작은 괴물. 테두리, 몸, 그늘, 눈이 있다
    pub fn monster(seed: u64, n: usize) -> Img {
        let mut r = Rng(seed);
        let c: Vec<Px> = (0..3).map(|_| [60 + r.below(190) as u8, 60 + r.below(190) as u8, 60 + r.below(190) as u8, 255]).collect();
        let mut body = vec![false; n * n];
        for y in 2..n - 2 {
            let half = (n / 2 - 2) as u64;
            let wide = (half / 3 + r.below(half * 2 / 3 + 1)) as usize;
            (0..=wide).for_each(|d| [n / 2 - 1 - d, n / 2 + d].iter().for_each(|x| body[y * n + x] = true));
        }
        let near = |x: usize, y: usize| {
            [(1, 0), (0, 1), (2, 1), (1, 2)].iter().any(|(i, j)| (x + i).checked_sub(1).is_some_and(|x| (y + j).checked_sub(1).is_some_and(|y| x < n && y < n && body[y * n + x])))
        };
        let mut px = vec![CLEAR; n * n];
        for y in 0..n {
            for x in 0..n {
                px[y * n + x] = if body[y * n + x] {
                    c[(y * 3 / n + (x + y) % 5 / 4) % 3]
                } else if near(x, y) {
                    [20, 16, 32, 255]
                } else {
                    CLEAR
                };
            }
        }
        for x in [n / 2 - 3, n / 2 + 2] {
            px[(n / 3) * n + x] = [255, 255, 255, 255];
        }
        Img { w: n, h: n, px }
    }

    /// 이미지 생성기가 내놓을 법한 꼴: 칸 크기가 정수가 아니고, 경계가 번지고, 색이 흔들리고, 배경이 불투명하다
    pub fn blur_up(s: &Img, cell: f64, noise: i32, back: [u8; 3], seed: u64) -> Img {
        let (w, h) = ((s.w as f64 * cell).round() as usize, (s.h as f64 * cell).round() as usize);
        let mut r = Rng(seed);
        let at = |x: f64, y: f64| {
            let p = s.at(((x / cell) as usize).min(s.w - 1), ((y / cell) as usize).min(s.h - 1));
            if p[3] == 0 {
                [back[0], back[1], back[2]]
            } else {
                [p[0], p[1], p[2]]
            }
        };
        let mut px = vec![];
        for y in 0..h {
            for x in 0..w {
                let mut sum = [0i32; 3];
                for (i, j) in [(0.0, 0.0), (0.9, 0.0), (0.0, 0.9), (0.9, 0.9)] {
                    let p = at(x as f64 + i, y as f64 + j);
                    (0..3).for_each(|k| sum[k] += p[k] as i32);
                }
                let c = sum.map(|v| (v / 4 + r.below(2 * noise as u64 + 1) as i32 - noise).clamp(0, 255) as u8);
                px.push([c[0], c[1], c[2], 255]);
            }
        }
        Img { w, h, px }
    }

    /// 크기가 같을 때, 투명한지와 색이 (눈에 띄지 않는 차이 안에서) 맞는 점의 비율
    pub fn same(a: &Img, b: &Img) -> f64 {
        if (a.w, a.h) != (b.w, b.h) {
            return 0.0;
        }
        let ok = a.px.iter().zip(&b.px).filter(|(p, q)| p[3] == q[3] && (p[3] == 0 || far(**p, [q[0], q[1], q[2]]) <= 24)).count();
        ok as f64 / a.px.len() as f64
    }

    pub fn auto(colors: usize) -> Options {
        Options { colors, palette: vec![], cell: None, key: Key::Auto }
    }

    /// 넓은 단색으로 된 큰 그림: 원래 도트 두 칸씩 같은 색
    fn chunky(seed: u64, n: usize) -> Img {
        let m = monster(seed, n / 2);
        Img { w: n, h: n, px: (0..n * n).map(|i| m.at(i % n / 2, i / n / 2)).enumerate().map(|(i, p)| if p[3] != 0 && i % 37 == 0 { [240, 200, 40, 255] } else { p }).collect() }
    }

    /// 칸마다 크기가 조금씩 다르고, 그림이 큰 배경 가운데 어긋난 자리에 놓인다
    fn drift(s: &Img, cell: f64, wobble: f64, noise: i32, seed: u64) -> Img {
        let mut r = Rng(seed);
        let mut cuts = |n: usize| {
            let mut v = vec![(cell * (1.3 + r.below(100) as f64 / 100.0)).round()];
            (0..n).for_each(|_| v.push(v.last().unwrap() + cell * (1.0 + wobble * (r.below(201) as f64 / 100.0 - 1.0))));
            v
        };
        let (cx, cy) = (cuts(s.w), cuts(s.h));
        let (w, h) = ((cx[s.w] + cell * 1.7) as usize, (cy[s.h] + cell * 2.2) as usize);
        let find = |c: &[f64], x: f64| c.windows(2).position(|k| x >= k[0] && x < k[1]);
        let mut px = vec![];
        for y in 0..h {
            for x in 0..w {
                let mut sum = [0i32; 3];
                for (i, j) in [(0.0, 0.0), (0.9, 0.0), (0.0, 0.9), (0.9, 0.9)] {
                    let p = match (find(&cx, x as f64 + i), find(&cy, y as f64 + j)) {
                        (Some(a), Some(b)) if s.at(a, b)[3] != 0 => s.at(a, b),
                        _ => [250, 0, 250, 255],
                    };
                    (0..3).for_each(|k| sum[k] += p[k] as i32);
                }
                let c = sum.map(|v| (v / 4 + r.below(2 * noise as u64 + 1) as i32 - noise).clamp(0, 255) as u8);
                px.push([c[0], c[1], c[2], 255]);
            }
        }
        Img { w, h, px }
    }

    /// 칸 크기, 흔들림, 여백, 단색의 넓이가 다른 그림들에서 원래 도트를 되찾는가
    #[test]
    fn known_pixel_art_comes_back() {
        let one = |flat: bool, cell: f64, wobble: f64, seed: u64| {
            let m = if flat { chunky(seed + 90, 32) } else { monster(seed * 7 + 5, 24) };
            let r = snap(&drift(&m, cell, wobble, 6, seed), &auto(8)).unwrap();
            same(&crop(&r.img), &crop(&m)) > 0.95
        };
        let all: Vec<(bool, f64, f64, u64)> = [false, true]
            .iter()
            .flat_map(|f| [6.0, 9.4, 14.2, 25.0].map(|c| (*f, c)))
            .flat_map(|(f, c)| [0.0, 0.06, 0.12].map(|w| (f, c, w)))
            .flat_map(|(f, c, w)| (0..12).map(move |s| (f, c, w, s)))
            .collect();
        let good: usize = std::thread::scope(|sc| {
            let hs: Vec<_> = all.chunks(all.len() / 8).map(|v| sc.spawn(move || v.iter().filter(|a| one(a.0, a.1, a.2, a.3)).count())).collect();
            hs.into_iter().map(|h| h.join().unwrap()).sum()
        });
        println!("{}장 중 {good}장 되찾음", all.len());
        assert!(good * 100 >= all.len() * 97, "{}장 중 {good}장", all.len());
    }

    #[test]
    fn colours_background_and_canvas() {
        let m = monster(3, 24);
        // 잡음이 많아도 색이 원래보다 늘지 않는다
        let r = snap(&blur_up(&m, 9.0, 12, [250, 0, 250], 1), &auto(16)).unwrap();
        let mut own: Vec<Px> = m.px.iter().copied().filter(|p| p[3] != 0).collect();
        own.sort_unstable();
        own.dedup();
        assert!(r.palette.len() <= own.len() + 1, "{} / {}", r.palette.len(), own.len());
        assert_eq!(r.key.map(|k| far([k[0], k[1], k[2], 255], [250, 0, 250]) < 24), Some(true));
        // 한 칸짜리 색도 남는다
        let mut dot = m.clone();
        let at = (0..dot.px.len()).filter(|i| dot.px[*i][3] != 0).nth(200).unwrap();
        dot.px[at] = [255, 230, 60, 255];
        let r = snap(&blur_up(&dot, 21.0, 8, [250, 0, 250], 1), &auto(16)).unwrap();
        assert!(r.palette.iter().any(|c| far([c[0], c[1], c[2], 255], [255, 230, 60]) < 24), "{:?}", r.palette);
        // 배경과 같은 색이라도 안쪽에 갇힌 것은 남는다: 흰 배경 위의 흰 눈
        let white = snap(&blur_up(&m, 9.0, 0, [255, 255, 255], 1), &auto(8)).unwrap();
        assert!(same(&crop(&white.img), &crop(&m)) > 0.95);
        // 정한 팔레트 밖의 색은 나오지 않는다
        let palette = vec![[0, 0, 0], [255, 255, 255], [200, 60, 60]];
        let r = snap(&blur_up(&m, 9.0, 4, [250, 0, 250], 1), &Options { palette: palette.clone(), ..auto(8) }).unwrap();
        assert!(r.palette.iter().all(|c| palette.contains(c)));
        // 캔버스: 아래 가운데
        let p = place(&m, 40, 48).unwrap();
        assert_eq!((p.w, p.h, crop(&p).px), (40, 48, crop(&m).px));
        assert!((0..40).any(|x| p.at(x, 47)[3] != 0) && (0..40).all(|x| p.at(x, 0)[3] == 0));
        assert!(place(&m, 8, 8).is_err());
        // 배경을 지우지 말라고 하면 지우지 않는다. 텅 빈 그림은 거절한다
        let r = snap(&blur_up(&m, 9.0, 0, [250, 0, 250], 1), &Options { key: Key::None, ..auto(8) }).unwrap();
        assert!(r.key.is_none() && r.img.px.iter().all(|p| p[3] != 0));
        assert!(snap(&Img { w: 9, h: 9, px: vec![CLEAR; 81] }, &auto(8)).is_err());
    }
}
