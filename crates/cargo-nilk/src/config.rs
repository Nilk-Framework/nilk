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
    /// For apps using nilk-web3.
    #[serde(default)]
    pub web3: Option<Web3>,
    /// The splash screen shown while the app starts.
    #[serde(default)]
    pub splash: Option<Splash>,
}

/// `[splash]`: what the window shows between launch and the first frame.
/// Paths are relative to `Nilk.toml`.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Splash {
    /// `"#RRGGBB"`.
    pub background: String,
    /// A PNG, centred. Android 12+ shows it as the splash icon.
    #[serde(default)]
    pub image: Option<String>,
    /// The background in dark mode (default: `background`).
    #[serde(default)]
    pub dark_background: Option<String>,
    /// The image in dark mode (default: `image`).
    #[serde(default)]
    pub dark_image: Option<String>,
}

/// `[web3]`: what the build checks for nilk-web3.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Web3 {
    /// The scheme wallets return to (`Web3Config::redirect_scheme`). It
    /// must be one of `app.url_schemes`.
    pub redirect_scheme: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct App {
    /// Shown under the app icon.
    pub name: String,
    /// Reverse-DNS id: Android `applicationId`. iOS uses
    /// [`App::ios_bundle_id`].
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
    /// The app icon: a square PNG of 1024 px or more, relative to
    /// `Nilk.toml`. See `[android.icon]` for the adaptive parts.
    #[serde(default)]
    pub icon: Option<String>,
}

impl App {
    /// The iOS bundle id: `id` with each `_` as `-`, since bundle ids
    /// can't have `_`. `check_app_id` rejects `-`, so two ids never get
    /// the same bundle id.
    pub fn ios_bundle_id(&self) -> String {
        self.id.replace('_', "-")
    }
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
    /// Shrink and optimize release builds' Kotlin and Java code with R8.
    /// Turn it off if a plugin's code finds classes by name (reflection)
    /// without keeping them.
    #[serde(default = "default_true")]
    pub minify: bool,
    /// `[android.icon]`: the adaptive icon's layers, instead of centring
    /// `app.icon` on a background.
    #[serde(default)]
    pub icon: Option<AndroidIcon>,
}

/// `[android.icon]`: an adaptive icon (Android 8+). Paths are relative to
/// `Nilk.toml`.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AndroidIcon {
    /// Square art; the middle 61% (264 of 432) is always visible, the rest
    /// may be cropped by the launcher's mask.
    pub foreground: String,
    /// A colour (`"#RRGGBB"`) or a square image.
    pub background: String,
    /// A one-colour version for themed icons (Android 13+).
    #[serde(default)]
    pub monochrome: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Ios {
    #[serde(default = "default_deployment_target")]
    pub deployment_target: String,
    #[serde(default)]
    pub team_id: String,
    /// Info.plist entries, like `NSCameraUsageDescription`: a string,
    /// which wins over the plugins' ones, or a list of strings, merged
    /// with theirs.
    #[serde(default)]
    pub info: std::collections::BTreeMap<String, crate::plugins::InfoValue>,
    /// `[ios.icon]`: the iOS 18 dark and tinted forms of `app.icon`.
    #[serde(default)]
    pub icon: Option<IosIcon>,
}

/// `[ios.icon]`. Paths are relative to `Nilk.toml`.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct IosIcon {
    /// For the dark home screen. Keep its background see-through and iOS
    /// draws its own dark one behind it.
    #[serde(default)]
    pub dark: Option<String>,
    /// A greyscale version that iOS colours with the user's tint.
    #[serde(default)]
    pub tinted: Option<String>,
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
fn default_true() -> bool {
    true
}
fn default_deployment_target() -> String {
    "15.0".into()
}

impl Splash {
    fn validate(&self) -> Result<()> {
        for (key, color) in [
            ("background", Some(&self.background)),
            ("dark_background", self.dark_background.as_ref()),
        ] {
            if let Some(color) = color
                && crate::icon::parse_color(color).is_none_or(|c| c[3] != 255)
            {
                bail!("splash.{key}: {color:?} is not a colour; use \"#RRGGBB\"");
            }
        }
        if self.dark_image.is_some() && self.image.is_none() {
            bail!("splash.dark_image needs splash.image: it replaces it in dark mode");
        }
        Ok(())
    }
}

impl Default for Android {
    fn default() -> Self {
        Android {
            min_sdk: default_min_sdk(),
            permissions: Vec::new(),
            minify: true,
            icon: None,
        }
    }
}

