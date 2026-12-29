//! 사람에게 승인을 묻는 Windows 의 창. 웹 화면(WebView2)이 그리지도, 읽지도, 누르지도 못한다.
//!
//! 보통의 알림 창(MessageBox)은 긴 글을 화면 밖으로 밀어내므로, 넘겨 볼 수 있는 글 칸이 있는 대화 상자를 직접 만든다.
//! 처음에는 [그만두기]가 골라져 있고 Enter 와 Esc 도 그만두는 것이다. 표시를 켜야 [승인]이 눌린다.
//!
//! 막지 못하는 것: 같은 사용자로 도는 다른 프로그램은 어떤 창이든 대신 누를 수 있다. 그런 프로그램은 spec.lock 도 바로
//! 쓸 수 있으므로 이 창이 막을 수 있는 상대가 아니다 (docs/SECURITY_MODEL.md).

use crate::consent::Letter;

#[cfg(not(windows))]
pub fn ask(_: isize, _: &Letter) -> Result<bool, String> {
    Err("이 운영체제에서는 승인을 묻는 창이 아직 없습니다. 터미널에서 moru accept 로 승인하세요".into())
}

#[cfg(windows)]
pub use win::ask;

#[cfg(windows)]
mod win {
    use super::Letter;
    use moru::view::Image;
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::{HWND, LPARAM, RECT, WPARAM};
    use windows::Win32::Graphics::Gdi::{CreateBitmap, DeleteObject, HGDIOBJ};
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::Controls::IsDlgButtonChecked;
    use windows::Win32::UI::Input::KeyboardAndMouse::{EnableWindow, SetFocus};
    use windows::Win32::UI::WindowsAndMessaging::*;

    // windows 크레이트에 이름이 없는 값들 (winuser.h)
    const DS_SHELLFONT: i32 = 0x48;
    const SS_NOPREFIX: u32 = 0x80;
    const SS_BITMAP: u32 = 0xe;

