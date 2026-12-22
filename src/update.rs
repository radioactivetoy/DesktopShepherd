//! Update check: asks GitHub for the newest DesktopShepherd release (at start and once a day, if
//! turned on in Settings) and, when it is newer than this copy, offers it. "Update" downloads the
//! release's setup file and runs it (it asks, closes this copy and installs the new one). A
//! portable copy just opens the release page.
//!
//! Note: GitHub only answers for a public repository; for a private one the check reports that
//! the releases can't be reached.

use std::sync::Mutex;
use std::time::{Duration, Instant};

const REPO: &str = "radioactivetoy/DesktopShepherd";

#[derive(Clone, Debug)]
pub struct Release {
    pub version: String,
    pub setup_url: Option<String>,
    /// The release's list of SHA-256 checksums (SHA256SUMS.txt), if it has one.
    pub sums_url: Option<String>,
    /// The signature of that list (SHA256SUMS.txt.sig), made with the project's private key.
    pub sig_url: Option<String>,
    pub page: String,
}

#[derive(Default)]
struct State {
    checked_at: Option<Instant>,
    newer: Option<Release>,
    error: Option<String>,
    busy: bool,
    /// Downloading the setup file: Some(message) while busy or after a failure.
    install_note: Option<String>,
}

static STATE: Mutex<Option<State>> = Mutex::new(None);

/// "1.2.10" > "1.2.9"; non-numbers count as 0.
pub fn newer_than(a: &str, b: &str) -> bool {
    version_key(a) > version_key(b)
}

/// A sortable form of a version like "1.2.3", "1.0.0-rc.2" or "v0.2.0-beta.5": the numbers, then
/// the pre-release stage (alpha < beta < rc < final) and its number. So 1.0.0-beta.9 < 1.0.0-rc.1
/// < 1.0.0 < 1.0.1-beta.1.
fn version_key(s: &str) -> (Vec<u64>, u8, u64) {
    let s = s.trim().trim_start_matches(['v', 'V']);
    let s = s.split('+').next().unwrap_or("");
    let (core, pre) = match s.split_once('-') {
        Some((c, p)) => (c, Some(p.to_ascii_lowercase())),
        None => (s, None),
    };
    let mut nums: Vec<u64> = core.split('.').map(|p| p.parse().unwrap_or(0)).collect();
    while nums.len() < 3 {
        nums.push(0);
    }
    match pre {
        None => (nums, 3, 0),
        Some(p) => {
            let stage = if p.starts_with("rc") { 2 } else if p.starts_with("beta") { 1 } else { 0 };
            let n = p.split(|c: char| !c.is_ascii_digit()).filter(|x| !x.is_empty()).last().and_then(|x| x.parse().ok()).unwrap_or(0);
            (nums, stage, n)
        }
    }
}

#[cfg(test)]
mod version_tests {
    use super::newer_than;

    #[test]
    fn versions_compare_like_releases() {
        assert!(newer_than("1.0.0-rc.1", "0.2.0-beta.5"));
        assert!(newer_than("1.0.0", "1.0.0-rc.1"));
        assert!(!newer_than("1.0.0-rc.1", "1.0.0"));
        assert!(newer_than("1.0.0-rc.1", "1.0.0-beta.9"));
        assert!(newer_than("0.2.0-beta.10", "0.2.0-beta.9"));
        assert!(newer_than("v1.0.1", "1.0.0"));
        assert!(!newer_than("1.0.0", "1.0.0"));
        assert!(newer_than("1.1.0-beta.1", "1.0.9"));
    }
}

const DOWNLOADS: &str = "https://github.com/radioactivetoy/DesktopShepherd/releases/download/";
const RELEASES: &str = "https://github.com/radioactivetoy/DesktopShepherd/releases/";
const LATEST_PAGE: &str = "https://github.com/radioactivetoy/DesktopShepherd/releases/latest";
const SUMS_NAME: &str = "SHA256SUMS.txt";
const SIG_NAME: &str = "SHA256SUMS.txt.sig";

/// The project's public key (ECDSA P-256, X then Y). Releases are signed on the owner's PC with
/// the matching private key (`scripts/sign-release.ps1`), which never goes to GitHub, so a
/// release changed by someone else (e.g. a stolen GitHub account) is never installed.
const RELEASE_KEY: &str = "a4484fc507e8f0c7ba7497261917030621c6c8330c55447995810679012d37be\
df69d45c3a3f45cdf18372613592745aa7231530a9d20b66295eb6a3e105e1e7";

