//! How loud each program is, as in the Windows volume mixer. Windows remembers it for each one.
use crate::i18n::t;
use crate::sys;
use std::collections::HashMap;
use std::path::PathBuf;
use windows::Win32::Media::Audio::*;
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::Com::CLSCTX_ALL;
use windows::core::{HSTRING, Interface, Result};

/// The game that is on, to tell its sound from the others.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Game {
    pub name: String,
    pub dir: Option<PathBuf>,
    /// The program that has its window.
    pub pid: u32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Program {
    pub key: String,
    pub name: String,
    pub volume: u8,
    pub muted: bool,
}

/// Everything together: the output itself.
pub const ALL: &str = "";
pub const GAME: &str = "game";
const STEAM: &str = "steam";
const WINDOWS: &str = "windows";

/// The programs that can be heard, and what they are called.
#[derive(Default)]
pub struct Mixer {
    pub list: Vec<Program>,
    names: HashMap<String, String>,
}

impl Mixer {
    /// Looks again. What was in the list stays where it was, so nothing moves under the thumb.
    pub fn read(&mut self, game: Option<&Game>) {
        let mut all = Vec::new();
        if let Some((volume, muted)) = sys::loudness_now() {
            all.push(Program { key: ALL.into(), name: t("Everything").into(), volume, muted });
        }
        let mut rest = Vec::new();
        for s in sessions(game).unwrap_or_default() {
            let Some((volume, muted)) = s.now() else { continue };
            match rest.iter_mut().find(|p: &&mut Program| p.key == s.key) {
                // It has more than one sound: the loudest speaks for it.
                Some(p) => (p.volume, p.muted) = (p.volume.max(volume), p.muted && muted),
                None => {
                    let name = match (s.key.as_str(), game) {
                        (GAME, Some(g)) => g.name.clone(),
                        (STEAM, _) => "Steam".into(),
                        (WINDOWS, _) => t("Windows sounds").into(),
                        _ => self.names.entry(s.key.clone()).or_insert_with(|| called(&s.path)).clone(),
                    };
                    rest.push(Program { key: s.key, name, volume, muted });
                }
            }
        }
        rest.sort_by_key(|p| (p.key != GAME, p.key == WINDOWS, p.name.to_lowercase()));
        all.append(&mut rest);
        self.list = keep_order(&self.list, all);
    }

    /// One step up or down. Up also brings back a muted one.
    pub fn turn(&mut self, key: &str, up: bool, game: Option<&Game>) {
        let Some(p) = self.list.iter().find(|p| p.key == key) else { return };
        if key == ALL {
            sys::turn_volume(up);
        } else {
            let to = f32::from(sys::louder(p.volume, up)) / 100.0;
            of(key, game, |v| unsafe {
                let _ = v.SetMasterVolume(to, std::ptr::null());
                if up {
                    let _ = v.SetMute(false, std::ptr::null());
                }
            });
        }
        self.read(game);
    }

    pub fn mute(&mut self, key: &str, game: Option<&Game>) {
        let Some(p) = self.list.iter().find(|p| p.key == key) else { return };
        let to = !p.muted;
        if key == ALL {
            sys::mute(to);
        } else {
            of(key, game, |v| {
                let _ = unsafe { v.SetMute(to, std::ptr::null()) };
            });
        }
        self.read(game);
    }
}

fn keep_order(old: &[Program], mut new: Vec<Program>) -> Vec<Program> {
    let place = |p: &Program| old.iter().position(|o| o.key == p.key).unwrap_or(old.len());
    new.sort_by_key(place);
    new
}

/// One sound of one program.
struct Session {
    key: String,
    path: String,
    volume: ISimpleAudioVolume,
}

impl Session {
    fn now(&self) -> Option<(u8, bool)> {
        unsafe { Some(((self.volume.GetMasterVolume().ok()? * 100.0).round() as u8, self.volume.GetMute().ok()?.as_bool())) }
    }
}

fn of(key: &str, game: Option<&Game>, f: impl Fn(&ISimpleAudioVolume)) {
    sessions(game).unwrap_or_default().iter().filter(|s| s.key == key).for_each(|s| f(&s.volume));
}

/// On every output, since a program can have one of its own.
fn sessions(game: Option<&Game>) -> Result<Vec<Session>> {
    let mut found = Vec::new();
    unsafe {
        let outputs = sys::devices()?.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE)?;
        for i in 0..outputs.GetCount()? {
            // One output that goes away in the middle does not hide the others.
            let _ = (|| -> Result<()> {
                let all = outputs.Item(i)?.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None)?.GetSessionEnumerator()?;
                for n in 0..all.GetCount()? {
                    let Ok(s) = all.GetSession(n).and_then(|s| s.cast::<IAudioSessionControl2>()) else { continue };
                    if s.GetState().is_ok_and(|s| s == AudioSessionStateExpired) {
                        continue;
                    }
                    let system = s.IsSystemSoundsSession().0 == 0;
                    let pid = s.GetProcessId().unwrap_or(0);
                    let path = if system { String::new() } else { sys::process_path(pid).unwrap_or_default() };
                    let Some(key) = who(system, pid, &path, game) else { continue };
                    found.push(Session { key, path, volume: s.cast()? });
                }
                Ok(())
            })();
        }
    }
    Ok(found)
}

