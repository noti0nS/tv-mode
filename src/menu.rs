//! The menu on Xbox + B: where to go, the sound, and how to end the session. It opens with a tap
//! and stays, so nothing has to be held: some controllers turn off when the Xbox button is. It
//! takes the focus, so most games stop listening to the controller, and what Steam makes up from
//! the buttons is kept out.
use crate::engine::{Cmd, End, Place};
use crate::i18n::{t, tf};
use crate::overlay::*;
use crate::battery::Charge;
use crate::mixer::{self, Mixer, Program};
use crate::{keyboard, sys};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::mpsc::Sender;
use std::time::{Duration, Instant};
use windows::Win32::UI::Input::XboxController::*;
use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, SetForegroundWindow};
use windows::core::Result;

const ENDS: [(End, &str, &str); 3] = [
    (End::Desk, crate::tn!("Back to the desk"), crate::tn!("Big Picture closes. The screens and the sound go back.")),
    (End::Sleep, crate::tn!("Sleep"), crate::tn!("The screens go back, then the PC sleeps. A game stays open.")),
    (End::TurnOff, crate::tn!("Turn off"), crate::tn!("Everything closes and the PC shuts down.")),
];

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Content {
    /// The game that is open, and for how long.
    pub game: Option<String>,
    pub more: String,
    /// None when the controller does not say, or has only a cable.
    pub battery: Option<Charge>,
    pub clock: String,
    pub places: Vec<Place>,
    /// Which of them you came from.
    pub here: usize,
    /// Where the sound is, and how many places there are for it.
    pub sound: String,
    pub sounds: usize,
    pub volume: Option<u8>,
    /// The game, as the mixer finds it.
    pub owner: Option<mixer::Game>,
}

static NOW: Mutex<Option<Content>> = Mutex::new(None);
static OPEN: AtomicBool = AtomicBool::new(false);

fn now() -> std::sync::MutexGuard<'static, Option<Content>> {
    NOW.lock().unwrap_or_else(|e| e.into_inner())
}

pub fn is_open() -> bool {
    OPEN.load(SeqCst)
}

pub fn open(c: Content, tx: Sender<Cmd>) {
    if OPEN.swap(true, SeqCst) {
        return;
    }
    *now() = Some(c);
    std::thread::spawn(move || {
        let chosen = run(&tx);
        *now() = None;
        OPEN.store(false, SeqCst);
        if let Ok(Some(cmd)) = chosen {
            let _ = tx.send(cmd);
        }
    });
}

/// Changes what it says while it is open.
pub fn update(c: Content) {
    if let Some(n) = now().as_mut() {
        *n = c;
    }
}

/// Closes it with nothing chosen.
pub fn close() {
    *now() = None;
}

/// The row and the card in it: row 0 is where to go, row 1 is how to end.
type Card = (usize, usize);

#[derive(Debug, PartialEq)]
enum Step {
    Stay(Card),
    Done(Option<Card>),
    Sound,
    Mixer,
}

/// Which way the stick was just pushed, right and up being 1. It counts once each time, along the
/// way it leans the most.
fn pushed(was: &keyboard::Pad, now: &keyboard::Pad) -> (i32, i32) {
    if lean(was) == (0, 0) { lean(now) } else { (0, 0) }
}

fn lean(p: &keyboard::Pad) -> (i32, i32) {
    let far = |v: f32| if v > 0.6 { 1 } else if v < -0.6 { -1 } else { 0 };
    let (x, y) = p.sticks[0];
    if x.abs() > y.abs() { (far(x), 0) } else { (0, far(y)) }
}

