//! The screen for your games: each one can open with its own picture, sound and companion. It reads
//! as a sentence whose underlined words can be changed, as on the first screen.
use crate::config::{GameSetup, Mode, Sound};
use crate::engine::{Cmd, short};
use crate::i18n::{self, t, tf};
use crate::room::{Underline, word};
use crate::theme::*;
use crate::ui::{App, setting, toggle};
use crate::{games, shortcuts};
use rune::{Color, El, Image, ImageCache, ScrollSpec, SurfaceFit, TextEdit, TextStyle, col, el, row, text};
use rune_kit::{Button, ButtonVariant, ControlSize, Kit, MenuItem, TextInput};
use std::collections::HashMap;

#[derive(Default)]
pub struct Page {
    pub open: bool,
    /// The game on the right: Steam's number for it.
    chosen: Option<u32>,
    /// The program that opens with it is being chosen.
    picking: bool,
    programs: Option<Vec<(String, String)>>,
    search: TextEdit,
    /// Steam's own pictures of the games. Kept only while this is open.
    covers: HashMap<u32, Image>,
    pub cache: Option<ImageCache>,
}

/// How tall a cover is in the list.
const COVER: f32 = 44.0;
/// Enough to scan; typing finds the rest.
const SHOWN: usize = 40;

pub fn show(a: &mut App) {
    a.games.open = true;
    a.games.chosen = None;
    a.tell(Cmd::Games);
    let Some(later) = a.later.clone() else { return };
    let apps: Vec<u32> = a.snap.games.iter().map(|g| g.0).collect();
    std::thread::spawn(move || {
        for app in apps {
            let Some(bytes) = games::cover(app) else { continue };
            later(Box::new(move |a| {
                if let (true, Some(c)) = (a.games.open, &a.games.cache) {
                    let image = c.load_scaled(bytes, COVER, 2.0);
                    a.games.covers.insert(app, image);
                }
            }));
        }
    });
}

fn close(a: &mut App) {
    a.games.open = false;
    a.games.picking = false;
    a.games.covers.clear();
}

/// Changes one game's setup, making it first when it has none. One that asks for nothing is not kept.
fn change(a: &mut App, app: u32, f: impl FnOnce(&mut GameSetup)) {
    let name = a.snap.games.iter().find(|g| g.0 == app).map(|g| g.1.clone()).unwrap_or_default();
    let brings = a.cfg.sofa.bring_games;
    a.change(|c| {
        let mut g = c.game(app).cloned().unwrap_or_else(|| GameSetup { bring: brings, ..GameSetup::new(app, &name) });
        f(&mut g);
        c.games.retain(|x| x.app != app);
        if g != (GameSetup { bring: brings, name: g.name.clone(), ..GameSetup::new(app, "") }) {
            c.games.push(g);
        }
    });
}

/// "120 Hz, HDR, headset".
fn summary(g: Option<&GameSetup>) -> String {
    let Some(g) = g else { return t("As usual").into() };
    let mut all = Vec::new();
    if let Some(m) = g.picture {
        all.push(format!("{}p, {} Hz", m.h, m.hz));
    }
    match g.hdr {
        Some(true) => all.push("HDR".into()),
        Some(false) => all.push(t("HDR off").into()),
        None => {}
    }
    match g.sound {
        Sound::Tv => all.push(t("TV sound").into()),
        Sound::Headset => all.push(t("headset").into()),
        Sound::Leave => {}
    }
    if let Some((name, _)) = &g.also {
        all.push(name.clone());
    }
    if all.is_empty() {
        return if g.bring { t("Brought to the TV") } else { t("Stays where it opens") }.into();
    }
    let mut s = all.join(", ");
    if let Some(c) = s.chars().next() {
        s = c.to_uppercase().collect::<String>() + &s[c.len_utf8()..];
    }
    s
}

/// The installed games, and the ones with a setup that are not installed now.
fn all(s: &App) -> Vec<(u32, String)> {
    let mut all = s.snap.games.clone();
    for g in &s.cfg.games {
        if !all.iter().any(|a| a.0 == g.app) {
            all.push((g.app, g.name.clone()));
        }
    }
    all
}

