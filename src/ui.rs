use crate::config::{Config, Ending, KeyboardLook, Sofa, Theme};
use crate::engine::{Cmd, Snapshot, short};
use crate::i18n::{LANGUAGES, SYSTEM, t, tf};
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
        for o in [&self.cfg.tv_audio, &self.cfg.headset_audio, &self.cfg.after_sound] {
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
    crate::i18n::choose(&s.cfg.language);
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
            .child(text("Bigger Picture").font(label()).color(ink)),
    );
    rune_kit::root(base, layer)
}

// ---------- Settings ----------

fn settings(s: &App, k: &Kit, layer: &mut Vec<El>) -> El {
    let shortcuts = if s.snap.shortcuts_taken { t("Another program is using one of these shortcuts: Ctrl Alt F5, F6, F7 or F8.").into() } else { shortcut_note(s) };
    let opens = group(t("When Big Picture opens"))
        .child(setting(t("Move it to the TV by itself"), t("Off, it moves only when you ask."), toggle(s.cfg.watch, t("Move it to the TV by itself"), |a| a.change(|c| c.watch = !c.watch))))
        .child(setting(t("Make the TV the main screen"), t("Games usually open on the main screen."), toggle(s.cfg.make_main, t("Make the TV the main screen"), |a| a.change(|c| c.make_main = !c.make_main))))
        .child(setting(
            t("On the sofa"),
            t("The Xbox button, a TV that is off, games, and what happens by itself."),
            Button::new(t("Set up")).variant(ButtonVariant::Outline).control_size(ControlSize::Large).help(t("Set up what happens on the sofa")).on_press(|a: &mut App| a.sofa = true).build(k).key("sofa-open"),
        ));
    let mut closes = group(t("When Big Picture closes"))
        .child(setting(t("Put everything back"), t("The screens and the sound."), toggle(s.cfg.restore, t("Put everything back"), |a| a.change(|c| c.restore = !c.restore))));
    if s.cfg.restore {
        closes = closes.child(setting(t("Main screen"), "", after_main(s, k, layer))).child(setting(t("Sound"), "", after_sound(s, k, layer)));
    }
    let sound = group(t("Sound"))
        .child(setting(t("TV"), "", output(s, k, layer, "tv-output", t("TV sound"), &s.cfg.tv_audio, |c, v| c.tv_audio = v)))
        .child(setting(t("Headset"), "", output(s, k, layer, "headset-output", t("Headset sound"), &s.cfg.headset_audio, |c, v| c.headset_audio = v)));
    let theme = SegmentedControl::new(&[t("System"), t("Light"), t("Dark")], Theme::ALL.iter().position(|t| *t == s.cfg.theme))
        .label(t("Theme"))
        .fit()
        .on_pick(|a: &mut App, i, _| a.change(|c| c.theme = Theme::ALL[i]))
        .build(k)
        .key("theme");
    let app = group("Bigger Picture")
        .child(setting(t("Language"), "", language(s, k, layer)))
        .child(setting(t("Theme"), t("System follows Windows."), theme))
        .child(setting(t("Start with Windows"), t("Opens quietly beside the clock."), toggle(s.snap.starts_with_windows, t("Start with Windows"), |a| {
            let on = !a.snap.starts_with_windows;
            a.snap.starts_with_windows = on;
            a.tell(Cmd::StartWithWindows(on));
        })))
        .child(setting(t("Update by itself"), t("While Big Picture is closed. Bigger Picture closes for a moment and opens again."), toggle(s.cfg.auto_update, t("Update by itself"), |a| a.change(|c| c.auto_update = !c.auto_update))))
        .child(update_setting(s, k));
    let controller = group(t("Controller"))
        .child(layout_setting(s, k))
        .child(setting(t("Your shortcuts"), &shortcuts, Button::new(t("Set up")).variant(ButtonVariant::Outline).control_size(ControlSize::Large).on_press(crate::shortcut_page::show).build(k).key("shortcuts-open")))
        .child(keyboard_setting(s, k));
    let half = || col().w(0.0).grow(1.0).gap(24.0);
    col()
        .key("settings")
        .w_full()
        .pt(12.0)
        .gap(20.0)
        .child(
            row().w_full().center_y().justify_between().child(text(t("Settings")).font(headline()).color(*INK)).child(
                Button::new(t("Back")).variant(ButtonVariant::Contrast).control_size(ControlSize::Large).on_press(|a: &mut App| a.settings = false).build(k).key("settings-back"),
            ),
        )
        .child(row().w_full().gap(56.0).items_start().child(half().child(opens).child(closes).child(sound)).child(half().child(app).child(controller)))
}

