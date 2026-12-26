//! The background half: one thread that watches for Big Picture and does the switching.
use crate::config::{self, BEFORE, Before, BeforeGame, Config, Ending, GameSetup, KeyboardLook, LATER, Mode, SETTINGS, Sound};
use crate::games::{self, Game};
use crate::i18n::{t, tf};
use crate::note::{Icon, Note};
use crate::shortcuts::{self, Action, Button, Task};
use crate::steam;
use crate::sys::{self, Screen};
use crate::update::{self, Release, Update};
use crate::{battery, cover, keyboard, menu, mixer, overlay};
use std::path::PathBuf;
use std::sync::atomic::Ordering::SeqCst;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, TryRecvError};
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
    /// Look for a newer Bigger Picture now.
    CheckUpdate,
    /// Install the newer Bigger Picture that was found, and open its window.
    Update,
    /// Xbox + B or one of your own shortcuts, read from the controller.
    Run(Button),
    /// The same, sent by Steam as keys. In Big Picture, Steam hides the buttons from others.
    Sent(Button),
    /// Chosen in the menu.
    Go(Place),
    /// The Xbox button is held by itself, and then for longer.
    Held,
    HeldLong,
    LetGo,
    /// The controller went away with the button held.
    Lost,
    /// Do not wait for the TV: Big Picture stays where it is.
    StayHere,
    /// Stop opening Big Picture.
    Cancel,
    End(End),
    /// Look at the installed games again.
    Games,
    Quit,
}

/// How a session ends.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum End {
    Desk,
    Sleep,
    TurnOff,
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
    /// Big Picture is open, and moves when the TV answers.
    pub waiting: bool,
    /// The game that is running.
    pub game: Option<String>,
    /// The installed games: Steam's number and the name.
    pub games: Vec<(u32, String)>,
    /// What the TV can show, and whether it has HDR. Known while it is on.
    pub tv_modes: Vec<Mode>,
    pub tv_hdr: bool,
    pub starts_with_windows: bool,
    pub shortcuts_taken: bool,
    /// Bigger Picture's controller layout in Steam.
    pub layout: steam::Layout,
    pub update: Update,
    pub problem: Option<String>,
}

pub enum Out {
    Config(Config),
    Snapshot(Snapshot),
    Toast(Note),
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
/// How long a TV that is off is waited for.
const WAITING: Duration = Duration::from_secs(120);
/// How long Steam gets to close Big Picture at the end.
const CLOSING: Duration = Duration::from_secs(12);
pub const TV_MISSING: &str = crate::tn!("The TV was not found. Switch it on and check the HDMI cable.");
const KEY_START: i32 = 1;
const KEY_SOUND: i32 = 2;
const KEY_DESKTOP: i32 = 3;
const KEY_KEYBOARD: i32 = 4;
/// The first of `CHORDS`; the others follow.
const KEY_CHORDS: i32 = 10;

/// What Steam sends, with Ctrl and Alt, for Xbox and each of these. Keep in step with
/// `steam/Apply-SteamLayout.ps1`.
const CHORDS: [(Button, VIRTUAL_KEY); 7] = [
    (Button::B, VK_F9),
    (Button::Up, VK_F10),
    (Button::Down, VK_F11),
    (Button::Left, VK_F12),
    (Button::Right, VK_F1),
    (Button::RightStick, VK_F2),
    (Button::LT, VK_F3),
];

/// How far apart the same press can come from the controller and from Steam.
const SAME_PRESS: Duration = Duration::from_millis(600);

/// The other half of a press that was already done.
fn twice(last: Option<(Button, bool, Instant)>, b: Button, sent: bool, at: Instant) -> bool {
    last.is_some_and(|(button, by_steam, t)| button == b && by_steam != sent && at.duration_since(t) < SAME_PRESS)
}

type Places = Vec<(String, i32, i32)>;

fn places(screens: &[Screen]) -> Places {
    screens.iter().map(|s| (s.id.clone(), s.x, s.y)).collect()
}

/// The screens as they are when Big Picture is closed. Steam makes its own chosen screen the main
/// one shortly before its window appears, so the layout at that moment is not the one to go back to.
///
/// The sound is kept the same way: Windows may move it when the screens change.
struct Resting<T> {
    /// How long something has to last before it counts.
    settle: Duration,
    seen: Option<(T, Instant)>,
    kept: Option<T>,
}

impl<T: PartialEq> Resting<T> {
    fn new(settle: u64) -> Self {
        Self { settle: Duration::from_secs(settle), seen: None, kept: None }
    }

    fn see(&mut self, now: T, at: Instant) {
        match &self.seen {
            Some((p, since)) if *p == now => {
                if at.duration_since(*since) >= self.settle {
                    self.kept = Some(now);
                }
            }
            _ => self.seen = Some((now, at)),
        }
    }
}

impl Resting<String> {
    /// The output to go back to: the one of `connected` that was in use, or else the one in use now.
    fn before(&self, now: Option<String>, connected: &[(String, String)]) -> Option<String> {
        self.kept.clone().filter(|k| connected.iter().any(|(_, id)| id == k)).or(now)
    }
}

impl Resting<Places> {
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

fn main_of(p: &Places) -> Option<&str> {
    p.iter().find(|s| s.1 == 0 && s.2 == 0).map(|s| s.0.as_str())
}

/// The screens to go back to, with the main one chosen in Settings.
fn screens_after(before: &Before, main: &str, now: &Places) -> Places {
    let base = if before.screens.is_empty() { now } else { &before.screens };
    match base.iter().find(|s| s.0 == main) {
        Some(m) => base.iter().map(|s| (s.0.clone(), s.1 - m.1, s.2 - m.2)).collect(),
        None => before.screens.clone(),
    }
}

/// The output to go back to, and whether the one that was wanted is away.
fn sound_after(before: &Before, chosen: &str, connected: &[(String, String)]) -> (Option<String>, bool) {
    if let Some(id) = sys::output_id(connected, chosen) {
        return (Some(id.into()), false);
    }
    let was = before.audio.clone().filter(|b| connected.iter().any(|(_, id)| id == b));
    let away = !chosen.is_empty() || (was.is_none() && before.audio.is_some());
    (was, away)
}

/// The TV is still in use, or still the main screen, when it should not be.
fn screens_are_wrong(now: &Places, to: &Places, tv: &str, extended: bool) -> bool {
    if to.is_empty() {
        return false;
    }
    if extended {
        return now.iter().any(|s| s.0 == tv);
    }
    main_of(now) == Some(tv) && main_of(to) != Some(tv)
}

/// Whether the sound has to be set again. Another output soon after things moved is Windows' doing.
/// Later it is a person's, unless it is still the one that Bigger Picture left.
fn sound_is_wrong(now: Option<&String>, wanted: Option<&String>, left: Option<&String>, age: Duration) -> bool {
    wanted.is_some() && now != wanted && (age < Duration::from_secs(5) || now == left)
}

/// Things were put back a moment ago. Steam or Windows may still move them, and an output may be
/// away while the screens change or the PC starts, so they are looked at again.
struct Settling {
    before: Before,
    since: Instant,
    /// The output that the session or Bigger Picture left in use.
    left: Option<String>,
    tries: u8,
}

/// Where you can be. The menu shows them in this order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    Game,
    BigPicture,
    Desktop,
}

impl Place {
    /// Without a game, there is no such place.
    fn all(game: bool) -> &'static [Place] {
        const ALL: [Place; 3] = [Place::Game, Place::BigPicture, Place::Desktop];
        if game { &ALL } else { &ALL[1..] }
    }

