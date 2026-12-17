//! Settings and the saved "before" state, kept as JSON beside the program.
use serde::{Deserialize, Serialize, de::DeserializeOwned};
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