/// What Bigger Picture does by itself while nobody is at the desk.
fn sofa(s: &App, k: &Kit) -> El {
    let c = &s.cfg.sofa;
    let line = |name: &str, note: &str, on: bool, f: fn(&mut Sofa) -> &mut bool| {
        setting(name, note, toggle(on, name, move |a| a.change(|c| {
            let v = f(&mut c.sofa);
            *v = !*v;
        })))
    };
    let starting = group(t("Starting"))
        .child(line(t("Hold Xbox to start"), t("With Big Picture closed, hold it for a second."), c.hold_start, |c| &mut c.hold_start))
        .child(line(t("Wait for the TV"), t("Big Picture moves when the TV answers, for up to 2 minutes."), c.wait_tv, |c| &mut c.wait_tv))
        .child(line(t("Cover the screens while they change"), t("Shows what is opening, and hides the blinking."), c.cover, |c| &mut c.cover));
    let own_b = s.cfg.shortcuts.iter().find(|s| s.button == crate::shortcuts::Button::B);
    let note = match (own_b, c.ending) {
        (Some(b), _) => tf("Xbox + B is your own shortcut, {name}. Remove it to have the menu there.", &[("name", b.shown())]),
        (_, Ending::Ask) => t("A menu on the TV: where to go, the sound and how to end. A tap is enough.").into(),
        (_, Ending::Desk) => t("Closes Big Picture, and puts the screens and the sound back.").into(),
        (_, Ending::Sleep) => t("Puts everything back, then the PC sleeps.").into(),
        (_, Ending::Off) => t("Does nothing.").into(),
    };
    let ways = SegmentedControl::new(&[t("The menu"), t("Desk"), t("Sleep"), t("Off")], Ending::ALL.iter().position(|e| *e == c.ending))
        .label("Xbox + B")
        .fit()
        .on_pick(|a: &mut App, i, _| a.change(|c| c.sofa.ending = Ending::ALL[i]))
        .build(k)
        .key("ending");
    let ending = group(t("The menu")).child(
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
    let playing = group(t("While you play"))
        .child(line(t("Bring games to the TV"), t("When one opens on another screen, or behind Big Picture."), c.bring_games, |c| &mut c.bring_games))
        .child(line(t("Come back if the TV blinks"), t("When it reconnects, Big Picture and the game go back to it."), c.come_back, |c| &mut c.come_back))
        .child(line(t("Sound follows the headset"), t("Turn it on and the sound goes there. Turn it off and it goes to the TV."), c.follow_headset, |c| &mut c.follow_headset))
        .child(line(t("Controller battery"), t("A notice on the TV when it is low."), c.battery, |c| &mut c.battery))
        .child(line(t("Say what went wrong on the TV"), t("Not only in this window."), c.say_problems, |c| &mut c.say_problems));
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
                        .child(text(t("On the sofa")).font(headline()).color(*INK))
                        .child(text(t("What Bigger Picture does by itself, so you can leave the mouse at the desk.")).w_full().wrap().font(body()).color(*INK_2)),
                )
                .child(Button::new(t("Back")).variant(ButtonVariant::Contrast).control_size(ControlSize::Large).on_press(|a: &mut App| a.sofa = false).build(k).key("sofa-back")),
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
            Layout::Found(p, _) => steam::KINDS.iter().zip(p).filter(|(_, p)| **p == want).map(|(k, _)| t(k.1)).collect(),
            _ => Vec::new(),
        }
    };
    let (missing, old) = (kinds(Part::Missing), kinds(Part::Old));
    let (note, warn, control) = match (&s.layout_step, &s.snap.layout) {
        (LayoutStep::Busy, _) => (t("Installing. Steam closes and opens again.").to_string(), false, el()),
        (LayoutStep::Confirm, _) => (
            t("Steam will close and open again, and a game in it has to be closed first. Your current layout is backed up.").to_string(),
            true,
            row()
                .flex_wrap()
                .gap(10.0)
                .child(button(t("Cancel"), "layout-cancel", ButtonVariant::Outline, |a| a.layout_step = LayoutStep::Idle))
                .child(button(t("Close Steam and install"), "layout-confirm", ButtonVariant::Contrast, install_layout)),
        ),
        (LayoutStep::Failed(why), _) => (why.clone(), true, install(t("Try again"))),
        (_, Layout::Unknown) => (t("Checking Steam.").to_string(), false, el()),
        (_, Layout::NoSteam) => (t("Steam was not found on this PC.").to_string(), true, el()),
        (_, Layout::NoAccount) => (t("Sign in to Steam once, then install it here.").to_string(), true, el()),
        (_, Layout::Found(_, own)) if !own.is_empty() && missing.is_empty() => (
            tf("{name} has a layout of its own in Steam, used in place of Bigger Picture's, so Xbox + A does something else.", &[("name", &listed(&own.iter().map(String::as_str).collect::<Vec<_>>()))]),
            true,
            install(t("Install")),
        ),
        (_, l) if l.ready() => (t("Installed for Xbox 360, Xbox One and Series controllers.").to_string(), false, ready_mark()),
        _ if !missing.is_empty() => (
            tf("Missing for {kinds} controllers, so they cannot run the desktop.", &[("kinds", &listed(&missing))]),
            true,
            install(t("Install")),
        ),
        _ => (
            tf("From an older Bigger Picture for {kinds} controllers: Xbox + B and your own shortcuts do not work in Big Picture.", &[("kinds", &listed(&old))]),
            true,
            install(t("Update")),
        ),
    };
    // Two buttons do not fit beside the words.
    let below = s.layout_step == LayoutStep::Confirm;
    let words = if below { col().w_full() } else { col().w(0.0).grow(1.0) }
        .gap(2.0)
        .child(text(t("Steam controller layout")).font(label()).color(*INK))
        .child(text(note).key("layout-note").w_full().wrap().font(small()).color(if warn { *WARN } else { *INK_3 }));
    let line = if below { col().gap(10.0).items_start() } else { row().gap(20.0).center_y() };
    line.key("layout").w_full().min_h(56.0).py(8.0).child(words).child(control)
}

