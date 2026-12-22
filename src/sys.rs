//! The Windows side: screens, sound outputs, the Big Picture window and sign-in start.
use std::collections::HashMap;
use windows::Win32::Devices::Display::*;
use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
use windows::Win32::Foundation::*;
use windows::Win32::Media::Audio::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::Registry::*;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{BOOL, GUID, HRESULT, HSTRING, IUnknown, IUnknown_Vtbl, PCWSTR, PWSTR, interface, w};

// ---------- Screens ----------

#[derive(Clone, Debug, PartialEq)]
pub struct Screen {
    /// Model code from the monitor itself; it survives unplugging and port changes.
    /// Two of the same model also carry the place they are plugged into, to tell them apart.
    pub id: String,
    pub name: String,
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl Screen {
    pub fn main(&self) -> bool {
        self.x == 0 && self.y == 0
    }
    fn contains(&self, x: i32, y: i32) -> bool {
        x >= self.x && x < self.x + self.w && y >= self.y && y < self.y + self.h
    }
}

type Layout = (Vec<DISPLAYCONFIG_PATH_INFO>, Vec<DISPLAYCONFIG_MODE_INFO>);

fn layout() -> Result<Layout, String> {
    unsafe {
        let (mut np, mut nm) = (0u32, 0u32);
        let rc = GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &mut np, &mut nm);
        if rc != ERROR_SUCCESS {
            return Err(format!("Could not read the screens (code {}).", rc.0));
        }
        let mut paths = vec![DISPLAYCONFIG_PATH_INFO::default(); np as usize];
        let mut modes = vec![DISPLAYCONFIG_MODE_INFO::default(); nm as usize];
        let rc = QueryDisplayConfig(QDC_ONLY_ACTIVE_PATHS, &mut np, paths.as_mut_ptr(), &mut nm, modes.as_mut_ptr(), None);
        if rc != ERROR_SUCCESS {
            return Err(format!("Could not read the screens (code {}).", rc.0));
        }
        paths.truncate(np as usize);
        modes.truncate(nm as usize);
        Ok((paths, modes))
    }
}

fn wide(buf: &[u16]) -> String {
    String::from_utf16_lossy(&buf[..buf.iter().position(|&c| c == 0).unwrap_or(buf.len())])
}

/// Each path's monitor (code, name) and the index of its desktop position in the modes.
fn describe_all(paths: &[DISPLAYCONFIG_PATH_INFO]) -> Vec<Option<(String, String, usize)>> {
    let all: Vec<_> = paths.iter().map(describe).collect();
    let ids = distinct(&all.iter().flatten().map(|m| (m.0.clone(), m.1.clone())).collect::<Vec<_>>());
    let mut ids = ids.into_iter();
    all.into_iter().map(|m| m.and_then(|(_, _, name, i)| Some((ids.next()?, name, i)))).collect()
}

/// The model code alone, or with the place it is plugged into when another screen has the same code.
fn distinct(screens: &[(String, String)]) -> Vec<String> {
    let shared = |model: &str| screens.iter().filter(|s| s.0 == model).count() > 1;
    screens.iter().map(|(model, place)| if shared(model) { format!("{model}#{place}") } else { model.clone() }).collect()
}

/// The path's monitor (model code, place, name) and the index of its desktop position in the modes.
fn describe(path: &DISPLAYCONFIG_PATH_INFO) -> Option<(String, String, String, usize)> {
    unsafe {
        let mut t = DISPLAYCONFIG_TARGET_DEVICE_NAME::default();
        t.header.r#type = DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME;
        t.header.size = size_of::<DISPLAYCONFIG_TARGET_DEVICE_NAME>() as u32;
        t.header.adapterId = path.targetInfo.adapterId;
        t.header.id = path.targetInfo.id;
        if DisplayConfigGetDeviceInfo(&mut t.header) != 0 {
            return None;
        }
        // \\?\DISPLAY#XXX8000#7&1b16f45a&0&UID264#{...}
        let device = wide(&t.monitorDevicePath);
        let mut parts = device.split('#').skip(1);
        let (model, place) = (parts.next()?.to_string(), parts.next().unwrap_or_default().to_string());
        let name = wide(&t.monitorFriendlyDeviceName);
        let name = if name.is_empty() { "Screen".into() } else { name };
        Some((model, place, name, path.sourceInfo.Anonymous.modeInfoIdx as usize))
    }
}

