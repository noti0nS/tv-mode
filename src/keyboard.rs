//! The floating keyboard for a controller. Each stick points at a key on its own half and the
//! trigger on that side types it, so both thumbs stay where they are.
//!
//! It never takes focus: text goes to whatever window was in front. Steam also turns the controller
//! into a mouse on the desktop, so while this is open the input Steam makes up is dropped.
use crate::config::KeyboardLook;
use crate::i18n::t;
use crate::overlay::{bitmap, pump, rect, rgba};
use crate::{note, sys};
use std::cell::RefCell;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::Threading::{GetCurrentThread, GetCurrentThreadId, SetThreadPriority, THREAD_PRIORITY_TIME_CRITICAL};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Input::XboxController::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{HSTRING, Result, w};

static OPEN: AtomicBool = AtomicBool::new(false);
static CLOSE: AtomicBool = AtomicBool::new(false);
/// Marks the keys we send, so our own hook lets them through.
const OURS: usize = 0x7476_6d64;

pub fn is_open() -> bool {
    OPEN.load(SeqCst)
}

/// How it looks, from the settings.
static LOOK: Mutex<KeyboardLook> = Mutex::new(KeyboardLook { opacity: 80, size: 1.0, place: None });
/// Moved or resized with the controller, for the settings to keep.
static MOVED: Mutex<Option<KeyboardLook>> = Mutex::new(None);

pub fn set_look(l: KeyboardLook) {
    *LOOK.lock().unwrap_or_else(|e| e.into_inner()) = l.sane();
}

fn look() -> KeyboardLook {
    *LOOK.lock().unwrap_or_else(|e| e.into_inner())
}

/// Moved or resized with the controller: it opens there from now on, and the settings keep it.
fn remember(placed: KeyboardLook) {
    let mut look = LOOK.lock().unwrap_or_else(|e| e.into_inner());
    *look = KeyboardLook { opacity: look.opacity, ..placed }.sane();
    *MOVED.lock().unwrap_or_else(|e| e.into_inner()) = Some(*look);
}

/// Where the controller put it, once, after it was moved or resized.
pub fn take_moved() -> Option<KeyboardLook> {
    MOVED.lock().unwrap_or_else(|e| e.into_inner()).take()
}

/// Opens the keyboard, or closes it when it is open.
pub fn toggle() {
    if OPEN.swap(true, SeqCst) {
        CLOSE.store(true, SeqCst);
        return;
    }
    CLOSE.store(false, SeqCst);
    std::thread::spawn(|| {
        if sys::big_picture().is_some_and(|h| unsafe { GetForegroundWindow() } == h) {
            note::show(t("Use Steam's keyboard in Big Picture").into());
        } else if let Some(pad) = read_pad() {
            if unsafe { run(pad) }.is_err() {
                note::show(t("The keyboard could not open").into());
            }
        } else {
            note::show(t("Turn on your controller first").into());
        }
        OPEN.store(false, SeqCst);
    });
}

// ---------- Keys ----------

#[derive(Clone, Copy, PartialEq, Debug)]
enum Layer {
    Letters,
    Symbols,
    Accents,
}

/// Five columns on each half; the middle key of each half is where a resting stick points.
fn rows(layer: Layer) -> [&'static str; 3] {
    match layer {
        Layer::Letters => ["qwertyuiop", "asdfghjkl'", "zxcvbnm,.?"],
        Layer::Symbols => ["1234567890", "@#$%&-_()/", "+=*\\|:;!\"~"],
        Layer::Accents => ["áàâãäóòôõö", "éèêëçúùûüñ", "íìîïºª€£¿¡"],
    }
}

fn key(layer: Layer, shift: bool, side: usize, at: (usize, usize)) -> char {
    let c = rows(layer)[at.1].chars().nth(side * 5 + at.0).unwrap_or(' ');
    if shift { c.to_uppercase().next().unwrap_or(c) } else { c }
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Shift {
    Off,
    Once,
    Lock,
}

/// The Xbox button, which the documented XInput call leaves out.
pub const XBOX: u16 = 0x0400;

#[repr(C)]
#[derive(Default)]
struct FullState {
    state: XINPUT_STATE,
    reserved: u32,
}
#[link(name = "xinput1_4", kind = "raw-dylib")]
unsafe extern "system" {
    /// Same as `XInputGetState`, with the Xbox button.
    #[link_ordinal(100)]
    fn xinput_get_state_ex(index: u32, state: *mut FullState) -> u32;
}
/// The places with a controller, and when the empty ones were last asked about: asking an empty
/// place is slow, so that happens once a second.
static FOUND: Mutex<(u8, Option<Instant>)> = Mutex::new((0, None));

#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct Pad {
    pub buttons: u16,
    pub triggers: [bool; 2],
    pub sticks: [(f32, f32); 2],
}

pub fn read_pad() -> Option<Pad> {
    // `TV_MODE_TEST_PAD` names a file standing in for the controller: buttons lt rt lx ly rx ry.
    if let Ok(path) = std::env::var("TV_MODE_TEST_PAD") {
        let text = std::fs::read_to_string(path).unwrap_or_default();
        let v: Vec<f32> = text.split_whitespace().filter_map(|s| s.parse().ok()).collect();
        let at = |i: usize| v.get(i).copied().unwrap_or(0.0);
        return Some(Pad { buttons: at(0) as u16, triggers: [at(1) > 0.3, at(2) > 0.3], sticks: [(at(3), at(4)), (at(5), at(6))] });
    }
    let mut found = FOUND.lock().unwrap_or_else(|e| e.into_inner());
    let scan = found.1.is_none_or(|t| t.elapsed() >= Duration::from_secs(1));
    if scan {
        found.1 = Some(Instant::now());
    }
    let mut pads = Vec::new();
    for i in 0..4u32 {
        let bit = 1u8 << i;
        if !scan && found.0 & bit == 0 {
            continue;
        }
        let mut s = FullState::default();
        if unsafe { xinput_get_state_ex(i, &mut s) } != 0 {
            found.0 &= !bit;
            continue;
        }
        found.0 |= bit;
        let g = s.state.Gamepad;
        let f = |v: i16| f32::from(v) / 32767.0;
        pads.push(Pad {
            buttons: g.wButtons.0,
            triggers: [g.bLeftTrigger > 70, g.bRightTrigger > 70],
            sticks: [(f(g.sThumbLX), f(g.sThumbLY)), (f(g.sThumbRX), f(g.sThumbRY))],
        });
    }
    combine(&pads)
}

