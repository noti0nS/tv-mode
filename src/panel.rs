//! The panel shown while the Xbox button is held: where you are, where the sound is and what the
//! other buttons do. A cable runs from A to the place on the TV and from X to the sound, as in
//! the room. It takes no focus and blocks nothing: Steam already keeps the buttons pressed
//! together with the Xbox button for itself.
use crate::i18n::t;
use crate::overlay::*;
use crate::shortcuts::Button;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use windows::Win32::Foundation::RECT;
use windows::core::Result;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Content {
    /// What is running, and for how long.
    pub title: String,
    pub more: String,
    /// 0 to 3. None when the controller does not say, or has a cable.
    pub battery: Option<u8>,
    pub clock: String,
    pub places: Vec<String>,
    pub place: usize,
    pub sounds: Vec<String>,
    pub sound: Option<usize>,
    pub volume: Option<u8>,
    /// Your own shortcuts, and what each one is called.
    pub keys: Vec<(Button, String)>,
    pub hint: String,
}

static NOW: Mutex<Option<Content>> = Mutex::new(None);
static RUNNING: AtomicBool = AtomicBool::new(false);

fn now() -> std::sync::MutexGuard<'static, Option<Content>> {
    NOW.lock().unwrap_or_else(|e| e.into_inner())
}

pub fn is_open() -> bool {
    now().is_some()
}

/// Opens the panel, or changes what it says.
pub fn show(c: Content) {
    *now() = Some(c);
    if !RUNNING.swap(true, SeqCst) {
        std::thread::spawn(|| {
            // One asked for again just as it closes is picked up here.
            while is_open() {
                if run().is_err() {
                    *now() = None;
                }
            }
            RUNNING.store(false, SeqCst);
        });
    }
}

pub fn close() {
    *now() = None;
}

/// The height it has at the bottom of the screen.
const HIGH: f32 = 296.0;

fn canvas() -> Result<Canvas> {
    let (r, k) = (screen(), scale_of(screen()));
    Canvas::new(RECT { top: r.bottom - (HIGH * k) as i32, ..r }, k, true)
}

fn run() -> Result<()> {
    let c = canvas()?;
    let mut drawn: Option<Content> = None;
    loop {
        let Some(want) = now().clone() else { return Ok(()) };
        if drawn.as_ref() != Some(&want) {
            c.draw(1.0, |c| draw(c, &want))?;
            if drawn.is_none() {
                c.show();
            }
            drawn = Some(want);
        }
        rest(16);
    }
}

fn draw(c: &Canvas, p: &Content) -> Result<()> {
    let w = c.width();
    c.fill(rect(0.0, 0.0, w, HIGH), 0.0, FLOOR, 1.0)?;
    c.fill(rect(0.0, 0.0, w, 8.0), 0.0, SKIRTING, 1.0)?;
    // On a wider screen it stays together in the middle.
    let x = (w - BASE.0) / 2.0;
    let (left, right) = (x + 56.0, x + 1224.0);

    let clock = c.measure(&p.clock, 30.0, 600)? + 2.0;
    c.text(&p.clock, rect(right - clock, 32.0, clock, 38.0), 30.0, 600, At::Right, INK)?;
    let mut side = right - clock - 28.0;
    if let Some(b) = p.battery {
        let says = [t("Controller almost empty"), t("Controller low"), t("Controller half full"), t("Controller full")][b.min(3) as usize];
        let wide = c.measure(says, 19.0, 400)? + 2.0;
        side -= wide;
        c.text(says, rect(side, 32.0, wide, 38.0), 19.0, 400, At::Left, if b <= 1 { WARN } else { INK_2 })?;
        side -= 46.0;
        crate::note::battery(c, side, 43.0, 17.0, b)?;
        side -= 24.0;
    }
    let title = (c.measure(&p.title, 30.0, 600)? + 2.0).min(620.0);
    c.text(&p.title, rect(left, 32.0, title, 38.0), 30.0, 600, At::Left, INK)?;
    c.text(&p.more, rect(left + title + 16.0, 35.0, (side - left - title - 16.0).max(1.0), 38.0), 19.0, 400, At::Left, INK_2)?;

    track(c, left, 90.0, ("A", LIT, ON_LIT), &p.places, Some(p.place))?;
    track(c, left, 162.0, ("X", SOUND, ON_SOUND), &p.sounds, p.sound)?;
    keys(c, x + 880.0, right, p)?;
    c.text(&p.hint, rect(left, 246.0, 1168.0, 26.0), 18.0, 400, At::Left, INK_2)
}