pub fn screens() -> Result<Vec<Screen>, String> {
    let (paths, modes) = layout()?;
    Ok(describe_all(&paths)
        .into_iter()
        .filter_map(|m| {
            let (id, name, i) = m?;
            let m = unsafe { modes.get(i)?.Anonymous.sourceMode };
            Some(Screen { id, name, x: m.position.x, y: m.position.y, w: m.width as i32, h: m.height as i32 })
        })
        .collect())
}

/// Moves every screen in one step. The one placed at 0,0 becomes the main screen.
/// Does nothing when the connected screens are not the ones named.
pub fn arrange(to: &[(String, i32, i32)]) -> Result<(), String> {
    let (paths, mut modes) = layout()?;
    let mut changed = false;
    for (id, _, i) in describe_all(&paths).into_iter().flatten() {
        let Some((_, x, y)) = to.iter().find(|t| t.0 == id) else { return Ok(()) };
        let Some(m) = modes.get_mut(i) else { continue };
        let pos = unsafe { &mut m.Anonymous.sourceMode.position };
        changed |= pos.x != *x || pos.y != *y;
        (pos.x, pos.y) = (*x, *y);
    }
    if !changed {
        return Ok(());
    }
    let flags = SDC_APPLY | SDC_USE_SUPPLIED_DISPLAY_CONFIG | SDC_SAVE_TO_DATABASE | SDC_ALLOW_CHANGES;
    match unsafe { SetDisplayConfig(Some(&paths), Some(&modes), flags) } {
        0 => Ok(()),
        rc => Err(format!("Windows refused the screen change (code {rc}).")),
    }
}

/// Asks Windows to use every connected screen, for a TV that is plugged in but unused.
pub fn extend() {
    unsafe { SetDisplayConfig(None, None, SDC_APPLY | SDC_TOPOLOGY_EXTEND) };
}

// ---------- Sound ----------

#[interface("f8679f50-850a-41cf-9c72-430f290290c8")]
unsafe trait IPolicyConfig: IUnknown {
    fn r1(&self) -> HRESULT;
    fn r2(&self) -> HRESULT;
    fn r3(&self) -> HRESULT;
    fn r4(&self) -> HRESULT;
    fn r5(&self) -> HRESULT;
    fn r6(&self) -> HRESULT;
    fn r7(&self) -> HRESULT;
    fn r8(&self) -> HRESULT;
    fn r9(&self) -> HRESULT;
    fn r10(&self) -> HRESULT;
    fn set_default_endpoint(&self, id: PCWSTR, role: i32) -> HRESULT;
}
const POLICY_CONFIG: GUID = GUID::from_u128(0x870af99c_171d_4f9e_af0d_e63df40c2bc9);

pub fn init_com() {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    }
}

/// Windows renumbers devices when they are plugged in again: "2- JBL", "3- Smart TV". Drop that.
fn steady(name: &str) -> String {
    let strip = |s: &str| -> String {
        let digits = s.chars().take_while(char::is_ascii_digit).count();
        if digits > 0 && s[digits..].starts_with("- ") {
            return s[digits + 2..].to_string();
        }
        // "3 - Smart TV Pro (…)": the number Windows puts before a screen's name.
        if digits > 0 && s[digits..].starts_with(" - ") {
            return s[digits + 3..].to_string();
        }
        s.to_string()
    };
    match strip(name).split_once(" (") {
        Some((a, b)) => format!("{a} ({}", strip(b)),
        None => strip(name),
    }
}

fn devices() -> windows::core::Result<IMMDeviceEnumerator> {
    unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }
}

