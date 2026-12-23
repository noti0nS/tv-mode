//! Settings and the saved "before" state, kept as JSON beside the program.
use crate::i18n::tf;
use crate::shortcuts::Shortcut;
use serde::{Deserialize, Deserializer, Serialize, de::DeserializeOwned};
use serde_json::Value;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::path::PathBuf;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Sound {
    Tv,
    #[default]
    Headset,
    Leave,
}

/// The colours of the window.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Theme {
    /// As Windows is set.
    #[default]
    System,
    Light,
    Dark,
}

impl Theme {
    pub const ALL: [Theme; 3] = [Theme::System, Theme::Light, Theme::Dark];
}

/// What ends a session, with Xbox + B.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Ending {
    /// Shows the choices on the TV.
    #[default]
    Ask,
    Desk,
    Sleep,
    /// Xbox + B does nothing.
    Off,
}

impl Ending {
    /// In the order the settings show them.
    pub const ALL: [Ending; 4] = [Ending::Ask, Ending::Desk, Ending::Sleep, Ending::Off];
}

/// What Bigger Picture does by itself while you are away from the desk.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Sofa {
    /// Holding the Xbox button opens Big Picture.
    pub hold_start: bool,
    /// A TV that is off is waited for.
    pub wait_tv: bool,
    /// Something calm is shown while the screens change.
    pub cover: bool,
    /// A game that opens on another screen, or behind Big Picture, is brought to the TV.
    pub bring_games: bool,
    /// A TV that went away and came back gets everything again.
    pub come_back: bool,
    pub follow_headset: bool,
    pub battery: bool,
    /// What went wrong is said on the TV too.
    pub say_problems: bool,
    pub ending: Ending,
}

impl Default for Sofa {
    fn default() -> Self {
        Self {
            hold_start: true,
            wait_tv: true,
            cover: true,
            bring_games: true,
            come_back: true,
            follow_headset: true,
            battery: true,
            say_problems: true,
            ending: Ending::Ask,
        }
    }
}

/// A picture size, and how many times a second it changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Mode {
    pub w: u32,
    pub h: u32,
    pub hz: u32,
}

impl std::fmt::Display for Mode {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        let (w, h, hz) = (self.w.to_string(), self.h.to_string(), self.hz.to_string());
        f.write_str(&tf("{w} × {h} at {hz} Hz", &[("w", &w), ("h", &h), ("hz", &hz)]))
    }
}

/// How one game opens on the TV. What is None or `Leave` stays as usual.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct GameSetup {
    /// Steam's number for the game.
    pub app: u32,
    pub name: String,
    #[serde(default)]
    pub picture: Option<Mode>,
    #[serde(default)]
    pub hdr: Option<bool>,
    #[serde(default = "leave")]
    pub sound: Sound,
    /// A program that opens with it: its name, and what to open.
    #[serde(default)]
    pub also: Option<(String, String)>,
    #[serde(default = "yes")]
    pub bring: bool,
}

fn leave() -> Sound {
    Sound::Leave
}

fn yes() -> bool {
    true
}

impl GameSetup {
    pub fn new(app: u32, name: &str) -> Self {
        Self { app, name: name.into(), picture: None, hdr: None, sound: Sound::Leave, also: None, bring: true }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    /// Act when Big Picture opens.
    pub watch: bool,
    /// Put screens and sound back when it closes.
    pub restore: bool,
    /// The main screen and the sound output it leaves you with. Empty: as they were before.
    pub after_main: String,
    pub after_sound: String,
    pub make_main: bool,
    pub sound: Sound,
    /// Monitor model code, such as `XXX8000`.
    pub tv: String,
    pub tv_audio: String,
    pub headset_audio: String,
    #[serde(deserialize_with = "readable")]
    pub shortcuts: Vec<Shortcut>,
    pub keyboard: KeyboardLook,
    /// Install a newer release by itself, while Big Picture is closed.
    pub auto_update: bool,
    pub theme: Theme,
    /// A code from `i18n::LANGUAGES`, such as `pt-BR`. Empty or `System`: as Windows is set.
    pub language: String,
    pub sofa: Sofa,
    #[serde(deserialize_with = "readable")]
    pub games: Vec<GameSetup>,
}

impl Config {
    pub fn game(&self, app: u32) -> Option<&GameSetup> {
        self.games.iter().find(|g| g.app == app)
    }
}

/// Where the controller keyboard sits, how big it is and how much shows through it.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct KeyboardLook {
    /// Percent: 100 hides what is behind it.
    pub opacity: u8,
    /// Times its normal size, which follows the height of the screen.
    pub size: f32,
    /// Its middle, as a share of the screen's width and height. None: low and centred.
    pub place: Option<(f32, f32)>,
}

