//! 다른 프로그램 하나를 켜고, 그 말을 줄마다 옮기고, 멈출 때는 그것이 켠 것까지 모두 멈춘다.

use super::runtime::{Event, Run};
use std::io::{BufRead, BufReader, Read, Write};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::channel;
use std::sync::{Arc, Mutex};

/// 한 줄의 크기. 그림을 읽은 결과가 통째로 한 줄에 실리므로 넉넉히 둔다. 끝나지 않는 줄로 메모리를 채우지는 못한다
pub const LINE: u64 = 32 << 20;

/// 줄 하나를 사건으로 옮긴 것. `stop` 이면 더 듣지 않고 바로 멈춘다
#[derive(Default)]
pub struct Told {
    pub events: Vec<Event>,
    pub stop: bool,
}

/// 켠 프로그램과 그것이 켠 것들
struct Family {
    child: Child,
    #[cfg(windows)]
    job: win::Job,
}

impl Family {
    fn start(mut c: Command) -> Result<Family, String> {
        #[cfg(windows)]
        std::os::windows::process::CommandExt::creation_flags(&mut c, 0x0800_0000); // CREATE_NO_WINDOW: 검은 창을 띄우지 않고, 터미널의 Ctrl+C 도 우리만 받는다
        #[cfg(unix)]
        std::os::unix::process::CommandExt::process_group(&mut c, 0);
        let child = c.spawn().map_err(|e| format!("{}: {e}", c.get_program().to_string_lossy()))?;
        #[cfg(windows)]
        {
            let job = win::Job::new().and_then(|j| j.hold(&child).map(|_| j));
            match job {
                Ok(job) => Ok(Family { child, job }),
                Err(e) => {
                    let mut child = child;
                    let _ = child.kill();
                    Err(format!("프로세스를 묶지 못해 켜지 않음: {e}"))
                }
            }
        }
        #[cfg(unix)]
        Ok(Family { child })
    }

    /// 모두 끝난 뒤에 돌아온다
    fn kill(&mut self) {
        #[cfg(windows)]
        self.job.kill();
        #[cfg(unix)]
        {
            extern "C" {
                fn kill(pid: i32, sig: i32) -> i32;
            }
            // 이미 거두어들인 번호는 다른 프로그램의 것일 수 있다
            if matches!(self.child.try_wait(), Ok(None)) {
                unsafe { kill(-(self.child.id() as i32), 9) };
            }
        }
        let _ = self.child.wait();
    }
}