/// What a change on the controller does. The buttons count when let go, so nothing behind gets them.
fn step(at: Card, places: usize, was: &keyboard::Pad, now: &keyboard::Pad) -> Step {
    let went = |b: XINPUT_GAMEPAD_BUTTON_FLAGS| now.buttons & b.0 != 0 && was.buttons & b.0 == 0;
    let left = |b: XINPUT_GAMEPAD_BUTTON_FLAGS| now.buttons & b.0 == 0 && was.buttons & b.0 != 0;
    let stick = pushed(was, now);
    let last = |row: usize| if row == 0 { places.max(1) - 1 } else { ENDS.len() - 1 };
    if left(XINPUT_GAMEPAD_A) {
        Step::Done(Some(at))
    } else if left(XINPUT_GAMEPAD_B) {
        Step::Done(None)
    } else if left(XINPUT_GAMEPAD_X) {
        Step::Sound
    } else if left(XINPUT_GAMEPAD_Y) {
        Step::Mixer
    } else if went(XINPUT_GAMEPAD_DPAD_RIGHT) || stick.0 > 0 {
        Step::Stay((at.0, (at.1 + 1).min(last(at.0))))
    } else if went(XINPUT_GAMEPAD_DPAD_LEFT) || stick.0 < 0 {
        Step::Stay((at.0, at.1.saturating_sub(1)))
    } else if went(XINPUT_GAMEPAD_DPAD_DOWN) || stick.1 < 0 {
        Step::Stay((1, at.1.min(last(1))))
    } else if went(XINPUT_GAMEPAD_DPAD_UP) || stick.1 > 0 {
        Step::Stay((0, at.1.min(last(0))))
    } else {
        Step::Stay(at)
    }
}

#[derive(Debug, PartialEq)]
enum Pick {
    Stay(usize),
    Mute,
    Back,
}

/// The same in the mixer, where the lines are one above the other.
fn pick(at: usize, lines: usize, was: &keyboard::Pad, now: &keyboard::Pad) -> Pick {
    let went = |b: XINPUT_GAMEPAD_BUTTON_FLAGS| now.buttons & b.0 != 0 && was.buttons & b.0 == 0;
    let left = |b: XINPUT_GAMEPAD_BUTTON_FLAGS| now.buttons & b.0 == 0 && was.buttons & b.0 != 0;
    let stick = pushed(was, now);
    if left(XINPUT_GAMEPAD_A) {
        Pick::Mute
    } else if left(XINPUT_GAMEPAD_B) || left(XINPUT_GAMEPAD_Y) {
        Pick::Back
    } else if went(XINPUT_GAMEPAD_DPAD_DOWN) || stick.1 < 0 {
        Pick::Stay((at + 1).min(lines.max(1) - 1))
    } else if went(XINPUT_GAMEPAD_DPAD_UP) || stick.1 > 0 {
        Pick::Stay(at.saturating_sub(1))
    } else {
        Pick::Stay(at)
    }
}

/// In the mixer, left and right turn the volume as LB and RB do.
fn sideways(pad: &keyboard::Pad) -> keyboard::Pad {
    let on = |b: XINPUT_GAMEPAD_BUTTON_FLAGS| pad.buttons & b.0 != 0;
    let mut p = *pad;
    if on(XINPUT_GAMEPAD_DPAD_LEFT) || lean(pad).0 < 0 {
        p.buttons |= XINPUT_GAMEPAD_LEFT_SHOULDER.0;
    }
    if on(XINPUT_GAMEPAD_DPAD_RIGHT) || lean(pad).0 > 0 {
        p.buttons |= XINPUT_GAMEPAD_RIGHT_SHOULDER.0;
    }
    p
}

/// The mixer while it is open.
struct Open {
    mixer: Mixer,
    at: usize,
    read: Instant,
}

/// How often the mixer looks for programs that came or went.
const LOOK: Duration = Duration::from_secs(1);

impl Open {
    /// Starts on the game: it is what most people came to turn down.
    fn new(game: Option<&mixer::Game>) -> Self {
        let mut mixer = Mixer::default();
        mixer.read(game);
        let at = mixer.list.iter().position(|p| p.key == mixer::GAME).unwrap_or(0);
        Self { mixer, at, read: Instant::now() }
    }

    fn key(&self) -> String {
        self.mixer.list.get(self.at).map(|p| p.key.clone()).unwrap_or_default()
    }

    /// Does something to the list, and stays on the same program. Whether anything changed.
    fn with(&mut self, f: impl FnOnce(&mut Mixer, &str)) -> bool {
        let (key, before, at) = (self.key(), self.mixer.list.clone(), self.at);
        f(&mut self.mixer, &key);
        self.read = Instant::now();
        let list = &self.mixer.list;
        self.at = list.iter().position(|p| p.key == key).unwrap_or(at.min(list.len().max(1) - 1));
        *list != before || self.at != at
    }
}

