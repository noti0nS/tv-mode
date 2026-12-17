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
}

/// Leaves out a shortcut that cannot be read, so it does not cost the other settings.
fn readable<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<Shortcut>, D::Error> {
    let all = Vec::<serde_json::Value>::deserialize(d)?;
    Ok(all.into_iter().filter_map(|v| serde_json::from_value(v).ok()).collect())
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
}
