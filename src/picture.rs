//! art/ 폴더의 PNG를 스프라이트로 읽는다.

use crate::check::{Art, Picture};
use std::path::Path;

pub fn folder(dir: &Path) -> Art {
    let Ok(d) = std::fs::read_dir(dir) else { return Art::new() };
    let files = d.filter_map(|e| e.ok().map(|e| e.path()));
    let pngs = files.filter(|p| p.extension().is_some_and(|x| x.eq_ignore_ascii_case("png")));
    pngs.map(|p| (p.file_name().unwrap().to_string_lossy().into_owned(), std::fs::read(&p).map_err(|e| e.to_string()).and_then(|b| decode(&b)))).collect()
}

/// 반보다 옅은 점은 투명으로 본다. 엔진에는 반투명이 없다.
pub fn decode(b: &[u8]) -> Picture {
    let mut d = png::Decoder::new(std::io::Cursor::new(b));
    d.set_transformations(png::Transformations::normalize_to_color8());
    let mut r = d.read_info().map_err(|e| format!("PNG가 아니거나 깨짐 ({e})"))?;
    let (w, h) = (r.info().width, r.info().height);
    if w > 1024 || h > 1024 {
        return Err(format!("{w}x{h}: 가로세로 1024 이하여야 함"));
    }
    let mut buf = vec![0; r.output_buffer_size().ok_or("너무 큼")?];
    let o = r.next_frame(&mut buf).map_err(|e| format!("PNG가 깨짐 ({e})"))?;
    let rgb = |r: u8, g: u8, b: u8, a: u8| if a < 128 { u32::MAX } else { (r as u32) << 16 | (g as u32) << 8 | b as u32 };
    let px = &buf[..o.buffer_size()];
    let px = match o.color_type {
        png::ColorType::Rgba => px.chunks(4).map(|p| rgb(p[0], p[1], p[2], p[3])).collect(),
        png::ColorType::Rgb => px.chunks(3).map(|p| rgb(p[0], p[1], p[2], 255)).collect(),
        png::ColorType::GrayscaleAlpha => px.chunks(2).map(|p| rgb(p[0], p[0], p[0], p[1])).collect(),
        png::ColorType::Grayscale => px.iter().map(|p| rgb(*p, *p, *p, 255)).collect(),
        png::ColorType::Indexed => return Err("색상표를 풀 수 없음".into()),
    };
    Ok((w as i64, h as i64, px))
}