/// LB and RB, which turn the volume down and up: once when pressed, and again and again when held.
#[derive(Default)]
struct Dial(Option<(bool, Instant)>);

impl Dial {
    /// Up or down, when it is time for a step.
    fn step(&mut self, pad: &keyboard::Pad, at: Instant) -> Option<bool> {
        let on = |b: XINPUT_GAMEPAD_BUTTON_FLAGS| pad.buttons & b.0 != 0;
        let up = match (on(XINPUT_GAMEPAD_LEFT_SHOULDER), on(XINPUT_GAMEPAD_RIGHT_SHOULDER)) {
            (true, false) => false,
            (false, true) => true,
            _ => {
                self.0 = None;
                return None;
            }
        };
        let wait = match self.0 {
            Some((was, next)) if was == up && at < next => return None,
            Some((was, _)) if was == up => 120,
            _ => 450,
        };
        self.0 = Some((up, at + Duration::from_millis(wait)));
        Some(up)
    }
}

/// How long everything has to be let go before the buttons count.
const QUIET: Duration = Duration::from_millis(250);

/// Whether the press that opened the menu is over. Steam can drop the buttons for an instant and
/// press them again while it changes from one layout to another, so one reading is not enough.
#[derive(Default)]
struct Rest {
    up: Option<Instant>,
    free: bool,
}

impl Rest {
    fn step(&mut self, pad: Option<&keyboard::Pad>, at: Instant) -> bool {
        let Some(pad) = pad.filter(|p| p.buttons & keyboard::XBOX == 0) else {
            // With the Xbox button held, or no controller, nothing pressed is an answer.
            *self = Rest::default();
            return false;
        };
        if pad.buttons != 0 {
            self.up = None;
        } else if at.duration_since(*self.up.get_or_insert(at)) >= QUIET {
            self.free = true;
        }
        self.free
    }
}

fn run(tx: &Sender<Cmd>) -> Result<Option<Cmd>> {
    // Before anything else: Steam turns a button pressed while the menu is being drawn into a shortcut.
    let hooks = keyboard::Hooks::new()?;
    // For the volume.
    sys::init_com();
    let (r, k) = (screen(), scale_of(screen()));
    let c = Canvas::new(r, k, false)?;
    let before = unsafe { GetForegroundWindow() };
    let Some(mut says) = now().clone() else { return Ok(None) };
    let mut at = (0, says.here);
    let mut open_mixer: Option<Open> = None;
    c.draw(1.0, |c| draw(c, &says, at))?;
    c.show();
    let (mut was, mut open, mut front) = (keyboard::Pad::default(), Rest::default(), false);
    let (mut gone, mut dial): (Option<Instant>, _) = (None, Dial::default());
    let chosen = loop {
        rest(8);
        let Some(want) = now().clone() else { break None };
        let mut changed = want != says;
        if changed {
            says = want;
            if at.0 == 0 {
                at.1 = at.1.min(says.places.len().max(1) - 1);
            }
        }
        if let Some(m) = open_mixer.as_mut().filter(|m| m.read.elapsed() >= LOOK) {
            changed |= m.with(|m, _| m.read(says.owner.as_ref()));
        }
        let pad = keyboard::read_pad();
        let free = open.step(pad.as_ref(), Instant::now());
        match pad {
            // A controller that switched itself off would leave the menu there for ever.
            None => {
                if gone.get_or_insert_with(Instant::now).elapsed() > Duration::from_secs(5) {
                    break None;
                }
            }
            Some(pad) => {
                gone = None;
                if free && !front {
                    // Only now: with the buttons still down, a new window in front makes Steam change
                    // layouts in the middle of the press. In front, Steam stops hiding them from us.
                    front = true;
                    sys::may_take_the_front();
                    let _ = unsafe { SetForegroundWindow(c.window) };
                }
                if let Some(m) = open_mixer.as_mut().filter(|_| free) {
                    let game = says.owner.as_ref();
                    match pick(m.at, m.mixer.list.len(), &was, &pad) {
                        Pick::Back => (open_mixer, changed) = (None, true),
                        Pick::Mute => changed |= m.with(|m, key| m.mute(key, game)),
                        Pick::Stay(i) => {
                            changed |= i != m.at;
                            m.at = i;
                            if let Some(up) = dial.step(&sideways(&pad), Instant::now()) {
                                changed |= m.with(|m, key| m.turn(key, up, game));
                            }
                        }
                    }
                } else if free {
                    match step(at, says.places.len(), &was, &pad) {
                        Step::Done(i) => break i,
                        Step::Sound if says.sounds > 1 => {
                            let _ = tx.send(Cmd::SwitchSound);
                        }
                        Step::Mixer if says.volume.is_some() => {
                            (open_mixer, changed) = (Some(Open::new(says.owner.as_ref())), true);
                        }
                        Step::Stay(i) if i != at => (at, changed) = (i, true),
                        _ => {}
                    }
                    if says.volume.is_some()
                        && let Some(up) = dial.step(&pad, Instant::now())
                    {
                        // The new value comes with the next update.
                        sys::turn_volume(up);
                    }
                }
                was = pad;
            }
        }
        if changed {
            c.draw(1.0, |c| match &open_mixer {
                Some(m) => draw_mixer(c, &says, &m.mixer.list, m.at),
                None => draw(c, &says, at),
            })?;
        }
    };
    let cmd = match chosen {
        Some((0, i)) if i != says.here => says.places.get(i).map(|p| Cmd::Go(*p)),
        Some((1, i)) => Some(Cmd::End(ENDS[i].0)),
        _ => None,
    };
    if cmd.is_none() && !before.is_invalid() {
        sys::bring_back(before);
    }
    drop(c);
    keyboard::let_go();
    drop(hooks);
    Ok(cmd)
}

