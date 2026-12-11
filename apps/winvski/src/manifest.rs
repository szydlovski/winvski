//! The catalog: `manifest.json` from the website, trusted only with a valid ed25519 signature.
//!
//! The signature sits next to the manifest as `manifest.json.sig`: the 64-byte signature over
//! the exact bytes of `manifest.json`, hex-encoded on one line (see `tools/winvski-sign`). The
//! public key is compiled in, so a hacked website or CDN can't publish a catalog the manager
//! accepts, and every download is then pinned by the sha256 inside that signed catalog.

use std::cmp::Ordering;

use ed25519_compact::{PublicKey, Signature};
use serde::{Deserialize, Serialize};

use crate::net;

pub const DEFAULT_SOURCE: &str = "https://szydlovski.github.io/winvski/manifest.json";
pub const SOURCE_ENV: &str = "WINVSKI_MANIFEST";
/// The newest manifest schema this build understands.
pub const SCHEMA: u32 = 1;

const PUBLIC_KEY_HEX: &str = include_str!("../keys/manifest.pub");

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Manifest {
    pub schema: u32,
    pub generated: String,
    pub apps: Vec<AppEntry>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct AppEntry {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub tagline: String,
    #[serde(default)]
    pub admin: bool,
    #[serde(default = "default_kind")]
    pub kind: String,
    pub latest: Release,
}

fn default_kind() -> String {
    "app".into()
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Release {
    pub version: String,
    #[serde(default)]
    pub date: Option<String>,
    pub url: String,
    pub sha256: String,
    #[serde(default)]
    pub size: Option<u64>,
    #[serde(default)]
    pub notes: Option<String>,
}

impl AppEntry {
    pub fn exe_name(&self) -> String {
        format!("{}.exe", self.id)
    }
}

/// Where the manifest comes from: `--manifest <url-or-path>`, then `WINVSKI_MANIFEST`, then the
/// website.
pub fn source_from_env() -> String {
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        if arg == "--manifest" {
            if let Some(v) = args.next() {
                return v;
            }
        } else if let Some(v) = arg.strip_prefix("--manifest=") {
            return v.to_string();
        }
    }
    match std::env::var(SOURCE_ENV) {
        Ok(v) if !v.trim().is_empty() => v.trim().to_string(),
        _ => DEFAULT_SOURCE.to_string(),
    }
}

fn signature_location(source: &str) -> String {
    match source.find(['?', '#']) {
        Some(i) if net::is_remote(source) => format!("{}.sig{}", &source[..i], &source[i..]),
        _ => format!("{source}.sig"),
    }
}

/// Downloads, verifies and parses the manifest. Nothing in it is looked at before the signature
/// checks out.
pub fn load(source: &str) -> Result<Manifest, String> {
    let bytes = net::fetch(source, None)?;
    let sig = net::fetch(&signature_location(source), None)
        .map_err(|e| format!("The manifest has no signature ({e})."))?;
    verify(&bytes, &sig)?;
    parse(&bytes)
}

pub fn verify(manifest: &[u8], signature_file: &[u8]) -> Result<(), String> {
    let key = from_hex(PUBLIC_KEY_HEX.trim())
        .and_then(|b| PublicKey::from_slice(&b).ok())
        .expect("keys/manifest.pub must hold a hex ed25519 public key");
    let text = std::str::from_utf8(signature_file).unwrap_or("").trim();
    let sig = from_hex(text)
        .and_then(|b| Signature::from_slice(&b).ok())
        .ok_or("The manifest signature is malformed.")?;
    key.verify(manifest, &sig)
        .map_err(|_| "The manifest signature is not valid. Refusing to trust this catalog.".to_string())
}

pub fn parse(bytes: &[u8]) -> Result<Manifest, String> {
    let manifest: Manifest =
        serde_json::from_slice(bytes).map_err(|e| format!("The manifest could not be read: {e}"))?;
    if manifest.schema > SCHEMA {
        return Err(format!(
            "The catalog uses manifest schema {}; this winvski understands {SCHEMA}. Download a newer winvski from the website.",
            manifest.schema
        ));
    }
    for app in &manifest.apps {
        // The id becomes a file name, so keep it boring.
        let ok_id = !app.id.is_empty()
            && app.id.len() <= 40
            && app.id.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
        if !ok_id {
            return Err(format!("The manifest has an invalid tool id {:?}.", app.id));
        }
        if from_hex(&app.latest.sha256).is_none_or(|b| b.len() != 32) {
            return Err(format!("The manifest entry for {} has no valid sha256.", app.id));
        }
    }
    Ok(manifest)
}

// ---------------------------------------------------------------------------
// Versions
// ---------------------------------------------------------------------------

/// Compares dotted versions numerically (`0.10.0` > `0.9.3`); a pre-release (`1.0.0-beta`) sorts
/// before its release.
pub fn compare_versions(a: &str, b: &str) -> Ordering {
    let split = |v: &str| {
        let v = v.trim().trim_start_matches(['v', 'V']);
        let (core, pre) = match v.split_once(['-', '+']) {
            Some((c, p)) => (c, Some(p.to_string())),
            None => (v, None),
        };
        let mut nums: Vec<u64> = core.split('.').map(|p| p.parse().unwrap_or(0)).collect();
        while nums.len() > 1 && nums.last() == Some(&0) {
            nums.pop();
        }
        (nums, pre)
    };
    let (an, ap) = split(a);
    let (bn, bp) = split(b);
    an.cmp(&bn).then_with(|| match (ap, bp) {
        (None, None) => Ordering::Equal,
        (None, Some(_)) => Ordering::Greater,
        (Some(_), None) => Ordering::Less,
        (Some(x), Some(y)) => x.cmp(&y),
    })
}

pub fn is_newer(candidate: &str, current: &str) -> bool {
    compare_versions(candidate, current) == Ordering::Greater
}

// ---------------------------------------------------------------------------
// Hex
// ---------------------------------------------------------------------------

pub fn to_hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

pub fn from_hex(s: &str) -> Option<Vec<u8>> {
    if s.len() % 2 != 0 || !s.is_ascii() {
        return None;
    }
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).ok()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions() {
        assert!(is_newer("0.10.0", "0.9.3"));
        assert!(is_newer("1.0.0", "1.0.0-beta"));
        assert!(!is_newer("1.0", "1.0.0"));
        assert!(!is_newer("0.2.0", "0.2.0"));
        assert!(is_newer("0.2.1", "v0.2.0"));
    }

    #[test]
    fn example_manifest_is_signed_with_the_compiled_key() {
        let m = include_bytes!("../examples/manifest.json");
        let s = include_bytes!("../examples/manifest.json.sig");
        verify(m, s).unwrap();
        parse(m).unwrap();
        let mut tampered = m.to_vec();
        let i = tampered.iter().position(|&b| b == b'0').unwrap();
        tampered[i] = b'1';
        assert!(verify(&tampered, s).is_err());
    }

    #[test]
    fn rejects_path_like_ids() {
        let bad = br#"{"schema":1,"generated":"x","apps":[{"id":"..\\evil","name":"x","latest":{"version":"1","url":"a","sha256":"00"}}]}"#;
        assert!(parse(bad).is_err());
    }
}