pub fn view(s: &App, k: &Kit, layer: &mut Vec<El>) -> El {
    let all = all(s);
    let head = row()
        .w_full()
        .gap(24.0)
        .center_y()
        .child(
            col()
                .w(0.0)
                .grow(1.0)
                .gap(4.0)
                .child(text(t("Games")).font(headline()).color(*INK))
                .child(text(t("Each one can have its own picture, sound and companion. The rest open as usual.")).w_full().wrap().font(body()).color(*INK_2)),
        )
        .child(Button::new(t("Back")).variant(ButtonVariant::Contrast).control_size(ControlSize::Large).on_press(close).build(k).key("games-back"));
    let page = col().key("games").w_full().h_full().pt(12.0).gap(24.0).child(head);
    let Some((app, name)) = all.iter().find(|g| Some(g.0) == s.games.chosen).or(all.first()).cloned() else {
        return page.child(text(t("No Steam game was found on this PC. Install one, and it shows here.")).w_full().wrap().font(body()).color(*INK_2));
    };
    let mut list = col().w_full().gap(4.0).pb(24.0);
    for (id, name) in &all {
        list = list.child(entry(s, *id, name, *id == app));
    }
    let list = col().key("games-list").w(268.0).h_full().scroll(ScrollSpec::default()).clip_fade(0.0, 0.0, 0.0, 24.0).child(list);
    let right = if s.games.picking { picker(s, k, app, &name) } else { sentence(s, k, app, &name, layer) };
    page.child(row().w_full().h(0.0).grow(1.0).gap(32.0).child(list).child(col().w(0.0).grow(1.0).h_full().child(right)))
}

fn entry(s: &App, app: u32, name: &str, on: bool) -> El {
    let note = summary(s.cfg.game(app));
    let mut picture = el().w(34.0).h(COVER).radius(3.0).fill(tint(app));
    if let Some(i) = s.games.covers.get(&app).filter(|i| i.size().is_some()) {
        picture = picture.pixels_fit(i.pixels(), SurfaceFit::Fill);
    }
    let e = row()
        .key(format!("game-{app}"))
        .role("button")
        .label(format!("{name}. {note}"))
        .focusable(true)
        .hit()
        .w_full()
        .min_h(64.0)
        .px(12.0)
        .gap(14.0)
        .radius(8.0)
        .center_y()
        .on_press(move |a: &mut App| {
            a.games.chosen = Some(app);
            a.games.picking = false;
            a.open_menu = None;
        })
        .child(picture)
        .child(
            col()
                .w(0.0)
                .grow(1.0)
                .child(text(name.to_string()).w_full().font(label()).color(*INK).max_lines(1))
                .child(text(note).w_full().font(small()).color(*INK_3).max_lines(1)),
        );
    if on { e.fill(*PANEL) } else { e.hover(INK.alpha(0.05)) }
}

/// Until Steam has a picture of the game, a colour of its own.
fn tint(app: u32) -> Color {
    [0x3f7f84, 0xd98a62, 0x5a7d4f, 0x3d3f78, 0xb5543f, 0x7a5a86].map(rgb)[((app ^ app >> 5 ^ app >> 9) % 6) as usize]
}

fn panel() -> El {
    col().w_full().max_h(476.0).h_full().px(32.0).py(28.0).radius(16.0).fill(*PANEL).border(1.0, line())
}

/// A translated sentence being laid out word by word, so a line can break between any two.
#[derive(Default)]
struct Flow {
    /// What stays together, and whether a space follows it.
    groups: Vec<(Vec<El>, bool)>,
    space: bool,
    /// The last piece was Chinese or Japanese, after which a line may break without a space.
    open: bool,
}

impl Flow {
    fn push(&mut self, e: El, cjk: bool, closing: bool) {
        if self.space
            && let Some(last) = self.groups.last_mut()
        {
            last.1 = true;
        }
        if self.groups.is_empty() || self.space || ((cjk || self.open) && !closing) {
            self.groups.push((Vec::new(), false));
        }
        if let Some(last) = self.groups.last_mut() {
            last.0.push(e);
        }
        (self.space, self.open) = (false, cjk);
    }

    fn word(&mut self, w: &str, weight: f32, cjk: bool) {
        if !w.is_empty() {
            let closing = w.starts_with(['.', ',', ';', ':', '!', '?', ')', '\u{3001}', '\u{3002}', '\u{ff0c}', '\u{ff0e}', '\u{ff01}', '\u{ff1f}', '\u{ff1a}', '\u{ff1b}', '\u{ff09}', '\u{300d}']);
            self.push(text(w.to_string()).font(TextStyle::new(19.0, weight).lh(30.0)).color(*INK), cjk, closing);
        }
    }

