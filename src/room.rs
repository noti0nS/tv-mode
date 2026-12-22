//! The first screen: your room. The screens and the headset are drawn where the picture and the
//! sound go, joined to the PC by a yellow cable (picture) and a red one (sound), as on RCA plugs.
//! The lights are on while you are at the desk and go out when Big Picture is on the TV. By day or
//! by night follows the theme.
use crate::config::{Config, Sound};
use crate::engine::{Cmd, End, Snapshot, TV_MISSING, short};
use crate::i18n::{t, tf};
use crate::steam::Layout;
use crate::sys::Screen;
use crate::theme::*;
use crate::ui::App;
use rune::{Align, Color, El, LineCap, Shape, TextStyle, canvas, col, el, row, text};
use rune_kit::{Kit, Menu, MenuItem, Placement};

/// The room is drawn at this size. A larger window gets more wall.
pub const SIZE: (f32, f32) = (960.0, 640.0);
/// Where the wall ends and the skirting board starts.
const WALL_END: f32 = 384.0;
const SKIRTING: f32 = 8.0;

/// The colours of the room, with the lights on or off.
#[derive(Clone, Copy)]
pub struct Light {
    wall: Color,
    floor: Color,
    skirting: Color,
    pub ink: Color,
    warn: Color,
    wood: Color,
    metal: Color,
    object: Color,
    casing: Color,
    monitor: Color,
    monitor_ink: Color,
    tv: Color,
    tv_ink: Color,
    button: Color,
    button_ink: Color,
}

pub fn light(s: &App) -> Light {
    if s.snap.active {
        Light {
            wall: rgb(0x17254a),
            floor: rgb(0x0f1935),
            skirting: rgb(0x22335f),
            ink: rgb(0xeaf0fa),
            warn: rgb(0xff9aa8),
            wood: rgb(0x2e4274),
            metal: rgb(0x40568c),
            object: rgb(0xc7d3ea),
            casing: rgb(0x0a1126),
            monitor: rgb(0x1c2a50),
            monitor_ink: rgb(0xb3c1de),
            tv: rgb(0xffd34a),
            tv_ink: rgb(0x241b02),
            button: rgb(0xffd34a),
            button_ink: rgb(0x241b02),
        }
    } else if night() {
        // A lamp on: the wall is still seen, and what is off is darker than it.
        Light {
            wall: *WALL,
            floor: *CANVAS,
            skirting: rgb(0x31505f),
            ink: *INK,
            warn: *WARN,
            wood: rgb(0x55788a),
            metal: rgb(0x7c9aa9),
            object: *INK,
            casing: rgb(0x0a1419),
            monitor: rgb(0x36525f),
            monitor_ink: *INK,
            tv: rgb(0x13222b),
            tv_ink: *INK,
            button: *INK,
            button_ink: *CANVAS,
        }
    } else {
        Light {
            wall: *WALL,
            floor: *CANVAS,
            skirting: *PANEL,
            ink: *INK,
            warn: *WARN,
            wood: rgb(0x5f7f90),
            metal: rgb(0x34505f),
            object: *INK,
            casing: *INK,
            monitor: *PANEL,
            monitor_ink: *INK,
            tv: rgb(0x263f4d),
            tv_ink: rgb(0xeef4f7),
            button: *INK,
            button_ink: Color::WHITE,
        }
    }
}

/// What the room shows.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Now {
    /// The screens have not been read yet.
    Looking,
    /// No screen has been chosen as the TV.
    NoTv,
    /// The chosen TV is not among the screens.
    TvGone,
    /// Big Picture is open, and moves when the TV answers.
    Waiting,
    Playing,
    /// Big Picture closed, and the game is still on the TV.
    GameOnly,
    /// Big Picture is open, and we have not moved it.
    AlreadyOpen,
    Ready,
    /// Ready, but it moves only when asked.
    ByHand,
}

