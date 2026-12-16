//! Update hint. `reticle.exe --check-update` is a short-lived helper process: it asks GitHub for
//! the latest release and, if that is newer than this build, posts the version to the running
//! background process. The background process itself never touches the network, so WinHTTP and
//! TLS never get loaded into its memory.

use std::ffi::c_void;

use windows::Win32::Networking::WinHttp::{
    WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, WINHTTP_FLAG_SECURE, WINHTTP_QUERY_FLAG_NUMBER, WINHTTP_QUERY_STATUS_CODE,
    WinHttpCloseHandle, WinHttpConnect, WinHttpOpen, WinHttpOpenRequest, WinHttpQueryHeaders, WinHttpReadData,
    WinHttpReceiveResponse, WinHttpSendRequest, WinHttpSetTimeouts,
};
use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{FindWindowW, PostMessageW};
use windows::core::{PCWSTR, w};

use crate::app::{CONTROL_CLASS, WM_UPDATE_FOUND};

/// Page opened by the tray menu.
pub const RELEASES_URL: &str = "https://github.com/7danee/reticle/releases/latest";

const MAX_BODY: usize = 256 * 1024;
const TIMEOUT_MS: i32 = 10_000;

/// "v0.8.0" or "0.8.0" as (major, minor, patch). Anything else is rejected, including
/// pre-release suffixes such as "0.8.0-beta" (they are never offered as an update).
pub fn parse_version(text: &str) -> Option<(u32, u32, u32)> {
    let text = text.trim();
    let text = text.strip_prefix(['v', 'V']).unwrap_or(text);
    let mut parts = text.split('.');
    let mut next = || {
        let part = parts.next()?;
        (!part.is_empty() && part.len() <= 6 && part.bytes().all(|b| b.is_ascii_digit())).then(|| part.parse().ok())?
    };
    let version = (next()?, next()?, next()?);
    parts.next().is_none().then_some(version)
}

/// True if `latest` is strictly newer than `current`.
pub fn is_newer(latest: (u32, u32, u32), current: (u32, u32, u32)) -> bool {
    latest > current
}

/// Version in one window-message value: major << 16 | minor << 8 | patch, each part capped at 255.
pub fn pack(version: (u32, u32, u32)) -> usize {
    let c = |n: u32| n.min(255) as usize;
    c(version.0) << 16 | c(version.1) << 8 | c(version.2)
}

pub fn unpack(value: usize) -> (u32, u32, u32) {
    (((value >> 16) & 255) as u32, ((value >> 8) & 255) as u32, (value & 255) as u32)
}

/// Entry of `--check-update`. Always 0: failures are silent, there is nothing to show.
pub fn run_check() -> i32 {
    let Some(body) = fetch_latest() else { return 0 };
    let Some(latest) = tag_of(&body).and_then(|t| parse_version(&t)) else { return 0 };
    let Some(current) = parse_version(env!("CARGO_PKG_VERSION")) else { return 0 };
    if is_newer(latest, current)
        && let Ok(hwnd) = unsafe { FindWindowW(CONTROL_CLASS, PCWSTR::null()) }
    {
        unsafe {
            let _ = PostMessageW(Some(hwnd), WM_UPDATE_FOUND, WPARAM(pack(latest)), LPARAM(0));
        }
    }
    0
}

fn tag_of(body: &[u8]) -> Option<String> {
    let json: serde_json::Value = serde_json::from_slice(body).ok()?;
    Some(json.get("tag_name")?.as_str()?.to_string())
}

/// Closes a WinHTTP handle on drop.
struct Handle(*mut c_void);

impl Handle {
    fn new(raw: *mut c_void) -> Option<Self> {
        (!raw.is_null()).then_some(Self(raw))
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        unsafe {
            let _ = WinHttpCloseHandle(self.0);
        }
    }
}

/// Body of the latest-release response (status 200 only), at most `MAX_BODY` bytes.
fn fetch_latest() -> Option<Vec<u8>> {
    unsafe {
        let session = Handle::new(WinHttpOpen(
            w!("reticle-update-check"),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            PCWSTR::null(),
            PCWSTR::null(),
            0,
        ))?;
        WinHttpSetTimeouts(session.0, TIMEOUT_MS, TIMEOUT_MS, TIMEOUT_MS, TIMEOUT_MS).ok()?;
        let connection = Handle::new(WinHttpConnect(session.0, w!("api.github.com"), 443, 0))?;
        let request = Handle::new(WinHttpOpenRequest(
            connection.0,
            w!("GET"),
            w!("/repos/7danee/reticle/releases/latest"),
            PCWSTR::null(),
            PCWSTR::null(),
            std::ptr::null(),
            WINHTTP_FLAG_SECURE,
        ))?;
        let headers: Vec<u16> = "Accept: application/vnd.github+json".encode_utf16().collect();
        WinHttpSendRequest(request.0, Some(&headers), None, 0, 0, 0).ok()?;
        WinHttpReceiveResponse(request.0, std::ptr::null_mut()).ok()?;

        let mut status = 0u32;
        let mut len = size_of::<u32>() as u32;
        WinHttpQueryHeaders(
            request.0,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            PCWSTR::null(),
            Some(&mut status as *mut u32 as *mut c_void),
            &mut len,
            std::ptr::null_mut(),
        )
        .ok()?;
        if status != 200 {
            return None;
        }

        let mut body = Vec::new();
        let mut chunk = [0u8; 8192];
        loop {
            let mut read = 0u32;
            WinHttpReadData(request.0, chunk.as_mut_ptr() as *mut c_void, chunk.len() as u32, &mut read).ok()?;
            if read == 0 {
                break;
            }
            body.extend_from_slice(&chunk[..read as usize]);
            if body.len() > MAX_BODY {
                return None;
            }
        }
        Some(body)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_versions() {
        assert_eq!(parse_version("v0.8.0"), Some((0, 8, 0)));
        assert_eq!(parse_version("0.8.0"), Some((0, 8, 0)));
        assert_eq!(parse_version(" 1.12.3 "), Some((1, 12, 3)));
        for bad in ["", "v", "0.8", "0.8.0.1", "0.8.0-beta", "a.b.c", "0..1", "v0.8.x", "-1.0.0"] {
            assert_eq!(parse_version(bad), None, "{bad}");
        }
    }

    #[test]
    fn newer_only_when_strictly_greater() {
        assert!(is_newer((0, 8, 0), (0, 7, 0)));
        assert!(is_newer((0, 7, 1), (0, 7, 0)));
        assert!(is_newer((1, 0, 0), (0, 99, 99)));
        assert!(!is_newer((0, 7, 0), (0, 7, 0)));
        assert!(!is_newer((0, 6, 9), (0, 7, 0)));
    }

    #[test]
    fn pack_roundtrip_and_clamp() {
        assert_eq!(unpack(pack((0, 8, 0))), (0, 8, 0));
        assert_eq!(unpack(pack((1, 20, 255))), (1, 20, 255));
        assert_eq!(unpack(pack((1000, 2, 3))), (255, 2, 3));
    }

    #[test]
    fn reads_tag_name() {
        assert_eq!(tag_of(br#"{"tag_name":"v0.8.0","x":1}"#).as_deref(), Some("v0.8.0"));
        assert_eq!(tag_of(b"not json"), None);
        assert_eq!(tag_of(br#"{"message":"rate limit"}"#), None);
    }
}