fn device_id(d: &IMMDevice) -> windows::core::Result<String> {
    unsafe {
        let p = d.GetId()?;
        let s = p.to_string().unwrap_or_default();
        CoTaskMemFree(Some(p.0 as *const _));
        Ok(s)
    }
}

/// Connected outputs as (name, id).
pub fn outputs() -> Result<Vec<(String, String)>, String> {
    let read = || -> windows::core::Result<Vec<(String, String)>> {
        unsafe {
            let all = devices()?.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE)?;
            let mut out = Vec::new();
            for i in 0..all.GetCount()? {
                let d = all.Item(i)?;
                let name = d.OpenPropertyStore(STGM_READ)?.GetValue(&PKEY_Device_FriendlyName)?.to_string();
                out.push((steady(&name), device_id(&d)?));
            }
            Ok(out)
        }
    };
    read().map_err(|e| format!("Could not read the sound outputs: {}", e.message()))
}

pub fn default_output() -> Option<String> {
    unsafe { device_id(&devices().ok()?.GetDefaultAudioEndpoint(eRender, eMultimedia).ok()?).ok() }
}

/// Games and media only. The output used for voice calls stays as it is.
pub fn set_default_output(id: &str) -> Result<(), String> {
    unsafe {
        let policy: IPolicyConfig = CoCreateInstance(&POLICY_CONFIG, None, CLSCTX_ALL).map_err(|e| e.message())?;
        let id = HSTRING::from(id);
        for role in [0, 1] {
            policy
                .set_default_endpoint(PCWSTR(id.as_ptr()), role)
                .ok()
                .map_err(|e| format!("Windows refused the sound change: {}", e.message()))?;
        }
    }
    Ok(())
}

// ---------- Big Picture ----------

fn process_name(pid: u32) -> Option<String> {
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buf = [0u16; 512];
        let mut n = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut n);
        let _ = CloseHandle(h);
        ok.ok()?;
        String::from_utf16_lossy(&buf[..n as usize]).rsplit('\\').next().map(str::to_lowercase)
    }
}

/// `TV_MODE_TEST_WINDOW` names a stand-in window, to test opening and closing without Steam.
fn wanted(title: &str, process: impl Fn() -> Option<String>) -> bool {
    match std::env::var("TV_MODE_TEST_WINDOW") {
        Ok(t) => title == t,
        Err(_) => title.contains("Big Picture") && process().is_some_and(|p| p.starts_with("steam")),
    }
}

unsafe extern "system" fn find(h: HWND, out: LPARAM) -> BOOL {
    unsafe {
        if !IsWindowVisible(h).as_bool() {
            return true.into();
        }
        let mut buf = [0u16; 256];
        let n = GetWindowTextW(h, &mut buf) as usize;
        let mut pid = 0;
        GetWindowThreadProcessId(h, Some(&mut pid));
        if !wanted(&String::from_utf16_lossy(&buf[..n]), || process_name(pid)) {
            return true.into();
        }
        *(out.0 as *mut HWND) = h;
        false.into()
    }
}

pub fn big_picture() -> Option<HWND> {
    let mut found = HWND::default();
    unsafe {
        let _ = EnumWindows(Some(find), LPARAM(&mut found as *mut HWND as isize));
    }
    (!found.is_invalid()).then_some(found)
}

pub fn screen_of<'a>(h: HWND, screens: &'a [Screen]) -> Option<&'a Screen> {
    let mut r = RECT::default();
    unsafe { GetWindowRect(h, &mut r).ok()? };
    let (x, y) = ((r.left + r.right) / 2, (r.top + r.bottom) / 2);
    screens.iter().find(|s| s.contains(x, y))
}

pub fn move_to(h: HWND, s: &Screen) {
    unsafe {
        let mut r = RECT::default();
        let _ = GetWindowRect(h, &mut r);
        if (r.left, r.top, r.right, r.bottom) != (s.x, s.y, s.x + s.w, s.y + s.h) {
            let _ = SetWindowPos(h, None, s.x, s.y, s.w, s.h, SWP_NOZORDER);
        }
        let _ = SetForegroundWindow(h);
    }
}

