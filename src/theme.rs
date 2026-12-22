//! The room by day and by night. Yellow is always the picture and red always the sound, as on RCA
//! plugs. `room.rs` has the colours for when the lights are out and the TV is on.
use rune::{Color, TextStyle};
use std::ops::Deref;
use std::sync::LazyLock;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use rune_kit::{Kit, PaletteFocus, PaletteSeed};

pub const FONTS: &[&[u8]] = &[
    include_bytes!("../assets/fonts/AtkinsonHyperlegibleNext.ttf"),
    include_bytes!("../assets/fonts/JetBrainsMono-Regular.ttf"),
    include_bytes!("../assets/fonts/JetBrainsMono-Medium.ttf"),
];
pub const FAMILIES: (&str, &str) = ("Atkinson Hyperlegible Next", "JetBrains Mono");

pub fn rgb(v: u32) -> Color {
    // Rune keeps colours in linear light.
    let c = |shift: u32| {
        let s = ((v >> shift) & 0xff) as f32 / 255.0;
        if s <= 0.04045 { s / 12.92 } else { ((s + 0.055) / 1.055).powf(2.4) }
    };
    Color { r: c(16), g: c(8), b: c(0), a: 1.0 }
}

static NIGHT: AtomicBool = AtomicBool::new(false);

/// Chooses the colours below. Called as each frame starts, on the window's thread.
pub fn set_night(on: bool) {
    NIGHT.store(on, Relaxed);
}

pub fn night() -> bool {
    NIGHT.load(Relaxed)
}

/// A colour by day and the one that takes its place by night.
pub struct Paint(LazyLock<[Color; 2]>);

impl Deref for Paint {
    type Target = Color;
    fn deref(&self) -> &Color {
        &self.0[night() as usize]
    }
}

macro_rules! paint {
    ($day:literal, $night:literal) => {
        Paint(LazyLock::new(|| [rgb($day), rgb($night)]))
    };
}

pub static CANVAS: Paint = paint!(0xe4edf1, 0x14232c);
pub static WALL: Paint = paint!(0xbcd2dd, 0x223a47);
pub static PANEL: Paint = paint!(0xf7fafb, 0x1e333f);
pub static INK: Paint = paint!(0x10222d, 0xe6eff3);
pub static INK_2: Paint = paint!(0x34505f, 0xb6c8d2);
pub static INK_3: Paint = paint!(0x48616f, 0x9bb0bc);
/// A switch that is off.
pub static OFF: Paint = paint!(0x6a8391, 0x64808f);
/// Something to look at. Its red is not the sound cable's, so it reads as text.
pub static WARN: Paint = paint!(0x98102a, 0xff9aa8);
pub static PICTURE: Paint = paint!(0xffc71f, 0xffc71f);
pub static SOUND: Paint = paint!(0xef3d56, 0xef3d56);

pub fn line() -> Color {
    INK.alpha(0.12)
}

/// The edge of a key or a mark.
pub fn edge() -> Color {
    INK.alpha(0.35)
}

pub fn kit() -> Kit {
    let mut k = Kit::from_palette_focus(PaletteSeed { bg: *CANVAS, fg: *INK, accent: *INK }, PaletteFocus::Custom(*INK_2));
    k.c.layer_01 = *PANEL;
    k.c.border_muted = line();
    // The edge of a field. The fields have no other edge, and by night a faint one is lost.
    k.c.border_base = if night() { INK.alpha(0.3) } else { line() };
    k.c.border_strong = edge();
    k.c.text_base = *INK;
    k.c.text_muted = *INK_2;
    k.c.text_faint = *INK_3;
    k.radius.sm = 8.0;
    k.radius.md = 10.0;
    k.radius.lg = 16.0;
    k
}

pub fn headline() -> TextStyle {
    TextStyle::new(30.0, 600.0).tracking(-0.6).lh(38.0)
}
/// The name over a group of settings or buttons.
pub fn group_name() -> TextStyle {
    TextStyle::new(17.0, 600.0).lh(26.0)
}
pub fn body() -> TextStyle {
    TextStyle::new(14.0, 400.0).lh(21.0)
}
pub fn label() -> TextStyle {
    TextStyle::new(14.0, 500.0).lh(20.0)
}
pub fn small() -> TextStyle {
    TextStyle::new(12.5, 400.0).lh(18.0)
}
pub fn mono() -> TextStyle {
    TextStyle::new(11.0, 500.0).mono().features("'tnum' 1")
}
