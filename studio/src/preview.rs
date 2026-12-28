//! 화면 한 장을 엔진의 줄기에서 웹 화면으로 건네는 자리.
//!
//! 웹 화면이 "이것보다 새 장을 달라"고 묻고, 엔진이 다음 장을 낼 때 답한다. 가장 새 장 하나만 두므로
//! 웹 화면이 느리면 사이의 장이 빠질 뿐, 게임이 화면을 기다리거나 장이 쌓이는 일은 없다.
//! 왜 이 방법인지는 docs/STUDIO_ARCHITECTURE.md 의 측정에 있다.

use std::sync::{Mutex, MutexGuard};
use std::time::Instant;

/// 새 장을 기다리는 쪽에 답하는 방법. 빈 것은 "새 장 없음"이다
pub type Reply = Box<dyn FnOnce(Vec<u8>) + Send>;

/// 장 앞의 머리: 장의 번호, 틱, 너비, 높이 (저마다 u32, 작은 자리부터). 그 뒤는 점마다 빨강 초록 파랑 255
pub const HEAD: usize = 16;

#[derive(Default)]
struct Now {
    /// 지금까지 낸 장의 수. 게임을 다시 켜도 이어서 센다
    number: u32,
    bytes: Vec<u8>,
    made: Option<Instant>,
    waiting: Option<(Reply, Instant)>,
    /// 마지막 장이 누가 가지러 올 때까지 놓여 있던 시간 (마이크로초)
    lay: Option<i64>,
}

#[derive(Default)]
pub struct Preview(Mutex<Now>);

impl Preview {
    fn now(&self) -> MutexGuard<'_, Now> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// 새 장을 낸다. 기다리던 쪽이 있으면 바로 건넨다. 웹 화면이 얼마나 기다렸는지(마이크로초)를 돌려준다.
    /// 음수면 앞의 장이 먼저 나와 그만큼 놓여 있었다. 앞의 장 뒤로 아무도 묻지 않았으면 None
    pub fn show(&self, tick: u32, w: u32, h: u32, px: &[u32]) -> Option<i64> {
        let mut bytes = vec![255; HEAD + px.len() * 4];
        for (to, p) in bytes[HEAD..].as_chunks_mut::<4>().0.iter_mut().zip(px) {
            to.copy_from_slice(&(p << 8 | 255).to_be_bytes());
        }
        for (to, v) in bytes[4..HEAD].as_chunks_mut::<4>().0.iter_mut().zip([tick, w, h]) {
            to.copy_from_slice(&v.to_le_bytes());
        }
        let mut now = self.now();
        now.number += 1;
        bytes[..4].copy_from_slice(&now.number.to_le_bytes());
        let lay = now.lay.take().map(|us| -us);
        let waiting = now.waiting.take();
        let copy = waiting.as_ref().map(|_| bytes.clone());
        (now.bytes, now.made) = (bytes, Some(Instant::now()));
        drop(now);
        let ((reply, since), copy) = match (waiting, copy) {
            (Some(w), Some(copy)) => (w, copy),
            _ => return lay,
        };
        let waited = since.elapsed().as_micros() as i64;
        reply(copy);
        Some(waited)
    }

    /// `after` 번보다 새 장이 있으면 바로, 없으면 나오는 대로 답한다. 기다리는 쪽은 하나뿐이라 먼저 있던 쪽은 빈 답을 받는다
    pub fn ask(&self, after: u32, reply: Reply) {
        let mut now = self.now();
        if now.number > after {
            now.lay = now.made.map(|t| t.elapsed().as_micros() as i64);
            let bytes = now.bytes.clone();
            drop(now);
            return reply(bytes);
        }
        let old = now.waiting.replace((reply, Instant::now()));
        drop(now);
        if let Some((old, _)) = old {
            old(vec![]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::channel;

    /// 받은 장의 번호, 틱, 너비, 높이
    fn head(b: &[u8]) -> [u32; 4] {
        std::array::from_fn(|i| u32::from_le_bytes(b[i * 4..i * 4 + 4].try_into().unwrap()))
    }

    #[test]
    fn frames_go_to_whoever_waits_and_never_pile_up() {
        let p = Preview::default();
        let (to, got) = channel();
        let ask = |after| {
            let to = to.clone();
            p.ask(after, Box::new(move |b| to.send(b).unwrap()));
        };
        // 아직 아무 장도 없으면 기다린다
        ask(0);
        assert!(got.try_recv().is_err());
        assert!(p.show(7, 2, 1, &[0x112233, 0xffeedd]).unwrap() >= 0);
        let b = got.try_recv().unwrap();
        assert_eq!((head(&b), &b[HEAD..]), ([1, 7, 2, 1], &[0x11, 0x22, 0x33, 255, 0xff, 0xee, 0xdd, 255][..]));
        // 묻지 않는 동안의 장은 쌓이지 않고 마지막 것만 남는다
        (8..20).for_each(|t| assert_eq!(p.show(t, 2, 1, &[t, 0]), None));
        ask(1);
        assert_eq!(head(&got.try_recv().unwrap()), [13, 19, 2, 1]);
        // 같은 장을 두 번 주지 않는다. 새로 연 화면(0)에는 마지막 장을 바로 준다
        ask(13);
        assert!(got.try_recv().is_err());
        ask(0);
        assert_eq!(head(&got.try_recv().unwrap())[0], 13);
        // 새로 묻는 쪽이 자리를 잇고, 먼저 있던 쪽은 빈 답으로 풀려난다
        ask(13);
        assert!(got.try_recv().unwrap().is_empty());
        assert!(p.show(20, 1, 1, &[0]).is_some());
        assert_eq!(head(&got.try_recv().unwrap()), [14, 20, 1, 1]);
        assert!(got.try_recv().is_err());
        // 장이 먼저 나와 있었으면 놓여 있던 시간이 음수로 나온다
        p.show(21, 1, 1, &[0]);
        std::thread::sleep(std::time::Duration::from_millis(3));
        ask(14);
        assert!(p.show(22, 1, 1, &[0]).unwrap() <= -3000);
    }
}
