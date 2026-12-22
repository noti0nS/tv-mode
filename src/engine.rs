//! The background half: one thread that watches for Big Picture and does the switching.
use crate::config::{self, BEFORE, Before, Config, KeyboardLook, SETTINGS, Sound};
use crate::shortcuts::{self, Action, Button, Task};
use crate::steam;
use crate::sys::{self, Screen};
use crate::update::{self, Release, Update};
use std::path::PathBuf;
use std::sync::atomic::Ordering::SeqCst;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, TryRecvError};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub enum Cmd {
    Configure(Config),
    Start,
    /// Close Big Picture. Things go back as when it is closed by hand.
    Close,
    SwitchSound,
    /// Send the sound to the TV or the headset now.
    Sound(Sound),
    SwitchDesktop,
    Keyboard,
    StartWithWindows(bool),
    /// Look at Steam's controller layout again now.
    CheckLayout,
    /// Look for a newer TV Mode now.
    CheckUpdate,
    /// Install the newer TV Mode that was found, and open its window.
    Update,
    /// One of your own shortcuts.
    Run(Button),
    Quit,
}

/// What the window shows.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Snapshot {
    pub screens: Vec<Screen>,
    pub outputs: Vec<String>,
    pub output: Option<String>,
    /// Big Picture is open, on this screen.
    pub big_picture: Option<String>,
    /// We moved it, and will put things back.
    pub active: bool,
    pub starts_with_windows: bool,
    pub shortcuts_taken: bool,
    /// TV Mode's controller layout in Steam.
    pub layout: steam::Layout,
    pub update: Update,
    pub problem: Option<String>,
}

pub enum Out {
    Config(Config),
    Snapshot(Snapshot),
    Toast(String),
    Quit,
}

/// How long Big Picture has to be gone before it counts as closed.
const GONE: Duration = Duration::from_secs(5);
/// How often Steam's controller layout is looked at, in case Steam or a person changed it.
const LAYOUT_EVERY: Duration = Duration::from_secs(5);
/// How often GitHub is asked for a newer release.
const UPDATE_EVERY: Duration = Duration::from_secs(6 * 60 * 60);
/// How long Steam gets to open it after we ask.
const OPENING: Duration = Duration::from_secs(60);
pub const TV_MISSING: &str = "The TV was not found. Switch it on and check the HDMI cable.";
const KEY_START: i32 = 1;
const KEY_SOUND: i32 = 2;
const KEY_DESKTOP: i32 = 3;
const KEY_KEYBOARD: i32 = 4;

type Places = Vec<(String, i32, i32)>;

fn places(screens: &[Screen]) -> Places {
    screens.iter().map(|s| (s.id.clone(), s.x, s.y)).collect()
}

/// The screens as they are when Big Picture is closed. Steam makes its own chosen screen the main
/// one shortly before its window appears, so the layout at that moment is not the one to go back to.
#[derive(Default)]
struct Resting {
    seen: Option<(Places, Instant)>,
    kept: Option<Places>,
}

impl Resting {
    /// How long a layout has to last before it counts.
    const SETTLE: Duration = Duration::from_secs(8);

    fn see(&mut self, now: Places, at: Instant) {
        match &self.seen {
            Some((p, since)) if *p == now => {
                if at.duration_since(*since) >= Self::SETTLE {
                    self.kept = Some(now);
                }
            }
            _ => self.seen = Some((now, at)),
        }
    }

    /// What to go back to. Empty leaves the screens to Steam: the TV is already the main screen
    /// and we never saw what came before.
    fn before(&self, now: &Places, tv: &str) -> Places {
        let same_set = |k: &&Places| k.len() == now.len() && k.iter().all(|a| now.iter().any(|b| a.0 == b.0));
        match self.kept.as_ref().filter(same_set) {
            Some(k) => k.clone(),
            None if now.iter().any(|s| s.0 == tv && s.1 == 0 && s.2 == 0) => Vec::new(),
            None => now.clone(),
        }
    }
}

/// A newer release being downloaded.
struct Getting {
    rx: Receiver<Result<PathBuf, String>>,
    release: Release,
    /// Started by itself: it waits for a quiet moment.
    quiet: bool,
    ready: Option<PathBuf>,
}

