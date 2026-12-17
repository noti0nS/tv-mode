//! The short note shown over everything when the sound changes. Plain Windows drawing: a Rune
//! overlay needs the GPU, and on AMD cards that leaves a driver thread spinning.
use std::sync::atomic::{AtomicIsize, Ordering::SeqCst};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{HSTRING, PCWSTR, w};

static CURRENT: AtomicIsize = AtomicIsize::new(0);
const fn bgr(rgb: u32) -> COLORREF {
    COLORREF((rgb & 0xff) << 16 | (rgb & 0xff00) | rgb >> 16)
}

/// Shows `text` near the top of the main screen for a moment, replacing any earlier note.
pub fn show(text: String) {
    std::thread::spawn(move || unsafe { run(&text) });
}

unsafe fn run(text: &str) {
    unsafe {
        let old = CURRENT.swap(0, SeqCst);
        if old != 0 {
            let _ = PostMessageW(Some(HWND(old as *mut _)), WM_CLOSE, WPARAM(0), LPARAM(0));
        }
        let class = w!("TVModeNote");
        RegisterClassW(&WNDCLASSW {
            lpfnWndProc: Some(proc),
            lpszClassName: class,
            hbrBackground: CreateSolidBrush(bgr(0x151517)),
            ..Default::default()
        });
        let (sw, sh) = (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN));
        let k = sh as f32 / 1080.0;
        let px = |v: f32| (v * k) as i32;
        let (width, height) = (px(340.0), px(64.0));
        let style = WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_LAYERED | WS_EX_TRANSPARENT;
        let title = HSTRING::from(text);
        let Ok(h) = CreateWindowExW(style, class, PCWSTR(title.as_ptr()), WS_POPUP, (sw - width) / 2, px(48.0), width, height, None, None, None, None)
        else {
            return;
        };
        let _ = SetLayeredWindowAttributes(h, COLORREF(0), 245, LWA_ALPHA);
        SetWindowRgn(h, Some(CreateRoundRectRgn(0, 0, width + 1, height + 1, height, height)), false);
        CURRENT.store(h.0 as isize, SeqCst);
        let _ = ShowWindow(h, SW_SHOWNOACTIVATE);
        SetTimer(Some(h), 1, 1700, None);
        let mut m = MSG::default();
        while GetMessageW(&mut m, None, 0, 0).as_bool() {
            DispatchMessageW(&m);
        }
        let _ = CURRENT.compare_exchange(h.0 as isize, 0, SeqCst, SeqCst);
    }
}

unsafe extern "system" fn proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            WM_PAINT => {
                let mut ps = PAINTSTRUCT::default();
                let dc = BeginPaint(h, &mut ps);
                let mut r = RECT::default();
                let _ = GetClientRect(h, &mut r);
                let mut text = [0u16; 128];
                let n = GetWindowTextW(h, &mut text) as usize;
                let font = CreateFontW(-(r.bottom * 22 / 64), 0, 0, 0, 500, 0, 0, 0, DEFAULT_CHARSET, OUT_DEFAULT_PRECIS, CLIP_DEFAULT_PRECIS, CLEARTYPE_QUALITY, 0, w!("Segoe UI Semibold"));
                let was = SelectObject(dc, font.into());
                SetBkMode(dc, TRANSPARENT);
                SetTextColor(dc, bgr(0xededef));
                DrawTextW(dc, &mut text[..n], &mut r, DT_CENTER | DT_VCENTER | DT_SINGLELINE);
                SelectObject(dc, was);
                let _ = DeleteObject(font.into());
                let _ = EndPaint(h, &ps);
                LRESULT(0)
            }
            WM_TIMER => {
                let _ = DestroyWindow(h);
                LRESULT(0)
            }
            WM_DESTROY => {
                PostQuitMessage(0);
                LRESULT(0)
            }
            _ => DefWindowProcW(h, msg, wp, lp),
        }
    }
}