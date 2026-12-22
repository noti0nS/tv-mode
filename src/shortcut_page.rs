//! The screens for your own shortcuts: the list of buttons, and choosing what one does.
use crate::engine::Cmd;
use crate::i18n::{t, tf};
use crate::shortcuts::{self, Action, BUTTONS, Button, Shortcut, TASKS, Task};
use crate::theme::*;
use crate::ui::App;
use rune::{El, TextEdit, col, el, row, text};
use rune_kit::{Button as Press, ButtonVariant, ControlSize, Kit, SegmentedControl, TextInput};

#[derive(Default)]
pub struct Page {
    pub open: bool,
    /// The button being given something to do.
    choosing: Option<Button>,
    kind: usize,
    /// Start menu programs, once read.
    programs: Option<Vec<(String, String)>>,
    search: TextEdit,
    keys: TextEdit,
    file: TextEdit,
    /// What was typed cannot be used.
    refused: bool,
}

impl Page {
    /// Each screen scrolls on its own.
    pub fn key(&self) -> &'static str {
        match (self.open, self.choosing) {
            (true, Some(_)) => "shortcut-choose",
            (true, None) => "shortcuts-page",
            _ => "page",
        }
    }
}

const KINDS: [&str; 4] = [crate::tn!("Program"), crate::tn!("Action"), crate::tn!("Keys"), crate::tn!("File or link")];
/// Enough to scan; typing finds the rest.
const SHOWN: usize = 40;

pub fn show(a: &mut App) {
    a.shortcuts.open = true;
}

fn choose(a: &mut App, b: Button) {
    let p = &mut a.shortcuts;
    (p.choosing, p.kind, p.refused) = (Some(b), 0, false);
    (p.search, p.keys, p.file) = Default::default();
    if let Some(s) = a.cfg.shortcuts.iter().find(|s| s.button == b) {
        match &s.action {
            Action::Open(t) if t.starts_with("shell:AppsFolder") => {}
            Action::Open(t) => (p.kind, p.file) = (3, TextEdit::new(t.clone())),
            Action::Do(_) => p.kind = 1,
            Action::Keys(k) => (p.kind, p.keys) = (2, TextEdit::new(k.clone())),
        }
    }
    // Read each time, so a program installed meanwhile is there. The old list shows until then.
    if let Some(later) = a.later.clone() {
        std::thread::spawn(move || {
            let all = shortcuts::programs();
            later(Box::new(move |a| a.shortcuts.programs = Some(all)));
        });
    }
}

fn save(a: &mut App, name: String, action: Action) {
    let Some(button) = a.shortcuts.choosing.take() else { return };
    a.change(|c| {
        c.shortcuts.retain(|s| s.button != button);
        c.shortcuts.push(Shortcut { button, name, action });
        c.shortcuts.sort_by_key(|s| BUTTONS.iter().position(|b| b.0 == s.button));
    });
}

fn save_keys(a: &mut App) {
    let typed = a.shortcuts.keys.text.trim().to_string();
    if shortcuts::parse_keys(&typed).is_some() { save(a, typed.clone(), Action::Keys(typed)) } else { a.shortcuts.refused = true }
}

fn save_file(a: &mut App) {
    match shortcuts::target(&a.shortcuts.file.text) {
        Some((open, name)) => save(a, name, Action::Open(open)),
        None => a.shortcuts.refused = true,
    }
}

fn browse(a: &mut App) {
    let Some(later) = a.later.clone() else { return };
    std::thread::spawn(move || {
        if let Some(path) = shortcuts::pick_file() {
            later(Box::new(move |a| {
                a.shortcuts.file = TextEdit::new(path);
                save_file(a);
            }));
        }
    });
}

pub fn view(s: &App, k: &Kit) -> El {
    match s.shortcuts.choosing {
        Some(b) => choosing(s, k, b),
        None => list(s, k),
    }
}

fn header(k: &Kit, title: String, note: &str, back: &str, on_back: fn(&mut App)) -> El {
    row()
        .w_full()
        .gap(24.0)
        .center_y()
        .child(
            col().w(0.0).grow(1.0).gap(4.0).child(text(title).font(headline()).color(*INK)).child(text(note).w_full().wrap().font(body()).color(*INK_2)),
        )
        .child(button(back, ButtonVariant::Contrast).on_press(on_back).build(k).key("shortcut-back"))
}

fn button(name: &str, v: ButtonVariant) -> Press {
    Press::new(name).variant(v).control_size(ControlSize::Large)
}

fn panel() -> El {
    col().w_full().px(22.0).radius(16.0).fill(*PANEL).border(1.0, line())
}