struct Engine<F: Fn(Out)> {
    cfg: Config,
    snap: Snapshot,
    sent: Option<Snapshot>,
    out: F,
    /// Whether the window is on screen. Minimized counts.
    shown: Box<dyn Fn() -> bool>,
    was_open: bool,
    resting: Resting,
    last_seen: Option<Instant>,
    /// We asked Steam to open Big Picture: act on it even when watching is off.
    asked: Option<Instant>,
    layout_seen: Option<Instant>,
    update_seen: Option<Instant>,
    checking: Option<Receiver<Result<Option<Release>, String>>>,
    getting: Option<Getting>,
    quit: bool,
}

pub fn run(rx: Receiver<Cmd>, out: impl Fn(Out), shown: impl Fn() -> bool + 'static) {
    sys::init_com();
    let saved: Option<Config> = config::load(SETTINGS);
    let first_run = saved.is_none();
    let mut e = Engine {
        cfg: saved.unwrap_or_default(),
        snap: Snapshot { starts_with_windows: sys::starts_with_windows(), ..Default::default() },
        sent: None,
        out,
        shown: Box::new(shown),
        was_open: false,
        resting: Resting::default(),
        last_seen: None,
        asked: None,
        layout_seen: None,
        update_seen: None,
        checking: None,
        getting: None,
        quit: false,
    };
    e.read();
    if first_run {
        e.guess();
    }
    (e.out)(Out::Config(e.cfg.clone()));
    shortcuts::WANTED.store(!e.cfg.shortcuts.is_empty(), SeqCst);
    crate::keyboard::set_look(e.cfg.keyboard);

    let mut free = claim_keys([false; 4]);
    e.snap.shortcuts_taken = free.contains(&false);

    // A Big Picture that was open before us is left alone, unless we were mid-session.
    e.was_open = e.snap.big_picture.is_some();
    if config::load::<Before>(BEFORE).is_some() {
        e.snap.active = true;
        e.last_seen = Some(Instant::now());
    }
    e.publish();

    let mut next = Instant::now();
    loop {
        match rx.recv_timeout(Duration::from_millis(100)) {
            Ok(Cmd::Quit) | Err(RecvTimeoutError::Disconnected) => break,
            Ok(cmd) => e.handle(cmd),
            Err(RecvTimeoutError::Timeout) => {}
        }
        if e.quit {
            break;
        }
        // Moved or resized with the controller: keep it, and show it in the window.
        if let Some(look) = crate::keyboard::take_moved() {
            e.cfg.keyboard = KeyboardLook { opacity: e.cfg.keyboard.opacity, ..look };
            let r = config::save(SETTINGS, &e.cfg);
            e.keep(r);
            (e.out)(Out::Config(e.cfg.clone()));
        }
        let mut m = MSG::default();
        while unsafe { PeekMessageW(&mut m, None, WM_HOTKEY, WM_HOTKEY, PM_REMOVE) }.as_bool() {
            e.handle(match m.wParam.0 as i32 {
                KEY_START => Cmd::Start,
                KEY_SOUND => Cmd::SwitchSound,
                KEY_DESKTOP => Cmd::SwitchDesktop,
                _ => Cmd::Keyboard,
            });
        }
        if Instant::now() >= next {
            e.tick();
            if e.snap.shortcuts_taken {
                free = claim_keys(free);
                e.snap.shortcuts_taken = free.contains(&false);
            }
            next = Instant::now() + Duration::from_millis(750);
        }
        e.publish();
    }
    if e.snap.active {
        e.put_back();
    }
    (e.out)(Out::Quit);
}

/// Claims the shortcuts not yet ours, and says which are. Another program may let go of one later.
fn claim_keys(mut ours: [bool; 4]) -> [bool; 4] {
    for (i, (id, key)) in [(KEY_START, VK_F7), (KEY_SOUND, VK_F8), (KEY_DESKTOP, VK_F6), (KEY_KEYBOARD, VK_F5)].into_iter().enumerate() {
        ours[i] = ours[i] || unsafe { RegisterHotKey(None, id, MOD_CONTROL | MOD_ALT | MOD_NOREPEAT, key.0 as u32) }.is_ok();
    }
    ours
}

