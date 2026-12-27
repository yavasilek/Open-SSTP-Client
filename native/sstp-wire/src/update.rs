//! Interpret only stable tags of this fork. GitHub's numeric repository ID
//! survives renames. Neither a release body nor an asset URL controls the host.
use serde::Deserialize;
use serde_json::{json, Value};

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    prerelease: bool,
    draft: bool,
    html_url: String,
}

pub(super) fn version(s: &str) -> Option<[u32; 3]> {
    let mut numbers = s.split('.').map(|p| {
        if p.is_empty()
            || (p.len() > 1 && p.starts_with('0'))
            || !p.bytes().all(|c| c.is_ascii_digit())
        {
            return None;
        }
        p.parse().ok()
    });
    let v = [numbers.next()??, numbers.next()??, numbers.next()??];
    numbers.next().is_none().then_some(v)
}

pub fn plan(raw: &[u8], installed: &str, arm64: bool) -> Option<Value> {
    let release: Release = serde_json::from_slice(raw).ok()?;
    if release.prerelease || release.draft {
        return Some(json!({}));
    }
    let tag = &release.tag_name;
    let v = tag.strip_prefix('v')?;
    if version(v)? <= version(installed)? {
        return Some(json!({}));
    }
    let repo = release
        .html_url
        .strip_prefix("https://github.com/yavasilek/")?
        .strip_suffix(&format!("/releases/tag/{tag}"))?;
    if repo.is_empty()
        || !repo
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    {
        return None;
    }
    let base = format!("https://raw.githubusercontent.com/yavasilek/{repo}/{tag}/downloads/");
    let suffix = if arm64 { "-arm64" } else { "" };
    Some(json!({
        "version":v,
        "name":format!("Open-SSTP-{v}{suffix}.apk"),
        "base":base,
        "sums":format!("SHA256SUMS-{v}.txt")
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn release(tag: &str, repo: &str) -> Value {
        json!({"tag_name":tag,"draft":false,"prerelease":false,
        "html_url":format!("https://github.com/{repo}/releases/tag/{tag}")})
    }
    fn run(r: &Value, arm: bool) -> Option<Value> {
        plan(r.to_string().as_bytes(), "1.10.5", arm)
    }
    #[test]
    fn newer_stable_version_and_repository_rename() {
        let r = release("v1.10.10", "yavasilek/Open-SSTP-Client-Rust");
        assert_eq!(
            run(&r, true).unwrap()["name"],
            "Open-SSTP-1.10.10-arm64.apk"
        );
        assert_eq!(run(&r, false).unwrap()["name"], "Open-SSTP-1.10.10.apk");
        assert_eq!(
            run(&r, false).unwrap()["base"],
            "https://raw.githubusercontent.com/yavasilek/Open-SSTP-Client-Rust/v1.10.10/downloads/"
        );
    }
    #[test]
    fn no_downgrades_drafts_or_prereleases() {
        for tag in ["v1.10.5", "v1.9.9"] {
            assert_eq!(
                run(&release(tag, "yavasilek/Open-SSTP-Client-Rust"), true),
                Some(json!({}))
            );
        }
        for flag in ["prerelease", "draft"] {
            let mut r = release("v2.0.0", "yavasilek/Open-SSTP-Client-Rust");
            r[flag] = Value::Bool(true);
            assert_eq!(run(&r, true), Some(json!({})));
        }
    }
    #[test]
    fn malformed_release_links_are_rejected() {
        for tag in ["v9.0.0-rc1", "v9.0.0/../x", "v3.4", "v9.00.1", "v+3.0.0"] {
            assert!(run(&release(tag, "yavasilek/Open-SSTP-Client-Rust"), true).is_none());
        }
        for path in [
            "other/repo",
            "yavasilek/x/y",
            "yavasilek/..",
            "yavasilek/a?x",
        ] {
            assert!(run(&release("v1.11.0", path), true).is_none());
        }
    }
}
