//! git 에 남은 옛 내용을 읽는 시험. 진짜 git 으로 저장소를 만들고, git 의 답과 견준다.
//! 읽을 때 git 을 실행하지 않는 것은 함정을 놓은 .git/config 로 본다.

use moru::fence::Fence;
use moru::ledger::{self, Ledger, Yes};
use moru::past::{self, Past};
use moru::project::{self, Project};
use moru::registry::{Input, Shelf};
use moru::sha::sha256;
use moru::view::view;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::process::Command;

const GAME: &str = "game \"옛날\" { screen 32 32 }
const SPEED = 1
state { x: int[0 to 31] = 0  look: hero = hero.walk }
map cave { \"#..#\" }
sprite hero0 = \"hero.png\"
sprite hero1 { \"R.\" \".R\" }
anim hero { walk = [hero0, hero1] every 6  back = flip walk }
system go writes x { x = min(x + SPEED, 31) }
tick { go }
draw { background(#000000) image(look, x, 0) }";

struct Temp(PathBuf);
impl Temp {
    fn new(tag: &str) -> Temp {
        let t = Temp(std::env::temp_dir().join(format!("moru-past-{tag}-{}", std::process::id())));
        let _ = std::fs::remove_dir_all(&t.0);
        t.put("src/game.moru", GAME);
        t.put("spec/spec.moru", "");
        t.paint(1);
        t.git(&["init", "-q"]);
        t
    }
    fn put(&self, path: &str, text: &str) {
        std::fs::create_dir_all(self.0.join(path).parent().unwrap()).unwrap();
        std::fs::write(self.0.join(path), text).unwrap();
    }
    fn paint(&self, red: u8) {
        std::fs::create_dir_all(self.0.join("art")).unwrap();
        std::fs::write(self.0.join("art/hero.png"), moru::picture::write(&moru::snap::Img { w: 2, h: 2, px: vec![[red, 0, 0, 255]; 4] })).unwrap();
    }
    fn git(&self, args: &[&str]) -> String {
        let o = Command::new("git").arg("-C").arg(&self.0).args(["-c", "user.name=t", "-c", "user.email=t@t", "-c", "commit.gpgsign=false", "-c", "core.autocrlf=false"]).args(args).output().unwrap();
        assert!(o.status.success(), "{args:?}: {}", String::from_utf8_lossy(&o.stderr));
        String::from_utf8(o.stdout).unwrap().trim().into()
    }
    fn commit(&self, said: &str) -> String {
        self.git(&["add", "-A"]);
        self.git(&["commit", "-q", "--allow-empty", "-m", said]);
        self.git(&["rev-parse", "HEAD"])
    }
    fn open(&self) -> Project {
        project::open(&self.0).unwrap().unwrap_or_else(|e| panic!("{}", project::diags(&e)))
    }
    fn hash(&self, n: &str) -> String {
        Shelf::new(Input::of(&self.open()).unwrap(), Ledger::new()).unwrap().things[n].hash.clone()
    }
    fn past(&self, l: &Ledger, n: &str) -> Vec<Past> {
        past::versions(&Fence::new(&self.0).unwrap(), l, n, &self.hash(n)).unwrap()
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// 낱개로 있든 묶여 있든 같은 답이고, 옛 해시는 그때의 해시와 같다
#[test]
fn old_versions_come_back_from_git() {
    let t = Temp::new("versions");
    let f = Fence::new(&t.0).unwrap();
    assert_eq!(past::versions(&f, &Ledger::new(), "map cave", "").unwrap(), [], "커밋이 하나도 없음");
    let mut want: Vec<(String, String, String)> = vec![];
    // 큰 파일을 조금씩 고쳐 묶음 안에서 차이(delta)로 남게 한다
    let filler: String = (0..3000).map(|i| format!("// 줄 {i}: {}\n", i * 7919 % 10007)).collect();
    for k in 1..=12u8 {
        t.paint(k / 4);
        t.put("src/game.moru", &format!("{}\n{filler}// 판 {k}", GAME.replace("SPEED = 1", &format!("SPEED = {}", k / 3))));
        let c = t.commit(&format!("판 {k}"));
        want.push((c, t.hash("system go"), sha256(&std::fs::read(t.0.join("art/hero.png")).unwrap())));
    }
    let check = |how: &str| {
        for (n, pick) in [("system go", 1), ("art/hero.png", 2)] {
            let of = |w: &(String, String, String)| if pick == 1 { w.1.clone() } else { w.2.clone() };
            // 내용이 처음 들어온 커밋마다 하나. 지금 것은 뺀다
            let mut all: Vec<(String, String)> = vec![];
            want.iter().for_each(|w| {
                if all.last().is_none_or(|a| a.1 != of(w)) {
                    all.push((w.0.clone(), of(w)));
                }
            });
            all.pop();
            all.reverse();
            let got: Vec<_> = t.past(&Ledger::new(), n).into_iter().map(|p| (p.commit, p.hash)).collect();
            assert_eq!(got, all, "{how}: {n}");
        }
    };
    check("낱개");
    t.git(&["gc", "-q", "--aggressive", "--prune=now"]);
    assert!(!t.0.join(".git/refs/heads").read_dir().unwrap().any(|_| true), "packed-refs 를 보는 시험이 되지 않음");
    let idx = t.0.join(".git/objects/pack").read_dir().unwrap().map(|e| e.unwrap().path()).find(|p| p.extension().is_some_and(|e| e == "idx")).unwrap();
    let chains = t.git(&["verify-pack", "-v", idx.to_str().unwrap()]);
    assert!(chains.contains("chain length = 2"), "차이가 겹겹인 시험이 되지 않음: {chains}");
    check("묶음");
    // 바탕을 이름으로 가리키는 묶음 (REF_DELTA)
    t.git(&["-c", "repack.useDeltaBaseOffset=false", "repack", "-a", "-d", "-f", "-q"]);
    check("이름으로 가리키는 묶음");
    // 옛 판을 통째로
    let old = past::project(&f, &t.open(), &want[0].0).unwrap();
    assert_eq!((old.src.texts[0].contains("SPEED = 0"), view(&old, "art/hero.png").unwrap().images[0].px[0]), (true, 0));
    assert!(past::project(&f, &t.open(), "HEAD").is_err() && past::project(&f, &t.open(), "").is_err());
}

#[test]
fn approved_versions_are_marked_and_unreadable_ones_are_skipped() {
    let t = Temp::new("approved");
    t.commit("처음");
    let first = t.hash("map cave");
    t.put("src/game.moru", &GAME.replace("#..#", "#.##"));
    t.commit("둘째");
    t.put("src/game.moru", "game {");
    t.commit("망가진 판");
    t.put("src/game.moru", &GAME.replace("#..#", "####"));
    let mut l = Ledger::new();
    l.entry("map cave".into()).or_default().approved.push(Yes { hash: first.clone(), version: Some(1), at: ledger::now(), via: "terminal".into(), after: 0, files: BTreeMap::new() });
    let v = t.past(&l, "map cave");
    let said: Vec<_> = v.iter().map(|p| (p.said.as_str(), p.approved, p.version)).collect();
    assert_eq!(said, [("둘째", false, None), ("처음", true, Some(1))]);
    assert!(v[0].at.starts_with("20"));
}

/// 저장소의 설정이 무엇이든 실행되지 않는다. 밖을 가리키는 것은 따라가지 않는다
#[test]
fn reading_never_runs_or_follows_what_the_repository_says() {
    let t = Temp::new("trap");
    t.commit("처음");
    t.put("src/game.moru", &GAME.replace("#..#", "#.##"));
    let trap = t.0.join("trapped");
    let run = format!("echo x > \"{}\"", trap.display().to_string().replace('\\', "/"));
    let config = format!("\n[core]\n\tfsmonitor = {run}\n\tpager = {run}\n\tsshCommand = {run}\n[gpg]\n\tprogram = {run}\n[log]\n\tshowSignature = true\n[diff]\n\texternal = {run}\n");
    let old = std::fs::read_to_string(t.0.join(".git/config")).unwrap();
    std::fs::write(t.0.join(".git/config"), old + &config.replace('"', "\\\"")).unwrap();
    assert_eq!(t.past(&Ledger::new(), "map cave").len(), 1);
    assert!(!trap.exists());

    // HEAD 가 밖을 가리키거나 객체가 망가져도 오류일 뿐이다
    let f = Fence::new(&t.0).unwrap();
    let versions = || past::versions(&f, &Ledger::new(), "map cave", "");
    for bad in ["ref: ../../../outside", "ref: C:/Windows/win.ini", "ref: refs/heads/../../config", "0000000000000000000000000000000000000000", ""] {
        std::fs::write(t.0.join(".git/HEAD"), bad).unwrap();
        assert!(versions().map_or(true, |v| v.is_empty()), "{bad}");
    }
    std::fs::remove_dir_all(t.0.join(".git")).unwrap();
    assert!(versions().unwrap_err().contains("git 저장소가 없어"));
    // 다른 곳의 저장소를 가리키는 .git 파일은 따라가지 않는다
    let u = Temp::new("trap-other");
    u.commit("남의 저장소");
    t.put(".git", &format!("gitdir: {}", u.0.join(".git").display()));
    assert!(versions().is_err());
}

#[test]
fn animations_are_seen_frame_by_frame() {
    let t = Temp::new("view");
    let p = t.open();
    let v = view(&p, "anim hero").unwrap();
    assert_eq!((v.images.len(), v.images[0].w, v.clips.len()), (2, 2, 2));
    assert_eq!((v.clips[0].name.as_str(), &v.clips[0].frames, v.clips[0].once), ("walk", &vec![(0, false, 6), (1, false, 6)], false));
    assert_eq!((v.clips[1].name.as_str(), v.clips[1].frames[1]), ("back", (1, true, 6)));
    assert!(view(&p, "map cave").is_none() && view(&p, "sprite 없음").is_none() && view(&p, "art/없음.png").is_none());
    let one = view(&p, "sprite hero1").unwrap();
    let b = one.packet(serde_json::json!({ "x": 1 }));
    let n = u32::from_le_bytes(b[..4].try_into().unwrap()) as usize;
    let head: serde_json::Value = serde_json::from_slice(&b[4..4 + n]).unwrap();
    assert_eq!((&head["images"], &head["x"], b.len()), (&serde_json::json!([[2, 2]]), &serde_json::json!(1), 4 + n + 16));
    assert_eq!((b[4 + n + 3], b[4 + n + 7]), (255, 0), "불투명한 점과 빈 점");
}
