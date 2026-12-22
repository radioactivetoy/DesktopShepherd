//! Downloads for online features (weather, update check, agenda): Windows' own HTTP library
//! (WinHTTP), no extra crates, no web engine. Call only from a background thread: a request can
//! take seconds. Redirects are followed, the system proxy is used, 20 s timeouts.

/// Downloads `url` (https or http) and returns the body, at most `max` bytes, within 60 s.
pub fn get_bytes(url: &str, max: usize) -> Result<Vec<u8>, String> {
    get_bytes_within(url, max, std::time::Duration::from_secs(60))
}

/// `get_bytes` with a total time budget: a server that trickles bytes can't hold the thread for
/// ever (each single wait is also limited to 20 s).
pub fn get_bytes_within(url: &str, max: usize, budget: std::time::Duration) -> Result<Vec<u8>, String> {
    fetch(url, max, budget, true).map_err(|e| e.to_string())
}

/// Why a download failed, so a caller can word its own message (the `Display` text is plain English).
#[derive(Debug)]
pub enum NetError {
    NotWeb,
    NoHost,
    NoSession,
    Connect(String),
    Prepare,
    Send(String, String),
    NoAnswer(String, String),
    /// Server, path asked for, HTTP status.
    Status(String, String, u32),
    TooLong,
    Interrupted,
    TooBig,
    #[cfg_attr(windows, allow(dead_code))] // only off Windows
    Unavailable,
}

impl NetError {
    /// The server was never reached or stopped answering (rather than refusing or saying something odd).
    pub fn offline(&self) -> bool {
        matches!(self, NetError::NoSession | NetError::Connect(_) | NetError::Send(..) | NetError::NoAnswer(..) | NetError::Interrupted)
    }
}

impl std::fmt::Display for NetError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            NetError::NotWeb => write!(f, "not a web address"),
            NetError::NoHost => write!(f, "the address has no server name"),
            NetError::NoSession => write!(f, "Windows' web access could not start"),
            NetError::Connect(h) => write!(f, "could not reach {h}"),
            NetError::Prepare => write!(f, "could not prepare the request"),
            NetError::Send(h, m) => write!(f, "could not reach {h} ({m})"),
            NetError::NoAnswer(h, m) => write!(f, "no answer from {h} ({m})"),
            NetError::Status(h, _, s) => write!(f, "{h} answered with error {s}"),
            NetError::TooLong => write!(f, "the download took too long"),
            NetError::Interrupted => write!(f, "the download was interrupted"),
            NetError::TooBig => write!(f, "the download is too big"),
            NetError::Unavailable => write!(f, "not available on this system"),
        }
    }
}

