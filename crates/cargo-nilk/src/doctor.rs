//! `cargo nilk doctor`: checks the tools a build needs and says how to
//! fix what is missing.

use std::process::Command;

use serde::Serialize;

use crate::android::{Abi, Sdk};
use crate::files;

// ── Structured output ────────────────────────────────────────────────────────

#[derive(Debug, Serialize)]
pub struct CheckResult {
    pub ok: bool,
    pub items: Vec<CheckItem>,
}

#[derive(Debug, Serialize)]
pub struct CheckItem {
    pub section: &'static str,
    pub status: CheckStatus,
    pub name: String,
    pub detail: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fix: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum CheckStatus {
    Ok,
    Bad,
    Info,
}

struct Collector {
    section: &'static str,
    items: Vec<CheckItem>,
}

impl Collector {
    fn new(section: &'static str) -> Self {
        Collector {
            section,
            items: Vec::new(),
        }
    }

    fn section(&mut self, s: &'static str) {
        self.section = s;
    }

    fn ok(&mut self, name: impl Into<String>, detail: impl std::fmt::Display) {
        self.items.push(CheckItem {
            section: self.section,
            status: CheckStatus::Ok,
            name: name.into(),
            detail: detail.to_string(),
            fix: None,
        });
    }

    fn bad(
        &mut self,
        name: impl Into<String>,
        detail: impl std::fmt::Display,
        fix: impl Into<String>,
    ) {
        self.items.push(CheckItem {
            section: self.section,
            status: CheckStatus::Bad,
            name: name.into(),
            detail: detail.to_string(),
            fix: Some(fix.into()),
        });
    }

    fn info(&mut self, name: impl Into<String>, detail: impl std::fmt::Display) {
        self.items.push(CheckItem {
            section: self.section,
            status: CheckStatus::Info,
            name: name.into(),
            detail: detail.to_string(),
            fix: None,
        });
    }

