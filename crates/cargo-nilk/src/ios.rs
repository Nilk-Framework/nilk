//! iOS (macOS only): builds the app as a static library for device and
//! simulator, wraps it in an XCFramework, and generates an Xcode project
//! with XcodeGen in `target/nilk/<app>/ios`.
//!
//! Not yet run on a Mac: written to match `scripts/build-ios.sh`, which
//! it replaces.

use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, bail};

use crate::android::Profile;
use crate::files::{self, step};
use crate::project::{Project, cargo};

pub const DEVICE: &str = "aarch64-apple-ios";
/// Apple-silicon simulators only.
pub const SIMULATOR: &str = "aarch64-apple-ios-sim";

pub struct Built {
    pub xcodeproj: PathBuf,
    pub scheme: String,
}

/// Builds the libraries for `targets` and generates the Xcode project.
pub fn build(project: &Project, profile: Profile, targets: &[&str]) -> Result<Built> {
    if !cfg!(target_os = "macos") {
        bail!("iOS apps can only be built on macOS, with Xcode installed");
    }
    project.require_crate_type("staticlib", "iOS")?;
    project.refresh_routes()?;
    let runtime = project.ios_runtime.as_ref().context(
        "the app does not depend on nilk-ios: add it under \
         [target.'cfg(target_os = \"ios\")'.dependencies]",
    )?;
    let out = project.out_dir("ios");
    let include = out.join("include");
    for file in ["nilk.h", "module.modulemap"] {
        files::write(&include.join(file), std::fs::read(runtime.join(file))?)?;
    }

    let lib = format!("lib{}.a", project.lib_name);
    let dir = match profile {
        Profile::Debug => "debug",
        Profile::Release => "release",
    };
    let mut xc_args: Vec<std::ffi::OsString> = Vec::new();
    for target in targets {
        step("Compiling", format!("{} for {target}", project.package));
        let mut cmd = Command::new(cargo());
        cmd.args(["build", "--lib", "--target", target, "--manifest-path"])
            .arg(&project.manifest)
            .env(
                "IPHONEOS_DEPLOYMENT_TARGET",
                &project.config.ios.deployment_target,
            );
        if profile == Profile::Release {
            cmd.arg("--release");
        }
        files::run(&mut cmd, "cargo build").map_err(|e| {
            e.context(format!(
                "if the target is missing, run `rustup target add {target}`"
            ))
        })?;
        xc_args.push("-library".into());
        xc_args.push(project.target_dir.join(target).join(dir).join(&lib).into());
        xc_args.push("-headers".into());
        xc_args.push(include.clone().into());
    }

    let xcframework = out.join("Frameworks/NilkFFI.xcframework");
    if xcframework.exists() {
        std::fs::remove_dir_all(&xcframework)?;
    }
    std::fs::create_dir_all(xcframework.parent().unwrap())?;
    step("Packaging", "NilkFFI.xcframework");
    files::output(
        Command::new("xcrun")
            .args(["xcodebuild", "-create-xcframework"])
            .args(&xc_args)
            .arg("-output")
            .arg(&xcframework),
        "xcodebuild -create-xcframework",
    )?;

    generate(project, runtime, &out)?;
    let scheme = project.project_name();
    step("Generating", format!("{scheme}.xcodeproj"));
    files::output(
        Command::new("xcodegen")
            .args(["generate", "--quiet"])
            .current_dir(&out),
        "xcodegen (install it with `brew install xcodegen`)",
    )?;
    Ok(Built {
        xcodeproj: out.join(format!("{scheme}.xcodeproj")),
        scheme,
    })
}

/// The `CFBundleURLTypes` Info.plist entry for `schemes` (validated by
/// `config`: nothing to escape), indented for `project.yml`.
fn url_types(bundle_id: &str, schemes: &[String]) -> String {
    if schemes.is_empty() {
        return String::new();
    }
    let list: Vec<String> = schemes.iter().map(|s| format!("\"{s}\"")).collect();
    format!(
        "        CFBundleURLTypes:\n\
         \x20         - CFBundleURLName: \"{}\"\n\
         \x20           CFBundleURLSchemes: [{}]\n",
        files::quoted_str(bundle_id),
        list.join(", ")
    )
}

