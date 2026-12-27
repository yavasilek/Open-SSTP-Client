//! Stable update policy, downloads, staging and verification. Android only
//! supplies HTTPS transport and PackageManager's verified package metadata.
use crate::update::{plan, version};
use serde::Deserialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeSet,
    fs,
    io::Read,
    path::{Path, PathBuf},
};

const LATEST: &str = "https://api.github.com/repositories/1487729565/releases/latest";
const MAX_APK: usize = 32 * 1024 * 1024;
const DAY: i64 = 86_400_000;

#[derive(Default, Clone)]
pub struct Policy {
    pub installed: String,
    pub version: String,
    pub from: i32,
    pub build: i32,
    pub enabled: bool,
    pub unattended: bool,
    pub vpn: bool,
    pub sdk: i32,
    pub last: i64,
    pub now: i64,
    pub directory: PathBuf,
}

impl Policy {
    pub fn automatic(&self) -> bool {
        self.sdk >= 31 && self.enabled && self.unattended
    }
    pub fn evaluate(&self) -> Value {
        let newer =
            matches!((version(&self.version), version(&self.installed)), (Some(a),Some(b)) if a>b);
        let ready = self.from == self.build
            && newer
            && self
                .directory
                .join(format!("{}.apk", self.version))
                .is_file();
        json!({
            "ready": if ready { &self.version } else { "" },
            "period": if self.enabled { DAY } else { 0 },
            "due": self.enabled && !(0..DAY).contains(&self.now.saturating_sub(self.last)),
            "submit": ready && self.automatic() && !self.vpn
        })
    }
}

#[derive(Deserialize)]
struct Package {
    package: String,
    name: String,
    code: i64,
    signers: BTreeSet<String>,
}

fn compatible(metadata: &[u8], expected: &str) -> bool {
    let Ok([installed, apk]) = serde_json::from_slice::<[Package; 2]>(metadata) else {
        return false;
    };
    !installed.package.is_empty()
        && installed.package == apk.package
        && apk.name == expected
        && apk.code > installed.code
        && !installed.signers.is_empty()
        && !installed.signers.contains("")
        && installed.signers == apk.signers
}

fn checksum(raw: &[u8], name: &str) -> Option<String> {
    let mut matches = std::str::from_utf8(raw).ok()?.lines().filter_map(|line| {
        let (hash, file) = line.trim().split_once(char::is_whitespace)?;
        (file.trim_start() == name).then_some(hash)
    });
    let hash = matches.next()?;
    (matches.next().is_none() && hash.len() == 64 && hash.bytes().all(|c| c.is_ascii_hexdigit()))
        .then(|| hash.to_ascii_lowercase())
}

pub trait Platform {
    // For APK downloads stream directly to the private staging file.
    fn download(&mut self, url: &str, file: Option<&Path>, limit: usize) -> Option<Vec<u8>>;
    fn metadata(&mut self, file: &Path) -> Option<Vec<u8>>;
    fn progress(&mut self, state: &str) -> bool;
}

pub struct Request {
    pub directory: PathBuf,
    pub installed: String,
    pub arm64: bool,
    pub cached: String,
    pub hash: String,
    pub verify_only: bool,
}

#[derive(Deserialize)]
struct Plan {
    version: String,
    base: String,
    name: String,
    sums: String,
}

#[derive(Debug, PartialEq)]
enum Error {
    Failed,
    Invalid,
    Cancelled,
}
use Error::*;

fn verify(platform: &mut impl Platform, path: &Path, v: &str, hash: &str) -> Result<(), Error> {
    if !stream_verified(path, hash, |_| true)
        || !compatible(&platform.metadata(path).ok_or(Invalid)?, v)
    {
        return Err(Invalid);
    }
    Ok(())
}

// Also check the exact bytes written into an uncommitted PackageInstaller
// session. The caller must abandon the session on any error or mismatch.
pub fn stream_verified(path: &Path, hash: &str, mut write: impl FnMut(&[u8]) -> bool) -> bool {
    let Ok(mut file) = fs::File::open(path) else {
        return false;
    };
    let Ok(metadata) = file.metadata() else {
        return false;
    };
    if !(1..=MAX_APK as u64).contains(&metadata.len()) {
        return false;
    }
    let mut sha = Sha256::new();
    let mut buffer = [0u8; crate::android_io::CHUNK];
    let mut remaining = metadata.len() as usize;
    loop {
        let Ok(n) = file.read(&mut buffer) else {
            return false;
        };
        if n == 0 {
            break;
        }
        if n > remaining || !write(&buffer[..n]) {
            return false;
        }
        remaining -= n;
        sha.update(&buffer[..n]);
    }
    remaining == 0 && format!("{:x}", sha.finalize()) == hash
}

