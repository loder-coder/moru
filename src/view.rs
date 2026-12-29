//! 결과물을 눈으로 볼 수 있게: 그림의 점들과, 애니메이션이면 클립마다 몇 번째 그림을 몇 틱 보이는가.
//!
//! 컴파일된 것에서 꺼내므로 게임이 그리는 것과 같은 그림이다. 보는 빠르기는 화면의 일이고 여기의 틱은 바뀌지 않는다.

use crate::project::Project;
use crate::render::Canvas;
use serde_json::{json, Value};

#[derive(Clone, Debug, PartialEq)]
pub struct Image {
    pub w: i64,
    pub h: i64,
    /// 0xTTRRGGBB. 맨 앞은 투명한 정도다 (ir::SpriteD)
    pub px: Vec<u32>,
}

impl Image {
    pub fn flipped(&self) -> Image {
        Image { px: self.px.chunks(self.w.max(1) as usize).flat_map(|r| r.iter().rev().copied()).collect(), ..*self }
    }
}

impl From<&Canvas> for Image {
    fn from(c: &Canvas) -> Image {
        Image { w: c.w, h: c.h, px: c.px.iter().map(|p| p & 0xff_ffff).collect() }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Clip {
    pub name: String,
    /// 장마다: 그림의 번호, 뒤집는가, 머무는 틱
    pub frames: Vec<(usize, bool, i64)>,
    pub once: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct View {
    pub images: Vec<Image>,
    pub clips: Vec<Clip>,
}

/// 그림이 있는 결과물이면 그 그림
pub fn view(p: &Project, name: &str) -> Option<View> {
    let sprite = |i: usize| (p.p.sprites[i].w, p.p.sprites[i].h, p.p.sprites[i].px.clone());
    let image = |(w, h, px): (i64, i64, Vec<u32>)| Image { w, h, px };
    if let Some(f) = name.strip_prefix("art/") {
        return Some(View { images: vec![image(p.art.get(f)?.clone().ok()?)], clips: vec![] });
    }
    let (word, n) = name.split_once(' ')?;
    match word {
        "sprite" => Some(View { images: vec![image(sprite(p.p.sprites.iter().position(|s| s.name == n)?))], clips: vec![] }),
        "anim" => {
            let a = p.p.anims.iter().find(|a| a.name == n)?;
            let table = |i: usize| &p.p.arrays[i].init;
            let mut used: Vec<usize> = vec![];
            let mut clips = vec![];
            for (c, name) in p.p.enums[a.of].variants.iter().enumerate() {
                let frames = (0..=table(a.last)[c] as usize).map(|k| {
                    let at = c * a.frames as usize + k;
                    let pic = table(a.pic)[at];
                    let of = (pic / 2) as usize;
                    let i = used.iter().position(|u| *u == of).unwrap_or_else(|| {
                        used.push(of);
                        used.len() - 1
                    });
                    (i, pic % 2 == 1, table(a.len)[at])
                });
                clips.push(Clip { name: name.clone(), frames: frames.collect(), once: table(a.once)[c] == 1 });
            }
            Some(View { images: used.into_iter().map(|i| image(sprite(i))).collect(), clips })
        }
        _ => None,
    }
}

impl View {
    /// 주석이 가리키는 그림들. 클립을 말하지 않으면 첫 그림이고, 장을 말하지 않으면 그 클립의 모든 장이다
    pub fn shown(&self, clip: Option<&str>, frames: &[u32]) -> Result<Vec<Image>, String> {
        let Some(clip) = clip else { return Ok(self.images.first().cloned().into_iter().collect()) };
        let c = self.clips.iter().find(|c| c.name == clip).ok_or(format!("클립 `{clip}` 이(가) 없음"))?;
        let all: Vec<u32> = if frames.is_empty() { (0..c.frames.len() as u32).collect() } else { frames.to_vec() };
        all.iter()
            .map(|k| {
                let (i, flip, _) = c.frames.get(*k as usize).ok_or(format!("클립 `{clip}` 에 {k}번 장이 없음"))?;
                Ok(if *flip { self.images[*i].flipped() } else { self.images[*i].clone() })
            })
            .collect()
    }

    /// 웹 화면에 건넬 한 덩이: 머리의 길이(u32, 작은 자리부터), 머리(JSON), 그림마다 점들(빨강 초록 파랑 불투명도)
    pub fn packet(&self, more: Value) -> Vec<u8> {
        let clip = |c: &Clip| json!({ "name": c.name, "frames": c.frames, "once": c.once });
        let mut head = json!({ "images": self.images.iter().map(|i| [i.w, i.h]).collect::<Vec<_>>(), "clips": self.clips.iter().map(clip).collect::<Vec<_>>() });
        if let (Some(h), Value::Object(m)) = (head.as_object_mut(), more) {
            h.extend(m);
        }
        let head = head.to_string().into_bytes();
        let mut out = (head.len() as u32).to_le_bytes().to_vec();
        out.extend(head);
        for p in self.images.iter().flat_map(|i| &i.px) {
            out.extend([(p >> 16) as u8, (p >> 8) as u8, *p as u8, 255 - (p >> 24) as u8]);
        }
        out
    }
}
