use crate::config::{Config, Ending, KeyboardLook, Sofa, Theme};
use crate::engine::{Cmd, Snapshot, short};
use crate::room;
use crate::steam::{self, Layout, Part};
use crate::sys::Screen;
use crate::theme::*;
use crate::update::{self, Update};
use rune::{Cx, El, ScrollSpec, col, el, row, text};
use rune_kit::{Button, ButtonVariant, ControlSize, Kit, SegmentedControl, Select, SelectAppearance, Slider};
use std::sync::Arc;
use std::sync::mpsc::Sender;

/// A change made later, from another thread.
pub type Change = Box<dyn FnOnce(&mut App) + Send>;

pub struct App {
    pub cfg: Config,
    pub snap: Snapshot,
    pub send: Option<Sender<Cmd>>,
    pub open_menu: Option<&'static str>,
    pub help: bool,
    pub settings: bool,
    /// The settings for playing away from the desk.
    pub sofa: bool,
    pub games: crate::games_page::Page,
    pub shortcuts: crate::shortcut_page::Page,
    pub later: Option<Arc<dyn Fn(Change) + Send + Sync>>,
    pub layout_step: LayoutStep,
}

/// Installing the controller layout closes Steam, so it is asked for twice.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum LayoutStep {
    #[default]
    Idle,
    Confirm,
    Busy,
    Failed(String),
}

impl App {
    pub fn new() -> Self {
        Self { cfg: Config::default(), snap: Snapshot::default(), send: None, open_menu: None, help: false, settings: false, sofa: false, games: Default::default(), shortcuts: Default::default(), later: None, layout_step: LayoutStep::Idle }
    }
    pub fn tell(&self, c: Cmd) {
        if let Some(s) = &self.send {
            let _ = s.send(c);
        }
    }
    pub fn change(&mut self, f: impl FnOnce(&mut Config)) {
        f(&mut self.cfg);
        self.tell(Cmd::Configure(self.cfg.clone()));
    }
    /// The connected outputs, and the chosen ones even when off, so a choice is not lost.
    pub fn outputs(&self) -> Vec<String> {
        let mut all = self.snap.outputs.clone();
        for o in [&self.cfg.tv_audio, &self.cfg.headset_audio] {
            if !o.is_empty() && !all.contains(o) {
                all.push(o.clone());
            }
        }
        all
    }
}

pub fn view(s: &App, cx: &mut Cx<App>) -> El {
    // Rune is not told the theme: a window made with one reports it as Windows' own from then on.
    set_night(match s.cfg.theme {
        Theme::System => cx.system_dark(),
        Theme::Light => false,
        Theme::Dark => true,
    });
    let k = &kit();
    let mut layer = Vec::new();
    let home = !(s.help || s.shortcuts.open || s.settings || s.games.open);
    let ink = if home { room::light(s).ink } else { *INK };
    cx.caption_color(ink);
    let base = if home {
        el().w_full().h_full().child(room::view(s, k, &mut layer))
    } else if s.games.open {
        // Its list scrolls by itself, so the game chosen in it stays beside it.
        let page = col().w_full().max_w(room::SIZE.0).h_full().px(48.0).pb(36.0).child(crate::games_page::view(s, k, &mut layer));
        col().w_full().h_full().fill(*CANVAS).pt(36.0).items_center().child(page)
    } else {
        let page = |width: f32| col().w_full().max_w(width).px(48.0).pb(36.0);
        let (key, page) = if s.help {
            ("help-page", page(860.0).child(crate::help::view(k)))
        } else if s.shortcuts.open {
            (s.shortcuts.key(), page(860.0).child(crate::shortcut_page::view(s, k)))
        } else if s.sofa {
            ("sofa-page", page(room::SIZE.0).child(sofa(s, k)))
        } else {
            ("settings-page", page(room::SIZE.0).child(settings(s, k, &mut layer)))
        };
        col().w_full().h_full().fill(*CANVAS).child(
            col()
                .key(key)
                .w_full()
                .h(0.0)
                .grow(1.0)
                .items_center()
                .pt(36.0)
                .scroll(ScrollSpec::default())
                .clip_fade(0.0, 44.0, 0.0, 24.0)
                .child(page),
        )
    };
    // The title band moves the window; Windows' own buttons sit over its right end.
    let base = base.child(
        row()
            .key("titlebar")
            .absolute(0.0, 0.0)
            .w_full()
            .h(36.0)
            .pl(20.0)
            .center_y()
            .window_drag()
            .child(text("TV Mode").font(label()).color(ink)),
    );
    rune_kit::root(base, layer)
}

