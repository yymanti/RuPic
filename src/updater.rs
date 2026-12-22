//! GitHub Releases 自动检查更新模块（基于 Windows WinHTTP，自动继承系统代理）

use std::thread;
use std::time::Duration;

use crossbeam_channel::Sender;

const REPO_API_PATH: &str = "/repos/yymanti/RuPic/releases/latest";
const RELEASES_PAGE_URL: &str = "https://github.com/yymanti/RuPic/releases/latest";

#[derive(Debug, Clone)]
pub struct UpdateInfo {
    pub version: String,
    pub url: String,
    pub notes: String,
}

#[allow(dead_code)]
#[derive(Debug, Clone)]
pub enum UpdateCheckResult {
    Available(UpdateInfo),
    UpToDate,
    Failed(String),
}

pub fn current_version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

fn parse_semver(s: &str) -> Option<(u32, u32, u32)> {
    let cleaned = s.trim().trim_start_matches(['v', 'V']);
    let mut parts = cleaned.split(['.', '-', '+']);
    let major = parts.next()?.parse().ok()?;
    let minor = parts.next().unwrap_or("0").parse().ok()?;
    let patch = parts.next().unwrap_or("0").parse().ok()?;
    Some((major, minor, patch))
}

pub fn is_newer_version(latest: &str, current: &str) -> bool {
    match (parse_semver(latest), parse_semver(current)) {
        (Some(l), Some(c)) => l > c,
        _ => false,
    }
}

/// 从 GitHub Release JSON 中提取字符串字段（支持基本转义）
fn extract_json_string(json: &str, key: &str) -> Option<String> {
    let needle = format!("\"{key}\"");
    let mut pos = 0;
    while let Some(idx) = json[pos..].find(&needle) {
        let after_key = pos + idx + needle.len();
        let rest = json[after_key..].trim_start();
        if let Some(after_colon) = rest.strip_prefix(':') {
            let val_start = after_colon.trim_start();
            if let Some(mut chars) = val_start.strip_prefix('"').map(|s| s.chars()) {
                let mut out = String::new();
                while let Some(ch) = chars.next() {
                    match ch {
                        '\\' => match chars.next() {
                            Some('n') => out.push('\n'),
                            Some('r') => {}
                            Some('t') => out.push('\t'),
                            Some('"') => out.push('"'),
                            Some('\\') => out.push('\\'),
                            Some('/') => out.push('/'),
                            Some(other) => out.push(other),
                            None => break,
                        },
                        '"' => return Some(out),
                        other => out.push(other),
                    }
                }
            }
            return None;
        }
        pos = after_key;
    }
    None
}

pub fn parse_release_json(json: &str, current: &str) -> UpdateCheckResult {
    if json == "__NO_RELEASE__" {
        return UpdateCheckResult::UpToDate;
    }
    let Some(tag) = extract_json_string(json, "tag_name") else {
        return UpdateCheckResult::Failed("Invalid response".to_owned());
    };
    if !is_newer_version(&tag, current) {
        return UpdateCheckResult::UpToDate;
    }
    let url = extract_json_string(json, "html_url")
        .unwrap_or_else(|| RELEASES_PAGE_URL.to_owned());
    let raw_notes = extract_json_string(json, "body").unwrap_or_default();
    let notes = raw_notes
        .lines()
        .map(|l| l.trim())
        .filter(|l| !l.is_empty())
        .take(5)
        .collect::<Vec<_>>()
        .join("\n");
    UpdateCheckResult::Available(UpdateInfo {
        version: tag,
        url,
        notes,
    })
}

