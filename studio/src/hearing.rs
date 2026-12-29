//! 들어 보기: 소리나 음악 하나를 게임과 같은 섞개와 같은 장치로 들려준다. 좋은 소리인지는 사람이 듣고 정한다.

use moru::play::audio::Audio;
use moru::project::Project;
use moru::sound::{self, RATE};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::Arc;
use std::time::{Duration, Instant};

const TICK: Duration = Duration::from_micros(16_667);
/// 음악은 이만큼까지 들려준다. 되풀이되는 것이라 끝이 없다
const LONG: Duration = Duration::from_secs(60);

#[derive(Default)]
pub struct Ears {
    stop: Option<Arc<AtomicBool>>,
}

impl Ears {
    pub fn hush(&mut self) {
        if let Some(s) = self.stop.take() {
            s.store(true, Relaxed);
        }
    }

    /// 들려주기 시작하고 그 길이(밀리초)를 돌려준다. `loud` 가 아니면 장치를 열지 않는다 (시험)
    pub fn play(&mut self, p: &Project, name: &str, loud: bool) -> Result<u64, String> {
        self.hush();
        let (word, n) = name.split_once(' ').ok_or("소리나 음악이 아님")?;
        let sounds: Vec<_> = p.p.sounds.iter().filter(|s| word == "sound" && s.name == n).cloned().collect();
        let musics: Vec<_> = p.p.musics.iter().filter(|m| word == "music" && m.name == n).cloned().collect();
        let long = match (sounds.first(), musics.first()) {
            (Some(s), _) => Duration::from_micros(sound::sound(&s.shape).len() as u64 * 1_000_000 / RATE as u64),
            (_, Some(_)) => LONG,
            _ => return Err(format!("`{}` 라는 소리가 없음", name.escape_debug())),
        };
        let stop = Arc::new(AtomicBool::new(false));
        self.stop = Some(stop.clone());
        if loud {
            std::thread::spawn(move || {
                let mut a = Audio::new(&sounds, &musics);
                let tune = (!musics.is_empty()).then_some(0);
                // 장치가 열리고, 다 울린 뒤에 조각들이 나갈 시간을 더 준다
                let end = Instant::now() + long + Duration::from_millis(400);
                let mut first = true;
                while Instant::now() < end && !stop.load(Relaxed) {
                    a.tick(if first && !sounds.is_empty() { &[0] } else { &[] }, tune, [100; 3]);
                    first = false;
                    std::thread::sleep(TICK);
                }
            });
        }
        Ok(long.as_millis() as u64)
    }
}

impl Drop for Ears {
    fn drop(&mut self) {
        self.hush();
    }
}