fn pill(s: String) -> El {
    row().child(row().px(8.0).py(3.0).radius(6.0).border(1.0, edge()).child(text(s).font(mono()).color(*INK)))
}

fn list(s: &App, k: &Kit) -> El {
    let mut p = panel();
    for (i, (b, name)) in BUTTONS.into_iter().enumerate() {
        if i > 0 {
            p = p.child(el().w_full().h(1.0).fill(line()));
        }
        let set = s.cfg.shortcuts.iter().find(|s| s.button == b);
        // An action is kept under its English name, so it follows the language.
        let what = set.map_or(t("Nothing yet"), |s| s.shown());
        let mut buttons = row().gap(8.0).center_y();
        if set.is_some() {
            buttons = buttons
                .child(Press::new(t("Try")).variant(ButtonVariant::Ghost).control_size(ControlSize::Large).help(tf("Try Xbox + {name}", &[("name", t(name))])).on_press(move |a: &mut App| a.tell(Cmd::Run(b))).build(k).key(format!("try-{name}")))
                .child(Press::new(t("Remove")).variant(ButtonVariant::Ghost).control_size(ControlSize::Large).help(tf("Remove Xbox + {name}", &[("name", t(name))])).on_press(move |a: &mut App| a.change(|c| c.shortcuts.retain(|s| s.button != b))).build(k).key(format!("remove-{name}")));
        }
        buttons = buttons.child(
            Press::new(if set.is_some() { t("Change") } else { t("Choose") })
                .variant(ButtonVariant::Outline)
                .control_size(ControlSize::Large)
                .help(tf("Choose what Xbox + {name} does", &[("name", t(name))]))
                .on_press(move |a: &mut App| choose(a, b))
                .build(k)
                .key(format!("choose-{name}")),
        );
        p = p.child(
            row()
                .key(format!("shortcut-{name}"))
                .w_full()
                .min_h(58.0)
                .py(10.0)
                .gap(16.0)
                .center_y()
                .child(row().min_w(190.0).child(pill(format!("Xbox + {}", t(name)))))
                .child(text(what).w(0.0).grow(1.0).font(label()).color(if set.is_some() { *INK } else { *INK_3 }).max_lines(1))
                .child(buttons),
        );
    }
    col()
        .key("shortcuts")
        .w_full()
        .pt(24.0)
        .gap(28.0)
        .child(header(k, t("Your shortcuts").into(), t("Hold the Xbox button, then press the other one. Works on the desktop and in Big Picture."), t("Back"), |a| a.shortcuts.open = false))
        .child(p)
}

fn choosing(s: &App, k: &Kit, b: Button) -> El {
    let p = &s.shortcuts;
    let kinds = SegmentedControl::new(&KINDS.map(t), Some(p.kind))
        .label(t("What to do"))
        .fit()
        .on_pick(|a: &mut App, i, _| (a.shortcuts.kind, a.shortcuts.refused) = (i, false))
        .build(k);
    let content = match p.kind {
        0 => programs(s, k),
        1 => tasks(s),
        2 => typed(s, k, &p.keys, "Ctrl+Shift+S", |a| &mut a.shortcuts.keys, save_keys, crate::tn!("Ctrl, Alt, Shift and Win, then one more key. Enter, Esc, Tab, PrtSc and F1 to F24 also work."), crate::tn!("These keys are not valid. Try something like Ctrl+Shift+S.")),
        _ => typed(s, k, &p.file, crate::tn!("A file, a folder or a link"), |a| &mut a.shortcuts.file, save_file, crate::tn!("A link can be a site, or a Steam game such as steam://rungameid/620."), crate::tn!("That file was not found, and it is not a link either."))
            .child(row().child(button(t("Find a file"), ButtonVariant::Outline).on_press(browse).build(k).key("shortcut-browse"))),
    };
    col()
        .key("shortcut-choosing")
        .w_full()
        .pt(24.0)
        .gap(24.0)
        .child(header(k, format!("Xbox + {}", b.label()), t("Choose what it does."), t("Cancel"), |a| a.shortcuts.choosing = None))
        .child(row().child(kinds))
        .child(content)
}