    pub fn name(self) -> &'static str {
        match self {
            Place::Game => t("Game"),
            Place::BigPicture => "Big Picture",
            Place::Desktop => t("Desktop"),
        }
    }

    /// What Xbox + A goes to: the desktop, and from there back to where you were.
    fn other(self, last: Place, game: bool) -> Place {
        match (self, last) {
            (Place::Desktop, Place::Game) if game => Place::Game,
            (Place::Desktop, _) => Place::BigPicture,
            _ => Place::Desktop,
        }
    }
}

/// The game that is running.
struct Playing {
    app: u32,
    game: Option<Game>,
    since: Instant,
    /// The windows that were there before it, so another program's is not taken for the game's.
    others: Vec<isize>,
    /// Its window, how often it was moved, and when last.
    window: isize,
    moves: u8,
    moved: Option<Instant>,
    /// The screen it was moved from.
    opened_on: String,
    /// It has been on the TV: moving it away is then up to you.
    settled: bool,
    /// It has been in front, so Big Picture over it is what you asked for.
    fronted: bool,
    covered: Option<Instant>,
    /// Its own picture and sound were set.
    set_up: bool,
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
    /// For what opens on the TV to answer with.
    tx: Sender<Cmd>,
    cfg: Config,
    snap: Snapshot,
    sent: Option<Snapshot>,
    out: F,
    /// Whether the window is on screen. Minimized counts.
    shown: Box<dyn Fn() -> bool>,
    was_open: bool,
    resting: Resting<Places>,
    resting_sound: Resting<String>,
    settling: Option<Settling>,
    last_seen: Option<Instant>,
    /// We asked Steam to open Big Picture: act on it even when watching is off.
    asked: Option<Instant>,
    layout_seen: Option<Instant>,
    update_seen: Option<Instant>,
    checking: Option<Receiver<Result<Option<Release>, String>>>,
    getting: Option<Getting>,
    /// Since when the TV is waited for.
    waiting: Option<Instant>,
    /// Opening it was cancelled: close it if it still appears.
    cancelled: Option<Instant>,
    /// The TV went away during a session, and the sound was on it.
    tv_lost: bool,
    tv_had_sound: bool,
    /// The TV that `tv_modes` is about.
    tv_known: Option<(String, i32, i32)>,
    headset_was: Option<bool>,
    battery_told: bool,
    playing: Option<Playing>,
    library: Vec<Game>,
    reading: Option<Receiver<Vec<Game>>>,
    /// Where you were before the desktop.
    last_place: Place,
    /// Where you were when the menu opened: it is in front itself.
    menu_from: Place,
    /// The last of Xbox + B and your shortcuts that was done, and whether Steam sent it.
    ran: Option<(Button, bool, Instant)>,
    /// "Keep holding" is on screen.
    starting: bool,
    /// The session is being ended, since then.
    ending: Option<(End, Instant)>,
    quit: bool,
}

pub fn run(rx: Receiver<Cmd>, tx: Sender<Cmd>, out: impl Fn(Out), shown: impl Fn() -> bool + 'static) {
    sys::init_com();
    let saved: Option<Config> = config::settings();
    let first_run = saved.is_none();
    let mut e = Engine {
        tx,
        cfg: saved.unwrap_or_default(),
        snap: Snapshot { starts_with_windows: sys::starts_with_windows(), ..Default::default() },
        sent: None,
        out,
        shown: Box::new(shown),
        was_open: false,
        resting: Resting::new(8),
        resting_sound: Resting::new(4),
        settling: None,
        last_seen: None,
        asked: None,
        layout_seen: None,
        update_seen: None,
        checking: None,
        getting: None,
        waiting: None,
        cancelled: None,
        tv_lost: false,
        tv_had_sound: false,
        tv_known: None,
        headset_was: None,
        battery_told: false,
        playing: None,
        library: Vec::new(),
        reading: None,
        last_place: Place::BigPicture,
        menu_from: Place::BigPicture,
        ran: None,
        starting: false,
        ending: None,
        quit: false,
    };
    e.read();
    e.handle(Cmd::Games);
    if first_run {
        e.guess();
    }
    (e.out)(Out::Config(e.cfg.clone()));
    e.apply_config();
    if config::UNREADABLE.load(SeqCst) {
        e.snap.problem = Some(t("Your settings could not be read, so Bigger Picture started with new ones. The old file is kept beside it as settings.unreadable.json.").into());
    }

    let mut free = claim_keys([false; 4]);
    e.snap.shortcuts_taken = free.contains(&false);
    let mut chords = claim_chords([false; CHORDS.len()], &e.cfg);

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
        if let Some(look) = keyboard::take_moved() {
            e.cfg.keyboard = KeyboardLook { opacity: e.cfg.keyboard.opacity, ..look };
            let r = config::save(SETTINGS, &e.cfg);
            e.keep(r);
            (e.out)(Out::Config(e.cfg.clone()));
        }
        let mut m = MSG::default();
        while unsafe { PeekMessageW(&mut m, None, WM_HOTKEY, WM_HOTKEY, PM_REMOVE) }.as_bool() {
            let key = m.wParam.0 as i32;
            // The menu has the controller to itself. On the desktop, Steam makes Y open the keyboard.
            if menu::is_open() {
                continue;
            }
            e.handle(match key {
                KEY_START => Cmd::Start,
                KEY_SOUND => Cmd::SwitchSound,
                KEY_DESKTOP => Cmd::SwitchDesktop,
                KEY_KEYBOARD => Cmd::Keyboard,
                k => match CHORDS.get((k - KEY_CHORDS) as usize) {
                    Some((b, _)) => Cmd::Sent(*b),
                    None => continue,
                },
            });
        }
        if Instant::now() >= next {
            e.tick();
            if e.snap.shortcuts_taken {
                free = claim_keys(free);
                e.snap.shortcuts_taken = free.contains(&false);
            }
            chords = claim_chords(chords, &e.cfg);
            next = Instant::now() + Duration::from_millis(750);
        }
        if menu::is_open() {
            menu::update(e.menu_content());
        }
        e.publish();
    }
    menu::close();
    cover::close();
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