const HIGH: f32 = 430.0;
const ACROSS: f32 = 1168.0;

/// The panel, with the game, the battery and the time along its top. Gives where things start, on the
/// left and from above.
fn panel(c: &Canvas, p: &Content) -> Result<(f32, f32)> {
    let (w, h) = (c.width(), c.height());
    c.fill(rect(0.0, 0.0, w, h), 0.0, CASING, 0.55)?;
    let top = h - HIGH;
    c.fill(rect(0.0, top, w, HIGH), 0.0, FLOOR, 1.0)?;
    c.fill(rect(0.0, top, w, 8.0), 0.0, SKIRTING, 1.0)?;
    // On a wider screen it stays together in the middle.
    let x = (w - BASE.0) / 2.0 + 56.0;
    let right = x + ACROSS;

    let clock = c.measure(&p.clock, 30.0, 600)? + 2.0;
    c.text(&p.clock, rect(right - clock, top + 30.0, clock, 38.0), 30.0, 600, At::Right, INK)?;
    let mut side = right - clock - 28.0;
    if let Some(b) = p.battery {
        let says = match b.percent.map(|n| n.to_string()) {
            Some(n) if b.charging => tf("Controller charging, {n}%", &[("n", &n)]),
            Some(n) => tf("Controller {n}%", &[("n", &n)]),
            None => [t("Controller almost empty"), t("Controller low"), t("Controller half full"), t("Controller full")][b.level.min(3) as usize].into(),
        };
        let wide = c.measure(&says, 19.0, 400)? + 2.0;
        side -= wide;
        c.text(&says, rect(side, top + 30.0, wide, 38.0), 19.0, 400, At::Left, if b.low() { WARN } else { INK_2 })?;
        side -= 46.0;
        crate::note::battery(c, side, top + 41.0, 17.0, b)?;
        side -= 24.0;
    }
    let title = p.game.as_deref().unwrap_or("Big Picture");
    let wide = (c.measure(title, 30.0, 600)? + 2.0).min(560.0);
    c.text(title, rect(x, top + 30.0, wide, 38.0), 30.0, 600, At::Left, INK)?;
    c.text(&p.more, rect(x + wide + 16.0, top + 33.0, (side - x - wide - 16.0).max(1.0), 38.0), 19.0, 400, At::Left, INK_2)?;
    Ok((x, top))
}