#[cfg(target_os = "windows")]
fn fetch_latest_release_json() -> Result<String, String> {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use std::ptr;

    type HInternet = *mut core::ffi::c_void;

    const WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY: u32 = 4;
    const WINHTTP_FLAG_SECURE: u32 = 0x0080_0000;
    const INTERNET_DEFAULT_HTTPS_PORT: u16 = 443;

    #[link(name = "winhttp")]
    extern "system" {
        fn WinHttpOpen(
            psz_agent_w: *const u16,
            dw_access_type: u32,
            psz_proxy_w: *const u16,
            psz_proxy_bypass_w: *const u16,
            dw_flags: u32,
        ) -> HInternet;
        fn WinHttpConnect(
            h_session: HInternet,
            pswz_server_name: *const u16,
            n_server_port: u16,
            dw_reserved: u32,
        ) -> HInternet;
        fn WinHttpOpenRequest(
            h_connect: HInternet,
            pwsz_verb: *const u16,
            pwsz_object_name: *const u16,
            pwsz_version: *const u16,
            pwsz_referrer: *const u16,
            ppwsz_accept_types: *const *const u16,
            dw_flags: u32,
        ) -> HInternet;
        fn WinHttpSendRequest(
            h_request: HInternet,
            lpsz_headers: *const u16,
            dw_headers_length: u32,
            lp_optional: *mut core::ffi::c_void,
            dw_optional_length: u32,
            dw_total_length: u32,
            dw_context: usize,
        ) -> i32;
        fn WinHttpReceiveResponse(
            h_request: HInternet,
            lp_reserved: *mut core::ffi::c_void,
        ) -> i32;
        fn WinHttpQueryDataAvailable(
            h_request: HInternet,
            lpdw_number_of_bytes_available: *mut u32,
        ) -> i32;
        fn WinHttpReadData(
            h_request: HInternet,
            lp_buffer: *mut core::ffi::c_void,
            dw_number_of_bytes_to_read: u32,
            lpdw_number_of_bytes_read: *mut u32,
        ) -> i32;
        fn WinHttpCloseHandle(h_internet: HInternet) -> i32;
        fn WinHttpSetTimeouts(
            h_internet: HInternet,
            n_resolve_timeout: i32,
            n_connect_timeout: i32,
            n_send_timeout: i32,
            n_receive_timeout: i32,
        ) -> i32;
    }

    struct HandleGuard(HInternet);
    impl Drop for HandleGuard {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe {
                    WinHttpCloseHandle(self.0);
                }
            }
        }
    }

    fn to_wide(s: &str) -> Vec<u16> {
        OsStr::new(s)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect()
    }

    let agent = to_wide("RuPic-Updater/1.0");
    let session = unsafe {
        WinHttpOpen(
            agent.as_ptr(),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            ptr::null(),
            ptr::null(),
            0,
        )
    };
    if session.is_null() {
        return Err("WinHttpOpen failed".to_owned());
    }
    let _session_guard = HandleGuard(session);
    unsafe {
        WinHttpSetTimeouts(session, 5000, 5000, 5000, 8000);
    }

    let host = to_wide("api.github.com");
    let connect = unsafe { WinHttpConnect(session, host.as_ptr(), INTERNET_DEFAULT_HTTPS_PORT, 0) };
    if connect.is_null() {
        return Err("WinHttpConnect failed".to_owned());
    }
    let _connect_guard = HandleGuard(connect);

    let verb = to_wide("GET");
    let path = to_wide(REPO_API_PATH);
    let request = unsafe {
        WinHttpOpenRequest(
            connect,
            verb.as_ptr(),
            path.as_ptr(),
            ptr::null(),
            ptr::null(),
            ptr::null(),
            WINHTTP_FLAG_SECURE,
        )
    };
    if request.is_null() {
        return Err("WinHttpOpenRequest failed".to_owned());
    }
    let _req_guard = HandleGuard(request);

    let headers = to_wide("User-Agent: RuPic-Updater/1.0\r\nAccept: application/vnd.github+json\r\n");
    let sent = unsafe {
        WinHttpSendRequest(
            request,
            headers.as_ptr(),
            u32::MAX,
            ptr::null_mut(),
            0,
            0,
            0,
        )
    };
    if sent == 0 {
        return Err("Network request failed".to_owned());
    }
    if unsafe { WinHttpReceiveResponse(request, ptr::null_mut()) } == 0 {
        return Err("Failed to receive response".to_owned());
    }

    #[link(name = "winhttp")]
    extern "system" {
        fn WinHttpQueryHeaders(
            h_request: HInternet,
            dw_info_level: u32,
            pwsz_name: *const u16,
            lp_buffer: *mut core::ffi::c_void,
            lpdw_buffer_length: *mut u32,
            lpdw_index: *mut u32,
        ) -> i32;
    }
    const WINHTTP_QUERY_STATUS_CODE: u32 = 19;
    const WINHTTP_QUERY_FLAG_NUMBER: u32 = 0x2000_0000;
    let mut status_code: u32 = 0;
    let mut size: u32 = std::mem::size_of::<u32>() as u32;
    let _ = unsafe {
        WinHttpQueryHeaders(
            request,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            ptr::null(),
            (&mut status_code as *mut u32).cast(),
            &mut size,
            ptr::null_mut(),
        )
    };
    if status_code == 404 {
        return Ok("__NO_RELEASE__".to_owned());
    }
    if status_code == 403 {
        return Err(
            crate::i18n::t("GitHub API 请求受限，请稍后再试", "GitHub API rate-limited, try later")
                .to_owned(),
        );
    }
    if status_code != 0 && !(200..300).contains(&status_code) {
        return Err(format!("HTTP {status_code}"));
    }

    let mut body = Vec::new();
    loop {
        let mut avail: u32 = 0;
        if unsafe { WinHttpQueryDataAvailable(request, &mut avail) } == 0 || avail == 0 {
            break;
        }
        let mut chunk = vec![0u8; avail as usize];
        let mut read: u32 = 0;
        if unsafe {
            WinHttpReadData(
                request,
                chunk.as_mut_ptr().cast(),
                avail,
                &mut read,
            )
        } == 0
            || read == 0
        {
            break;
        }
        body.extend_from_slice(&chunk[..read as usize]);
        if body.len() > 1024 * 1024 {
            break;
        }
    }

    String::from_utf8(body).map_err(|e| format!("UTF-8 decode error: {e}"))
}

