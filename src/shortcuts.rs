//! Your own shortcuts: the Xbox button held with another one opens a program or does something.
//! The controller is read directly, so changing them never touches Steam.
use crate::engine::{Cmd, Press};
use crate::i18n::{t, tf};
use crate::{ending, keyboard, note, sys};
use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::mpsc::Sender;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::Shutdown::LockWorkStation;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Input::XboxController::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{HSTRING, PCWSTR, w};

/// The buttons that Steam's layouts leave free while the Xbox button is held.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Button {
    Up,
    Down,
    Left,
    Right,
    B,
    RightStick,
    LT,
}

pub const BUTTONS: [(Button, &str); 7] = [
    (Button::Up, crate::tn!("D-pad up")),
    (Button::Down, crate::tn!("D-pad down")),
    (Button::Left, crate::tn!("D-pad left")),
    (Button::Right, crate::tn!("D-pad right")),
    (Button::B, "B"),
    (Button::RightStick, crate::tn!("Right stick press")),
    (Button::LT, "LT"),
];

impl Button {
    pub fn label(self) -> &'static str {
        t(BUTTONS.iter().find(|b| b.0 == self).map_or("", |b| b.1))
    }
    fn held(self, pad: &keyboard::Pad) -> bool {
        let flag = match self {
            Button::Up => XINPUT_GAMEPAD_DPAD_UP,
            Button::Down => XINPUT_GAMEPAD_DPAD_DOWN,
            Button::Left => XINPUT_GAMEPAD_DPAD_LEFT,
            Button::Right => XINPUT_GAMEPAD_DPAD_RIGHT,
            Button::B => XINPUT_GAMEPAD_B,
            Button::RightStick => XINPUT_GAMEPAD_RIGHT_THUMB,
            Button::LT => return pad.triggers[0],
        };
        pad.buttons & flag.0 != 0
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Action {
    /// A program, file, folder or link, as Windows opens it.
    Open(String),
    /// Keys pressed together, such as `Ctrl+Shift+S`.
    Keys(String),
    Do(Task),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Task {
    Screenshot,
    ShowDesktop,
    CloseWindow,
    TaskManager,
    BigPicture,
    Keyboard,
    PlayPause,
    Mute,
    Lock,
    Sleep,
}

pub const TASKS: [(Task, &str); 10] = [
    (Task::Screenshot, crate::tn!("Capture part of the screen")),
    (Task::ShowDesktop, crate::tn!("Show the desktop")),
    (Task::CloseWindow, crate::tn!("Close the window in front")),
    (Task::TaskManager, crate::tn!("Open Task Manager")),
    (Task::BigPicture, crate::tn!("Big Picture on the TV")),
    (Task::Keyboard, crate::tn!("Controller keyboard")),
    (Task::PlayPause, crate::tn!("Play or pause")),
    (Task::Mute, crate::tn!("Mute")),
    (Task::Lock, crate::tn!("Lock the PC")),
    (Task::Sleep, crate::tn!("Put the PC to sleep")),
];

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Shortcut {
    pub button: Button,
    pub name: String,
    pub action: Action,
}

impl Shortcut {
    /// Its name as shown: one of TV Mode's own actions is saved in English.
    pub fn shown(&self) -> &str {
        if matches!(self.action, Action::Do(_)) { crate::i18n::t(&self.name) } else { &self.name }
    }
}

// ---------- Watching the controller ----------

/// Nothing is read while the controller has nothing to do here.
pub static WANTED: AtomicBool = AtomicBool::new(false);

/// The button pressed between two readings while the Xbox button is held.
fn pressed(was: &keyboard::Pad, now: &keyboard::Pad) -> Option<Button> {
    if now.buttons & keyboard::XBOX == 0 {
        return None;
    }
    BUTTONS.iter().map(|b| b.0).find(|b| b.held(now) && !b.held(was))
}

/// How long the Xbox button is held by itself before the panel opens, and before Big Picture does.
const HELD: Duration = Duration::from_millis(500);
const HELD_LONG: Duration = Duration::from_secs(2);

/// Follows the Xbox button from when it goes down to when it comes up.
#[derive(Default)]
struct Hold {
    since: Option<Instant>,
    /// It has been held long enough to mean something.
    told: bool,
    /// The longer hold was told as well, or no longer counts.
    done: bool,
}

impl Hold {
    /// What happened between two readings. A button held with it from the start makes it a shortcut,
    /// and the press that turns the controller on is not a hold.
    fn step(&mut self, was: Option<&keyboard::Pad>, now: Option<&keyboard::Pad>, at: Instant) -> Option<Cmd> {
        let down = |p: &keyboard::Pad| p.buttons & keyboard::XBOX != 0;
        let Some(pad) = now.filter(|p| down(p)) else {
            let told = std::mem::take(self).told;
            return told.then_some(if now.is_some() { Cmd::LetGo } else { Cmd::Lost });
        };
        let others = pad.buttons & !keyboard::XBOX != 0 || pad.triggers != [false; 2];
        if was.is_some_and(|w| !down(w)) {
            *self = Hold { since: (!others).then_some(at), ..Hold::default() };
        }
        let since = self.since?;
        if !self.told {
            if others {
                self.since = None;
            } else if at.duration_since(since) >= HELD {
                self.told = true;
                return Some(Cmd::Held);
            }
            return None;
        }
        self.done |= others;
        let went = |b: XINPUT_GAMEPAD_BUTTON_FLAGS| pad.buttons & b.0 != 0 && was.is_some_and(|w| w.buttons & b.0 == 0);
        if went(XINPUT_GAMEPAD_A) {
            return Some(Cmd::Pressed(Press::A));
        }
        if went(XINPUT_GAMEPAD_X) {
            return Some(Cmd::Pressed(Press::X));
        }
        if !self.done && at.duration_since(since) >= HELD_LONG {
            self.done = true;
            return Some(Cmd::HeldLong);
        }
        None
    }
}

pub fn watch(tx: Sender<Cmd>) {
    std::thread::spawn(move || {
        let mut was: Option<keyboard::Pad> = None;
        let mut hold = Hold::default();
        loop {
            // The keyboard and the question at the end have the controller to themselves.
            let busy = keyboard::is_open() || ending::is_open();
            let now = if WANTED.load(SeqCst) { keyboard::read_pad() } else { None };
            let held = if busy {
                std::mem::take(&mut hold).told.then_some(Cmd::Lost)
            } else {
                hold.step(was.as_ref(), now.as_ref(), Instant::now())
            };
            let own = match (&was, &now) {
                (Some(was), Some(now)) if !busy => pressed(was, now).map(Cmd::Run),
                _ => None,
            };
            for cmd in [held, own].into_iter().flatten() {
                if tx.send(cmd).is_err() {
                    return;
                }
            }
            // Asking for a controller that is not there is slow, so ask less often.
            std::thread::sleep(Duration::from_millis(if now.is_some() { 12 } else { 1000 }));
            was = now;
        }
    });
}

// ---------- Doing it ----------

/// Runs a shortcut. `BigPicture` and `Keyboard` belong to the engine.
pub fn run(s: &Shortcut) {
    match &s.action {
        Action::Open(target) => {
            note::show(tf("Opening {name}", &[("name", &s.name)]));
            open(target.clone(), s.name.clone());
        }
        Action::Keys(keys) => match parse_keys(keys) {
            Some(k) => press(&k),
            None => note::show(t("These keys are not valid").into()),
        },
        Action::Do(task) => unsafe {
            match task {
                Task::Screenshot => open("ms-screenclip:".into(), t("the capture tool").into()),
                Task::ShowDesktop => press(&[VK_LWIN, VIRTUAL_KEY(b'D' as u16)]),
                Task::CloseWindow => {
                    let h = GetForegroundWindow();
                    if !h.is_invalid() && sys::big_picture() != Some(h) && h != GetShellWindow() {
                        let _ = PostMessageW(Some(h), WM_SYSCOMMAND, WPARAM(SC_CLOSE as usize), LPARAM(0));
                    }
                }
                Task::TaskManager => open("taskmgr.exe".into(), t("Task Manager").into()),
                Task::PlayPause => press(&[VK_MEDIA_PLAY_PAUSE]),
                Task::Mute => press(&[VK_VOLUME_MUTE]),
                Task::Lock => {
                    let _ = LockWorkStation();
                }
                Task::Sleep => {
                    sys::sleep();
                }
                Task::BigPicture | Task::Keyboard => {}
            }
        },
    }
}

pub fn open(target: String, name: String) {
    std::thread::spawn(move || unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        sys::may_take_the_front();
        let file = HSTRING::from(target.as_str());
        // Some programs look for their files in the folder they start in.
        let folder = std::path::Path::new(&target).parent().filter(|p| p.is_absolute()).map(|p| HSTRING::from(p.as_os_str()));
        let folder = folder.as_ref().map_or(PCWSTR::null(), |f| PCWSTR(f.as_ptr()));
        let rc = ShellExecuteW(None, w!("open"), PCWSTR(file.as_ptr()), None, folder, SW_SHOWNORMAL);
        // 5: the person said no to the administrator question.
        if rc.0 as isize <= 32 && rc.0 as isize != 5 {
            note::show(tf("Could not open {name}", &[("name", &name)]));
        }
    });
}

fn press(keys: &[VIRTUAL_KEY]) {
    let input = |vk: VIRTUAL_KEY, up: bool| {
        let extended = [
            VK_LWIN, VK_LEFT, VK_RIGHT, VK_UP, VK_DOWN, VK_HOME, VK_END, VK_PRIOR, VK_NEXT, VK_INSERT, VK_DELETE, VK_SNAPSHOT,
            VK_MEDIA_PLAY_PAUSE, VK_VOLUME_MUTE,
        ]
        .contains(&vk);
        let mut flags = if up { KEYEVENTF_KEYUP } else { KEYBD_EVENT_FLAGS(0) };
        if extended {
            flags |= KEYEVENTF_EXTENDEDKEY;
        }
        let scan = unsafe { MapVirtualKeyW(vk.0 as u32, MAPVK_VK_TO_VSC) } as u16;
        INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: vk, wScan: scan, dwFlags: flags, ..Default::default() } } }
    };
    let all: Vec<INPUT> = keys.iter().map(|k| input(*k, false)).chain(keys.iter().rev().map(|k| input(*k, true))).collect();
    unsafe { SendInput(&all, size_of::<INPUT>() as i32) };
}

