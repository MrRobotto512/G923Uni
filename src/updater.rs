//! Built-in updater. Checks GitHub Releases for a newer version, downloads the
//! Windows exe, verifies its SHA-256 against the digest GitHub publishes for the
//! asset, swaps it in beside the running exe and restarts.
//!
//! Swap: Windows lets a running exe be renamed but not overwritten, so the
//! current exe becomes `<name>.old`, the download takes its name, and the next
//! start deletes the `.old` file (`cleanup_old`).

use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::io::Read;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

pub const REPO: &str = "MrRobotto512/G923Uni";
const ASSET_SUFFIX: &str = "-windows-x64.exe";

#[derive(Clone, Debug, PartialEq)]
pub enum State {
    Idle,
    Checking,
    UpToDate,
    Available(Release),
    Downloading { version: String, percent: u8 },
    /// Downloaded and swapped in; restart to finish.
    Ready { version: String },
    Failed(String),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Release {
    pub version: String,
    pub notes: String,
    pub url: String,
    pub asset_url: String,
    pub asset_size: u64,
    /// Lowercase hex SHA-256, when GitHub published one.
    pub sha256: Option<String>,
}

#[derive(Clone)]
pub struct Updater {
    state: Arc<Mutex<State>>,
}

impl Default for Updater {
    fn default() -> Self {
        Updater { state: Arc::new(Mutex::new(State::Idle)) }
    }
}

impl Updater {
    pub fn state(&self) -> State {
        self.state.lock().unwrap().clone()
    }

    fn set(&self, s: State) {
        *self.state.lock().unwrap() = s;
    }

    pub fn busy(&self) -> bool {
        matches!(self.state(), State::Checking | State::Downloading { .. })
    }

    /// Check for a newer release in the background.
    pub fn check(&self, include_prereleases: bool, on_done: impl FnOnce() + Send + 'static) {
        if self.busy() {
            return;
        }
        self.set(State::Checking);
        let me = self.clone();
        std::thread::spawn(move || {
            let s = match newest(include_prereleases) {
                Ok(Some(r)) if is_newer(&r.version, env!("CARGO_PKG_VERSION")) => State::Available(r),
                Ok(_) => State::UpToDate,
                Err(e) => State::Failed(e),
            };
            me.set(s);
            on_done();
        });
    }

    /// Download and swap in `release` in the background.
    pub fn install(&self, release: Release, on_progress: impl Fn() + Send + 'static) {
        if self.busy() {
            return;
        }
        self.set(State::Downloading { version: release.version.clone(), percent: 0 });
        let me = self.clone();
        std::thread::spawn(move || {
            let res = download_and_swap(&release, |p| {
                me.set(State::Downloading { version: release.version.clone(), percent: p });
                on_progress();
            });
            me.set(match res {
                Ok(()) => State::Ready { version: release.version.clone() },
                Err(e) => State::Failed(e),
            });
            on_progress();
        });
    }
}

/// Start the (already swapped-in) new exe and end this process.
pub fn restart() -> ! {
    if let Ok(exe) = std::env::current_exe() {
        let _ = std::process::Command::new(exe).spawn();
    }
    std::process::exit(0);
}

/// Remove the exe left behind by a previous update.
pub fn cleanup_old() {
    if let Ok(exe) = std::env::current_exe() {
        let _ = std::fs::remove_file(old_path(&exe));
    }
}

fn old_path(exe: &std::path::Path) -> PathBuf {
    let mut p = exe.as_os_str().to_owned();
    p.push(".old");
    PathBuf::from(p)
}

#[derive(Deserialize)]
struct GhRelease {
    tag_name: String,
    #[serde(default)]
    body: Option<String>,
    html_url: String,
    draft: bool,
    prerelease: bool,
    assets: Vec<GhAsset>,
}

#[derive(Deserialize)]
struct GhAsset {
    name: String,
    browser_download_url: String,
    size: u64,
    #[serde(default)]
    digest: Option<String>,
}

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_global(Some(std::time::Duration::from_secs(60)))
        .build()
        .into()
}

fn ua() -> String {
    format!("G923Uni/{}", env!("CARGO_PKG_VERSION"))
}

fn newest(include_prereleases: bool) -> Result<Option<Release>, String> {
    let url = format!("https://api.github.com/repos/{REPO}/releases?per_page=20");
    let mut resp = agent()
        .get(&url)
        .header("User-Agent", &ua())
        .header("Accept", "application/vnd.github+json")
        .call()
        .map_err(|e| format!("could not reach GitHub: {e}"))?;
    let body = resp.body_mut().read_to_string().map_err(|e| e.to_string())?;
    let releases: Vec<GhRelease> = serde_json::from_str(&body).map_err(|e| format!("unexpected reply from GitHub: {e}"))?;
    Ok(pick(releases, include_prereleases))
}