fn now(cfg: &Config, sn: &Snapshot) -> Now {
    if sn.active && sn.big_picture.is_none() && sn.game.is_some() {
        Now::GameOnly
    } else if sn.active {
        Now::Playing
    } else if sn.waiting {
        Now::Waiting
    } else if sn.screens.is_empty() {
        Now::Looking
    } else if cfg.tv.is_empty() {
        Now::NoTv
    } else if !sn.screens.iter().any(|s| s.id == cfg.tv) {
        Now::TvGone
    } else if sn.big_picture.is_some() {
        Now::AlreadyOpen
    } else if cfg.watch {
        Now::Ready
    } else {
        Now::ByHand
    }
}

/// Where the sound is while playing, and where it will go otherwise. None draws no cable.
fn sound_at(cfg: &Config, sn: &Snapshot) -> Option<Sound> {
    if !sn.active {
        return (cfg.sound != Sound::Leave).then_some(cfg.sound);
    }
    let at = |name: &str| !name.is_empty() && sn.output.as_deref() == Some(name);
    if at(&cfg.tv_audio) {
        Some(Sound::Tv)
    } else if at(&cfg.headset_audio) {
        Some(Sound::Headset)
    } else {
        None
    }
}

fn the_tv(s: &App) -> Option<&Screen> {
    s.snap.screens.iter().find(|d| d.id == s.cfg.tv)
}

pub fn view(s: &App, k: &Kit, layer: &mut Vec<El>) -> El {
    let l = light(s);
    let n = now(&s.cfg, &s.snap);
    let back = col()
        .absolute(0.0, 0.0)
        .w_full()
        .h_full()
        .child(el().w_full().h(0.0).grow(1.0).fill(l.wall))
        .child(el().w_full().h(SKIRTING).fill(l.skirting))
        .child(el().w_full().h(SIZE.1 - WALL_END - SKIRTING).fill(l.floor));
    let mut stage = el().key("room").w(SIZE.0).h(SIZE.1).child(furniture(s, l).absolute(0.0, 0.0).w(SIZE.0).h(SIZE.1));
    for m in monitors(s, l, n) {
        stage = stage.child(m);
    }
    let stage = stage
        .child(tv(s, l, n).absolute(452.0, 68.0))
        .child(headset(s, l).absolute(300.0, 72.0))
        .child(words(s, k, l, n, layer).absolute(48.0, 410.0))
        .child(buttons(s, l, n).absolute(48.0, 564.0));
    el().w_full().h_full().child(back).child(col().absolute(0.0, 0.0).w_full().h_full().items_center().justify_end().child(stage))
}

// ---------- The drawing ----------

