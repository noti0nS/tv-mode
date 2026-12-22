//! The help screen: every controller button, grouped by where it works.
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
        name: "Anywhere",
        how: "Hold the Xbox button, then press the other one. Works in Big Picture, in games and on the desktop.",
        keys: &[
            ("Hold Xbox", "Open Big Picture on the TV, when it is closed. One second is enough"),
            ("Xbox + A", "Go to the desktop, or back to the game or Big Picture"),
            ("Xbox + X", "Switch sound between TV and headset"),
            ("Xbox + Left stick", "Volume up and down, next and previous track"),
            ("Xbox + Menu", "Switch to the last window"),
            ("Xbox + View", "Steam's own keyboard"),
            ("Xbox + Y", "Turn the controller off"),
            ("Xbox + B", "Open the menu: where to go, the sound, the battery and how to end. A tap is enough"),
            ("LB, RB in the menu", "Volume down and up"),
            ("Your shortcuts", "Xbox + D-pad, B, LT or a right stick press. Choose what they do in the settings"),
        ],
    },
    Mode {
        name: "On the desktop",
        how: "Active when Big Picture is closed or minimized. The controller works as a mouse.",
        keys: &[
            ("Right stick", "Move the mouse"),
            ("Left stick", "Scroll"),
            ("RT", "Click, or hold to drag"),
            ("LT", "Right-click"),
            ("A", "Click"),
            ("B", "Escape"),
            ("X", "Enter"),
            ("Y", "Open the controller keyboard"),
            ("D-pad", "Arrow keys"),
            ("RB", "Next field"),
            ("Menu", "Start menu"),
            ("View", "See all open windows"),
        ],
    },
    Mode {
        name: "On the desktop, holding LB",
        how: "Keep LB held down while you press the other button.",
        keys: &[
            ("LB + Y", "Big Picture on the TV"),
            ("LB + X", "Switch sound between TV and headset"),
            ("LB + A", "Play or pause"),
            ("LB + B", "Mute"),
            ("LB + D-pad up, down", "Volume"),
            ("LB + D-pad left, right", "Previous and next track"),
        ],
    },
    Mode {
        name: "Controller keyboard",
        how: "Open it with Y on the desktop, after clicking where you want to type.",
        keys: &[
            ("Left stick, LT", "Point at a key on the left half, then type it"),
            ("Right stick, RT", "Point at a key on the right half, then type it"),
            ("A", "Space"),
            ("X", "Delete"),
            ("Y", "Shift. Press twice for caps lock"),
            ("LB", "Accents"),
            ("RB", "Numbers and symbols"),
            ("D-pad", "Move the text cursor"),
            ("Menu", "Enter"),
            ("View", "Tab"),
            ("R3", "Move it with the left stick, size it with the right. R3 or A when done"),
            ("B", "Close the keyboard"),
        ],
    },
    Mode {
        name: "In Big Picture and games",
        how: "Steam and your game use the controller as usual. Only the Xbox button combinations above reach TV Mode.",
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
                    .child(text("Controller help").font(headline()).color(*INK))
                    .child(text("What each button does depends on where you are.").font(body()).color(*INK_2)),
            )
            .child(
                Button::new("Back")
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
                    .child(text(m.name).font(group_name()).color(*INK))
                    .child(text(m.how).font(small()).color(*INK_2)),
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
                        .child(row().w(230.0).child(
                            row().px(8.0).py(3.0).radius(6.0).border(1.0, edge()).child(text(*button).font(mono()).color(*INK)),
                        ))
                        .child(text(*what).w(0.0).grow(1.0).wrap().font(body()).color(*INK_2)),
                );
            }
            section = section.child(panel);
        }
        page = page.child(section);
    }
    page
}