/// Which line of the list a sound belongs to. None: a program that cannot be named.
fn who(system: bool, pid: u32, path: &str, game: Option<&Game>) -> Option<String> {
    if system {
        return Some(WINDOWS.into());
    }
    if let Some(g) = game
        && ((g.pid != 0 && g.pid == pid) || g.dir.as_ref().is_some_and(|d| crate::games::inside(path, d)))
    {
        return Some(GAME.into());
    }
    let path = path.to_lowercase();
    match path.rsplit('\\').next().unwrap_or_default() {
        "" => None,
        "steam.exe" | "steamwebhelper.exe" => Some(STEAM.into()),
        _ => Some(path),
    }
}

/// What a program calls itself, or else the name of its file.
fn called(path: &str) -> String {
    description(path).filter(|d| !d.is_empty()).unwrap_or_else(|| {
        let file = path.rsplit('\\').next().unwrap_or(path);
        file.rsplit_once('.').map_or(file, |f| f.0).into()
    })
}

fn description(path: &str) -> Option<String> {
    let path = HSTRING::from(path);
    unsafe {
        let len = GetFileVersionInfoSizeW(&path, None);
        if len == 0 {
            return None;
        }
        let mut info = vec![0u8; len as usize];
        GetFileVersionInfoW(&path, None, len, info.as_mut_ptr() as *mut _).ok()?;
        let find = |what: &str| {
            let (mut at, mut n) = (std::ptr::null_mut(), 0u32);
            let ok = VerQueryValueW(info.as_ptr() as *const _, &HSTRING::from(what), &mut at, &mut n).as_bool();
            (ok && !at.is_null() && n > 0).then_some((at as *const u16, n as usize))
        };
        // The first language it has: two numbers, in 4 bytes.
        let (lang, bytes) = find("\\VarFileInfo\\Translation")?;
        if bytes < 4 {
            return None;
        }
        let (text, n) = find(&format!("\\StringFileInfo\\{:04x}{:04x}\\FileDescription", lang.read_unaligned(), lang.add(1).read_unaligned()))?;
        let text = String::from_utf16_lossy(std::slice::from_raw_parts(text, n));
        Some(text.trim_end_matches('\0').trim().into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_sound_finds_its_program() {
        let g = Game { name: "Portal".into(), dir: Some("G:\\S\\common\\Portal".into()), pid: 7 };
        let who = |pid, path: &str| who(false, pid, path, Some(&g));
        assert_eq!(who(1, "G:\\S\\common\\Portal\\bin\\sound.exe").as_deref(), Some(GAME));
        // Started from another shop's folder, or closed to us.
        assert_eq!(who(7, "D:\\Shop\\portal.exe").as_deref(), Some(GAME));
        assert_eq!(who(7, "").as_deref(), Some(GAME));
        assert_eq!(who(2, "").as_deref(), None);
        assert_eq!(who(2, "C:\\Steam\\bin\\SteamWebHelper.exe").as_deref(), Some(STEAM));
        assert_eq!(who(2, "C:\\Apps\\Music.exe").as_deref(), Some("c:\\apps\\music.exe"));
        assert_eq!(super::who(true, 0, "", None).as_deref(), Some(WINDOWS));
    }

    #[test]
    fn the_list_does_not_move_when_it_is_read_again() {
        let list = |keys: &[&str]| keys.iter().map(|k| Program { key: (*k).into(), name: (*k).into(), volume: 50, muted: false }).collect::<Vec<_>>();
        let keys = |l: Vec<Program>| l.into_iter().map(|p| p.key).collect::<Vec<_>>();
        assert_eq!(keys(keep_order(&list(&["", "game", "b"]), list(&["", "game", "a", "b"]))), ["", "game", "b", "a"]);
        assert_eq!(keys(keep_order(&list(&["", "game", "b"]), list(&["", "a", "b"]))), ["", "b", "a"]);
        assert_eq!(keys(keep_order(&[], list(&["", "a"]))), ["", "a"]);
    }

    /// Opens a silent sound of its own and turns only that one.
    #[test]
    #[ignore = "needs a sound output"]
    fn one_program_is_turned_and_the_others_stay() {
        sys::init_com();
        unsafe {
            let out = sys::devices().unwrap().GetDefaultAudioEndpoint(eRender, eMultimedia).unwrap();
            let client: IAudioClient = out.Activate(CLSCTX_ALL, None).unwrap();
            let format = client.GetMixFormat().unwrap();
            client.Initialize(AUDCLNT_SHAREMODE_SHARED, 0, 1_000_000, 0, format, None).unwrap();
            let game = Game { name: "Me".into(), dir: None, pid: std::process::id() };
            let mut m = Mixer::default();
            m.read(Some(&game));
            println!("{:#?}", m.list);
            let others = |m: &Mixer| m.list.iter().filter(|p| p.key != GAME).cloned().collect::<Vec<_>>();
            let me = |m: &Mixer| m.list.iter().find(|p| p.key == GAME).map(|p| (p.volume, p.muted)).unwrap();
            let before = others(&m);
            of(GAME, Some(&game), |v| v.SetMasterVolume(1.0, std::ptr::null()).unwrap());
            m.read(Some(&game));
            m.turn(GAME, false, Some(&game));
            assert_eq!(me(&m), (95, false));
            m.mute(GAME, Some(&game));
            assert_eq!(me(&m), (95, true));
            m.turn(GAME, true, Some(&game));
            assert_eq!(me(&m), (100, false));
            assert_eq!(others(&m), before);
            drop(client);
        }
    }
}