/// Every connected controller counts, so the one in your hand works when another is also plugged in.
fn combine(pads: &[Pad]) -> Option<Pad> {
    let far = |s: (f32, f32)| s.0 * s.0 + s.1 * s.1;
    let mut all = *pads.first()?;
    for p in &pads[1..] {
        all.buttons |= p.buttons;
        for i in 0..2 {
            all.triggers[i] |= p.triggers[i];
            if far(p.sticks[i]) > far(all.sticks[i]) {
                all.sticks[i] = p.sticks[i];
            }
        }
    }
    Some(all)
}

/// The key a stick points at. `was` is the current key, which holds on a little past its edge so
/// the choice does not flicker.
fn aim((x, y): (f32, f32), was: (usize, usize)) -> (usize, usize) {
    let r = x.hypot(y).min(1.0);
    if r < 0.22 {
        return (2, 1);
    }
    // Sticks move in a circle and the keys fill a rectangle: stretch it so corners are reachable.
    let stretch = r / x.abs().max(y.abs());
    let (x, y) = (x / x.hypot(y) * r * stretch.min(1.42), y / x.hypot(y) * r * stretch.min(1.42));
    let step = |v: f32, edges: &[f32], was: usize| {
        let at = edges.iter().filter(|e| v > **e).count();
        match (at, was) {
            (a, w) if a == w + 1 && v < edges[w] + 0.06 => w,
            (a, w) if a + 1 == w && v > edges[a] - 0.06 => w,
            (a, _) => a,
        }
    };
    (step(x, &[-0.78, -0.28, 0.28, 0.78], was.0), step(-y, &[-0.42, 0.42], was.1))
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Act {
    Type(char),
    Press(VIRTUAL_KEY),
    /// Move by so many pixels and grow by so many times, while adjusting.
    Adjust { dx: f32, dy: f32, grow: f32 },
    /// Done adjusting: keep where it is.
    Placed,
    Close,
}

/// Pixels a second with a stick pushed all the way, and how fast the size changes.
const MOVE_SPEED: f32 = 1500.0;
const GROW_SPEED: f32 = 0.8;

/// A stick's push, with a dead middle and a gentle start for small moves.
fn push(v: f32) -> f32 {
    let a = v.abs();
    if a < 0.2 { 0.0 } else { ((a - 0.2) / 0.8).min(1.0).powi(2) * v.signum() }
}

#[derive(Clone, Copy, PartialEq, Debug)]
struct State {
    layer: Layer,
    shift: Shift,
    at: [(usize, usize); 2],
    /// Triggers held down, to show the key pressed.
    down: [bool; 2],
    /// The sticks move and resize the keyboard instead of choosing keys.
    adjust: bool,
}

/// Buttons that send a key, and repeat it while held.
const REPEAT: [(XINPUT_GAMEPAD_BUTTON_FLAGS, VIRTUAL_KEY); 8] = [
    (XINPUT_GAMEPAD_A, VK_SPACE),
    (XINPUT_GAMEPAD_X, VK_BACK),
    (XINPUT_GAMEPAD_START, VK_RETURN),
    (XINPUT_GAMEPAD_BACK, VK_TAB),
    (XINPUT_GAMEPAD_DPAD_LEFT, VK_LEFT),
    (XINPUT_GAMEPAD_DPAD_RIGHT, VK_RIGHT),
    (XINPUT_GAMEPAD_DPAD_UP, VK_UP),
    (XINPUT_GAMEPAD_DPAD_DOWN, VK_DOWN),
];
const FIRST_REPEAT: Duration = Duration::from_millis(420);
const NEXT_REPEAT: Duration = Duration::from_millis(55);

struct Keys {
    state: State,
    was: Pad,
    held: Option<(u16, VIRTUAL_KEY, Instant)>,
    last: Option<Instant>,
}

impl Keys {
    /// Anything already held (like the button that opened us) counts only after it is let go.
    fn new(pad: Pad) -> Self {
        let state = State { layer: Layer::Letters, shift: Shift::Off, at: [(2, 1); 2], down: [false; 2], adjust: false };
        Keys { state, was: pad, held: None, last: None }
    }

    fn step(&mut self, pad: Pad, now: Instant) -> Vec<Act> {
        let mut acts = Vec::new();
        let was = std::mem::replace(&mut self.was, pad);
        let dt = self.last.map_or(0.0, |l| now.saturating_duration_since(l).as_secs_f32().min(0.05));
        self.last = Some(now);
        let s = &mut self.state;
        let pressed = |b: XINPUT_GAMEPAD_BUTTON_FLAGS| pad.buttons & b.0 != 0 && was.buttons & b.0 == 0;
        let released = |b: XINPUT_GAMEPAD_BUTTON_FLAGS| was.buttons & b.0 != 0 && pad.buttons & b.0 == 0;

        // The right stick pressed in: move and resize with the sticks, until it is pressed again.
        if pressed(XINPUT_GAMEPAD_RIGHT_THUMB) {
            s.adjust = !s.adjust;
            s.down = [false; 2];
            self.held = None;
            if !s.adjust {
                acts.push(Act::Placed);
            }
            return acts;
        }
        if s.adjust {
            // B on release, like closing, so Steam is done with it before it counts again.
            if pressed(XINPUT_GAMEPAD_A) || released(XINPUT_GAMEPAD_B) {
                s.adjust = false;
                acts.push(Act::Placed);
                return acts;
            }
            let (dx, dy) = (push(pad.sticks[0].0) * MOVE_SPEED * dt, -push(pad.sticks[0].1) * MOVE_SPEED * dt);
            let grow = (push(pad.sticks[1].1) * GROW_SPEED * dt).exp();
            if dx != 0.0 || dy != 0.0 || grow != 1.0 {
                acts.push(Act::Adjust { dx, dy, grow });
            }
            return acts;
        }

        for (button, layer) in [(XINPUT_GAMEPAD_LEFT_SHOULDER, Layer::Accents), (XINPUT_GAMEPAD_RIGHT_SHOULDER, Layer::Symbols)] {
            if pressed(button) {
                s.layer = if s.layer == layer { Layer::Letters } else { layer };
            }
        }
        if pressed(XINPUT_GAMEPAD_Y) {
            s.shift = match s.shift {
                Shift::Off => Shift::Once,
                Shift::Once => Shift::Lock,
                Shift::Lock => Shift::Off,
            };
        }
        for side in 0..2 {
            // A pulled trigger tends to nudge the stick: hold the key until it is let go.
            if !(pad.triggers[side] && was.triggers[side]) {
                s.at[side] = aim(pad.sticks[side], s.at[side]);
            }
            s.down[side] = pad.triggers[side];
            if pad.triggers[side] && !was.triggers[side] {
                acts.push(Act::Type(key(s.layer, s.shift != Shift::Off, side, s.at[side])));
                if s.shift == Shift::Once {
                    s.shift = Shift::Off;
                }
            }
        }
        for (button, vk) in REPEAT {
            if pressed(button) {
                acts.push(Act::Press(vk));
                self.held = Some((button.0, vk, now + FIRST_REPEAT));
            }
        }
        if let Some((button, vk, at)) = self.held {
            if pad.buttons & button == 0 {
                self.held = None;
            } else if now >= at {
                acts.push(Act::Press(vk));
                self.held = Some((button, vk, now + NEXT_REPEAT));
            }
        }
        // On release, so Steam's own use of B is over before we stop blocking it.
        if was.buttons & XINPUT_GAMEPAD_B.0 != 0 && pad.buttons & XINPUT_GAMEPAD_B.0 == 0 {
            acts.push(Act::Close);
        }
        acts
    }
}

fn send(act: Act) {
    let input = |vk: VIRTUAL_KEY, scan: u16, flags: KEYBD_EVENT_FLAGS| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: vk, wScan: scan, dwFlags: flags, time: 0, dwExtraInfo: OURS } },
    };
    let mut all = Vec::new();
    match act {
        Act::Type(c) => {
            for unit in c.encode_utf16(&mut [0; 2]) {
                all.push(input(VIRTUAL_KEY(0), *unit, KEYEVENTF_UNICODE));
                all.push(input(VIRTUAL_KEY(0), *unit, KEYEVENTF_UNICODE | KEYEVENTF_KEYUP));
            }
        }
        Act::Press(vk) => {
            let arrow = [VK_LEFT, VK_RIGHT, VK_UP, VK_DOWN].contains(&vk);
            let extra = if arrow { KEYEVENTF_EXTENDEDKEY } else { KEYBD_EVENT_FLAGS(0) };
            all.push(input(vk, 0, extra));
            all.push(input(vk, 0, extra | KEYEVENTF_KEYUP));
        }
        Act::Adjust { .. } | Act::Placed | Act::Close => {}
    }
    unsafe { SendInput(&all, size_of::<INPUT>() as i32) };
}

