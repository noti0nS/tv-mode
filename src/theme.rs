//! Same family as Cadence Echo: graphite and white. One hue, the warm light of a TV that is on.
use rune::{Color, TextStyle};
use std::sync::LazyLock;
use rune_kit::{Kit, PaletteFocus, PaletteSeed};

pub const FONTS: &[&[u8]] = &[
    include_bytes!("../assets/fonts/Inter-Light.ttf"),
    include_bytes!("../assets/fonts/Inter-Regular.ttf"),
    include_bytes!("../assets/fonts/Inter-Medium.ttf"),
    include_bytes!("../assets/fonts/Inter-SemiBold.ttf"),
    include_bytes!("../assets/fonts/JetBrainsMono-Regular.ttf"),
    include_bytes!("../assets/fonts/JetBrainsMono-Medium.ttf"),
];
pub const FAMILIES: (&str, &str) = ("Inter", "JetBrains Mono");

fn rgb(v: u32) -> Color {
    // Rune keeps colours in linear light.
    let c = |shift: u32| {
        let s = ((v >> shift) & 0xff) as f32 / 255.0;
        if s <= 0.04045 { s / 12.92 } else { ((s + 0.055) / 1.055).powf(2.4) }
    };
    Color { r: c(16), g: c(8), b: c(0), a: 1.0 }
}

pub static CANVAS: LazyLock<Color> = LazyLock::new(|| rgb(0x0b0b0c));
pub static PANEL: LazyLock<Color> = LazyLock::new(|| rgb(0x151517));
pub static SCREEN: LazyLock<Color> = LazyLock::new(|| rgb(0x1d1d20));
pub static INK: LazyLock<Color> = LazyLock::new(|| rgb(0xededef));
pub static INK_2: LazyLock<Color> = LazyLock::new(|| rgb(0xa1a1a6));
pub static INK_3: LazyLock<Color> = LazyLock::new(|| rgb(0x828288));
pub static GLOW: LazyLock<Color> = LazyLock::new(|| rgb(0xffb45c));
pub static GLOW_INK: LazyLock<Color> = LazyLock::new(|| rgb(0x2a1803));

pub fn line() -> Color {
    Color::WHITE.alpha(0.08)
}

pub fn kit() -> Kit {
    let mut k = Kit::from_palette_focus(PaletteSeed { bg: *CANVAS, fg: *INK, accent: *INK }, PaletteFocus::Custom(*INK_2));
    k.c.layer_01 = *PANEL;
    k.c.border_muted = line();
    k.c.border_base = line();
    k.c.border_strong = Color::WHITE.alpha(0.14);
    k.c.text_base = *INK;
    k.c.text_muted = *INK_2;
    k.c.text_faint = *INK_3;
    k.radius.sm = 8.0;
    k.radius.md = 10.0;
    k.radius.lg = 16.0;
    k
}

pub fn headline() -> TextStyle {
    TextStyle::new(30.0, 300.0).tracking(-0.3).lh(38.0)
}
pub fn body() -> TextStyle {
    TextStyle::new(14.0, 400.0).lh(21.0)
}
pub fn label() -> TextStyle {
    TextStyle::new(14.0, 500.0).lh(20.0)
}
pub fn small() -> TextStyle {
    TextStyle::new(12.0, 400.0).lh(17.0)
}
pub fn mono() -> TextStyle {
    TextStyle::new(11.0, 500.0).mono().features("'tnum' 1")
}