/// `Ctrl+Shift+S` as keys: any number of Ctrl, Alt, Shift and Win, then one other key.
pub fn parse_keys(text: &str) -> Option<Vec<VIRTUAL_KEY>> {
    let parts: Vec<String> = text.split('+').map(|p| p.trim().to_uppercase()).collect();
    let (last, held) = parts.split_last()?;
    let mut keys = Vec::new();
    for h in held {
        let k = match h.as_str() {
            "CTRL" | "CONTROL" => VK_CONTROL,
            "ALT" => VK_MENU,
            "SHIFT" => VK_SHIFT,
            "WIN" | "WINDOWS" => VK_LWIN,
            _ => return None,
        };
        if !keys.contains(&k) {
            keys.push(k);
        }
    }
    let named = match last.as_str() {
        "ENTER" => VK_RETURN,
        "ESC" | "ESCAPE" => VK_ESCAPE,
        "TAB" => VK_TAB,
        "SPACE" => VK_SPACE,
        "BACKSPACE" => VK_BACK,
        "DELETE" | "DEL" => VK_DELETE,
        "INSERT" | "INS" => VK_INSERT,
        "HOME" => VK_HOME,
        "END" => VK_END,
        "PAGEUP" => VK_PRIOR,
        "PAGEDOWN" => VK_NEXT,
        "UP" => VK_UP,
        "DOWN" => VK_DOWN,
        "LEFT" => VK_LEFT,
        "RIGHT" => VK_RIGHT,
        "PRINTSCREEN" | "PRTSC" => VK_SNAPSHOT,
        "WIN" | "WINDOWS" => VK_LWIN,
        other => match other.as_bytes() {
            [c] if c.is_ascii_alphanumeric() => VIRTUAL_KEY(*c as u16),
            [b'F', n @ ..] => {
                let n: u16 = std::str::from_utf8(n).ok()?.parse().ok()?;
                (1..=24).contains(&n).then(|| VIRTUAL_KEY(VK_F1.0 + n - 1))?
            }
            _ => return None,
        },
    };
    keys.push(named);
    Some(keys)
}

