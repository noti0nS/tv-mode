//! The Windows side: screens, sound outputs, the Big Picture window and sign-in start.
use crate::config::Mode;
use crate::i18n::{t, tf};
use std::collections::HashMap;
use std::os::windows::process::CommandExt;
use windows::Win32::Devices::Display::*;
use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
use windows::Win32::Media::Audio::*;
use windows::Win32::Globalization::{GetTimeFormatEx, TIME_NOSECONDS};
use windows::Win32::System::Com::*;
use windows::Win32::System::Power::SetSuspendState;
use windows::Win32::System::Registry::*;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Input::KeyboardAndMouse::{INPUT, INPUT_MOUSE, SendInput};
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
    pub fn rect(&self) -> RECT {
        RECT { left: self.x, top: self.y, right: self.x + self.w, bottom: self.y + self.h }
    }
    fn contains(&self, x: i32, y: i32) -> bool {
        x >= self.x && x < self.x + self.w && y >= self.y && y < self.y + self.h
    }
}

type Layout = (Vec<DISPLAYCONFIG_PATH_INFO>, Vec<DISPLAYCONFIG_MODE_INFO>);

fn layout() -> Result<Layout, String> {
    paths(QDC_ONLY_ACTIVE_PATHS)
}

fn paths(which: QUERY_DISPLAY_CONFIG_FLAGS) -> Result<Layout, String> {
    unsafe {
        let (mut np, mut nm) = (0u32, 0u32);
        let rc = GetDisplayConfigBufferSizes(which, &mut np, &mut nm);
        if rc != ERROR_SUCCESS {
            return Err(tf("Could not read the screens (code {code}).", &[("code", &rc.0.to_string())]));
        }
        let mut paths = vec![DISPLAYCONFIG_PATH_INFO::default(); np as usize];
        let mut modes = vec![DISPLAYCONFIG_MODE_INFO::default(); nm as usize];
        let rc = QueryDisplayConfig(which, &mut np, paths.as_mut_ptr(), &mut nm, modes.as_mut_ptr(), None);
        if rc != ERROR_SUCCESS {
            return Err(tf("Could not read the screens (code {code}).", &[("code", &rc.0.to_string())]));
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
        let name = if name.is_empty() { crate::i18n::t("Screen").into() } else { name };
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
    set_layout(to, false, SDC_APPLY | SDC_SAVE_TO_DATABASE)
}

/// The same, and stops using the screens that are not named.
pub fn arrange_only(to: &[(String, i32, i32)]) -> Result<(), String> {
    set_layout(to, true, SDC_APPLY | SDC_SAVE_TO_DATABASE)
}

fn set_layout(to: &[(String, i32, i32)], only: bool, how: SET_DISPLAY_CONFIG_FLAGS) -> Result<(), String> {
    let (all, mut modes) = layout()?;
    let (mut keep, mut changed) = (Vec::new(), false);
    for (path, screen) in all.iter().zip(describe_all(&all)) {
        let place = screen.and_then(|(id, _, i)| to.iter().find(|t| t.0 == id).map(|t| (t.1, t.2, i)));
        let Some((x, y, i)) = place else {
            if only {
                changed = true;
                continue;
            }
            return Ok(());
        };
        keep.push(*path);
        let Some(m) = modes.get_mut(i) else { continue };
        let pos = unsafe { &mut m.Anonymous.sourceMode.position };
        changed |= pos.x != x || pos.y != y;
        (pos.x, pos.y) = (x, y);
    }
    if !changed || keep.is_empty() {
        return Ok(());
    }
    let flags = how | SDC_USE_SUPPLIED_DISPLAY_CONFIG | SDC_ALLOW_CHANGES;
    match unsafe { SetDisplayConfig(Some(&keep), Some(&modes), flags) } {
        0 => Ok(()),
        rc => Err(tf("Windows refused the screen change (code {code}).", &[("code", &rc.to_string())])),
    }
}

/// Whether a screen is plugged in and on, even if Windows is not using it.
pub fn connected(id: &str) -> bool {
    let (model, place) = id.split_once('#').map_or((id, None), |(m, p)| (m, Some(p)));
    let Ok((all, _)) = paths(QDC_ALL_PATHS) else { return false };
    let mut seen = Vec::new();
    // Each screen is listed once for every way to feed it.
    all.iter().filter(|p| p.targetInfo.targetAvailable.as_bool()).any(|p| {
        let target = (p.targetInfo.adapterId.LowPart, p.targetInfo.id);
        if seen.contains(&target) {
            return false;
        }
        seen.push(target);
        describe(p).is_some_and(|d| d.0 == model && place.is_none_or(|p| p == d.1))
    })
}

/// Asks Windows to use every connected screen, for a TV that is plugged in but unused.
pub fn extend() {
    unsafe { SetDisplayConfig(None, None, SDC_APPLY | SDC_TOPOLOGY_EXTEND) };
}

// ---------- The picture on one screen ----------

fn path_of(id: &str) -> Option<DISPLAYCONFIG_PATH_INFO> {
    let (all, _) = layout().ok()?;
    let at = describe_all(&all).iter().position(|s| s.as_ref().is_some_and(|s| s.0 == id))?;
    all.get(at).copied()
}

/// The name the older display calls use, such as `\\\\.\\DISPLAY1`.
fn device_of(id: &str) -> Option<HSTRING> {
    let path = path_of(id)?;
    let mut s = DISPLAYCONFIG_SOURCE_DEVICE_NAME::default();
    s.header.r#type = DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME;
    s.header.size = size_of::<DISPLAYCONFIG_SOURCE_DEVICE_NAME>() as u32;
    s.header.adapterId = path.sourceInfo.adapterId;
    s.header.id = path.sourceInfo.id;
    (unsafe { DisplayConfigGetDeviceInfo(&mut s.header) } == 0).then(|| HSTRING::from(wide(&s.viewGdiDeviceName)))
}

fn read_mode(device: &HSTRING, which: ENUM_DISPLAY_SETTINGS_MODE) -> Option<DEVMODEW> {
    let mut d = DEVMODEW { dmSize: size_of::<DEVMODEW>() as u16, ..Default::default() };
    unsafe { EnumDisplaySettingsExW(device, which, &mut d, ENUM_DISPLAY_SETTINGS_FLAGS(0)) }.as_bool().then_some(d)
}

fn mode_of(d: &DEVMODEW) -> Mode {
    Mode { w: d.dmPelsWidth, h: d.dmPelsHeight, hz: d.dmDisplayFrequency }
}

pub fn mode(id: &str) -> Option<Mode> {
    read_mode(&device_of(id)?, ENUM_CURRENT_SETTINGS).map(|d| mode_of(&d))
}

/// What the screen can show, best first: only the usual sizes in the shape of its largest picture.
pub fn modes(id: &str) -> Vec<Mode> {
    let Some(device) = device_of(id) else { return Vec::new() };
    worth_showing((0..).map_while(|i| read_mode(&device, ENUM_DISPLAY_SETTINGS_MODE(i))).map(|d| mode_of(&d)).collect())
}

fn worth_showing(mut all: Vec<Mode>) -> Vec<Mode> {
    let Some(top) = all.iter().max_by_key(|m| m.w * m.h).copied() else { return all };
    let shape = |m: &Mode| m.w as f32 / m.h as f32;
    all.retain(|m| (m.h == top.h || [720, 1080, 1440, 2160].contains(&m.h)) && m.hz >= 50 && (shape(m) - shape(&top)).abs() < 0.02);
    all.sort_by_key(|m| std::cmp::Reverse((m.w, m.h, m.hz)));
    all.dedup();
    // 59 and 60, or 119 and 120, are two names for nearly the same thing.
    let twins = all.clone();
    all.retain(|m| !twins.contains(&Mode { hz: m.hz + 1, ..*m }));
    all
}

/// Until it is changed again. Windows does not keep it for the next time it starts.
pub fn set_mode(id: &str, to: Mode) -> Result<(), String> {
    let device = device_of(id).ok_or(t("The TV was not found."))?;
    let mut d = read_mode(&device, ENUM_CURRENT_SETTINGS).ok_or(t("Could not read the picture on the TV."))?;
    if mode_of(&d) == to {
        return Ok(());
    }
    (d.dmPelsWidth, d.dmPelsHeight, d.dmDisplayFrequency) = (to.w, to.h, to.hz);
    d.dmFields = DM_PELSWIDTH | DM_PELSHEIGHT | DM_DISPLAYFREQUENCY;
    let ok = unsafe {
        ChangeDisplaySettingsExW(&device, Some(&d), None, CDS_TEST, None) == DISP_CHANGE_SUCCESSFUL
            && ChangeDisplaySettingsExW(&device, Some(&d), None, CDS_TYPE(0), None) == DISP_CHANGE_SUCCESSFUL
    };
    ok.then_some(()).ok_or_else(|| tf("The TV did not accept {picture}.", &[("picture", &to.to_string())]))
}

/// Whether HDR is on. None when the screen has none.
pub fn hdr(id: &str) -> Option<bool> {
    let path = path_of(id)?;
    let mut c = DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO::default();
    c.header.r#type = DISPLAYCONFIG_DEVICE_INFO_GET_ADVANCED_COLOR_INFO;
    c.header.size = size_of::<DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO>() as u32;
    c.header.adapterId = path.targetInfo.adapterId;
    c.header.id = path.targetInfo.id;
    let read = unsafe { DisplayConfigGetDeviceInfo(&mut c.header) } == 0;
    let bits = unsafe { c.Anonymous.value };
    // The first bit: it can. The second: it is on.
    (read && bits & 1 != 0).then_some(bits & 2 != 0)
}

pub fn set_hdr(id: &str, on: bool) -> Result<(), String> {
    match hdr(id) {
        None => return Err(t("The TV has no HDR, or it is off in the TV's own menu.").into()),
        Some(now) if now == on => return Ok(()),
        _ => {}
    }
    let path = path_of(id).ok_or(t("The TV was not found."))?;
    let mut c = DISPLAYCONFIG_SET_ADVANCED_COLOR_STATE::default();
    c.header.r#type = DISPLAYCONFIG_DEVICE_INFO_SET_ADVANCED_COLOR_STATE;
    c.header.size = size_of::<DISPLAYCONFIG_SET_ADVANCED_COLOR_STATE>() as u32;
    c.header.adapterId = path.targetInfo.adapterId;
    c.header.id = path.targetInfo.id;
    c.Anonymous.value = on as u32;
    match unsafe { DisplayConfigSetDeviceInfo(&c.header) } {
        0 => Ok(()),
        rc => Err(tf("Windows refused to change HDR (code {code}).", &[("code", &rc.to_string())])),
    }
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

pub fn devices() -> windows::core::Result<IMMDeviceEnumerator> {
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
    read().map_err(|e| tf("Could not read the sound outputs: {error}", &[("error", &e.message())]))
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
                .map_err(|e| tf("Windows refused the sound change: {error}", &[("error", &e.message())]))?;
        }
    }
    Ok(())
}

fn loudness() -> Option<IAudioEndpointVolume> {
    unsafe { devices().ok()?.GetDefaultAudioEndpoint(eRender, eMultimedia).ok()?.Activate(CLSCTX_ALL, None).ok() }
}

fn percent(v: &IAudioEndpointVolume) -> Option<u8> {
    Some((unsafe { v.GetMasterVolumeLevelScalar() }.ok()? * 100.0).round() as u8)
}

/// How loud the current output is, in percent. Muted counts as 0.
pub fn volume() -> Option<u8> {
    let v = loudness()?;
    if unsafe { v.GetMute() }.is_ok_and(|m| m.as_bool()) { Some(0) } else { percent(&v) }
}

/// The next step of 5 up or down.
pub fn louder(now: u8, up: bool) -> u8 {
    if up { (now / 5 * 5 + 5).min(100) } else { now.saturating_sub(1) / 5 * 5 }
}

/// Turns the current output up or down one step. Up also brings back a muted sound.
pub fn turn_volume(up: bool) {
    let Some(v) = loudness() else { return };
    let Some(now) = percent(&v) else { return };
    unsafe {
        let _ = v.SetMasterVolumeLevelScalar(f32::from(louder(now, up)) / 100.0, std::ptr::null());
        if up {
            let _ = v.SetMute(false, std::ptr::null());
        }
    }
}

/// How loud the current output is, in percent, and whether it is muted.
pub fn loudness_now() -> Option<(u8, bool)> {
    let v = loudness()?;
    Some((percent(&v)?, unsafe { v.GetMute() }.is_ok_and(|m| m.as_bool())))
}

pub fn mute(on: bool) {
    if let Some(v) = loudness() {
        let _ = unsafe { v.SetMute(on, std::ptr::null()) };
    }
}

// ---------- Big Picture ----------

/// A window or a controller is standing in for the real one, to try things out: the PC is never
/// put to sleep or turned off then.
pub fn trying_out() -> bool {
    std::env::var_os("TV_MODE_TEST_WINDOW").is_some()
}

/// The full path of a running program.
pub fn process_path(pid: u32) -> Option<String> {
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buf = [0u16; 512];
        let mut n = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut n);
        let _ = CloseHandle(h);
        ok.ok()?;
        Some(String::from_utf16_lossy(&buf[..n as usize]))
    }
}

