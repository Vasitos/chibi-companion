//! Ultra-lightweight HTTPS + native WebSocket client abstraction:
//! - Windows: Native OS WinHTTP (TLS 1.3, native WinHTTP WebSockets, HTTP Keep-Alive,
//!   zero external TLS crates, honors system proxy & root certs).
//! - macOS & Linux: `ureq` with pure-Rust `rustls` + `webpki-roots` (connection pooled).

use std::sync::atomic::AtomicBool;
use std::sync::Arc;

use crate::i18n::tr;

/// Outcome of an HTTP POST to the Chibi Link relay.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PostResult {
    Ok,
    /// Server rejected the request with HTTP 429; caller must honor `retry_after_secs`
    /// and MUST NOT retry immediately.
    RateLimited { retry_after_secs: u64 },
    /// Transport failure (`0`) or non-2xx HTTP status code.
    Failed(u16),
}

#[cfg(target_os = "windows")]
mod imp {
    use crate::i18n::{tr, trf};
    use std::ffi::c_void;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::Arc;
    use windows::core::PCWSTR;
    use windows::Win32::Networking::WinHttp::{
        WinHttpCloseHandle, WinHttpConnect, WinHttpOpen, WinHttpOpenRequest,
        WinHttpQueryDataAvailable, WinHttpQueryHeaders, WinHttpReadData, WinHttpReceiveResponse,
        WinHttpSendRequest, WinHttpSetOption, WinHttpSetTimeouts, WinHttpWebSocketClose,
        WinHttpWebSocketCompleteUpgrade, WinHttpWebSocketReceive, WinHttpWebSocketSend,
        WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, WINHTTP_DISABLE_REDIRECTS, WINHTTP_FLAG_REFRESH,
        WINHTTP_FLAG_SECURE, WINHTTP_OPTION_DISABLE_FEATURE, WINHTTP_OPTION_UPGRADE_TO_WEB_SOCKET,
        WINHTTP_QUERY_FLAG_NUMBER, WINHTTP_QUERY_LOCATION, WINHTTP_QUERY_RETRY_AFTER,
        WINHTTP_QUERY_STATUS_CODE, WINHTTP_WEB_SOCKET_BUFFER_TYPE,
        WINHTTP_WEB_SOCKET_CLOSE_BUFFER_TYPE, WINHTTP_WEB_SOCKET_SUCCESS_CLOSE_STATUS,
        WINHTTP_WEB_SOCKET_UTF8_FRAGMENT_BUFFER_TYPE, WINHTTP_WEB_SOCKET_UTF8_MESSAGE_BUFFER_TYPE,
    };

    fn to_wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    pub fn parse_url_parts(url: &str) -> Option<(String, u16, String)> {
        let (host, port, path, _secure) = parse_url_parts_with_scheme(url)?;
        Some((host, port, path))
    }

    pub fn parse_url_parts_with_scheme(url: &str) -> Option<(String, u16, String, bool)> {
        let (rest, secure, default_port) = if let Some(r) = url
            .strip_prefix("https://")
            .or_else(|| url.strip_prefix("HTTPS://"))
            .or_else(|| url.strip_prefix("wss://"))
            .or_else(|| url.strip_prefix("WSS://"))
        {
            (r, true, 443u16)
        } else if let Some(r) = url
            .strip_prefix("http://")
            .or_else(|| url.strip_prefix("HTTP://"))
        {
            (r, false, 80u16)
        } else {
            return None;
        };
        let (host_port, path) = match rest.find('/') {
            Some(i) => (&rest[..i], &rest[i..]),
            None => (rest, "/"),
        };
        let (host, port) = if host_port.starts_with('[') {
            match host_port.find(']') {
                Some(end) => {
                    let h = &host_port[1..end];
                    let tail = &host_port[end + 1..];
                    let p = tail
                        .strip_prefix(':')
                        .and_then(|s| s.parse::<u16>().ok())
                        .unwrap_or(default_port);
                    (h.to_string(), p)
                }
                None => return None,
            }
        } else {
            match host_port.rsplit_once(':') {
                Some((h, p)) => (h.to_string(), p.parse::<u16>().unwrap_or(default_port)),
                None => (host_port.to_string(), default_port),
            }
        };
        if host.is_empty() {
            return None;
        }
        Some((host, port, path.to_string(), secure))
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

    unsafe fn query_status_code(hreq: *mut c_void) -> Option<u32> {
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
            return None;
        }
        Some(status)
    }

    unsafe fn check_status_2xx(hreq: *mut c_void) -> bool {
        matches!(query_status_code(hreq), Some(200..=299))
    }

    unsafe fn query_retry_after_secs(hreq: *mut c_void) -> u64 {
        let mut secs: u32 = 0;
        let mut len = std::mem::size_of::<u32>() as u32;
        if WinHttpQueryHeaders(
            hreq,
            WINHTTP_QUERY_RETRY_AFTER | WINHTTP_QUERY_FLAG_NUMBER,
            PCWSTR::null(),
            Some(&mut secs as *mut u32 as *mut c_void),
            &mut len,
            std::ptr::null_mut(),
        )
        .is_ok()
            && secs > 0
        {
            (secs as u64).clamp(10, 86_400)
        } else {
            60
        }
    }

    /// Cancels an in-flight blocking WinHTTP request/WebSocket handle safely from another thread,
    /// and optionally sends UTF-8 frames over a duplex WebSocket (e.g. Cloudflare Workers relay).
    pub struct StreamCancelHandle {
        raw: AtomicUsize,
        ws_send_lock: std::sync::Mutex<Option<usize>>,
    }