fn furniture(s: &App, l: Light) -> El {
    let r = |x: f32, y: f32, w: f32, h: f32| [x, y, w, h];
    let mut d = Shape::new();
    if s.snap.active {
        // The TV lights the floor in front of it.
        d = d.fill([[452.0, 392.0], [892.0, 392.0], [1006.0, 640.0], [330.0, 640.0]], rgb(0x1a2850));
    }
    // The desk, what the other screens stand on, and the PC.
    d = d.rounded_rect(r(66.0, 326.0, 298.0, 10.0), 2.0, l.wood).rect(r(80.0, 336.0, 8.0, 70.0), l.wood).rect(r(342.0, 336.0, 8.0, 70.0), l.wood);
    for (x, _, w, _) in places(others(s).count()) {
        let (mid, foot) = (x + w / 2.0, w * 0.42);
        d = d.rect(r(mid - 9.0, 300.0, 18.0, 26.0), l.metal).rounded_rect(r(mid - foot / 2.0, 320.0, foot, 6.0), 2.0, l.metal);
    }
    d = d.rounded_rect(r(262.0, 344.0, 50.0, 62.0), 4.0, l.metal).rounded_rect(r(270.0, 354.0, 20.0, 4.0), 2.0, l.wall);
    // What the TV stands on.
    d = d
        .rounded_rect(r(502.0, 350.0, 340.0, 50.0), 3.0, l.wood)
        .rect(r(669.0, 358.0, 6.0, 34.0), l.metal)
        .rect(r(540.0, 316.0, 10.0, 34.0), l.metal)
        .rect(r(794.0, 316.0, 10.0, 34.0), l.metal);
    // The headset, on its hook.
    d = d
        .rounded_rect(r(368.0, 138.0, 8.0, 22.0), 4.0, l.wood)
        .stroke_svg("M344 186 A28 28 0 0 1 400 186", 8.0, LineCap::Round, l.object)
        .rounded_rect(r(335.0, 178.0, 18.0, 36.0), 8.0, l.object)
        .rounded_rect(r(391.0, 178.0, 18.0, 36.0), 8.0, l.object);
    let cable = |d: Shape, path: &str, c: Color| d.stroke_svg(path, 10.0, LineCap::Round, l.casing).stroke_svg(path, 5.0, LineCap::Round, c);
    let there = the_tv(s).is_some();
    d = cable(d, if there { "M312 374 H428 V284 H456" } else { "M312 374 H414" }, *PICTURE);
    if !there {
        // The plug, out of its socket.
        d = d.rounded_rect(r(414.0, 366.0, 20.0, 16.0), 3.0, l.casing).rect(r(434.0, 368.0, 11.0, 12.0), l.casing).rect(r(434.0, 370.0, 9.0, 8.0), *PICTURE);
    }
    match sound_at(&s.cfg, &s.snap) {
        Some(Sound::Tv) if there => d = cable(d, "M312 356 H410 V250 H456", *SOUND),
        Some(Sound::Headset) => d = cable(d, "M312 356 H344 V214", *SOUND),
        _ => {}
    }
    canvas(d).key("furniture").a11y_hidden()
}

/// The screens that are not the TV: they stand on the desk.
fn others(s: &App) -> impl Iterator<Item = &Screen> {
    s.snap.screens.iter().filter(|d| d.id != s.cfg.tv)
}

/// The desk has room for two. More are left out of the drawing, but can still be chosen as the TV.
fn places(n: usize) -> Vec<(f32, f32, f32, f32)> {
    match n {
        0 => Vec::new(),
        1 => vec![(108.0, 188.0, 194.0, 114.0)],
        _ => vec![(72.0, 230.0, 122.0, 72.0), (202.0, 230.0, 122.0, 72.0)],
    }
}

fn monitors(s: &App, l: Light, n: Now) -> Vec<El> {
    let place = places(others(s).count());
    let small = place.len() > 1;
    others(s)
        .zip(place)
        .map(|(d, (x, y, w, h))| {
            let id = d.id.clone();
            // Big Picture is here for now: this one is lit.
            let lit = n == Now::Waiting && s.snap.big_picture.as_ref() == Some(&d.id);
            let (fill, ink) = if lit { (rgb(0xffd34a), rgb(0x241b02)) } else { (l.monitor, l.monitor_ink) };
            let mut m = col()
                .key(format!("screen-{}", d.id))
                .absolute(x, y)
                .w(w)
                .h(h)
                .px(if small { 12.0 } else { 18.0 })
                .py(if small { 12.0 } else { 17.0 })
                .radius(6.0)
                .fill(fill)
                .border(5.0, l.casing)
                .child(text(d.name.clone()).w_full().font(TextStyle::new(if small { 12.0 } else { 14.0 }, 600.0).lh(18.0)).color(ink).max_lines(1));
            m = if lit {
                let tile = |w: f32, c: u32| el().w(w).h(if small { 22.0 } else { 34.0 }).radius(2.0).fill(rgb(c));
                let k = if small { 0.6 } else { 1.0 };
                let row = row().gap(6.0 * k).a11y_hidden().child(tile(60.0 * k, 0x2b2205));
                m.justify_between().child((0..3).fold(row, |r, _| r.child(tile(28.0 * k, 0xd99a00))))
            } else {
                m.child(text(size(d)).font(note_text()).color(ink).max_lines(1))
            };
            // Asked which one is the TV, pressing it is an answer too.
            if n != Now::NoTv {
                return m;
            }
            m.role("button")
                .label(tf("{name}. Use this screen as the TV", &[("name", &d.name)]))
                .focusable(true)
                .hit()
                .hover(l.monitor_ink.alpha(0.08))
                .on_press(move |a: &mut App| choose_tv(a, &id))
        })
        .collect()
}

