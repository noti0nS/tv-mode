//! What is drawn over everything on the TV: a see-through window that the processor draws. A Rune
//! overlay needs the GPU, and on AMD cards that leaves a driver thread spinning.
//!
//! Everything is measured as on a 1280 × 720 screen, and grows with the real one.
use std::sync::Mutex;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{HSTRING, Interface, Result, w};

/// The room with the lights out, as in `room.rs`.
pub const FLOOR: u32 = 0x0f1935;
pub const WALL: u32 = 0x17254a;
pub const SKIRTING: u32 = 0x22335f;
pub const CASING: u32 = 0x0a1126;
pub const EDGE: u32 = 0x40568c;
pub const INK: u32 = 0xeaf0fa;
pub const INK_2: u32 = 0xc7d3ea;
pub const WARN: u32 = 0xff9aa8;
pub const LIT: u32 = 0xffd34a;
pub const ON_LIT: u32 = 0x241b02;
pub const PICTURE: u32 = 0xffc71f;
pub const SOUND: u32 = 0xef3d56;
pub const ON_SOUND: u32 = 0x1c0308;

/// The size everything is measured against.
pub const BASE: (f32, f32) = (1280.0, 720.0);

static SCREEN: Mutex<Option<RECT>> = Mutex::new(None);

/// Where to show things from now on: the TV while Big Picture is on it. None: the main screen.
pub fn set_screen(r: Option<RECT>) {
    *SCREEN.lock().unwrap_or_else(|e| e.into_inner()) = r;
}

pub fn screen() -> RECT {
    let chosen = *SCREEN.lock().unwrap_or_else(|e| e.into_inner());
    chosen.unwrap_or_else(|| unsafe { RECT { left: 0, top: 0, right: GetSystemMetrics(SM_CXSCREEN), bottom: GetSystemMetrics(SM_CYSCREEN) } })
}

/// How much larger than `BASE` a screen is.
pub fn scale_of(r: RECT) -> f32 {
    (((r.right - r.left) as f32 / BASE.0).min((r.bottom - r.top) as f32 / BASE.1)).max(0.5)
}

pub fn rect(x: f32, y: f32, w: f32, h: f32) -> D2D_RECT_F {
    D2D_RECT_F { left: x, top: y, right: x + w, bottom: y + h }
}

pub fn rgba(rgb: u32, a: f32) -> D2D1_COLOR_F {
    let f = |shift: u32| ((rgb >> shift) & 0xff) as f32 / 255.0;
    D2D1_COLOR_F { r: f(16), g: f(8), b: f(0), a }
}

/// A bitmap to draw into, chosen into `dc`, and its pixels.
pub unsafe fn bitmap(dc: HDC, size: SIZE) -> Result<(HBITMAP, *mut u8)> {
    unsafe {
        let header = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: size.cx,
                biHeight: -size.cy,
                biPlanes: 1,
                biBitCount: 32,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits = std::ptr::null_mut();
        let bitmap = CreateDIBSection(None, &header, DIB_RGB_COLORS, &mut bits, None, 0)?;
        SelectObject(dc, bitmap.into());
        Ok((bitmap, bits as *mut u8))
    }
}

pub fn pump() {
    let mut m = MSG::default();
    while unsafe { PeekMessageW(&mut m, None, 0, 0, PM_REMOVE) }.as_bool() {
        unsafe { DispatchMessageW(&m) };
    }
}

/// Waits a little, or until Windows has something for this thread.
pub fn rest(ms: u32) {
    unsafe { MsgWaitForMultipleObjects(None, false, ms, QS_ALLINPUT) };
    pump();
}

unsafe extern "system" fn proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe { DefWindowProcW(h, msg, wp, lp) }
}

#[derive(Clone, Copy, PartialEq)]
pub enum At {
    Left,
    Middle,
    Right,
}

