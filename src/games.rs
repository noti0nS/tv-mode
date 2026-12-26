//! The games on this PC, the one that is running, and its window.
use crate::steam;
use crate::sys::{self, Screen};
use std::path::{Path, PathBuf};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{BOOL, w};

#[derive(Clone, Debug, PartialEq)]
pub struct Game {
    pub app: u32,
    pub name: String,
    /// Where it is installed. Its windows belong to programs in here.
    pub dir: PathBuf,
    /// When it was last played, in Steam's seconds.
    played: u64,
}

/// Every installed game, the last played first.
pub fn installed() -> Vec<Game> {
    let Some(steam) = steam::steam_dir() else { return Vec::new() };
    let text = std::fs::read_to_string(steam.join("steamapps\\libraryfolders.vdf")).unwrap_or_default();
    let mut folders = libraries(&text);
    if folders.is_empty() {
        folders.push(steam);
    }
    let mut all: Vec<Game> = folders.iter().flat_map(|f| in_library(&f.join("steamapps"))).collect();
    all.sort_by(|a, b| b.played.cmp(&a.played).then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase())));
    all.dedup_by_key(|g| g.app);
    all
}

/// The folders in Steam's list of libraries.
fn libraries(vdf: &str) -> Vec<PathBuf> {
    let words: Vec<&str> = vdf.split('"').skip(1).step_by(2).collect();
    words.windows(2).filter(|w| w[0].eq_ignore_ascii_case("path")).map(|w| PathBuf::from(w[1].replace("\\\\", "\\"))).collect()
}

fn in_library(folder: &Path) -> Vec<Game> {
    let files = std::fs::read_dir(folder).into_iter().flatten().flatten();
    files
        .filter(|e| {
            let name = e.file_name().to_string_lossy().to_lowercase();
            name.starts_with("appmanifest_") && name.ends_with(".acf")
        })
        .filter_map(|e| manifest(&std::fs::read_to_string(e.path()).ok()?, folder))
        .collect()
}

fn manifest(acf: &str, folder: &Path) -> Option<Game> {
    let app = steam::value(acf, "appid")?.parse().ok()?;
    let name = steam::value(acf, "name")?;
    // What games share, not a game.
    if app == 228980 {
        return None;
    }
    let played = steam::value(acf, "LastPlayed").and_then(|t| t.parse().ok()).unwrap_or(0);
    Some(Game { app, dir: folder.join("common").join(steam::value(acf, "installdir")?), name, played })
}

/// Steam's own picture of a game, when it has fetched one.
pub fn cover(app: u32) -> Option<Vec<u8>> {
    let dir = steam::steam_dir()?.join(format!("appcache\\librarycache\\{app}"));
    let name = "library_600x900.jpg";
    // Newer ones are in a folder of their own.
    let inside = std::fs::read_dir(&dir).ok()?.flatten().map(|e| e.path().join(name));
    std::iter::once(dir.join(name)).chain(inside).find_map(|p| std::fs::read(p).ok())
}

/// Steam's number for the game that is running. `TV_MODE_TEST_GAME` names a window standing in for one.
pub fn running() -> Option<u32> {
    if sys::trying_out() {
        return stand_in().map(|_| 1);
    }
    steam::registry_number(w!("Software\\Valve\\Steam"), w!("RunningAppID")).filter(|n| *n != 0)
}

/// Whether Steam itself is there. If it stops without closing properly, it leaves the running game's
/// number behind.
pub fn steam_is_open() -> bool {
    if sys::trying_out() {
        return true;
    }
    let pid = steam::registry_number(w!("Software\\Valve\\Steam\\ActiveProcess"), w!("pid"));
    pid.filter(|p| *p != 0).and_then(sys::process_path).is_some_and(|p| p.to_lowercase().ends_with("\\steam.exe"))
}

fn stand_in() -> Option<HWND> {
    let name = std::env::var("TV_MODE_TEST_GAME").ok()?;
    windows().into_iter().find(|h| title(*h) == name)
}

fn title(h: HWND) -> String {
    let mut buf = [0u16; 256];
    let n = unsafe { GetWindowTextW(h, &mut buf) } as usize;
    String::from_utf16_lossy(&buf[..n])
}

/// The windows a person can see, the front one first.
pub fn windows() -> Vec<HWND> {
    unsafe extern "system" fn each(h: HWND, out: LPARAM) -> BOOL {
        unsafe {
            let tool = GetWindowLongW(h, GWL_EXSTYLE) as u32 & WS_EX_TOOLWINDOW.0 != 0;
            let mut hidden = 0u32;
            let _ = DwmGetWindowAttribute(h, DWMWA_CLOAKED, &mut hidden as *mut u32 as *mut _, 4);
            if IsWindowVisible(h).as_bool() && !tool && hidden == 0 {
                (*(out.0 as *mut Vec<HWND>)).push(h);
            }
        }
        true.into()
    }
    let mut all = Vec::new();
    let _ = unsafe { EnumWindows(Some(each), LPARAM(&mut all as *mut Vec<HWND> as isize)) };
    all
}

