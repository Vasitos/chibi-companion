//! Ultra-lightweight HTTPS client abstraction:
//! - Windows: Native OS WinHTTP (TLS 1.3, zero external TLS crates, honors system proxy & certs).
//! - macOS & Linux: `ureq` with pure-Rust `rustls` + `webpki-roots`.

use std::sync::atomic::AtomicBool;

#[cfg(target_os = "windows")]
mod imp {
    use std::ffi::c_void;
    use std::sync::atomic::{AtomicBool, Ordering};
    use windows::core::PCWSTR;
    use windows::Win32::Networking::WinHttp::{
        WinHttpCloseHandle, WinHttpConnect, WinHttpOpen, WinHttpOpenRequest, WinHttpQueryHeaders,
        WinHttpReadData, WinHttpReceiveResponse, WinHttpSendRequest, WinHttpSetTimeouts,
        WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, WINHTTP_FLAG_SECURE, WINHTTP_QUERY_FLAG_NUMBER,
        WINHTTP_QUERY_STATUS_CODE,
    };

    fn to_wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn parse_https_parts(url: &str) -> Option<(String, u16, String)> {
        let rest = url.strip_prefix("https://").or_else(|| url.strip_prefix("HTTPS://"))?;
        let (host_port, path) = match rest.find('/') {
            Some(i) => (&rest[..i], &rest[i..]),
            None => (rest, "/"),
        };
        let (host, port) = match host_port.rsplit_once(':') {
            Some((h, p)) => (h.to_string(), p.parse::<u16>().unwrap_or(443)),
            None => (host_port.to_string(), 443),
        };
        if host.is_empty() {
            return None;
        }
        Some((host, port, path.to_string()))
    }