impl KeyboardLook {
    pub const OPACITY: std::ops::RangeInclusive<u8> = 50..=100;
    pub const SIZE: std::ops::RangeInclusive<f32> = 0.6..=1.6;

    /// Values from a hand-edited file, brought into range.
    pub fn sane(self) -> Self {
        let place = self.place.filter(|p| p.0.is_finite() && p.1.is_finite()).map(|p| (p.0.clamp(0.0, 1.0), p.1.clamp(0.0, 1.0)));
        let size = if self.size.is_finite() { self.size.clamp(*Self::SIZE.start(), *Self::SIZE.end()) } else { 1.0 };
        Self { opacity: self.opacity.clamp(*Self::OPACITY.start(), *Self::OPACITY.end()), size, place }
    }
}

impl Default for KeyboardLook {
    /// Enough of what is behind shows to keep your place, and the keys stay easy to read.
    fn default() -> Self {
        Self { opacity: 80, size: 1.0, place: None }
    }
}

/// Leaves out an entry that cannot be read, so it does not cost the others.
fn readable<'de, D: Deserializer<'de>, T: DeserializeOwned>(d: D) -> Result<Vec<T>, D::Error> {
    let all = Vec::<serde_json::Value>::deserialize(d)?;
    Ok(all.into_iter().filter_map(|v| serde_json::from_value(v).ok()).collect())
}

impl Default for Config {
    fn default() -> Self {
        Self {
            watch: true,
            restore: true,
            after_main: String::new(),
            after_sound: String::new(),
            make_main: true,
            sound: Sound::Headset,
            tv: String::new(),
            tv_audio: String::new(),
            headset_audio: String::new(),
            shortcuts: Vec::new(),
            keyboard: KeyboardLook::default(),
            auto_update: true,
            theme: Theme::System,
            language: String::new(),
            sofa: Sofa::default(),
            games: Vec::new(),
        }
    }
}

/// What to go back to.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Before {
    pub audio: Option<String>,
    pub screens: Vec<(String, i32, i32)>,
    /// The TV was connected but unused, and was turned on in Windows. `screens` leaves it out.
    pub extended: bool,
    /// How things were before the game that is running changed them.
    pub game: Option<BeforeGame>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BeforeGame {
    pub picture: Option<Mode>,
    pub hdr: Option<bool>,
    pub audio: Option<String>,
    /// The output the game was given. Another one was chosen since, by a person: that one stays.
    pub given: Option<String>,
}

fn file(name: &str) -> PathBuf {
    let exe = std::env::current_exe().unwrap_or_default();
    exe.parent().map(PathBuf::from).unwrap_or_default().join(name)
}

pub const SETTINGS: &str = "settings.json";
pub const BEFORE: &str = "before.json";
/// Screen positions still to put back, once a TV that was off is on again.
pub const LATER: &str = "later.json";

fn read<T: DeserializeOwned>(name: &str) -> Option<T> {
    let bytes = std::fs::read(file(name)).ok()?;
    // Windows PowerShell and Notepad may put a byte order mark first, which JSON does not allow.
    serde_json::from_slice(bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&bytes)).ok()
}

pub fn load<T: DeserializeOwned>(name: &str) -> Option<T> {
    read(name)
}

/// The settings file was there and could not be read.
pub static UNREADABLE: AtomicBool = AtomicBool::new(false);

/// The settings. None when there is no file yet. One that cannot be read at all is kept beside the
/// new one, so nothing typed into it is lost.
pub fn settings() -> Option<Config> {
    if let Some(v) = read(SETTINGS) {
        return Some(sorted_out(v));
    }
    let bad = file(SETTINGS);
    if bad.exists() {
        let _ = std::fs::rename(&bad, file("settings.unreadable.json"));
        UNREADABLE.store(true, SeqCst);
    }
    None
}

/// Takes each setting on its own: one that cannot be read keeps its usual value, and costs no other.
fn sorted_out(v: Value) -> Config {
    fn put(all: &mut Value, at: &mut Vec<String>, v: Value) {
        let fits = |all: &Value| Config::deserialize(all).is_ok();
        let slot = at.iter().fold(&mut *all, |o, k| &mut o[k.as_str()]);
        let old = std::mem::replace(slot, v.clone());
        if fits(all) {
            return;
        }
        *at.iter().fold(&mut *all, |o, k| &mut o[k.as_str()]) = old;
        // A group with one bad setting in it.
        if let Value::Object(parts) = v {
            for (k, v) in parts {
                at.push(k);
                put(all, at, v);
                at.pop();
            }
        }
    }
    let mut all = serde_json::to_value(Config::default()).unwrap_or_default();
    if let Value::Object(parts) = v {
        for (k, v) in parts {
            put(&mut all, &mut vec![k], v);
        }
    }
    Config::deserialize(&all).unwrap_or_default()
}