    const HEAD: u16 = 100;
    const BODY: u16 = 101;
    const AGREE: u16 = 102;
    const YES: u16 = 103;
    const NAMES: u16 = 104;
    const PICTURES: u16 = 105;
    /// 이 값으로 끝났을 때만 승인이다. 창이 그냥 없어지면 다른 값이 온다
    const APPROVED: isize = 0x0A11;

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain([0]).collect()
    }

    /// 대화 상자의 틀 (DLGTEMPLATE 과 DLGITEMTEMPLATE 을 이어 놓은 것)
    struct Form(Vec<u16>);
    impl Form {
        fn long(&mut self, v: u32) {
            self.0.extend([v as u16, (v >> 16) as u16]);
        }
        fn item(&mut self, class: u16, text: &str, style: u32, at: [i16; 4], id: u16) {
            if self.0.len() % 2 == 1 {
                self.0.push(0);
            }
            self.long(style | (WS_CHILD | WS_VISIBLE).0);
            self.long(0);
            self.0.extend(at.map(|v| v as u16));
            self.0.extend([id, 0xffff, class]);
            self.0.extend(wide(text));
            self.0.push(0);
        }
    }

    fn form(letter: &Letter) -> Vec<u32> {
        // 창의 갈래마다 정해진 번호
        const BUTTON: u16 = 0x80;
        const EDIT: u16 = 0x81;
        const STATIC: u16 = 0x82;
        let mut f = Form(vec![]);
        f.long((WS_POPUP | WS_CAPTION | WS_SYSMENU).0 | (DS_MODALFRAME | DS_CENTER | DS_SHELLFONT) as u32);
        f.long(0);
        f.0.extend([if letter.pictures.is_empty() { 5 } else { 7 }, 0, 0, 400, 272, 0, 0]);
        f.0.extend(wide("Moru Studio · 사람의 승인"));
        f.0.push(9);
        f.0.extend(wide("맑은 고딕"));
        f.item(STATIC, "", SS_NOPREFIX, [10, 8, 380, 12], HEAD);
        let scroll = (WS_VSCROLL | WS_BORDER | WS_TABSTOP).0 | (ES_MULTILINE | ES_READONLY | ES_AUTOVSCROLL) as u32;
        // 그림이 있으면 글 칸을 줄이고 그 아래에 놓는다
        let shown = !letter.pictures.is_empty();
        f.item(EDIT, "", scroll, [10, 24, 380, if shown { 92 } else { 198 }], BODY);
        f.item(BUTTON, &letter.agree.replace('&', "&&"), WS_TABSTOP.0 | BS_AUTOCHECKBOX as u32, [10, 229, 380, 12], AGREE);
        f.item(BUTTON, letter.yes, (WS_TABSTOP | WS_DISABLED).0 | BS_PUSHBUTTON as u32, [262, 249, 60, 16], YES);
        f.item(BUTTON, "그만두기", WS_TABSTOP.0 | BS_DEFPUSHBUTTON as u32, [330, 249, 60, 16], IDCANCEL.0 as u16);
        if shown {
            f.item(STATIC, "", SS_NOPREFIX, [10, 119, 380, 10], NAMES);
            f.item(STATIC, "", SS_BITMAP, [10, 130, 380, 92], PICTURES);
        }
        f.0.resize(f.0.len().next_multiple_of(2), 0);
        // 틀은 네 바이트에 맞춰 놓여야 한다
        f.0.chunks(2).map(|v| v[0] as u32 | (v[1] as u32) << 16).collect()
    }

    /// 그림들을 같은 배율과 같은 바탕으로 나란히 놓은 한 장. 비치는 곳에는 바둑판이 보인다
    pub(super) fn sheet(all: &[(String, Image)], w: usize, h: usize) -> Vec<u32> {
        const GAP: usize = 8;
        let back = |x: usize, y: usize| if (x / 8 + y / 8).is_multiple_of(2) { 0x3a3d45u32 } else { 0x4a4e58 };
        let mut out: Vec<u32> = (0..w * h).map(|i| back(i % w, i / w)).collect();
        let room = (w.saturating_sub(GAP * (all.len() - 1))) / all.len();
        let most = |f: fn(&Image) -> i64| all.iter().map(|a| f(&a.1)).max().unwrap().max(1) as usize;
        let (iw, ih) = (most(|i| i.w), most(|i| i.h));
        // 큰 그림은 점을 건너뛰어 줄인다
        let (up, down) = ((room / iw).min(h / ih).max(1), iw.div_ceil(room.max(1)).max(ih.div_ceil(h.max(1))));
        let up = if down > 1 { 1 } else { up };
        for (k, (_, i)) in all.iter().enumerate() {
            let (sw, sh) = (i.w as usize / down * up, i.h as usize / down * up);
            let (x0, y0) = (k * (room + GAP) + room.saturating_sub(sw) / 2, h.saturating_sub(sh) / 2);
            for (y, x) in (0..sh.min(h)).flat_map(|y| (0..sw.min(room)).map(move |x| (y, x))) {
                let p = i.px[y / up * down * i.w as usize + x / up * down];
                let at = (y0 + y) * w + x0 + x;
                let (a, under) = (255 - (p >> 24), out[at]);
                let mix = |s: u32| (((p >> s & 255) * a + (under >> s & 255) * (255 - a)) / 255) << s;
                out[at] = mix(16) | mix(8) | mix(0);
            }
            // 그림 사이의 금
            if k > 0 {
                let x = k * (room + GAP) - GAP;
                (0..h).for_each(|y| out[y * w + x..y * w + x + GAP].fill(0xf0f0f0));
            }
        }
        out
    }

    fn hang(win: HWND, letter: &Letter) {
        unsafe {
            let Ok(at) = GetDlgItem(Some(win), PICTURES as i32) else { return };
            let mut r = RECT::default();
            if GetClientRect(at, &mut r).is_err() || r.right < 1 || r.bottom < 1 {
                return;
            }
            let px = sheet(&letter.pictures, r.right as usize, r.bottom as usize);
            let b = CreateBitmap(r.right, r.bottom, 1, 32, Some(px.as_ptr().cast()));
            SendMessageW(at, STM_SETIMAGE, Some(WPARAM(IMAGE_BITMAP.0 as usize)), Some(LPARAM(b.0 as isize)));
        }
    }

    unsafe extern "system" fn answer(win: HWND, what: u32, w: WPARAM, l: LPARAM) -> isize {
        let agreed = || unsafe { IsDlgButtonChecked(win, AGREE as i32) == 1 };
        match what {
            WM_INITDIALOG => unsafe {
                let letter = &*(l.0 as *const Letter);
                let put = |id: u16, s: &str| drop(SetDlgItemTextW(win, id as i32, PCWSTR(wide(&s.replace('\n', "\r\n")).as_ptr())));
                put(HEAD, &letter.head);
                put(BODY, &letter.body);
                if !letter.pictures.is_empty() {
                    put(NAMES, &letter.pictures.iter().map(|p| format!("{} {}x{}", p.0, p.1.w, p.1.h)).collect::<Vec<_>>().join("     |     "));
                    hang(win, letter);
                }
                if let Ok(body) = GetDlgItem(Some(win), BODY as i32) {
                    let _ = SetFocus(Some(body));
                    // 초점이 오면 글 전체가 골라지는 것을 푼다
                    const EM_SETSEL: u32 = 0xB1;
                    SendMessageW(body, EM_SETSEL, Some(WPARAM(0)), Some(LPARAM(0)));
                }
                0
            },
            WM_COMMAND => {
                let id = w.0 as u16;
                unsafe {
                    if id == AGREE {
                        if let Ok(yes) = GetDlgItem(Some(win), YES as i32) {
                            let _ = EnableWindow(yes, agreed());
                        }
                    } else if id == YES && agreed() {
                        let _ = EndDialog(win, APPROVED);
                    } else if id == IDCANCEL.0 as u16 {
                        let _ = EndDialog(win, 0);
                    }
                }
                1
            }
            // 걸어 둔 그림을 치운다
            WM_DESTROY => unsafe {
                if let Ok(at) = GetDlgItem(Some(win), PICTURES as i32) {
                    let old = SendMessageW(at, STM_GETIMAGE, Some(WPARAM(IMAGE_BITMAP.0 as usize)), None);
                    if old.0 != 0 {
                        let _ = DeleteObject(HGDIOBJ(old.0 as _));
                    }
                }
                0
            },
            _ => 0,
        }
    }

    /// 창을 띄우고 답을 기다린다. `over` 는 그 위에 띄울 창이고, 답할 때까지 그 창은 눌리지 않는다
    pub fn ask(over: isize, letter: &Letter) -> Result<bool, String> {
        let form = form(letter);
        let done = unsafe {
            let me = GetModuleHandleW(None).map_err(|e| e.to_string())?;
            DialogBoxIndirectParamW(Some(me.into()), form.as_ptr().cast(), Some(HWND(over as _)), Some(answer), LPARAM(letter as *const Letter as isize))
        };
        match done {
            APPROVED => Ok(true),
            -1 => Err(format!("승인을 묻는 창을 띄우지 못함: {}", windows::core::Error::from_thread())),
            _ => Ok(false),
        }
    }
}