    fn words(&mut self, words: &str, weight: f32) {
        let mut w = String::new();
        for c in words.chars() {
            let cjk = matches!(c, '\u{3000}'..='\u{30ff}' | '\u{3400}'..='\u{9fff}' | '\u{ff00}'..='\u{ffef}');
            if !c.is_whitespace() && !cjk {
                w.push(c);
                continue;
            }
            self.word(&w, weight, false);
            w.clear();
            if cjk {
                self.word(c.encode_utf8(&mut [0; 4]), weight, true);
            } else {
                self.space = true;
            }
        }
        self.word(&w, weight, false);
    }

    /// A whole sentence, with what `slot` puts in place of each `{name}` in it.
    fn say(&mut self, mut sentence: &str, mut slot: impl FnMut(&mut Self, &str)) {
        while let Some((before, rest)) = sentence.split_once('{') {
            self.words(before, 400.0);
            let Some((name, after)) = rest.split_once('}') else { break };
            slot(self, name);
            sentence = after;
        }
        self.words(sentence, 400.0);
    }

    fn build(self) -> El {
        // Chinese and Japanese have no spaces between their characters.
        let tight = matches!(i18n::code(), "ja" | "zh-CN");
        let mut line = row().w_full().flex_wrap().gap(if tight { 0.0 } else { 5.0 }).items_start();
        for (mut group, space) in self.groups {
            let e = if group.len() == 1 { group.remove(0) } else { group.into_iter().fold(row().items_start(), |r, e| r.child(e)) };
            line = line.child(if tight && space { e.pr(5.0) } else { e });
        }
        line
    }
}

fn sentence(s: &App, k: &Kit, app: u32, name: &str, layer: &mut Vec<El>) -> El {
    let set = s.cfg.game(app);
    let mut picture = Some(picture_word(s, k, app, set, layer));
    let mut hdr = (s.snap.tv_hdr || set.is_some_and(|g| g.hdr.is_some())).then(|| hdr_word(s, k, app, set, layer));
    let leave = set.is_none_or(|g| g.sound == Sound::Leave);
    let whole = match (hdr.is_some(), leave) {
        (false, true) => t("When {game} opens, the picture is {picture} and the sound {sound}."),
        (false, false) => t("When {game} opens, the picture is {picture} and the sound goes to {sound}."),
        (true, true) => t("When {game} opens, the picture is {picture} with {hdr} and the sound {sound}."),
        (true, false) => t("When {game} opens, the picture is {picture} with {hdr} and the sound goes to {sound}."),
    };
    let mut sound = Some(sound_word(s, k, app, set, layer));
    let mut also = Some(also_word(s, k, app, set, layer));
    let mut line = Flow::default();
    for (i, sentence) in [whole, t("With it, {also}.")].into_iter().enumerate() {
        if i > 0 && !matches!(i18n::code(), "ja" | "zh-CN") {
            line.space = true;
        }
        line.say(sentence, |line, slot| {
            let word = match slot {
                "game" => return line.words(name, 600.0),
                "picture" => picture.take(),
                "hdr" => hdr.take(),
                "sound" => sound.take(),
                "also" => also.take(),
                _ => None,
            };
            if let Some(word) = word {
                line.push(word, false, false);
            }
        });
    }
    let line = line.build();
    let bring = set.map_or(s.cfg.sofa.bring_games, |g| g.bring);
    let bring = setting(
        t("Bring it to the TV"),
        t("If it opens on another screen, or behind Big Picture."),
        toggle(bring, t("Bring it to the TV"), move |a| {
            let now = a.cfg.game(app).map_or(a.cfg.sofa.bring_games, |g| g.bring);
            change(a, app, |g| g.bring = !now);
        }),
    );
    let mut foot = row().w_full().min_h(48.0).gap(20.0).center_y().child(
        text(if s.cfg.watch { t("Works while Big Picture is on the TV. When the game closes, the picture and the sound go back.") } else { t("Works after you move Big Picture to the TV. When the game closes, the picture and the sound go back.") })
            .w(0.0)
            .grow(1.0)
            .wrap()
            .font(small())
            .color(*INK_2),
    );
    if set.is_some() {
        foot = foot.child(
            Button::new(t("Open as usual"))
                .variant(ButtonVariant::Outline)
                .control_size(ControlSize::Large)
                .on_press(move |a: &mut App| a.change(|c| c.games.retain(|g| g.app != app)))
                .build(k)
                .key("game-usual"),
        );
    }
    panel()
        .key("game")
        .justify_between()
        .child(line.key("game-sentence"))
        .child(col().w_full().gap(10.0).child(bring).child(el().w_full().h(1.0).fill(crate::theme::line())).child(foot))
}