fn area(h: HWND) -> i64 {
    // Minimized, a window has no size of its own: use the one it goes back to.
    let mut p = WINDOWPLACEMENT { length: size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
    let mut r = RECT::default();
    unsafe {
        if IsIconic(h).as_bool() && GetWindowPlacement(h, &mut p).is_ok() {
            r = p.rcNormalPosition;
        } else {
            let _ = GetWindowRect(h, &mut r);
        }
    }
    i64::from(r.right - r.left) * i64::from(r.bottom - r.top)
}

/// The number of the program that a window belongs to.
pub fn program_of(h: HWND) -> u32 {
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(h, Some(&mut pid)) };
    pid
}

/// The game's largest window. One started by another shop's launcher lives outside the game's
/// folder: then it is the window in front, when it fills its screen and is not one of `others`.
pub fn window(game: Option<&Game>, others: &[isize], screens: &[Screen]) -> Option<HWND> {
    if sys::trying_out() {
        return stand_in();
    }
    let of = |h: HWND| {
        sys::process_path(program_of(h)).unwrap_or_default()
    };
    if let Some(g) = game {
        let own = windows().into_iter().filter(|h| inside(&of(*h), &g.dir) && area(*h) >= 320 * 200).max_by_key(|h| area(*h));
        if own.is_some() {
            return own;
        }
    }
    let front = unsafe { GetForegroundWindow() };
    if front.is_invalid() || others.contains(&(front.0 as isize)) || !fills(front, screens) {
        return None;
    }
    let path = of(front).to_lowercase();
    let name = path.rsplit('\\').next().unwrap_or_default();
    let not_games = ["steam.exe", "steamwebhelper.exe", "gameoverlayui.exe", "gameoverlayui64.exe", "explorer.exe", "tv mode.exe", "tv-mode.exe", ""];
    (!not_games.contains(&name)).then_some(front)
}

pub fn inside(program: &str, dir: &Path) -> bool {
    let dir = format!("{}\\", dir.display()).to_lowercase();
    dir.len() > 1 && program.to_lowercase().starts_with(&dir)
}

fn rect(h: HWND) -> RECT {
    let mut r = RECT::default();
    let _ = unsafe { GetWindowRect(h, &mut r) };
    r
}

/// Covers a whole screen, as a full screen or borderless game does.
pub fn fills(h: HWND, screens: &[Screen]) -> bool {
    let r = rect(h);
    screens.iter().map(Screen::rect).any(|s| r.left <= s.left && r.top <= s.top && r.right >= s.right && r.bottom >= s.bottom)
}

/// Puts the game on a screen: filling it, or in its middle when it is in a window.
pub fn move_to(h: HWND, to: &Screen, screens: &[Screen]) {
    let place = landing(rect(h), fills(h, screens), to);
    let _ = unsafe { SetWindowPos(h, None, place.left, place.top, place.right - place.left, place.bottom - place.top, SWP_NOZORDER | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS) };
}

fn landing(r: RECT, full: bool, to: &Screen) -> RECT {
    if full {
        return to.rect();
    }
    let (w, h) = ((r.right - r.left).min(to.w), (r.bottom - r.top).min(to.h));
    let (left, top) = (to.x + (to.w - w) / 2, to.y + (to.h - h) / 2);
    RECT { left, top, right: left + w, bottom: top + h }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn libraries_and_games_are_read() {
        let vdf = "\"libraryfolders\" { \"0\" { \"path\" \"C:\\\\Steam\" \"apps\" { \"10\" \"1\" } } \"1\" { \"path\" \"G:\\\\SteamLibrary\" } }";
        assert_eq!(libraries(vdf), [PathBuf::from("C:\\Steam"), PathBuf::from("G:\\SteamLibrary")]);
        let acf = r#""AppState" { "appid" "620" "name" "Portal 2" "installdir" "Portal 2" "LastPlayed" "17" }"#;
        let g = manifest(acf, Path::new("G:\\S")).unwrap();
        assert_eq!((g.app, g.name.as_str(), g.played, g.dir.as_path()), (620, "Portal 2", 17, Path::new("G:\\S\\common\\Portal 2")));
        assert!(manifest(r#""AppState" { "appid" "228980" "name" "Shared" "installdir" "x" }"#, Path::new("G:\\S")).is_none());
        assert!(manifest("half a file", Path::new("G:\\S")).is_none());
    }

    #[test]
    #[ignore = "needs Steam with a game installed"]
    fn the_games_on_this_pc_are_listed() {
        let all = installed();
        println!("{} games, {} with a picture", all.len(), all.iter().filter(|g| cover(g.app).is_some()).count());
        assert!(!all.is_empty() && all.iter().all(|g| g.dir.is_dir()), "{all:?}");
        assert!(steam_is_open() || running().is_none());
    }

    #[test]
    fn a_program_belongs_to_the_game_whose_folder_it_is_in() {
        let dir = Path::new("G:\\S\\common\\Portal");
        assert!(inside("g:\\s\\COMMON\\portal\\bin\\portal.exe", dir));
        assert!(!inside("G:\\S\\common\\Portal 2\\portal2.exe", dir));
    }

    #[test]
    fn a_full_screen_game_fills_the_tv_and_a_window_is_centred() {
        let tv = Screen { id: "TV".into(), name: "TV".into(), x: 1920, y: 0, w: 3840, h: 2160 };
        let r = |left, top, right, bottom| RECT { left, top, right, bottom };
        assert_eq!(landing(r(0, 0, 1920, 1080), true, &tv), r(1920, 0, 5760, 2160));
        assert_eq!(landing(r(10, 10, 810, 610), false, &tv), r(3440, 780, 4240, 1380));
    }
}
