//! Finds a newer release on GitHub and installs it with that release's own `Install.ps1`.
use crate::i18n::{t, tf};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use windows::Win32::Networking::WinHttp::*;
use windows::Win32::Security::Cryptography::{BCRYPT_SHA256_ALG_HANDLE, BCryptHash};
use windows::core::{PCWSTR, w};

const LATEST: &str = "https://api.github.com/repos/noti0nS/tv-mode/releases/latest";
const ZIP: &str = "TV-Mode-windows-x64.zip";
const NO_WINDOW: u32 = 0x0800_0000;
const BREAKAWAY: u32 = 0x0100_0000;

#[derive(Clone, Debug, PartialEq)]
pub struct Release {
    pub version: String,
    zip: String,
    sum: String,
}

/// Where the search for a newer Bigger Picture stands.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Update {
    #[default]
    Unknown,
    Checking,
    Current,
    New(Release),
    /// Downloading and unpacking this version.
    Getting(String),
    Failed(String, Option<Release>),
}

impl Release {
    /// For snapshots of the window.
    pub fn example(version: &str) -> Self {
        Self { version: version.into(), zip: String::new(), sum: String::new() }
    }
}

pub fn current() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

/// Only a copy from the release can replace itself; one built from source is updated with git.
pub fn installable() -> bool {
    std::env::current_exe().is_ok_and(|e| e.file_name().is_some_and(|n| n.eq_ignore_ascii_case("TV Mode.exe")))
}

/// The latest release, when it is newer than this copy.
pub fn check() -> Result<Option<Release>, String> {
    // A local stand-in for GitHub, for trying this out.
    let url = std::env::var("TV_MODE_UPDATE_URL").unwrap_or_else(|_| LATEST.into());
    let body = get(&url).map_err(|e| tf("Could not reach GitHub: {error}", &[("error", &e)]))?;
    let json: serde_json::Value = serde_json::from_slice(&body).map_err(|_| t("GitHub sent something unreadable.").to_string())?;
    let tag = json["tag_name"].as_str().unwrap_or_default();
    let asset = |name: &str| {
        json["assets"].as_array()?.iter().find(|a| a["name"] == name)?["browser_download_url"].as_str().map(String::from)
    };
    let (Some(zip), Some(sum)) = (asset(ZIP), asset(&format!("{ZIP}.sha256"))) else { return Ok(None) };
    let version = tag.trim_start_matches('v').to_string();
    Ok(newer(&version, current()).then_some(Release { version, zip, sum }))
}

fn parts(v: &str) -> Option<(u32, u32, u32)> {
    let mut it = v.split('.').map(|p| p.parse::<u32>().ok());
    Some((it.next()??, it.next()??, it.next().flatten().unwrap_or(0)))
}

fn newer(theirs: &str, ours: &str) -> bool {
    matches!((parts(theirs), parts(ours)), (Some(a), Some(b)) if a > b)
}

fn folder() -> PathBuf {
    std::env::temp_dir().join("tv-mode-update")
}

/// Downloads the release, checks it against its published SHA-256 and unpacks it.
/// Returns the unpacked folder, which holds `Install.ps1`.
pub fn fetch(r: &Release) -> Result<PathBuf, String> {
    let zip = get(&r.zip).map_err(|e| tf("The download failed: {error}", &[("error", &e)]))?;
    let sum = get(&r.sum).map_err(|e| tf("The download failed: {error}", &[("error", &e)]))?;
    let want = String::from_utf8_lossy(&sum).split_whitespace().next().unwrap_or_default().to_lowercase();
    if want.len() != 64 || sha256(&zip)? != want {
        return Err(t("The download does not match its checksum, so it was not installed.").into());
    }
    let dir = folder();
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).map_err(|e| tf("Could not make {folder}: {error}", &[("folder", &dir.display().to_string()), ("error", &e.to_string())]))?;
    let file = dir.join(ZIP);
    std::fs::write(&file, &zip).map_err(|e| tf("Could not save the download: {error}", &[("error", &e.to_string())]))?;
    let command = format!(
        "try {{ Add-Type -AssemblyName System.IO.Compression.FileSystem; [IO.Compression.ZipFile]::ExtractToDirectory('{}', '{}') }} catch {{ [Console]::Out.Write($_.Exception.Message); exit 1 }}",
        quote(&file),
        quote(&dir)
    );
    let out = std::process::Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-Command", &command])
        // Opened from PowerShell 7, its module path would make Windows PowerShell load the wrong modules.
        .env_remove("PSModulePath")
        .creation_flags(NO_WINDOW)
        .output()
        .map_err(|e| tf("Could not unpack the download: {error}", &[("error", &e.to_string())]))?;
    if !out.status.success() {
        return Err(tf("Could not unpack the download: {error}", &[("error", String::from_utf8_lossy(&out.stdout).trim())]));
    }
    let pkg = dir.join(ZIP.trim_end_matches(".zip"));
    if !pkg.join("Install.ps1").exists() || !pkg.join("TV Mode.exe").exists() {
        return Err(t("The download is not a Bigger Picture package.").into());
    }
    Ok(pkg)
}

