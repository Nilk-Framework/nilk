//! `Nilk.toml`: how an app is packaged. It sits next to the app crate's
//! `Cargo.toml`.

use std::path::Path;

use anyhow::{Context, Result, bail};
use serde::Deserialize;

pub const FILE: &str = "Nilk.toml";

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    pub app: App,
    #[serde(default)]
    pub android: Android,
    #[serde(default)]
    pub ios: Ios,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct App {
    /// Shown under the app icon.
    pub name: String,
    /// Reverse-DNS id: Android `applicationId`, iOS bundle id.
    pub id: String,
    #[serde(default = "default_version")]
    pub version: String,
    /// Android `versionCode`, iOS `CFBundleVersion`.
    #[serde(default = "default_build")]
    pub build: u32,
    /// The URL schemes that open the app (deep links), like `"notes"` for
    /// `notes://edit/5`.
    #[serde(default)]
    pub url_schemes: Vec<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Android {
    #[serde(default = "default_min_sdk")]
    pub min_sdk: u32,
    /// `<uses-permission>`s the app needs, beside its plugins' ones, like
    /// "android.permission.CAMERA".
    #[serde(default)]
    pub permissions: Vec<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Ios {
    #[serde(default = "default_deployment_target")]
    pub deployment_target: String,
    #[serde(default)]
    pub team_id: String,
    /// Info.plist entries, like `NSCameraUsageDescription`; they win over
    /// the plugins' ones.
    #[serde(default)]
    pub info: std::collections::BTreeMap<String, String>,
}

fn default_version() -> String {
    "0.1.0".into()
}
fn default_build() -> u32 {
    1
}
/// Nilk's Android backend needs API 24.
pub const MIN_SDK_FLOOR: u32 = 24;
fn default_min_sdk() -> u32 {
    MIN_SDK_FLOOR
}
fn default_deployment_target() -> String {
    "15.0".into()
}

impl Default for Android {
    fn default() -> Self {
        Android {
            min_sdk: default_min_sdk(),
            permissions: Vec::new(),
        }
    }
}

impl Default for Ios {
    fn default() -> Self {
        Ios {
            deployment_target: default_deployment_target(),
            team_id: String::new(),
            info: Default::default(),
        }
    }
}

impl Config {
    pub fn load(dir: &Path) -> Result<Config> {
        let path = dir.join(FILE);
        let text = std::fs::read_to_string(&path)
            .with_context(|| format!("reading {}", path.display()))?;
        Config::parse(&text).with_context(|| format!("in {}", path.display()))
    }

    pub fn parse(text: &str) -> Result<Config> {
        let config: Config = toml::from_str(text)?;
        config.validate()?;
        Ok(config)
    }

    fn validate(&self) -> Result<()> {
        if self.app.name.trim().is_empty() {
            bail!("app.name is empty");
        }
        check_app_id(&self.app.id)?;
        if self.app.build == 0 {
            bail!("app.build must be 1 or more");
        }
        for scheme in &self.app.url_schemes {
            check_url_scheme(scheme)?;
        }
        if self.android.min_sdk < MIN_SDK_FLOOR {
            bail!(
                "android.min_sdk is {}, but Nilk needs {MIN_SDK_FLOOR} or more",
                self.android.min_sdk
            );
        }
        Ok(())
    }
}

/// A valid id for both platforms: two or more dot-separated parts, each a
/// letter followed by letters, digits or `_` (Android's rule, which is the
/// stricter one).
pub fn check_app_id(id: &str) -> Result<()> {
    let parts: Vec<&str> = id.split('.').collect();
    let part_ok = |p: &&str| {
        let mut chars = p.chars();
        chars.next().is_some_and(|c| c.is_ascii_alphabetic())
            && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
    };
    if parts.len() < 2 || !parts.iter().all(part_ok) {
        bail!(
            "app.id {id:?} is not a valid app id: use reverse-DNS form like \
             \"com.example.my_app\" (letters, digits and _, each part starting with a letter)"
        );
    }
    Ok(())
}

/// A custom URL scheme: a lowercase letter followed by lowercase letters,
/// digits, `+`, `-` or `.` (Android matches schemes case-sensitively).
/// `http` and `https` would need verified app links, which Nilk doesn't
/// make.
pub fn check_url_scheme(scheme: &str) -> Result<()> {
    let mut chars = scheme.chars();
    let ok = chars.next().is_some_and(|c| c.is_ascii_lowercase())
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || "+-.".contains(c));
    if !ok {
        bail!(
            "app.url_schemes: {scheme:?} is not a URL scheme: use lowercase letters, digits, \
             +, - and ., starting with a letter, without \"://\" (like \"notes\")"
        );
    }
    if scheme == "http" || scheme == "https" {
        bail!("app.url_schemes: {scheme} links need app links, which Nilk doesn't make yet");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn minimal_config_gets_defaults() {
        let c = Config::parse("[app]\nname = \"Hi\"\nid = \"com.example.hi\"\n").unwrap();
        assert_eq!(c.app.version, "0.1.0");
        assert_eq!(c.app.build, 1);
        assert_eq!(c.android.min_sdk, 24);
        assert_eq!(c.ios.deployment_target, "15.0");
    }

    #[test]
    fn rejects_bad_ids_and_fields() {
        for id in ["hi", "com.1example", "com.my-app", "com..x", ""] {
            let text = format!("[app]\nname = \"Hi\"\nid = \"{id}\"\n");
            assert!(Config::parse(&text).is_err(), "{id}");
        }
        let typo = "[app]\nname = \"Hi\"\nid = \"a.b\"\nversoin = \"1\"\n";
        let err = format!("{:#}", Config::parse(typo).unwrap_err());
        assert!(err.contains("versoin"), "{err}");
        let low = "[app]\nname = \"Hi\"\nid = \"a.b\"\n[android]\nmin_sdk = 21\n";
        assert!(Config::parse(low).is_err());
    }

    #[test]
    fn app_permissions_and_info() {
        let c = Config::parse(
            "[app]\nname = \"Hi\"\nid = \"a.b\"\n\
             [android]\npermissions = [\"android.permission.CAMERA\"]\n\
             [ios]\ninfo = { NSCameraUsageDescription = \"Scans notes\" }\n",
        )
        .unwrap();
        assert_eq!(c.android.permissions, ["android.permission.CAMERA"]);
        assert_eq!(c.ios.info["NSCameraUsageDescription"], "Scans notes");
    }

    #[test]
    fn url_schemes() {
        let c = Config::parse(
            "[app]\nname = \"Hi\"\nid = \"a.b\"\nurl_schemes = [\"notes\", \"my-app2\"]\n",
        )
        .unwrap();
        assert_eq!(c.app.url_schemes, ["notes", "my-app2"]);
        for bad in ["Notes", "notes://", "2go", "", "https"] {
            let text = format!("[app]\nname = \"Hi\"\nid = \"a.b\"\nurl_schemes = [\"{bad}\"]\n");
            assert!(Config::parse(&text).is_err(), "{bad}");
        }
    }
}