    struct HInternet(*mut c_void);
    impl Drop for HInternet {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe {
                    let _ = WinHttpCloseHandle(self.0);
                }
            }
        }
    }

    unsafe fn check_status_2xx(hreq: *mut c_void) -> bool {
        let mut status: u32 = 0;
        let mut len = std::mem::size_of::<u32>() as u32;
        if WinHttpQueryHeaders(
            hreq,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            PCWSTR::null(),
            Some(&mut status as *mut u32 as *mut c_void),
            &mut len,
            std::ptr::null_mut(),
        )
        .is_err()
        {
            return false;
        }
        (200..300).contains(&status)
    }

    pub fn get_text(url: &str, user_agent: &str, max_bytes: usize, timeout_ms: i32) -> Option<String> {
        let (host, port, path) = parse_https_parts(url)?;
        unsafe {
            let ua_w = to_wide(user_agent);
            let h_session = HInternet(WinHttpOpen(
                PCWSTR(ua_w.as_ptr()),
                WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
                PCWSTR::null(),
                PCWSTR::null(),
                0,
            ));
            if h_session.0.is_null() {
                return None;
            }
            let _ = WinHttpSetTimeouts(h_session.0, timeout_ms, timeout_ms, timeout_ms, timeout_ms);

            let host_w = to_wide(&host);
            let h_conn = HInternet(WinHttpConnect(h_session.0, PCWSTR(host_w.as_ptr()), port, 0));
            if h_conn.0.is_null() {
                return None;
            }

            let verb_w = to_wide("GET");
            let path_w = to_wide(&path);
            let h_req = HInternet(WinHttpOpenRequest(
                h_conn.0,
                PCWSTR(verb_w.as_ptr()),
                PCWSTR(path_w.as_ptr()),
                PCWSTR::null(),
                PCWSTR::null(),
                std::ptr::null(),
                WINHTTP_FLAG_SECURE,
            ));
            if h_req.0.is_null() {
                return None;
            }

            if WinHttpSendRequest(h_req.0, None, None, 0, 0, 0).is_err() {
                return None;
            }
            if WinHttpReceiveResponse(h_req.0, std::ptr::null_mut()).is_err() {
                return None;
            }
            if !check_status_2xx(h_req.0) {
                return None;
            }

            let mut out = Vec::new();
            let mut chunk = [0u8; 8192];
            while out.len() < max_bytes {
                let mut read: u32 = 0;
                if WinHttpReadData(
                    h_req.0,
                    chunk.as_mut_ptr() as *mut c_void,
                    chunk.len().min(max_bytes - out.len()) as u32,
                    &mut read,
                )
                .is_err()
                {
                    break;
                }
                if read == 0 {
                    break;
                }
                out.extend_from_slice(&chunk[..read as usize]);
            }
            String::from_utf8(out).ok()
        }
    }

    pub fn post_text(url: &str, user_agent: &str, body: &str, timeout_ms: i32) -> bool {
        let Some((host, port, path)) = parse_https_parts(url) else {
            return false;
        };
        unsafe {
            let ua_w = to_wide(user_agent);
            let h_session = HInternet(WinHttpOpen(
                PCWSTR(ua_w.as_ptr()),
                WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
                PCWSTR::null(),
                PCWSTR::null(),
                0,
            ));
            if h_session.0.is_null() {
                return false;
            }
            let _ = WinHttpSetTimeouts(h_session.0, timeout_ms, timeout_ms, timeout_ms, timeout_ms);

            let host_w = to_wide(&host);
            let h_conn = HInternet(WinHttpConnect(h_session.0, PCWSTR(host_w.as_ptr()), port, 0));
            if h_conn.0.is_null() {
                return false;
            }

            let verb_w = to_wide("POST");
            let path_w = to_wide(&path);
            let h_req = HInternet(WinHttpOpenRequest(
                h_conn.0,
                PCWSTR(verb_w.as_ptr()),
                PCWSTR(path_w.as_ptr()),
                PCWSTR::null(),
                PCWSTR::null(),
                std::ptr::null(),
                WINHTTP_FLAG_SECURE,
            ));
            if h_req.0.is_null() {
                return false;
            }

            let hdrs = to_wide("Content-Type: text/plain; charset=utf-8\r\nTitle: ChibiLink\r\n");
            let hdr_slice = &hdrs[..hdrs.len() - 1];
            let bytes = body.as_bytes();

            if WinHttpSendRequest(
                h_req.0,
                Some(hdr_slice),
                Some(bytes.as_ptr() as *const c_void),
                bytes.len() as u32,
                bytes.len() as u32,
                0,
            )
            .is_err()
            {
                return false;
            }
            if WinHttpReceiveResponse(h_req.0, std::ptr::null_mut()).is_err() {
                return false;
            }
            check_status_2xx(h_req.0)
        }
    }

    pub fn stream_lines<F>(
        url: &str,
        user_agent: &str,
        read_timeout_ms: i32,
        stop_flag: &AtomicBool,
        mut on_line: F,
    ) -> bool
    where
        F: FnMut(&str),
    {
        let Some((host, port, path)) = parse_https_parts(url) else {
            return false;
        };
        unsafe {
            let ua_w = to_wide(user_agent);
            let h_session = HInternet(WinHttpOpen(
                PCWSTR(ua_w.as_ptr()),
                WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
                PCWSTR::null(),
                PCWSTR::null(),
                0,
            ));
            if h_session.0.is_null() {
                return false;
            }
            let _ = WinHttpSetTimeouts(h_session.0, 8000, 8000, 8000, read_timeout_ms);

            let host_w = to_wide(&host);
            let h_conn = HInternet(WinHttpConnect(h_session.0, PCWSTR(host_w.as_ptr()), port, 0));
            if h_conn.0.is_null() {
                return false;
            }

            let verb_w = to_wide("GET");
            let path_w = to_wide(&path);
            let h_req = HInternet(WinHttpOpenRequest(
                h_conn.0,
                PCWSTR(verb_w.as_ptr()),
                PCWSTR(path_w.as_ptr()),
                PCWSTR::null(),
                PCWSTR::null(),
                std::ptr::null(),
                WINHTTP_FLAG_SECURE,
            ));
            if h_req.0.is_null() {
                return false;
            }

            if WinHttpSendRequest(h_req.0, None, None, 0, 0, 0).is_err() {
                return false;
            }
            if WinHttpReceiveResponse(h_req.0, std::ptr::null_mut()).is_err() {
                return false;
            }
            if !check_status_2xx(h_req.0) {
                return false;
            }

            let mut pending = Vec::<u8>::new();
            let mut chunk = [0u8; 4096];
            while !stop_flag.load(Ordering::Relaxed) {
                let mut read: u32 = 0;
                if WinHttpReadData(
                    h_req.0,
                    chunk.as_mut_ptr() as *mut c_void,
                    chunk.len() as u32,
                    &mut read,
                )
                .is_err()
                {
                    break;
                }
                if read == 0 {
                    break;
                }
                pending.extend_from_slice(&chunk[..read as usize]);
                while let Some(pos) = pending.iter().position(|&b| b == b'\n') {
                    let line_bytes: Vec<u8> = pending.drain(..=pos).collect();
                    if let Ok(line) = std::str::from_utf8(&line_bytes) {
                        let trimmed = line.trim();
                        if !trimmed.is_empty() {
                            on_line(trimmed);
                        }
                    }
                }
                if pending.len() > 32768 {
                    pending.clear();
                }
            }
            true
        }
    }
}

