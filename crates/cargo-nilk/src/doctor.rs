//! `cargo nilk doctor`: checks the tools a build needs and says how to
//! fix what is missing.

use std::process::Command;

use crate::android::{Abi, Sdk};
use crate::files;

struct Report {
    problems: usize,
}

impl Report {
    fn ok(&self, what: &str, detail: impl std::fmt::Display) {
        eprintln!("  {} {what}: {detail}", files::paint("32", "✓"));
    }
    fn bad(&mut self, what: &str, fix: impl std::fmt::Display) {
        self.problems += 1;
        eprintln!("  {} {what}\n      {fix}", files::paint("31", "✗"));
    }
    fn info(&self, what: &str, detail: impl std::fmt::Display) {
        eprintln!("  {} {what}: {detail}", files::paint("33", "•"));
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

/// Returns whether everything needed is there.
pub fn run() -> bool {
    let mut r = Report { problems: 0 };

    eprintln!("Rust");
    match version_of(&crate::project::cargo(), &["--version"]) {
        Some(v) => r.ok("cargo", v),
        None => r.bad("cargo not found", "install Rust: https://rustup.rs"),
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
            r.ok("target", t);
        } else {
            r.bad(
                &format!("target {t} missing"),
                format!("rustup target add {t}"),
            );
        }
    }

    eprintln!("Android");
    match Sdk::sdk_dir() {
        Ok(dir) => r.ok("SDK", dir.display()),
        Err(e) => r.bad("Android SDK not found", e),
    }
    match Sdk::find() {
        Ok(sdk) => {
            r.ok(
                "NDK",
                format!("{} ({})", sdk.ndk_version, sdk.ndk.display()),
            );
            match version_of(&sdk.adb().to_string_lossy(), &["version"]) {
                Some(v) => r.ok("adb", v),
                None => r.bad(
                    "adb not found",
                    "install \"Android SDK Platform-Tools\" with the SDK Manager",
                ),
            }
            match crate::android::device(&sdk, None) {
                Ok(d) => r.info("device", format!("{} ({})", d.serial, d.abi.name())),
                Err(e) => r.info("device", e),
            }
        }
        Err(e) if Sdk::sdk_dir().is_ok() => r.bad("NDK not found", e),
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
        Some(v) if java_major(&v).is_some_and(|m| m >= 17) => r.ok("JDK", v),
        Some(v) => r.bad(
            &format!("JDK 17 or newer needed (found {v})"),
            "install JDK 17+ and set JAVA_HOME to it",
        ),
        None => r.bad(
            "JDK not found",
            "install JDK 17+ (Android Studio bundles one) and set JAVA_HOME",
        ),
    }

    if cfg!(target_os = "macos") {
        eprintln!("iOS");
        match version_of("xcodebuild", &["-version"]) {
            Some(v) => r.ok("Xcode", v),
            None => r.bad(
                "Xcode not found",
                "install Xcode from the App Store, then run it once",
            ),
        }
        match version_of("xcodegen", &["--version"]) {
            Some(v) => r.ok("XcodeGen", v),
            None => r.bad("XcodeGen not found", "brew install xcodegen"),
        }
    } else {
        eprintln!("iOS");
        r.info("iOS", "builds need macOS with Xcode");
    }

    eprintln!();
    if r.problems == 0 {
        eprintln!("Everything needed is installed.");
    } else {
        eprintln!("{} problem(s) found.", r.problems);
    }
    r.problems == 0
}

#[cfg(test)]
mod tests {
    use super::*;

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