/// Several names as one, such as "A and B".
fn listed(items: &[&str]) -> String {
    let mut all = items.iter();
    let first = all.next().map_or_else(String::new, |s| s.to_string());
    all.fold(first, |a, b| tf("{a} and {b}", &[("a", &a), ("b", b)]))
}

fn update_setting(s: &App, k: &Kit) -> El {
    let button = |label: String, variant, cmd: fn() -> Cmd| {
        Button::new(label).variant(variant).control_size(ControlSize::Large).on_press(move |a: &mut App| a.tell(cmd())).build(k).key("update-button")
    };
    let here = update::current();
    let (note, warn, control) = match &s.snap.update {
        Update::Unknown | Update::Checking => (tf("You have {here}. Looking for a newer one.", &[("here", here)]), false, el()),
        Update::Current => (tf("You have {here}, the latest.", &[("here", here)]), false, button(t("Check now").into(), ButtonVariant::Outline, || Cmd::CheckUpdate)),
        Update::New(r) if !update::installable() => {
            (tf("{version} is out. This copy was built from the source code: update it with git.", &[("version", &r.version)]), true, el())
        }
        Update::New(r) if s.snap.active => (tf("{version} is out. You have {here}. Close Big Picture to update.", &[("version", &r.version), ("here", here)]), true, el()),
        Update::New(r) => (
            tf("{version} is out. You have {here}.", &[("version", &r.version), ("here", here)]),
            true,
            button(tf("Update to {version}", &[("version", &r.version)]), ButtonVariant::Contrast, || Cmd::Update),
        ),
        Update::Getting(v) => (tf("Downloading {version}. Bigger Picture closes and opens again by itself.", &[("version", v)]), false, el()),
        Update::Failed(why, Some(_)) if !s.snap.active && update::installable() => {
            (why.clone(), true, button(t("Try again").into(), ButtonVariant::Outline, || Cmd::Update))
        }
        Update::Failed(why, _) => (why.clone(), true, button(t("Check again").into(), ButtonVariant::Outline, || Cmd::CheckUpdate)),
    };
    let words = col()
        .w(0.0)
        .grow(1.0)
        .gap(2.0)
        .child(text(t("Bigger Picture version")).font(label()).color(*INK))
        .child(text(note).key("update-note").w_full().wrap().font(small()).color(if warn { *WARN } else { *INK_3 }));
    row().key("update").w_full().min_h(56.0).py(8.0).gap(20.0).center_y().child(words).child(control)
}

fn keyboard_setting(s: &App, k: &Kit) -> El {
    let look = s.cfg.keyboard;
    let (lo, hi) = (*KeyboardLook::OPACITY.start() as f32, *KeyboardLook::OPACITY.end() as f32);
    let opacity = Slider::new("keyboard-opacity", look.opacity as f32)
        .range(lo..=hi)
        .step(5.0)
        .label(t("Keyboard opacity"))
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
            Button::new(t("Put back"))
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
        .child(text(t("Controller keyboard opacity")).font(label()).color(*INK))
        .child(text(t("How much it hides what is behind it. Press R3 on it to move it or change its size.")).w_full().wrap().font(small()).color(*INK_3))
        .child(control)
}

fn ready_mark() -> El {
    row().px(10.0).py(4.0).radius(6.0).border(1.0, edge()).child(text(t("Ready")).font(label()).color(*INK_2))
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
    let names: Vec<&str> = s.cfg.shortcuts.iter().map(|s| s.shown()).collect();
    if names.is_empty() { t("Open a program or do something with Xbox and another button.").into() } else { names.join(", ") }
}