/// The app's own typeface, from inside the program. Segoe UI takes its place if Windows cannot use it.
fn own_face(write: &IDWriteFactory) -> Result<IDWriteFontCollection> {
    unsafe {
        let write: IDWriteFactory5 = write.cast()?;
        let loader = write.CreateInMemoryFontFileLoader()?;
        write.RegisterFontFileLoader(&loader)?;
        let data = crate::theme::FONTS[0];
        let made = (|| {
            let file = loader.CreateInMemoryFontFileReference(&write, data.as_ptr() as *const _, data.len() as u32, None)?;
            let set = write.CreateFontSetBuilder()?;
            set.AddFontFile(&file)?;
            write.CreateFontCollectionFromFontSet(&set.CreateFontSet()?)?.cast::<IDWriteFontCollection>()
        })();
        // What was made keeps what it needs from the loader only while it is registered.
        if made.is_err() {
            let _ = write.UnregisterFontFileLoader(&loader);
        }
        let made = made?;
        let (mut at, mut there) = (0, false.into());
        made.FindFamilyName(w!("Atkinson Hyperlegible Next"), &mut at, &mut there)?;
        if there.as_bool() { Ok(made) } else { Err(E_FAIL.into()) }
    }
}

pub struct Canvas {
    pub window: HWND,
    dc: HDC,
    bitmap: HBITMAP,
    bits: *mut u8,
    target: ID2D1DCRenderTarget,
    factory: ID2D1Factory,
    write: IDWriteFactory,
    face: Option<IDWriteFontCollection>,
    round: ID2D1StrokeStyle,
    origin: POINT,
    size: SIZE,
    scale: f32,
}

impl Drop for Canvas {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyWindow(self.window);
            let _ = DeleteDC(self.dc);
            let _ = DeleteObject(self.bitmap.into());
        }
    }
}