    impl StreamCancelHandle {
        pub fn new() -> Self {
            Self {
                raw: AtomicUsize::new(0),
                ws_send_lock: std::sync::Mutex::new(None),
            }
        }

        fn set(&self, h: *mut c_void) {
            self.raw.store(h as usize, Ordering::SeqCst);
        }

        fn set_ws(&self, h: *mut c_void) {
            self.raw.store(h as usize, Ordering::SeqCst);
            if let Ok(mut g) = self.ws_send_lock.lock() {
                *g = Some(h as usize);
            }
        }

        fn clear(&self) {
            self.raw.store(0, Ordering::SeqCst);
            if let Ok(mut g) = self.ws_send_lock.lock() {
                *g = None;
            }
        }

        /// Sends a UTF-8 WebSocket frame over the currently open duplex WebSocket, if any.
        /// Returns `true` iff sent cleanly over WebSocket.
        pub fn send_ws_text(&self, text: &str) -> bool {
            let Ok(guard) = self.ws_send_lock.lock() else {
                return false;
            };
            let Some(addr) = *guard else {
                return false;
            };
            let bytes = text.as_bytes();
            let err = unsafe {
                WinHttpWebSocketSend(
                    addr as *mut c_void,
                    WINHTTP_WEB_SOCKET_UTF8_MESSAGE_BUFFER_TYPE,
                    Some(bytes),
                )
            };
            err == 0
        }

        pub fn cancel(&self) {
            // Detach ws_send_lock first so no concurrent send races with WinHttpCloseHandle.
            if let Ok(mut g) = self.ws_send_lock.lock() {
                *g = None;
            }
            let h = self.raw.swap(0, Ordering::SeqCst) as *mut c_void;
            if !h.is_null() {
                unsafe {
                    let _ = WinHttpCloseHandle(h);
                }
            }
        }
    }

    /// Persistent Keep-Alive HTTPS POST client reusing one WinHTTP session + connection.
    /// Avoids cold TCP + TLS 1.3 handshakes on every Chibi Link message (~50-120ms send latency).
    pub struct PersistentPoster {
        host: String,
        port: u16,
        user_agent: String,
        timeout_ms: i32,
        session: *mut c_void,
        conn: *mut c_void,
    }

    // SAFETY: PersistentPoster is owned exclusively by the dedicated TX worker thread.
    unsafe impl Send for PersistentPoster {}

    impl PersistentPoster {
        pub fn new(base_url: &str, user_agent: &str, timeout_ms: i32) -> Option<Self> {
            let (host, port, _) = parse_url_parts(base_url)?;
            let mut poster = Self {
                host,
                port,
                user_agent: user_agent.to_string(),
                timeout_ms,
                session: std::ptr::null_mut(),
                conn: std::ptr::null_mut(),
            };
            poster.ensure_connected();
            Some(poster)
        }

        fn reset_handles(&mut self) {
            unsafe {
                if !self.conn.is_null() {
                    let _ = WinHttpCloseHandle(self.conn);
                    self.conn = std::ptr::null_mut();
                }
                if !self.session.is_null() {
                    let _ = WinHttpCloseHandle(self.session);
                    self.session = std::ptr::null_mut();
                }
            }
        }

        fn ensure_connected(&mut self) -> bool {
            unsafe {
                if self.session.is_null() {
                    let ua_w = to_wide(&self.user_agent);
                    self.session = WinHttpOpen(
                        PCWSTR(ua_w.as_ptr()),
                        WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
                        PCWSTR::null(),
                        PCWSTR::null(),
                        0,
                    );
                    if self.session.is_null() {
                        return false;
                    }
                    let _ = WinHttpSetTimeouts(
                        self.session,
                        self.timeout_ms,
                        self.timeout_ms,
                        self.timeout_ms,
                        self.timeout_ms,
                    );
                }
                if self.conn.is_null() {
                    let host_w = to_wide(&self.host);
                    self.conn = WinHttpConnect(
                        self.session,
                        PCWSTR(host_w.as_ptr()),
                        self.port,
                        0,
                    );
                    if self.conn.is_null() {
                        return false;
                    }
                }
                true
            }
        }

        fn send_once(&mut self, path: &str, body: &str) -> super::PostResult {
            if !self.ensure_connected() {
                return super::PostResult::Failed(0);
            }
            unsafe {
                let verb_w = to_wide("POST");
                let path_w = to_wide(path);
                let h_req = HInternet(WinHttpOpenRequest(
                    self.conn,
                    PCWSTR(verb_w.as_ptr()),
                    PCWSTR(path_w.as_ptr()),
                    PCWSTR::null(),
                    PCWSTR::null(),
                    std::ptr::null(),
                    WINHTTP_FLAG_SECURE | WINHTTP_FLAG_REFRESH,
                ));
                if h_req.0.is_null() {
                    return super::PostResult::Failed(0);
                }

                let hdrs = to_wide(
                    "Content-Type: text/plain; charset=utf-8\r\nTitle: ChibiLink\r\nCache: yes\r\n",
                );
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
                    return super::PostResult::Failed(0);
                }
                if WinHttpReceiveResponse(h_req.0, std::ptr::null_mut()).is_err() {
                    return super::PostResult::Failed(0);
                }
                let status = query_status_code(h_req.0).unwrap_or(0);
                let result = match status {
                    200..=299 => super::PostResult::Ok,
                    429 => super::PostResult::RateLimited {
                        retry_after_secs: query_retry_after_secs(h_req.0),
                    },
                    code => super::PostResult::Failed(code as u16),
                };
                // Drain short JSON ack body so WinHTTP cleanly reuses the Keep-Alive socket!
                let mut drain = [0u8; 512];
                loop {
                    let mut avail: u32 = 0;
                    if WinHttpQueryDataAvailable(h_req.0, &mut avail).is_err() || avail == 0 {
                        break;
                    }
                    let mut read: u32 = 0;
                    let to_read = avail.min(drain.len() as u32);
                    if WinHttpReadData(
                        h_req.0,
                        drain.as_mut_ptr() as *mut c_void,
                        to_read,
                        &mut read,
                    )
                    .is_err()
                        || read == 0
                    {
                        break;
                    }
                }
                result
            }
        }