#[cfg(all(test, windows))]
mod tests {
    use moru::view::Image;

    #[test]
    fn pictures_are_laid_side_by_side_at_one_scale() {
        let one = |c: u32, n: i64| ("그림".to_string(), Image { w: n, h: n, px: vec![c; (n * n) as usize] });
        let (w, h) = (208, 100);
        let v = super::win::sheet(&[one(0xff0000, 8), one(0x00ff00, 4)], w, h);
        let count = |c: u32| v.iter().filter(|p| **p == c).count();
        // 칸은 100x100 이고, 8점짜리가 12배, 4점짜리도 같은 12배다
        assert_eq!((count(0xff0000), count(0x00ff00)), (96 * 96, 48 * 48));
        assert!(v[..100 * w].chunks(w).all(|r| r[100..108].iter().all(|p| *p == 0xf0f0f0)));
        // 비치는 점은 바탕과 섞이고, 빈 점은 바탕이 보인다
        let v = super::win::sheet(&[one(0x80ff0000, 8), one(u32::MAX, 8)], w, h);
        assert!(v.iter().all(|p| *p != 0xff0000 && *p != 0xffffff) && v[50 * w + 50] >> 16 & 255 > 0x80);
        // 자리보다 큰 그림도 넘치지 않는다
        for n in [1, 101, 1024] {
            assert_eq!(super::win::sheet(&[one(1, n), one(2, 1)], w, h).len(), w * h);
        }
        assert_eq!(super::win::sheet(&[one(1, 1024)], 3, 2).len(), 6);
    }
}