impl Canvas {
    /// A window over `area`, hidden until `show`. `through`: it never takes focus, and the mouse
    /// reaches what is under it.
    pub fn new(area: RECT, scale: f32, through: bool) -> Result<Self> {
        unsafe {
            let size = SIZE { cx: (area.right - area.left).max(1), cy: (area.bottom - area.top).max(1) };
            let origin = POINT { x: area.left, y: area.top };
            let class = w!("TVModeOverlay");
            RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(proc), lpszClassName: class, ..Default::default() });
            let mut style = WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_LAYERED;
            if through {
                style |= WS_EX_NOACTIVATE | WS_EX_TRANSPARENT;
            }
            let window = CreateWindowExW(style, class, w!("Bigger Picture"), WS_POPUP, origin.x, origin.y, size.cx, size.cy, None, None, None, None)?;
            let dc = CreateCompatibleDC(None);
            let (bitmap, bits) = bitmap(dc, size)?;
            let factory: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let target = factory.CreateDCRenderTarget(&D2D1_RENDER_TARGET_PROPERTIES {
                r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
                pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED },
                dpiX: 96.0 * scale,
                dpiY: 96.0 * scale,
                ..Default::default()
            })?;
            target.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            // Not shared, so the typeface's loader goes away with it.
            let write: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_ISOLATED)?;
            let face = own_face(&write).ok();
            let round = factory.CreateStrokeStyle(&D2D1_STROKE_STYLE_PROPERTIES { lineJoin: D2D1_LINE_JOIN_ROUND, ..Default::default() }, None)?;
            Ok(Canvas { window, dc, bitmap, bits, target, factory, write, face, round, origin, size, scale })
        }
    }

    pub fn width(&self) -> f32 {
        self.size.cx as f32 / self.scale
    }

    pub fn height(&self) -> f32 {
        self.size.cy as f32 / self.scale
    }

    pub fn show(&self) {
        let _ = unsafe { ShowWindow(self.window, SW_SHOWNOACTIVATE) };
    }

    /// Draws, and puts it on the screen. `alpha` fades the whole of it.
    pub fn draw(&self, alpha: f32, f: impl FnOnce(&Self) -> Result<()>) -> Result<()> {
        unsafe {
            let all = RECT { left: 0, top: 0, right: self.size.cx, bottom: self.size.cy };
            self.target.BindDC(self.dc, &all)?;
            self.target.BeginDraw();
            self.target.Clear(None);
            let drawn = f(self);
            self.target.EndDraw(None, None)?;
            drawn?;
            let blend = BLENDFUNCTION { BlendOp: AC_SRC_OVER as u8, BlendFlags: 0, SourceConstantAlpha: (alpha.clamp(0.0, 1.0) * 255.0) as u8, AlphaFormat: AC_SRC_ALPHA as u8 };
            UpdateLayeredWindow(self.window, None, Some(&self.origin), Some(&self.size), Some(self.dc), Some(&POINT::default()), COLORREF(0), Some(&blend), ULW_ALPHA)
        }
    }

    fn brush(&self, rgb: u32, a: f32) -> Result<ID2D1SolidColorBrush> {
        unsafe { self.target.CreateSolidColorBrush(&rgba(rgb, a), None) }
    }

    pub fn fill(&self, r: D2D_RECT_F, radius: f32, rgb: u32, a: f32) -> Result<()> {
        let b = self.brush(rgb, a)?;
        unsafe { self.target.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: r, radiusX: radius, radiusY: radius }, &b) };
        Ok(())
    }

    /// A line of this width just inside the edge.
    pub fn outline(&self, r: D2D_RECT_F, radius: f32, width: f32, rgb: u32) -> Result<()> {
        let (b, i) = (self.brush(rgb, 1.0)?, width / 2.0);
        let r = D2D_RECT_F { left: r.left + i, top: r.top + i, right: r.right - i, bottom: r.bottom - i };
        unsafe { self.target.DrawRoundedRectangle(&D2D1_ROUNDED_RECT { rect: r, radiusX: radius, radiusY: radius }, &b, width, None) };
        Ok(())
    }

    /// Lines joined end to end, up to `part` of their whole length.
    pub fn cable(&self, points: &[(f32, f32)], part: f32, width: f32, rgb: u32) -> Result<()> {
        let points = cut(points, part);
        if points.len() < 2 {
            return Ok(());
        }
        let b = self.brush(rgb, 1.0)?;
        let at = |p: (f32, f32)| windows_numerics::Vector2 { X: p.0, Y: p.1 };
        unsafe {
            let g = self.factory.CreatePathGeometry()?;
            let s = g.Open()?;
            s.BeginFigure(at(points[0]), D2D1_FIGURE_BEGIN_HOLLOW);
            for p in &points[1..] {
                s.AddLine(at(*p));
            }
            s.EndFigure(D2D1_FIGURE_END_OPEN);
            s.Close()?;
            self.target.DrawGeometry(&g, &b, width, &self.round);
        }
        Ok(())
    }

    fn format(&self, size: f32, weight: i32, at: At, wrap: bool) -> Result<IDWriteTextFormat> {
        unsafe {
            let face = if self.face.is_some() { w!("Atkinson Hyperlegible Next") } else { w!("Segoe UI") };
            let f = self.write.CreateTextFormat(face, self.face.as_ref(), DWRITE_FONT_WEIGHT(weight), DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_STRETCH_NORMAL, size, &HSTRING::from(crate::i18n::code()))?;
            f.SetTextAlignment(match at {
                At::Left => DWRITE_TEXT_ALIGNMENT_LEADING,
                At::Middle => DWRITE_TEXT_ALIGNMENT_CENTER,
                At::Right => DWRITE_TEXT_ALIGNMENT_TRAILING,
            })?;
            if wrap {
                f.SetLineSpacing(DWRITE_LINE_SPACING_METHOD_UNIFORM, size * 1.37, size * 1.08)?;
            } else {
                f.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
                f.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
                let trim = DWRITE_TRIMMING { granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER, ..Default::default() };
                f.SetTrimming(&trim, &self.write.CreateEllipsisTrimmingSign(&f)?)?;
            }
            Ok(f)
        }
    }

    /// One line, in the middle of the height of `r`. Too long, it ends in an ellipsis.
    pub fn text(&self, s: &str, r: D2D_RECT_F, size: f32, weight: i32, at: At, rgb: u32) -> Result<()> {
        self.write(s, r, &self.format(size, weight, at, false)?, rgb)
    }

    /// As many lines as it takes, from the top of `r`.
    pub fn lines(&self, s: &str, r: D2D_RECT_F, size: f32, weight: i32, rgb: u32) -> Result<()> {
        self.write(s, r, &self.format(size, weight, At::Left, true)?, rgb)
    }

    fn write(&self, s: &str, r: D2D_RECT_F, f: &IDWriteTextFormat, rgb: u32) -> Result<()> {
        let b = self.brush(rgb, 1.0)?;
        let s: Vec<u16> = s.encode_utf16().collect();
        unsafe { self.target.DrawText(&s, f, &r, &b, D2D1_DRAW_TEXT_OPTIONS_NONE, DWRITE_MEASURING_MODE_NATURAL) };
        Ok(())
    }

    /// How wide one line is.
    pub fn measure(&self, s: &str, size: f32, weight: i32) -> Result<f32> {
        let s: Vec<u16> = s.encode_utf16().collect();
        let mut m = DWRITE_TEXT_METRICS::default();
        unsafe { self.write.CreateTextLayout(&s, &self.format(size, weight, At::Left, false)?, 10_000.0, 100.0)?.GetMetrics(&mut m)? };
        Ok(m.widthIncludingTrailingWhitespace.ceil())
    }

    /// A controller button: a round key with its name.
    pub fn key(&self, name: &str, r: D2D_RECT_F, bg: u32, ink: u32, size: f32) -> Result<()> {
        let radius = (r.bottom - r.top) / 2.0;
        self.fill(r, radius, bg, 1.0)?;
        if bg == SKIRTING {
            self.outline(r, radius, 2.0, EDGE)?;
        }
        self.text(name, r, size, 600, At::Middle, ink)
    }

    /// Keeps what was drawn as a picture file, to look at.
    pub fn save(&self, path: &str) -> std::io::Result<()> {
        let bytes = (self.size.cx * self.size.cy * 4) as usize;
        let mut out = Vec::with_capacity(54 + bytes);
        out.extend_from_slice(b"BM");
        for v in [54 + bytes as u32, 0, 54, 40, self.size.cx as u32, (-self.size.cy) as u32, 1 | 32 << 16, 0, bytes as u32, 0, 0, 0, 0] {
            out.extend_from_slice(&v.to_le_bytes());
        }
        out.extend_from_slice(unsafe { std::slice::from_raw_parts(self.bits, bytes) });
        std::fs::write(path, out)
    }
}