fn from_hex(s: &str) -> Option<Vec<u8>> {
    let s = s.trim();
    if s.len() % 2 != 0 || !s.is_ascii() {
        return None;
    }
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).ok()).collect()
}

/// Whether `sig` (64 bytes r‖s, as hex text) is the project key's signature of `data`.
#[cfg(windows)]
fn signed_by_project(data: &[u8], sig_hex: &str) -> bool {
    use windows::core::w;
    use windows::Win32::Security::Cryptography::{
        BCryptCloseAlgorithmProvider, BCryptDestroyKey, BCryptImportKeyPair, BCryptOpenAlgorithmProvider, BCryptVerifySignature, BCRYPT_ALG_HANDLE,
        BCRYPT_ECDSA_P256_ALGORITHM, BCRYPT_FLAGS, BCRYPT_KEY_HANDLE, BCRYPT_OPEN_ALGORITHM_PROVIDER_FLAGS,
    };
    let (Some(key), Some(sig), Some(hash)) = (from_hex(RELEASE_KEY), from_hex(sig_hex), sha256(data)) else { return false };
    if key.len() != 64 || sig.len() != 64 {
        return false;
    }
    // BCRYPT_ECCKEY_BLOB: magic "ECS1" (P-256 public), key length 32, then X and Y.
    let mut blob = Vec::with_capacity(72);
    blob.extend_from_slice(&0x3153_4345u32.to_le_bytes());
    blob.extend_from_slice(&32u32.to_le_bytes());
    blob.extend_from_slice(&key);
    unsafe {
        let mut alg = BCRYPT_ALG_HANDLE::default();
        if BCryptOpenAlgorithmProvider(&mut alg, BCRYPT_ECDSA_P256_ALGORITHM, None, BCRYPT_OPEN_ALGORITHM_PROVIDER_FLAGS(0)).is_err() {
            return false;
        }
        let mut k = BCRYPT_KEY_HANDLE::default();
        let mut ok = false;
        if BCryptImportKeyPair(alg, None, w!("ECCPUBLICBLOB"), &mut k, &blob, 0).is_ok() {
            ok = BCryptVerifySignature(k, None, &hash, &sig, BCRYPT_FLAGS(0)).is_ok();
            let _ = BCryptDestroyKey(k);
        }
        let _ = BCryptCloseAlgorithmProvider(alg, 0);
        ok
    }
}

#[cfg(not(windows))]
fn signed_by_project(_data: &[u8], _sig_hex: &str) -> bool {
    false
}

/// A version that is safe to put in a file name: only letters, digits, "." and "-", at most 40.
fn clean_version(v: &str) -> Option<String> {
    let v = v.trim().trim_start_matches(['v', 'V']);
    let ok = !v.is_empty() && v.len() <= 40 && v.chars().all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-');
    ok.then(|| v.to_string())
}

/// The setup file's name for a version.
fn setup_name(version: &str) -> String {
    format!("DesktopShepherd-Setup-{version}.exe")
}

/// A download address of this project's own releases for exactly this file: `.../download/<tag>/<name>`.
fn is_release_asset(url: &str, name: &str) -> bool {
    let Some(rest) = url.strip_prefix(DOWNLOADS) else { return false };
    let mut parts = rest.split('/');
    let (Some(tag), Some(file), None) = (parts.next(), parts.next(), parts.next()) else { return false };
    !tag.is_empty() && tag != ".." && tag != "." && tag.chars().all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-') && file == name
}

/// The setup file's address, only if it really is this version's setup file of this project.
fn good_setup_url(url: &str, version: &str) -> bool {
    is_release_asset(url, &setup_name(version))
}

/// A release page of this project.
fn good_page(url: &str) -> bool {
    url.starts_with(RELEASES) && !url.contains(['\r', '\n', ' ', '"'])
}

/// The expected SHA-256 of `name` from a "SHA256SUMS.txt" ("<hex>  <name>" per line).
fn find_sum(sums: &str, name: &str) -> Option<String> {
    sums.lines().find_map(|l| {
        let mut it = l.split_whitespace();
        let (hash, file) = (it.next()?, it.next()?);
        let file = file.trim_start_matches('*');
        (file == name && hash.len() == 64 && hash.chars().all(|c| c.is_ascii_hexdigit())).then(|| hash.to_ascii_lowercase())
    })
}

