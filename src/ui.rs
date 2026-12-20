use crate::config::{Config, KeyboardLook, Sound};
use crate::engine::{Cmd, Snapshot, short};
use crate::steam::{self, Layout, Part};
use crate::sys::Screen;
use crate::theme::*;
use crate::update::{self, Update};
use rune::{Color, Cx, El, ScrollSpec, Shadow, Tx, col, el, row, text};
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
        Self { cfg: Config::default(), snap: Snapshot::default(), send: None, open_menu: None, help: false, shortcuts: Default::default(), later: None, layout_step: LayoutStep::Idle }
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
    fn tv(&self) -> Option<&Screen> {
        self.snap.screens.iter().find(|s| s.id == self.cfg.tv)
    }
}

pub fn view(s: &App, _cx: &mut Cx<App>) -> El {
    let k = &kit();
    let mut layer = Vec::new();
    let page = col().w_full().max_w(760.0).px(32.0).pb(36.0).gap(28.0);
    let page = if s.help {
        page.child(crate::help::view(k))
    } else if s.shortcuts.open {
        page.child(crate::shortcut_page::view(s, k))
    } else {
        page.child(stage(s)).child(status(s, k)).child(settings(s, k, &mut layer))
    };
    let base = col()
        .w_full()
        .h_full()
        .fill(*CANVAS)
        .child(
            col()
                .key(if s.help { "help-page" } else { s.shortcuts.key() })
                .w_full()
                .h(0.0)
                .grow(1.0)
                .items_center()
                .pt(36.0)
                .scroll(ScrollSpec::default())
                .clip_fade(0.0, 44.0, 0.0, 24.0)
                .child(page),
        )
        // The title band moves the window; Windows' own buttons sit over its right end.
        .child(
            row()
                .key("titlebar")
                .absolute(0.0, 0.0)
                .w_full()
                .h(36.0)
                .pl(20.0)
                .center_y()
                .window_drag()
                .child(text("TV MODE").font(mono().tracking(1.4)).color(*INK_3)),
        );
    rune_kit::root(base, layer)
}

// ---------- The screens, drawn where they really are ----------

const STAGE: (f32, f32) = (600.0, 200.0);

fn stage(s: &App) -> El {
    let all = &s.snap.screens;
    let frame = col().key("stage").w_full().h(STAGE.1 + 56.0).center();
    if all.is_empty() {
        return frame.child(text("Looking for your screens").font(body()).color(*INK_3));
    }
    let left = all.iter().map(|d| d.x).min().unwrap_or(0);
    let top = all.iter().map(|d| d.y).min().unwrap_or(0);
    let right = all.iter().map(|d| d.x + d.w).max().unwrap_or(1);
    let bottom = all.iter().map(|d| d.y + d.h).max().unwrap_or(1);
    let (w, h) = ((right - left) as f32, (bottom - top) as f32);
    let scale = (STAGE.0 / w).min(STAGE.1 / h);
    let mut map = el().key("map").w(w * scale).h(h * scale);
    for d in all {
        map = map.child(
            screen(s, d, d.w as f32 * scale - 10.0, d.h as f32 * scale - 10.0)
                .absolute((d.x - left) as f32 * scale + 5.0, (d.y - top) as f32 * scale + 5.0),
        );
    }
    frame.child(map)
}

fn screen(s: &App, d: &Screen, w: f32, h: f32) -> El {
    let tv = d.id == s.cfg.tv;
    let playing = s.snap.big_picture.as_ref() == Some(&d.id);
    let lit = tv && playing;
    let (ink, quiet) = if lit { (*GLOW_INK, GLOW_INK.alpha(0.75)) } else { (*INK, *INK_3) };
    let id = d.id.clone();
    let mut b = col()
        .key(format!("screen-{}", d.id))
        .role("radio")
        .checked(tv)
        .label(format!("{}. Use this screen as the TV", d.name))
        .focusable(true)
        .hit()
        .w(w)
        .h(h)
        .padding(14.0)
        .justify_between()
        .radius(10.0)
        .fill(if lit { *GLOW } else { *SCREEN })
        .border(1.0, if tv && !lit { *GLOW } else { line() })
        .on_press(move |a: &mut App| {
            let id = id.clone();
            a.change(|c| c.tv = id);
        });
    if lit {
        b = b.box_shadow(Shadow { y: 0.0, blur: 110.0, color: GLOW.alpha(0.38), ..Default::default() });
    } else {
        b = b.hover(Color::WHITE.alpha(0.04));
    }
    let mut tags = Vec::new();
    if tv {
        tags.push("TV");
    }
    if d.main() {
        tags.push("Main screen");
    }
    if playing {
        tags.push("Big Picture");
    }
    b.child(
        col()
            .w_full()
            .gap(2.0)
            .child(text(d.name.clone()).font(label()).color(ink).max_lines(1))
            .child(text(format!("{} × {}", d.w, d.h)).font(mono()).color(quiet).max_lines(1)),
    )
    .child(text(tags.join(", ")).font(small()).color(if tv && !lit { *GLOW } else { quiet }).max_lines(1))
}

