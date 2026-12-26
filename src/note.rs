//! The short notice shown over everything on the TV, such as when the sound moves.
use crate::battery::Charge;
use crate::overlay::*;
use std::sync::atomic::{AtomicU32, Ordering::SeqCst};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::RECT;
use windows::core::Result;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Icon {
    None,
    /// The yellow plug.
    Picture,
    /// The red one.
    Sound,
    /// The red one, out of its socket.
    NoSound,
    /// The yellow one, out of its socket.
    NoPicture,
    Battery,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Note {
    pub icon: Icon,
    pub title: String,
    pub more: String,
}

impl Note {
    pub fn new(icon: Icon, title: impl Into<String>, more: impl Into<String>) -> Self {
        Self { icon, title: title.into(), more: more.into() }
    }
}

/// The latest one. An older one goes away when this moves on.
static LATEST: AtomicU32 = AtomicU32::new(0);

/// Shows one line for a moment, in place of any earlier notice.
pub fn show(text: String) {
    tell(Note::new(Icon::None, text, ""));
}

pub fn tell(n: Note) {
    let mine = LATEST.fetch_add(1, SeqCst) + 1;
    std::thread::spawn(move || {
        let _ = run(&n, mine);
    });
}

/// Time to look up, find it and read it.
fn time_for(n: &Note) -> Duration {
    let long = (n.title.chars().count() + n.more.chars().count()) as u64;
    Duration::from_millis((1500 + long * 45).min(6000))
}

fn run(n: &Note, mine: u32) -> Result<()> {
    let c = canvas(n)?;
    let (start, whole) = (Instant::now(), time_for(n));
    c.draw(1.0, |c| draw(c, n))?;
    c.show();
    while start.elapsed() < whole && LATEST.load(SeqCst) == mine {
        rest(60);
    }
    Ok(())
}

const TITLE: (f32, i32) = (23.0, 600);
const MORE: (f32, i32) = (18.0, 400);
/// Between the edge and the words, and what an icon takes.
const SIDE: f32 = 30.0;
const ICON: f32 = 64.0;

fn high(n: &Note) -> f32 {
    if n.more.is_empty() { 58.0 } else { 82.0 }
}

/// As wide as its words, high up in the middle of the screen.
fn canvas(n: &Note) -> Result<Canvas> {
    let (r, k) = (screen(), scale_of(screen()));
    let words = Canvas::new(RECT { left: r.left, top: r.top, right: r.left + 1, bottom: r.top + 1 }, k, true)?;
    let words = words.measure(&n.title, TITLE.0, TITLE.1)?.max(words.measure(&n.more, MORE.0, MORE.1)?) + 2.0;
    let icon = if n.icon == Icon::None { 0.0 } else { ICON - 6.0 };
    let width = (words + icon + SIDE * 2.0).min((r.right - r.left) as f32 / k - 80.0);
    let (w, h) = ((width * k) as i32, (high(n) * k) as i32);
    let (x, y) = ((r.left + r.right - w) / 2, r.top + (32.0 * k) as i32);
    Canvas::new(RECT { left: x, top: y, right: x + w, bottom: y + h }, k, true)
}

fn draw(c: &Canvas, n: &Note) -> Result<()> {
    let (w, h) = (c.width(), c.height());
    c.fill(rect(0.0, 0.0, w, h), 12.0, FLOOR, 0.97)?;
    let left = if n.icon == Icon::None { SIDE } else { SIDE + ICON - 6.0 };
    let y = (h - 30.0) / 2.0;
    icon(c, n.icon, SIDE - 6.0, y)?;
    let at = if n.icon == Icon::None { At::Middle } else { At::Left };
    let words = w - left - SIDE + 2.0;
    if n.more.is_empty() {
        return c.text(&n.title, rect(left, 0.0, words, h), TITLE.0, TITLE.1, at, INK);
    }
    c.text(&n.title, rect(left, 13.0, words, 30.0), TITLE.0, TITLE.1, at, INK)?;
    c.text(&n.more, rect(left, 43.0, words, 24.0), MORE.0, MORE.1, at, INK_2)
}

/// In a space of 46 × 30.
fn icon(c: &Canvas, i: Icon, x: f32, y: f32) -> Result<()> {
    let r = |a: f32, b: f32, w: f32, h: f32| rect(x + a, y + b, w, h);
    match i {
        Icon::None => Ok(()),
        Icon::Picture | Icon::Sound => {
            let paint = if i == Icon::Sound { SOUND } else { PICTURE };
            c.fill(r(0.0, 11.5, 16.0, 7.0), 0.0, paint, 1.0)?;
            c.fill(r(14.0, 4.0, 18.0, 22.0), 4.0, paint, 1.0)?;
            c.fill(r(32.0, 9.0, 10.0, 12.0), 0.0, INK_2, 1.0)
        }
        Icon::NoSound | Icon::NoPicture => {
            let paint = if i == Icon::NoSound { SOUND } else { PICTURE };
            c.fill(r(0.0, 11.5, 12.0, 7.0), 0.0, paint, 1.0)?;
            c.fill(r(10.0, 4.0, 14.0, 22.0), 4.0, paint, 1.0)?;
            c.fill(r(24.0, 9.0, 7.0, 12.0), 0.0, INK_2, 1.0)?;
            c.fill(r(35.5, 5.0, 3.0, 20.0), 0.0, 0x7f93c2, 1.0)?;
            c.fill(r(41.5, 5.0, 3.0, 20.0), 0.0, 0x7f93c2, 1.0)
        }
        Icon::Battery => battery(c, x + 2.0, y + 4.0, 22.0, Charge::step(0)),
    }
}

/// A battery `high` tall, as full as the controller says.
pub fn battery(c: &Canvas, x: f32, y: f32, high: f32, b: Charge) -> Result<()> {
    let k = high / 22.0;
    let r = |a: f32, b: f32, w: f32, h: f32| rect(x + a * k, y + b * k, w * k, h * k);
    c.outline(r(0.0, 0.0, 38.0, 22.0), 5.0 * k, 3.0 * k, INK_2)?;
    c.fill(r(39.5, 7.0, 4.0, 8.0), 1.5 * k, INK_2, 1.0)?;
    let full = b.percent.map_or(f32::from(b.level) / 3.0, |p| f32::from(p) / 100.0);
    let paint = if b.low() { WARN } else { INK_2 };
    // Never quite empty: it is still on. Without a percentage, low is always the same sliver.
    let wide = if b.percent.is_none() && b.level <= 1 { 7.0 } else { (28.0 * full).max(4.0) };
    c.fill(r(5.0, 5.0, wide, 12.0), 1.5 * k, paint, 1.0)
}

/// Drawn into a file, for `--overlay`.
pub fn picture(n: &Note, path: &str) -> Result<()> {
    let c = canvas(n)?;
    c.draw(1.0, |c| draw(c, n))?;
    let _ = c.save(path);
    Ok(())
}
