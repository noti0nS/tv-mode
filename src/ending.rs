//! The question at the end: back to the desk, sleep or turn off. It takes the focus, so most games
//! stop listening to the controller, and what Steam makes up from the buttons is kept out.
use crate::engine::{Cmd, End};
use crate::i18n::{t, tf};
use crate::overlay::*;
use crate::{keyboard, sys};
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::mpsc::Sender;
use std::time::{Duration, Instant};
use windows::Win32::UI::Input::XboxController::*;
use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, SetForegroundWindow};
use windows::core::Result;

const CHOICES: [(End, &str, &str); 3] = [
    (End::Desk, crate::tn!("Back to the desk"), crate::tn!("Big Picture closes. The screens and the sound go back to where they were.")),
    (End::Sleep, crate::tn!("Sleep"), crate::tn!("The screens go back, then the PC sleeps. An open game stays open.")),
    (End::TurnOff, crate::tn!("Turn off"), crate::tn!("Everything closes and the PC shuts down.")),
];

static OPEN: AtomicBool = AtomicBool::new(false);

pub fn is_open() -> bool {
    OPEN.load(SeqCst)
}

/// Asks. `game` is the one still open.
pub fn ask(game: Option<String>, tx: Sender<Cmd>) {
    if OPEN.swap(true, SeqCst) {
        return;
    }
    std::thread::spawn(move || {
        let chosen = run(game.as_deref());
        OPEN.store(false, SeqCst);
        if let Ok(Some(e)) = chosen {
            let _ = tx.send(Cmd::End(e));
        }
    });
}

#[derive(Debug, PartialEq)]
enum Step {
    Stay(usize),
    Done(Option<usize>),
}

/// What a change on the controller does. A and B count when let go, so nothing behind gets them.
fn step(at: usize, was: &keyboard::Pad, now: &keyboard::Pad) -> Step {
    let went = |b: XINPUT_GAMEPAD_BUTTON_FLAGS| now.buttons & b.0 != 0 && was.buttons & b.0 == 0;
    let left = |b: XINPUT_GAMEPAD_BUTTON_FLAGS| now.buttons & b.0 == 0 && was.buttons & b.0 != 0;
    let push = |p: &keyboard::Pad| if p.sticks[0].0 > 0.6 { 1 } else if p.sticks[0].0 < -0.6 { -1 } else { 0 };
    let stick = if push(was) == 0 { push(now) } else { 0 };
    if left(XINPUT_GAMEPAD_A) {
        Step::Done(Some(at))
    } else if left(XINPUT_GAMEPAD_B) {
        Step::Done(None)
    } else if went(XINPUT_GAMEPAD_DPAD_RIGHT) || stick > 0 {
        Step::Stay((at + 1).min(CHOICES.len() - 1))
    } else if went(XINPUT_GAMEPAD_DPAD_LEFT) || stick < 0 {
        Step::Stay(at.saturating_sub(1))
    } else {
        Step::Stay(at)
    }
}

/// How long everything has to be let go before the buttons answer the question.
const QUIET: Duration = Duration::from_millis(250);

/// Whether the press that opened the question is over. Steam can drop the buttons for an instant and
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

fn run(game: Option<&str>) -> Result<Option<End>> {
    let r = screen();
    let c = Canvas::new(r, scale_of(r), false)?;
    let before = unsafe { GetForegroundWindow() };
    let mut at = 0;
    c.draw(1.0, |c| draw(c, game, at))?;
    c.show();
    let hooks = keyboard::Hooks::new()?;
    let (mut was, mut open, mut front) = (keyboard::Pad::default(), Rest::default(), false);
    let mut gone: Option<Instant> = None;
    let chosen = loop {
        rest(8);
        let pad = keyboard::read_pad();
        let free = open.step(pad.as_ref(), Instant::now());
        let Some(pad) = pad else {
            // A controller that switched itself off would leave the question there for ever.
            if gone.get_or_insert_with(Instant::now).elapsed() > Duration::from_secs(5) {
                break None;
            }
            continue;
        };
        gone = None;
        if !free {
            was = pad;
            continue;
        }
        if !front {
            // Only now: with the buttons still down, a new window in front makes Steam change layouts
            // in the middle of the press.
            front = true;
            sys::may_take_the_front();
            let _ = unsafe { SetForegroundWindow(c.window) };
        }
        match step(at, &was, &pad) {
            Step::Done(i) => break i.map(|i| CHOICES[i].0),
            Step::Stay(i) if i != at => {
                at = i;
                c.draw(1.0, |c| draw(c, game, at))?;
            }
            Step::Stay(_) => {}
        }
        was = pad;
    };
    if chosen.is_none() && !before.is_invalid() {
        sys::bring_back(before);
    }
    drop(c);
    keyboard::let_go();
    drop(hooks);
    Ok(chosen)
}