impl<F: Fn(Out)> Engine<F> {
    fn publish(&mut self) {
        if self.sent.as_ref() != Some(&self.snap) {
            self.sent = Some(self.snap.clone());
            (self.out)(Out::Snapshot(self.snap.clone()));
        }
    }

    fn read(&mut self) -> Option<HWND> {
        if let Ok(s) = sys::screens() {
            self.snap.screens = s;
        }
        if let Ok(o) = sys::outputs() {
            let current = sys::default_output();
            self.snap.output = o.iter().find(|(_, id)| Some(id) == current.as_ref()).map(|(n, _)| n.clone());
            self.snap.outputs = o.into_iter().map(|(n, _)| n).collect();
        }
        let h = sys::big_picture();
        self.snap.big_picture = match h {
            // Minimized, it has no place on a screen: keep the one it came from.
            Some(h) if sys::minimized(h) => Some(self.snap.big_picture.take().unwrap_or_default()),
            h => h.map(|h| sys::screen_of(h, &self.snap.screens).map(|s| s.id.clone()).unwrap_or_default()),
        };
        h
    }

    /// First run: pick the likely TV and headset, so there is nothing to set up.
    fn guess(&mut self) {
        if let Some(tv) = self.snap.screens.iter().find(|s| s.name.to_lowercase().contains("tv")) {
            self.cfg.tv = tv.id.clone();
            if let Some(o) = self.snap.outputs.iter().find(|o| o.starts_with(&tv.name)) {
                self.cfg.tv_audio = o.clone();
            }
        }
        let of_a_screen = |o: &str| self.snap.screens.iter().any(|s| o.starts_with(&s.name));
        let usable = |o: &&String| !of_a_screen(o) && !o.contains("Steam Streaming");
        let current = self.snap.output.iter().find(usable);
        if let Some(o) = current.or_else(|| self.snap.outputs.iter().find(usable)) {
            self.cfg.headset_audio = o.clone();
        }
        self.keep(config::save(SETTINGS, &self.cfg));
    }

    fn keep(&mut self, r: Result<(), String>) {
        self.snap.problem = r.err();
    }

    fn handle(&mut self, cmd: Cmd) {
        match cmd {
            Cmd::Configure(c) => {
                self.cfg = c;
                shortcuts::WANTED.store(!self.cfg.shortcuts.is_empty(), SeqCst);
                crate::keyboard::set_look(self.cfg.keyboard);
                let r = config::save(SETTINGS, &self.cfg);
                self.keep(r);
            }
            Cmd::StartWithWindows(on) => {
                let r = sys::set_starts_with_windows(on);
                self.keep(r);
                self.snap.starts_with_windows = sys::starts_with_windows();
            }
            Cmd::SwitchSound => {
                let to = if self.snap.output.as_ref() == Some(&self.cfg.tv_audio) { Sound::Headset } else { Sound::Tv };
                self.send_sound(to);
            }
            Cmd::Sound(to) => self.send_sound(to),
            Cmd::Close => sys::close_big_picture(),
            Cmd::Start => {
                if let Some(h) = self.read() {
                    if sys::minimized(h) {
                        sys::bring_back(h);
                        std::thread::sleep(Duration::from_millis(400));
                    }
                    let r = self.begin(h);
                    self.keep(r);
                } else {
                    self.snap.problem = None;
                    self.asked = Some(Instant::now());
                    sys::open_big_picture();
                }
            }
            Cmd::SwitchDesktop => match sys::big_picture() {
                Some(h) => sys::switch_desktop(h),
                None => (self.out)(Out::Toast("Big Picture is not open".into())),
            },
            Cmd::Keyboard => crate::keyboard::toggle(),
            Cmd::CheckLayout => self.layout_seen = None,
            Cmd::CheckUpdate => self.update_seen = None,
            Cmd::Update => match self.snap.update.clone() {
                Update::New(r) | Update::Failed(_, Some(r)) => self.get(r, false),
                _ => {}
            },
            Cmd::Run(button) => {
                let Some(s) = self.cfg.shortcuts.iter().find(|s| s.button == button).cloned() else { return };
                match s.action {
                    Action::Do(Task::BigPicture) => self.handle(Cmd::Start),
                    Action::Do(Task::Keyboard) => self.handle(Cmd::Keyboard),
                    _ => shortcuts::run(&s),
                }
            }
            Cmd::Quit => {}
        }
    }