// ---------- Settings ----------

fn settings(s: &App, k: &Kit, layer: &mut Vec<El>) -> El {
    let shortcuts = if s.snap.shortcuts_taken { "Another program is using one of these shortcuts: Ctrl Alt F5, F6, F7 or F8.".into() } else { shortcut_note(s) };
    let opens = group("When Big Picture opens")
        .child(setting("Move it to the TV by itself", "Off, it moves only when you ask.", toggle(s.cfg.watch, "Move it to the TV by itself", |a| a.change(|c| c.watch = !c.watch))))
        .child(setting("Make the TV the main screen", "Games usually open on the main screen.", toggle(s.cfg.make_main, "Make the TV the main screen", |a| a.change(|c| c.make_main = !c.make_main))))
        .child(setting("Put everything back when it closes", "The screens and the sound.", toggle(s.cfg.restore, "Put everything back when it closes", |a| a.change(|c| c.restore = !c.restore))))
        .child(setting(
            "On the sofa",
            "The Xbox button, a TV that is off, games, and what happens by itself.",
            Button::new("Set up").variant(ButtonVariant::Outline).control_size(ControlSize::Large).help("Set up what happens on the sofa").on_press(|a: &mut App| a.sofa = true).build(k).key("sofa-open"),
        ));
    let sound = group("Sound")
        .child(setting("TV", "", output(s, k, layer, "tv-output", "TV sound", &s.cfg.tv_audio, |c, v| c.tv_audio = v)))
        .child(setting("Headset", "", output(s, k, layer, "headset-output", "Headset sound", &s.cfg.headset_audio, |c, v| c.headset_audio = v)));
    let theme = SegmentedControl::new(&["System", "Light", "Dark"], Theme::ALL.iter().position(|t| *t == s.cfg.theme))
        .label("Theme")
        .fit()
        .on_pick(|a: &mut App, i, _| a.change(|c| c.theme = Theme::ALL[i]))
        .build(k)
        .key("theme");
    let app = group("TV Mode")
        .child(setting("Theme", "System follows Windows.", theme))
        .child(setting("Start with Windows", "Opens quietly beside the clock.", toggle(s.snap.starts_with_windows, "Start with Windows", |a| {
            let on = !a.snap.starts_with_windows;
            a.snap.starts_with_windows = on;
            a.tell(Cmd::StartWithWindows(on));
        })))
        .child(setting("Update by itself", "While Big Picture is closed. TV Mode closes for a moment and opens again.", toggle(s.cfg.auto_update, "Update by itself", |a| a.change(|c| c.auto_update = !c.auto_update))))
        .child(update_setting(s, k));
    let controller = group("Controller")
        .child(layout_setting(s, k))
        .child(setting("Your shortcuts", &shortcuts, Button::new("Set up").variant(ButtonVariant::Outline).control_size(ControlSize::Large).on_press(crate::shortcut_page::show).build(k).key("shortcuts-open")))
        .child(keyboard_setting(s, k));
    let half = || col().w(0.0).grow(1.0).gap(24.0);
    col()
        .key("settings")
        .w_full()
        .pt(12.0)
        .gap(20.0)
        .child(
            row().w_full().center_y().justify_between().child(text("Settings").font(headline()).color(*INK)).child(
                Button::new("Back").variant(ButtonVariant::Contrast).control_size(ControlSize::Large).on_press(|a: &mut App| a.settings = false).build(k).key("settings-back"),
            ),
        )
        .child(row().w_full().gap(56.0).items_start().child(half().child(opens).child(app)).child(half().child(sound).child(controller)))
}