fn process_name(pid: u32) -> Option<String> {
    process_path(pid)?.rsplit('\\').next().map(str::to_lowercase)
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

pub fn minimize(h: HWND) {
    unsafe {
        let _ = ShowWindowAsync(h, SW_MINIMIZE);
    }
}

pub fn in_front(h: HWND) -> bool {
    unsafe { GetForegroundWindow() == h }
}

pub fn bring_back(h: HWND) {
    unsafe {
        if minimized(h) {
            let _ = ShowWindowAsync(h, SW_RESTORE);
        }
        may_take_the_front();
        let _ = SetForegroundWindow(h);
    }
}

/// Windows lets a program bring a window to the front only if it had the last input. An empty
/// mouse event counts and moves nothing.
pub fn may_take_the_front() {
    unsafe {
        let nudge = INPUT { r#type: INPUT_MOUSE, ..Default::default() };
        SendInput(&[nudge], size_of::<INPUT>() as i32);
        let _ = AllowSetForegroundWindow(u32::MAX);
    }
}

// ---------- The end ----------

/// Only says what it would do while trying things out.
fn for_real(what: &str) -> bool {
    if trying_out() {
        eprintln!("trying out: {what}");
    }
    !trying_out()
}

pub fn sleep() {
    if for_real("sleep") {
        std::thread::spawn(|| unsafe { SetSuspendState(false, false, false) });
    }
}

/// As Turn off in the Start menu: a program with something unsaved can still ask.
pub fn turn_off() {
    if for_real("turn off") {
        let _ = std::process::Command::new("shutdown.exe").args(["/s", "/t", "0"]).creation_flags(0x0800_0000).spawn();
    }
}

/// The time, as Windows writes it, without seconds.
pub fn clock() -> String {
    let mut buf = [0u16; 32];
    let n = unsafe { GetTimeFormatEx(PCWSTR::null(), TIME_NOSECONDS, None, PCWSTR::null(), Some(&mut buf)) };
    String::from_utf16_lossy(&buf[..(n.max(1) - 1) as usize])
}

pub fn open_big_picture() {
    if !for_real("open Big Picture") {
        return;
    }
    unsafe { ShellExecuteW(None, w!("open"), w!("steam://open/bigpicture"), None, None, SW_SHOWNORMAL) };
}

pub fn close_big_picture() {
    if !for_real("close Big Picture") {
        return;
    }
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
        Err(tf("Could not change the sign-in setting (code {code}).", &[("code", &rc.0.to_string())]))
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
    fn only_the_useful_pictures_are_offered() {
        let m = |w, h, hz| Mode { w, h, hz };
        let all = vec![m(800, 600, 60), m(1920, 1080, 59), m(1920, 1080, 60), m(1920, 1080, 60), m(3840, 2160, 60), m(3840, 2160, 119), m(3840, 2160, 120), m(1920, 1200, 60), m(1920, 1080, 24), m(1600, 900, 60)];
        assert_eq!(worth_showing(all), [m(3840, 2160, 120), m(3840, 2160, 60), m(1920, 1080, 60)]);
        assert!(worth_showing(Vec::new()).is_empty());
    }

    /// Asks Windows whether it would accept the change. Nothing on the screens changes.
    #[test]
    fn the_volume_goes_in_steps_of_five() {
        assert_eq!([0, 3, 60, 62, 96, 100].map(|v| louder(v, true)), [5, 5, 65, 65, 100, 100]);
        assert_eq!([0, 3, 60, 62, 96, 100].map(|v| louder(v, false)), [0, 0, 55, 60, 95, 95]);
    }

    /// Writes back the volume that is already there, so nothing changes.
    #[test]
    #[ignore = "needs a sound output"]
    fn windows_accepts_a_volume() {
        init_com();
        let v = loudness().unwrap();
        unsafe {
            let now = v.GetMasterVolumeLevelScalar().unwrap();
            v.SetMasterVolumeLevelScalar(now, std::ptr::null()).unwrap();
            v.SetMute(v.GetMute().unwrap().as_bool(), std::ptr::null()).unwrap();
            assert!((v.GetMasterVolumeLevelScalar().unwrap() - now).abs() < 0.005);
        }
    }

    #[test]
    #[ignore = "needs two screens"]
    fn windows_accepts_using_one_screen_fewer() {
        let all = screens().unwrap();
        assert!(all.len() > 1, "{all:?}");
        assert!(all.iter().all(|s| connected(&s.id)) && !connected("NOPE"));
        for s in &all {
            println!("{} {:?} hdr {:?} {:?}", s.name, mode(&s.id), hdr(&s.id), modes(&s.id));
            set_layout(&[(s.id.clone(), 0, 0)], true, SDC_VALIDATE).unwrap();
        }
    }

    #[test]
    #[ignore = "needs two screens"]
    fn windows_accepts_another_main_screen() {
        let all = screens().unwrap();
        assert!(all.len() > 1, "{all:?}");
        for s in &all {
            set_layout(&with_main(&all, &s.id).unwrap(), false, SDC_VALIDATE).unwrap();
        }
        assert_eq!(screens().unwrap(), all);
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
