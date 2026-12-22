//! Whether TV Mode's controller layout is in Steam, and putting it there with `Apply-SteamLayout.ps1`.
//! Steam keeps one layout per kind of controller: Xbox 360 for most others in XInput mode, Xbox One
//! for the Xbox One and Series controllers and the ones made under Xbox's licence.
use crate::i18n::{t, tf};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use windows::Win32::Foundation::ERROR_SUCCESS;
use windows::Win32::System::Registry::*;
use windows::core::{PCWSTR, w};

pub const KINDS: [(&str, &str); 2] = [("controller_xbox360", "Xbox 360"), ("controller_xboxone", crate::tn!("Xbox One and Series"))];
/// Steam's numbers for the desktop layout and for the one used while the Xbox button is held.
const DESKTOP: &str = "413080";
const CHORDS: &str = "443510";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    Ready,
    /// From before 0.5.1: Steam sees only the Xbox button in Xbox + B and in your own shortcuts.
    Old,
    Missing,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub enum Layout {
    #[default]
    Unknown,
    NoSteam,
    NoAccount,
    /// One for each of `KINDS`, in order, and the controllers that have a layout of their own.
    Found([Part; 2], Vec<String>),
}

impl Layout {
    pub fn ready(&self) -> bool {
        matches!(self, Layout::Found(p, own) if p.iter().all(|p| *p == Part::Ready) && own.is_empty())
    }
}

pub fn layout() -> Layout {
    let Some(steam) = steam_dir() else { return Layout::NoSteam };
    let Some(account) = account(&steam) else { return Layout::NoAccount };
    let cfg = steam.join("steamapps\\common\\Steam Controller Configs").join(account.to_string()).join("config");
    Layout::Found(KINDS.map(|(kind, _)| part(&cfg, kind)), own_layouts(&cfg))
}

/// Controllers with a desktop or Xbox button layout made for that one controller. Steam uses it
/// in place of the one for its kind, which is where TV Mode's is.
fn own_layouts(cfg: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(cfg)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let file = e.file_name().to_string_lossy().into_owned();
            let id = file.strip_prefix("configset_")?.strip_suffix(".vdf")?;
            if id.starts_with("controller_") {
                return None;
            }
            let set = std::fs::read_to_string(e.path()).ok()?;
            if !set.contains(&format!("\"{DESKTOP}\"")) && !set.contains(&format!("\"{CHORDS}\"")) {
                return None;
            }
            let prefs = std::fs::read_to_string(cfg.join(format!("preferences_{id}.vdf"))).unwrap_or_default();
            Some(value(&prefs, "name").unwrap_or_else(|| tf("a controller ({id})", &[("id", id)])))
        })
        .collect();
    names.sort();
    names.dedup();
    names
}

/// The text after `"key"` in a VDF file.
pub fn value(vdf: &str, key: &str) -> Option<String> {
    let words: Vec<&str> = vdf.split('"').skip(1).step_by(2).collect();
    let i = words.iter().position(|w| w.eq_ignore_ascii_case(key))?;
    words.get(i + 1).filter(|v| !v.is_empty()).map(|v| v.to_string())
}

fn part(cfg: &Path, kind: &str) -> Part {
    let read = |p: PathBuf| std::fs::read_to_string(p).unwrap_or_default();
    let set = read(cfg.join(format!("configset_{kind}.vdf")));
    let desktop = read(cfg.join(DESKTOP).join(format!("{kind}.vdf")));
    let chords = read(cfg.join(CHORDS).join(format!("{kind}.vdf")));
    if !autosaved(&set, DESKTOP) || !autosaved(&set, CHORDS) || !desktop.contains("F5, Keyboard") || !chords.contains("F6, Big Picture or desktop") {
        Part::Missing
    } else if !chords.contains("empty_binding, Your shortcut") {
        Part::Old
    } else {
        Part::Ready
    }
}

/// Steam uses the layout it saved for this app, not one from the workshop or its own default.
fn autosaved(configset: &str, app: &str) -> bool {
    let Some(at) = configset.find(&format!("\"{app}\"")) else { return false };
    let rest = &configset[at..];
    let entry = rest.find('{').zip(rest.find('}')).filter(|(a, b)| a < b).map(|(a, b)| &rest[a..b]);
    entry.is_some_and(|e| e.split_whitespace().collect::<Vec<_>>() == ["{", "\"autosave\"", "\"1\""])
}

pub fn steam_dir() -> Option<PathBuf> {
    let path = PathBuf::from(registry_text(w!("Software\\Valve\\Steam"), w!("SteamPath"))?.replace('/', "\\"));
    path.join("steam.exe").exists().then_some(path)
}

/// The account signed in now, or else the last one, as the number Steam names its folders with.
fn account(steam: &Path) -> Option<u64> {
    let active = registry_number(w!("Software\\Valve\\Steam\\ActiveProcess"), w!("ActiveUser")).filter(|n| *n != 0);
    active.map(u64::from).or_else(|| last_login(&std::fs::read_to_string(steam.join("config\\loginusers.vdf")).ok()?))
}

fn last_login(users: &str) -> Option<u64> {
    let words: Vec<&str> = users.split('"').skip(1).step_by(2).collect();
    let (mut id, mut best) = (None, None::<(u64, u64)>);
    for (i, w) in words.iter().enumerate() {
        if w.len() == 17 && w.bytes().all(|b| b.is_ascii_digit()) {
            id = w.parse::<u64>().ok();
        } else if w.eq_ignore_ascii_case("timestamp")
            && let (Some(id), Some(t)) = (id, words.get(i + 1).and_then(|t| t.parse::<u64>().ok()))
            && best.is_none_or(|b| t > b.1)
        {
            best = Some((id, t));
        }
    }
    best.and_then(|(id, _)| id.checked_sub(76561197960265728))
}

