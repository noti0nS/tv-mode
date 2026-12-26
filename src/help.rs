//! The help screen: every controller button, grouped by where it works.
use crate::i18n::t;
use crate::theme::*;
use crate::ui::App;
use rune::{El, col, el, row, text};
use rune_kit::{Button, ButtonVariant, ControlSize, Kit};

struct Mode {
    name: &'static str,
    how: &'static str,
    keys: &'static [(&'static str, &'static str)],
}

/// Keep in step with `steam/Apply-SteamLayout.ps1` and `keyboard.rs`.
const MODES: &[Mode] = &[
    Mode {
        name: crate::tn!("Anywhere"),
        how: crate::tn!("Hold the Xbox button, then press the other one. Works in Big Picture, in games and on the desktop."),
        keys: &[
            (crate::tn!("Hold Xbox"), crate::tn!("Open Big Picture on the TV, when it is closed. One second is enough")),
            ("Xbox + A", crate::tn!("Go to the desktop, or back to the game or Big Picture")),
            ("Xbox + X", crate::tn!("Switch sound between TV and headset")),
            (crate::tn!("Xbox + Left stick"), crate::tn!("Volume up and down, next and previous track")),
            (crate::tn!("Xbox + Menu"), crate::tn!("Switch to the last window")),
            (crate::tn!("Xbox + View"), crate::tn!("Steam's own keyboard")),
            ("Xbox + Y", crate::tn!("Turn the controller off")),
            ("Xbox + B", crate::tn!("Open the menu: where to go, the sound, the battery and how to end. A tap is enough")),
            (crate::tn!("LB, RB in the menu"), crate::tn!("Volume down and up")),
            (crate::tn!("Y in the menu"), crate::tn!("Mixer: the volume of the game, or of any other program, by itself")),
            (crate::tn!("Your shortcuts"), crate::tn!("Xbox + D-pad, B, LT or a right stick press. Choose what they do in the settings")),
        ],
    },
    Mode {
        name: crate::tn!("On the desktop"),
        how: crate::tn!("Active when Big Picture is closed or minimized. The controller works as a mouse."),
        keys: &[
            (crate::tn!("Right stick"), crate::tn!("Move the mouse")),
            (crate::tn!("Left stick"), crate::tn!("Scroll")),
            ("RT", crate::tn!("Click, or hold to drag")),
            ("LT", crate::tn!("Right-click")),
            ("A", crate::tn!("Click")),
            ("B", crate::tn!("Escape")),
            ("X", crate::tn!("Enter")),
            ("Y", crate::tn!("Open the controller keyboard")),
            (crate::tn!("D-pad"), crate::tn!("Arrow keys")),
            ("RB", crate::tn!("Next field")),
            (crate::tn!("Menu"), crate::tn!("Start menu")),
            (crate::tn!("View"), crate::tn!("See all open windows")),
        ],
    },
    Mode {
        name: crate::tn!("On the desktop, holding LB"),
        how: crate::tn!("Keep LB held down while you press the other button."),
        keys: &[
            ("LB + Y", crate::tn!("Big Picture on the TV")),
            ("LB + X", crate::tn!("Switch sound between TV and headset")),
            ("LB + A", crate::tn!("Play or pause")),
            ("LB + B", crate::tn!("Mute")),
            (crate::tn!("LB + D-pad up, down"), crate::tn!("Volume")),
            (crate::tn!("LB + D-pad left, right"), crate::tn!("Previous and next track")),
        ],
    },
    Mode {
        name: crate::tn!("Controller keyboard"),
        how: crate::tn!("Open it with Y on the desktop, after clicking where you want to type."),
        keys: &[
            (crate::tn!("Left stick, LT"), crate::tn!("Point at a key on the left half, then type it")),
            (crate::tn!("Right stick, RT"), crate::tn!("Point at a key on the right half, then type it")),
            ("A", crate::tn!("Space")),
            ("X", crate::tn!("Delete")),
            ("Y", crate::tn!("Shift. Press twice for caps lock")),
            ("LB", crate::tn!("Accents")),
            ("RB", crate::tn!("Numbers and symbols")),
            (crate::tn!("D-pad"), crate::tn!("Move the text cursor")),
            (crate::tn!("Menu"), crate::tn!("Enter")),
            (crate::tn!("View"), crate::tn!("Tab")),
            ("R3", crate::tn!("Move it with the left stick, size it with the right. R3 or A when done")),
            ("B", crate::tn!("Close the keyboard")),
        ],
    },
    Mode {
        name: crate::tn!("In Big Picture and games"),
        how: crate::tn!("Steam and your game use the controller as usual. Only the Xbox button combinations above reach Bigger Picture."),
        keys: &[],
    },
];

pub fn view(k: &Kit) -> El {
    let mut page = col().key("help").w_full().pt(24.0).gap(28.0).child(
        row()
            .w_full()
            .gap(24.0)
            .center_y()
            .child(
                col()
                    .w(0.0)
                    .grow(1.0)
                    .gap(4.0)
                    .child(text(t("Controller help")).font(headline()).color(*INK))
                    .child(text(t("What each button does depends on where you are.")).w_full().wrap().font(body()).color(*INK_2)),
            )
            .child(
                Button::new(t("Back"))
                    .variant(ButtonVariant::Contrast)
                    .control_size(ControlSize::Large)
                    .on_press(|a: &mut App| a.help = false)
                    .build(k)
                    .key("help-back"),
            ),
    );
    for m in MODES {
        let mut section = col()
            .w_full()
            .gap(10.0)
            .child(
                col()
                    .w_full()
                    .gap(2.0)
                    .child(text(t(m.name)).font(group_name()).color(*INK))
                    .child(text(t(m.how)).w_full().wrap().font(small()).color(*INK_2)),
            );
        if !m.keys.is_empty() {
            let mut panel = col().w_full().px(22.0).radius(16.0).fill(*PANEL).border(1.0, line());
            for (i, (button, what)) in m.keys.iter().enumerate() {
                if i > 0 {
                    panel = panel.child(el().w_full().h(1.0).fill(line()));
                }
                panel = panel.child(
                    row()
                        .w_full()
                        .min_h(42.0)
                        .py(8.0)
                        .center_y()
                        .child(row().min_w(230.0).pr(12.0).child(
                            row().px(8.0).py(3.0).radius(6.0).border(1.0, edge()).child(text(t(button)).font(mono()).color(*INK)),
                        ))
                        .child(text(t(what)).w(0.0).grow(1.0).wrap().font(body()).color(*INK_2)),
                );
            }
            section = section.child(panel);
        }
        page = page.child(section);
    }
    page
}