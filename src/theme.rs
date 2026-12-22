//! Daylight in the room. Yellow is always the picture and red always the sound, as on RCA plugs.
//! `room.rs` has the colours for when the lights are out.
use rune::{Color, TextStyle};
use std::sync::LazyLock;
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

pub static CANVAS: LazyLock<Color> = LazyLock::new(|| rgb(0xe4edf1));
pub static WALL: LazyLock<Color> = LazyLock::new(|| rgb(0xbcd2dd));
pub static PANEL: LazyLock<Color> = LazyLock::new(|| rgb(0xf7fafb));
pub static INK: LazyLock<Color> = LazyLock::new(|| rgb(0x10222d));
pub static INK_2: LazyLock<Color> = LazyLock::new(|| rgb(0x34505f));
pub static INK_3: LazyLock<Color> = LazyLock::new(|| rgb(0x48616f));
/// Something to look at. Darker than the sound cable, so it reads as text.
pub static WARN: LazyLock<Color> = LazyLock::new(|| rgb(0x98102a));
pub static PICTURE: LazyLock<Color> = LazyLock::new(|| rgb(0xffc71f));
pub static SOUND: LazyLock<Color> = LazyLock::new(|| rgb(0xef3d56));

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
    k.c.border_base = line();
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
