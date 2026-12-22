//! What the TV shows while Big Picture opens and the screens change: the two cables, on their way
//! to where the picture and the sound go. It hides the blinking and the desktop behind it.
use crate::engine::Cmd;
use crate::overlay::*;
use crate::{keyboard, sys};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::mpsc::Sender;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::RECT;
use windows::Win32::UI::Input::XboxController::XINPUT_GAMEPAD_B;
use windows::core::Result;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Content {
    /// The screen to cover, by its id.
    pub tv: String,
    pub picture: (String, String),
    pub sound: (String, String),
}

static NOW: Mutex<Option<Content>> = Mutex::new(None);
static RUNNING: AtomicBool = AtomicBool::new(false);
/// Long enough to be read, and never in the way for ever.
const AT_LEAST: Duration = Duration::from_millis(1600);
const AT_MOST: Duration = Duration::from_secs(60);

fn now() -> std::sync::MutexGuard<'static, Option<Content>> {
    NOW.lock().unwrap_or_else(|e| e.into_inner())
}

/// Shows it, or changes what it says. B sends `Cmd::Cancel` and closes it.
pub fn show(c: Content, tx: Option<Sender<Cmd>>) {
    *now() = Some(c);
    if !RUNNING.swap(true, SeqCst) {
        std::thread::spawn(move || {
            let _ = run(tx);
            *now() = None;
            RUNNING.store(false, SeqCst);
        });
    }
}

/// Goes away once it has been there long enough to read.
pub fn close() {
    *now() = None;
}

fn run(tx: Option<Sender<Cmd>>) -> Result<()> {
    let start = Instant::now();
    let still = !moves();
    let mut made: Option<(RECT, Canvas)> = None;
    let mut said = now().clone().unwrap_or_default();
    let mut cancel = Cancel::Held;
    let (mut looked, mut place): (Option<Instant>, Option<RECT>) = (None, None);
    let mut last = -1.0;
    loop {
        let want = now().clone();
        if start.elapsed() > AT_MOST || (want.is_none() && start.elapsed() > AT_LEAST) {
            return Ok(());
        }
        let changed = want.as_ref().is_some_and(|w| *w != said);
        if let Some(w) = want {
            said = w;
        }
        // The TV may move among the screens, or change size, under it.
        if looked.is_none_or(|t| t.elapsed() > Duration::from_millis(120)) {
            looked = Some(Instant::now());
            place = sys::screens().ok().and_then(|all| all.iter().find(|s| s.id == said.tv).map(|s| s.rect()));
        }
        let t = if still { 1.0 } else { start.elapsed().as_secs_f32() / 1.3 };
        match place {
            None => made = None,
            Some(r) => {
                let new = made.as_ref().is_none_or(|m| m.0 != r);
                if new {
                    made = Some((r, Canvas::new(r, scale_of(r), true)?));
                }
                if (new || changed || t.min(1.0) != last)
                    && let Some((_, c)) = &made
                {
                    c.draw(1.0, |c| draw(c, &said, t))?;
                    c.show();
                    last = t.min(1.0);
                }
            }
        }
        rest(if t < 1.0 { 16 } else { 40 });
        // B has to go down and up while this is here; one held from before does not count.
        let b = keyboard::read_pad().is_some_and(|p| p.buttons & XINPUT_GAMEPAD_B.0 != 0);
        match (cancel, b) {
            (Cancel::Held, false) => cancel = Cancel::Free,
            (Cancel::Free, true) => cancel = Cancel::Down,
            (Cancel::Down, false) => {
                if let Some(tx) = &tx {
                    let _ = tx.send(Cmd::Cancel);
                }
                return Ok(());
            }
            _ => {}
        }
    }
}

#[derive(Clone, Copy)]
enum Cancel {
    Held,
    Free,
    Down,
}

fn draw(c: &Canvas, p: &Content, t: f32) -> Result<()> {
    let (w, h) = (c.width(), c.height());
    // The room runs to the edges of any screen, and what matters stays in the middle.
    let (x, y) = ((w - BASE.0) / 2.0, (h - BASE.1) / 2.0);
    c.fill(rect(0.0, 0.0, w, h), 0.0, WALL, 1.0)?;
    c.fill(rect(0.0, y + 560.0, w, h - y - 560.0), 0.0, FLOOR, 1.0)?;
    c.fill(rect(0.0, y + 560.0, w, 8.0), 0.0, SKIRTING, 1.0)?;
    let run = |low: f32, turn: f32, high: f32| [(-20.0, y + low), (x + turn, y + low), (x + turn, y + high), (x + 668.0, y + high)];
    for (line, paint, late) in [(run(628.0, 560.0, 236.0), PICTURE, 0.0), (run(672.0, 610.0, 404.0), SOUND, 0.25)] {
        c.cable(&line, 1.0, 26.0, CASING)?;
        c.cable(&line, ease((t - late) / (1.0 - late)), 13.0, paint)?;
        let high = line[3].1;
        c.fill(rect(x + 664.0, high - 24.0, 34.0, 48.0), 6.0, CASING, 1.0)?;
        c.fill(rect(x + 698.0, high - 14.0, 16.0, 28.0), 0.0, INK_2, 1.0)?;
    }
    // The translation chooses where its two lines break.
    for (i, line) in crate::i18n::t("Opening\nBig Picture").lines().enumerate() {
        let size = 64.0 * 480.0 / c.measure(line, 64.0, 600)?.max(480.0);
        c.text(line, rect(x + 72.0, y + 72.0 + i as f32 * 70.0, 480.0, 70.0), size, 600, At::Left, INK)?;
    }
    for (y, (name, more)) in [(y + 188.0, &p.picture), (y + 356.0, &p.sound)] {
        // A long name gets smaller letters before it is cut.
        let size = (36.0 * 478.0 / c.measure(name, 36.0, 600)?.max(478.0)).max(26.0);
        c.text(name, rect(x + 744.0, y, 480.0, 46.0), size, 600, At::Left, INK)?;
        c.text(more, rect(x + 744.0, y + 46.0, 480.0, 32.0), 23.0, 400, At::Left, INK_2)?;
    }
    c.key("B", rect(x + 1088.0, y + 624.0, 40.0, 40.0), SKIRTING, INK, 18.0)?;
    let cancel = crate::i18n::t("Cancel");
    let wide = (c.measure(cancel, 22.0, 400)? + 2.0).max(90.0);
    c.text(cancel, rect(x + 1142.0, y + 624.0, wide, 40.0), 22.0, 400, At::Left, INK)
}

pub fn picture(p: &Content, path: &str) -> Result<()> {
    let r = screen();
    let c = Canvas::new(r, scale_of(r), true)?;
    c.draw(1.0, |c| draw(c, p, 1.0))?;
    let _ = c.save(path);
    Ok(())
}
