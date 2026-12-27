//! 그림 시험들이 함께 쓰는 것: 소스를 임시 폴더에 두고 켠다.
#![allow(dead_code)]

use moru::project::{self, Level};
use moru::render::Canvas;
use moru::session::{Session, Setup};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};

pub struct Game(pub PathBuf);
impl Drop for Game {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
impl Game {
    pub fn new(src: &str) -> Game {
        static N: AtomicU32 = AtomicU32::new(0);
        let d = std::env::temp_dir().join(format!("moru-render-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
        std::fs::create_dir_all(d.join("src")).unwrap();
        std::fs::write(d.join("src/game.moru"), src).unwrap();
        Game(d)
    }
    pub fn open(&self) -> Session {
        self.set("")
    }
    pub fn set(&self, set: &str) -> Session {
        Session::open(&self.0, Setup { set: set.into(), ..Setup::default() }).unwrap_or_else(|e| panic!("{e:#}"))
    }
    /// 값을 바꿔 넣은 순간의 화면
    pub fn view(&self, set: &str) -> Canvas {
        self.set(set).frames(&[0]).remove(0)
    }
    /// 오류의 코드들
    pub fn errors(src: &str) -> Vec<String> {
        let g = Game::new(src);
        match Session::open(&g.0, Setup::default()) {
            Ok(_) => vec![],
            Err(e) => e["errors"].as_array().unwrap().iter().map(|d| d["code"].as_str().unwrap().into()).collect(),
        }
    }
    pub fn proved(&self) {
        let p = project::open(&self.0).unwrap().unwrap_or_else(|e| panic!("{}", project::diags(&e)));
        let v = project::verify(&p, Level::Full);
        assert!(v.ok(), "{}", v.text(&p.p));
    }
}

pub fn at(c: &Canvas, x: i64, y: i64) -> u32 {
    c.px[(y * c.w + x) as usize]
}
pub fn list(v: impl IntoIterator<Item = i64>) -> String {
    format!("[{}]", v.into_iter().map(|n| n.to_string()).collect::<Vec<_>>().join(", "))
}

/// 비치는 정도가 제각각인 PNG 를 art/ 에 둔 게임
pub fn with_art(name: &str, w: usize, h: usize, px: Vec<[u8; 4]>, src: &str) -> Game {
    let g = Game::new(src);
    std::fs::create_dir_all(g.0.join("art")).unwrap();
    std::fs::write(g.0.join("art").join(name), moru::picture::write(&moru::snap::Img { w, h, px })).unwrap();
    g
}