// ---------- Keeping Steam's mouse and keys out ----------

/// Decides what gets past while the keyboard is open. Letting go counts as much as pressing: Windows
/// opens the context menu when the right button comes up, even if it never saw it go down.
struct Gate {
    /// Keys and mouse buttons already down when we opened. Their release passes, so none is left stuck.
    held: [bool; 256],
}

impl Gate {
    fn new() -> Self {
        let mut held: [bool; 256] = std::array::from_fn(|vk| unsafe { GetAsyncKeyState(vk as i32) } < 0);
        // With the mouse buttons swapped, the state and the messages may name them differently.
        if unsafe { GetSystemMetrics(SM_SWAPBUTTON) } != 0 {
            let either = held[VK_LBUTTON.0 as usize] || held[VK_RBUTTON.0 as usize];
            held[VK_LBUTTON.0 as usize] = either;
            held[VK_RBUTTON.0 as usize] = either;
        }
        Gate { held }
    }

    fn passes(&mut self, vk: usize, up: bool, made_up: bool) -> bool {
        let was_held = up && self.held.get_mut(vk).is_some_and(std::mem::take);
        !made_up || was_held
    }
}

thread_local! {
    /// Lives on the thread that has the hooks, the only one Windows calls them on.
    static GATE: RefCell<Option<Gate>> = const { RefCell::new(None) };
}

fn passes(vk: usize, up: bool, made_up: bool) -> bool {
    GATE.with_borrow_mut(|g| g.as_mut().is_none_or(|g| g.passes(vk, up, made_up)))
}

unsafe extern "system" fn key_hook(code: i32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        if code >= 0 {
            let k = &*(lp.0 as *const KBDLLHOOKSTRUCT);
            let ours = k.dwExtraInfo == OURS;
            if !ours && !passes(k.vkCode as usize, k.flags.contains(LLKHF_UP), k.flags.contains(LLKHF_INJECTED)) {
                return LRESULT(1);
            }
        }
        CallNextHookEx(None, code, wp, lp)
    }
}

unsafe extern "system" fn mouse_hook(code: i32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        if code >= 0 {
            let m = &*(lp.0 as *const MSLLHOOKSTRUCT);
            let released = match wp.0 as u32 {
                WM_LBUTTONUP => Some(VK_LBUTTON),
                WM_RBUTTONUP => Some(VK_RBUTTON),
                WM_MBUTTONUP => Some(VK_MBUTTON),
                WM_XBUTTONUP if m.mouseData >> 16 == 1 => Some(VK_XBUTTON1),
                WM_XBUTTONUP => Some(VK_XBUTTON2),
                _ => None,
            };
            let vk = released.map_or(0, |vk| vk.0 as usize);
            if !passes(vk, released.is_some(), m.flags & LLMHF_INJECTED != 0) {
                return LRESULT(1);
            }
        }
        CallNextHookEx(None, code, wp, lp)
    }
}