/// What a typed or picked path or link opens, and a short name for it.
pub fn target(text: &str) -> Option<(String, String)> {
    let text = text.trim().trim_matches('"');
    let path = std::path::Path::new(text);
    if path.is_absolute() {
        let name = path.file_stem().unwrap_or(path.as_os_str()).to_string_lossy().into_owned();
        return path.exists().then(|| (text.to_string(), name));
    }
    let full = if text.starts_with("www.") { format!("https://{text}") } else { text.to_string() };
    let (scheme, rest) = full.split_once("://")?;
    if scheme.is_empty() || rest.is_empty() || !scheme.chars().all(|c| c.is_ascii_alphanumeric()) || full.contains(char::is_whitespace) {
        return None;
    }
    let name = if scheme.starts_with("http") { rest.split('/').next()?.trim_start_matches("www.").to_string() } else { full.clone() };
    Some((full, name))
}

// ---------- Choosing a program ----------

/// Everything in the Start menu, as (name, what to open). Store apps included.
pub fn programs() -> Vec<(String, String)> {
    let read = || -> windows::core::Result<Vec<(String, String)>> {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            let apps: IShellItem = SHGetKnownFolderItem(&FOLDERID_AppsFolder, KF_FLAG_DEFAULT, None)?;
            let items: IEnumShellItems = apps.BindToHandler(None, &BHID_EnumItems)?;
            let mut out = Vec::new();
            loop {
                let mut next = [None];
                let mut n = 0;
                if items.Next(&mut next, Some(&mut n)).is_err() || n == 0 {
                    break;
                }
                let Some(i) = next[0].take() else { break };
                let text = |kind| -> windows::core::Result<String> {
                    let p = i.GetDisplayName(kind)?;
                    let s = p.to_string().unwrap_or_default();
                    CoTaskMemFree(Some(p.0 as *const _));
                    Ok(s)
                };
                if let (Ok(name), Ok(id)) = (text(SIGDN_NORMALDISPLAY), text(SIGDN_PARENTRELATIVEPARSING)) {
                    out.push((name, format!("shell:AppsFolder\\{id}")));
                }
            }
            Ok(out)
        }
    };
    let mut all = read().unwrap_or_default();
    all.sort_by_key(|p| p.0.to_lowercase());
    all.dedup();
    all
}

