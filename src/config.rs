//! Settings and the saved "before" state, kept as JSON beside the program.
use crate::shortcuts::Shortcut;
use serde::{Deserialize, Deserializer, Serialize, de::DeserializeOwned};
use std::path::PathBuf;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Sound {
    Tv,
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

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    /// Act when Big Picture opens.
    pub watch: bool,
    /// Put screens and sound back when it closes.
    pub restore: bool,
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
    #[serde(deserialize_with = "or_default")]
    pub theme: Theme,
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

/// Leaves out a shortcut that cannot be read, so it does not cost the other settings.
fn readable<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<Shortcut>, D::Error> {
    let all = Vec::<serde_json::Value>::deserialize(d)?;
    Ok(all.into_iter().filter_map(|v| serde_json::from_value(v).ok()).collect())
}

/// A value that cannot be read does not cost the other settings.
fn or_default<'de, D: Deserializer<'de>, T: DeserializeOwned + Default>(d: D) -> Result<T, D::Error> {
    Ok(serde_json::from_value(serde_json::Value::deserialize(d)?).unwrap_or_default())
}

impl Default for Config {
    fn default() -> Self {
        Self {
            watch: true,
            restore: true,
            make_main: true,
            sound: Sound::Headset,
            tv: String::new(),
            tv_audio: String::new(),
            headset_audio: String::new(),
            shortcuts: Vec::new(),
            keyboard: KeyboardLook::default(),
            auto_update: true,
            theme: Theme::System,
        }
    }
}

/// What to go back to.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Before {
    pub audio: Option<String>,
    pub screens: Vec<(String, i32, i32)>,
}

fn file(name: &str) -> PathBuf {
    let exe = std::env::current_exe().unwrap_or_default();
    exe.parent().map(PathBuf::from).unwrap_or_default().join(name)
}

pub const SETTINGS: &str = "settings.json";
pub const BEFORE: &str = "before.json";

pub fn load<T: DeserializeOwned>(name: &str) -> Option<T> {
    let bytes = std::fs::read(file(name)).ok()?;
    // Windows PowerShell and Notepad may put a byte order mark first, which JSON does not allow.
    serde_json::from_slice(bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&bytes)).ok()
}

pub fn save<T: Serialize>(name: &str, value: &T) -> Result<(), String> {
    let json = serde_json::to_vec_pretty(value).map_err(|e| e.to_string())?;
    std::fs::write(file(name), json).map_err(|e| format!("Could not save {name}: {e}"))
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
        let theme = |json: &str| serde_json::from_str::<Config>(json).unwrap().theme;
        assert_eq!(theme(r#"{"tv":"X"}"#), Theme::System);
        assert_eq!(theme(r#"{"theme":"Dark"}"#), Theme::Dark);
        assert_eq!(theme(r#"{"theme":"Pink"}"#), Theme::System);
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