/// Starts the installer, which waits for this copy to quit, replaces it and opens the new one.
/// `hidden` opens it in the notification area only. If the install fails, this copy opens again.
pub fn install(pkg: &Path, hidden: bool) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let here = exe.parent().ok_or(t("Bigger Picture's folder was not found."))?;
    let log = folder().join("install.log");
    let args = if hidden { " -ArgumentList '--background'" } else { "" };
    let command = format!(
        "'Waiting for Bigger Picture to close' | Out-File '{log}'; Wait-Process -Id {pid} -Timeout 60 -ErrorAction SilentlyContinue; \
         try {{ & '{script}' -Folder '{here}' -NoPrompt -NoSteamLayout -NoShortcut -NoStart *>> '{log}' }} \
         catch {{ $_.Exception.Message | Out-File -Append '{log}' }}; \
         Start-Process -FilePath '{exe}' -WorkingDirectory '{here}'{args}",
        pid = std::process::id(),
        script = quote(&pkg.join("Install.ps1")),
        here = quote(here),
        log = quote(&log),
        exe = quote(&exe),
    );
    let start = |flags| {
        std::process::Command::new("powershell.exe")
            .args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-Command", &command])
            // Opened from PowerShell 7, its module path would make Windows PowerShell load the wrong modules.
            .env_remove("PSModulePath")
            .creation_flags(flags)
            .spawn()
    };
    // Out of any job Bigger Picture was started in, which could end the installer together with Bigger Picture.
    let started = start(NO_WINDOW | BREAKAWAY).or_else(|_| start(NO_WINDOW));
    started.map(|_| ()).map_err(|e| tf("Could not start the installer: {error}", &[("error", &e.to_string())]))
}

fn quote(p: &Path) -> String {
    p.display().to_string().replace('\'', "''")
}

fn sha256(data: &[u8]) -> Result<String, String> {
    let mut out = [0u8; 32];
    let st = unsafe { BCryptHash(BCRYPT_SHA256_ALG_HANDLE, None, data, &mut out) };
    if st.is_err() {
        return Err(t("Could not check the download.").into());
    }
    Ok(out.iter().map(|b| format!("{b:02x}")).collect())
}

/// Closes a WinHTTP handle when dropped.
struct H(*mut core::ffi::c_void);
impl Drop for H {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                let _ = WinHttpCloseHandle(self.0);
            }
        }
    }
}

fn open(h: *mut core::ffi::c_void) -> Result<H, String> {
    if h.is_null() { Err(windows::core::Error::from_thread().message()) } else { Ok(H(h)) }
}

/// A GET through Windows' own HTTP stack, so the system proxy and certificates apply.
/// Redirects, such as GitHub's to its download servers, are followed.
fn get(url: &str) -> Result<Vec<u8>, String> {
    let wide: Vec<u16> = url.encode_utf16().collect();
    let mut c = URL_COMPONENTS {
        dwStructSize: size_of::<URL_COMPONENTS>() as u32,
        dwHostNameLength: u32::MAX,
        dwUrlPathLength: u32::MAX,
        dwExtraInfoLength: u32::MAX,
        ..Default::default()
    };
    unsafe { WinHttpCrackUrl(&wide, 0, &mut c) }.map_err(|_| tf("Not a web address: {url}", &[("url", url)]))?;
    let piece = |p: windows::core::PWSTR, n: u32| -> Vec<u16> {
        if p.is_null() { Vec::new() } else { unsafe { std::slice::from_raw_parts(p.0, n as usize) }.to_vec() }
    };
    let mut host = piece(c.lpszHostName, c.dwHostNameLength);
    host.push(0);
    let mut path = piece(c.lpszUrlPath, c.dwUrlPathLength);
    path.extend(piece(c.lpszExtraInfo, c.dwExtraInfoLength));
    path.push(0);
    unsafe {
        let session = open(WinHttpOpen(w!("TV-Mode-updater"), WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, PCWSTR::null(), PCWSTR::null(), 0))?;
        let _ = WinHttpSetTimeouts(session.0, 10_000, 10_000, 15_000, 30_000);
        let conn = open(WinHttpConnect(session.0, PCWSTR(host.as_ptr()), c.nPort, 0))?;
        let secure = if c.nScheme == WINHTTP_INTERNET_SCHEME_HTTPS { WINHTTP_FLAG_SECURE } else { Default::default() };
        let req = open(WinHttpOpenRequest(conn.0, w!("GET"), PCWSTR(path.as_ptr()), PCWSTR::null(), PCWSTR::null(), std::ptr::null(), secure))?;
        let headers: Vec<u16> = "Accept: application/vnd.github+json, */*\r\n".encode_utf16().collect();
        WinHttpSendRequest(req.0, Some(&headers), None, 0, 0, 0).map_err(|e| e.message())?;
        WinHttpReceiveResponse(req.0, std::ptr::null_mut()).map_err(|e| e.message())?;
        let mut status = 0u32;
        let mut size = 4u32;
        WinHttpQueryHeaders(
            req.0,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            PCWSTR::null(),
            Some(&mut status as *mut u32 as *mut _),
            &mut size,
            std::ptr::null_mut(),
        )
        .map_err(|e| e.message())?;
        if status != 200 {
            return Err(tf("the server answered {status}", &[("status", &status.to_string())]));
        }
        let mut body = Vec::new();
        let mut buf = vec![0u8; 64 * 1024];
        loop {
            let mut read = 0u32;
            WinHttpReadData(req.0, buf.as_mut_ptr() as *mut _, buf.len() as u32, &mut read).map_err(|e| e.message())?;
            if read == 0 {
                break;
            }
            body.extend_from_slice(&buf[..read as usize]);
        }
        Ok(body)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_higher_version_counts() {
        assert!(newer("0.3.0", "0.2.0"));
        assert!(newer("1.0", "0.9.9"));
        assert!(newer("0.10.0", "0.9.0"));
        assert!(!newer("0.2.0", "0.2.0"));
        assert!(!newer("0.1.5", "0.2.0"));
        assert!(!newer("nightly", "0.2.0"));
    }

    #[test]
    fn the_checksum_is_sha256() {
        assert_eq!(sha256(b"abc").unwrap(), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
    }
}