fn size(d: &Screen) -> String {
    format!("{} × {}", d.w, d.h)
}

fn note_text() -> TextStyle {
    TextStyle::new(12.5, 400.0).lh(18.0)
}

fn tv(s: &App, l: Light, n: Now) -> El {
    let base = col().key("tv").w(440.0).h(248.0).px(26.0).pt(22.0).pb(12.0).justify_between().items_start().radius(8.0);
    let Some(d) = the_tv(s) else {
        // Off, its name is known only from its sound.
        let name = if n == Now::NoTv || s.cfg.tv_audio.is_empty() { t("Your TV") } else { short(&s.cfg.tv_audio) };
        let note = match n {
            Now::Looking => "",
            Now::NoTv => t("Not chosen yet"),
            Now::Waiting => t("Not answering yet"),
            _ => t("Not connected"),
        };
        return base.border(3.0, l.metal).border_dash(9.0, 6.0).child(names(name, note.into(), l.ink));
    };
    let note = if s.snap.active && d.main() { tf("{size}, main screen", &[("size", &size(d))]) } else { size(d) };
    let mut b = base.fill(l.tv).border(6.0, l.casing).child(names(&d.name, note, l.tv_ink));
    if s.snap.active {
        // Big Picture's row of games.
        let tile = |w: f32, c: u32| el().w(w).h(74.0).radius(3.0).fill(rgb(c));
        b = b.child(row().gap(8.0).a11y_hidden().child(tile(146.0, 0x2b2205)).child(tile(72.0, 0xd99a00)).child(tile(72.0, 0xd99a00)).child(tile(72.0, 0xd99a00)));
    }
    if s.cfg.tv_audio.is_empty() {
        return b;
    }
    let here = sound_at(&s.cfg, &s.snap) == Some(Sound::Tv);
    let speaker = Shape::new()
        .fill_svg("M2 6.5h3L9 3v12L5 11.5H2z", l.tv_ink)
        .stroke_svg("M12 6.2a4 4 0 0 1 0 5.6M14.2 4a7 7 0 0 1 0 10", 1.5, LineCap::Round, l.tv_ink);
    b.child(
        row()
            .key("sound-tv")
            .role("button")
            .label(if here { sound_here(s) } else { t("Send the sound to the TV") })
            .focusable(true)
            .hit()
            .h(40.0)
            .px(8.0)
            .ml(-8.0)
            .gap(8.0)
            .radius(6.0)
            .center_y()
            .hover(l.tv_ink.alpha(0.1))
            .on_press(|a: &mut App| send_sound(a, Sound::Tv))
            .child(canvas(speaker).w(18.0).h(18.0))
            .child(text(if here { sound_here(s) } else { t("Send the sound here") }).font(label()).color(l.tv_ink)),
    )
}

fn names(name: &str, note: String, ink: Color) -> El {
    col()
        .w_full()
        .child(text(name.to_string()).w_full().font(TextStyle::new(21.0, 600.0).lh(27.0)).color(ink).max_lines(1))
        .child(text(note).font(TextStyle::new(13.5, 400.0).lh(20.0)).color(ink))
}

fn sound_here(s: &App) -> &'static str {
    if s.snap.active { t("Sound is here") } else { t("Sound goes here") }
}