/// What TV Mode does by itself while nobody is at the desk.
fn sofa(s: &App, k: &Kit) -> El {
    let c = &s.cfg.sofa;
    let line = |name: &str, note: &str, on: bool, f: fn(&mut Sofa) -> &mut bool| {
        setting(name, note, toggle(on, name, move |a| a.change(|c| {
            let v = f(&mut c.sofa);
            *v = !*v;
        })))
    };
    let starting = group("Starting")
        .child(line("Hold Xbox to start", "With Big Picture closed, hold it for 2 seconds.", c.hold_start, |c| &mut c.hold_start))
        .child(line("Wait for the TV", "Big Picture moves when the TV answers, for up to 2 minutes.", c.wait_tv, |c| &mut c.wait_tv))
        .child(line("Cover the screens while they change", "Shows what is opening, and hides the blinking.", c.cover, |c| &mut c.cover));
    let own_b = s.cfg.shortcuts.iter().find(|s| s.button == crate::shortcuts::Button::B);
    let note = match (own_b, c.ending) {
        (Some(b), _) => format!("Xbox + B is your own shortcut, {}. Remove it to end the session with it.", b.name),
        (_, Ending::Ask) => "Shows the choices on the TV: back to the desk, sleep or turn off.".into(),
        (_, Ending::Desk) => "Closes Big Picture, and puts the screens and the sound back.".into(),
        (_, Ending::Sleep) => "Puts everything back, then the PC sleeps.".into(),
        (_, Ending::Off) => "Does nothing.".into(),
    };
    let ways = SegmentedControl::new(&["Ask", "Desk", "Sleep", "Off"], Ending::ALL.iter().position(|e| *e == c.ending))
        .label("Xbox + B")
        .fit()
        .on_pick(|a: &mut App, i, _| a.change(|c| c.sofa.ending = Ending::ALL[i]))
        .build(k)
        .key("ending");
    let ending = group("Ending").child(
        col()
            .w_full()
            .py(8.0)
            .gap(10.0)
            .child(
                col()
                    .w_full()
                    .gap(2.0)
                    .child(text("Xbox + B").font(label()).color(*INK))
                    .child(text(note).key("ending-note").w_full().wrap().font(small()).color(if own_b.is_some() { *WARN } else { *INK_3 })),
            )
            .child(row().child(ways)),
    );
    let playing = group("While you play")
        .child(line("Panel on the Xbox button", "Hold it for half a second. Quick presses work as before.", c.panel, |c| &mut c.panel))
        .child(line("Bring games to the TV", "When one opens on another screen, or behind Big Picture.", c.bring_games, |c| &mut c.bring_games))
        .child(line("Come back if the TV blinks", "When it reconnects, Big Picture and the game go back to it.", c.come_back, |c| &mut c.come_back))
        .child(line("Sound follows the headset", "Turn it on and the sound goes there. Turn it off and it goes to the TV.", c.follow_headset, |c| &mut c.follow_headset))
        .child(line("Controller battery", "A notice on the TV when it is low.", c.battery, |c| &mut c.battery))
        .child(line("Say what went wrong on the TV", "Not only in this window.", c.say_problems, |c| &mut c.say_problems));
    let half = || col().w(0.0).grow(1.0).gap(24.0);
    col()
        .key("sofa")
        .w_full()
        .pt(12.0)
        .gap(20.0)
        .child(
            row()
                .w_full()
                .gap(24.0)
                .center_y()
                .child(
                    col()
                        .w(0.0)
                        .grow(1.0)
                        .gap(4.0)
                        .child(text("On the sofa").font(headline()).color(*INK))
                        .child(text("What TV Mode does by itself, so you can leave the mouse at the desk.").font(body()).color(*INK_2)),
                )
                .child(Button::new("Back").variant(ButtonVariant::Contrast).control_size(ControlSize::Large).on_press(|a: &mut App| a.sofa = false).build(k).key("sofa-back")),
        )
        .child(row().w_full().gap(56.0).items_start().child(half().child(starting).child(ending)).child(half().child(playing)))
}