/// The start of a line through `points`, up to `part` of its length.
fn cut(points: &[(f32, f32)], part: f32) -> Vec<(f32, f32)> {
    let long = |a: (f32, f32), b: (f32, f32)| (b.0 - a.0).hypot(b.1 - a.1);
    let whole: f32 = points.windows(2).map(|p| long(p[0], p[1])).sum();
    let mut left = whole * part.clamp(0.0, 1.0);
    let mut out: Vec<_> = points.first().copied().into_iter().collect();
    for p in points.windows(2) {
        let l = long(p[0], p[1]);
        if l > left {
            if left > 0.0 {
                let t = left / l;
                out.push((p[0].0 + (p[1].0 - p[0].0) * t, p[0].1 + (p[1].1 - p[0].1) * t));
            }
            break;
        }
        out.push(p[1]);
        left -= l;
    }
    out
}

/// Fast at first and slow at the end.
pub fn ease(t: f32) -> f32 {
    1.0 - (1.0 - t.clamp(0.0, 1.0)).powi(3)
}

/// Whether Windows is set to show movement ("Animation effects").
pub fn moves() -> bool {
    let mut on = windows::core::BOOL(1);
    let _ = unsafe { SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, Some(&mut on as *mut _ as *mut _), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0)) };
    on.as_bool()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cable_grows_along_its_corners() {
        let l = [(0.0, 0.0), (10.0, 0.0), (10.0, 10.0)];
        assert_eq!(cut(&l, 0.0), [(0.0, 0.0)]);
        assert_eq!(cut(&l, 0.25), [(0.0, 0.0), (5.0, 0.0)]);
        assert_eq!(cut(&l, 0.75), [(0.0, 0.0), (10.0, 0.0), (10.0, 5.0)]);
        assert_eq!(cut(&l, 1.0), l);
        assert!(cut(&[], 1.0).is_empty());
    }

    #[test]
    fn the_program_carries_its_own_typeface() {
        let write: IDWriteFactory = unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_ISOLATED) }.unwrap();
        own_face(&write).unwrap();
    }
}
