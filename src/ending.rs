//! The question at the end: back to the desk, sleep or turn off. It takes the focus, so most games
//! stop listening to the controller, and what Steam makes up from the buttons is kept out.
use crate::engine::{Cmd, End};
use crate::overlay::*;
use crate::{keyboard, sys};
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::mpsc::Sender;
use std::time::{Duration, Instant};
use windows::Win32::UI::Input::XboxController::*;
use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, SetForegroundWindow};
use windows::core::Result;

const CHOICES: [(End, &str, &str); 3] = [
    (End::Desk, "Back to the desk", "Big Picture closes. The screens and the sound go back to where they were."),
    (End::Sleep, "Sleep", "The screens go back, then the PC sleeps. An open game stays open."),
    (End::TurnOff, "Turn off", "Everything closes and the PC shuts down."),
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

fn run(game: Option<&str>) -> Result<Option<End>> {
    let r = screen();
    let c = Canvas::new(r, scale_of(r), false)?;
    let before = unsafe { GetForegroundWindow() };
    let mut at = 0;
    c.draw(1.0, |c| draw(c, game, at))?;
    c.show();
    sys::may_take_the_front();
    let _ = unsafe { SetForegroundWindow(c.window) };
    let hooks = keyboard::Hooks::new()?;
    // The buttons that opened it, Xbox and B, count only after they are let go.
    let (mut was, mut free) = (keyboard::Pad::default(), false);
    let mut gone: Option<Instant> = None;
    let chosen = loop {
        rest(8);
        let Some(pad) = keyboard::read_pad() else {
            // A controller that switched itself off would leave the question there for ever.
            if gone.get_or_insert_with(Instant::now).elapsed() > Duration::from_secs(5) {
                break None;
            }
            continue;
        };
        gone = None;
        if !free {
            free = pad.buttons == 0;
            was = pad;
            continue;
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
    c.text("Done for today?", rect(x, top + 40.0, 800.0, 48.0), 40.0, 600, At::Left, INK)?;
    let note = game.map_or("Your screens and sound go back first.".into(), |g| format!("{g} is still open. Save your game first."));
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
        c.text(name, rect(left + 26.0, top + 170.0, WIDE - 52.0, 34.0), 26.0, 600, At::Left, ink)?;
        c.lines(more, rect(left + 26.0, top + 210.0, WIDE - 48.0, 60.0), 19.0, 400, ink)?;
    }
    let y = top + 316.0;
    c.key("A", rect(x, y, 40.0, 40.0), SKIRTING, INK, 18.0)?;
    c.text("Choose", rect(x + 52.0, y, 90.0, 40.0), 20.0, 400, At::Left, INK)?;
    c.key("B", rect(x + 150.0, y, 40.0, 40.0), SKIRTING, INK, 18.0)?;
    c.text(if game.is_some() { "Keep playing" } else { "Stay here" }, rect(x + 202.0, y, 200.0, 40.0), 20.0, 400, At::Left, INK)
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