fn headset(s: &App, l: Light) -> El {
    let here = sound_at(&s.cfg, &s.snap) == Some(Sound::Headset);
    let chosen = !s.cfg.headset_audio.is_empty();
    let off = chosen && !s.snap.outputs.is_empty() && !s.snap.outputs.contains(&s.cfg.headset_audio);
    let name = if chosen { short(&s.cfg.headset_audio) } else { t("Headset") };
    let note = if !chosen {
        t("Not chosen yet")
    } else if off {
        t("Turned off")
    } else if here {
        sound_here(s)
    } else {
        t("Send sound here")
    };
    col()
        .key("sound-headset")
        .role("button")
        .label(format!("{name}. {note}"))
        .focusable(true)
        .hit()
        .w(144.0)
        .h(150.0)
        .radius(8.0)
        .items_center()
        .hover(l.ink.alpha(0.06))
        .on_press(|a: &mut App| send_sound(a, Sound::Headset))
        .child(
            col()
                .w_full()
                .h(62.0)
                .px(4.0)
                .items_center()
                .justify_end()
                .child(text(name.to_string()).font(TextStyle::new(13.0, 600.0).lh(17.0)).color(l.ink).wrap().max_lines(2).align(Align::Center))
                .child(text(note).font(note_text()).color(if off { l.warn } else { l.ink }).wrap().max_lines(2).align(Align::Center)),
        )
}

/// While playing the sound moves now. Before that, it changes where the sound will go.
fn send_sound(a: &mut App, to: Sound) {
    let known = if to == Sound::Tv { &a.cfg.tv_audio } else { &a.cfg.headset_audio };
    if known.is_empty() {
        a.settings = true;
    } else if a.snap.active {
        a.tell(Cmd::Sound(to));
    } else {
        a.change(|c| c.sound = to);
    }
}

// ---------- What it says ----------

fn say() -> TextStyle {
    TextStyle::new(17.0, 400.0).lh(26.0)
}

fn strong() -> TextStyle {
    TextStyle { weight: 600.0, ..say() }
}

/// A stretch of a sentence, as items of a row that wraps. English is short enough to stay in one
/// piece. Other languages run longer, so they go word by word; what has no spaces wraps inside.
fn pieces(stretch: &str, ink: Color) -> Vec<El> {
    let part = |t: &str| text(t.to_string()).font(say()).color(ink);
    let stretch = stretch.trim();
    if stretch.is_empty() {
        Vec::new()
    } else if crate::i18n::code() == "en" {
        vec![part(stretch)]
    } else {
        stretch.split_whitespace().map(|w| part(w).max_w(864.0).wrap()).collect()
    }
}

/// A translated sentence with things to press in it, in the order the translation puts them.
/// `thing` makes what stands for each `{name}`.
fn sentence(template: &str, ink: Color, mut thing: impl FnMut(&str) -> El) -> Vec<El> {
    let mut all = template.split('{');
    let mut out = pieces(all.next().unwrap_or_default(), ink);
    for part in all {
        let Some((name, rest)) = part.split_once('}') else { continue };
        // What touches the thing, such as a full stop, stays against it.
        let (touching, rest) = rest.split_at(rest.find(char::is_whitespace).unwrap_or(rest.len()));
        let mut item = thing(name);
        if !touching.is_empty() {
            item = row().items_start().child(item).child(text(touching.to_string()).font(say()).color(ink));
        }
        out.push(item);
        out.extend(pieces(rest, ink));
    }
    out
}

/// A row for the items of a sentence.
fn flow() -> El {
    row().w_full().flex_wrap().gap(6.0).items_start()
}