fn draw(c: &Canvas, game: Option<&str>, at: usize) -> Result<()> {
    let (w, h) = (c.width(), c.height());
    c.fill(rect(0.0, 0.0, w, h), 0.0, CASING, 0.55)?;
    let (x, top) = ((w - BASE.0) / 2.0 + 56.0, h - 386.0);
    c.fill(rect(0.0, top, w, 386.0), 0.0, FLOOR, 1.0)?;
    c.fill(rect(0.0, top, w, 8.0), 0.0, SKIRTING, 1.0)?;
    c.text(t("Done for today?"), rect(x, top + 40.0, 800.0, 48.0), 40.0, 600, At::Left, INK)?;
    let note = game.map_or_else(|| t("Your screens and sound go back first.").into(), |g| tf("{game} is still open. Save your game first.", &[("game", g)]));
    c.text(&note, rect(x, top + 92.0, 1168.0, 30.0), 22.0, 400, At::Left, INK_2)?;
    const WIDE: f32 = (1168.0 - 40.0) / 3.0;
    for (i, (_, name, more)) in CHOICES.iter().enumerate() {
        let left = x + i as f32 * (WIDE + 20.0);
        let r = rect(left, top + 148.0, WIDE, 142.0);
        let on = i == at;
        c.fill(r, 8.0, if on { LIT } else { WALL }, 1.0)?;
        if !on {
            c.outline(r, 8.0, 2.0, EDGE)?;
        }
        let ink = if on { ON_LIT } else { INK };
        c.text(t(name), rect(left + 26.0, top + 170.0, WIDE - 52.0, 34.0), 26.0, 600, At::Left, ink)?;
        // A long one gets smaller letters, to stay inside its box.
        let more = t(more);
        let size = if c.measure(more, 19.0, 400)? > (WIDE - 48.0) * 2.2 { 16.0 } else { 19.0 };
        c.lines(more, rect(left + 26.0, top + 210.0, WIDE - 48.0, 60.0), size, 400, ink)?;
    }
    let y = top + 316.0;
    c.key("A", rect(x, y, 40.0, 40.0), SKIRTING, INK, 18.0)?;
    let choose = t("Choose");
    let wide = (c.measure(choose, 20.0, 400)? + 2.0).max(90.0);
    c.text(choose, rect(x + 52.0, y, wide, 40.0), 20.0, 400, At::Left, INK)?;
    let b = x + 60.0 + wide;
    c.key("B", rect(b, y, 40.0, 40.0), SKIRTING, INK, 18.0)?;
    let back = if game.is_some() { t("Keep playing") } else { t("Stay here") };
    c.text(back, rect(b + 52.0, y, 400.0, 40.0), 20.0, 400, At::Left, INK)
}

pub fn picture(game: Option<&str>, path: &str) -> Result<()> {
    let r = screen();
    let c = Canvas::new(r, scale_of(r), true)?;
    c.draw(1.0, |c| draw(c, game, 0))?;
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
    fn the_choices_are_walked_and_chosen_when_let_go() {
        let rest = keyboard::Pad::default();
        let b = |b: XINPUT_GAMEPAD_BUTTON_FLAGS| keyboard::Pad { buttons: b.0, ..rest };
        let stick = |x: f32| keyboard::Pad { sticks: [(x, 0.0), (0.0, 0.0)], ..rest };
        assert_eq!(step(0, &rest, &b(XINPUT_GAMEPAD_DPAD_RIGHT)), Step::Stay(1));
        assert_eq!(step(2, &rest, &b(XINPUT_GAMEPAD_DPAD_RIGHT)), Step::Stay(2));
        assert_eq!(step(0, &rest, &b(XINPUT_GAMEPAD_DPAD_LEFT)), Step::Stay(0));
        // A stick held to the side moves once.
        assert_eq!(step(0, &rest, &stick(0.9)), Step::Stay(1));
        assert_eq!(step(1, &stick(0.9), &stick(1.0)), Step::Stay(1));
        assert_eq!(step(1, &rest, &b(XINPUT_GAMEPAD_A)), Step::Stay(1));
        assert_eq!(step(1, &b(XINPUT_GAMEPAD_A), &rest), Step::Done(Some(1)));
        assert_eq!(step(1, &b(XINPUT_GAMEPAD_B), &rest), Step::Done(None));
    }
}