/// 켜고, `ask` 를 표준 입력으로 주고, 표준 출력의 줄마다 `tell` 로 옮긴다.
/// 결과를 말하지 않고 꺼지면 종료 코드와 표준 오류의 끝부분을 오류로 알린다
pub fn start(mut c: Command, ask: String, mut tell: impl FnMut(&str) -> Told + Send + 'static) -> Result<Run, String> {
    let mut family = Family::start({
        c.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
        c
    })?;
    let (mut input, output, mut errors) = (family.child.stdin.take().unwrap(), family.child.stdout.take().unwrap(), family.child.stderr.take().unwrap());
    let family = Arc::new(Mutex::new(family));
    // 받는 쪽이 읽지 않으면 쓰는 쪽이 멈추므로 셋을 따로 돌린다
    std::thread::spawn(move || drop(input.write_all(ask.as_bytes())));
    let said = std::thread::spawn(move || {
        let (mut tail, mut b) = (vec![], [0; 4096]);
        while let Ok(n) = errors.read(&mut b) {
            if n == 0 {
                break;
            }
            tail.extend_from_slice(&b[..n]);
            let old = tail.len().saturating_sub(4000);
            tail.drain(..old);
        }
        String::from_utf8_lossy(&tail).trim().to_string()
    });
    let (to, events) = channel();
    let own = family.clone();
    std::thread::spawn(move || {
        let mut lines = BufReader::new(output);
        let (mut line, mut over) = (vec![], false);
        while lines.by_ref().take(LINE).read_until(b'\n', &mut line).is_ok_and(|n| n > 0) {
            if line.len() as u64 == LINE {
                let _ = to.send(Event::Error { text: format!("한 줄이 {}MB 를 넘어 멈춤", LINE >> 20) });
                own.lock().unwrap().kill();
                return;
            }
            let t = tell(String::from_utf8_lossy(&line).trim());
            line.clear();
            for e in t.events {
                over |= matches!(e, Event::Completed { .. } | Event::Error { .. });
                let _ = to.send(e);
            }
            if t.stop {
                own.lock().unwrap().kill();
                return;
            }
        }
        // 출력이 닫혔다. 스스로 꺼지기를 기다리지만 자물쇠를 쥐고 기다리지는 않는다: 멈추라는 말을 들어야 한다
        let code = loop {
            if let Ok(Some(s)) = own.lock().unwrap().child.try_wait() {
                break s;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        };
        if !over {
            let said = said.join().unwrap_or_default();
            let _ = to.send(Event::Error { text: format!("결과를 말하지 않고 꺼짐 ({code}){}", if said.is_empty() { String::new() } else { format!(": {said}") }) });
        }
        // 스스로 꺼졌어도 남기고 간 것이 있으면 함께 끝낸다
        own.lock().unwrap().kill();
    });
    Ok(Run { events, stop: Box::new(move || family.lock().unwrap_or_else(|e| e.into_inner()).kill()) })
}

#[cfg(windows)]
mod win {
    use std::ffi::c_void;
    use std::io::{Error, Result};
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
    use std::process::Child;

    /// 묶음. 손잡이가 닫히면 안에 든 프로세스가 모두 끝난다. moru 가 갑자기 꺼져도 운영체제가 닫는다
    pub struct Job(OwnedHandle);

    /// JOBOBJECT_EXTENDED_LIMIT_INFORMATION
    #[repr(C)]
    #[derive(Default)]
    struct Limits {
        times: [i64; 2],
        flags: u32,
        sets: [usize; 2],
        active: u32,
        affinity: usize,
        classes: [u32; 2],
        io: [u64; 6],
        memory: [usize; 4],
    }
    /// JOBOBJECT_BASIC_ACCOUNTING_INFORMATION
    #[repr(C)]
    #[derive(Default)]
    struct Count {
        times: [i64; 4],
        faults: u32,
        total: u32,
        active: u32,
        ended: u32,
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn CreateJobObjectW(security: *const c_void, name: *const u16) -> *mut c_void;
        fn SetInformationJobObject(job: *mut c_void, class: i32, info: *const c_void, len: u32) -> i32;
        fn QueryInformationJobObject(job: *mut c_void, class: i32, info: *mut c_void, len: u32, got: *mut u32) -> i32;
        fn AssignProcessToJobObject(job: *mut c_void, process: *mut c_void) -> i32;
        fn TerminateJobObject(job: *mut c_void, code: u32) -> i32;
    }

    fn ok(r: i32) -> Result<()> {
        if r == 0 {
            Err(Error::last_os_error())
        } else {
            Ok(())
        }
    }

    impl Job {
        pub fn new() -> Result<Job> {
            let h = unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) };
            if h.is_null() {
                return Err(Error::last_os_error());
            }
            let job = Job(unsafe { OwnedHandle::from_raw_handle(h) });
            // JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE. 빠져나가는 것(BREAKAWAY)은 허락하지 않는다
            let l = Limits { flags: 0x2000, ..Limits::default() };
            ok(unsafe { SetInformationJobObject(h, 9, (&raw const l).cast(), size_of::<Limits>() as u32) })?;
            Ok(job)
        }
        pub fn hold(&self, c: &Child) -> Result<()> {
            ok(unsafe { AssignProcessToJobObject(self.0.as_raw_handle(), c.as_raw_handle()) })
        }
        pub fn kill(&self) {
            unsafe { TerminateJobObject(self.0.as_raw_handle(), 1) };
            // 끝내라는 말은 바로 돌아온다. 파일을 견주려면 정말 끝나야 한다
            for _ in 0..500 {
                let mut n = Count::default();
                let got = unsafe { QueryInformationJobObject(self.0.as_raw_handle(), 1, (&raw mut n).cast(), size_of::<Count>() as u32, std::ptr::null_mut()) };
                if got == 0 || n.active == 0 {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
        }
    }
}