fn words(s: &App, k: &Kit, l: Light, n: Now, layer: &mut Vec<El>) -> El {
    let head = match n {
        Now::Looking => t("Looking for your screens"),
        Now::NoTv => t("Which screen is your TV?"),
        Now::TvGone => t("The TV is not answering"),
        Now::Waiting => t("Waiting for the TV"),
        Now::Playing => t("Big Picture is on the TV"),
        Now::GameOnly => t("Your game is on the TV"),
        Now::AlreadyOpen => t("Big Picture is already open"),
        Now::Ready => t("Ready for Big Picture"),
        Now::ByHand => t("It moves only when you ask"),
    };
    let part = |t: &str| text(t.to_string()).font(say()).color(l.ink);
    let line = |t: &str| part(t).w_full().wrap();
    let c = col().key("status").w(864.0).items_start().gap(2.0).child(text(head).font(headline()).color(l.ink));
    let mut c = match n {
        Now::Looking => c,
        Now::Playing if s.cfg.restore => c.child(line(t("Your screens and sound go back to where they were when you close it."))),
        Now::Playing => c.child(line(t("Things stay this way when you close it."))),
        Now::GameOnly if s.cfg.restore => c.child(line(t("Your screens and sound go back to where they were when you close it."))),
        Now::GameOnly => c.child(line(t("Things stay this way when you close it."))),
        Now::Waiting => {
            let on = s.snap.big_picture.as_ref().and_then(|b| s.snap.screens.iter().find(|d| d.id == *b));
            let said = match on {
                Some(d) => tf("Big Picture is on {screen} for now, and moves by itself as soon as the TV answers.", &[("screen", &d.name)]),
                None => t("Big Picture is on another screen for now, and moves by itself as soon as the TV answers.").to_string(),
            };
            c.child(line(&said))
        }
        Now::TvGone => c.child(line(t("Turn it on, or check the HDMI cable."))),
        Now::AlreadyOpen => {
            let said = match the_tv(s) {
                Some(d) => tf("Move it to {screen} when you are ready.", &[("screen", &d.name)]),
                None => t("Move it to the TV when you are ready.").to_string(),
            };
            c.child(line(&said))
        }
        Now::NoTv => {
            let items = sentence(t("Big Picture will go to {screen}"), l.ink, |_| picture_word(s, k, l, layer));
            c.child(items.into_iter().fold(flow(), El::child))
        }
        Now::Ready | Now::ByHand => {
            // With the sound left alone, `{sound}` reads "stays where it is".
            let template = match (n == Now::Ready, s.cfg.sound == Sound::Leave) {
                (true, false) => t("When Big Picture opens, the picture goes to {screen} and the sound to {sound}."),
                (true, true) => t("When Big Picture opens, the picture goes to {screen} and the sound {sound}."),
                (false, false) => t("Open it here, and the picture goes to {screen} and the sound to {sound}."),
                (false, true) => t("Open it here, and the picture goes to {screen} and the sound {sound}."),
            };
            let mut items = sentence(template, l.ink, |name| if name == "screen" { picture_word(s, k, l, layer) } else { sound_word(s, k, l, layer) });
            if s.cfg.restore {
                items.extend(pieces(t("When it closes, everything goes back."), l.ink));
            }
            c.child(items.into_iter().fold(flow(), El::child))
        }
    };
    // One more line when something is wrong. The missing TV is said above.
    let no_layout = matches!(s.snap.layout, Layout::Found(..) | Layout::NoAccount) && !s.snap.layout.ready();
    if let Some(p) = s.snap.problem.as_ref().filter(|p| *p != t(TV_MISSING)) {
        c = c.child(text(p.clone()).key("problem").role("alert").w_full().wrap().max_lines(2).font(TextStyle::new(15.0, 600.0).lh(21.0)).color(l.warn));
    } else if no_layout {
        c = c.child(
            row()
                .key("layout-alert")
                .role("alert")
                .flex_wrap()
                .gap(6.0)
                .items_start()
                .child(part(t("The controller cannot run the desktop yet.")).color(l.warn))
                .child(underlined("layout-fix", t("Add its buttons to Steam"), l.warn).on_press(|a: &mut App| a.settings = true)),
        );
    }
    c
}

/// Words in a sentence that can be pressed.
fn underlined(key: &str, words: &str, ink: Color) -> El {
    col()
        .key(key.to_string())
        .role("button")
        .label(words.to_string())
        .focusable(true)
        .hit()
        .radius(4.0)
        .hover(ink.alpha(0.08))
        .child(text(words.to_string()).font(strong()).color(ink))
        .child(el().w_full().h(2.0).fill(ink))
}

/// How large the words in a sentence are.
#[derive(Clone, Copy, PartialEq)]
pub enum Underline {
    Usual,
    Large,
}