    fn finish(self) -> CheckResult {
        let ok = !self
            .items
            .iter()
            .any(|i| matches!(i.status, CheckStatus::Bad));
        CheckResult {
            ok,
            items: self.items,
        }
    }
}

fn version_of(program: &str, args: &[&str]) -> Option<String> {
    let out = Command::new(program).args(args).output().ok()?;
    // `java -version` prints to stderr.
    let text =
        String::from_utf8_lossy(&out.stdout).to_string() + &String::from_utf8_lossy(&out.stderr);
    out.status
        .success()
        .then(|| text.lines().next().unwrap_or("").trim().to_string())
}

/// The major version in `java -version`'s first line: `openjdk version
/// "17.0.15"` → 17, `java version "1.8.0_392"` → 8.
fn java_major(line: &str) -> Option<u32> {
    let quoted = line.split('"').nth(1)?;
    let mut parts = quoted.split(['.', '_', '-']);
    match parts.next()?.parse().ok()? {
        1 => parts.next()?.parse().ok(),
        major => Some(major),
    }
}

/// Whether the app in `dir`, if there is one, sets its icon. A broken
/// `Nilk.toml` is left to the build to explain.
fn check_app(c: &mut Collector, dir: &std::path::Path) {
    if !dir.join(crate::config::FILE).is_file() {
        return;
    }
    let Ok(config) = crate::config::Config::load(dir) else {
        return;
    };
    c.section("App");
    match config.app.icon {
        Some(icon) => c.ok("icon", icon),
        None => c.info(
            "icon",
            "not set: the app gets the default one (set app.icon in Nilk.toml)",
        ),
    }
}

/// Checks the tools a build needs and returns structured results.
pub fn check() -> CheckResult {
    let mut c = Collector::new("Rust");

    match version_of(&crate::project::cargo(), &["--version"]) {
        Some(v) => c.ok("cargo", v),
        None => c.bad("cargo", "not found", "install Rust: https://rustup.rs"),
    }
    let installed = files::output(
        Command::new("rustup").args(["target", "list", "--installed"]),
        "rustup",
    )
    .unwrap_or_default();
    let mut targets: Vec<&str> = Abi::DEFAULT.iter().map(|a| a.rust_target()).collect();
    if cfg!(target_os = "macos") {
        targets.extend([crate::ios::DEVICE, crate::ios::SIMULATOR]);
    }
    for t in targets {
        if installed.lines().any(|l| l.trim() == t) {
            c.ok(format!("target {t}"), "installed");
        } else {
            c.bad(
                format!("target {t}"),
                "not installed",
                format!("rustup target add {t}"),
            );
        }
    }

    c.section("Android");
    match Sdk::sdk_dir() {
        Ok(dir) => c.ok("SDK", dir.display()),
        Err(e) => c.bad(
            "Android SDK",
            e,
            "install Android Studio and set ANDROID_HOME",
        ),
    }
    match Sdk::find() {
        Ok(sdk) => {
            c.ok(
                "NDK",
                format!("{} ({})", sdk.ndk_version, sdk.ndk.display()),
            );
            match version_of(&sdk.adb().to_string_lossy(), &["version"]) {
                Some(v) => c.ok("adb", v),
                None => c.bad(
                    "adb",
                    "not found",
                    "install \"Android SDK Platform-Tools\" with the SDK Manager",
                ),
            }
            match crate::android::device(&sdk, None) {
                Ok(d) => c.info("device", format!("{} ({})", d.serial, d.abi.name())),
                Err(e) => c.info("device", e),
            }
        }
        Err(e) if Sdk::sdk_dir().is_ok() => {
            c.bad("NDK", e, "install NDK: sdkmanager \"ndk;27.1.12297006\"")
        }
        Err(_) => {}
    }
    let java = std::env::var_os("JAVA_HOME")
        .map(|h| {
            std::path::PathBuf::from(h)
                .join("bin/java")
                .to_string_lossy()
                .into_owned()
        })
        .unwrap_or_else(|| "java".into());
    match version_of(&java, &["-version"]) {
        Some(v) if java_major(&v).is_some_and(|m| m >= 17) => c.ok("JDK", v),
        Some(v) => c.bad(
            "JDK",
            format!("JDK 17 or newer needed (found {v})"),
            "install JDK 17+ and set JAVA_HOME",
        ),
        None => c.bad(
            "JDK",
            "not found",
            "install JDK 17+ (Android Studio bundles one) and set JAVA_HOME",
        ),
    }

    c.section("iOS");
    if cfg!(target_os = "macos") {
        match version_of("xcodebuild", &["-version"]) {
            Some(v) => c.ok("Xcode", v),
            None => c.bad(
                "Xcode",
                "not found",
                "install Xcode from the App Store, then run it once",
            ),
        }
        match version_of("xcodegen", &["--version"]) {
            Some(v) => c.ok("XcodeGen", v),
            None => c.bad("XcodeGen", "not found", "brew install xcodegen"),
        }
    } else {
        c.info("iOS", "builds need macOS with Xcode");
    }

    check_app(&mut c, std::path::Path::new("."));

    c.finish()
}

/// Checks tools and prints results to stderr. Returns whether everything
/// needed is installed.
pub fn run() -> bool {
    let result = check();
    let mut last_section = "";
    for item in &result.items {
        if item.section != last_section {
            eprintln!("{}", item.section);
            last_section = item.section;
        }
        match &item.status {
            CheckStatus::Ok => {
                eprintln!(
                    "  {} {}: {}",
                    files::paint("32", "✓"),
                    item.name,
                    item.detail
                )
            }
            CheckStatus::Bad => {
                let fix = item.fix.as_deref().unwrap_or("");
                eprintln!("  {} {}\n      {fix}", files::paint("31", "✗"), item.name);
            }
            CheckStatus::Info => {
                eprintln!(
                    "  {} {}: {}",
                    files::paint("33", "•"),
                    item.name,
                    item.detail
                )
            }
        }
    }
    eprintln!();
    if result.ok {
        eprintln!("Everything needed is installed.");
    } else {
        let n = result
            .items
            .iter()
            .filter(|i| matches!(i.status, CheckStatus::Bad))
            .count();
        eprintln!("{n} problem(s) found.");
    }
    result.ok
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn check_returns_structured_data() {
        // We can't assert specific tools are installed, but we can check that
        // check() runs without panicking and returns consistent data.
        let result = check();
        assert!(!result.items.is_empty());
        // ok == true only if no Bad items
        let any_bad = result
            .items
            .iter()
            .any(|i| matches!(i.status, CheckStatus::Bad));
        assert_eq!(result.ok, !any_bad);
        // Every Bad item has a fix
        for item in &result.items {
            if matches!(item.status, CheckStatus::Bad) {
                assert!(item.fix.is_some(), "bad item {:?} has no fix", item.name);
            }
        }
        // Serializes to valid JSON
        let json = serde_json::to_string(&result).unwrap();
        assert!(json.contains("\"items\""));
    }

    #[test]
    fn java_versions() {
        assert_eq!(
            java_major(r#"openjdk version "17.0.15" 2025-04-15"#),
            Some(17)
        );
        assert_eq!(java_major(r#"java version "1.8.0_392""#), Some(8));
        assert_eq!(java_major(r#"openjdk version "21" 2023-09-19"#), Some(21));
        assert_eq!(java_major("garbage"), None);
    }
}