fn picture_word(s: &App, k: &Kit, app: u32, set: Option<&GameSetup>, layer: &mut Vec<El>) -> El {
    let now = set.and_then(|g| g.picture);
    let value = now.map_or(t("as usual").to_string(), |m| m.to_string());
    let mut m = word(s, *INK, Underline::Large, "game-picture", t("Picture"), &value, *PICTURE)
        .item(item(t("As usual"), now.is_none(), move |a| change(a, app, |g| g.picture = None)));
    let mut modes = s.snap.tv_modes.clone();
    // Chosen on another TV, or while this one is off.
    if let Some(n) = now
        && !modes.contains(&n)
    {
        modes.insert(0, n);
    }
    for mode in modes {
        m = m.item(item(&mode.to_string(), now == Some(mode), move |a| set_picture(a, app, mode)));
    }
    if s.snap.tv_modes.is_empty() {
        m = m.group_label(t("Turn on the TV to see what it can show"));
    }
    m.build(k, layer)
}

fn set_picture(a: &mut App, app: u32, mode: Mode) {
    change(a, app, |g| g.picture = Some(mode));
}

fn hdr_word(s: &App, k: &Kit, app: u32, set: Option<&GameSetup>, layer: &mut Vec<El>) -> El {
    let now = set.and_then(|g| g.hdr);
    let all = [(t("HDR as usual"), None), (t("HDR on"), Some(true)), (t("HDR off"), Some(false))];
    let value = all.iter().find(|a| a.1 == now).map_or("", |a| a.0);
    let mut m = word(s, *INK, Underline::Large, "game-hdr", "HDR", value, *PICTURE);
    for (name, to) in all {
        m = m.item(item(name, now == to, move |a| change(a, app, |g| g.hdr = to)));
    }
    m.build(k, layer)
}

fn sound_word(s: &App, k: &Kit, app: u32, set: Option<&GameSetup>, layer: &mut Vec<El>) -> El {
    let now = set.map_or(Sound::Leave, |g| g.sound);
    let name = |o: &str, other: &str| if o.is_empty() { other.to_string() } else { short(o).to_string() };
    let all = [
        (Sound::Leave, t("stays where it is").to_string()),
        (Sound::Tv, name(&s.cfg.tv_audio, t("the TV"))),
        (Sound::Headset, name(&s.cfg.headset_audio, t("the headset"))),
    ];
    let value = all.iter().find(|a| a.0 == now).map_or(String::new(), |a| a.1.clone());
    let mut m = word(s, *INK, Underline::Large, "game-sound", t("Sound"), &value, *SOUND);
    for (to, name) in all {
        let name = if to == Sound::Leave { t("Stays where it is").to_string() } else { name };
        m = m.item(item(&name, now == to, move |a| change(a, app, |g| g.sound = to)));
    }
    m.build(k, layer)
}

fn also_word(s: &App, k: &Kit, app: u32, set: Option<&GameSetup>, layer: &mut Vec<El>) -> El {
    let now = set.and_then(|g| g.also.as_ref());
    let value = now.map_or(t("nothing else opens").to_string(), |(name, _)| tf("{name} opens", &[("name", name)]));
    word(s, *INK, Underline::Large, "game-also", t("What opens with it"), &value, *INK)
        .item(item(t("Nothing else opens"), now.is_none(), move |a| change(a, app, |g| g.also = None)))
        .item(item(t("Choose a program"), false, pick))
        .build(k, layer)
}

fn item(name: &str, on: bool, f: impl Fn(&mut App) + 'static) -> MenuItem {
    MenuItem::new(name.to_string()).key(name.to_string()).checked(on).on_select(move |a: &mut App| {
        a.open_menu = None;
        f(a);
    })
}

fn pick(a: &mut App) {
    a.games.picking = true;
    a.games.search = TextEdit::default();
    if let Some(later) = a.later.clone() {
        std::thread::spawn(move || {
            let all = shortcuts::programs();
            later(Box::new(move |a| a.games.programs = Some(all)));
        });
    }
}