fn draw(c: &Canvas, p: &Content, at: Card) -> Result<()> {
    let (x, top) = panel(c, p)?;
    let right = x + ACROSS;

    const WIDE: f32 = (ACROSS - 40.0) / 3.0;
    // Where its words start, and the ink for its name and for the rest.
    let card = |i: usize, y: f32, high: f32, on: bool| -> Result<(f32, u32, u32)> {
        let r = rect(x + i as f32 * (WIDE + 20.0), top + y, WIDE, high);
        c.fill(r, 8.0, if on { LIT } else { WALL }, 1.0)?;
        if !on {
            c.outline(r, 8.0, 2.0, EDGE)?;
        }
        Ok((r.left + 24.0, if on { ON_LIT } else { INK }, if on { ON_LIT } else { INK_2 }))
    };
    for (i, place) in p.places.iter().enumerate() {
        let (left, ink, soft) = card(i, 88.0, 64.0, at == (0, i))?;
        let wide = c.measure(place.name(), 24.0, 600)? + 2.0;
        c.text(place.name(), rect(left, top + 88.0, wide, 64.0), 24.0, 600, At::Left, ink)?;
        if i == p.here {
            c.text(t("You are here"), rect(left + wide + 12.0, top + 88.0, WIDE - 60.0 - wide, 64.0), 18.0, 400, At::Right, soft)?;
        }
    }

    let done = c.measure(t("Done for today?"), 24.0, 600)? + 2.0;
    c.text(t("Done for today?"), rect(x, top + 174.0, done, 34.0), 24.0, 600, At::Left, INK)?;
    if p.game.is_some() {
        c.text(t("A game is still open. Save it first."), rect(x + done + 18.0, top + 176.0, 700.0, 34.0), 19.0, 400, At::Left, INK_2)?;
    }
    for (i, (_, name, more)) in ENDS.iter().enumerate() {
        let (left, ink, soft) = card(i, 220.0, 116.0, at == (1, i))?;
        c.text(t(name), rect(left, top + 234.0, WIDE - 48.0, 34.0), 24.0, 600, At::Left, ink)?;
        // A long one gets smaller letters, to stay inside its card.
        let more = t(more);
        let size = if c.measure(more, 18.0, 400)? > (WIDE - 44.0) * 1.8 { 15.5 } else { 18.0 };
        c.lines(more, rect(left, top + 272.0, WIDE - 44.0, 60.0), size, 400, soft)?;
    }

    let y = top + 362.0;
    // The volume first: the name of the sound gets the room that is left.
    let mut end = right;
    if let Some(v) = p.volume {
        const KEY: f32 = 52.0;
        const BAR: f32 = 150.0;
        let says = |v: u8| tf("Volume {n}%", &[("n", &v.to_string())]);
        let bar = right - KEY - 14.0 - BAR;
        c.key("RB", rect(right - KEY, y, KEY, 40.0), SKIRTING, INK, 18.0)?;
        c.fill(rect(bar, y + 15.0, BAR, 10.0), 5.0, EDGE, 1.0)?;
        if v > 0 {
            let part = (BAR * f32::from(v.min(100)) / 100.0).max(10.0);
            c.fill(rect(bar, y + 15.0, part, 10.0), 5.0, INK, 1.0)?;
        }
        // Room for 100%, so LB does not move with the number.
        let room = c.measure(&says(100), 20.0, 400)? + 2.0;
        c.text(&says(v), rect(bar - 16.0 - room, y, room, 40.0), 20.0, 400, At::Right, INK)?;
        end = bar - 16.0 - room - 12.0 - KEY;
        c.key("LB", rect(end, y, KEY, 40.0), SKIRTING, INK, 18.0)?;
    }
    let mut from = x;
    let mut key = |name: &str, paint: u32, ink: u32, says: &str| -> Result<()> {
        c.key(name, rect(from, y, 40.0, 40.0), paint, ink, 18.0)?;
        let wide = (c.measure(says, 20.0, 400)? + 2.0).min(end - from - 52.0 - 24.0);
        c.text(says, rect(from + 52.0, y, wide, 40.0), 20.0, 400, At::Left, INK)?;
        from += 52.0 + wide + 32.0;
        Ok(())
    };
    key("A", SKIRTING, INK, t("Choose"))?;
    key("B", SKIRTING, INK, t("Close"))?;
    if p.volume.is_some() {
        key("Y", SKIRTING, INK, t("Mixer"))?;
    }
    if p.sounds > 1 {
        key("X", SOUND, ON_SOUND, &tf("Sound: {name}", &[("name", &p.sound)]))?;
    }
    Ok(())
}