fn group(name: &str) -> El {
    col().w_full().child(text(name.to_string()).font(group_name()).color(*INK))
}

fn layout_setting(s: &App, k: &Kit) -> El {
    let button = |label: &str, key: &str, variant, f: fn(&mut App)| {
        Button::new(label).variant(variant).control_size(ControlSize::Large).on_press(f).build(k).key(key.to_string())
    };
    let install = |label: &str| button(label, "layout-install", ButtonVariant::Outline, |a| a.layout_step = LayoutStep::Confirm);
    let kinds = |want: Part| -> Vec<&str> {
        match &s.snap.layout {
            Layout::Found(p, _) => steam::KINDS.iter().zip(p).filter(|(_, p)| **p == want).map(|(k, _)| k.1).collect(),
            _ => Vec::new(),
        }
    };
    let (missing, old) = (kinds(Part::Missing), kinds(Part::Old));
    let (note, warn, control) = match (&s.layout_step, &s.snap.layout) {
        (LayoutStep::Busy, _) => ("Installing. Steam closes and opens again.".to_string(), false, el()),
        (LayoutStep::Confirm, _) => (
            "Steam will close and open again, and a game in it has to be closed first. Your current layout is backed up.".to_string(),
            true,
            row()
                .gap(10.0)
                .child(button("Cancel", "layout-cancel", ButtonVariant::Outline, |a| a.layout_step = LayoutStep::Idle))
                .child(button("Close Steam and install", "layout-confirm", ButtonVariant::Contrast, install_layout)),
        ),
        (LayoutStep::Failed(why), _) => (why.clone(), true, install("Try again")),
        (_, Layout::Unknown) => ("Checking Steam.".to_string(), false, el()),
        (_, Layout::NoSteam) => ("Steam was not found on this PC.".to_string(), true, el()),
        (_, Layout::NoAccount) => ("Sign in to Steam once, then install it here.".to_string(), true, el()),
        (_, Layout::Found(_, own)) if !own.is_empty() && missing.is_empty() => (
            format!("{} has a layout of its own in Steam, used in place of TV Mode's, so Xbox + A does something else.", own.join(" and ")),
            true,
            install("Install"),
        ),
        (_, l) if l.ready() => ("Installed for Xbox 360, Xbox One and Series controllers.".to_string(), false, ready_mark()),
        _ if !missing.is_empty() => (
            format!("Missing for {} controllers, so they cannot run the desktop.", missing.join(" and ")),
            true,
            install("Install"),
        ),
        _ => (
            format!("From an older TV Mode for {} controllers: your own shortcuts also bring Big Picture to the front.", old.join(" and ")),
            true,
            install("Update"),
        ),
    };
    // Two buttons do not fit beside the words.
    let below = s.layout_step == LayoutStep::Confirm;
    let words = if below { col().w_full() } else { col().w(0.0).grow(1.0) }
        .gap(2.0)
        .child(text("Steam controller layout").font(label()).color(*INK))
        .child(text(note).key("layout-note").w_full().wrap().font(small()).color(if warn { *WARN } else { *INK_3 }));
    let line = if below { col().gap(10.0).items_start() } else { row().gap(20.0).center_y() };
    line.key("layout").w_full().min_h(56.0).py(8.0).child(words).child(control)
}