/// The programs in the Start menu, to choose the one that opens with the game.
fn picker(s: &App, k: &Kit, app: u32, name: &str) -> El {
    let search = TextInput::new(&s.games.search)
        .placeholder(t("Search your programs"))
        .label(t("Search your programs"))
        .large()
        .height(40.0)
        .text_style(body())
        .width(None)
        .on_edit(|a: &mut App| &mut a.games.search)
        .build(k)
        .key("companion-search");
    let find = s.games.search.text.trim().to_lowercase();
    let mut rows = col().w_full();
    match &s.games.programs {
        None => rows = rows.child(text(t("Reading your programs")).font(body()).color(*INK_3)),
        Some(all) => {
            let found: Vec<_> = all.iter().filter(|(n, _)| n.to_lowercase().contains(&find)).collect();
            if found.is_empty() {
                rows = rows.child(text(t("No program has that name.")).w_full().wrap().font(body()).color(*INK_2));
            }
            let more = found.len().saturating_sub(SHOWN);
            for (i, (program, open)) in found.into_iter().take(SHOWN).cloned().enumerate() {
                let title = program.clone();
                rows = rows.child(
                    row()
                        .key(format!("companion-{i}-{program}"))
                        .role("button")
                        .label(program.clone())
                        .focusable(true)
                        .hit()
                        .w_full()
                        .min_h(40.0)
                        .px(12.0)
                        .radius(8.0)
                        .center_y()
                        .hover(INK.alpha(0.06))
                        .on_press(move |a: &mut App| {
                            a.games.picking = false;
                            change(a, app, |g| g.also = Some((program.clone(), open.clone())));
                        })
                        .child(text(title).w_full().font(label()).color(*INK).max_lines(1)),
                );
            }
            if more > 0 {
                rows = rows.child(text(tf("{count} more. Type part of the name to find them.", &[("count", &more.to_string())])).font(small()).color(*INK_3));
            }
        }
    }
    let cancel = Button::new(t("Cancel")).variant(ButtonVariant::Outline).control_size(ControlSize::Large).on_press(|a: &mut App| a.games.picking = false).build(k).key("companion-cancel");
    panel()
        .key("companion")
        .gap(14.0)
        .child(row().w_full().gap(16.0).center_y().child(text(tf("What opens with {name}?", &[("name", name)])).w(0.0).grow(1.0).font(group_name()).color(*INK).max_lines(1)).child(cancel))
        .child(search)
        .child(col().key("companion-list").w_full().h(0.0).grow(1.0).scroll(ScrollSpec::default()).child(rows))
}

// ---------- Example states, for snapshots ----------

pub fn example(a: &mut App) {
    a.games.open = true;
    a.snap.games = [(620, "Starfall Harbor"), (730, "Paper Rally"), (740, "Moss & Iron"), (750, "Night Courier"), (760, "Tiny Orchard"), (770, "A Very Long Name for a Game About Lighthouses"), (780, "Another One")]
        .map(|g| (g.0, g.1.to_string()))
        .to_vec();
    let m = |w, h, hz| Mode { w, h, hz };
    a.snap.tv_modes = vec![m(2560, 1440, 120), m(2560, 1440, 60), m(1920, 1080, 120), m(1920, 1080, 60)];
    a.snap.tv_hdr = true;
    a.cfg.games = vec![
        GameSetup { picture: Some(m(2560, 1440, 120)), hdr: Some(true), sound: Sound::Headset, ..GameSetup::new(620, "Starfall Harbor") },
        GameSetup { picture: Some(m(1920, 1080, 120)), sound: Sound::Tv, ..GameSetup::new(730, "Paper Rally") },
        GameSetup { hdr: Some(true), also: Some(("Discord".into(), "x".into())), ..GameSetup::new(750, "Night Courier") },
    ];
}

pub fn example_usual(a: &mut App) {
    example(a);
    a.games.chosen = Some(770);
}

pub fn example_picking(a: &mut App) {
    example(a);
    a.games.picking = true;
    a.games.programs = Some(["Brave", "Calculator", "Discord", "Notepad", "Spotify"].map(|n| (n.to_string(), String::new())).to_vec());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_game_that_asks_for_nothing_is_not_kept() {
        let mut a = App::new();
        a.snap.games = vec![(620, "Portal 2".into())];
        change(&mut a, 620, |g| g.hdr = Some(true));
        assert_eq!(a.cfg.game(620).map(|g| (g.name.as_str(), g.hdr, g.bring)), Some(("Portal 2", Some(true), true)));
        change(&mut a, 620, |g| g.hdr = None);
        assert!(a.cfg.games.is_empty());
        change(&mut a, 620, |g| g.bring = false);
        assert_eq!(summary(a.cfg.game(620)), "Stays where it opens");
    }

    #[test]
    fn the_list_says_what_each_game_has() {
        let mut g = GameSetup::new(1, "x");
        g.sound = Sound::Headset;
        assert_eq!(summary(Some(&g)), "Headset");
        g.picture = Some(Mode { w: 2560, h: 1440, hz: 120 });
        g.hdr = Some(true);
        assert_eq!(summary(Some(&g)), "1440p, 120 Hz, HDR, headset");
        assert_eq!(summary(None), "As usual");
    }
}