fn fetch(
    platform: &mut impl Platform,
    p: &Plan,
    directory: &Path,
    target: &Path,
) -> Result<String, Error> {
    let sums = platform
        .download(&format!("{}{}", p.base, p.sums), None, 16384)
        .ok_or(Failed)?;
    let hash = checksum(&sums, &p.name).ok_or(Invalid)?;
    fs::create_dir_all(directory).map_err(|_| Failed)?;
    // The updater runs on one serialized worker. Use an APK suffix so
    // PackageManager can read it. Never publish a partially verified file.
    let tmp = directory.join("pending.apk");
    let result = (|| {
        platform
            .download(&format!("{}{}", p.base, p.name), Some(&tmp), MAX_APK)
            .ok_or(Failed)?;
        verify(platform, &tmp, &p.version, &hash)?;
        fs::rename(&tmp, target).map_err(|_| Failed)?;
        Ok(hash)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result
}

fn execute(platform: &mut impl Platform, req: Request) -> Result<Value, Error> {
    let cached = |v: &str| req.directory.join(format!("{v}.apk"));
    if req.verify_only {
        if version(&req.cached).ok_or(Invalid)? <= version(&req.installed).ok_or(Invalid)? {
            return Err(Invalid);
        }
        verify(platform, &cached(&req.cached), &req.cached, &req.hash)?;
        return Ok(json!({"status":"verified"}));
    }
    let raw = platform.download(LATEST, None, 512 * 1024).ok_or(Failed)?;
    let release = plan(&raw, &req.installed, req.arm64).ok_or(Invalid)?;
    if !platform.progress(if release.get("version").is_some() {
        "downloading"
    } else {
        "current"
    }) {
        return Err(Cancelled);
    }
    if release.get("version").is_none() {
        return Ok(json!({"status":"current"}));
    }
    let p: Plan = serde_json::from_value(release).map_err(|_| Invalid)?;
    let target = cached(&p.version);
    let hash = if req.cached == p.version {
        verify(platform, &target, &p.version, &req.hash)?;
        req.hash
    } else {
        fetch(platform, &p, &req.directory, &target)?
    };
    cleanup_installed(&req.directory, &req.installed);
    Ok(json!({"status":"ready","version":p.version,"hash":hash}))
}

// Never delete a newer download awaiting installation.
pub fn cleanup_installed(directory: &Path, installed: &str) {
    let (Some(current), Ok(entries)) = (version(installed), fs::read_dir(directory)) else {
        return;
    };
    for entry in entries.flatten() {
        if entry
            .file_name()
            .to_str()
            .and_then(|s| s.strip_suffix(".apk"))
            .and_then(version)
            .is_some_and(|v| v <= current)
        {
            let _ = fs::remove_file(entry.path());
        }
    }
}
pub fn run(platform: &mut impl Platform, req: Request) -> Value {
    let result = execute(platform, req);
    result.unwrap_or_else(|err| {
        json!({"status":match err {
            Invalid => "invalid", Failed => "failed", Cancelled => ""
        }})
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cleanup_only_removes_installed_versions() {
        let dir = std::env::temp_dir().join(format!("osc-cache-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let files = [
            "1.10.11.apk",
            "1.10.12.apk",
            "1.10.13.apk",
            "pending.apk",
            "other.apk",
            "1.0.0.zip",
        ];
        for name in files {
            fs::write(dir.join(name), b"x").unwrap();
        }
        cleanup_installed(&dir, "1.10.12");
        for (i, name) in files.iter().enumerate() {
            assert_eq!(dir.join(name).exists(), i >= 2);
        }
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn requires_exactly_one_sha256_for_the_selected_abi() {
        let sha = "ab".repeat(32);
        let sums = format!("{sha}  app.apk");
        assert_eq!(
            checksum(
                format!(
                    "{}\r\n{sha}  app-arm.apk",
                    sums.to_uppercase().replace("APP.APK", "app.apk")
                )
                .as_bytes(),
                "app.apk"
            ),
            Some(sha)
        );
        for bad in [
            "00  app.apk".to_string(),
            format!("{sums}\n{sums}"),
            format!("{sums}.old"),
        ] {
            assert_eq!(checksum(bad.as_bytes(), "app.apk"), None);
        }
    }

    #[test]
    fn reject_wrong_or_missing_signers_and_downgrades() {
        let old = json!({"package":"osc","code":60,"name":"1.10.8","signers":["a","b"]});
        let new = json!({"package":"osc","code":61,"name":"1.10.9","signers":["b","a"]});
        let accept = |p: &Value| compatible(json!([old, p]).to_string().as_bytes(), "1.10.9");
        assert!(accept(&new));
        for (key, value) in [
            ("package", json!("other")),
            ("code", json!(60)),
            ("name", json!("1.10.8")),
            ("signers", json!([])),
            ("signers", json!(["b"])),
            ("signers", json!(["c", "a"])),
        ] {
            let mut apk = new.clone();
            apk[key] = value;
            assert!(!accept(&apk));
        }
    }

    #[test]
    fn scheduling_handles_clock_rollback_and_opt_out() {
        let mut p = Policy {
            installed: "1.0.0".into(),
            version: "../2.0.0".into(),
            from: 10,
            build: 10,
            enabled: true,
            unattended: true,
            vpn: false,
            sdk: 33,
            last: 1000,
            now: 1000,
            directory: PathBuf::new(),
        };
        assert_eq!(p.evaluate()["ready"], "");
        assert_eq!(p.evaluate()["due"], false);
        p.now += DAY;
        assert_eq!(p.evaluate()["due"], true);
        p.now = 0;
        assert_eq!(p.evaluate()["due"], true);
        p.enabled = false;
        assert_eq!(p.evaluate()["due"], false);
        assert_eq!(p.evaluate()["period"], 0);
    }
}