/// Every row saves on press.
fn options(rows: Vec<(String, bool, Action)>) -> El {
    let mut p = panel().px(8.0).py(8.0);
    for (i, (name, now, action)) in rows.into_iter().enumerate() {
        // An action is saved under its English name and shown in the language being spoken.
        let title = if matches!(action, Action::Do(_)) { t(&name).to_string() } else { name.clone() };
        p = p.child(
            row()
                .key(format!("option-{i}-{name}"))
                .role("button")
                .label(title.clone())
                .focusable(true)
                .hit()
                .w_full()
                .min_h(42.0)
                .px(14.0)
                .radius(10.0)
                .center_y()
                .hover(INK.alpha(0.06))
                .on_press(move |a: &mut App| save(a, name.clone(), action.clone()))
                .child(text(title).w(0.0).grow(1.0).font(label()).color(*INK).max_lines(1))
                .child(text(if now { t("In use") } else { "" }).font(small()).color(*INK_2)),
        );
    }
    p
}

fn current(s: &App) -> Option<&Action> {
    s.cfg.shortcuts.iter().find(|c| Some(c.button) == s.shortcuts.choosing).map(|c| &c.action)
}

fn tasks(s: &App) -> El {
    options(TASKS.iter().map(|(t, name)| (name.to_string(), current(s) == Some(&Action::Do(*t)), Action::Do(*t))).collect())
}

fn programs(s: &App, k: &Kit) -> El {
    let p = &s.shortcuts;
    let search = TextInput::new(&p.search)
        .placeholder(t("Search your programs"))
        .label(t("Search your programs"))
        .large()
        .height(40.0)
        .text_style(body())
        .width(None)
        .on_edit(|a: &mut App| &mut a.shortcuts.search);
    let search = if p.search.text.is_empty() { search } else { search.clear_button() };
    let search = search.build(k).key("program-search");
    let mut c = col().w_full().gap(14.0).child(search);
    let Some(all) = &p.programs else {
        return c.child(text(t("Reading your programs")).font(body()).color(*INK_3));
    };
    let find = p.search.text.trim().to_lowercase();
    let found: Vec<_> = all.iter().filter(|(n, _)| n.to_lowercase().contains(&find)).collect();
    if found.is_empty() {
        return c.child(text(t("No program has that name. File or link can find it on your disk.")).w_full().wrap().font(body()).color(*INK_2));
    }
    let more = found.len().saturating_sub(SHOWN);
    c = c.child(options(
        found
            .into_iter()
            .take(SHOWN)
            .map(|(n, open)| {
                let action = Action::Open(open.clone());
                (n.clone(), current(s) == Some(&action), action)
            })
            .collect(),
    ));
    if more > 0 {
        c = c.child(text(tf("{count} more. Type part of the name to find them.", &[("count", &more.to_string())])).font(small()).color(*INK_3));
    }
    c
}

#[allow(clippy::too_many_arguments)]
fn typed(s: &App, k: &Kit, edit: &TextEdit, example: &str, field: fn(&mut App) -> &mut TextEdit, done: fn(&mut App), help: &str, wrong: &str) -> El {
    let refused = s.shortcuts.refused;
    let input = TextInput::new(edit)
        .placeholder(t(example))
        .label(t(example))
        .large()
        .height(40.0)
        .text_style(body())
        .width(None)
        .invalid(refused)
        .on_edit(field)
        .on_change(|a: &mut App, _| a.shortcuts.refused = false)
        .on_submit(move |a: &mut App, _| done(a))
        .build(k)
        .key(format!("typed-{example}"));
    col()
        .w_full()
        .gap(12.0)
        .child(row().w_full().gap(10.0).center_y().child(col().w(0.0).grow(1.0).child(input)).child(button(t("Save"), ButtonVariant::Contrast).on_press(done).build(k).key("typed-save")))
        .child(text(t(if refused { wrong } else { help })).w_full().wrap().font(small()).color(if refused { *WARN } else { *INK_2 }))
}

// ---------- Example states, for snapshots ----------

pub fn example(a: &mut App) {
    let s = |button, name: &str, action| Shortcut { button, name: name.into(), action };
    a.shortcuts.open = true;
    a.cfg.shortcuts = vec![
        s(Button::Up, "Snipping Tool", Action::Open("shell:AppsFolder\\snip".into())),
        s(Button::Down, "Show the desktop", Action::Do(Task::ShowDesktop)),
        s(Button::B, "Ctrl+Shift+S", Action::Keys("Ctrl+Shift+S".into())),
    ];
}

pub fn example_new(a: &mut App) {
    choose(a, Button::Up);
    let names = ["Brave", "Calculator", "Discord", "Notepad", "Snipping Tool", "Spotify", "Steam"];
    a.shortcuts.programs = Some(names.iter().map(|n| (n.to_string(), if *n == "Snipping Tool" { "shell:AppsFolder\\snip".into() } else { String::new() })).collect());
}