        /// Posts `body` to `path`, retrying once with a fresh connection ONLY on transport
        /// drops (`0`) or 5xx errors — NEVER retrying on HTTP 429 or other 4xx responses.
        pub fn post_status(&mut self, path: &str, body: &str) -> super::PostResult {
            match self.send_once(path, body) {
                super::PostResult::Failed(0) | super::PostResult::Failed(500..=599) => {
                    self.reset_handles();
                    self.send_once(path, body)
                }
                other => other,
            }
        }

        /// Convenience wrapper returning true iff the POST succeeded with HTTP 2xx.
        #[allow(dead_code)]
        pub fn post(&mut self, path: &str, body: &str) -> bool {
            matches!(self.post_status(path, body), super::PostResult::Ok)
        }
    }

    impl Drop for PersistentPoster {
        fn drop(&mut self) {
            self.reset_handles();
        }
    }

    pub fn request_json_raw(
        method: &str,
        url: &str,
        bearer_token: Option<&str>,
        user_agent: &str,
        body: Option<&str>,
        max_bytes: usize,
        timeout_ms: i32,
    ) -> Result<(u16, String), String> {
        let (host, port, path, secure) = parse_url_parts_with_scheme(url)
            .ok_or_else(|| tr("URL de API no válida").to_string())?;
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
                return Err(tr("No se pudo iniciar la conexión HTTP").to_string());
            }
            let t = timeout_ms.max(1500);
            let _ = WinHttpSetTimeouts(h_session.0, t, t, t, t);

            let host_w = to_wide(&host);
            let h_conn = HInternet(WinHttpConnect(
                h_session.0,
                PCWSTR(host_w.as_ptr()),
                port,
                0,
            ));
            if h_conn.0.is_null() {
                return Err(tr("No se pudo conectar con el servidor").to_string());
            }

            let verb_w = to_wide(method);
            let path_w = to_wide(&path);
            let flags = if secure {
                WINHTTP_FLAG_SECURE | WINHTTP_FLAG_REFRESH
            } else {
                WINHTTP_FLAG_REFRESH
            };
            let h_req = HInternet(WinHttpOpenRequest(
                h_conn.0,
                PCWSTR(verb_w.as_ptr()),
                PCWSTR(path_w.as_ptr()),
                PCWSTR::null(),
                PCWSTR::null(),
                std::ptr::null(),
                flags,
            ));
            if h_req.0.is_null() {
                return Err(tr("No se pudo crear la petición HTTP").to_string());
            }

            let mut hdr_str = String::from(
                "Accept: application/json\r\nX-Title: Chibi Companion\r\nHTTP-Referer: https://vasitos.github.io/chibi-companion/\r\n",
            );
            if body.is_some() {
                hdr_str.push_str("Content-Type: application/json; charset=utf-8\r\n");
            }
            if let Some(tok) = bearer_token.map(str::trim).filter(|s| !s.is_empty()) {
                hdr_str.push_str("Authorization: Bearer ");
                hdr_str.push_str(tok);
                hdr_str.push_str("\r\n");
            }
            let hdrs = to_wide(&hdr_str);
            let hdr_slice = &hdrs[..hdrs.len() - 1];
            let (opt_ptr, len) = match body {
                Some(b) => (Some(b.as_bytes().as_ptr() as *const c_void), b.len() as u32),
                None => (None, 0u32),
            };

            if WinHttpSendRequest(h_req.0, Some(hdr_slice), opt_ptr, len, len, 0).is_err() {
                return Err(tr("No se pudo enviar la petición al modelo IA").to_string());
            }
            if WinHttpReceiveResponse(h_req.0, std::ptr::null_mut()).is_err() {
                return Err(tr("Sin respuesta del modelo IA").to_string());
            }

            let status = query_status_code(h_req.0).unwrap_or(0) as u16;
            let mut out = Vec::new();
            let mut chunk = [0u8; 8192];
            while out.len() < max_bytes {
                let mut avail: u32 = 0;
                if WinHttpQueryDataAvailable(h_req.0, &mut avail).is_err() || avail == 0 {
                    break;
                }
                let to_read = (avail as usize).min(chunk.len()).min(max_bytes - out.len()) as u32;
                let mut read: u32 = 0;
                if WinHttpReadData(
                    h_req.0,
                    chunk.as_mut_ptr() as *mut c_void,
                    to_read,
                    &mut read,
                )
                .is_err()
                    || read == 0
                {
                    break;
                }
                out.extend_from_slice(&chunk[..read as usize]);
            }
            Ok((status, String::from_utf8_lossy(&out).to_string()))
        }
    }

    pub fn post_json(
        url: &str,
        bearer_token: Option<&str>,
        user_agent: &str,
        body: &str,
        max_bytes: usize,
        timeout_ms: i32,
    ) -> Result<(u16, String), String> {
        request_json_raw(
            "POST",
            url,
            bearer_token,
            user_agent,
            Some(body),
            max_bytes,
            timeout_ms,
        )
    }

    pub fn get_json_with_auth(
        url: &str,
        bearer_token: Option<&str>,
        user_agent: &str,
        max_bytes: usize,
        timeout_ms: i32,
    ) -> Result<(u16, String), String> {
        request_json_raw(
            "GET",
            url,
            bearer_token,
            user_agent,
            None,
            max_bytes,
            timeout_ms,
        )
    }

    pub fn get_text(
        url: &str,
        user_agent: &str,
        accept: &str,
        max_bytes: usize,
        timeout_ms: i32,
    ) -> Option<String> {
        let (host, port, path) = parse_url_parts(url)?;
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
            let _ = WinHttpSetTimeouts(
                h_session.0,
                timeout_ms,
                timeout_ms,
                timeout_ms,
                timeout_ms,
            );

            let host_w = to_wide(&host);
            let h_conn = HInternet(WinHttpConnect(
                h_session.0,
                PCWSTR(host_w.as_ptr()),
                port,
                0,
            ));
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

            let headers: Vec<u16> = format!("Accept: {accept}\r\n").encode_utf16().collect();
            if WinHttpSendRequest(h_req.0, Some(&headers), None, 0, 0, 0).is_err() {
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
                let mut avail: u32 = 0;
                if WinHttpQueryDataAvailable(h_req.0, &mut avail).is_err() || avail == 0 {
                    break;
                }
                let to_read = (avail as usize).min(chunk.len()).min(max_bytes - out.len()) as u32;
                let mut read: u32 = 0;
                if WinHttpReadData(
                    h_req.0,
                    chunk.as_mut_ptr() as *mut c_void,
                    to_read,
                    &mut read,
                )
                .is_err()
                    || read == 0
                {
                    break;
                }
                out.extend_from_slice(&chunk[..read as usize]);
            }
            String::from_utf8(out).ok()
        }
    }

    /// One request without following redirects: returns the `Location` of a redirect, or
    /// `None` once the whole body went through `on_chunk`.
    pub fn fetch(
        url: &str,
        user_agent: &str,
        on_chunk: &mut dyn FnMut(&[u8]) -> Result<(), String>,
    ) -> Result<Option<String>, String> {
        let (host, port, path) =
            parse_url_parts(url).ok_or_else(|| tr("URL de descarga no válida").to_string())?;
        let fail = |e: windows::core::Error| trf("Error de red: {0}", &[&e]);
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
                return Err(tr("No se pudo iniciar la descarga").to_string());
            }
            let _ = WinHttpSetTimeouts(h_session.0, 10_000, 10_000, 15_000, 30_000);

            let host_w = to_wide(&host);
            let h_conn = HInternet(WinHttpConnect(h_session.0, PCWSTR(host_w.as_ptr()), port, 0));
            if h_conn.0.is_null() {
                return Err(tr("No se pudo conectar con el servidor").to_string());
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
                return Err(tr("No se pudo crear la petición de descarga").to_string());
            }
            let disable = WINHTTP_DISABLE_REDIRECTS.to_ne_bytes();
            let _ = WinHttpSetOption(
                Some(h_req.0 as *const c_void),
                WINHTTP_OPTION_DISABLE_FEATURE,
                Some(&disable),
            );

            WinHttpSendRequest(h_req.0, None, None, 0, 0, 0).map_err(fail)?;
            WinHttpReceiveResponse(h_req.0, std::ptr::null_mut()).map_err(fail)?;

            let mut status: u32 = 0;
            let mut size = std::mem::size_of::<u32>() as u32;
            WinHttpQueryHeaders(
                h_req.0,
                WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
                PCWSTR::null(),
                Some(&mut status as *mut u32 as *mut c_void),
                &mut size,
                std::ptr::null_mut(),
            )
            .map_err(fail)?;

            if (300..400).contains(&status) {
                let mut bytes: u32 = 0;
                let _ = WinHttpQueryHeaders(
                    h_req.0,
                    WINHTTP_QUERY_LOCATION,
                    PCWSTR::null(),
                    None,
                    &mut bytes,
                    std::ptr::null_mut(),
                );
                if bytes == 0 {
                    return Err(tr("Redirección sin destino").to_string());
                }
                let mut location = vec![0u16; (bytes as usize / 2) + 1];
                WinHttpQueryHeaders(
                    h_req.0,
                    WINHTTP_QUERY_LOCATION,
                    PCWSTR::null(),
                    Some(location.as_mut_ptr() as *mut c_void),
                    &mut bytes,
                    std::ptr::null_mut(),
                )
                .map_err(|_| tr("El servidor no pudo entregar la descarga").to_string())?;
                location.truncate(bytes as usize / 2);
                return Ok(Some(String::from_utf16_lossy(&location)));
            }
            if !(200..300).contains(&status) {
                return Err(trf("El servidor respondió {0}", &[&status]));
            }

            let mut chunk = vec![0u8; 64 * 1024];
            loop {
                let mut read: u32 = 0;
                WinHttpReadData(
                    h_req.0,
                    chunk.as_mut_ptr() as *mut c_void,
                    chunk.len() as u32,
                    &mut read,
                )
                .map_err(fail)?;
                if read == 0 {
                    return Ok(None);
                }
                on_chunk(&chunk[..read as usize])?;
            }
        }
    }

    /// Real-time native WinHTTP WebSocket stream (`wss://...`).
    /// Delivers every single frame immediately with zero HTTP chunked buffering and 0.00% idle CPU.
    fn stream_websocket<F>(
        ws_url: &str,
        user_agent: &str,
        read_timeout_ms: i32,
        stop_flag: &AtomicBool,
        cancel: &Arc<StreamCancelHandle>,
        on_message: &mut F,
    ) -> bool
    where
        F: FnMut(&str),
    {
        let Some((host, port, path)) = parse_url_parts(ws_url) else {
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
            let h_conn = HInternet(WinHttpConnect(
                h_session.0,
                PCWSTR(host_w.as_ptr()),
                port,
                0,
            ));
            if h_conn.0.is_null() {
                return false;
            }

            let verb_w = to_wide("GET");
            let path_w = to_wide(&path);
            let h_req = WinHttpOpenRequest(
                h_conn.0,
                PCWSTR(verb_w.as_ptr()),
                PCWSTR(path_w.as_ptr()),
                PCWSTR::null(),
                PCWSTR::null(),
                std::ptr::null(),
                WINHTTP_FLAG_SECURE | WINHTTP_FLAG_REFRESH,
            );
            if h_req.is_null() {
                return false;
            }
            let h_req_guard = HInternet(h_req);

            // Request HTTP/1.1 -> WebSocket upgrade
            if WinHttpSetOption(
                Some(h_req_guard.0),
                WINHTTP_OPTION_UPGRADE_TO_WEB_SOCKET,
                None,
            )
            .is_err()
            {
                return false;
            }
            if WinHttpSendRequest(h_req_guard.0, None, None, 0, 0, 0).is_err() {
                return false;
            }
            if WinHttpReceiveResponse(h_req_guard.0, std::ptr::null_mut()).is_err() {
                return false;
            }
            // Must receive 101 Switching Protocols
            if query_status_code(h_req_guard.0) != Some(101) {
                return false;
            }

            let h_ws = WinHttpWebSocketCompleteUpgrade(h_req_guard.0, 0);
            if h_ws.is_null() {
                return false;
            }
            // Request handle is no longer needed after upgrade
            drop(h_req_guard);

            cancel.set_ws(h_ws);

            let mut msg_buf = Vec::<u8>::with_capacity(1024);
            let mut chunk = [0u8; 4096];

            while !stop_flag.load(Ordering::Relaxed) {
                let mut bytes_read: u32 = 0;
                let mut buf_type = WINHTTP_WEB_SOCKET_BUFFER_TYPE(0);
                let err = WinHttpWebSocketReceive(
                    h_ws,
                    chunk.as_mut_ptr() as *mut c_void,
                    chunk.len() as u32,
                    &mut bytes_read,
                    &mut buf_type,
                );
                if err != 0 {
                    break;
                }
                if buf_type == WINHTTP_WEB_SOCKET_CLOSE_BUFFER_TYPE {
                    break;
                }
                if bytes_read > 0 {
                    msg_buf.extend_from_slice(&chunk[..bytes_read as usize]);
                }
                if buf_type == WINHTTP_WEB_SOCKET_UTF8_MESSAGE_BUFFER_TYPE {
                    if let Ok(text) = std::str::from_utf8(&msg_buf) {
                        for line in text.lines() {
                            let trimmed = line.trim();
                            if !trimmed.is_empty() {
                                on_message(trimmed);
                            }
                        }
                    }
                    msg_buf.clear();
                } else if buf_type == WINHTTP_WEB_SOCKET_UTF8_FRAGMENT_BUFFER_TYPE {
                    if msg_buf.len() > 32768 {
                        msg_buf.clear();
                    }
                } else {
                    msg_buf.clear();
                }
            }

            // Detach ws_send_lock first, then close handle safely only if cancel() hasn't already
            if let Ok(mut g) = cancel.ws_send_lock.lock() {
                *g = None;
            }
            let prev = cancel.raw.swap(0, Ordering::SeqCst) as *mut c_void;
            if !prev.is_null() {
                let _ = WinHttpWebSocketClose(
                    prev,
                    WINHTTP_WEB_SOCKET_SUCCESS_CLOSE_STATUS.0 as u16,
                    None,
                    0,
                );
                let _ = WinHttpCloseHandle(prev);
            }
            true
        }
    }

    /// Unbuffered HTTPS JSON-lines streaming fallback using `WinHttpQueryDataAvailable`
    /// so every incoming line is delivered immediately without waiting to fill a 4 KB buffer.
    fn stream_https_lines<F>(
        url: &str,
        user_agent: &str,
        read_timeout_ms: i32,
        stop_flag: &AtomicBool,
        cancel: &Arc<StreamCancelHandle>,
        on_line: &mut F,
    ) -> bool
    where
        F: FnMut(&str),
    {
        let Some((host, port, path)) = parse_url_parts(url) else {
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
            let h_conn = HInternet(WinHttpConnect(
                h_session.0,
                PCWSTR(host_w.as_ptr()),
                port,
                0,
            ));
            if h_conn.0.is_null() {
                return false;
            }

            let verb_w = to_wide("GET");
            let path_w = to_wide(&path);
            let h_req = WinHttpOpenRequest(
                h_conn.0,
                PCWSTR(verb_w.as_ptr()),
                PCWSTR(path_w.as_ptr()),
                PCWSTR::null(),
                PCWSTR::null(),
                std::ptr::null(),
                WINHTTP_FLAG_SECURE | WINHTTP_FLAG_REFRESH,
            );
            if h_req.is_null() {
                return false;
            }

            cancel.set(h_req);
            let mut connected = false;

            if WinHttpSendRequest(h_req, None, None, 0, 0, 0).is_ok()
                && WinHttpReceiveResponse(h_req, std::ptr::null_mut()).is_ok()
                && check_status_2xx(h_req)
            {
                connected = true;
                let mut pending = Vec::<u8>::new();
                let mut chunk = [0u8; 4096];
                while !stop_flag.load(Ordering::Relaxed) {
                    let mut avail: u32 = 0;
                    if WinHttpQueryDataAvailable(h_req, &mut avail).is_err() || avail == 0 {
                        break;
                    }
                    let to_read = avail.min(chunk.len() as u32);
                    let mut read: u32 = 0;
                    if WinHttpReadData(
                        h_req,
                        chunk.as_mut_ptr() as *mut c_void,
                        to_read,
                        &mut read,
                    )
                    .is_err()
                        || read == 0
                    {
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
            }

            let prev = cancel.raw.swap(0, Ordering::SeqCst) as *mut c_void;
            if !prev.is_null() {
                let _ = WinHttpCloseHandle(prev);
            }
            cancel.clear();
            connected
        }
    }

    /// Connects via real-time native WinHTTP WebSocket (`ws_url`), automatically falling back
    /// to unbuffered `WinHttpQueryDataAvailable` HTTPS streaming (`fallback_https_url`) if needed.
    pub fn stream_realtime<F>(
        ws_url: &str,
        fallback_https_url: &str,
        user_agent: &str,
        read_timeout_ms: i32,
        stop_flag: &AtomicBool,
        cancel: &Arc<StreamCancelHandle>,
        mut on_message: F,
    ) -> bool
    where
        F: FnMut(&str),
    {
        if stream_websocket(
            ws_url,
            user_agent,
            read_timeout_ms,
            stop_flag,
            cancel,
            &mut on_message,
        ) {
            return true;
        }
        if stop_flag.load(Ordering::Relaxed) {
            return false;
        }
        stream_https_lines(
            fallback_https_url,
            user_agent,
            read_timeout_ms,
            stop_flag,
            cancel,
            &mut on_message,
        )
    }
}

#[cfg(not(target_os = "windows"))]
mod imp {
    use crate::i18n::{tr, trf};
    use std::io::{BufRead, BufReader, Read};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;
    use std::time::Duration;

    use std::net::{Shutdown, TcpStream, ToSocketAddrs};
    use std::sync::{mpsc, Mutex};
    use std::time::Instant;
    use tungstenite::{client::IntoClientRequest, protocol::WebSocketConfig, Message};

    type WebSocketSend = (String, mpsc::Sender<bool>);

    pub struct StreamCancelHandle {
        socket: Mutex<Option<TcpStream>>,
        outgoing: Mutex<Option<mpsc::SyncSender<WebSocketSend>>>,
    }

    impl StreamCancelHandle {
        pub fn new() -> Self {
            Self { socket: Mutex::new(None), outgoing: Mutex::new(None) }
        }
        pub fn send_ws_text(&self, text: &str) -> bool {
            let (reply, result) = mpsc::channel();
            let queued = self.outgoing.lock().ok().is_some_and(|sender| {
                sender.as_ref().is_some_and(|sender| sender.try_send((text.to_owned(), reply)).is_ok())
            });
            queued && result.recv_timeout(Duration::from_secs(4)).unwrap_or(false)
        }
        pub fn cancel(&self) {
            if let Ok(mut outgoing) = self.outgoing.lock() {
                outgoing.take();
            }
            if let Ok(mut socket) = self.socket.lock() {
                if let Some(socket) = socket.take() {
                    let _ = socket.shutdown(Shutdown::Both);
                }
            }
        }
    }

    fn websocket<F>(
        url: &str, user_agent: &str, timeout: Duration, stop: &AtomicBool,
        cancel: &StreamCancelHandle, on_message: &mut F,
    ) -> bool
    where F: FnMut(&str),
    {
        let Ok(mut request) = url.into_client_request() else { return false };
        let Some(host) = request.uri().host() else { return false };
        let port = request.uri().port_u16().unwrap_or(443);
        let Ok(mut addresses) = (host.trim_matches(['[', ']']), port).to_socket_addrs() else {
            return false;
        };
        let Some(socket) = addresses.find_map(|address| {
            if stop.load(Ordering::Relaxed) {
                return None;
            }
            TcpStream::connect_timeout(&address, Duration::from_secs(4)).ok()
        }) else { return false };
        if let Ok(value) = user_agent.parse() {
            request.headers_mut().insert("User-Agent", value);
        }
        let _ = socket.set_read_timeout(Some(Duration::from_secs(8)));
        let _ = socket.set_write_timeout(Some(Duration::from_secs(3)));
        let Ok(shared_socket) = socket.try_clone() else { return false };
        let Ok(mut registered) = cancel.socket.lock() else { return false };
        if stop.load(Ordering::Relaxed) {
            return false;
        }
        *registered = Some(shared_socket);
        drop(registered);
        let Ok((mut ws, _)) = tungstenite::client_tls_with_config(
            request, socket, Some(WebSocketConfig::default().max_message_size(Some(64 * 1024))
                .max_frame_size(Some(64 * 1024))), None,
        ) else {
            cancel.cancel();
            return false;
        };

        let socket = match ws.get_ref() {
            tungstenite::stream::MaybeTlsStream::Plain(stream) => stream,
            tungstenite::stream::MaybeTlsStream::Rustls(stream) => &stream.sock,
            _ => {
                cancel.cancel();
                return false;
            }
        };
        let _ = socket.set_read_timeout(Some(Duration::from_millis(120)));
        let (tx, rx) = mpsc::sync_channel(64);
        if let Ok(mut outgoing) = cancel.outgoing.lock() {
            if !stop.load(Ordering::Relaxed) {
                *outgoing = Some(tx);
            }
        }
        let mut last_message = Instant::now();
        'connection: while !stop.load(Ordering::Relaxed) && last_message.elapsed() < timeout {
            for (text, reply) in rx.try_iter().take(8) {
                let sent = ws.send(Message::Text(text.into())).is_ok();
                let _ = reply.send(sent);
                if !sent {
                    break 'connection;
                }
            }
            match ws.read() {
                Ok(Message::Close(_)) => break,
                Ok(Message::Text(text)) => {
                    last_message = Instant::now();
                    on_message(&text);
                }
                Ok(_) => last_message = Instant::now(),
                Err(tungstenite::Error::Io(err))
                    if matches!(err.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => {}
                Err(_) => break,
            }
        }
        cancel.cancel();
        true
    }

    pub struct PersistentPoster {
        base_url: String,
        agent: ureq::Agent,
    }

    impl PersistentPoster {
        pub fn new(base_url: &str, user_agent: &str, timeout_ms: i32) -> Option<Self> {
            let t = Duration::from_millis(timeout_ms.max(1000) as u64);
            let agent = ureq::AgentBuilder::new()
                .timeout_connect(t)
                .timeout_write(t)
                .timeout_read(t)
                .user_agent(user_agent)
                .build();
            Some(Self {
                base_url: base_url.trim_end_matches('/').to_string(),
                agent,
            })
        }

        pub fn post_status(&mut self, path: &str, body: &str) -> super::PostResult {
            let url = format!("{}{}", self.base_url, path);
            for attempt in 0..2 {
                let res = self
                    .agent
                    .post(&url)
                    .set("Title", "ChibiLink")
                    .set("Cache", "yes")
                    .set("Content-Type", "text/plain; charset=utf-8")
                    .send_string(body);
                match res {
                    Ok(_) => return super::PostResult::Ok,
                    Err(ureq::Error::Status(429, resp)) => {
                        let secs = resp
                            .header("Retry-After")
                            .and_then(|v| v.trim().parse::<u64>().ok())
                            .map(|s| s.clamp(10, 86_400))
                            .unwrap_or(60);
                        return super::PostResult::RateLimited {
                            retry_after_secs: secs,
                        };
                    }
                    Err(ureq::Error::Status(code, _)) if (400..500).contains(&code) => {
                        return super::PostResult::Failed(code);
                    }
                    Err(ureq::Error::Status(code, _)) => {
                        if attempt == 1 {
                            return super::PostResult::Failed(code);
                        }
                    }
                    Err(ureq::Error::Transport(_)) => {
                        if attempt == 1 {
                            return super::PostResult::Failed(0);
                        }
                    }
                }
            }
            super::PostResult::Failed(0)
        }

        #[allow(dead_code)]
        pub fn post(&mut self, path: &str, body: &str) -> bool {
            matches!(self.post_status(path, body), super::PostResult::Ok)
        }
    }

    pub fn request_json_raw(
        method: &str,
        url: &str,
        bearer_token: Option<&str>,
        user_agent: &str,
        body: Option<&str>,
        max_bytes: usize,
        timeout_ms: i32,
    ) -> Result<(u16, String), String> {
        let t = Duration::from_millis(timeout_ms.max(1500) as u64);
        let agent = ureq::AgentBuilder::new()
            .timeout_connect(t)
            .timeout_write(t)
            .timeout_read(t)
            .user_agent(user_agent)
            .build();
        let mut req = agent
            .request(method, url)
            .set("Accept", "application/json")
            .set("X-Title", "Chibi Companion")
            .set("HTTP-Referer", "https://vasitos.github.io/chibi-companion/");
        if body.is_some() {
            req = req.set("Content-Type", "application/json; charset=utf-8");
        }
        if let Some(tok) = bearer_token.map(str::trim).filter(|s| !s.is_empty()) {
            req = req.set("Authorization", &format!("Bearer {tok}"));
        }
        let outcome = match body {
            Some(b) => req.send_string(b),
            None => req.call(),
        };
        let (status, resp) = match outcome {
            Ok(r) => (r.status(), r),
            Err(ureq::Error::Status(code, r)) => (code, r),
            Err(ureq::Error::Transport(tr_e)) => {
                return Err(trf("Error de red: {0}", &[&tr_e.kind()]));
            }
        };
        let mut buf = Vec::new();
        let _ = resp
            .into_reader()
            .take(max_bytes as u64)
            .read_to_end(&mut buf);
        Ok((status, String::from_utf8_lossy(&buf).to_string()))
    }

    pub fn post_json(
        url: &str,
        bearer_token: Option<&str>,
        user_agent: &str,
        body: &str,
        max_bytes: usize,
        timeout_ms: i32,
    ) -> Result<(u16, String), String> {
        request_json_raw(
            "POST",
            url,
            bearer_token,
            user_agent,
            Some(body),
            max_bytes,
            timeout_ms,
        )
    }

    pub fn get_json_with_auth(
        url: &str,
        bearer_token: Option<&str>,
        user_agent: &str,
        max_bytes: usize,
        timeout_ms: i32,
    ) -> Result<(u16, String), String> {
        request_json_raw(
            "GET",
            url,
            bearer_token,
            user_agent,
            None,
            max_bytes,
            timeout_ms,
        )
    }

    pub fn get_text(
        url: &str,
        user_agent: &str,
        accept: &str,
        max_bytes: usize,
        timeout_ms: i32,
    ) -> Option<String> {
        let t = Duration::from_millis(timeout_ms.max(1000) as u64);
        let agent = ureq::AgentBuilder::new()
            .timeout_connect(t)
            .timeout_read(t)
            .user_agent(user_agent)
            .build();
        let resp = agent.get(url).set("Accept", accept).call().ok()?;
        let mut buf = Vec::new();
        resp.into_reader()
            .take(max_bytes as u64)
            .read_to_end(&mut buf)
            .ok()?;
        String::from_utf8(buf).ok()
    }

    /// One request without following redirects: returns the `Location` of a redirect, or
    /// `None` once the whole body went through `on_chunk`.
    pub fn fetch(
        url: &str,
        user_agent: &str,
        on_chunk: &mut dyn FnMut(&[u8]) -> Result<(), String>,
    ) -> Result<Option<String>, String> {
        let agent = ureq::AgentBuilder::new()
            .timeout_connect(Duration::from_secs(10))
            .timeout_read(Duration::from_secs(30))
            .user_agent(user_agent)
            .https_only(true)
            .redirects(0)
            .build();
        let resp = agent.get(url).call().map_err(|e| match e {
            ureq::Error::Status(code, _) => trf("El servidor respondió {0}", &[&code]),
            ureq::Error::Transport(t) => trf("Error de red: {0}", &[&t.kind()]),
        })?;
        if resp.status() >= 300 {
            let location = resp.header("Location").map(str::to_string);
            return location
                .map(Some)
                .ok_or_else(|| tr("Redirección sin destino").to_string());
        }
        let mut reader = resp.into_reader();
        let mut chunk = vec![0u8; 64 * 1024];
        loop {
            match reader.read(&mut chunk) {
                Ok(0) => return Ok(None),
                Ok(n) => on_chunk(&chunk[..n])?,
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                Err(e) => return Err(trf("Error de red: {0}", &[&e])),
            }
        }
    }

    pub fn stream_realtime<F>(
        ws_url: &str,
        fallback_https_url: &str,
        user_agent: &str,
        read_timeout_ms: i32,
        stop_flag: &AtomicBool,
        cancel: &Arc<StreamCancelHandle>,
        mut on_message: F,
    ) -> bool
    where
        F: FnMut(&str),
    {
        let timeout = Duration::from_millis(read_timeout_ms.max(5000) as u64);
        if websocket(ws_url, user_agent, timeout, stop_flag, cancel, &mut on_message) {
            return true;
        }
        if stop_flag.load(Ordering::Relaxed) {
            return false;
        }
        let agent = ureq::AgentBuilder::new()
            .timeout_connect(Duration::from_secs(8))
            .timeout_read(Duration::from_millis(read_timeout_ms.max(5000) as u64))
            .user_agent(user_agent)
            .build();
        let Ok(resp) = agent.get(fallback_https_url).call() else {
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
                on_message(trimmed);
            }
        }
        true
    }
}