fn update_setting(s: &App, k: &Kit) -> El {
    let button = |label: String, variant, cmd: fn() -> Cmd| {
        Button::new(label).variant(variant).control_size(ControlSize::Large).on_press(move |a: &mut App| a.tell(cmd())).build(k).key("update-button")
    };
    let here = update::current();
    let (note, warn, control) = match &s.snap.update {
        Update::Unknown | Update::Checking => (format!("You have {here}. Looking for a newer one."), false, el()),
        Update::Current => (format!("You have {here}, the latest."), false, button("Check now".into(), ButtonVariant::Outline, || Cmd::CheckUpdate)),
        Update::New(r) if !update::installable() => {
            (format!("{} is out. This copy was built from the source code: update it with git.", r.version), true, el())
        }
        Update::New(r) if s.snap.active => (format!("{} is out. You have {here}. Close Big Picture to update.", r.version), true, el()),
        Update::New(r) => (
            format!("{} is out. You have {here}.", r.version),
            true,
            button(format!("Update to {}", r.version), ButtonVariant::Contrast, || Cmd::Update),
        ),
        Update::Getting(v) => (format!("Downloading {v}. TV Mode closes and opens again by itself."), false, el()),
        Update::Failed(why, Some(_)) if !s.snap.active && update::installable() => {
            (why.clone(), true, button("Try again".into(), ButtonVariant::Outline, || Cmd::Update))
        }
        Update::Failed(why, _) => (why.clone(), true, button("Check again".into(), ButtonVariant::Outline, || Cmd::CheckUpdate)),
    };
    let words = col()
        .w(0.0)
        .grow(1.0)
        .gap(2.0)
        .child(text("TV Mode version").font(label()).color(*INK))
        .child(text(note).key("update-note").w_full().wrap().font(small()).color(if warn { *WARN } else { *INK_3 }));
    row().key("update").w_full().min_h(56.0).py(8.0).gap(20.0).center_y().child(words).child(control)
}

fn keyboard_setting(s: &App, k: &Kit) -> El {
    let look = s.cfg.keyboard;
    let (lo, hi) = (*KeyboardLook::OPACITY.start() as f32, *KeyboardLook::OPACITY.end() as f32);
    let opacity = Slider::new("keyboard-opacity", look.opacity as f32)
        .range(lo..=hi)
        .step(5.0)
        .label("Keyboard opacity")
        .hide_label()
        .value_text(format!("{}%", look.opacity))
        .width(170.0)
        .on_change(|a: &mut App, v: f32, done: bool| {
            let v = v.round() as u8;
            // Saved, and passed to the keyboard, once the slider is let go.
            if done {
                a.change(|c| c.keyboard.opacity = v);
            } else {
                a.cfg.keyboard.opacity = v;
            }
        })
        .build(k);
    let moved = look.place.is_some() || (look.size - 1.0).abs() > 0.01;
    let mut control = row().gap(14.0).center_y();
    if moved {
        control = control.child(
            Button::new("Put back")
                .variant(ButtonVariant::Outline)
                .control_size(ControlSize::Large)
                .on_press(|a: &mut App| a.change(|c| c.keyboard = KeyboardLook { opacity: c.keyboard.opacity, ..KeyboardLook::default() }))
                .build(k)
                .key("keyboard-reset"),
        );
    }
    let amount = text(format!("{}%", look.opacity)).key("keyboard-opacity-value").w(44.0).font(mono()).color(*INK_2);
    control = control.child(row().w(170.0).child(opacity)).child(amount);
    col()
        .w_full()
        .py(8.0)
        .gap(2.0)
        .child(text("Controller keyboard opacity").font(label()).color(*INK))
        .child(text("How much it hides what is behind it. Press R3 on it to move it or change its size.").w_full().wrap().font(small()).color(*INK_3))
        .child(control)
}

fn ready_mark() -> El {
    row().px(10.0).py(4.0).radius(6.0).border(1.0, edge()).child(text("Ready").font(label()).color(*INK_2))
}

fn install_layout(a: &mut App) {
    a.layout_step = LayoutStep::Busy;
    let (later, send) = (a.later.clone(), a.send.clone());
    std::thread::spawn(move || {
        let r = steam::install();
        if let Some(s) = send {
            let _ = s.send(Cmd::CheckLayout);
        }
        if let Some(later) = later {
            later(Box::new(move |a| a.layout_step = r.err().map_or(LayoutStep::Idle, LayoutStep::Failed)));
        }
    });
}