/// SHA-256 of some bytes (Windows' own crypto library).
#[cfg(windows)]
fn sha256(data: &[u8]) -> Option<[u8; 32]> {
    use windows::Win32::Security::Cryptography::{BCryptCloseAlgorithmProvider, BCryptHash, BCryptOpenAlgorithmProvider, BCRYPT_ALG_HANDLE, BCRYPT_OPEN_ALGORITHM_PROVIDER_FLAGS, BCRYPT_SHA256_ALGORITHM};
    unsafe {
        let mut alg = BCRYPT_ALG_HANDLE::default();
        if BCryptOpenAlgorithmProvider(&mut alg, BCRYPT_SHA256_ALGORITHM, None, BCRYPT_OPEN_ALGORITHM_PROVIDER_FLAGS(0)).is_err() {
            return None;
        }
        let mut out = [0u8; 32];
        let r = BCryptHash(alg, None, data, &mut out);
        let _ = BCryptCloseAlgorithmProvider(alg, 0);
        r.is_ok().then_some(out)
    }
}

#[cfg(not(windows))]
fn sha256(_data: &[u8]) -> Option<[u8; 32]> {
    None
}

/// SHA-256 of some bytes as lowercase hex.
fn sha256_hex(data: &[u8]) -> Option<String> {
    sha256(data).map(|h| h.iter().map(|b| format!("{b:02x}")).collect())
}

fn fetch_latest() -> Result<Release, String> {
    let txt = crate::net::get_text(&format!("https://api.github.com/repos/{REPO}/releases/latest")).map_err(|e| {
        if e.contains("404") {
            "no release published yet".to_string()
        } else {
            e
        }
    })?;
    let v: serde_json::Value = serde_json::from_str(&txt).map_err(|_| "GitHub answered strangely".to_string())?;
    let version = clean_version(v["tag_name"].as_str().ok_or("no version in GitHub's answer")?).ok_or("GitHub answered strangely")?;
    // Only this project's own release files are accepted (exact names, exact address start).
    let asset = |name: &str| -> Option<String> {
        v["assets"]
            .as_array()?
            .iter()
            .find(|x| x["name"].as_str() == Some(name))
            .and_then(|x| x["browser_download_url"].as_str())
            .filter(|u| is_release_asset(u, name))
            .map(str::to_string)
    };
    let setup_url = asset(&setup_name(&version));
    let sums_url = asset(SUMS_NAME);
    let sig_url = asset(SIG_NAME);
    let page = v["html_url"].as_str().filter(|p| good_page(p)).unwrap_or(LATEST_PAGE).to_string();
    Ok(Release { version, setup_url, sums_url, sig_url, page })
}

/// Checks in the background if the last check is older than `every` (or `force`).
pub fn check(every: Duration, force: bool) {
    let Ok(mut g) = STATE.lock() else { return };
    let s = g.get_or_insert_with(State::default);
    if s.busy || (!force && s.checked_at.map(|t| t.elapsed() < every).unwrap_or(false)) {
        return;
    }
    s.busy = true;
    let _ = std::thread::Builder::new().name("update-check".into()).spawn(|| {
        let r = std::panic::catch_unwind(fetch_latest).unwrap_or_else(|_| Err("the update check failed".into()));
        if let Ok(mut g) = STATE.lock() {
            let s = g.get_or_insert_with(State::default);
            s.busy = false;
            s.checked_at = Some(Instant::now());
            match r {
                Ok(rel) => {
                    s.error = None;
                    s.newer = newer_than(&rel.version, env!("CARGO_PKG_VERSION")).then_some(rel);
                }
                Err(e) => {
                    crate::storage::log_line(&format!("update check: {e}"));
                    s.error = Some(e);
                }
            }
        }
        #[cfg(windows)]
        crate::runloop::wake_after(Duration::ZERO);
    });
}

/// (a newer release if there is one, the last error, checking now, the install note).
pub fn status() -> (Option<Release>, Option<String>, bool, Option<String>) {
    STATE
        .lock()
        .ok()
        .and_then(|g| g.as_ref().map(|s| (s.newer.clone(), s.error.clone(), s.busy, s.install_note.clone())))
        .unwrap_or((None, None, false, None))
}

fn set_note(n: Option<String>) {
    if let Ok(mut g) = STATE.lock() {
        g.get_or_insert_with(State::default).install_note = n;
    }
    #[cfg(windows)]
    crate::runloop::wake_after(Duration::ZERO);
}

fn is_portable() -> bool {
    std::env::current_exe().ok().and_then(|e| e.parent().map(|p| p.join("portable.txt").exists())).unwrap_or(false)
}