/// How many lines of the mixer fit.
const LINES: usize = 4;

/// The first line to show, so that `at` is one of them.
fn first_line(at: usize, lines: usize) -> usize {
    // One more below it, when there is one, says that the list goes on.
    (at + 2).saturating_sub(LINES).min(lines.saturating_sub(LINES))
}

fn draw_mixer(c: &Canvas, p: &Content, list: &[Program], at: usize) -> Result<()> {
    let (x, top) = panel(c, p)?;
    let right = x + ACROSS;
    const LINE: f32 = 58.0;
    const STEP: f32 = 65.0;
    let more = list.len() > LINES;
    let wide = if more { ACROSS - 24.0 } else { ACROSS };
    let first = first_line(at, list.len());
    for (i, one) in list.iter().enumerate().skip(first).take(LINES) {
        let (on, y) = (i == at, top + 86.0 + (i - first) as f32 * STEP);
        let r = rect(x, y, wide, LINE);
        c.fill(r, 8.0, if on { LIT } else { WALL }, 1.0)?;
        if !on {
            c.outline(r, 8.0, 2.0, EDGE)?;
        }
        let (ink, soft) = if on { (ON_LIT, ON_LIT) } else { (INK, INK_2) };
        const BAR: f32 = 360.0;
        const SAYS: f32 = 130.0;
        let says = if one.muted { t("Muted").into() } else { format!("{}%", one.volume) };
        c.text(&says, rect(x + wide - 24.0 - SAYS, y, SAYS, LINE), 22.0, 600, At::Right, ink)?;
        let bar = x + wide - 24.0 - SAYS - 12.0 - BAR;
        c.outline(rect(bar, y + 22.0, BAR, 14.0), 7.0, 2.0, if on { ON_LIT } else { EDGE })?;
        if one.volume > 0 {
            let part = (BAR * f32::from(one.volume.min(100)) / 100.0).max(14.0);
            // Muted, it only shows where the volume goes back to.
            let r = rect(bar, y + 22.0, part, 14.0);
            if one.muted { c.outline(r, 7.0, 2.0, ink)? } else { c.fill(r, 7.0, ink, 1.0)? }
        }
        let tag = match one.key.as_str() {
            mixer::ALL => p.sound.as_str(),
            mixer::GAME => t("Game"),
            _ => "",
        };
        let room = bar - x - 48.0;
        let name = (c.measure(&one.name, 24.0, 600)? + 2.0).min(if tag.is_empty() { room } else { room - 110.0 });
        c.text(&one.name, rect(x + 24.0, y, name, LINE), 24.0, 600, At::Left, ink)?;
        c.text(tag, rect(x + 24.0 + name + 14.0, y, (room - name - 14.0).max(1.0), LINE), 18.0, 400, At::Left, soft)?;
    }
    if more {
        // How much of the list this is, and where in it.
        let (whole, n) = (LINE + STEP * (LINES - 1) as f32, list.len() as f32);
        c.fill(rect(right - 8.0, top + 86.0, 8.0, whole), 4.0, SKIRTING, 1.0)?;
        c.fill(rect(right - 8.0, top + 86.0 + whole * first as f32 / n, 8.0, whole * LINES as f32 / n), 4.0, INK_2, 1.0)?;
    }

    let y = top + 362.0;
    let mut from = x;
    let mut key = |names: &[&str], says: &str| -> Result<()> {
        for name in names {
            let wide = if name.len() > 1 { 52.0 } else { 40.0 };
            c.key(name, rect(from, y, wide, 40.0), SKIRTING, INK, 18.0)?;
            from += wide + 8.0;
        }
        let wide = c.measure(says, 20.0, 400)? + 2.0;
        c.text(says, rect(from + 4.0, y, wide.min((right - from - 4.0).max(1.0)), 40.0), 20.0, 400, At::Left, INK)?;
        from += 4.0 + wide + 32.0;
        Ok(())
    };
    key(&["LB", "RB"], t("Volume down and up"))?;
    let muted = list.get(at).is_some_and(|p| p.muted);
    key(&["A"], if muted { t("Unmute") } else { t("Mute") })?;
    key(&["B"], t("Back"))
}