/// A word in the sentence that can be changed, underlined in the colour of its cable.
pub fn word(s: &App, ink: Color, size: Underline, key: &'static str, what: &str, value: &str, line: Color) -> Menu {
    let open = s.open_menu == Some(key);
    let (font, wide) = if size == Underline::Large { (TextStyle::new(19.0, 600.0).lh(30.0), 420.0) } else { (strong(), 300.0) };
    let trigger = col()
        .role("button")
        .label(format!("{what}: {value}"))
        .focusable(true)
        .hit()
        .max_w(wide)
        .radius(4.0)
        .hover(ink.alpha(0.07))
        .on_press(move |a: &mut App| a.open_menu = if a.open_menu == Some(key) { None } else { Some(key) })
        .child(text(value.to_string()).font(font).color(ink).max_lines(1))
        .child(el().w_full().h(4.0).fill(line));
    Menu::new(key)
        .label(what)
        .open(open)
        .placement(if size == Underline::Large { Placement::BottomStart } else { Placement::TopStart })
        .min_width(260.0)
        .padding(6.0)
        .on_close(|a: &mut App| a.open_menu = None)
        .trigger(trigger)
}

fn choose_tv(a: &mut App, id: &str) {
    // A TV carries its own sound, under the same name.
    let name = a.snap.screens.iter().find(|d| d.id == id).map(|d| d.name.clone());
    let sound = name.and_then(|n| a.snap.outputs.iter().find(|o| o.starts_with(&n)).cloned());
    a.change(|c| {
        if c.tv != id && let Some(o) = sound {
            c.tv_audio = o;
        }
        c.tv = id.into();
    });
}

fn picture_word(s: &App, k: &Kit, l: Light, layer: &mut Vec<El>) -> El {
    let value = the_tv(s).map_or(t("choose a screen"), |d| d.name.as_str());
    let mut m = word(s, l.ink, Underline::Usual, "picture-word", t("Screen to use as the TV"), value, *PICTURE);
    for d in &s.snap.screens {
        let id = d.id.clone();
        m = m.item(MenuItem::new(format!("{}, {}", d.name, size(d))).key(id.clone()).checked(d.id == s.cfg.tv).on_select(move |a: &mut App| {
            a.open_menu = None;
            choose_tv(a, &id);
        }));
    }
    m.build(k, layer)
}

fn sound_word(s: &App, k: &Kit, l: Light, layer: &mut Vec<El>) -> El {
    let c = &s.cfg;
    let chosen = match c.sound {
        Sound::Tv => Some(&c.tv_audio),
        Sound::Headset => Some(&c.headset_audio),
        Sound::Leave => None,
    };
    let value = match chosen {
        None => t("stays where it is"),
        Some(o) if o.is_empty() => t("choose an output"),
        Some(o) => short(o),
    };
    let mut m = word(s, l.ink, Underline::Usual, "sound-word", t("Where the sound goes"), value, *SOUND);
    let tv_name = the_tv(s).map(|d| d.name.clone());
    for o in s.outputs() {
        let of_tv = o == c.tv_audio || (c.tv_audio.is_empty() && tv_name.as_ref().is_some_and(|n| o.starts_with(n)));
        m = m.item(MenuItem::new(short(&o)).key(o.clone()).checked(chosen == Some(&o)).on_select(move |a: &mut App| {
            a.open_menu = None;
            let o = o.clone();
            a.change(|c| if of_tv { (c.tv_audio, c.sound) = (o, Sound::Tv) } else { (c.headset_audio, c.sound) = (o, Sound::Headset) });
        }));
    }
    m.separator()
        .item(MenuItem::new(t("Leave it where it is")).key("leave").checked(c.sound == Sound::Leave).on_select(|a: &mut App| {
            a.open_menu = None;
            a.change(|c| c.sound = Sound::Leave);
        }))
        .build(k, layer)
}

// ---------- What to do ----------