/// Only one install at a time (a second click while one runs does nothing).
static INSTALLING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// A new, empty folder for this run's download (%TEMP%\DesktopShepherd-update-<pid>-<time>).
fn fresh_folder() -> std::io::Result<std::path::PathBuf> {
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    let dir = std::env::temp_dir().join(format!("DesktopShepherd-update-{}-{stamp}", std::process::id()));
    std::fs::create_dir(&dir)?; // fails if it already exists: never reuse a folder
    Ok(dir)
}

/// Downloads the new setup file, checks it against the release's SHA-256 list and runs it (or
/// opens the release page for a portable copy).
pub fn install(rel: Release) {
    use std::sync::atomic::Ordering;
    if INSTALLING.swap(true, Ordering::SeqCst) {
        return;
    }
    let spawned = std::thread::Builder::new().name("update-install".into()).spawn(move || {
        let _ = std::panic::catch_unwind(|| install_now(rel));
        INSTALLING.store(false, Ordering::SeqCst);
    });
    if spawned.is_err() {
        INSTALLING.store(false, Ordering::SeqCst);
    }
}

fn open_page(url: &str) {
    // Only an address of this project's releases is ever opened.
    let url = if good_page(url) { url } else { LATEST_PAGE };
    #[cfg(windows)]
    unsafe {
        use windows::core::{w, HSTRING, PCWSTR};
        use windows::Win32::UI::Shell::ShellExecuteW;
        use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
        let _ = ShellExecuteW(None, w!("open"), &HSTRING::from(url), PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL);
    }
    let _ = url;
}