#[cfg(not(target_os = "windows"))]
mod imp {
    use std::io::{BufRead, BufReader, Read};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::Duration;

    pub fn get_text(url: &str, user_agent: &str, max_bytes: usize, timeout_ms: i32) -> Option<String> {
        let t = Duration::from_millis(timeout_ms.max(1000) as u64);
        let agent = ureq::AgentBuilder::new()
            .timeout_connect(t)
            .timeout_read(t)
            .user_agent(user_agent)
            .build();
        let resp = agent.get(url).call().ok()?;
        let mut buf = Vec::new();
        resp.into_reader()
            .take(max_bytes as u64)
            .read_to_end(&mut buf)
            .ok()?;
        String::from_utf8(buf).ok()
    }

    pub fn post_text(url: &str, user_agent: &str, body: &str, timeout_ms: i32) -> bool {
        let t = Duration::from_millis(timeout_ms.max(1000) as u64);
        let agent = ureq::AgentBuilder::new()
            .timeout_connect(t)
            .timeout_write(t)
            .timeout_read(t)
            .user_agent(user_agent)
            .build();
        agent
            .post(url)
            .set("Title", "ChibiLink")
            .send_string(body)
            .is_ok()
    }

    pub fn stream_lines<F>(
        url: &str,
        user_agent: &str,
        read_timeout_ms: i32,
        stop_flag: &AtomicBool,
        mut on_line: F,
    ) -> bool
    where
        F: FnMut(&str),
    {
        let agent = ureq::AgentBuilder::new()
            .timeout_connect(Duration::from_secs(8))
            .timeout_read(Duration::from_millis(read_timeout_ms.max(5000) as u64))
            .user_agent(user_agent)
            .build();
        let Ok(resp) = agent.get(url).call() else {
            return false;
        };
        let reader = BufReader::new(resp.into_reader());
        for line in reader.lines() {
            if stop_flag.load(Ordering::Relaxed) {
                break;
            }
            let Ok(line_str) = line else {
                break;
            };
            let trimmed = line_str.trim();
            if !trimmed.is_empty() {
                on_line(trimmed);
            }
        }
        true
    }
}

pub fn get_text(url: &str, user_agent: &str, max_bytes: usize, timeout_ms: i32) -> Option<String> {
    imp::get_text(url, user_agent, max_bytes, timeout_ms)
}

pub fn post_text(url: &str, user_agent: &str, body: &str, timeout_ms: i32) -> bool {
    imp::post_text(url, user_agent, body, timeout_ms)
}

pub fn stream_lines<F>(
    url: &str,
    user_agent: &str,
    read_timeout_ms: i32,
    stop_flag: &AtomicBool,
    on_line: F,
) -> bool
where
    F: FnMut(&str),
{
    imp::stream_lines(url, user_agent, read_timeout_ms, stop_flag, on_line)
}