fn buttons(s: &App, l: Light, n: Now) -> El {
    let action: Option<(&str, fn() -> Cmd)> = match n {
        Now::Looking | Now::NoTv => None,
        Now::Playing => Some((t("Close Big Picture"), || Cmd::Close)),
        Now::GameOnly => Some((t("Put everything back now"), || Cmd::End(End::Desk))),
        Now::Waiting => Some((t("Stay on this screen"), || Cmd::StayHere)),
        Now::AlreadyOpen => Some((t("Move it to the TV"), || Cmd::Start)),
        Now::TvGone if s.snap.big_picture.is_some() => Some((t("Look again"), || Cmd::Start)),
        _ => Some((t("Open Big Picture"), || Cmd::Start)),
    };
    let mut b = row().w(864.0).h(48.0).center_y().gap(8.0);
    if let Some((name, cmd)) = action {
        b = b.child(
            press("start", name, l.button_ink, 600.0).h(48.0).px(24.0).fill(l.button).hover(l.button_ink.alpha(0.12)).on_press(move |a: &mut App| a.tell(cmd())),
        );
    }
    let nav = |key, name| press(key, name, l.ink, 500.0).h(44.0).px(12.0).hover(l.ink.alpha(0.08));
    b.child(el().w(0.0).grow(1.0))
        .child(nav("games-open", t("Games")).on_press(crate::games_page::show))
        .child(nav("help-open", t("Controller")).on_press(|a: &mut App| a.help = true))
        .child(nav("settings-open", t("Settings")).mr(-12.0).on_press(|a: &mut App| a.settings = true))
}

fn press(key: &str, name: &str, ink: Color, weight: f32) -> El {
    row()
        .key(key.to_string())
        .role("button")
        .label(name.to_string())
        .focusable(true)
        .hit()
        .center()
        .radius(6.0)
        .child(text(name.to_string()).font(TextStyle::new(16.0, weight).lh(22.0)).color(ink))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn screen(id: &str) -> Screen {
        Screen { id: id.into(), name: id.into(), x: 0, y: 0, w: 1920, h: 1080 }
    }

    #[test]
    fn the_room_shows_what_is_going_on() {
        let (mut cfg, mut sn) = (Config::default(), Snapshot::default());
        assert_eq!(now(&cfg, &sn), Now::Looking);
        sn.screens.push(screen("MON"));
        assert_eq!(now(&cfg, &sn), Now::NoTv);
        cfg.tv = "TV".into();
        assert_eq!(now(&cfg, &sn), Now::TvGone);
        sn.screens.push(screen("TV"));
        assert_eq!(now(&cfg, &sn), Now::Ready);
        sn.big_picture = Some("MON".into());
        assert_eq!(now(&cfg, &sn), Now::AlreadyOpen);
        sn.waiting = true;
        assert_eq!(now(&cfg, &sn), Now::Waiting);
        sn.active = true;
        assert_eq!(now(&cfg, &sn), Now::Playing);
        (sn.big_picture, sn.game) = (None, Some("Portal 2".into()));
        assert_eq!(now(&cfg, &sn), Now::GameOnly);
    }

    #[test]
    fn choosing_the_tv_brings_its_sound() {
        let mut a = App::new();
        a.snap.screens = vec![screen("MON"), screen("Smart TV")];
        a.snap.outputs = vec!["JBL".into(), "Smart TV (AMD)".into()];
        choose_tv(&mut a, "Smart TV");
        assert_eq!((a.cfg.tv.as_str(), a.cfg.tv_audio.as_str()), ("Smart TV", "Smart TV (AMD)"));
        a.cfg.tv_audio = "Soundbar".into();
        choose_tv(&mut a, "Smart TV");
        assert_eq!(a.cfg.tv_audio, "Soundbar");
    }

    #[test]
    fn the_sound_cable_follows_the_real_output_while_playing() {
        let cfg = Config { sound: Sound::Headset, tv_audio: "TV".into(), headset_audio: "JBL".into(), ..Default::default() };
        let mut sn = Snapshot { output: Some("TV".into()), ..Default::default() };
        assert_eq!(sound_at(&cfg, &sn), Some(Sound::Headset));
        sn.active = true;
        assert_eq!(sound_at(&cfg, &sn), Some(Sound::Tv));
        sn.output = Some("Something else".into());
        assert_eq!(sound_at(&cfg, &sn), None);
    }
}