/// Windows' own window for choosing a file.
pub fn pick_file() -> Option<String> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let d: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_ALL).ok()?;
        // Keep a chosen shortcut file as it is: it may carry options the program needs.
        d.SetOptions(d.GetOptions().ok()? | FOS_NODEREFERENCELINKS).ok()?;
        d.Show(Some(GetForegroundWindow())).ok()?;
        let p = d.GetResult().ok()?.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let s = p.to_string().ok();
        CoTaskMemFree(Some(p.0 as *const _));
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_new_press_with_the_xbox_button_counts() {
        let pad = |buttons: u16| keyboard::Pad { buttons, ..Default::default() };
        let (x, up) = (keyboard::XBOX, XINPUT_GAMEPAD_DPAD_UP.0);
        assert_eq!(pressed(&pad(x), &pad(x | up)), Some(Button::Up));
        assert_eq!(pressed(&pad(x | up), &pad(x | up)), None);
        assert_eq!(pressed(&pad(0), &pad(up)), None);
        // The other button first, then Xbox: not a shortcut.
        assert_eq!(pressed(&pad(up), &pad(x | up)), None);
        let lt = keyboard::Pad { buttons: x, triggers: [true, false], ..Default::default() };
        assert_eq!(pressed(&pad(x), &lt), Some(Button::LT));
    }

    #[test]
    fn the_xbox_button_by_itself_is_a_hold() {
        // Each step: milliseconds, buttons (None: the controller is gone), and what comes out.
        let run = |first: Option<u16>, steps: &[(u64, Option<u16>, &str)]| {
            let pad = |b: Option<u16>| b.map(|buttons| keyboard::Pad { buttons, ..Default::default() });
            let (start, mut hold, mut was) = (Instant::now(), Hold::default(), pad(first));
            for (ms, buttons, want) in steps {
                let now = pad(*buttons);
                let got = match hold.step(was.as_ref(), now.as_ref(), start + Duration::from_millis(*ms)) {
                    None => "",
                    Some(Cmd::Held) => "held",
                    Some(Cmd::HeldLong) => "long",
                    Some(Cmd::Pressed(Press::A)) => "A",
                    Some(Cmd::Pressed(Press::X)) => "X",
                    Some(Cmd::LetGo) => "go",
                    Some(Cmd::Lost) => "lost",
                    _ => "?",
                };
                assert_eq!(got, *want, "at {ms} in {steps:?}");
                was = now;
            }
        };
        let (no, x) = (Some(0), Some(keyboard::XBOX));
        let (a, xx) = (Some(keyboard::XBOX | XINPUT_GAMEPAD_A.0), Some(keyboard::XBOX | XINPUT_GAMEPAD_X.0));
        run(no, &[(0, x, ""), (400, x, ""), (500, x, "held"), (900, x, ""), (2000, x, "long"), (2500, x, ""), (2600, no, "go")]);
        // A short press is Steam's.
        run(no, &[(0, x, ""), (300, no, ""), (900, no, "")]);
        // A shortcut is not a hold.
        run(no, &[(0, x, ""), (200, a, ""), (300, x, ""), (900, x, ""), (1000, no, "")]);
        // In the panel, A and X move the cables, and the long hold no longer counts.
        run(no, &[(0, x, ""), (500, x, "held"), (600, a, "A"), (650, a, ""), (700, x, ""), (800, xx, "X"), (2500, x, ""), (2600, no, "go")]);
        run(no, &[(0, x, ""), (500, x, "held"), (900, None, "lost"), (1000, x, ""), (2000, x, "")]);
        // The press that turns the controller on.
        run(None, &[(100, x, ""), (3000, x, ""), (3100, no, "")]);
    }

    #[test]
    fn keys_are_read_or_refused() {
        assert_eq!(parse_keys("ctrl + Shift+s"), Some(vec![VK_CONTROL, VK_SHIFT, VIRTUAL_KEY(b'S' as u16)]));
        assert_eq!(parse_keys("F12"), Some(vec![VK_F12]));
        assert_eq!(parse_keys("Win"), Some(vec![VK_LWIN]));
        for bad in ["", "Ctrl+", "S+Ctrl", "F25", "Ctrl+Banana", "é"] {
            assert_eq!(parse_keys(bad), None, "{bad}");
        }
    }

    #[test]
    fn links_and_paths_get_a_name() {
        assert_eq!(target("www.youtube.com/tv"), Some(("https://www.youtube.com/tv".into(), "youtube.com".into())));
        assert_eq!(target("steam://rungameid/620").unwrap().0, "steam://rungameid/620");
        assert_eq!(target("\"C:\\Windows\\notepad.exe\""), Some(("C:\\Windows\\notepad.exe".into(), "notepad".into())));
        for bad in ["", "notepad", "C:\\nothing here.exe", "http://", "://x"] {
            assert_eq!(target(bad), None, "{bad}");
        }
    }

    #[test]
    fn the_start_menu_is_listed() {
        let all = programs();
        assert!(all.len() > 5, "{}", all.len());
        assert!(all.iter().all(|p| !p.0.is_empty() && p.1.starts_with("shell:AppsFolder\\")));
    }
}