// ---------- What is happening, and the one thing to do about it ----------

fn status(s: &App, k: &Kit) -> El {
    let sn = &s.snap;
    let tv = s.tv().map_or("your TV", |t| t.name.as_str());
    let sound = match s.cfg.sound {
        Sound::Tv => " and the sound goes to the TV",
        Sound::Headset => " and the sound goes to the headset",
        Sound::Leave => "",
    };
    let (head, line, action) = if sn.active {
        let after = if s.cfg.restore { "Your screens and sound go back when you close it." } else { "Things stay this way when you close it." };
        ("Big Picture is on the TV", after.to_string(), None)
    } else if sn.big_picture.is_some() {
        ("Big Picture is already open", format!("It was open before TV Mode. Move it to {tv} when you are ready."), Some("Move to TV"))
    } else if s.cfg.watch {
        ("Waiting for Big Picture", format!("When it opens, it moves to {tv}{sound}."), Some("Open Big Picture"))
    } else {
        ("Automatic switching is off", "Big Picture opens wherever Steam puts it, unless you start it here.".to_string(), Some("Open Big Picture"))
    };
    let on_tv = sn.output.as_ref() == Some(&s.cfg.tv_audio);
    let mut buttons = row().gap(10.0).center_y();
    if let Some(a) = action {
        buttons = buttons.child(
            Button::new(a).variant(ButtonVariant::Contrast).control_size(ControlSize::Large).on_press(|a: &mut App| a.tell(Cmd::Start)).build(k).key("start"),
        );
    }
    buttons = buttons.child(
        Button::new(if on_tv { "Switch sound to headset" } else { "Switch sound to TV" })
            .variant(ButtonVariant::Outline).control_size(ControlSize::Large)
            .on_press(|a: &mut App| a.tell(Cmd::SwitchSound))
            .build(k)
            .key("switch-sound"),
    )
    .child(
        Button::new("Controller help")
            .variant(ButtonVariant::Outline).control_size(ControlSize::Large)
            .on_press(|a: &mut App| a.help = true)
            .build(k)
            .key("help-open"),
    );
    let mut c = col()
        .key("status")
        .w_full()
        .items_center()
        .gap(8.0)
        .child(text(head).font(headline()).color(*INK))
        .child(text(line).font(body()).color(*INK_2));
    if let Some(p) = &sn.problem {
        c = c.child(text(p.clone()).key("problem").role("alert").font(label()).color(*GLOW));
    } else if matches!(sn.layout, Layout::Found(..) | Layout::NoAccount) && !sn.layout.ready() {
        let line = "The controller cannot run the desktop until its layout is in Steam. Install it below.";
        c = c.child(text(line).key("layout-alert").role("alert").font(label()).color(*GLOW));
    }
    c.child(el().h(6.0)).child(buttons)
}

// ---------- Settings ----------

fn settings(s: &App, k: &Kit, layer: &mut Vec<El>) -> El {
    let sound = SegmentedControl::new(&["TV", "Headset", "Leave as is"], Some(s.cfg.sound as usize))
        .label("Sound when Big Picture opens")
        .fit()
        .on_pick(|a: &mut App, i, _: &mut Tx| {
            a.change(|c| c.sound = [Sound::Tv, Sound::Headset, Sound::Leave][i]);
        })
        .build(k);
    let keys = if s.snap.shortcuts_taken { "Another program is using one of these shortcuts." } else { "Or Ctrl Alt F5 to F8 on a keyboard." };
    col()
        .key("settings")
        .w_full()
        .px(22.0)
        .radius(16.0)
        .fill(*PANEL)
        .border(1.0, line())
        .child(setting("Switch automatically", "Acts when Big Picture opens, not when a controller connects.", toggle(s.cfg.watch, "Switch automatically", |a| a.change(|c| c.watch = !c.watch))))
        .child(divider())
        .child(setting("Sound when Big Picture opens", "You can still switch at any time.", sound))
        .child(divider())
        .child(setting("TV sound", "", output(s, k, layer, "tv-output", "TV sound", &s.cfg.tv_audio, |c, v| c.tv_audio = v)))
        .child(divider())
        .child(setting("Headset sound", "", output(s, k, layer, "headset-output", "Headset sound", &s.cfg.headset_audio, |c, v| c.headset_audio = v)))
        .child(divider())
        .child(setting("Make the TV the main screen", "Games usually open on the main screen.", toggle(s.cfg.make_main, "Make the TV the main screen", |a| a.change(|c| c.make_main = !c.make_main))))
        .child(divider())
        .child(setting("Put everything back afterwards", "Screens and sound return when Big Picture closes.", toggle(s.cfg.restore, "Put everything back afterwards", |a| a.change(|c| c.restore = !c.restore))))
        .child(divider())
        .child(setting("Start with Windows", "Opens quietly in the notification area.", toggle(s.snap.starts_with_windows, "Start with Windows", |a| {
            let on = !a.snap.starts_with_windows;
            a.snap.starts_with_windows = on;
            a.tell(Cmd::StartWithWindows(on));
        })))
        .child(divider())
        .child(setting("Your shortcuts", &shortcut_note(s), Button::new("Set up").variant(ButtonVariant::Outline).control_size(ControlSize::Large).on_press(crate::shortcut_page::show).build(k).key("shortcuts-open")))
        .child(divider())
        .child(keyboard_setting(s, k))
        .child(divider())
        .child(layout_setting(s, k))
        .child(divider())
        .child(update_setting(s, k))
        .child(divider())
        .child(setting("Update by itself", "New versions install while Big Picture is closed. TV Mode closes for a moment and opens again.", toggle(s.cfg.auto_update, "Update by itself", |a| a.change(|c| c.auto_update = !c.auto_update))))
        .child(divider())
        .child(setting("Controller", keys, row().gap(18.0).child(shortcut("Keyboard", "Y")).child(shortcut("Desktop", "Xbox A")).child(shortcut("Big Picture", "LB Y")).child(shortcut("Switch sound", "Xbox X"))))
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
    let words = col()
        .w(0.0)
        .grow(1.0)
        .gap(2.0)
        .child(text("Steam controller layout").font(label()).color(*INK))
        .child(text(note).key("layout-note").w_full().wrap().font(small()).color(if warn { *GLOW } else { *INK_3 }));
    row().key("layout").w_full().min_h(64.0).py(12.0).gap(24.0).center_y().child(words).child(control)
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
        .child(text(note).key("update-note").w_full().wrap().font(small()).color(if warn { *GLOW } else { *INK_3 }));
    row().key("update").w_full().min_h(64.0).py(12.0).gap(24.0).center_y().child(words).child(control)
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
    setting("Controller keyboard", "Opacity: how much it hides what is behind it. Press R3 on it to move it or change its size.", control)
}