pub fn setting(name: &str, note: &str, control: El) -> El {
    let mut words = col().w(0.0).grow(1.0).gap(2.0).child(text(name).w_full().wrap().font(label()).color(*INK));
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
        .placeholder(t("Choose an output"))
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

/// A choice of what Big Picture leaves behind. The first one is how things were before it.
fn after(s: &App, k: &Kit, layer: &mut Vec<El>, key: &'static str, label: &str, all: Vec<(String, String)>, current: &str, set: fn(&mut Config, String)) -> El {
    let all: Vec<_> = std::iter::once((String::new(), t("As it was before").to_string())).chain(all).collect();
    let names: Vec<String> = all.iter().map(|a| a.1.clone()).collect();
    let current = all.iter().find(|a| a.0 == current).unwrap_or(&all[0]).1.clone();
    Select::new(key, &names)
        .label(label)
        .appearance(SelectAppearance::Field)
        .width(270.0)
        .menu_width(270.0)
        .current(Some(current.as_str()))
        .open(s.open_menu == Some(key))
        .on_toggle(move |a: &mut App| a.open_menu = if a.open_menu == Some(key) { None } else { Some(key) })
        .on_close(|a: &mut App| a.open_menu = None)
        .on_choose(move |a: &mut App, v: &str, _| {
            a.open_menu = None;
            if let Some((id, _)) = all.iter().find(|a| a.1 == v).cloned() {
                a.change(|c| set(c, id));
            }
        })
        .build(k, layer)
}

fn after_main(s: &App, k: &Kit, layer: &mut Vec<El>) -> El {
    let screens = &s.snap.screens;
    let mut all: Vec<(String, String)> = screens
        .iter()
        .enumerate()
        .map(|(i, d)| {
            // Two of the same model: say which.
            let twin = screens.iter().filter(|o| o.name == d.name).count() > 1;
            (d.id.clone(), if twin { format!("{} ({})", d.name, i + 1) } else { d.name.clone() })
        })
        .collect();
    let chosen = &s.cfg.after_main;
    if !chosen.is_empty() && !all.iter().any(|a| a.0 == *chosen) {
        all.push((chosen.clone(), chosen.clone()));
    }
    after(s, k, layer, "after-main", t("Main screen"), all, chosen, |c, v| c.after_main = v)
}

fn after_sound(s: &App, k: &Kit, layer: &mut Vec<El>) -> El {
    let all = s.outputs().into_iter().map(|o| (o.clone(), short(&o).to_string())).collect();
    after(s, k, layer, "after-sound", t("Sound"), all, &s.cfg.after_sound, |c, v| c.after_sound = v)
}

fn language(s: &App, k: &Kit, layer: &mut Vec<El>) -> El {
    let key = "language";
    let same = t("Same as Windows");
    let names: Vec<&str> = std::iter::once(same).chain(LANGUAGES.iter().map(|l| l.name)).collect();
    // Empty, `System` and a code that is not known all follow Windows.
    let current = LANGUAGES.iter().find(|l| l.code.eq_ignore_ascii_case(&s.cfg.language)).map_or(same, |l| l.name);
    Select::new(key, &names)
        .label(t("Language"))
        .appearance(SelectAppearance::Field)
        .width(220.0)
        .menu_width(220.0)
        .current(Some(current))
        .open(s.open_menu == Some(key))
        .on_toggle(move |a: &mut App| a.open_menu = if a.open_menu == Some(key) { None } else { Some(key) })
        .on_close(|a: &mut App| a.open_menu = None)
        .on_choose(|a: &mut App, v: &str, _| {
            a.open_menu = None;
            let code = LANGUAGES.iter().find(|l| l.name == v).map_or(SYSTEM, |l| l.code);
            a.change(|c| c.language = code.into());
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
        crate::i18n::choose(&a.cfg.language);
        a.snap.problem = Some(tf("{name} is not connected. Switch it on and try again.", &[("name", "JBL Quantum 360 Wireless Game")]));
        a.snap.outputs.remove(1);
    }),
    ("tv-off", |a| {
        example(a);
        // As the engine would say it, so the room knows it for the missing TV.
        crate::i18n::choose(&a.cfg.language);
        a.snap.problem = Some(t(crate::engine::TV_MISSING).into());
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
        a.cfg.sofa.battery = false;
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
    ("settings-after", |a| {
        example(a);
        a.settings = true;
        a.cfg.after_main = "AUS258A".into();
        a.cfg.after_sound = "VG259Q5A (AMD High Definition Audio Device)".into();
    }),
    ("after-menu", |a| {
        example(a);
        a.settings = true;
        a.open_menu = Some("after-main");
    }),
    ("language-menu", |a| {
        example(a);
        a.settings = true;
        a.open_menu = Some("language");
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