fn generate(project: &Project, runtime: &Path, out: &Path) -> Result<()> {
    let app = &project.config.app;
    let ios = &project.config.ios;
    let name = project.project_name();
    let build_number = app.build.to_string();
    let sources = out.join("Sources");
    let parts = crate::plugins::ios(&project.plugins, &ios.info, &sources)?;
    let bundle = app.ios_bundle_id();
    let url_types = url_types(&bundle, &app.url_schemes);
    let faces = crate::fonts::scan(&project.assets_dir())?;
    let app_fonts = app_fonts(&faces);
    // Assets cargo-nilk makes (the font list), bundled as a `nilk` folder.
    let generated = out.join("nilk");
    std::fs::create_dir_all(&generated)?;
    crate::fonts::write_manifest(&faces, out)?;
    // The app icon and the splash screen share one asset catalog.
    let has_icon = crate::icon::ios(&project.dir, app, ios, out)?;
    let launch_screen = crate::splash::ios(&project.dir, project.config.splash.as_ref(), out)?;
    crate::icon::finish_catalog(out, has_icon || launch_screen.is_some())?;
    let catalog_source = match has_icon || launch_screen.is_some() {
        true => {
            "      # The app icon and splash screen, from Nilk.toml.\n      - Assets.xcassets\n"
        }
        false => "",
    };
    let icon_setting = match has_icon {
        true => "        ASSETCATALOG_COMPILER_APPICON_NAME: AppIcon\n",
        false => "",
    };
    // An empty launch screen without `[splash]`, as iOS requires the key.
    let launch_screen = launch_screen.unwrap_or_else(|| "        UILaunchScreen: {}\n".to_owned());
    let vars = [
        ("catalog_source", catalog_source),
        ("icon_setting", icon_setting),
        ("launch_screen", launch_screen.as_str()),
        ("app_fonts", app_fonts.as_str()),
        ("url_types", url_types.as_str()),
        ("frameworks", parts.frameworks.as_str()),
        ("packages", parts.packages.as_str()),
        ("info", parts.info.as_str()),
        ("conditions", parts.conditions.as_str()),
        ("project", name.as_str()),
        ("bundle_id", bundle.as_str()),
        (
            "deployment_target",
            &files::quoted_str(&ios.deployment_target),
        ),
        ("team_id", &files::quoted_str(&ios.team_id)),
        ("version", &files::quoted_str(&app.version)),
        ("build_number", build_number.as_str()),
        ("app_name", &files::quoted_str(&app.name)),
    ];
    files::write(
        &out.join("project.yml"),
        files::render(include_str!("../templates/ios/project.yml"), &vars),
    )?;
    for file in [
        "AppDelegate.swift",
        "SceneDelegate.swift",
        "NilkPlugins.swift",
        "NilkCbor.swift",
    ] {
        files::write(&sources.join(file), std::fs::read(runtime.join(file))?)?;
    }
    files::sync_dir(&project.assets_dir(), &out.join("assets"))
}

/// Info.plist's `UIAppFonts`, which registers the app's font files (in
/// the bundle's `assets` folder) at launch; empty without fonts.
fn app_fonts(faces: &[crate::fonts::Face]) -> String {
    if faces.is_empty() {
        return String::new();
    }
    let mut out = String::from("        UIAppFonts:\n");
    for f in faces {
        out.push_str(&format!(
            "          - \"{}\"\n",
            files::quoted_str(&format!("assets/{}", f.path))
        ));
    }
    out
}

/// Builds for the simulator, then installs and launches on the booted one.
pub fn run_simulator(project: &Project, profile: Profile) -> Result<()> {
    let built = build(project, profile, &[SIMULATOR])?;
    let config = match profile {
        Profile::Debug => "Debug",
        Profile::Release => "Release",
    };
    let derived = project.out_dir("ios").join("build");
    step("Building", format!("{} for the simulator", built.scheme));
    files::run(
        Command::new("xcodebuild")
            .arg("-project")
            .arg(&built.xcodeproj)
            .args(["-scheme", &built.scheme, "-configuration", config])
            .args([
                "-sdk",
                "iphonesimulator",
                "-destination",
                "generic/platform=iOS Simulator",
            ])
            .arg("-derivedDataPath")
            .arg(&derived)
            .args(["-quiet", "build"]),
        "xcodebuild",
    )?;
    let app = derived.join(format!(
        "Build/Products/{config}-iphonesimulator/{}.app",
        built.scheme
    ));
    let booted = files::output(
        Command::new("xcrun").args(["simctl", "list", "devices", "booted"]),
        "xcrun simctl list",
    )?;
    if !booted.contains("(Booted)") {
        bail!("no simulator is running: start one with `open -a Simulator`, then run again");
    }
    step("Installing", "on the booted simulator");
    files::run(
        Command::new("xcrun")
            .args(["simctl", "install", "booted"])
            .arg(&app),
        "xcrun simctl install",
    )?;
    let bundle = project.config.app.ios_bundle_id();
    step("Launching", &bundle);
    files::run(
        Command::new("xcrun").args(["simctl", "launch", "booted", &bundle]),
        "xcrun simctl launch",
    )
}