/// The hooks, on a thread that does nothing else: Windows lets input through, and in time removes
/// the hook, when the answer is late, and drawing or asking for controllers can take a while.
pub struct Hooks {
    thread: Option<std::thread::JoinHandle<()>>,
    id: u32,
}

impl Hooks {
    pub fn new() -> Result<Self> {
        let (ready, started) = std::sync::mpsc::channel();
        let thread = std::thread::spawn(move || unsafe {
            let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_TIME_CRITICAL);
            let mut m = MSG::default();
            // Makes the message queue, so the request to stop has somewhere to go.
            let _ = PeekMessageW(&mut m, None, 0, 0, PM_NOREMOVE);
            let keys = SetWindowsHookExW(WH_KEYBOARD_LL, Some(key_hook), None, 0);
            let mouse = SetWindowsHookExW(WH_MOUSE_LL, Some(mouse_hook), None, 0);
            // After hooking and before the first message, so nothing changes in between.
            GATE.set(Some(Gate::new()));
            let failed = keys.as_ref().err().or(mouse.as_ref().err()).cloned();
            let ok = failed.is_none();
            let _ = ready.send(failed.map_or(Ok(GetCurrentThreadId()), Err));
            while ok && GetMessageW(&mut m, None, 0, 0).0 > 0 {}
            for h in [keys, mouse].into_iter().flatten() {
                let _ = UnhookWindowsHookEx(h);
            }
        });
        let id = started.recv().unwrap_or_else(|_| Err(E_FAIL.into()))?;
        Ok(Hooks { thread: Some(thread), id })
    }
}

impl Drop for Hooks {
    fn drop(&mut self) {
        let _ = unsafe { PostThreadMessageW(self.id, WM_QUIT, WPARAM(0), LPARAM(0)) };
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

// ---------- The window ----------

unsafe extern "system" fn proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe { DefWindowProcW(h, msg, wp, lp) }
}

unsafe fn run(pad: Pad) -> Result<()> {
    unsafe {
        // Before anything else: a trigger pulled while the window is being made would click.
        let _hooks = Hooks::new()?;
        let mut view = View::new(look())?;
        let mut keys = Keys::new(pad);
        view.draw(&keys.state)?;
        let _ = ShowWindow(view.window, SW_SHOWNOACTIVATE);
        let mut missing: Option<Instant> = None;
        'open: while !CLOSE.load(SeqCst) {
            MsgWaitForMultipleObjects(None, false, 8, QS_ALLINPUT);
            pump();
            let Some(pad) = read_pad() else {
                // A controller that switched itself off would leave the keyboard stuck open.
                if missing.get_or_insert_with(Instant::now).elapsed() > Duration::from_secs(3) {
                    break;
                }
                continue;
            };
            missing = None;
            let before = keys.state;
            let mut redraw = view.opacity != look().opacity;
            for act in keys.step(pad, Instant::now()) {
                match act {
                    Act::Close => break 'open,
                    Act::Adjust { dx, dy, grow } => redraw |= view.adjust(dx, dy, grow)?,
                    Act::Placed => remember(view.look()),
                    _ => send(act),
                }
            }
            if keys.state != before || redraw {
                view.draw(&keys.state)?;
            }
        }
        if keys.state.adjust {
            remember(view.look());
        }
        let _ = ShowWindow(view.window, SW_HIDE);
        let_go();
        Ok(())
    }
}

/// Steam reads the same buttons a moment apart: wait until every button is let go and Steam is done
/// with it, but not for ever if one is stuck. The hooks go only after this.
pub fn let_go() {
    let closed = Instant::now();
    let mut free = closed;
    while free.elapsed() < Duration::from_millis(200) && closed.elapsed() < Duration::from_secs(3) {
        crate::overlay::rest(10);
        if read_pad().is_some_and(|p| p.buttons != 0 || p.triggers != [false; 2]) {
            free = Instant::now();
        }
    }
}

/// The places that had a controller when last looked at.
pub fn connected() -> Vec<u32> {
    let found = FOUND.lock().unwrap_or_else(|e| e.into_inner()).0;
    (0..4u32).filter(|i| found & 1 << i != 0).collect()
}

const WIDTH: f32 = 1060.0;
const HEIGHT: f32 = 344.0;
const PAD: f32 = 24.0;
const GAP: f32 = 8.0;
/// Between the halves.
const SPLIT: f32 = 44.0;
const KEY_H: f32 = 66.0;

struct View {
    window: HWND,
    dc: HDC,
    bitmap: HBITMAP,
    target: ID2D1DCRenderTarget,
    key_font: IDWriteTextFormat,
    small: IDWriteTextFormat,
    small_left: IDWriteTextFormat,
    /// What to do while it is being moved: more than one line when it has to.
    message: IDWriteTextFormat,
    write: IDWriteFactory,
    size: SIZE,
    origin: POINT,
    scale: f32,
    /// The working area of the screen it is on, and its scale there at normal size.
    area: RECT,
    base: f32,
    pub opacity: u8,
}

impl Drop for View {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyWindow(self.window);
            let _ = DeleteDC(self.dc);
            let _ = DeleteObject(self.bitmap.into());
        }
    }
}

const AMBER: u32 = 0xffb45c;
const INK: u32 = 0xededef;
const DARK: u32 = 0x1a1108;

fn work_area(monitor: HMONITOR) -> RECT {
    let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    let _ = unsafe { GetMonitorInfoW(monitor, &mut info) };
    info.rcWork
}

/// The scale at normal size: about a third of the screen's height.
fn base_scale(area: RECT) -> f32 {
    let (aw, ah) = ((area.right - area.left) as f32, (area.bottom - area.top) as f32);
    (ah / 1040.0).min(aw * 0.94 / WIDTH)
}

/// A scale that still fits on the screen.
fn fit(area: RECT, scale: f32) -> f32 {
    let (aw, ah) = ((area.right - area.left) as f32, (area.bottom - area.top) as f32);
    scale.min(aw / WIDTH).min(ah * 0.9 / HEIGHT)
}