fn registry_text(key: PCWSTR, name: PCWSTR) -> Option<String> {
    let mut buf = [0u16; 1024];
    let mut size = (buf.len() * 2) as u32;
    let rc = unsafe { RegGetValueW(HKEY_CURRENT_USER, key, name, RRF_RT_REG_SZ, None, Some(buf.as_mut_ptr() as *mut _), Some(&mut size)) };
    if rc != ERROR_SUCCESS {
        return None;
    }
    let s = String::from_utf16_lossy(&buf[..(size as usize / 2).saturating_sub(1)]);
    (!s.is_empty()).then_some(s)
}

pub fn registry_number(key: PCWSTR, name: PCWSTR) -> Option<u32> {
    let mut v = 0u32;
    let mut size = 4u32;
    let rc = unsafe { RegGetValueW(HKEY_CURRENT_USER, key, name, RRF_RT_REG_DWORD, None, Some(&mut v as *mut u32 as *mut _), Some(&mut size)) };
    (rc == ERROR_SUCCESS).then_some(v)
}

/// The script beside the program, or the one in the source folder while working on the code.
fn script() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let beside = exe.parent()?.join("Apply-SteamLayout.ps1");
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("steam\\Apply-SteamLayout.ps1");
    [beside, source].into_iter().find(|p| p.exists())
}

/// Closes Steam, installs the layout and opens Steam again. Takes up to a minute or so.
pub fn install() -> Result<(), String> {
    let script = script().ok_or(t("Apply-SteamLayout.ps1 is missing beside TV Mode. Install TV Mode again."))?;
    let quoted = script.display().to_string().replace('\'', "''");
    let command = format!("try {{ & '{quoted}' | Out-Null }} catch {{ [Console]::Out.Write($_.Exception.Message); exit 1 }}");
    const NO_WINDOW: u32 = 0x0800_0000;
    let out = std::process::Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-Command", &command])
        // Opened from PowerShell 7, its module path would make Windows PowerShell load the wrong modules.
        .env_remove("PSModulePath")
        .creation_flags(NO_WINDOW)
        .output()
        .map_err(|e| tf("Could not run the layout script: {error}", &[("error", &e.to_string())]))?;
    if out.status.success() {
        return Ok(());
    }
    let said = String::from_utf8_lossy(&out.stdout).trim().to_string();
    Err(if said.is_empty() { t("The layout could not be installed.").into() } else { said })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_steams_own_saved_layout_counts() {
        let set = "\"controller_config\"\n{\n\t\"413080\"\n\t{\n\t\t\"autosave\"\t\t\"1\"\n\t}\n\t\"443510\"\n\t{\n\t\t\"workshop\"\t\t\"123\"\n\t}\n}\n";
        assert!(autosaved(set, "413080"));
        assert!(!autosaved(set, "443510"));
        assert!(!autosaved(set, "730"));
    }

    #[test]
    fn the_last_account_to_sign_in_is_used() {
        let users = r#""users" { "76561198000000001" { "AccountName" "a" "Timestamp" "100" } "76561198000000002" { "AccountName" "b" "Timestamp" "200" } }"#;
        assert_eq!(last_login(users), Some(76561198000000002 - 76561197960265728));
        assert_eq!(last_login("\"users\" { }"), None);
    }

    #[test]
    fn each_kind_of_controller_is_checked_on_its_own() {
        let dir = std::env::temp_dir().join(format!("tv-mode-layout-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join(DESKTOP)).unwrap();
        std::fs::create_dir_all(dir.join(CHORDS)).unwrap();
        let both = "\"controller_config\" { \"413080\" { \"autosave\" \"1\" } \"443510\" { \"autosave\" \"1\" } }";
        std::fs::write(dir.join("configset_controller_xbox360.vdf"), both).unwrap();
        std::fs::write(dir.join(DESKTOP).join("controller_xbox360.vdf"), "key_press F5, Keyboard").unwrap();
        std::fs::write(dir.join(CHORDS).join("controller_xbox360.vdf"), "key_press F6, Big Picture or desktop controller_action empty_binding, Your shortcut").unwrap();
        assert_eq!(part(&dir, "controller_xbox360"), Part::Ready);
        assert_eq!(part(&dir, "controller_xboxone"), Part::Missing);
        std::fs::write(dir.join(CHORDS).join("controller_xbox360.vdf"), "key_press F6, Big Picture or desktop key_press F24, Your shortcut").unwrap();
        assert_eq!(part(&dir, "controller_xbox360"), Part::Old);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_layout_for_one_controller_is_noticed() {
        let dir = std::env::temp_dir().join(format!("tv-mode-own-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let empty = "\"controller_config\"\n{\n}\n";
        std::fs::write(dir.join("configset_45e-b13-19deb978.vdf"), empty).unwrap();
        std::fs::write(dir.join("configset_controller_xboxone.vdf"), "\"controller_config\" { \"443510\" { \"autosave\" \"1\" } }").unwrap();
        assert!(own_layouts(&dir).is_empty());
        std::fs::write(dir.join("configset_45e-b12-19deb978.vdf"), "\"controller_config\" { \"443510\" { \"template\" \"x.vdf\" } }").unwrap();
        std::fs::write(dir.join("preferences_45e-b12-19deb978.vdf"), "\"ControllerPersonalization\" { \"name\" \"Xbox Series X Controller\" }").unwrap();
        std::fs::write(dir.join("configset_810-1-19deb978.vdf"), "\"controller_config\" { \"413080\" { \"autosave\" \"1\" } }").unwrap();
        assert_eq!(own_layouts(&dir), ["Xbox Series X Controller", "a controller (810-1-19deb978)"]);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