/// An iOS simulator entry returned by [`list_simulators`].
#[derive(Debug, serde::Serialize)]
pub struct SimulatorEntry {
    pub platform: &'static str,
    pub kind: &'static str,
    pub id: String,
    pub name: String,
    pub runtime: String,
    pub state: String,
}

/// Lists available iOS simulators. Returns an empty vec on non-macOS.
pub fn list_simulators() -> Vec<SimulatorEntry> {
    if !cfg!(target_os = "macos") {
        return Vec::new();
    }
    let Ok(out) = crate::files::output(
        std::process::Command::new("xcrun").args(["simctl", "list", "devices", "--json"]),
        "xcrun simctl",
    ) else {
        return Vec::new();
    };
    parse_simulators(&out)
}

fn parse_simulators(json: &str) -> Vec<SimulatorEntry> {
    let Ok(v) = serde_json::from_str::<serde_json::Value>(json) else {
        return Vec::new();
    };
    let Some(devices) = v["devices"].as_object() else {
        return Vec::new();
    };
    let mut entries = Vec::new();
    for (runtime_id, sims) in devices {
        // e.g. "com.apple.CoreSimulator.SimRuntime.iOS-18-0" → "iOS 18.0"
        let runtime = runtime_id
            .split('.')
            .next_back()
            .unwrap_or(runtime_id)
            .replacen('-', " ", 1)
            .replace('-', ".");
        let Some(sims) = sims.as_array() else {
            continue;
        };
        for sim in sims {
            let Some(udid) = sim["udid"].as_str() else {
                continue;
            };
            let Some(name) = sim["name"].as_str() else {
                continue;
            };
            let state = sim["state"].as_str().unwrap_or("Shutdown").to_lowercase();
            entries.push(SimulatorEntry {
                platform: "ios",
                kind: "simulator",
                id: udid.to_string(),
                name: name.to_string(),
                runtime: runtime.clone(),
                state,
            });
        }
    }
    entries
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn app_fonts_lists_each_font_file_in_the_bundle() {
        assert_eq!(app_fonts(&[]), "");
        let face = |path: &str| crate::fonts::Face {
            family: "Inter".into(),
            weight: 400,
            italic: false,
            path: path.into(),
            postscript_name: "Inter-Regular".into(),
            variable_weight: None,
        };
        assert_eq!(
            app_fonts(&[
                face("fonts/Inter-Regular.ttf"),
                face("fonts/Inter-Bold.ttf")
            ]),
            "        UIAppFonts:\n          - \"assets/fonts/Inter-Regular.ttf\"\n          - \"assets/fonts/Inter-Bold.ttf\"\n"
        );
    }

    #[test]
    fn parses_simctl_json() {
        let json = r#"{
            "devices": {
                "com.apple.CoreSimulator.SimRuntime.iOS-18-0": [
                    {"udid": "AA-BB", "name": "iPhone 16", "state": "Booted"},
                    {"udid": "CC-DD", "name": "iPhone 16 Plus", "state": "Shutdown"}
                ]
            }
        }"#;
        let sims = parse_simulators(json);
        assert_eq!(sims.len(), 2);
        assert_eq!(sims[0].id, "AA-BB");
        assert_eq!(sims[0].name, "iPhone 16");
        assert_eq!(sims[0].runtime, "iOS 18.0");
        assert_eq!(sims[0].state, "booted");
        assert_eq!(sims[1].state, "shutdown");
    }

    #[test]
    fn url_types_list_the_schemes() {
        assert_eq!(url_types("a.b", &[]), "");
        assert_eq!(
            url_types("com.example.notes", &["notes".into(), "nb".into()]),
            "        CFBundleURLTypes:\n          - CFBundleURLName: \"com.example.notes\"\n            \
             CFBundleURLSchemes: [\"notes\", \"nb\"]\n"
        );
    }
}