fn pick(releases: Vec<GhRelease>, include_prereleases: bool) -> Option<Release> {
    releases
        .into_iter()
        .filter(|r| !r.draft && (include_prereleases || !r.prerelease))
        .filter_map(|r| {
            let asset = r.assets.into_iter().find(|a| a.name.ends_with(ASSET_SUFFIX))?;
            let version = r.tag_name.trim_start_matches('v').to_string();
            parse_version(&version)?;
            Some(Release {
                version,
                notes: r.body.unwrap_or_default(),
                url: r.html_url,
                asset_url: asset.browser_download_url,
                asset_size: asset.size,
                sha256: asset
                    .digest
                    .and_then(|d| d.strip_prefix("sha256:").map(|h| h.to_ascii_lowercase())),
            })
        })
        .max_by(|a, b| parse_version(&a.version).cmp(&parse_version(&b.version)))
}

fn parse_version(v: &str) -> Option<(u32, u32, u32)> {
    let core = v.split(['-', '+']).next()?;
    let mut it = core.split('.').map(|p| p.parse::<u32>());
    let v = (it.next()?.ok()?, it.next().unwrap_or(Ok(0)).ok()?, it.next().unwrap_or(Ok(0)).ok()?);
    Some(v)
}

pub fn is_newer(candidate: &str, current: &str) -> bool {
    match (parse_version(candidate), parse_version(current)) {
        (Some(a), Some(b)) => a > b,
        _ => false,
    }
}

fn download_and_swap(r: &Release, progress: impl Fn(u8)) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let dir = exe.parent().ok_or("exe has no folder")?;
    let tmp = dir.join("g923uni.download");

    let mut resp = agent()
        .get(&r.asset_url)
        .header("User-Agent", &ua())
        .call()
        .map_err(|e| format!("download failed: {e}"))?;
    let mut reader = resp.body_mut().with_config().limit(200 * 1024 * 1024).reader();
    let mut bytes = Vec::with_capacity(r.asset_size as usize);
    let mut buf = [0u8; 64 * 1024];
    let mut last = 0u8;
    loop {
        let n = reader.read(&mut buf).map_err(|e| format!("download failed: {e}"))?;
        if n == 0 {
            break;
        }
        bytes.extend_from_slice(&buf[..n]);
        if r.asset_size > 0 {
            let p = (bytes.len() as u64 * 100 / r.asset_size).min(100) as u8;
            if p != last {
                last = p;
                progress(p);
            }
        }
    }
    if r.asset_size > 0 && bytes.len() as u64 != r.asset_size {
        return Err(format!("download incomplete ({} of {} bytes)", bytes.len(), r.asset_size));
    }
    if let Some(expected) = &r.sha256 {
        let got = hex::encode(Sha256::digest(&bytes));
        if &got != expected {
            return Err("downloaded file failed its checksum; nothing was changed".into());
        }
    }
    if bytes.len() < 2 || &bytes[..2] != b"MZ" {
        return Err("downloaded file is not a Windows program; nothing was changed".into());
    }

    std::fs::write(&tmp, &bytes).map_err(|e| format!("could not write the update: {e}"))?;
    let old = old_path(&exe);
    let _ = std::fs::remove_file(&old);
    std::fs::rename(&exe, &old).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        format!("could not replace the running exe (is the folder read-only?): {e}")
    })?;
    if let Err(e) = std::fs::rename(&tmp, &exe) {
        // Put the original back so the app still starts.
        let _ = std::fs::rename(&old, &exe);
        let _ = std::fs::remove_file(&tmp);
        return Err(format!("could not install the update: {e}"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions() {
        assert!(is_newer("0.2.0", "0.1.0"));
        assert!(is_newer("1.0", "0.9.9"));
        assert!(!is_newer("0.1.0", "0.1.0"));
        assert!(!is_newer("0.1.0-beta", "0.1.0"));
        assert!(!is_newer("garbage", "0.1.0"));
    }

    #[test]
    fn picks_newest_with_exe() {
        let json = r#"[
          {"tag_name":"v0.3.0","body":"","html_url":"u","draft":true,"prerelease":false,
           "assets":[{"name":"g923uni-v0.3.0-windows-x64.exe","browser_download_url":"d","size":1}]},
          {"tag_name":"v0.2.0","body":"notes","html_url":"u2","draft":false,"prerelease":true,
           "assets":[{"name":"g923uni-v0.2.0-windows-x64.exe","browser_download_url":"d2","size":5,"digest":"sha256:ABC"}]},
          {"tag_name":"v0.1.0","body":"","html_url":"u1","draft":false,"prerelease":false,
           "assets":[{"name":"g923uni-v0.1.0-windows-x64.exe","browser_download_url":"d1","size":3}]}
        ]"#;
        let rels: Vec<GhRelease> = serde_json::from_str(json).unwrap();
        let r = pick(rels, true).unwrap();
        assert_eq!(r.version, "0.2.0");
        assert_eq!(r.sha256.as_deref(), Some("abc"));
        let rels: Vec<GhRelease> = serde_json::from_str(json).unwrap();
        assert_eq!(pick(rels, false).unwrap().version, "0.1.0");
    }
}