pub use imp::{PersistentPoster, StreamCancelHandle};

pub fn post_json(
    url: &str,
    bearer_token: Option<&str>,
    user_agent: &str,
    body: &str,
    max_bytes: usize,
    timeout_ms: i32,
) -> Result<(u16, String), String> {
    imp::post_json(url, bearer_token, user_agent, body, max_bytes, timeout_ms)
}

pub fn get_json_with_auth(
    url: &str,
    bearer_token: Option<&str>,
    user_agent: &str,
    max_bytes: usize,
    timeout_ms: i32,
) -> Result<(u16, String), String> {
    imp::get_json_with_auth(url, bearer_token, user_agent, max_bytes, timeout_ms)
}

pub fn get_text(url: &str, user_agent: &str, max_bytes: usize, timeout_ms: i32) -> Option<String> {
    get_text_as(url, user_agent, "*/*", max_bytes, timeout_ms)
}

/// [`get_text`] asking the server for a specific media type.
pub fn get_text_as(
    url: &str,
    user_agent: &str,
    accept: &str,
    max_bytes: usize,
    timeout_ms: i32,
) -> Option<String> {
    imp::get_text(url, user_agent, accept, max_bytes, timeout_ms)
}

/// Streams a file through `on_chunk`, checking every redirect with `is_allowed`.
pub fn download(
    url: &str,
    user_agent: &str,
    is_allowed: impl Fn(&str) -> bool,
    on_chunk: &mut dyn FnMut(&[u8]) -> Result<(), String>,
) -> Result<(), String> {
    let mut url = url.to_string();
    for _ in 0..6 {
        if !is_allowed(&url) {
            return Err(tr("La descarga apunta a un servidor no permitido").to_string());
        }
        match imp::fetch(&url, user_agent, on_chunk)? {
            Some(next) => url = next,
            None => return Ok(()),
        }
    }
    Err(tr("Demasiadas redirecciones").to_string())
}

pub fn stream_realtime<F>(
    ws_url: &str,
    fallback_https_url: &str,
    user_agent: &str,
    read_timeout_ms: i32,
    stop_flag: &AtomicBool,
    cancel: &Arc<StreamCancelHandle>,
    on_message: F,
) -> bool
where
    F: FnMut(&str),
{
    imp::stream_realtime(
        ws_url,
        fallback_https_url,
        user_agent,
        read_timeout_ms,
        stop_flag,
        cancel,
        on_message,
    )
}