/// Keeps it whole on the screen.
fn inside(area: RECT, at: POINT, size: SIZE) -> POINT {
    POINT {
        x: at.x.min(area.right - size.cx).max(area.left),
        y: at.y.min(area.bottom - size.cy).max(area.top),
    }
}

impl View {
    unsafe fn new(look: KeyboardLook) -> Result<Self> {
        unsafe {
            // On the screen that has the window being typed in; low and centred unless moved.
            let area = work_area(MonitorFromWindow(GetForegroundWindow(), MONITOR_DEFAULTTOPRIMARY));
            let base = base_scale(area);
            let scale = fit(area, base * look.size);
            let size = SIZE { cx: (WIDTH * scale) as i32, cy: (HEIGHT * scale) as i32 };
            let (aw, ah) = ((area.right - area.left) as f32, (area.bottom - area.top) as f32);
            let origin = match look.place {
                Some((fx, fy)) => POINT {
                    x: area.left + (fx * aw) as i32 - size.cx / 2,
                    y: area.top + (fy * ah) as i32 - size.cy / 2,
                },
                None => POINT { x: area.left + (area.right - area.left - size.cx) / 2, y: area.bottom - size.cy - (28.0 * scale) as i32 },
            };
            let origin = inside(area, origin, size);

            let class = w!("TVModeKeyboard");
            RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(proc), lpszClassName: class, ..Default::default() });
            let style = WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_LAYERED | WS_EX_TRANSPARENT;
            let window = CreateWindowExW(style, class, w!("Bigger Picture keyboard"), WS_POPUP, origin.x, origin.y, size.cx, size.cy, None, None, None, None)?;

            let dc = CreateCompatibleDC(None);
            let bitmap = bitmap(dc, size)?.0;