fn install_now(rel: Release) {
    let Some(version) = clean_version(&rel.version) else {
        open_page(&rel.page);
        return;
    };
    let setup = rel.setup_url.clone().filter(|u| good_setup_url(u, &version));
    let Some(url) = setup.filter(|_| !is_portable()) else {
        open_page(&rel.page);
        return;
    };
    let budget = Duration::from_secs(300);
    set_note(Some(crate::i18n::t("Downloading the update…").to_string()));
    let bytes = match crate::net::get_bytes_within(&url, 128 * 1024 * 1024, budget) {
        Ok(b) => b,
        Err(e) => {
            set_note(Some(format!("{}: {e}", crate::i18n::t("Could not download the update"))));
            open_page(&rel.page);
            return;
        }
    };
    if !(bytes.len() > 100_000 && bytes.starts_with(b"MZ")) {
        set_note(Some(crate::i18n::t("The downloaded file is not a program; opening the release page instead.").to_string()));
        open_page(&rel.page);
        return;
    }
    // The release's list of checksums must be there, signed with the project's own key, and
    // must agree; otherwise nothing is run.
    let fetch = |u: &Option<String>, name: &str| {
        u.as_deref().filter(|u| is_release_asset(u, name)).and_then(|u| crate::net::get_bytes_within(u, 64 * 1024, Duration::from_secs(60)).ok())
    };
    let sums = fetch(&rel.sums_url, SUMS_NAME);
    let sig = fetch(&rel.sig_url, SIG_NAME);
    let signed = match (&sums, &sig) {
        (Some(s), Some(g)) => signed_by_project(s, &String::from_utf8_lossy(g)),
        _ => false,
    };
    if !signed {
        crate::storage::log_line("update: the release's checksum list is missing or not signed by the project");
    }
    let expected = sums.filter(|_| signed).and_then(|b| find_sum(&String::from_utf8_lossy(&b), &setup_name(&version)));
    let verified = match (expected, sha256_hex(&bytes)) {
        (Some(want), Some(got)) => want == got,
        _ => false,
    };
    if !verified {
        crate::storage::log_line("update: the downloaded setup file could not be verified; not run");
        set_note(Some(crate::i18n::t("The downloaded update could not be verified; opening the release page instead.").to_string()));
        open_page(&rel.page);
        return;
    }
    let dir = match fresh_folder() {
        Ok(d) => d,
        Err(e) => {
            set_note(Some(format!("{}: {e}", crate::i18n::t("Could not save the update"))));
            return;
        }
    };
    let path = dir.join(setup_name(&version));
    if let Err(e) = std::fs::write(&path, &bytes) {
        set_note(Some(format!("{}: {e}", crate::i18n::t("Could not save the update"))));
        return;
    }
    set_note(None);
    // The setup asks, closes this copy and installs the new version.
    if let Err(e) = std::process::Command::new(&path).spawn() {
        set_note(Some(format!("{}: {e}", crate::i18n::t("Could not start the update"))));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions() {
        assert!(newer_than("0.2.0", "0.1.9"));
        assert!(newer_than("v1.10.0", "1.9.3"));
        assert!(newer_than("1.0.10", "1.0.9"));
        assert!(newer_than("v2.0.0", "1.0.32"));
        assert!(!newer_than("1.0.32", "2.0.0"));
        assert!(!newer_than("0.1.0", "0.1.0"));
        assert!(!newer_than("0.1", "0.1.0"));
    }

    #[test]
    fn version_names_are_safe() {
        assert_eq!(clean_version("v1.0.0-rc.1").as_deref(), Some("1.0.0-rc.1"));
        assert_eq!(clean_version("1.2.3").as_deref(), Some("1.2.3"));
        assert!(clean_version("1.0/../x").is_none());
        assert!(clean_version("1.0 0").is_none());
        assert!(clean_version("1.0*x").is_none());
        assert!(clean_version("").is_none());
        assert!(clean_version(&"1".repeat(41)).is_none());
        assert!(clean_version(&"1".repeat(40)).is_some());
    }

    #[test]
    fn only_our_release_files_are_accepted() {
        let ok = "https://github.com/radioactivetoy/DesktopShepherd/releases/download/v1.0.0/DesktopShepherd-Setup-1.0.0.exe";
        assert!(good_setup_url(ok, "1.0.0"));
        assert!(!good_setup_url(ok, "1.0.1")); // another version's name
        assert!(!good_setup_url(&ok.replace("radioactivetoy", "someone"), "1.0.0"));
        assert!(!good_setup_url(&ok.replace("https://", "http://"), "1.0.0"));
        assert!(!good_setup_url("https://github.com/radioactivetoy/DesktopShepherd/releases/download/v1.0.0/evil.exe", "1.0.0"));
        assert!(!good_setup_url("https://github.com/radioactivetoy/DesktopShepherd/releases/download/v1.0.0/x/DesktopShepherd-Setup-1.0.0.exe", "1.0.0"));
        assert!(!good_setup_url("https://github.com/radioactivetoy/DesktopShepherd/releases/download/../DesktopShepherd-Setup-1.0.0.exe", "1.0.0"));
        assert!(!good_setup_url("https://github.com.evil.com/radioactivetoy/DesktopShepherd/releases/download/v1/DesktopShepherd-Setup-1.0.0.exe", "1.0.0"));
        assert!(is_release_asset("https://github.com/radioactivetoy/DesktopShepherd/releases/download/v1.0.0/SHA256SUMS.txt", SUMS_NAME));
        assert!(good_page("https://github.com/radioactivetoy/DesktopShepherd/releases/tag/v1.0.0"));
        assert!(!good_page("https://evil.example/releases/"));
        assert!(!good_page("file:///C:/Windows/System32/calc.exe"));
    }

    #[test]
    fn checksum_list_is_read() {
        let h = "ab".repeat(32);
        let list = format!("{}  DesktopShepherd-Portable-1.0.0.zip\r\n{}  DesktopShepherd-Setup-1.0.0.exe\r\n", "cd".repeat(32), h.to_uppercase());
        assert_eq!(find_sum(&list, "DesktopShepherd-Setup-1.0.0.exe"), Some(h));
        assert_eq!(find_sum(&list, "other.exe"), None);
        assert_eq!(find_sum("short  DesktopShepherd-Setup-1.0.0.exe", "DesktopShepherd-Setup-1.0.0.exe"), None);
    }

    #[cfg(windows)]
    #[test]
    fn sha256_matches_known_value() {
        assert_eq!(sha256_hex(b"abc").as_deref(), Some("ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"));
    }

    #[cfg(windows)]
    #[test]
    fn only_the_project_key_signature_is_accepted() {
        // Signed on the owner's PC with the release key (scripts/sign-release.ps1 does the same).
        let data = b"abc  DesktopShepherd-Setup-9.9.9.exe\n";
        let sig = "494106a8975b506d14c7208490d498f1a79264bd1a1ec7eb73accf75f1314999e6b02fcae11aa113c08e3dbc0ef798dc563794e8ad6f3922f0de777eba6288f0";
        assert!(signed_by_project(data, sig));
        assert!(!signed_by_project(b"abd  DesktopShepherd-Setup-9.9.9.exe\n", sig));
        assert!(!signed_by_project(data, &sig.replace("4941", "4942")));
        assert!(!signed_by_project(data, "nonsense"));
    }
}

/// A check has finished at least once in this run.
pub fn checked() -> bool {
    STATE.lock().ok().and_then(|g| g.as_ref().map(|s| s.checked_at.is_some())).unwrap_or(false)
}