pub fn minimized(h: HWND) -> bool {
    unsafe { IsIconic(h).as_bool() }
}

/// Steps out to the desktop when Big Picture is in front, and back to it otherwise. It stays open.
pub fn switch_desktop(h: HWND) {
    unsafe {
        if !minimized(h) && GetForegroundWindow() == h {
            let _ = ShowWindowAsync(h, SW_MINIMIZE);
        } else {
            bring_back(h);
        }
    }
}

pub fn bring_back(h: HWND) {
    unsafe {
        if minimized(h) {
            let _ = ShowWindowAsync(h, SW_RESTORE);
        }
        let _ = SetForegroundWindow(h);
    }
}

pub fn open_big_picture() {
    unsafe { ShellExecuteW(None, w!("open"), w!("steam://open/bigpicture"), None, None, SW_SHOWNORMAL) };
}

pub fn close_big_picture() {
    unsafe { ShellExecuteW(None, w!("open"), w!("steam://close/bigpicture"), None, None, SW_SHOWNORMAL) };
}

// ---------- Start when you sign in ----------

const RUN: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
const RUN_NAME: PCWSTR = w!("TV Mode");

pub fn starts_with_windows() -> bool {
    unsafe { RegGetValueW(HKEY_CURRENT_USER, RUN, RUN_NAME, RRF_RT_REG_SZ, None, None, None) == ERROR_SUCCESS }
}

pub fn set_starts_with_windows(on: bool) -> Result<(), String> {
    let rc = unsafe {
        if on {
            let exe = std::env::current_exe().map_err(|e| e.to_string())?;
            let cmd: Vec<u16> = format!("\"{}\" --background\0", exe.display()).encode_utf16().collect();
            RegSetKeyValueW(HKEY_CURRENT_USER, RUN, RUN_NAME, REG_SZ.0, Some(cmd.as_ptr() as *const _), (cmd.len() * 2) as u32)
        } else {
            RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN, RUN_NAME)
        }
    };
    if rc == ERROR_SUCCESS || (!on && rc == ERROR_FILE_NOT_FOUND) {
        Ok(())
    } else {
        Err(format!("Could not change the sign-in setting (code {}).", rc.0))
    }
}

/// Screen positions with `id` as the main one.
pub fn with_main(screens: &[Screen], id: &str) -> Option<Vec<(String, i32, i32)>> {
    let m = screens.iter().find(|s| s.id == id)?;
    Some(screens.iter().map(|s| (s.id.clone(), s.x - m.x, s.y - m.y)).collect())
}

pub fn output_id<'a>(outputs: &'a [(String, String)], name: &str) -> Option<&'a str> {
    let names: HashMap<&str, &str> = outputs.iter().map(|(n, i)| (n.as_str(), i.as_str())).collect();
    names.get(name).copied()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn device_numbers_are_dropped() {
        assert_eq!(steady("3 - Smart TV Pro (AMD High Definition Audio Device)"), "Smart TV Pro (AMD High Definition Audio Device)");
        assert_eq!(steady("Speakers (2- JBL Quantum 360 Wireless Game)"), "Speakers (JBL Quantum 360 Wireless Game)");
        assert_eq!(steady("Speakers"), "Speakers");
    }

    #[test]
    fn two_of_the_same_screen_get_different_ids() {
        let s = |m: &str, p: &str| (m.to_string(), p.to_string());
        assert_eq!(distinct(&[s("A", "1"), s("TV", "2"), s("A", "3")]), ["A#1", "TV", "A#3"]);
    }

    #[test]
    fn new_main_screen_lands_on_the_origin() {
        let s = |id: &str, x, y| Screen { id: id.into(), name: id.into(), x, y, w: 1920, h: 1080 };
        let to = with_main(&[s("a", 0, 0), s("tv", 1920, -360)], "tv").unwrap();
        assert_eq!(to, vec![("a".into(), -1920, 360), ("tv".into(), 0, 0)]);
        assert!(with_main(&[s("a", 0, 0)], "tv").is_none());
    }
}