fn shortcut_note(s: &App) -> String {
    let names: Vec<&str> = s.cfg.shortcuts.iter().map(|s| s.name.as_str()).collect();
    if names.is_empty() { "Open a program or do something with Xbox and another button.".into() } else { names.join(", ") }
}

pub fn setting(name: &str, note: &str, control: El) -> El {
    let mut words = col().w(0.0).grow(1.0).gap(2.0).child(text(name).font(label()).color(*INK));
    if !note.is_empty() {
        words = words.child(text(note).w_full().wrap().font(small()).color(*INK_3));
    }
    row().w_full().min_h(56.0).py(8.0).gap(20.0).center_y().child(words).child(control)
}

pub fn toggle(on: bool, label: &str, f: impl Fn(&mut App) + 'static) -> El {
    let knob = el().key("knob").w(20.0).h(20.0).radius(10.0).fill(*PANEL).animate_layout();
    let track = row()
        .key(format!("toggle-{label}"))
        .role("switch")
        .label(label.to_string())
        .checked(on)
        .focusable(true)
        .hit()
        .w(46.0)
        .h(28.0)
        .px(4.0)
        .center_y()
        .radius(14.0)
        .fill(if on { *INK } else { *OFF })
        .on_press(f);
    if on { track.justify_end().child(knob) } else { track.justify_start().child(knob) }
}

fn output(s: &App, k: &Kit, layer: &mut Vec<El>, key: &'static str, label: &str, current: &str, set: fn(&mut Config, String)) -> El {
    let full = s.outputs();
    let names: Vec<String> = full.iter().map(|o| short(o).to_string()).collect();
    Select::new(key, &names)
        .label(label)
        .appearance(SelectAppearance::Field)
        .width(270.0)
        .menu_width(270.0)
        .placeholder("Choose an output")
        .current((!current.is_empty()).then(|| short(current)))
        .open(s.open_menu == Some(key))
        .on_toggle(move |a: &mut App| a.open_menu = if a.open_menu == Some(key) { None } else { Some(key) })
        .on_close(|a: &mut App| a.open_menu = None)
        .on_choose(move |a: &mut App, v: &str, _| {
            a.open_menu = None;
            if let Some(o) = full.iter().find(|o| short(o) == v).cloned() {
                a.change(|c| set(c, o));
            }
        })
        .build(k, layer)
}

// ---------- Example states, for snapshots ----------

fn example(a: &mut App) {
    let s = |id: &str, name: &str, x, y, w, h| Screen { id: id.into(), name: name.into(), x, y, w, h };
    let tv = "Smart TV Pro (AMD High Definition Audio Device)";
    let headset = "Speakers (JBL Quantum 360 Wireless Game)";
    a.cfg = Config { tv: "XXX8000".into(), tv_audio: tv.into(), headset_audio: headset.into(), ..Default::default() };
    a.snap = Snapshot {
        screens: vec![s("AUS258A", "VG259Q5A", 0, 0, 1920, 1080), s("XXX8000", "Smart TV Pro", 1920, -360, 2560, 1440)],
        outputs: vec![tv.into(), headset.into(), "VG259Q5A (AMD High Definition Audio Device)".into()],
        output: Some(headset.into()),
        layout: Layout::Found([Part::Ready, Part::Ready], Vec::new()),
        update: Update::Current,
        ..Default::default()
    };
}