/// Written whole beside the old one and then swapped in, so a power cut leaves one or the other.
pub fn save<T: Serialize>(name: &str, value: &T) -> Result<(), String> {
    let json = serde_json::to_vec_pretty(value).map_err(|e| e.to_string())?;
    let new = file(&format!("{name}.new"));
    std::fs::write(&new, json).and_then(|_| std::fs::rename(&new, file(name))).map_err(|e| tf("Could not save {name}: {error}", &[("name", name), ("error", &e.to_string())]))
}

pub fn remove(name: &str) {
    let _ = std::fs::remove_file(file(name));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shortcuts::{Action, Button, Task};

    #[test]
    fn shortcuts_are_kept_and_a_bad_one_is_left_out() {
        let old: Config = serde_json::from_str(r#"{"tv":"X"}"#).unwrap();
        assert!(old.shortcuts.is_empty());
        let mixed = r#"{"tv":"X","shortcuts":[{"button":"Nope","name":"a","action":{"Open":"b"}},{"button":"Up","name":"Lock","action":{"Do":"Lock"}}]}"#;
        let c: Config = serde_json::from_str(mixed).unwrap();
        assert_eq!(c.shortcuts, [Shortcut { button: Button::Up, name: "Lock".into(), action: Action::Do(Task::Lock) }]);
        assert_eq!(serde_json::from_str::<Config>(&serde_json::to_string(&c).unwrap()).unwrap(), c);
    }

    #[test]
    fn the_theme_follows_windows_unless_chosen() {
        let theme = |json: &str| sorted_out(serde_json::from_str(json).unwrap()).theme;
        assert_eq!(theme(r#"{"tv":"X"}"#), Theme::System);
        assert_eq!(theme(r#"{"theme":"Dark"}"#), Theme::Dark);
        assert_eq!(theme(r#"{"theme":"Pink"}"#), Theme::System);
    }

    #[test]
    fn one_bad_setting_does_not_cost_the_others() {
        let c = sorted_out(serde_json::from_str(
            r#"{"tv":"X","sound":"Loud","watch":"maybe","keyboard":{"opacity":999,"size":1.2},"sofa":{"cover":false,"panel":false,"ending":"Party"},"new_one":1,
            "games":[{"app":620,"name":"Portal 2","picture":{"w":1920,"h":1080,"hz":120}},{"app":"x"}],
            "shortcuts":[{"button":"Up","name":"Lock","action":{"Do":"Lock"}}]}"#).unwrap());
        assert_eq!((c.tv.as_str(), c.sound, c.watch), ("X", Sound::Headset, true));
        assert_eq!((c.keyboard.opacity, c.keyboard.size), (80, 1.2));
        assert_eq!((c.sofa.cover, c.sofa.ending, c.sofa.wait_tv), (false, Ending::Ask, true));
        assert_eq!((c.games.len(), c.shortcuts.len()), (1, 1));
        assert_eq!((c.games[0].sound, c.games[0].bring), (Sound::Leave, true));
        assert_eq!(sorted_out(serde_json::to_value(&c).unwrap()), c);
        assert_eq!(sorted_out(Value::Null), Config::default());
    }

    #[test]
    fn a_session_from_an_older_version_can_still_be_put_back() {
        let b: Before = serde_json::from_str(r#"{"audio":"id","screens":[["MON",0,0]]}"#).unwrap();
        assert_eq!((b.screens.len(), b.extended, b.game), (1, false, None));
    }

    #[test]
    fn the_keyboard_look_is_kept_in_range() {
        let old: Config = serde_json::from_str(r#"{"tv":"X"}"#).unwrap();
        assert_eq!(old.keyboard, KeyboardLook::default());
        let wild = KeyboardLook { opacity: 5, size: 9.0, place: Some((2.0, f32::NAN)) }.sane();
        assert_eq!((wild.opacity, wild.size, wild.place), (50, 1.6, None));
        let fine = KeyboardLook { opacity: 90, size: 1.2, place: Some((0.5, 0.2)) };
        assert_eq!(fine.sane(), fine);
    }
}