fn ready_mark() -> El {
    row().px(10.0).py(4.0).radius(6.0).border(1.0, Color::WHITE.alpha(0.14)).child(text("Ready").font(label()).color(*INK_2))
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

fn divider() -> El {
    el().w_full().h(1.0).fill(line())
}

fn setting(name: &str, note: &str, control: El) -> El {
    let mut words = col().w(0.0).grow(1.0).gap(2.0).child(text(name).font(label()).color(*INK));
    if !note.is_empty() {
        words = words.child(text(note).w_full().wrap().font(small()).color(*INK_3));
    }
    row().w_full().min_h(64.0).py(12.0).gap(24.0).center_y().child(words).child(control)
}

fn toggle(on: bool, label: &str, f: impl Fn(&mut App) + 'static) -> El {
    let knob = el().key("knob").w(20.0).h(20.0).radius(10.0).fill(if on { *CANVAS } else { *INK_2 }).animate_layout();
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
        .fill(if on { *INK } else { Color::WHITE.alpha(0.12) })
        .on_press(f);
    if on { track.justify_end().child(knob) } else { track.justify_start().child(knob) }
}

fn output(s: &App, k: &Kit, layer: &mut Vec<El>, key: &'static str, label: &str, current: &str, set: fn(&mut Config, String)) -> El {
    // A headset that is switched off stays listed, so the choice is not lost.
    let mut full = s.snap.outputs.clone();
    if !current.is_empty() && !full.iter().any(|o| o == current) {
        full.push(current.to_string());
    }
    let names: Vec<String> = full.iter().map(|o| short(o).to_string()).collect();
    Select::new(key, &names)
        .label(label)
        .appearance(SelectAppearance::Field)
        .width(290.0)
        .menu_width(290.0)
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

fn shortcut(what: &str, keys: &str) -> El {
    col()
        .items_end()
        .gap(4.0)
        .child(text(what).font(small()).color(*INK_3))
        .child(
            row().px(8.0).py(3.0).radius(6.0).border(1.0, Color::WHITE.alpha(0.14)).child(text(keys).font(mono()).color(*INK_2)),
        )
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
        a.snap.problem = Some("The TV was not found. Switch it on and check the HDMI cable.".into());
        a.snap.screens.truncate(1);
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
        a.snap.layout = Layout::Found([Part::Ready, Part::Ready], vec!["Xbox Series X Controller".into()]);
    }),
    ("layout-confirm", |a| {
        example(a);
        a.snap.layout = Layout::Found([Part::Ready, Part::Missing], Vec::new());
        a.layout_step = LayoutStep::Confirm;
    }),
    ("update-new", |a| {
        example(a);
        a.snap.update = Update::New(update::Release::example("0.3.0"));
    }),
    ("update-failed", |a| {
        example(a);
        a.snap.update = Update::Failed("Could not reach GitHub: the server name could not be resolved".into(), None);
    }),
    ("keyboard-moved", |a| {
        example(a);
        a.cfg.keyboard = KeyboardLook { opacity: 70, size: 1.3, place: Some((0.5, 0.3)) };
    }),
    ("menu", |a| {
        example(a);
        a.open_menu = Some("headset-output");
    }),
];