    fn send_sound(&mut self, to: Sound) {
        let r = self.set_sound(to);
        if r.is_ok() {
            (self.out)(Out::Toast(if to == Sound::Tv { "Sound on the TV" } else { "Sound on the headset" }.into()));
        }
        self.keep(r);
        self.read();
    }

    /// Nothing would be lost by TV Mode closing for a moment.
    fn idle(&self) -> bool {
        !self.snap.active && self.snap.big_picture.is_none() && !crate::keyboard::is_open()
    }

    fn get(&mut self, r: Release, quiet: bool) {
        if self.getting.is_some() || !update::installable() {
            return;
        }
        let (tx, rx) = mpsc::channel();
        self.snap.update = Update::Getting(r.version.clone());
        let for_thread = r.clone();
        std::thread::spawn(move || {
            let _ = tx.send(update::fetch(&for_thread));
        });
        self.getting = Some(Getting { rx, release: r, quiet, ready: None });
    }

    fn updates(&mut self) {
        if self.checking.is_none() && self.getting.is_none() && self.update_seen.is_none_or(|t| t.elapsed() >= UPDATE_EVERY) {
            self.update_seen = Some(Instant::now());
            self.snap.update = Update::Checking;
            let (tx, rx) = mpsc::channel();
            std::thread::spawn(move || {
                let _ = tx.send(update::check());
            });
            self.checking = Some(rx);
        }
        if let Some(rx) = &self.checking {
            match rx.try_recv() {
                Err(TryRecvError::Empty) => {}
                r => {
                    self.checking = None;
                    self.snap.update = match r {
                        Ok(Ok(Some(r))) => Update::New(r),
                        Ok(Ok(None)) => Update::Current,
                        Ok(Err(e)) => Update::Failed(e, None),
                        Err(_) => Update::Unknown,
                    };
                }
            }
        }
        if let Update::New(r) = &self.snap.update
            && self.cfg.auto_update
            && self.idle()
        {
            let r = r.clone();
            self.get(r, true);
        }
        let Some(g) = &mut self.getting else { return };
        match g.rx.try_recv() {
            Err(TryRecvError::Empty) => {}
            Ok(Ok(pkg)) => g.ready = Some(pkg),
            r => {
                let why = match r {
                    Ok(Err(e)) => e,
                    _ => "The download stopped.".into(),
                };
                // Can be tried again by hand; by itself, it waits for the next check.
                self.snap.update = Update::Failed(why, Some(g.release.clone()));
                self.getting = None;
                return;
            }
        }
        // By itself, it waits for Big Picture and the keyboard to close.
        let quiet = g.quiet;
        if g.ready.is_none() || (quiet && !self.idle()) {
            return;
        }
        let g = self.getting.take().unwrap();
        // The new copy opens the way this one is: with its window, or only beside the clock.
        match update::install(g.ready.as_deref().unwrap(), quiet && !(self.shown)()) {
            Ok(()) => {
                (self.out)(Out::Toast(format!("Updating TV Mode to {}", g.release.version)));
                self.quit = true;
            }
            Err(e) => self.snap.update = Update::Failed(e, Some(g.release)),
        }
    }

    fn tick(&mut self) {
        self.updates();
        if self.layout_seen.is_none_or(|t| t.elapsed() >= LAYOUT_EVERY) {
            self.snap.layout = steam::layout();
            self.layout_seen = Some(Instant::now());
        }
        let h = self.read();
        let open = h.is_some();
        if let Some(h) = h {
            self.last_seen = Some(Instant::now());
            let asked = self.asked.take().is_some();
            if !self.was_open && !self.snap.active && (self.cfg.watch || asked) {
                // Let Steam finish sizing its window first.
                std::thread::sleep(Duration::from_millis(800));
                let r = self.begin(h);
                self.keep(r);
            }
        } else {
            if self.asked.is_some_and(|t| t.elapsed() > OPENING) {
                self.asked = None;
                self.snap.problem = Some("Steam did not open Big Picture. Check that Steam is running and signed in.".into());
            }
            if self.snap.active && self.last_seen.is_none_or(|t| t.elapsed() > GONE) {
                self.put_back();
            }
            if !self.snap.active {
                self.resting.see(places(&self.snap.screens), Instant::now());
            }
        }
        self.was_open = open;
    }