#[cfg(not(target_os = "windows"))]
fn fetch_latest_release_json() -> Result<String, String> {
    Err("Not supported on this platform".to_owned())
}

pub fn spawn_check_update(tx: Sender<UpdateCheckResult>, delay_secs: u64) {
    thread::spawn(move || {
        if delay_secs > 0 {
            thread::sleep(Duration::from_secs(delay_secs));
        }
        let result = match fetch_latest_release_json() {
            Ok(json) => parse_release_json(&json, current_version()),
            Err(e) => UpdateCheckResult::Failed(e),
        };
        let _ = tx.send(result);
    });
}

pub fn open_url_in_browser(url: &str) {
    #[cfg(target_os = "windows")]
    {
        let _ = std::process::Command::new("explorer.exe").arg(url).spawn();
    }
    #[cfg(not(target_os = "windows"))]
    let _ = url;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_is_newer_version() {
        assert!(is_newer_version("v0.2.0", "0.1.0"));
        assert!(is_newer_version("1.0.0", "0.9.9"));
        assert!(!is_newer_version("v0.1.0", "0.1.0"));
        assert!(!is_newer_version("v0.0.9", "0.1.0"));
    }

    #[test]
    fn test_parse_release_json() {
        let sample = r#"{"tag_name":"v0.2.0","html_url":"https://github.com/yymanti/RuPic/releases/tag/v0.2.0","body":"- Feature A\r\n- Fix B"}"#;
        match parse_release_json(sample, "0.1.0") {
            UpdateCheckResult::Available(info) => {
                assert_eq!(info.version, "v0.2.0");
                assert!(info.notes.contains("Feature A"));
            }
            other => panic!("expected Available, got {other:?}"),
        }
        assert!(matches!(
            parse_release_json(sample, "0.2.0"),
            UpdateCheckResult::UpToDate
        ));
        assert!(matches!(
            parse_release_json("__NO_RELEASE__", "0.1.0"),
            UpdateCheckResult::UpToDate
        ));
    }
}
