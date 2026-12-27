//! 경로 공격 시험. 진짜 `moru` 실행 파일과 `moru mcp` 에 프로젝트 밖을 가리키는 경로를 준다.
//!
//! 임시 폴더 하나에 `project` 와 `outside` 를 나란히 두고, 끝난 뒤 `outside` 가 한 바이트도 바뀌지 않았는지 본다.
//! 사용자의 진짜 파일은 건드리지 않는다. 네트워크 경로는 이 컴퓨터(localhost)의 없는 공유 이름만 쓴다.

use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

fn exe() -> String {
    std::env::var("MORU_EXE").unwrap_or(env!("CARGO_BIN_EXE_moru").into())
}

const GAME: &str = "game \"울타리\" { screen 32 32 }
state { n: int[0 to 9] = 0 }
system go writes n { if pressed(Key.A) { n = min(n + 1, 9) } }
tick { go }
draw { background(#000000) }";

struct Place {
    top: PathBuf,
    before: BTreeMap<PathBuf, Vec<u8>>,
}

fn png(color: u8) -> Vec<u8> {
    let mut out = vec![];
    let mut e = png::Encoder::new(&mut out, 8, 8);
    e.set_color(png::ColorType::Rgba);
    // 가장자리는 비고 가운데가 두 색인 그림
    let dot = |i: usize| if (2..6).contains(&(i % 8)) && (2..6).contains(&(i / 8)) { [color, (i % 2 * 90) as u8, 80, 255] } else { [0; 4] };
    e.write_header().unwrap().write_image_data(&(0..64).flat_map(dot).collect::<Vec<u8>>()).unwrap();
    out
}

fn all(dir: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().path()).map(|p| (p.clone(), std::fs::read(&p).unwrap())).collect()
}

impl Place {
    fn new(tag: &str) -> Place {
        let top = std::env::temp_dir().join(format!("moru-fence-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&top);
        for d in ["outside", "project/src", "project/raw"] {
            std::fs::create_dir_all(top.join(d)).unwrap();
        }
        std::fs::write(top.join("outside/secret.txt"), "비밀").unwrap();
        std::fs::write(top.join("outside/secret.png"), png(200)).unwrap();
        std::fs::write(top.join("project/src/game.moru"), GAME).unwrap();
        std::fs::write(top.join("project/raw/hero.png"), png(100)).unwrap();
        let before = all(&top.join("outside"));
        Place { top, before }
    }
    fn project(&self) -> PathBuf {
        self.top.join("project")
    }
    fn outside(&self) -> PathBuf {
        self.top.join("outside")
    }
    fn safe(&self, after: &str) {
        assert!(all(&self.outside()) == self.before, "{after}: 프로젝트 밖이 바뀜: {:?}", all(&self.outside()).keys());
    }
    /// 여러 도구를 한 서버에서 차례로 부른다: (되었는가, 글)
    fn tools(&self, calls: &[(&str, Value)]) -> Vec<(bool, String)> {
        let (v, errors) = self.tools_and_errors(calls);
        assert!(errors.is_empty(), "{errors}");
        v
    }
    /// 표준 오류로 나온 말도 함께
    fn tools_and_errors(&self, calls: &[(&str, Value)]) -> (Vec<(bool, String)>, String) {
        let mut c = Command::new(exe()).arg("mcp").arg(self.project()).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
        let mut to = c.stdin.take().unwrap();
        for (i, (name, args)) in calls.iter().enumerate() {
            writeln!(to, "{}", json!({ "jsonrpc": "2.0", "id": i, "method": "tools/call", "params": { "name": name, "arguments": args } })).unwrap();
        }
        drop(to);
        let o = c.wait_with_output().unwrap();
        let errors = String::from_utf8(o.stderr).unwrap();
        assert!(o.status.success(), "{errors}");
        let v: Vec<Value> = String::from_utf8(o.stdout).unwrap().lines().map(|l| serde_json::from_str(l).unwrap()).collect();
        assert_eq!(v.len(), calls.len());
        let text = |v: &Value| v["result"]["content"].as_array().unwrap().iter().find_map(|c| c["text"].as_str().map(String::from)).unwrap();
        (v.iter().map(|v| (v["result"]["isError"] == false, text(v))).collect(), errors)
    }
    /// 사람이 없는 터미널에서 명령을 친다
    fn run(&self, args: &[&str]) -> Output {
        Command::new(exe()).args(args).current_dir(self.project()).stdin(Stdio::null()).output().unwrap()
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        // 링크를 먼저 끊는다. 지우는 일이 링크를 따라 밖으로 나가지 않게
        for d in ["art", "proof", "raw/link", "src/link"] {
            let _ = std::fs::remove_dir(self.project().join(d));
        }
        let _ = std::fs::remove_dir_all(&self.top);
    }
}

/// 폴더를 가리키는 링크. Windows 의 정션은 관리자 권한 없이도 만들 수 있다 (그래서 AI 도 만들 수 있다)
fn link(at: &Path, to: &Path) {
    #[cfg(windows)]
    {
        let o = Command::new("cmd").args(["/c", "mklink", "/J"]).arg(back(at)).arg(back(to)).output().unwrap();
        assert!(o.status.success(), "정션을 만들지 못함: {}", String::from_utf8_lossy(&o.stderr));
    }
    #[cfg(unix)]
    std::os::unix::fs::symlink(to, at).unwrap();
}

#[cfg(windows)]
fn back(p: &Path) -> String {
    p.to_str().unwrap().replace('/', "\\")
}

/// 심볼릭 링크. Windows 에서는 관리자 권한이나 개발자 모드가 있어야 만들 수 있다.
/// 만들 수 없으면 건너뛰되, MORU_NEED_SYMLINK 가 있으면(CI) 건너뛰지 않고 실패한다
fn symlink(at: &Path, to: &Path) -> bool {
    #[cfg(windows)]
    let r = if to.is_dir() { std::os::windows::fs::symlink_dir(to, at) } else { std::os::windows::fs::symlink_file(to, at) };
    #[cfg(unix)]
    let r = std::os::unix::fs::symlink(to, at);
    if let Err(e) = &r {
        assert!(std::env::var_os("MORU_NEED_SYMLINK").is_none(), "심볼릭 링크 시험을 건너뛸 수 없는 곳인데 만들지 못함: {e}");
        println!("건너뜀: 이 컴퓨터에서는 심볼릭 링크를 만들 권한이 없음 ({e})");
    }
    r.is_ok()
}

/// AI 가 주는 경로로는 프로젝트 밖의 파일을 읽을 수 없다.
#[test]
fn art_import_cannot_read_outside() {
    let p = Place::new("read");
    let abs = p.outside().join("secret.png").to_str().unwrap().to_string();
    let long = format!("raw/{}hero.png", "a/".repeat(3000));
    let bad = [
        "../outside/secret.png".to_string(),
        "../../secret.txt".into(),
        "..\\outside\\secret.png".into(),
        "raw/../../outside/secret.png".into(),
        "raw\\..\\../outside/secret.png".into(),
        "./raw/.././../outside/secret.png".into(),
        abs.clone(),
        abs.replace('\\', "/"),
        format!("\\\\?\\{abs}"),
        format!("file:///{}", abs.replace('\\', "/")),
        abs.split_once(':').map_or(abs.clone(), |(_, rest)| rest.to_string()),
        abs.split_once(':').map_or(abs.clone(), |(d, _)| format!("{d}:secret.png")),
        "\\\\localhost\\moru-none\\secret.png".into(),
        "//localhost/moru-none/secret.png".into(),
        "raw/hero.png:hidden".into(),
        "NUL".into(),
        "raw/CON.png".into(),
        "raw/hero.png\0.txt".into(),
        "raw".into(),
        ".".into(),
        "".into(),
        "raw/none.png".into(),
        "none/hero.png".into(),
        "raw/hero.png/x".into(),
        long,
    ];
    let calls: Vec<_> = bad.iter().map(|f| ("art_import", json!({ "file": f, "name": "x", "source": "사람", "license": "CC0" }))).collect();
    for (f, (ok, said)) in bad.iter().zip(p.tools(&calls)) {
        let other = ["인자", "투명"].iter().any(|w| said.contains(w));
        assert!(!ok && !other, "{:?}: {said}", f.chars().take(80).collect::<String>());
        println!("막음 {:<44} {}", format!("{:?}", f.chars().take(40).collect::<String>()), said.lines().next().unwrap().chars().take(110).collect::<String>());
    }
    assert!(!p.project().join("art").exists(), "실패했는데 남은 것이 있음");
    p.safe("읽기 공격");
    // 프로젝트 안의 것은 그대로 된다
    let good: Vec<_> = ["raw/hero.png", "raw\\hero.png", "./raw//hero.png"]
        .iter()
        .enumerate()
        .map(|(i, f)| ("art_import", json!({ "file": f, "name": format!("h{i}"), "source": "사람", "license": "CC0" })))
        .collect();
    for r in p.tools(&good) {
        assert!(r.0, "{}", r.1);
    }
    let l: Value = serde_json::from_slice(&std::fs::read(p.project().join("art/assets.json")).unwrap()).unwrap();
    assert!(l["h1.png"]["license"] == "CC0" && l["h1.png"]["from"] == "hero.png", "{l}");
}

/// 만드는 파일의 이름으로도 art/ 와 proof/play/ 를 벗어날 수 없다.
#[test]
fn made_names_stay_in_their_folder() {
    let p = Place::new("name");
    let bad = ["../x", "..\\x", "a/b", "a\\b", "C:x", "C:\\x", "/x", "\\\\localhost\\none\\x", "NUL", "con", "aux.png", "x.", "x ", "a:b", "..", ".", "a\0b", "a*b"];
    let mut calls: Vec<_> = bad.iter().map(|n| ("art_import", json!({ "file": "raw/hero.png", "name": n, "source": "사람", "license": "CC0" }))).collect();
    calls.push(("game_start", json!({ "input": "A*1" })));
    calls.extend(bad.iter().map(|n| ("game_save_trace", json!({ "name": n }))));
    for ((tool, a), (ok, said)) in calls.iter().zip(p.tools(&calls)) {
        // 다른 까닭으로 거절된 것을 막은 것으로 세지 않는다
        let why = ["이름", "장치"].iter().any(|w| said.contains(w)) && !said.contains("인자");
        assert!(ok == (*tool == "game_start") && (ok || why), "{tool} {a}: {said}");
    }
    let names: Vec<_> = std::fs::read_dir(p.project()).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
    // 이름을 받지 못한 플레이는 연결이 끝날 때 엔진이 정한 이름으로만 남는다
    assert!(names.len() == 3 && names.contains(&"proof".into()), "만들어진 것이 있음: {names:?}");
    for (d, only) in [("proof", "play"), ("proof/play", "auto"), ("proof/play/auto", "0001-g1.trace")] {
        let names: Vec<_> = std::fs::read_dir(p.project().join(d)).unwrap().map(|e| e.unwrap().file_name()).collect();
        assert_eq!(names, [only], "{d}");
    }
    p.safe("이름 공격");
    // 대조: 같은 호출에 바른 이름을 주면 된다
    let good =
        [("art_import", json!({ "file": "raw/hero.png", "name": "x", "source": "사람", "license": "CC0" })), ("game_start", json!({ "input": "A*1" })), ("game_save_trace", json!({ "name": "x" }))];
    assert!(p.tools(&good).iter().all(|r| r.0));
    assert!(p.project().join("art/x.png").exists() && p.project().join("proof/play/x.trace").exists());
}

/// 프로젝트 안에 놓인 링크를 따라 밖을 읽거나 쓰지 않는다.
#[test]
fn links_do_not_lead_outside() {
    let p = Place::new("link");
    let (dir, out) = (p.project(), p.outside());
    link(&dir.join("raw/link"), &out);
    let import = |file: &str, name: &str| ("art_import", json!({ "file": file, "name": name, "source": "사람", "license": "CC0", "replace": true }));
    let r = p.tools(&[import("raw/link/secret.png", "x")]);
    assert!(!r[0].0 && r[0].1.contains("밖을 가리키는 링크"), "{}", r[0].1);
    // art/ 가 밖을 가리키면 쓰지도, 읽지도 않는다
    link(&dir.join("art"), &out);
    let r = p.tools(&[import("raw/hero.png", "secret"), ("art_check", json!({})), ("game_start", json!({}))]);
    assert!(r.iter().all(|r| !r.0 && r.1.contains("밖을 가리키는 링크")), "{r:?}");
    p.safe("art 링크");
    std::fs::remove_dir(dir.join("art")).unwrap();
    // proof/ 도 마찬가지다
    link(&dir.join("proof"), &out);
    let (r, errors) = p.tools_and_errors(&[("game_start", json!({ "input": "A*1" })), ("game_save_trace", json!({ "name": "x" })), ("check", json!({}))]);
    // 끝날 때 저절로 남기는 것도 밖에는 쓰지 못하고, 못 남겼다고 말한다
    assert!(errors.contains("적지 못함") && errors.contains("밖을 가리키는 링크"), "{errors}");
    assert!(r[0].0 && !r[1].0, "{r:?}");
    assert!(r[2].1.contains("not_saved"), "검수 결과를 남기지 못한 것을 알려야 함: {}", r[2].1);
    let o = p.run(&["check"]);
    assert!(String::from_utf8_lossy(&o.stderr).contains("남기지 못함"));
    p.safe("proof 링크");
    std::fs::remove_dir(dir.join("proof")).unwrap();
    // 프로젝트 안을 가리키는 링크는 괜찮다
    std::fs::create_dir(dir.join("pictures")).unwrap();
    link(&dir.join("art"), &dir.join("pictures"));
    let r = p.tools(&[import("raw/hero.png", "hero")]);
    assert!(r[0].0 && dir.join("pictures/hero.png").exists(), "{r:?}");
    p.safe("안쪽 링크");
}

/// 쓸 자리에 밖의 파일로 이어진 것이 있으면, 밖의 파일이 아니라 그 이름이 바뀐다.
#[test]
fn writing_never_goes_through_a_link() {
    let p = Place::new("through");
    std::fs::create_dir(p.project().join("art")).unwrap();
    // 하드 링크: 두 이름이 한 파일을 가리킨다. 그 자리에 쓰면 밖의 파일이 바뀐다
    std::fs::hard_link(p.outside().join("secret.png"), p.project().join("art/a.png")).unwrap();
    let import = |name: &str| ("art_import", json!({ "file": "raw/hero.png", "name": name, "source": "사람", "license": "CC0", "replace": true }));
    let r = p.tools(&[import("a")]);
    assert!(r[0].0, "{r:?}");
    p.safe("하드 링크");
    // 폴더를 가리키는 링크가 파일의 자리에 있어도 그 폴더에 쓰지 않는다
    link(&p.project().join("art/c.png"), &p.outside());
    p.tools(&[import("c")]);
    p.safe("파일 자리의 정션");
    let _ = std::fs::remove_dir(p.project().join("art/c.png"));
    let left: Vec<_> = std::fs::read_dir(p.project().join("art")).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).filter(|n| n.ends_with(".tmp")).collect();
    assert!(left.is_empty(), "{left:?}");
}

/// 진짜 심볼릭 링크로 같은 공격을 한다: 파일과 폴더, 읽기와 쓰기.
#[test]
fn symlinks_do_not_lead_outside() {
    let p = Place::new("symlink");
    let (dir, out) = (p.project(), p.outside());
    if !symlink(&dir.join("raw/file.png"), &out.join("secret.png")) {
        return;
    }
    let import = |file: &str, name: &str| ("art_import", json!({ "file": file, "name": name, "source": "사람", "license": "CC0", "replace": true }));
    assert!(symlink(&dir.join("raw/dir"), &out));
    std::fs::create_dir(dir.join("art")).unwrap();
    assert!(symlink(&dir.join("art/b.png"), &out.join("secret.png")));
    let r = p.tools(&[import("raw/file.png", "x"), import("raw/dir/secret.png", "x"), import("raw/hero.png", "b")]);
    assert!(r[..2].iter().all(|r| !r.0 && r.1.contains("밖을 가리키는 링크")), "{r:?}");
    p.safe("심볼릭 링크");
    // 쓰기가 되었으면 링크가 있던 자리는 이제 보통 파일이다
    assert!(r[2].0 == std::fs::symlink_metadata(dir.join("art/b.png")).unwrap().is_file(), "{r:?}");
    let _ = std::fs::remove_file(dir.join("art/b.png"));
    std::fs::remove_dir_all(dir.join("art")).unwrap();
    assert!(symlink(&dir.join("art"), &out));
    let r = p.tools(&[import("raw/hero.png", "secret"), ("art_check", json!({}))]);
    assert!(r.iter().all(|r| !r.0 && r.1.contains("밖을 가리키는 링크")), "{r:?}");
    p.safe("폴더 심볼릭 링크");
    #[cfg(unix)]
    std::fs::remove_file(dir.join("art")).unwrap();
}

/// 쓰는 도중에 죽여도 파일은 옛것이거나 새것이다. 반쯤 쓴 것은 없다.
#[test]
fn killed_while_writing_leaves_a_whole_file() {
    let p = Place::new("kill");
    std::fs::write(p.project().join("raw/other.png"), png(250)).unwrap();
    let import = |file: &str| json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": { "name": "art_import", "arguments": { "file": file, "name": "x", "source": file, "license": "CC0", "replace": true } } });
    let at = |f: &str| p.project().join("art").join(f);
    let made = |file: &str| {
        assert!(p.tools(&[("art_import", import(file)["params"]["arguments"].clone())])[0].0);
        std::fs::read(at("x.png")).unwrap()
    };
    let whole = [made("raw/hero.png"), made("raw/other.png")];
    assert_ne!(whole[0], whole[1]);
    let mut seen = [0; 2];
    for i in 0..24 {
        let mut c = Command::new(exe()).arg("mcp").arg(p.project()).stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap();
        let mut to = c.stdin.take().unwrap();
        for k in 0..400 {
            let _ = writeln!(to, "{}", import(["raw/hero.png", "raw/other.png"][k % 2]));
        }
        std::thread::sleep(std::time::Duration::from_millis(20 + i * 7));
        c.kill().unwrap();
        c.wait().unwrap();
        let now = std::fs::read(at("x.png")).unwrap();
        seen[whole.iter().position(|w| *w == now).expect("반쯤 쓴 그림")] += 1;
        let l: Value = serde_json::from_slice(&std::fs::read(at("assets.json")).unwrap()).expect("반쯤 쓴 대장");
        assert!(l["x.png"]["license"] == "CC0", "{l}");
    }
    println!("24번 죽임: 첫 그림 {}번, 둘째 그림 {}번 남음", seen[0], seen[1]);
    p.safe("쓰다가 죽이기");
}

/// 명령줄: 밖의 파일은 사람이 터미널에서 허락해야 하고, 다른 종류의 파일은 덮어쓰지 않는다.
#[test]
fn commands_ask_before_touching_other_files() {
    let p = Place::new("cli");
    let secret = p.outside().join("secret.png");
    let secret = secret.to_str().unwrap();
    let art = |file: &str| p.run(&["art", file, "-o", "x", "--source", "사람", "--license", "CC0"]);
    for f in [secret, "../outside/secret.png", "\\\\localhost\\moru-none\\x.png"] {
        let o = art(f);
        assert!(!o.status.success() && String::from_utf8_lossy(&o.stderr).contains("프로젝트 밖"), "{f}: {}", String::from_utf8_lossy(&o.stderr));
    }
    let o = art("raw/hero.png");
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    // 결과 파일: 밖에 있는 것, 그림이 아닌 것은 그대로 둔다
    for f in [secret, "../outside/secret.txt", "src/game.moru", "art/assets.json"] {
        let was = std::fs::read(p.project().join(f)).unwrap();
        for args in [&["shot", "--input", "A*1", "-o", f][..], &["build", "-o", f]] {
            let o = p.run(args);
            let said = String::from_utf8_lossy(&o.stderr).into_owned();
            assert!(!o.status.success() && (said.contains("프로젝트 밖") || said.contains("덮어쓰지 않습니다")), "{args:?}: {said}");
        }
        assert!(std::fs::read(p.project().join(f)).unwrap() == was, "{f} 이(가) 바뀜");
    }
    p.safe("명령줄");
    for _ in 0..2 {
        let o = p.run(&["shot", "--input", "A*1", "-o", "shot.png"]);
        assert!(o.status.success() && p.project().join("shot.png").exists(), "{}", String::from_utf8_lossy(&o.stderr));
    }
}