    fn set_sound(&self, to: Sound) -> Result<(), String> {
        let name = match to {
            Sound::Tv => &self.cfg.tv_audio,
            Sound::Headset => &self.cfg.headset_audio,
            Sound::Leave => return Ok(()),
        };
        if name.is_empty() {
            return Err("Choose the TV and headset sound in Settings first.".into());
        }
        let outputs = sys::outputs()?;
        let id = sys::output_id(&outputs, name)
            .ok_or_else(|| format!("{} is not connected. Switch it on and try again.", short(name)))?;
        sys::set_default_output(id)
    }

    fn begin(&mut self, h: HWND) -> Result<(), String> {
        if self.cfg.tv.is_empty() {
            return Err("Choose which screen is your TV first.".into());
        }
        let mut screens = sys::screens()?;
        if !screens.iter().any(|s| s.id == self.cfg.tv) {
            sys::extend();
            std::thread::sleep(Duration::from_secs(3));
            screens = sys::screens()?;
        }
        let to = sys::with_main(&screens, &self.cfg.tv)
            .ok_or(TV_MISSING)?;
        if !self.snap.active && self.cfg.restore {
            let before = Before {
                audio: sys::default_output(),
                screens: self.resting.before(&places(&screens), &self.cfg.tv),
            };
            config::save(BEFORE, &before)?;
        }
        self.snap.active = true;
        self.last_seen = Some(Instant::now());
        if self.cfg.make_main {
            sys::arrange(&to)?;
            std::thread::sleep(Duration::from_millis(1200));
        }
        // The window may have been replaced while the screens changed.
        let h = sys::big_picture().unwrap_or(h);
        if let Some(tv) = sys::screens()?.iter().find(|s| s.id == self.cfg.tv) {
            sys::move_to(h, tv);
        }
        self.read();
        // Last, so a headset that is off does not stop the picture from moving.
        self.set_sound(self.cfg.sound)?;
        self.read();
        Ok(())
    }

    fn put_back(&mut self) {
        self.snap.active = false;
        let Some(before) = config::load::<Before>(BEFORE) else { return };
        let mut r = sys::arrange(&before.screens);
        if let Some(id) = before.audio
            && sys::outputs().is_ok_and(|o| o.iter().any(|(_, i)| *i == id))
        {
            r = r.and(sys::set_default_output(&id));
        }
        config::remove(BEFORE);
        self.keep(r);
        self.read();
    }
}

/// "Speakers (JBL Quantum 360 Wireless Game)" reads better as "JBL Quantum 360 Wireless Game".
pub fn short(name: &str) -> &str {
    match name.split_once(" (") {
        Some(("Speakers" | "Headphones" | "Headset Earphone" | "Alto-falantes" | "Fones de ouvido", rest)) => rest.trim_end_matches(')'),
        Some((name, _)) => name,
        None => name,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(monitor: i32, tv: i32) -> Places {
        vec![("MON".into(), monitor, 0), ("TV".into(), tv, 0)]
    }

    #[test]
    fn goes_back_to_the_layout_from_before_steam_changed_it() {
        let (t, mut r) = (Instant::now(), Resting::default());
        let (normal, steams) = (at(0, 1920), at(-1920, 0));
        r.see(normal.clone(), t);
        r.see(normal.clone(), t + Duration::from_secs(9));
        r.see(steams.clone(), t + Duration::from_secs(10));
        r.see(steams.clone(), t + Duration::from_secs(12));
        assert_eq!(r.before(&steams, "TV"), normal);
    }

    #[test]
    fn leaves_the_screens_to_steam_when_the_normal_layout_is_unknown() {
        let r = Resting::default();
        assert!(r.before(&at(-1920, 0), "TV").is_empty());
        assert_eq!(r.before(&at(0, 1920), "TV"), at(0, 1920));
    }
}