/// A button, and a cable from it to the stop that is chosen.
fn track(c: &Canvas, x: f32, y: f32, (key, paint, ink): (&str, u32, u32), stops: &[String], at: Option<usize>) -> Result<()> {
    const LONG: f32 = 760.0;
    let wide = stops.iter().map(|s| Ok((c.measure(s, 21.0, 600)? + 48.0).min(360.0))).collect::<Result<Vec<_>>>()?;
    let gap = ((LONG - 56.0 - wide.iter().sum::<f32>()) / stops.len().max(1) as f32).max(14.0);
    let middle = y + 28.0;
    let mut from = x + 56.0;
    let mut places = Vec::new();
    for w in &wide {
        places.push((from, from + gap));
        from += gap + w;
    }
    for (i, (a, b)) in places.iter().enumerate() {
        if at.is_some_and(|at| i <= at) {
            c.fill(rect(*a - 2.0, middle - 6.0, b - a + 4.0, 12.0), 0.0, CASING, 1.0)?;
            c.fill(rect(*a - 2.0, middle - 3.0, b - a + 4.0, 6.0), 0.0, paint, 1.0)?;
        } else {
            c.fill(rect(*a, middle - 1.0, b - a, 2.0), 0.0, EDGE, 1.0)?;
        }
    }
    c.key(key, rect(x, y, 56.0, 56.0), paint, ink, 24.0)?;
    for (i, (name, w)) in stops.iter().zip(&wide).enumerate() {
        let (r, here) = (rect(places[i].1, y, *w, 56.0), at == Some(i));
        c.fill(r, 8.0, if here { paint } else { WALL }, 1.0)?;
        if !here {
            c.outline(r, 8.0, 2.0, EDGE)?;
        }
        let words = rect(places[i].1 + 20.0, y, *w - 40.0, 56.0);
        c.text(name, words, 21.0, 600, At::Middle, if here { ink } else { INK })?;
    }
    Ok(())
}

/// The volume and your own shortcuts: one under the other, or in two columns when there are many.
fn keys(c: &Canvas, x: f32, right: f32, p: &Content) -> Result<()> {
    let count = p.keys.len() + p.volume.is_some() as usize;
    let (columns, step, high) = if count <= 3 { (1, 48.0, 40.0) } else { (2, 34.0, 28.0) };
    let wide = (right - x) / columns as f32;
    let (pill, font) = (high * 1.35, high * 0.45);
    let place = |i: usize| (x + (i / 4) as f32 * wide, 90.0 + (i % 4) as f32 * step);
    let mut i = 0;
    if let Some(v) = p.volume {
        let (x, y) = place(0);
        c.key("LS", rect(x, y, pill, high), SKIRTING, INK, font)?;
        let (from, long) = (x + pill + 14.0, wide - pill - 14.0 - if columns == 2 { 20.0 } else { 0.0 });
        c.fill(rect(from, y + high / 2.0 - 5.0, long, 10.0), 5.0, EDGE, 1.0)?;
        if v > 0 {
            c.fill(rect(from, y + high / 2.0 - 5.0, (long * f32::from(v.min(100)) / 100.0).max(10.0), 10.0), 5.0, INK, 1.0)?;
        }
        i = 1;
    }
    for (button, name) in &p.keys {
        let (x, y) = place(i);
        let r = rect(x, y, pill, high);
        match button {
            Button::B => c.key("B", r, SKIRTING, INK, font)?,
            Button::LT => c.key("LT", r, SKIRTING, INK, font)?,
            Button::RightStick => c.key("R3", r, SKIRTING, INK, font)?,
            _ => {
                c.key("", r, SKIRTING, INK, font)?;
                dpad(c, x + pill / 2.0, y + high / 2.0, high * 0.2, *button)?;
            }
        }
        let (room, mut size) = (wide - pill - 24.0, if columns == 1 { 19.0 } else { 16.0 });
        // Other languages run longer: smaller letters before the name is cut.
        if crate::i18n::code() != "en" {
            size *= (room / c.measure(name, size, 400)?.max(room)).max(0.75);
        }
        c.text(name, rect(x + pill + 12.0, y, room, high), size, 400, At::Left, INK)?;
        i += 1;
    }
    Ok(())
}

/// A cross with the pressed arm lit, `s` from its middle to the start of an arm times two.
fn dpad(c: &Canvas, x: f32, y: f32, s: f32, b: Button) -> Result<()> {
    let arm = |dx: f32, dy: f32, on: bool| {
        let r = rect(x + dx * s - s / 2.0, y + dy * s - s / 2.0, s, s);
        c.fill(r, 1.0, if on { INK } else { 0x6177ab }, 1.0)
    };
    arm(0.0, 0.0, false)?;
    arm(0.0, -1.0, b == Button::Up)?;
    arm(0.0, 1.0, b == Button::Down)?;
    arm(-1.0, 0.0, b == Button::Left)?;
    arm(1.0, 0.0, b == Button::Right)
}

pub fn picture(p: &Content, path: &str) -> Result<()> {
    let c = canvas()?;
    c.draw(1.0, |c| draw(c, p))?;
    let _ = c.save(path);
    Ok(())
}