pub const SCENES: &[(&str, fn(&mut App))] = &[
    ("waiting", example),
    ("playing", |a| {
        example(a);
        a.snap.active = true;
        a.snap.big_picture = Some("XXX8000".into());
        (a.snap.screens[0].x, a.snap.screens[0].y) = (-1920, 360);
        (a.snap.screens[1].x, a.snap.screens[1].y) = (0, 0);
    }),
    ("already-open", |a| {
        example(a);
        a.snap.big_picture = Some("AUS258A".into());
    }),
    ("problem", |a| {
        example(a);
        a.snap.problem = Some("JBL Quantum 360 Wireless Game is not connected. Switch it on and try again.".into());
        a.snap.outputs.remove(1);
    }),
    ("tv-off", |a| {
        example(a);
        a.snap.problem = Some(crate::engine::TV_MISSING.into());
        a.snap.big_picture = Some("AUS258A".into());
        a.snap.screens.truncate(1);
    }),
    ("waiting-tv", |a| {
        example(a);
        a.snap.waiting = true;
        a.snap.big_picture = Some("AUS258A".into());
        a.snap.screens.truncate(1);
    }),
    ("game-only", |a| {
        example(a);
        a.snap.active = true;
        a.snap.game = Some("Starfall Harbor".into());
        (a.snap.screens[0].x, a.snap.screens[0].y) = (-1920, 360);
        (a.snap.screens[1].x, a.snap.screens[1].y) = (0, 0);
    }),
    ("games", |a| {
        example(a);
        crate::games_page::example(a);
    }),
    ("games-usual", |a| {
        example(a);
        crate::games_page::example_usual(a);
    }),
    ("games-picking", |a| {
        example(a);
        crate::games_page::example_picking(a);
    }),
    ("games-menu", |a| {
        example(a);
        crate::games_page::example(a);
        a.open_menu = Some("game-picture");
    }),
    ("games-none", |a| {
        example(a);
        a.games.open = true;
    }),
    ("sofa", |a| {
        example(a);
        (a.settings, a.sofa) = (true, true);
    }),
    ("sofa-own-b", |a| {
        example(a);
        (a.settings, a.sofa) = (true, true);
        crate::shortcut_page::example(a);
        a.shortcuts.open = false;
        a.cfg.sofa.panel = false;
        a.cfg.sofa.ending = Ending::Desk;
    }),
    ("no-tv", |a| {
        example(a);
        a.cfg.tv.clear();
    }),
    ("three-screens", |a| {
        example(a);
        a.snap.screens.push(Screen { id: "DEL".into(), name: "DELL U2720Q".into(), x: -3840, y: 0, w: 3840, h: 2160 });
        a.cfg.sound = crate::config::Sound::Tv;
    }),
    ("settings", |a| {
        example(a);
        a.settings = true;
    }),
    ("help", |a| {
        example(a);
        a.help = true;
    }),
    ("shortcuts", |a| {
        example(a);
        crate::shortcut_page::example(a);
    }),
    ("shortcuts-empty", |a| {
        example(a);
        a.shortcuts.open = true;
    }),
    ("shortcut-new", |a| {
        example(a);
        crate::shortcut_page::example(a);
        crate::shortcut_page::example_new(a);
    }),
    ("layout-missing", |a| {
        example(a);
        a.snap.layout = Layout::Found([Part::Ready, Part::Missing], Vec::new());
    }),
    ("layout-own", |a| {
        example(a);
        a.settings = true;
        a.snap.layout = Layout::Found([Part::Ready, Part::Ready], vec!["Xbox Series X Controller".into()]);
    }),
    ("layout-confirm", |a| {
        example(a);
        a.settings = true;
        a.snap.layout = Layout::Found([Part::Ready, Part::Missing], Vec::new());
        a.layout_step = LayoutStep::Confirm;
    }),
    ("update-new", |a| {
        example(a);
        a.settings = true;
        a.snap.update = Update::New(update::Release::example("0.3.0"));
    }),
    ("update-failed", |a| {
        example(a);
        a.settings = true;
        a.snap.update = Update::Failed("Could not reach GitHub: the server name could not be resolved".into(), None);
    }),
    ("keyboard-moved", |a| {
        example(a);
        a.settings = true;
        a.cfg.keyboard = KeyboardLook { opacity: 70, size: 1.3, place: Some((0.5, 0.3)) };
    }),
    ("menu", |a| {
        example(a);
        a.open_menu = Some("sound-word");
    }),
];
