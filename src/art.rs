//! `moru art`: 만들어 온 그림을 게임에 쓸 수 있는 도트로 고쳐 art/ 에 넣고, 출처를 art/assets.json 에 남긴다.

use crate::fence::{self, Fence};
use crate::picture;
use crate::snap::{self, Img, Options, Snapped};
use serde_json::{json, Map, Value};

pub const LIST: &str = "assets.json";

pub struct Import<'a> {
    pub name: &'a str,
    pub from: &'a str,
    pub source: Option<&'a str>,
    pub license: Option<&'a str>,
    pub size: Option<(usize, usize)>,
    pub replace: bool,
}

/// 크기, 색, 칸, 배경의 옵션. 명령줄과 MCP 가 같은 이름을 쓴다
pub fn options(get: &dyn Fn(&str) -> Option<String>) -> Result<(Options, Option<(usize, usize)>), String> {
    let color = |s: &str| {
        let h = s.trim().trim_start_matches('#');
        let n = u32::from_str_radix(h, 16).ok().filter(|_| h.len() == 6).ok_or(format!("`{s}`: 색은 #rrggbb"))?;
        Ok::<_, String>([(n >> 16) as u8, (n >> 8) as u8, n as u8])
    };
    let size = |s: String| {
        let v = s.split_once('x').and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?)));
        v.filter(|v: &(usize, usize)| (1..=1024).contains(&v.0) && (1..=1024).contains(&v.1)).ok_or("size 는 32x32 꼴이어야 함 (1024 이하)")
    };
    let o = Options {
        colors: get("colors").map_or(Ok(16), |s| s.parse::<i64>()).map_err(|_| "colors 에는 숫자가 필요합니다")?.clamp(1, 64) as usize,
        palette: get("palette").map_or(Ok(vec![]), |s| s.split(',').map(color).collect())?,
        cell: get("cell").map(|s| s.parse()).transpose().map_err(|_| "cell 에는 숫자가 필요합니다")?,
        key: match get("key").as_deref() {
            None | Some("auto") => snap::Key::Auto,
            Some("none") => snap::Key::None,
            Some(c) => snap::Key::Color(color(c)?),
        },
    };
    Ok((o, get("size").map(size).transpose()?))
}

/// 출처 기록. 아직 없으면 비었고, 있는데 읽을 수 없으면 오류다 (새로 써서 지워 버리지 않는다)
pub fn list(f: &Fence) -> Result<Map<String, Value>, String> {
    if !f.list("art", ".json")?.iter().any(|n| n == LIST) {
        return Ok(Map::new());
    }
    let s = f.text(&format!("art/{LIST}"), 16 << 20)?;
    serde_json::from_str(&s).map_err(|e| format!("art/{LIST} 를 읽을 수 없음: {e}"))
}

/// 고친 그림과 그 출처 기록. 아직 어디에도 적지 않는다
pub fn clean(bytes: &[u8], o: &Options, i: &Import) -> Result<(Img, Snapped, Value), String> {
    let r = snap::snap(&picture::read(bytes, 4096)?, o)?;
    let img = match i.size {
        Some((w, h)) => snap::place(&r.img, w, h)?,
        None => r.img.clone(),
    };
    if img.w > 1024 || img.h > 1024 {
        return Err(format!("결과가 {}x{} 로 너무 큼 (1024 이하). 도트 그림이 아니면 --cell 로 칸 크기를 정한다", img.w, img.h));
    }
    let hex = |c: &[u8; 3]| format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2]);
    let said = json!({
        "size": [img.w, img.h],
        "palette": r.palette.iter().map(hex).collect::<Vec<_>>(),
        "from": i.from,
        "source": i.source,
        "license": i.license,
        "import": { "cell": (r.cell * 100.0).round() / 100.0, "fit": (r.fit * 1000.0).round() / 1000.0, "background": r.key.as_ref().map(hex) },
    });
    Ok((img, r, said))
}

/// 출처를 적는다. 있던 그림이면 version 을 올린다
pub fn note(f: &Fence, file: &str, said: &Value) -> Result<(), String> {
    let mut all = list(f)?;
    let old = all.get(file).and_then(|v| v["version"].as_u64()).unwrap_or(0);
    let mut new = Map::from_iter([("version".to_string(), Value::from(old + 1))]);
    new.extend(said.as_object().cloned().unwrap_or_default());
    all.insert(file.into(), new.into());
    f.write(&format!("art/{LIST}"), (serde_json::to_string_pretty(&all).unwrap() + "\n").as_bytes())
}