/// The download itself. `allow_http`: plain http:// is accepted (agenda links refuse it).
#[cfg(windows)]
pub fn fetch(url: &str, max: usize, budget: std::time::Duration, allow_http: bool) -> Result<Vec<u8>, NetError> {
    use windows::core::{HSTRING, PCWSTR};
    use windows::Win32::Networking::WinHttp::*;
    let url = url.trim();
    let Some((scheme, rest)) = url.split_once("://") else {
        return Err(NetError::NotWeb);
    };
    let secure = match scheme.to_ascii_lowercase().as_str() {
        "https" | "webcal" | "webcals" => true,
        "http" if allow_http => false,
        _ => return Err(NetError::NotWeb),
    };
    let rest = rest.split('#').next().unwrap_or("");
    let cut = rest.find(['/', '?']).unwrap_or(rest.len());
    let (hostport, path) = (&rest[..cut], &rest[cut..]);
    let path = if path.is_empty() { "/".to_string() } else if path.starts_with('?') { format!("/{path}") } else { path.to_string() };
    let hostport = hostport.rsplit('@').next().unwrap_or(hostport);
    let (host, port) = match hostport.rsplit_once(':') {
        Some((h, p)) if !p.is_empty() && p.chars().all(|c| c.is_ascii_digit()) => (h, p.parse::<u16>().unwrap_or(if secure { 443 } else { 80 })),
        _ => (hostport, if secure { 443 } else { 80 }),
    };
    if host.is_empty() {
        return Err(NetError::NoHost);
    }
    struct Handle(*mut core::ffi::c_void);
    impl Drop for Handle {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe {
                    let _ = WinHttpCloseHandle(self.0);
                }
            }
        }
    }
    unsafe {
        // One session for the whole run (WinHTTP sessions can be shared by threads); only the
        // connection and request are opened per download.
        static SESSION: std::sync::Mutex<isize> = std::sync::Mutex::new(0);
        let session = {
            let Ok(mut g) = SESSION.lock() else { return Err(NetError::NoSession) };
            if *g == 0 {
                let agent = HSTRING::from(format!("DesktopShepherd/{}", env!("CARGO_PKG_VERSION")));
                let h = WinHttpOpen(&agent, WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, PCWSTR::null(), PCWSTR::null(), 0);
                if h.is_null() {
                    return Err(NetError::NoSession);
                }
                let _ = WinHttpSetTimeouts(h, 20_000, 20_000, 20_000, 20_000);
                *g = h as isize;
            }
            // Not closed here: the session stays open (a plain number, so no Handle guard).
            *g as *mut core::ffi::c_void
        };
        let connect = Handle(WinHttpConnect(session, &HSTRING::from(host), port, 0));
        if connect.0.is_null() {
            return Err(NetError::Connect(host.to_string()));
        }
        let flags = if secure { WINHTTP_FLAG_SECURE } else { WINHTTP_OPEN_REQUEST_FLAGS(0) };
        let request = Handle(WinHttpOpenRequest(connect.0, &HSTRING::from("GET"), &HSTRING::from(path.as_str()), PCWSTR::null(), PCWSTR::null(), std::ptr::null(), flags));
        if request.0.is_null() {
            return Err(NetError::Prepare);
        }
        WinHttpSendRequest(request.0, None, None, 0, 0, 0).map_err(|e| NetError::Send(host.to_string(), e.message().to_string()))?;
        WinHttpReceiveResponse(request.0, std::ptr::null_mut()).map_err(|e| NetError::NoAnswer(host.to_string(), e.message().to_string()))?;
        let mut status: u32 = 0;
        let mut len = std::mem::size_of::<u32>() as u32;
        let _ = WinHttpQueryHeaders(request.0, WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER, PCWSTR::null(), Some(&mut status as *mut u32 as *mut _), &mut len, std::ptr::null_mut());
        if status != 200 {
            return Err(NetError::Status(host.to_string(), path, status));
        }
        let mut body: Vec<u8> = Vec::new();
        let deadline = std::time::Instant::now() + budget;
        loop {
            if std::time::Instant::now() > deadline {
                return Err(NetError::TooLong);
            }
            let mut avail: u32 = 0;
            if WinHttpQueryDataAvailable(request.0, &mut avail).is_err() {
                return Err(NetError::Interrupted);
            }
            if avail == 0 {
                break;
            }
            let start = body.len();
            // Never grow past the limit (plus one byte, to notice it) whatever the server announces.
            let room = max.saturating_sub(start).saturating_add(1);
            let avail = avail.min(room.min(u32::MAX as usize) as u32);
            body.resize(start + avail as usize, 0);
            let mut read: u32 = 0;
            if WinHttpReadData(request.0, body[start..].as_mut_ptr() as *mut _, avail, &mut read).is_err() {
                return Err(NetError::Interrupted);
            }
            body.truncate(start + read as usize);
            if read == 0 {
                break;
            }
            if body.len() > max {
                return Err(NetError::TooBig);
            }
        }
        Ok(body)
    }
}

#[cfg(not(windows))]
pub fn fetch(_url: &str, _max: usize, _budget: std::time::Duration, _allow_http: bool) -> Result<Vec<u8>, NetError> {
    Err(NetError::Unavailable)
}

/// `get_bytes` as text (at most 4 MB).
pub fn get_text(url: &str) -> Result<String, String> {
    get_bytes(url, 4 * 1024 * 1024).map(|b| String::from_utf8_lossy(&b).into_owned())
}

/// Encodes text for a web address ("São Paulo" -> "S%C3%A3o%20Paulo").
pub fn url_encode(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(b as char),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}