pub fn mixer_picture(p: &Content, list: Vec<Program>, at: usize, path: &str) -> Result<()> {
    let r = screen();
    let c = Canvas::new(r, scale_of(r), true)?;
    c.draw(1.0, |c| draw_mixer(c, p, &list, at))?;
    let _ = c.save(path);
    Ok(())
}

pub fn picture(p: &Content, at: Card, path: &str) -> Result<()> {
    let r = screen();
    let c = Canvas::new(r, scale_of(r), true)?;
    c.draw(1.0, |c| draw(c, p, at))?;
    let _ = c.save(path);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_press_that_opened_it_is_not_an_answer() {
        let (x, b) = (keyboard::XBOX, XINPUT_GAMEPAD_B.0);
        let run = |steps: &[(u64, Option<u16>, bool)]| {
            let (start, mut open) = (Instant::now(), Rest::default());
            for (ms, buttons, want) in steps {
                let pad = buttons.map(|buttons| keyboard::Pad { buttons, ..Default::default() });
                assert_eq!(open.step(pad.as_ref(), start + Duration::from_millis(*ms)), *want, "at {ms} in {steps:?}");
            }
        };
        // Let go: it stays, and then B answers.
        run(&[(0, Some(x | b), false), (100, Some(0), false), (300, Some(0), false), (350, Some(0), true), (900, Some(b), true), (950, Some(0), true)]);
        // Held for long, and let go one at a time.
        run(&[(0, Some(x | b), false), (3000, Some(b), false), (3500, Some(0), false), (3800, Some(0), true)]);
        // Steam drops the buttons for an instant and presses B again.
        run(&[(0, Some(x | b), false), (50, Some(0), false), (90, Some(b), false), (200, Some(0), false), (400, Some(0), false), (450, Some(0), true)]);
        // Xbox + B again, or a controller that goes away, starts over.
        run(&[(0, Some(0), false), (300, Some(0), true), (400, Some(x), false), (450, Some(x | b), false), (500, Some(0), false), (750, Some(0), true)]);
        run(&[(0, Some(0), false), (300, Some(0), true), (400, None, false), (500, Some(0), false), (750, Some(0), true)]);
    }

    #[test]
    fn the_volume_turns_once_and_then_again_while_held() {
        let (lb, rb) = (XINPUT_GAMEPAD_LEFT_SHOULDER.0, XINPUT_GAMEPAD_RIGHT_SHOULDER.0);
        let (start, mut dial) = (Instant::now(), Dial::default());
        for (ms, buttons, want) in [
            (0, 0, None),
            (10, rb, Some(true)),
            (400, rb, None),
            (460, rb, Some(true)),
            (500, rb, None),
            (580, rb, Some(true)),
            (590, lb, Some(false)),
            (600, 0, None),
            (610, lb, Some(false)),
            (620, lb | rb, None),
        ] {
            let pad = keyboard::Pad { buttons, ..Default::default() };
            assert_eq!(dial.step(&pad, start + Duration::from_millis(ms)), want, "at {ms}");
        }
    }

    #[test]
    fn the_mixer_is_walked_and_left() {
        let rest = keyboard::Pad::default();
        let b = |b: XINPUT_GAMEPAD_BUTTON_FLAGS| keyboard::Pad { buttons: b.0, ..rest };
        let stick = |x: f32, y: f32| keyboard::Pad { sticks: [(x, y), (0.0, 0.0)], ..rest };
        assert_eq!(pick(1, 3, &rest, &b(XINPUT_GAMEPAD_DPAD_DOWN)), Pick::Stay(2));
        assert_eq!(pick(2, 3, &rest, &b(XINPUT_GAMEPAD_DPAD_DOWN)), Pick::Stay(2));
        assert_eq!(pick(0, 0, &rest, &stick(0.0, -0.9)), Pick::Stay(0));
        assert_eq!(pick(1, 3, &rest, &stick(0.1, 0.9)), Pick::Stay(0));
        assert_eq!(pick(1, 3, &b(XINPUT_GAMEPAD_A), &rest), Pick::Mute);
        // Y opened it: letting go of it once does not also close it.
        assert_eq!(pick(1, 3, &rest, &rest), Pick::Stay(1));
        assert_eq!(pick(1, 3, &b(XINPUT_GAMEPAD_B), &rest), Pick::Back);
        assert_eq!(pick(1, 3, &b(XINPUT_GAMEPAD_Y), &rest), Pick::Back);
        // Left and right turn it.
        assert_eq!(Dial::default().step(&sideways(&stick(-0.9, 0.2)), Instant::now()), Some(false));
        assert_eq!(Dial::default().step(&sideways(&b(XINPUT_GAMEPAD_DPAD_RIGHT)), Instant::now()), Some(true));
        assert_eq!(Dial::default().step(&sideways(&stick(0.5, 0.9)), Instant::now()), None);
    }

    #[test]
    fn the_chosen_line_is_always_shown() {
        for lines in 1..9 {
            for at in 0..lines {
                let first = first_line(at, lines);
                assert!((first..first + LINES).contains(&at) && (first == 0 || first + LINES <= lines), "{at} of {lines}");
            }
        }
        assert_eq!((first_line(2, 6), first_line(3, 6), first_line(5, 6)), (0, 1, 2));
    }

    #[test]
    fn the_cards_are_walked_and_chosen_when_let_go() {
        let rest = keyboard::Pad::default();
        let b = |b: XINPUT_GAMEPAD_BUTTON_FLAGS| keyboard::Pad { buttons: b.0, ..rest };
        let stick = |x: f32, y: f32| keyboard::Pad { sticks: [(x, y), (0.0, 0.0)], ..rest };
        let go = |at, places, now| step(at, places, &rest, &now);
        assert_eq!(go((0, 0), 3, b(XINPUT_GAMEPAD_DPAD_RIGHT)), Step::Stay((0, 1)));
        assert_eq!(go((0, 1), 2, b(XINPUT_GAMEPAD_DPAD_RIGHT)), Step::Stay((0, 1)));
        assert_eq!(go((1, 2), 2, b(XINPUT_GAMEPAD_DPAD_RIGHT)), Step::Stay((1, 2)));
        assert_eq!(go((0, 0), 3, b(XINPUT_GAMEPAD_DPAD_LEFT)), Step::Stay((0, 0)));
        assert_eq!(go((0, 1), 2, b(XINPUT_GAMEPAD_DPAD_DOWN)), Step::Stay((1, 1)));
        // Up from the third card, with only two places above.
        assert_eq!(go((1, 2), 2, b(XINPUT_GAMEPAD_DPAD_UP)), Step::Stay((0, 1)));
        // A stick held to the side moves once.
        assert_eq!(go((0, 0), 3, stick(0.9, 0.1)), Step::Stay((0, 1)));
        assert_eq!(go((0, 0), 3, stick(0.2, -0.9)), Step::Stay((1, 0)));
        assert_eq!(step((0, 1), 3, &stick(0.9, 0.0), &stick(1.0, 0.0)), Step::Stay((0, 1)));
        assert_eq!(go((1, 1), 3, b(XINPUT_GAMEPAD_A)), Step::Stay((1, 1)));
        assert_eq!(step((1, 1), 3, &b(XINPUT_GAMEPAD_A), &rest), Step::Done(Some((1, 1))));
        assert_eq!(step((1, 1), 3, &b(XINPUT_GAMEPAD_B), &rest), Step::Done(None));
        assert_eq!(step((1, 1), 3, &b(XINPUT_GAMEPAD_X), &rest), Step::Sound);
        assert_eq!(step((1, 1), 3, &b(XINPUT_GAMEPAD_Y), &rest), Step::Mixer);
    }
}