impl Default for Ios {
    fn default() -> Self {
        Ios {
            deployment_target: default_deployment_target(),
            team_id: String::new(),
            info: Default::default(),
            icon: None,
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
        if let Some(splash) = &self.splash {
            splash.validate()?;
        }
        if let Some(web3) = &self.web3
            && !self.app.url_schemes.contains(&web3.redirect_scheme)
        {
            bail!(
                "web3.redirect_scheme {:?} is not one of app.url_schemes ({}): wallets send the \
                 user back with it, so the app must open for it; add it to url_schemes",
                web3.redirect_scheme,
                if self.app.url_schemes.is_empty() {
                    "none set".to_owned()
                } else {
                    self.app.url_schemes.join(", ")
                }
            );
        }
        Ok(())
    }
}

/// A valid id for both platforms: two or more dot-separated parts, each a
/// letter followed by letters, digits or `_` (Android's rule; iOS gets
/// each `_` as `-`, see [`App::ios_bundle_id`]).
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
    fn ios_bundle_ids_have_no_underscores() {
        let app = |id: &str| App {
            name: "A".into(),
            id: id.into(),
            version: "1.0".into(),
            build: 1,
            url_schemes: vec![],
            icon: None,
        };
        assert_eq!(
            app("com.example.my_app").ios_bundle_id(),
            "com.example.my-app"
        );
        assert_eq!(app("dev.nilk.hello").ios_bundle_id(), "dev.nilk.hello");
    }

    #[test]
    fn minimal_config_gets_defaults() {
        let c = Config::parse("[app]\nname = \"Hi\"\nid = \"com.example.hi\"\n").unwrap();
        assert_eq!(c.app.version, "0.1.0");
        assert_eq!(c.app.build, 1);
        assert_eq!(c.android.min_sdk, 24);
        assert_eq!(c.ios.deployment_target, "15.0");
    }

    #[test]
    fn icon_tables_parse() {
        let c = Config::parse(
            "[app]\nname = \"Hi\"\nid = \"a.b\"\nicon = \"assets/icon.png\"\n\
             [android.icon]\nforeground = \"fg.png\"\nbackground = \"#2E4DE0\"\n",
        )
        .unwrap();
        assert_eq!(c.app.icon.as_deref(), Some("assets/icon.png"));
        let icon = c.android.icon.unwrap();
        assert_eq!(
            (icon.foreground.as_str(), icon.background.as_str()),
            ("fg.png", "#2E4DE0")
        );
        assert!(icon.monochrome.is_none());
        // A layer is required, not guessed.
        let missing = "[app]\nname = \"Hi\"\nid = \"a.b\"\n[android.icon]\nbackground = \"#fff\"\n";
        assert!(Config::parse(missing).is_err());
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
        assert_eq!(
            c.ios.info["NSCameraUsageDescription"],
            crate::plugins::InfoValue::Str("Scans notes".into())
        );
    }

    #[test]
    fn web3_redirect_scheme_must_be_a_url_scheme() {
        let ok = Config::parse(
            "[app]\nname = \"Hi\"\nid = \"a.b\"\nurl_schemes = [\"hi\"]\n[web3]\nredirect_scheme = \"hi\"\n",
        )
        .unwrap();
        assert_eq!(ok.web3.unwrap().redirect_scheme, "hi");
        let err = Config::parse(
            "[app]\nname = \"Hi\"\nid = \"a.b\"\nurl_schemes = [\"hi\"]\n[web3]\nredirect_scheme = \"wallet\"\n",
        )
        .unwrap_err();
        let message = format!("{err:#}");
        assert!(
            message.contains("web3.redirect_scheme \"wallet\""),
            "{message}"
        );
        assert!(message.contains("(hi)"), "{message}");
        let err =
            Config::parse("[app]\nname = \"Hi\"\nid = \"a.b\"\n[web3]\nredirect_scheme = \"hi\"\n")
                .unwrap_err();
        assert!(format!("{err:#}").contains("none set"));
    }

    #[test]
    fn ios_info_takes_strings_and_lists() {
        let c = Config::parse(
            "[app]\nname = \"Hi\"\nid = \"a.b\"\n[ios]\ninfo = { A = \"x\", LSApplicationQueriesSchemes = [\"metamask\"] }\n",
        )
        .unwrap();
        assert_eq!(c.ios.info["A"], crate::plugins::InfoValue::Str("x".into()));
        assert_eq!(
            c.ios.info["LSApplicationQueriesSchemes"],
            crate::plugins::InfoValue::Array(vec!["metamask".into()])
        );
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