/// 그림을 고쳐 넣는다. 이미 있는 이름이면 replace 일 때만 바꾸고 version 을 올린다.
pub fn import(f: &Fence, bytes: &[u8], o: &Options, i: &Import) -> Result<(Img, Snapped), String> {
    let stem = fence::name(i.name.strip_suffix(".png").unwrap_or(i.name))?;
    if stem.starts_with('.') {
        return Err(format!("`{stem}`: 점으로 시작하지 않는 이름을 쓴다"));
    }
    let file = format!("{stem}.png");
    // 출처 기록을 읽을 수 없으면 그림도 넣지 않는다
    list(f)?;
    // Windows 는 대소문자가 달라도 같은 파일로 본다
    let same = f.list("art", ".png")?.into_iter().find(|n| n.to_lowercase() == file.to_lowercase());
    if let Some(n) = same.as_ref().filter(|n| **n != file) {
        return Err(format!("art/{n} 와(과) 대소문자만 다른 이름"));
    }
    if same.is_some() && !i.replace {
        return Err(format!("art/{file} 이(가) 이미 있음. 바꾸려면 --replace"));
    }
    let (img, r, said) = clean(bytes, o, i)?;
    f.write(&format!("art/{file}"), &picture::write(&img))?;
    note(f, &file, &said)?;
    Ok((img, r))
}

/// art/ 의 그림마다 한 줄: 크기, 색의 수, 손볼 곳
pub fn check(f: &Fence) -> Result<Vec<(String, String, Vec<String>)>, String> {
    let all = list(f)?;
    let names = f.list("art", ".png")?;
    let gone = all.keys().filter(|k| !names.contains(k)).map(|k| (k.clone(), "파일 없음".into(), vec![format!("art/{LIST} 에만 있음")]));
    let mut out: Vec<_> = gone.collect();
    for n in &names {
        let mut bad = vec![];
        let shown = match f.read(&format!("art/{n}"), picture::MOST).and_then(|b| picture::read(&b, 1024)) {
            Err(e) => {
                bad.push(e);
                "읽을 수 없음".into()
            }
            Ok(i) => {
                let mut colors: Vec<_> = i.px.iter().filter(|p| p[3] >= 128).map(|p| [p[0], p[1], p[2]]).collect();
                colors.sort_unstable();
                colors.dedup();
                let half = i.px.iter().filter(|p| p[3] != 0 && p[3] != 255).count();
                if colors.len() > 64 {
                    bad.push("색이 너무 많음: 도트 그림이 아니면 `moru art 그림.png` 로 고친다".into());
                }
                if colors.is_empty() {
                    bad.push("전부 투명함".into());
                }
                // 비치는 점은 그대로 비치게 그려진다. 빛이나 그림자가 아니라면 흐려진 가장자리일 수 있다
                let soft = if half > 0 { format!(", 비치는 점 {half}") } else { String::new() };
                format!("{}x{} 색 {}{soft}", i.w, i.h, colors.len())
            }
        };
        match all.get(n) {
            None => bad.push(format!("출처 기록 없음 (art/{LIST})")),
            Some(v) if v["license"].is_null() => bad.push("라이선스를 적지 않음".into()),
            _ => {}
        }
        out.push((n.clone(), shown, bad));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::snap::tests::{auto, blur_up, monster};

    #[test]
    fn imported_pictures_work_in_a_game_and_keep_their_origin() {
        let dir = std::env::temp_dir().join(format!("moru-art-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let f = Fence::new(&dir).unwrap();
        let raw = picture::write(&blur_up(&monster(5, 24), 11.3, 6, [0, 200, 0], 2));
        let mut i = Import { name: "slime", from: "raw.png", source: Some("직접 그림"), license: None, size: Some((32, 32)), replace: false };
        let (img, _) = import(&f, &raw, &auto(8), &i).unwrap();
        assert_eq!((img.w, img.h), (32, 32));
        // 엔진이 읽는 그림이 저장한 그림과 같다
        let art = picture::folder(&f).unwrap();
        let (w, h, px) = art["slime.png"].as_ref().unwrap();
        assert_eq!((*w, *h, px.iter().filter(|p| **p != u32::MAX).count()), (32, 32, img.px.iter().filter(|p| p[3] != 0).count()));
        // 있는 그림은 모르는 새 바뀌지 않고, 바꾸면 판이 오른다
        assert!(import(&f, &raw, &auto(8), &i).is_err());
        assert_eq!(check(&f).unwrap()[0].2, ["라이선스를 적지 않음"]);
        (i.replace, i.license) = (true, Some("CC0-1.0"));
        import(&f, &raw, &auto(8), &i).unwrap();
        let all = list(&f).unwrap();
        assert_eq!((all["slime.png"]["version"].as_u64(), all["slime.png"]["license"].as_str()), (Some(2), Some("CC0-1.0")));
        std::fs::write(dir.join("art/other.png"), &raw).unwrap();
        let c = check(&f).unwrap();
        assert!(c[0].0 == "other.png" && c[0].2.len() == 2 && c[1].2.is_empty(), "{c:?}");
        for bad in ["../x", "a/b", "", "c:x"] {
            assert!(import(&f, &raw, &auto(8), &Import { name: bad, ..i }).is_err());
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
