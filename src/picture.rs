//! art/ 폴더의 PNG를 스프라이트로 읽는다.

use crate::check::{Art, Picture};
use crate::fence::Fence;
use crate::snap::Img;

/// 그림 파일의 크기
pub const MOST: u64 = 32 << 20;

/// 프로젝트의 art/ 에 있는 모든 PNG. 읽지 못한 것은 까닭을 담아 둔다 (쓰는 곳에서 오류가 된다)
pub fn folder(f: &Fence) -> Result<Art, String> {
    let names = f.list("art", ".png")?;
    Ok(names.into_iter().map(|n| (n.clone(), f.read(&format!("art/{n}"), MOST).and_then(|b| decode(&b)))).collect())
}

/// 반보다 옅은 점은 투명으로 본다. 엔진에는 반투명이 없다.
pub fn decode(b: &[u8]) -> Picture {
    let i = read(b, 1024)?;
    let px = i.px.iter().map(|p| if p[3] < 128 { u32::MAX } else { (p[0] as u32) << 16 | (p[1] as u32) << 8 | p[2] as u32 }).collect();
    Ok((i.w as i64, i.h as i64, px))
}

pub fn read(b: &[u8], most: u32) -> Result<Img, String> {
    let mut d = png::Decoder::new(std::io::Cursor::new(b));
    d.set_transformations(png::Transformations::normalize_to_color8());
    let mut r = d.read_info().map_err(|e| format!("PNG가 아니거나 깨짐 ({e})"))?;
    let (w, h) = (r.info().width, r.info().height);
    if w > most || h > most {
        return Err(format!("{w}x{h}: 가로세로 {most} 이하여야 함"));
    }
    let mut buf = vec![0; r.output_buffer_size().ok_or("너무 큼")?];
    let o = r.next_frame(&mut buf).map_err(|e| format!("PNG가 깨짐 ({e})"))?;
    let px = &buf[..o.buffer_size()];
    let px = match o.color_type {
        png::ColorType::Rgba => px.chunks(4).map(|p| [p[0], p[1], p[2], p[3]]).collect(),
        png::ColorType::Rgb => px.chunks(3).map(|p| [p[0], p[1], p[2], 255]).collect(),
        png::ColorType::GrayscaleAlpha => px.chunks(2).map(|p| [p[0], p[0], p[0], p[1]]).collect(),
        png::ColorType::Grayscale => px.iter().map(|p| [*p, *p, *p, 255]).collect(),
        png::ColorType::Indexed => return Err("색상표를 풀 수 없음".into()),
    };
    Ok(Img { w: w as usize, h: h as usize, px })
}

pub fn write(i: &Img) -> Vec<u8> {
    let mut out = vec![];
    let mut e = png::Encoder::new(&mut out, i.w as u32, i.h as u32);
    e.set_color(png::ColorType::Rgba);
    e.set_depth(png::BitDepth::Eight);
    e.write_header().and_then(|mut w| w.write_image_data(&i.px.concat())).expect("메모리에 쓰기");
    out
}