            // Drawn by the processor: it changes only when a stick moves to another key.
            let factory: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let target = factory.CreateDCRenderTarget(&D2D1_RENDER_TARGET_PROPERTIES {
                r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
                pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED },
                dpiX: 96.0 * scale,
                dpiY: 96.0 * scale,
                ..Default::default()
            })?;
            target.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);

            let write: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let font = |size: f32, weight: DWRITE_FONT_WEIGHT, align: DWRITE_TEXT_ALIGNMENT| -> Result<IDWriteTextFormat> {
                let f = write.CreateTextFormat(w!("Segoe UI"), None, weight, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_STRETCH_NORMAL, size, &HSTRING::from(crate::i18n::code()))?;
                f.SetTextAlignment(align)?;
                f.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
                f.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
                Ok(f)
            };
            let key_font = font(27.0, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_TEXT_ALIGNMENT_CENTER)?;
            let small = font(14.0, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_TEXT_ALIGNMENT_CENTER)?;
            let small_left = font(15.0, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_TEXT_ALIGNMENT_LEADING)?;
            let message = font(27.0, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_TEXT_ALIGNMENT_CENTER)?;
            message.SetWordWrapping(DWRITE_WORD_WRAPPING_WRAP)?;
            Ok(View { window, dc, bitmap, target, key_font, small, small_left, message, write, size, origin, scale, area, base, opacity: look.opacity })
        }
    }

    /// Moves it, and resizes it around its middle. Says whether it has to be drawn again.
    unsafe fn adjust(&mut self, dx: f32, dy: f32, grow: f32) -> Result<bool> {
        unsafe {
            let middle = POINT {
                x: self.origin.x + self.size.cx / 2 + dx.round() as i32,
                y: self.origin.y + self.size.cy / 2 + dy.round() as i32,
            };
            // It may cross to another screen.
            self.area = work_area(MonitorFromPoint(middle, MONITOR_DEFAULTTONEAREST));
            self.base = base_scale(self.area);
            let low = self.base * KeyboardLook::SIZE.start();
            let scale = fit(self.area, (self.scale * grow).clamp(low, self.base * KeyboardLook::SIZE.end()));
            let resized = (scale - self.scale).abs() > f32::EPSILON;
            if resized {
                self.scale = scale;
                self.size = SIZE { cx: (WIDTH * scale) as i32, cy: (HEIGHT * scale) as i32 };
                let old = self.bitmap;
                self.bitmap = bitmap(self.dc, self.size)?.0;
                let _ = DeleteObject(old.into());
                self.target.SetDpi(96.0 * scale, 96.0 * scale);
            }
            self.origin = inside(self.area, POINT { x: middle.x - self.size.cx / 2, y: middle.y - self.size.cy / 2 }, self.size);
            if !resized {
                self.present()?;
            }
            Ok(resized)
        }
    }

    /// Where it is and how big, as the settings keep it.
    fn look(&self) -> KeyboardLook {
        let a = self.area;
        let (aw, ah) = ((a.right - a.left).max(1) as f32, (a.bottom - a.top).max(1) as f32);
        let fx = (self.origin.x + self.size.cx / 2 - a.left) as f32 / aw;
        let fy = (self.origin.y + self.size.cy / 2 - a.top) as f32 / ah;
        KeyboardLook { opacity: self.opacity, size: self.scale / self.base, place: Some((fx, fy)) }.sane()
    }

    /// Puts what was drawn on the screen, where it is now, as see-through as the settings say.
    unsafe fn present(&self) -> Result<()> {
        unsafe {
            let alpha = (u32::from(self.opacity) * 255 / 100) as u8;
            let blend = BLENDFUNCTION { BlendOp: AC_SRC_OVER as u8, BlendFlags: 0, SourceConstantAlpha: alpha, AlphaFormat: AC_SRC_ALPHA as u8 };
            UpdateLayeredWindow(self.window, None, Some(&self.origin), Some(&self.size), Some(self.dc), Some(&POINT::default()), COLORREF(0), Some(&blend), ULW_ALPHA)
        }
    }

    unsafe fn fill(&self, r: D2D_RECT_F, radius: f32, c: D2D1_COLOR_F) -> Result<()> {
        unsafe {
            let b = self.target.CreateSolidColorBrush(&c, None)?;
            self.target.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: r, radiusX: radius, radiusY: radius }, &b);
            Ok(())
        }
    }

    unsafe fn outline(&self, r: D2D_RECT_F, radius: f32, c: D2D1_COLOR_F) -> Result<()> {
        unsafe {
            let b = self.target.CreateSolidColorBrush(&c, None)?;
            self.target.DrawRoundedRectangle(&D2D1_ROUNDED_RECT { rect: r, radiusX: radius, radiusY: radius }, &b, 1.0, None);
            Ok(())
        }
    }

    unsafe fn text(&self, s: &str, font: &IDWriteTextFormat, r: D2D_RECT_F, c: D2D1_COLOR_F) -> Result<()> {
        unsafe {
            let b = self.target.CreateSolidColorBrush(&c, None)?;
            let s: Vec<u16> = s.encode_utf16().collect();
            self.target.DrawText(&s, font, &r, &b, D2D1_DRAW_TEXT_OPTIONS_NONE, DWRITE_MEASURING_MODE_NATURAL);
            Ok(())
        }
    }

    /// How wide one line of a hint is.
    unsafe fn measure(&self, s: &str) -> Result<f32> {
        unsafe {
            let s: Vec<u16> = s.encode_utf16().collect();
            let mut m = DWRITE_TEXT_METRICS::default();
            self.write.CreateTextLayout(&s, &self.small_left, 10_000.0, 100.0)?.GetMetrics(&mut m)?;
            Ok(m.widthIncludingTrailingWhitespace.ceil())
        }
    }

    unsafe fn draw(&mut self, s: &State) -> Result<()> {
        unsafe {
            let all = RECT { left: 0, top: 0, right: self.size.cx, bottom: self.size.cy };
            self.target.BindDC(self.dc, &all)?;
            self.target.BeginDraw();
            self.target.Clear(None);
            let panel = rect(0.5, 0.5, self.size.cx as f32 / self.scale - 1.0, self.size.cy as f32 / self.scale - 1.0);
            self.fill(panel, 26.0, rgba(0x111113, 1.0))?;
            if s.adjust {
                self.outline(rect(1.5, 1.5, panel.right - 2.5, panel.bottom - 2.5), 25.0, rgba(AMBER, 1.0))?;
            } else {
                self.outline(panel, 26.0, rgba(0xffffff, 0.12))?;
            }
            // While it is being moved, the keys step back behind what to do.
            let dim = if s.adjust { 0.3 } else { 1.0 };

            let key_w = (WIDTH - PAD * 2.0 - SPLIT - GAP * 8.0) / 10.0;
            let half = key_w * 5.0 + GAP * 4.0;
            let shift = s.shift != Shift::Off;
            for side in 0..2 {
                let left = PAD + side as f32 * (half + SPLIT);
                for row in 0..3 {
                    for col in 0..5 {
                        let r = rect(left + col as f32 * (key_w + GAP), PAD + row as f32 * (KEY_H + GAP), key_w, KEY_H);
                        let here = s.at[side] == (col, row);
                        let (bg, ink) = match (here && !s.adjust, s.down[side]) {
                            (true, true) => (rgba(0xffffff, 1.0), rgba(DARK, 1.0)),
                            (true, false) => (rgba(AMBER, 1.0), rgba(DARK, 1.0)),
                            _ => (rgba(0xffffff, 0.06 * dim), rgba(INK, dim)),
                        };
                        self.fill(r, 14.0, bg)?;
                        self.text(&key(s.layer, shift, side, (col, row)).to_string(), &self.key_font, r, ink)?;
                    }
                }
            }

            if s.adjust {
                let middle = rect(PAD, PAD, WIDTH - PAD * 2.0, 3.0 * (KEY_H + GAP) - GAP);
                self.text(t("Left stick moves it. Right stick up or down changes its size."), &self.message, middle, rgba(INK, 1.0))?;
            }
            let typing = [
                ("LT RT", t("Type"), false),
                ("A", t("Space"), false),
                ("X", t("Delete"), false),
                ("Y", if s.shift == Shift::Lock { t("Caps") } else { t("Shift") }, shift),
                ("LB", t("Accents"), s.layer == Layer::Accents),
                ("RB", "123", s.layer == Layer::Symbols),
                ("\u{2630}", t("Enter"), false),
                ("R3", t("Move"), false),
                ("B", t("Close"), false),
            ];
            let moving = [("LS", t("Move"), true), ("RS", t("Size"), true), ("A", t("Done"), false), ("B", t("Done"), false), ("R3", t("Done"), false)];
            let hints: &[(&str, &str, bool)] = if s.adjust { &moving } else { &typing };
            let cell = (WIDTH - PAD * 2.0) / typing.len() as f32;
            let top = PAD + 3.0 * (KEY_H + GAP) + 24.0;
            let wide = |button: &str| match button.chars().count() {
                1 => 28.0,
                2 => 36.0,
                _ => 58.0,
            };
            let words = hints.iter().map(|h| self.measure(h.1)).collect::<Result<Vec<f32>>>()?;
            // Each in its own equal place, unless a longer language needs them packed by their width.
            let even = hints.iter().zip(&words).all(|(h, long)| 4.0 + wide(h.0) + 9.0 + long <= cell);
            let pills: f32 = hints.iter().map(|h| wide(h.0) + 9.0).sum();
            let room = WIDTH - PAD * 2.0 - pills - 8.0 * (hints.len() - 1) as f32;
            let all_words: f32 = words.iter().sum();
            // Still too long: smaller letters.
            let shrink = if even { 1.0 } else { (room / all_words).min(1.0) };
            let font = if shrink < 1.0 {
                let f = self.write.CreateTextFormat(w!("Segoe UI"), None, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_STRETCH_NORMAL, 15.0 * shrink, &HSTRING::from(crate::i18n::code()))?;
                f.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
                f.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
                f
            } else {
                self.small_left.clone()
            };
            let mut next = PAD;
            for (i, &(button, what, on)) in hints.iter().enumerate() {
                let w = wide(button);
                let left = if even { PAD + i as f32 * cell + 4.0 } else { next };
                next = left + w + 9.0 + words[i] * shrink + 8.0;
                let pill = rect(left, top, w, 28.0);
                self.fill(pill, 14.0, if on { rgba(AMBER, 1.0) } else { rgba(0xffffff, 0.12) })?;
                self.text(button, &self.small, pill, if on { rgba(DARK, 1.0) } else { rgba(INK, 1.0) })?;
                self.text(what, &font, rect(pill.right + 9.0, top, cell.max(words[i] + 2.0), 28.0), if on { rgba(AMBER, 1.0) } else { rgba(0xa9a9b0, 1.0) })?;
            }
            self.target.EndDraw(None, None)?;
            self.opacity = look().opacity;
            self.present()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_key_can_be_aimed_at() {
        for (name, round) in [("square", false), ("round", true)] {
            let mut hit = std::collections::HashSet::new();
            for i in -20..=20 {
                for j in -20..=20 {
                    let (x, y) = (i as f32 / 20.0, j as f32 / 20.0);
                    if !round || x.hypot(y) <= 1.0 {
                        hit.insert(aim((x, y), (2, 1)));
                    }
                }
            }
            assert_eq!(hit.len(), 15, "{name} stick");
        }
        assert_eq!(aim((0.0, 0.0), (0, 0)), (2, 1));
        assert_eq!(aim((-0.71, 0.71), (2, 1)), (0, 0));
        assert_eq!(aim((1.0, 0.0), (2, 1)), (4, 1));
    }

    #[test]
    fn every_layer_is_full() {
        for l in [Layer::Letters, Layer::Symbols, Layer::Accents] {
            assert!(rows(l).iter().all(|r| r.chars().count() == 10), "{l:?}");
        }
    }

    #[test]
    fn types_shifts_repeats_and_closes() {
        let (t, rest) = (Instant::now(), Pad::default());
        let button = |b: XINPUT_GAMEPAD_BUTTON_FLAGS| Pad { buttons: b.0, ..rest };
        // Opened with Y still held: that press is not a shift.
        let mut k = Keys::new(button(XINPUT_GAMEPAD_Y));
        assert!(k.step(button(XINPUT_GAMEPAD_Y), t).is_empty());
        k.step(rest, t);
        assert_eq!(k.state.shift, Shift::Off);

        k.step(button(XINPUT_GAMEPAD_Y), t);
        k.step(rest, t);
        let left = Pad { triggers: [true, false], sticks: [(-1.0, 0.0), (0.0, 0.0)], ..rest };
        assert_eq!(k.step(left, t), [Act::Type('A')]);
        assert!(k.step(left, t).is_empty());
        k.step(rest, t);
        assert_eq!(k.step(Pad { triggers: [false, true], ..rest }, t), [Act::Type('k')]);
        k.step(rest, t);

        let x = button(XINPUT_GAMEPAD_X);
        assert_eq!(k.step(x, t), [Act::Press(VK_BACK)]);
        assert!(k.step(x, t + Duration::from_millis(100)).is_empty());
        assert_eq!(k.step(x, t + Duration::from_millis(450)), [Act::Press(VK_BACK)]);
        k.step(rest, t);

        assert!(k.step(button(XINPUT_GAMEPAD_B), t).is_empty());
        assert_eq!(k.step(rest, t), [Act::Close]);
    }

    #[test]
    fn r3_moves_and_resizes_until_done() {
        let (t, rest) = (Instant::now(), Pad::default());
        let button = |b: XINPUT_GAMEPAD_BUTTON_FLAGS| Pad { buttons: b.0, ..rest };
        let later = |ms| t + Duration::from_millis(ms);
        let mut k = Keys::new(rest);
        k.step(rest, t);
        assert!(k.step(button(XINPUT_GAMEPAD_RIGHT_THUMB), later(10)).is_empty());
        assert!(k.state.adjust);
        k.step(rest, later(20));

        // Left stick right and down; right stick up: bigger. Triggers type nothing.
        let push = Pad { triggers: [true, true], sticks: [(1.0, -1.0), (0.0, 1.0)], ..rest };
        let acts = k.step(push, later(40));
        let [Act::Adjust { dx, dy, grow }] = acts[..] else { panic!("{acts:?}") };
        assert!(dx > 20.0 && (dx - dy).abs() < 0.01 && grow > 1.0, "{dx} {dy} {grow}");
        // A resting stick moves nothing.
        assert!(k.step(Pad { sticks: [(0.1, 0.0), (0.0, -0.1)], ..rest }, later(60)).is_empty());

        // B ends it on release, without closing the keyboard.
        assert!(k.step(button(XINPUT_GAMEPAD_B), later(70)).is_empty());
        assert_eq!(k.step(rest, later(80)), [Act::Placed]);
        assert!(!k.state.adjust);
        k.step(button(XINPUT_GAMEPAD_RIGHT_THUMB), later(90));
        k.step(rest, later(100));
        assert_eq!(k.step(button(XINPUT_GAMEPAD_A), later(110)), [Act::Placed]);
    }

    #[test]
    fn only_what_was_held_before_opening_is_released() {
        let (right, ctrl) = (VK_RBUTTON.0 as usize, VK_LCONTROL.0 as usize);
        let mut g = Gate { held: [false; 256] };
        g.held[ctrl] = true;
        // Steam's right click: neither half gets through.
        assert!(!g.passes(right, false, true));
        assert!(!g.passes(right, true, true));
        // Ctrl was down when it opened: let go once, and blocked from then on.
        assert!(g.passes(ctrl, true, true));
        assert!(!g.passes(ctrl, false, true));
        assert!(!g.passes(ctrl, true, true));
        // A real mouse and keyboard always work.
        assert!(g.passes(right, false, false) && g.passes(right, true, false));
    }

    /// Sends real input, so it runs only when asked: `cargo test -- --ignored hooks`.
    /// Steam sends Ctrl, Alt and F5 for Y on the desktop, where that opens the keyboard.
    #[test]
    #[ignore = "sends input to the desktop"]
    fn hooks_stop_the_shortcuts_that_steam_sends() {
        let key = |vk: VIRTUAL_KEY, flags| INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: vk, dwFlags: flags, ..Default::default() } },
        };
        let (down, up) = (KEYBD_EVENT_FLAGS(0), KEYEVENTF_KEYUP);
        let press = [key(VK_LCONTROL, down), key(VK_LMENU, down), key(VK_F24, down), key(VK_F24, up), key(VK_LMENU, up), key(VK_LCONTROL, up)];
        let heard = || unsafe {
            assert_eq!(SendInput(&press, size_of::<INPUT>() as i32), press.len() as u32);
            std::thread::sleep(Duration::from_millis(200));
            let (mut m, mut n) = (MSG::default(), 0);
            while PeekMessageW(&mut m, None, WM_HOTKEY, WM_HOTKEY, PM_REMOVE).as_bool() {
                n += 1;
            }
            n
        };
        unsafe { RegisterHotKey(None, 1, MOD_CONTROL | MOD_ALT | MOD_NOREPEAT, VK_F24.0.into()) }.unwrap();
        assert_eq!(heard(), 1);
        let hooks = Hooks::new().unwrap();
        assert_eq!(heard(), 0);
        drop(hooks);
        assert_eq!(heard(), 1);
        let _ = unsafe { UnregisterHotKey(None, 1) };
    }

    #[test]
    #[ignore = "sends input to the desktop"]
    fn hooks_stop_made_up_input() {
        static SEEN: Mutex<Vec<(u32, u32)>> = Mutex::new(Vec::new());
        // Hooked first, so Windows calls it last: it sees only what the keyboard lets through.
        unsafe extern "system" fn see_key(code: i32, wp: WPARAM, lp: LPARAM) -> LRESULT {
            unsafe {
                let k = &*(lp.0 as *const KBDLLHOOKSTRUCT);
                if k.flags.contains(LLKHF_INJECTED) {
                    SEEN.lock().unwrap().push((wp.0 as u32, k.vkCode));
                }
                CallNextHookEx(None, code, wp, lp)
            }
        }
        unsafe extern "system" fn see_mouse(code: i32, wp: WPARAM, lp: LPARAM) -> LRESULT {
            unsafe {
                let m = &*(lp.0 as *const MSLLHOOKSTRUCT);
                if m.flags & LLMHF_INJECTED != 0 {
                    SEEN.lock().unwrap().push((wp.0 as u32, 0));
                }
                CallNextHookEx(None, code, wp, lp)
            }
        }
        let key = |vk: VIRTUAL_KEY, flags, extra| INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: vk, dwFlags: flags, dwExtraInfo: extra, ..Default::default() } },
        };
        let mouse = |flags| INPUT { r#type: INPUT_MOUSE, Anonymous: INPUT_0 { mi: MOUSEINPUT { dwFlags: flags, ..Default::default() } } };
        let settle = |all: &[INPUT]| {
            assert_eq!(unsafe { SendInput(all, size_of::<INPUT>() as i32) }, all.len() as u32);
            let until = Instant::now() + Duration::from_millis(150);
            while Instant::now() < until {
                unsafe { MsgWaitForMultipleObjects(None, false, 10, QS_ALLINPUT) };
                pump();
            }
            std::mem::take(&mut *SEEN.lock().unwrap())
        };
        let (down, up) = (KEYBD_EVENT_FLAGS(0), KEYEVENTF_KEYUP);
        let f24 = u32::from(VK_F24.0);
        unsafe {
            let watch = [
                SetWindowsHookExW(WH_KEYBOARD_LL, Some(see_key), None, 0).unwrap(),
                SetWindowsHookExW(WH_MOUSE_LL, Some(see_mouse), None, 0).unwrap(),
            ];
            assert_eq!(settle(&[key(VK_F24, down, 0)]), [(WM_KEYDOWN, f24)]);
            let hooks = Hooks::new().unwrap();
            // Down since before: its release passes.
            assert_eq!(settle(&[key(VK_F24, up, 0)]), [(WM_KEYUP, f24)]);
            assert_eq!(settle(&[key(VK_F24, down, 0), key(VK_F24, up, 0)]), []);
            assert_eq!(settle(&[mouse(MOUSEEVENTF_RIGHTDOWN), mouse(MOUSEEVENTF_RIGHTUP)]), []);
            assert_eq!(settle(&[mouse(MOUSEEVENTF_LEFTDOWN), mouse(MOUSEEVENTF_LEFTUP)]), []);
            // Our own keys still type.
            assert_eq!(settle(&[key(VK_F24, down, OURS), key(VK_F24, up, OURS)]), [(WM_KEYDOWN, f24), (WM_KEYUP, f24)]);
            drop(hooks);
            assert_eq!(settle(&[key(VK_F24, down, 0), key(VK_F24, up, 0)]).len(), 2);
            for h in watch {
                let _ = UnhookWindowsHookEx(h);
            }
        }
    }

    #[test]
    fn two_controllers_read_as_one() {
        assert_eq!(combine(&[]), None);
        let a = Pad { buttons: XBOX, sticks: [(0.1, 0.0), (0.0, 0.0)], ..Default::default() };
        let b = Pad { buttons: XINPUT_GAMEPAD_A.0, triggers: [true, false], sticks: [(0.0, -0.9), (0.0, 0.0)] };
        let both = combine(&[a, b]).unwrap();
        assert_eq!(both.buttons, XBOX | XINPUT_GAMEPAD_A.0);
        assert_eq!(both.triggers, [true, false]);
        assert_eq!(both.sticks[0], (0.0, -0.9));
    }

    #[test]
    fn a_new_place_is_used_the_next_time_it_opens() {
        set_look(KeyboardLook { opacity: 70, size: 1.0, place: None });
        remember(KeyboardLook { opacity: 100, size: 1.3, place: Some((0.4, 0.2)) });
        assert_eq!(look(), KeyboardLook { opacity: 70, size: 1.3, place: Some((0.4, 0.2)) });
        assert_eq!(take_moved(), Some(look()));
        assert_eq!(take_moved(), None);
    }
}