/// The same for the keys of `CHORDS`, but only the ones that do something here. Without them the
/// controller is still read directly, so a program that has one already is no problem to tell about.
fn claim_chords(mut ours: [bool; CHORDS.len()], cfg: &Config) -> [bool; CHORDS.len()] {
    for (i, (button, key)) in CHORDS.into_iter().enumerate() {
        let id = KEY_CHORDS + i as i32;
        let used = cfg.shortcuts.iter().any(|s| s.button == button) || (button == Button::B && cfg.sofa.ending != Ending::Off);
        if used && !ours[i] {
            ours[i] = unsafe { RegisterHotKey(None, id, MOD_CONTROL | MOD_ALT | MOD_NOREPEAT, key.0 as u32) }.is_ok();
        } else if !used && ours[i] {
            let _ = unsafe { UnregisterHotKey(None, id) };
            ours[i] = false;
        }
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

    /// The same, and says it on the TV: nobody sees the window from the sofa.
    fn keep_and_say(&mut self, r: Result<(), String>, icon: Icon) {
        if let Err(e) = &r
            && self.cfg.sofa.say_problems
        {
            // Japanese and Chinese end a sentence with their own stop, and no space after it.
            let stops = [e.find(". ").map(|at| (at, 2)), e.find('。').map(|at| (at, '。'.len_utf8()))];
            let (title, more) = stops.into_iter().flatten().min().map_or((e.as_str(), ""), |(at, long)| (&e[..at], &e[at + long..]));
            self.say(icon, title.trim_end_matches(['.', '。']), more.trim_end_matches(['.', '。']));
        }
        self.keep(r);
    }

    fn say(&self, icon: Icon, title: impl Into<String>, more: impl Into<String>) {
        (self.out)(Out::Toast(Note::new(icon, title, more)));
    }

    fn apply_config(&self) {
        let c = &self.cfg;
        crate::i18n::choose(&c.language);
        let wanted = !c.shortcuts.is_empty() || c.sofa.hold_start || c.sofa.ending != Ending::Off;
        shortcuts::WANTED.store(wanted, SeqCst);
        keyboard::set_look(c.keyboard);
    }

    fn tv(&self) -> Option<&Screen> {
        self.snap.screens.iter().find(|s| s.id == self.cfg.tv)
    }

    fn handle(&mut self, cmd: Cmd) {
        match cmd {
            Cmd::Configure(c) => {
                self.cfg = c;
                self.apply_config();
                let r = config::save(SETTINGS, &self.cfg);
                self.keep(r);
            }
            Cmd::StartWithWindows(on) => {
                let r = sys::set_starts_with_windows(on);
                self.keep(r);
                self.snap.starts_with_windows = sys::starts_with_windows();
            }
            Cmd::SwitchSound => {
                self.send_sound(self.other_sound());
            }
            Cmd::Sound(to) => self.send_sound(to),
            Cmd::Close => sys::close_big_picture(),
            Cmd::Start => {
                self.cancelled = None;
                if let Some(h) = self.read() {
                    if sys::minimized(h) {
                        sys::bring_back(h);
                        std::thread::sleep(Duration::from_millis(400));
                    }
                    let r = self.begin(h);
                    self.keep_and_say(r, Icon::NoPicture);
                } else {
                    self.snap.problem = None;
                    self.asked = Some(Instant::now());
                    // A game that is running stays in sight until Big Picture covers it.
                    if self.playing.is_none() {
                        self.cover();
                    }
                    sys::open_big_picture();
                }
            }
            Cmd::SwitchDesktop => {
                let (at, game) = (self.place(), self.game_window().is_some());
                if at == Place::Desktop && !game && sys::big_picture().is_none() {
                    return self.say(Icon::None, t("Big Picture is not open"), "");
                }
                self.go(at.other(self.last_place, game));
            }
            Cmd::Held => {
                if !self.here() && self.cfg.sofa.hold_start && !self.cfg.tv.is_empty() && self.asked.is_none() {
                    self.starting = true;
                    self.say(Icon::Picture, t("Keep holding to open Big Picture"), "");
                }
            }
            Cmd::HeldLong => {
                if std::mem::take(&mut self.starting) {
                    self.handle(Cmd::Start);
                }
            }
            Cmd::LetGo | Cmd::Lost => self.starting = false,
            Cmd::StayHere => self.waiting = None,
            Cmd::Cancel => {
                self.asked = None;
                self.waiting = None;
                cover::close();
                if sys::big_picture().is_some() {
                    self.handle(Cmd::End(End::Desk));
                } else {
                    self.cancelled = Some(Instant::now());
                }
            }
            Cmd::End(how) => {
                self.waiting = None;
                if self.closes_big_picture(how) && sys::big_picture().is_some() {
                    sys::close_big_picture();
                }
                self.ending = Some((how, Instant::now()));
            }
            Cmd::Games => {
                if self.reading.is_none() {
                    let (tx, rx) = mpsc::channel();
                    std::thread::spawn(move || {
                        let _ = tx.send(games::installed());
                    });
                    self.reading = Some(rx);
                }
            }
            Cmd::Keyboard => keyboard::toggle(),
            Cmd::CheckLayout => self.layout_seen = None,
            Cmd::CheckUpdate => self.update_seen = None,
            Cmd::Update => match self.snap.update.clone() {
                Update::New(r) | Update::Failed(_, Some(r)) => self.get(r, false),
                _ => {}
            },
            Cmd::Go(to) => {
                if self.menu_from != Place::Desktop {
                    self.last_place = self.menu_from;
                }
                self.go(to);
            }
            Cmd::Run(button) | Cmd::Sent(button) => {
                let sent = matches!(cmd, Cmd::Sent(_));
                self.starting = false;
                if twice(self.ran, button, sent, Instant::now()) || menu::is_open() {
                    return;
                }
                self.ran = Some((button, sent, Instant::now()));
                let Some(s) = self.cfg.shortcuts.iter().find(|s| s.button == button).cloned() else {
                    if button == Button::B && self.here() {
                        match self.cfg.sofa.ending {
                            Ending::Ask => {
                                self.menu_from = self.place();
                                menu::open(self.menu_content(), self.tx.clone());
                            }
                            Ending::Desk => self.handle(Cmd::End(End::Desk)),
                            Ending::Sleep => self.handle(Cmd::End(End::Sleep)),
                            Ending::Off => {}
                        }
                    }
                    return;
                };
                match s.action {
                    Action::Do(Task::BigPicture) => self.handle(Cmd::Start),
                    Action::Do(Task::Keyboard) => self.handle(Cmd::Keyboard),
                    _ => shortcuts::run(&s),
                }
            }
            Cmd::Quit => {}
        }
    }

    fn other_sound(&self) -> Sound {
        if self.snap.output.as_ref() == Some(&self.cfg.tv_audio) { Sound::Headset } else { Sound::Tv }
    }

    fn send_sound(&mut self, to: Sound) {
        let r = self.set_sound(to);
        if r.is_ok() {
            // Chosen by a person: that is the one to keep.
            self.settling = None;
            if !self.snap.active {
                self.resting_sound.kept = sys::default_output();
            }
            let (title, name) = match to {
                Sound::Tv => (t("Sound on the TV"), &self.cfg.tv_audio),
                _ => (t("Sound on the headset"), &self.cfg.headset_audio),
            };
            self.say(Icon::Sound, title, short(name));
        }
        self.keep_and_say(r, Icon::NoSound);
        self.read();
    }

    // ---------- Where you are ----------

    /// Something of the session is on: the controller's buttons are for that.
    fn here(&self) -> bool {
        self.snap.active || self.snap.big_picture.is_some() || self.playing.is_some()
    }

    fn game_window(&self) -> Option<HWND> {
        let p = self.playing.as_ref()?;
        games::window(p.game.as_ref(), &p.others, &self.snap.screens)
    }

    fn place(&self) -> Place {
        if self.game_window().is_some_and(sys::in_front) {
            Place::Game
        } else if sys::big_picture().is_some_and(sys::in_front) {
            Place::BigPicture
        } else {
            Place::Desktop
        }
    }

    fn go(&mut self, to: Place) {
        let (game, big) = (self.game_window(), sys::big_picture());
        let at = self.place();
        if at != Place::Desktop {
            self.last_place = at;
        }
        match (to, game, big) {
            (Place::Game, Some(h), _) | (Place::BigPicture, _, Some(h)) => sys::bring_back(h),
            (Place::BigPicture, _, None) => self.handle(Cmd::Start),
            (Place::Game, None, _) => {}
            // The one in front last, so the other does not come up for a moment.
            (Place::Desktop, ..) => {
                let mut both = [game, big];
                if at == Place::Game {
                    both.reverse();
                }
                both.into_iter().flatten().for_each(sys::minimize);
            }
        }
        if let Some(p) = &mut self.playing {
            // From here on, what covers it is your choice.
            p.fronted = true;
        }
    }

    fn menu_content(&self) -> menu::Content {
        let window = self.game_window();
        let places = Place::all(window.is_some()).to_vec();
        let owner = self.playing.as_ref().map(|p| mixer::Game {
            name: p.game.as_ref().map_or_else(|| t("Your game").into(), |g| g.name.clone()),
            dir: p.game.as_ref().map(|g| g.dir.clone()),
            pid: window.map_or(0, games::program_of),
        });
        let sounds = [&self.cfg.tv_audio, &self.cfg.headset_audio].into_iter().filter(|n| !n.is_empty()).count();
        menu::Content {
            game: self.snap.game.clone(),
            more: self.playing.as_ref().map(|p| for_how_long(p.since.elapsed())).unwrap_or_default(),
            battery: battery::now(),
            clock: sys::clock(),
            here: places.iter().position(|p| *p == self.menu_from).unwrap_or(0),
            places,
            sound: short(self.snap.output.as_deref().unwrap_or_default()).into(),
            sounds,
            volume: sys::volume(),
            owner,
        }
    }

    /// Covers the TV while things move on it.
    fn cover(&self) {
        let Some(tv) = self.tv().filter(|_| self.cfg.sofa.cover) else { return };
        let mode = sys::mode(&tv.id).map(|m| m.to_string()).unwrap_or_default();
        let (name, more) = match self.cfg.sound {
            Sound::Tv => (self.cfg.tv_audio.as_str(), t("Sound on the TV")),
            Sound::Headset => (self.cfg.headset_audio.as_str(), t("Sound on the headset")),
            Sound::Leave => (self.snap.output.as_deref().unwrap_or_default(), t("Sound stays here")),
        };
        let what = cover::Content { tv: tv.id.clone(), picture: (tv.name.clone(), mode), sound: (short(name).into(), more.into()) };
        cover::show(what, Some(self.tx.clone()));
    }

    /// Nothing would be lost by Bigger Picture closing for a moment.
    fn idle(&self) -> bool {
        !self.here() && self.settling.is_none() && self.asked.is_none() && self.ending.is_none() && !keyboard::is_open() && !menu::is_open()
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
                    _ => t("The download stopped.").into(),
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
                self.say(Icon::None, tf("Updating Bigger Picture to {version}", &[("version", &g.release.version)]), "");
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
        let had = self.snap.output.clone();
        let h = self.read();
        self.know_tv();
        self.read_library();
        self.follow_big_picture(h);
        self.follow_tv(had.as_ref());
        self.follow_headset(had.as_ref());
        self.follow_game();
        self.watch_battery();
        self.finish();
        self.snap.waiting = self.waiting.is_some();
        self.snap.game = self.playing.as_ref().map(|p| p.game.as_ref().map_or(t("Your game").into(), |g| g.name.clone()));
    }

    /// Where to show things, and what the TV can do.
    fn know_tv(&mut self) {
        let tv = self.tv().cloned();
        let on_it = self.snap.active || self.snap.big_picture.as_ref().is_some_and(|b| *b == self.cfg.tv);
        overlay::set_screen(tv.as_ref().filter(|_| on_it).map(Screen::rect));
        let known = tv.map(|t| (t.id, t.w, t.h));
        if known.is_some() && known != self.tv_known {
            self.snap.tv_modes = sys::modes(&self.cfg.tv);
            self.snap.tv_hdr = sys::hdr(&self.cfg.tv).is_some();
            self.tv_known = known;
        }
    }

    fn follow_big_picture(&mut self, h: Option<HWND>) {
        self.was_open = {
            let was = self.was_open;
            match h {
                Some(h) => self.big_picture_is_open(h, was),
                None => self.big_picture_is_closed(),
            }
            h.is_some()
        };
    }

    fn big_picture_is_open(&mut self, h: HWND, was: bool) {
        self.last_seen = Some(Instant::now());
        let asked = self.asked.take().is_some();
        if self.cancelled.take().is_some_and(|t| t.elapsed() < OPENING) {
            sys::close_big_picture();
        } else if !was && !self.snap.active && (self.cfg.watch || asked) {
            // Let Steam finish sizing its window first.
            std::thread::sleep(Duration::from_millis(800));
            let r = self.begin(h);
            self.keep_and_say(r, Icon::NoPicture);
        } else if !was && self.snap.active {
            // Opened again while the game kept the TV.
            std::thread::sleep(Duration::from_millis(800));
            let r = self.back_to_tv();
            self.keep_and_say(r.map(|_| ()), Icon::NoPicture);
        } else if let Some(since) = self.waiting {
            if self.tv().is_some() || sys::connected(&self.cfg.tv) {
                self.waiting = None;
                let r = self.begin(h);
                self.keep_and_say(r, Icon::NoPicture);
            } else if since.elapsed() > WAITING {
                self.waiting = None;
                self.keep_and_say(Err(t(TV_MISSING).into()), Icon::NoPicture);
            }
        }
    }

    fn big_picture_is_closed(&mut self) {
        self.waiting = None;
        if self.asked.is_some_and(|t| t.elapsed() > OPENING) {
            self.asked = None;
            cover::close();
            let why = t("Steam did not open Big Picture. Check that Steam is running and signed in.");
            self.keep_and_say(Err(why.into()), Icon::NoPicture);
        }
        // Big Picture may close and leave the game on: the TV is still in use.
        let over = self.playing.is_none() && self.ending.is_none() && self.last_seen.is_none_or(|t| t.elapsed() > GONE);
        if self.snap.active && over {
            self.put_back();
        }
        if self.snap.active {
            return;
        }
        self.settle();
        // Steam may already be moving things for the Big Picture that was asked for.
        if self.settling.is_none() && self.asked.is_none() {
            let now = Instant::now();
            self.resting.see(places(&self.snap.screens), now);
            if let Some(id) = sys::default_output() {
                self.resting_sound.see(id, now);
            }
        }
        self.settle_later();
    }

    /// Looks at what was put back, and puts it back again where it did not stay.
    fn settle(&mut self) {
        const TRIES: u8 = 3;
        let Some(mut s) = self.settling.take() else { return };
        let age = s.since.elapsed();
        let now = places(&self.snap.screens);
        let to = Before { screens: screens_after(&s.before, &self.cfg.after_main, &now), ..s.before.clone() };
        if s.tries < TRIES && screens_are_wrong(&now, &to.screens, &self.cfg.tv, to.extended) {
            s.tries += 1;
            let r = restore_screens(&to);
            self.keep(r);
        }
        let connected = sys::outputs().unwrap_or_default();
        let (wanted, away) = sound_after(&s.before, &self.cfg.after_sound, &connected);
        if let Some(id) = wanted.as_ref().filter(|_| sound_is_wrong(sys::default_output().as_ref(), wanted.as_ref(), s.left.as_ref(), age)) {
            let r = sys::set_default_output(id);
            self.keep(r);
            s.left = wanted;
        }
        if age < Duration::from_secs(if away { 120 } else { 10 }) {
            self.settling = Some(s);
        }
        self.read();
    }

    /// The TV was off when things were put back. Windows remembers it as the main screen, and would
    /// give it that place again.
    fn settle_later(&mut self) {
        let Some(tv) = self.tv().cloned() else { return };
        let Some(later) = config::load::<Before>(LATER) else { return };
        let wrong = later.extended || (tv.main() && !later.screens.iter().any(|s| s.0 == tv.id && s.1 == 0 && s.2 == 0));
        let r = if wrong { restore_screens(&later) } else { Ok(()) };
        config::remove(LATER);
        self.keep(r);
        self.read();
    }

    /// Some TVs drop off for a moment, or are switched off and on again, and Windows moves everything.
    fn follow_tv(&mut self, had: Option<&String>) {
        if !self.snap.active {
            self.tv_lost = false;
            return;
        }
        if self.tv().is_none() {
            if !self.tv_lost {
                self.tv_lost = true;
                self.tv_had_sound = had == Some(&self.cfg.tv_audio);
            }
            return;
        }
        if !std::mem::take(&mut self.tv_lost) || !self.cfg.sofa.come_back {
            return;
        }
        let r = self.back_to_tv();
        if r == Ok(true) {
            self.say(Icon::Picture, t("The TV is back"), t("Everything is on it again"));
        }
        self.keep_and_say(r.map(|_| ()), Icon::NoPicture);
        if self.tv_had_sound {
            // The TV's sound may come back a little after its picture. Windows then moves it by itself.
            let _ = self.set_sound(Sound::Tv);
        }
        self.read();
    }

    /// Whether anything had to move.
    fn back_to_tv(&mut self) -> Result<bool, String> {
        let mut moved = false;
        let to = sys::with_main(&self.snap.screens, &self.cfg.tv).ok_or(t(TV_MISSING))?;
        if self.cfg.make_main && self.tv().is_some_and(|t| !t.main()) {
            sys::arrange(&to)?;
            std::thread::sleep(Duration::from_millis(1200));
            self.read();
            moved = true;
        }
        let Some(tv) = self.tv().cloned() else { return Ok(moved) };
        let away = |h: &HWND| !sys::minimized(*h) && sys::screen_of(*h, &self.snap.screens).is_none_or(|s| s.id != tv.id);
        let bring = self.playing.as_ref().is_some_and(|p| self.brings(p.app));
        // The game last, so it ends up in front.
        if let Some(h) = sys::big_picture().filter(away) {
            sys::move_to(h, &tv);
            moved = true;
        }
        if let Some(h) = self.game_window().filter(|_| bring).filter(away) {
            games::move_to(h, &tv, &self.snap.screens);
            sys::bring_back(h);
            moved = true;
        }
        Ok(moved)
    }

    /// The sound goes to the headset when it is turned on, and to the TV when it is turned off.
    /// A headset whose receiver stays in the PC looks turned on all the time, and changes nothing.
    fn follow_headset(&mut self, had: Option<&String>) {
        let name = self.cfg.headset_audio.clone();
        let here = self.snap.outputs.contains(&name);
        let was = self.headset_was.replace(here);
        if !self.snap.active || !self.cfg.sofa.follow_headset || name.is_empty() {
            return;
        }
        match (was, here) {
            (Some(false), true) => {
                if self.set_sound(Sound::Headset).is_ok() {
                    self.say(Icon::Sound, t("Sound is on the headset"), tf("{name} was turned on", &[("name", short(&name))]));
                }
            }
            (Some(true), false) if had == Some(&name) => {
                if self.set_sound(Sound::Tv).is_ok() {
                    self.say(Icon::NoSound, t("The headset is turned off"), t("The sound is on the TV"));
                }
            }
            _ => return,
        }
        self.read();
    }

    fn watch_battery(&mut self) {
        if !self.here() {
            return;
        }
        // Asked even when nothing is to be said, so the menu has the answer when it opens.
        let Some(b) = battery::now() else { return };
        if b.low() && !self.battery_told && self.cfg.sofa.battery {
            self.battery_told = true;
            let title = match b.percent {
                Some(n) => tf("Controller battery at {n}%", &[("n", &n.to_string())]),
                None => t("Controller battery is low").into(),
            };
            self.say(Icon::Battery, title, t("Charge it, or change the batteries"));
        } else if b.recovered() {
            self.battery_told = false;
        }
    }

    // ---------- The game ----------

    fn read_library(&mut self) {
        let Some(all) = self.reading.as_ref().and_then(|rx| rx.try_recv().ok()) else { return };
        self.reading = None;
        self.snap.games = all.iter().map(|g| (g.app, g.name.clone())).collect();
        self.library = all;
        if let Some(p) = &mut self.playing
            && p.game.is_none()
        {
            p.game = self.library.iter().find(|g| g.app == p.app).cloned();
        }
    }

    fn brings(&self, app: u32) -> bool {
        self.cfg.game(app).map_or(self.cfg.sofa.bring_games, |g| g.bring)
    }

    fn follow_game(&mut self) {
        let app = games::running().filter(|_| games::steam_is_open());
        if app != self.playing.as_ref().map(|p| p.app) {
            if self.playing.take().is_some() {
                self.undo_game();
            }
            if let Some(app) = app {
                let game = self.library.iter().find(|g| g.app == app).cloned();
                if game.is_none() {
                    // Installed since the list was read.
                    self.handle(Cmd::Games);
                }
                self.playing = Some(Playing {
                    app,
                    game,
                    since: Instant::now(),
                    others: games::windows().iter().map(|h| h.0 as isize).collect(),
                    window: 0,
                    moves: 0,
                    moved: None,
                    opened_on: String::new(),
                    settled: false,
                    fronted: false,
                    covered: None,
                    set_up: false,
                });
            }
        }
        if !self.snap.active || self.tv_lost {
            return;
        }
        let Some(p) = &mut self.playing else { return };
        let app = p.app;
        if !std::mem::replace(&mut p.set_up, true)
            && let Some(g) = self.cfg.game(app).cloned()
        {
            let r = self.set_up_game(&g);
            self.keep_and_say(r, Icon::NoPicture);
        }
        if self.brings(app) {
            self.bring_game();
        }
    }

    /// Moves the game's window to the TV when it opened elsewhere, and in front of Big Picture once.
    fn bring_game(&mut self) {
        let (Some(h), Some(tv)) = (self.game_window(), self.tv().cloned()) else { return };
        let from = sys::screen_of(h, &self.snap.screens).map_or(t("another screen").into(), |s| s.name.clone());
        let on_tv = sys::screen_of(h, &self.snap.screens).is_some_and(|s| s.id == tv.id);
        let big_in_front = sys::big_picture().is_some_and(sys::in_front);
        let Some(p) = &mut self.playing else { return };
        if p.window != h.0 as isize {
            // A new window gets a moment to find its own size and place.
            (p.window, p.moves, p.settled, p.moved) = (h.0 as isize, 0, false, Some(Instant::now()));
            return;
        }
        if sys::minimized(h) {
            return;
        }
        if on_tv {
            let brought = p.moves > 0 && !p.settled;
            p.settled = true;
            if brought {
                let said = tf("It had opened on {screen}", &[("screen", &p.opened_on)]);
                self.say(Icon::Picture, t("The game is on the TV now"), said);
            }
        } else if !p.settled && p.moved.is_none_or(|t| t.elapsed() > Duration::from_millis(1400)) {
            p.moved = Some(Instant::now());
            if p.moves < 3 {
                p.moves += 1;
                p.opened_on = from;
                games::move_to(h, &tv, &self.snap.screens);
            } else {
                p.settled = true;
                if self.cfg.sofa.say_problems {
                    self.say(Icon::NoPicture, tf("The game stayed on {screen}", &[("screen", &from)]), t("Choose the TV in the game's own picture settings"));
                }
            }
            return;
        }
        let Some(p) = &mut self.playing else { return };
        p.fronted |= sys::in_front(h);
        if p.fronted || !big_in_front {
            p.covered = None;
        } else if p.covered.get_or_insert_with(Instant::now).elapsed() > Duration::from_secs(3) {
            p.fronted = true;
            sys::bring_back(h);
        }
    }

    /// Gives the game its own picture, sound and companion, and notes what to go back to.
    fn set_up_game(&mut self, g: &GameSetup) -> Result<(), String> {
        let tv = self.cfg.tv.clone();
        let mut before = config::load::<Before>(BEFORE).unwrap_or_default();
        // Still there when Bigger Picture was closed and opened again with the game on: that is the older one.
        if before.game.is_none() {
            before.game = Some(BeforeGame {
                picture: g.picture.and_then(|_| sys::mode(&tv)),
                hdr: g.hdr.and_then(|_| sys::hdr(&tv)),
                audio: if g.sound == Sound::Leave { None } else { sys::default_output() },
                given: None,
            });
            config::save(BEFORE, &before)?;
            if let Some((name, target)) = &g.also {
                shortcuts::open(target.clone(), name.clone());
            }
        }
        let mut r = g.picture.map_or(Ok(()), |m| sys::set_mode(&tv, m));
        if let Some(on) = g.hdr {
            r = r.and(sys::set_hdr(&tv, on));
        }
        r = r.and(self.set_sound(g.sound));
        if let Some(b) = before.game.as_mut().filter(|b| b.audio.is_some() && b.given.is_none()) {
            b.given = sys::default_output();
            r = r.and(config::save(BEFORE, &before));
        }
        self.read();
        r
    }

    /// The game closed: its own picture and sound go with it.
    fn undo_game(&mut self) {
        let Some(mut before) = config::load::<Before>(BEFORE) else { return };
        let Some(g) = before.game.take() else { return };
        let mut r = Ok(());
        if self.tv().is_some() {
            if let Some(on) = g.hdr {
                r = sys::set_hdr(&self.cfg.tv, on);
            }
            if let Some(m) = g.picture {
                r = r.and(sys::set_mode(&self.cfg.tv, m));
            }
        }
        if let Some(id) = g.audio.filter(|_| g.given == sys::default_output())
            && sys::outputs().is_ok_and(|o| o.iter().any(|(_, i)| *i == id))
        {
            r = r.and(sys::set_default_output(&id));
        }
        r = r.and(config::save(BEFORE, &before));
        self.keep(r);
        self.read();
    }

    // ---------- The end ----------

    /// Asleep, a game goes on later, and its Big Picture with it. Turning off closes everything anyway.
    fn closes_big_picture(&self, how: End) -> bool {
        how == End::Desk || (how == End::Sleep && self.playing.is_none())
    }

    /// Once Big Picture is gone, puts things back, and then sleeps or turns off.
    fn finish(&mut self) {
        let Some((how, since)) = self.ending else { return };
        if self.closes_big_picture(how) && sys::big_picture().is_some() && since.elapsed() < CLOSING {
            return;
        }
        self.ending = None;
        if self.snap.active {
            self.put_back();
        }
        match how {
            End::Desk => {}
            End::Sleep => sys::sleep(),
            End::TurnOff => sys::turn_off(),
        }
    }

    fn set_sound(&self, to: Sound) -> Result<(), String> {
        let name = match to {
            Sound::Tv => &self.cfg.tv_audio,
            Sound::Headset => &self.cfg.headset_audio,
            Sound::Leave => return Ok(()),
        };
        if name.is_empty() {
            return Err(t("Choose the TV and headset sound in Settings first.").into());
        }
        let outputs = sys::outputs()?;
        let id = sys::output_id(&outputs, name)
            .ok_or_else(|| tf("{name} is not connected. Switch it on and try again.", &[("name", short(name))]))?;
        sys::set_default_output(id)
    }

    fn begin(&mut self, h: HWND) -> Result<(), String> {
        let r = self.move_to_tv(h);
        cover::close();
        r
    }

    fn move_to_tv(&mut self, h: HWND) -> Result<(), String> {
        if self.cfg.tv.is_empty() {
            return Err(t("Choose which screen is your TV first.").into());
        }
        let tv = self.cfg.tv.clone();
        let has_tv = |s: &[Screen]| s.iter().any(|s| s.id == tv);
        let mut screens = sys::screens()?;
        let first = places(&screens);
        let extended = !has_tv(&screens);
        if extended {
            if !sys::connected(&tv) {
                if !self.cfg.sofa.wait_tv {
                    return Err(t(TV_MISSING).into());
                }
                self.waiting = Some(Instant::now());
                self.say(Icon::NoPicture, t("The TV is not answering yet"), t("Big Picture moves there by itself when it does"));
                return Ok(());
            }
            sys::extend();
            let since = Instant::now();
            while !has_tv(&screens) && since.elapsed() < Duration::from_secs(5) {
                std::thread::sleep(Duration::from_millis(250));
                screens = sys::screens()?;
            }
        }
        self.waiting = None;
        let to = sys::with_main(&screens, &tv).ok_or(t(TV_MISSING))?;
        self.snap.screens = screens.clone();
        self.cover();
        if !self.snap.active {
            // Always noted, so turning "put everything back" on during the session still works.
            let same_set = |k: &Before| !k.extended && k.screens.len() == screens.len() && k.screens.iter().all(|a| screens.iter().any(|b| a.0 == b.id));
            let resting = match config::load::<Before>(LATER).filter(same_set) {
                Some(later) => later.screens,
                // Without the TV: that is what there was before it was turned on in Windows.
                None if extended => self.resting.before(&first, &tv),
                None => self.resting.before(&places(&screens), &tv),
            };
            let audio = self.resting_sound.before(sys::default_output(), &sys::outputs().unwrap_or_default());
            let before = Before { audio, screens: resting, extended, game: None };
            config::save(BEFORE, &before)?;
            config::remove(LATER);
        }
        self.snap.active = true;
        self.settling = None;
        self.tv_lost = false;
        self.last_seen = Some(Instant::now());
        if self.cfg.make_main {
            sys::arrange(&to)?;
            std::thread::sleep(Duration::from_millis(1200));
        }
        // The window may have been replaced while the screens changed.
        let h = sys::big_picture().unwrap_or(h);
        if let Some(tv) = sys::screens()?.iter().find(|s| s.id == tv) {
            sys::move_to(h, tv);
            overlay::set_screen(Some(tv.rect()));
        }
        self.read();
        // Last, so a headset that is off does not stop the picture from moving.
        let r = self.set_sound(self.cfg.sound);
        if r.is_err() && self.cfg.sound == Sound::Headset && self.cfg.sofa.follow_headset && self.set_sound(Sound::Tv).is_ok() {
            self.say(Icon::NoSound, t("The headset is turned off"), t("The sound is on the TV until you turn it on"));
        } else {
            r?;
        }
        self.read();
        Ok(())
    }

    fn put_back(&mut self) {
        self.undo_game();
        self.snap.active = false;
        overlay::set_screen(None);
        let Some(before) = config::load::<Before>(BEFORE) else { return };
        let mut r = Ok(());
        if self.cfg.restore {
            let mut left = sys::default_output();
            let now = places(&sys::screens().unwrap_or_default());
            let tv_is_off = !now.iter().any(|s| s.0 == self.cfg.tv);
            let to = Before { screens: screens_after(&before, &self.cfg.after_main, &now), ..before.clone() };
            let moves = screens_are_wrong(&now, &to.screens, &self.cfg.tv, to.extended);
            r = restore_screens(&to);
            if tv_is_off && !to.screens.is_empty() && (to.extended || self.cfg.make_main) {
                r = r.and(config::save(LATER, &to));
            }
            let sound = || sound_after(&before, &self.cfg.after_sound, &sys::outputs().unwrap_or_default());
            if moves {
                // A screen's own sound goes away for a moment while the screens change.
                std::thread::sleep(Duration::from_millis(1200));
                let since = Instant::now();
                while sound().1 && since.elapsed() < Duration::from_secs(3) {
                    std::thread::sleep(Duration::from_millis(250));
                }
            }
            if let (Some(id), _) = sound() {
                r = r.and(sys::set_default_output(&id));
                left = Some(id);
            }
            self.settling = Some(Settling { before, since: Instant::now(), left, tries: 0 });
        }
        config::remove(BEFORE);
        self.keep(r);
        self.read();
    }
}

fn restore_screens(before: &Before) -> Result<(), String> {
    if before.extended && !before.screens.is_empty() { sys::arrange_only(&before.screens) } else { sys::arrange(&before.screens) }
}

/// "1 h 12 min".
fn for_how_long(d: Duration) -> String {
    match d.as_secs() / 60 {
        0 => t("Just started").into(),
        m @ 1..60 => tf("{m} min", &[("m", &m.to_string())]),
        m => tf("{h} h {m} min", &[("h", &(m / 60).to_string()), ("m", &(m % 60).to_string())]),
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
        let (t, mut r) = (Instant::now(), Resting::new(8));
        let (normal, steams) = (at(0, 1920), at(-1920, 0));
        r.see(normal.clone(), t);
        r.see(normal.clone(), t + Duration::from_secs(9));
        r.see(steams.clone(), t + Duration::from_secs(10));
        r.see(steams.clone(), t + Duration::from_secs(12));
        assert_eq!(r.before(&steams, "TV"), normal);
    }

    fn outputs(ids: &[&str]) -> Vec<(String, String)> {
        ids.iter().map(|id| (format!("{id} name"), id.to_string())).collect()
    }

    #[test]
    fn goes_back_to_the_sound_from_before_the_screens_changed() {
        let (t, mut r) = (Instant::now(), Resting::<String>::new(4));
        let id = |s: &str| Some(s.to_string());
        assert_eq!(r.before(id("tv"), &outputs(&["tv"])), id("tv"));
        r.see("desk".into(), t);
        r.see("desk".into(), t + Duration::from_secs(5));
        r.see("tv".into(), t + Duration::from_secs(6));
        assert_eq!(r.before(id("tv"), &outputs(&["desk", "tv"])), id("desk"));
        // It was turned off meanwhile.
        assert_eq!(r.before(id("tv"), &outputs(&["tv"])), id("tv"));
    }

    #[test]
    fn the_main_screen_chosen_in_settings_wins() {
        let b = |screens| Before { screens, ..Default::default() };
        // The TV was the main screen already, so going back would leave it there.
        assert_eq!(screens_after(&b(at(1920, 0)), "MON", &at(1920, 0)), at(0, -1920));
        // What came before was not known.
        assert_eq!(screens_after(&b(Vec::new()), "MON", &at(-1920, 0)), at(0, 1920));
        // Nothing chosen, or a screen that is not there.
        assert_eq!(screens_after(&b(at(0, 1920)), "", &at(-1920, 0)), at(0, 1920));
        assert_eq!(screens_after(&b(at(0, 1920)), "GONE", &at(-1920, 0)), at(0, 1920));
        assert!(screens_after(&b(Vec::new()), "", &at(-1920, 0)).is_empty());
    }

    #[test]
    fn the_sound_chosen_in_settings_wins() {
        let b = Before { audio: Some("tv".into()), ..Default::default() };
        let all = outputs(&["tv", "headset"]);
        let id = |s: &str| Some(s.to_string());
        assert_eq!(sound_after(&b, "headset name", &all), (id("headset"), false));
        assert_eq!(sound_after(&b, "", &all), (id("tv"), false));
        // Away: use what there was before, and keep looking for it.
        assert_eq!(sound_after(&b, "headset name", &outputs(&["tv"])), (id("tv"), true));
        assert_eq!(sound_after(&b, "", &outputs(&["headset"])), (None, true));
        assert_eq!(sound_after(&Before::default(), "", &all), (None, false));
    }

    #[test]
    fn what_did_not_stay_is_put_back_again() {
        assert!(screens_are_wrong(&at(-1920, 0), &at(0, 1920), "TV", false));
        assert!(!screens_are_wrong(&at(0, 1920), &at(0, 1920), "TV", false));
        // The TV is the main screen by choice, or nothing is known.
        assert!(!screens_are_wrong(&at(-1920, 0), &at(-1920, 0), "TV", false));
        assert!(!screens_are_wrong(&at(-1920, 0), &Vec::new(), "TV", false));
        // A TV that was not in use before is let go.
        assert!(screens_are_wrong(&at(0, 1920), &vec![("MON".into(), 0, 0)], "TV", true));

        let (desk, tv, other) = ("desk".to_string(), "tv".to_string(), "other".to_string());
        let wrong = |now, s| sound_is_wrong(Some(now), Some(&desk), Some(&tv), Duration::from_secs(s));
        assert!(wrong(&tv, 1) && wrong(&other, 1) && !wrong(&desk, 1));
        // Later, another output is a person's choice.
        assert!(wrong(&tv, 60) && !wrong(&other, 60));
        assert!(!sound_is_wrong(Some(&tv), None, Some(&tv), Duration::ZERO));
    }

    #[test]
    fn xbox_a_leaves_the_game_and_goes_back_to_it() {
        use Place::*;
        assert_eq!(Game.other(BigPicture, true), Desktop);
        assert_eq!(Desktop.other(Game, true), Game);
        assert_eq!(BigPicture.other(Game, true), Desktop);
        assert_eq!(Desktop.other(BigPicture, true), BigPicture);
        // The game closed meanwhile.
        assert_eq!(Desktop.other(Game, false), BigPicture);
    }

    #[test]
    fn a_press_seen_twice_is_done_once() {
        let t = Instant::now();
        let ms = |n: u64| t + Duration::from_millis(n);
        // Read from the controller, and then sent by Steam.
        assert!(!twice(None, Button::B, false, t));
        assert!(twice(Some((Button::B, false, t)), Button::B, true, ms(80)));
        // Pressed again quickly, another button, or much later.
        assert!(!twice(Some((Button::B, false, t)), Button::B, false, ms(300)));
        assert!(!twice(Some((Button::B, false, t)), Button::Up, true, ms(80)));
        assert!(!twice(Some((Button::B, true, t)), Button::B, false, ms(700)));
    }

    #[test]
    fn steam_sends_the_keys_that_are_waited_for() {
        let layout = include_str!("../steam/Apply-SteamLayout.ps1");
        for (b, name) in shortcuts::BUTTONS {
            let mut keys = CHORDS.iter().filter(|c| c.0 == b);
            let key = keys.next().unwrap().1.0 - VK_F1.0 + 1;
            assert!(keys.next().is_none());
            assert!(layout.contains(&format!("'F{key}') # {name}")), "{name}");
        }
    }

    #[test]
    fn the_time_played_is_short() {
        let of = |m: u64| for_how_long(Duration::from_secs(m * 60));
        assert_eq!([of(0), of(59), of(72)], ["Just started", "59 min", "1 h 12 min"]);
    }

    #[test]
    fn leaves_the_screens_to_steam_when_the_normal_layout_is_unknown() {
        let r = Resting::<Places>::new(8);
        assert!(r.before(&at(-1920, 0), "TV").is_empty());
        assert_eq!(r.before(&at(0, 1920), "TV"), at(0, 1920));
    }
}
