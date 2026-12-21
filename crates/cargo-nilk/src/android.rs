//! Android: cross-compiles the app with the NDK, generates the Gradle
//! project in `target/nilk/<app>/android`, assembles the APK, and installs
//! and launches it with adb.

use std::path::{Path, PathBuf};
use std::process::{Child, Command};

use anyhow::{Context, Result, bail};

use crate::files::{self, step};
use crate::plugins;
use crate::project::{Project, cargo};

/// An Android ABI we can build.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Abi {
    Arm64,
    Armv7,
    X86_64,
    X86,
}

impl Abi {
    pub const ALL: [Abi; 4] = [Abi::Arm64, Abi::Armv7, Abi::X86_64, Abi::X86];
    /// Built when no device says otherwise: phones, and Intel/AMD emulators.
    pub const DEFAULT: [Abi; 2] = [Abi::Arm64, Abi::X86_64];

    pub fn name(self) -> &'static str {
        match self {
            Abi::Arm64 => "arm64-v8a",
            Abi::Armv7 => "armeabi-v7a",
            Abi::X86_64 => "x86_64",
            Abi::X86 => "x86",
        }
    }

    pub fn rust_target(self) -> &'static str {
        match self {
            Abi::Arm64 => "aarch64-linux-android",
            Abi::Armv7 => "armv7-linux-androideabi",
            Abi::X86_64 => "x86_64-linux-android",
            Abi::X86 => "i686-linux-android",
        }
    }

    /// The NDK's clang wrapper prefix (armv7's differs from Rust's).
    fn clang_target(self) -> &'static str {
        match self {
            Abi::Armv7 => "armv7a-linux-androideabi",
            other => other.rust_target(),
        }
    }

    pub fn parse(s: &str) -> Result<Abi> {
        Abi::ALL
            .into_iter()
            .find(|a| a.name() == s || a.rust_target() == s)
            .with_context(|| {
                let names: Vec<_> = Abi::ALL.iter().map(|a| a.name()).collect();
                format!("unknown ABI {s:?}: use one of {}", names.join(", "))
            })
    }
}

/// The Android SDK and NDK.
pub struct Sdk {
    pub sdk: PathBuf,
    pub ndk: PathBuf,
    pub ndk_version: String,
}

impl Sdk {
    pub fn sdk_dir() -> Result<PathBuf> {
        let env = ["ANDROID_HOME", "ANDROID_SDK_ROOT"]
            .iter()
            .filter_map(std::env::var_os)
            .map(PathBuf::from);
        let home = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE"));
        let guesses = home.into_iter().flat_map(|h| {
            let h = PathBuf::from(h);
            [
                h.join("Android/Sdk"),
                h.join("Library/Android/sdk"),
                h.join("AppData/Local/Android/Sdk"),
            ]
        });
        env.chain(guesses).find(|p| p.is_dir()).context(
            "Android SDK not found: install Android Studio (or the command-line tools) \
             and set ANDROID_HOME to the SDK directory",
        )
    }

    pub fn find() -> Result<Sdk> {
        let sdk = Sdk::sdk_dir()?;
        let ndk = ["ANDROID_NDK_HOME", "ANDROID_NDK_ROOT"]
            .iter()
            .filter_map(std::env::var_os)
            .map(PathBuf::from)
            .find(|p| p.is_dir())
            .or_else(|| newest_ndk(&sdk.join("ndk")))
            .with_context(|| {
                format!(
                    "Android NDK not found: install it with Android Studio's SDK Manager \
                     (SDK Tools > NDK) or `sdkmanager \"ndk;27.1.12297006\"`, or set \
                     ANDROID_NDK_HOME. Looked in {}",
                    sdk.join("ndk").display()
                )
            })?;
        let ndk_version = ndk_version(&ndk)?;
        Ok(Sdk {
            sdk,
            ndk,
            ndk_version,
        })
    }

    fn toolchain_bin(&self) -> Result<PathBuf> {
        let host = if cfg!(target_os = "macos") {
            "darwin-x86_64"
        } else if cfg!(windows) {
            "windows-x86_64"
        } else {
            "linux-x86_64"
        };
        let bin = self
            .ndk
            .join("toolchains/llvm/prebuilt")
            .join(host)
            .join("bin");
        if !bin.is_dir() {
            bail!("the NDK at {} has no {host} toolchain", self.ndk.display());
        }
        Ok(bin)
    }

    pub fn adb(&self) -> PathBuf {
        let adb =
            self.sdk
                .join("platform-tools")
                .join(if cfg!(windows) { "adb.exe" } else { "adb" });
        if adb.is_file() { adb } else { "adb".into() }
    }
}

fn newest_ndk(dir: &Path) -> Option<PathBuf> {
    let mut found: Vec<(Vec<u32>, PathBuf)> = std::fs::read_dir(dir)
        .ok()?
        .filter_map(|e| e.ok())
        .filter_map(|e| {
            let name = e.file_name().into_string().ok()?;
            let version = name
                .split('.')
                .map(|p| p.parse().ok())
                .collect::<Option<Vec<u32>>>()?;
            Some((version, e.path()))
        })
        .collect();
    found.sort();
    found.pop().map(|(_, p)| p)
}

/// `Pkg.Revision` from the NDK's `source.properties`, e.g. `27.1.12297006`.
fn ndk_version(ndk: &Path) -> Result<String> {
    let props = std::fs::read_to_string(ndk.join("source.properties"))
        .with_context(|| format!("{} is not an NDK", ndk.display()))?;
    props
        .lines()
        .filter_map(|l| l.split_once('='))
        .find(|(k, _)| k.trim() == "Pkg.Revision")
        .map(|(_, v)| v.trim().to_string())
        .context("the NDK's source.properties has no Pkg.Revision")
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Profile {
    Debug,
    Release,
}

impl Profile {
    fn dir(self) -> &'static str {
        match self {
            Profile::Debug => "debug",
            Profile::Release => "release",
        }
    }
}

pub struct BuildOptions {
    pub profile: Profile,
    pub abis: Vec<Abi>,
    /// Cargo features to turn on (`nilk/hot-reload`).
    pub features: Vec<String>,
}

/// Builds the APK and returns its path.
pub fn build(project: &Project, sdk: &Sdk, opts: &BuildOptions) -> Result<PathBuf> {
    project.require_crate_type("cdylib", "Android")?;
    project.refresh_routes()?;
    let runtime = project.android_runtime.as_ref().context(
        "the app does not depend on nilk-android: add it under \
         [target.'cfg(target_os = \"android\")'.dependencies]",
    )?;
    let out = project.out_dir("android");
    let jni_libs = out.join("app/src/main/jniLibs");

    for &abi in &opts.abis {
        compile(project, sdk, abi, opts)?;
        let so = format!("lib{}.so", project.lib_name);
        let built = project
            .target_dir
            .join(abi.rust_target())
            .join(opts.profile.dir())
            .join(&so);
        files::write(
            &jni_libs.join(abi.name()).join(&so),
            std::fs::read(&built).with_context(|| format!("reading {}", built.display()))?,
        )?;
    }
    // Drop libraries of ABIs not built this time, so the APK only has
    // fresh ones.
    if let Ok(entries) = std::fs::read_dir(&jni_libs) {
        for e in entries.flatten() {
            if !opts.abis.iter().any(|a| e.file_name() == a.name()) {
                std::fs::remove_dir_all(e.path())?;
            }
        }
    }

    generate(project, sdk, runtime, &out)?;

    step(
        "Packaging",
        format!("{} ({})", project.config.app.id, opts.profile.dir()),
    );
    let task = match opts.profile {
        Profile::Debug => "assembleDebug",
        Profile::Release => "assembleRelease",
    };
    let gradlew = out.join(if cfg!(windows) {
        "gradlew.bat"
    } else {
        "gradlew"
    });
    files::run(
        Command::new(&gradlew)
            .args([task, "--quiet", "--console=plain"])
            .current_dir(&out),
        "Gradle (is a JDK 17 or newer installed? `cargo nilk doctor` checks)",
    )?;
    let apk = out.join(format!(
        "app/build/outputs/apk/{0}/app-{0}.apk",
        opts.profile.dir()
    ));
    if !apk.is_file() {
        bail!("Gradle finished but {} is missing", apk.display());
    }
    Ok(apk)
}

/// `cargo build --lib` for one ABI, linking with the NDK's clang.
fn compile(project: &Project, sdk: &Sdk, abi: Abi, opts: &BuildOptions) -> Result<()> {
    let profile = opts.profile;
    let bin = sdk.toolchain_bin()?;
    let api = project.config.android.min_sdk;
    let ext = if cfg!(windows) { ".cmd" } else { "" };
    let exe = if cfg!(windows) { ".exe" } else { "" };
    let clang = bin.join(format!("{}{api}-clang{ext}", abi.clang_target()));
    let clangxx = bin.join(format!("{}{api}-clang++{ext}", abi.clang_target()));
    let ar = bin.join(format!("llvm-ar{exe}"));
    if !clang.is_file() {
        bail!(
            "{} is missing: this NDK may not support API {api}",
            clang.display()
        );
    }
    let target = abi.rust_target();
    let env_target = target.replace('-', "_");
    step(
        "Compiling",
        format!("{} for {}", project.package, abi.name()),
    );
    let mut cmd = Command::new(cargo());
    cmd.args(["build", "--lib", "--target", target, "--manifest-path"])
        .arg(&project.manifest)
        .env(
            format!("CARGO_TARGET_{}_LINKER", env_target.to_uppercase()),
            &clang,
        )
        .env(format!("CC_{env_target}"), &clang)
        .env(format!("CXX_{env_target}"), &clangxx)
        .env(format!("AR_{env_target}"), &ar)
        .env("ANDROID_NDK_HOME", &sdk.ndk)
        .env("ANDROID_NDK_ROOT", &sdk.ndk);
    if profile == Profile::Release {
        cmd.arg("--release");
    }
    if !opts.features.is_empty() {
        cmd.arg("--features").arg(opts.features.join(","));
    }
    files::run(&mut cmd, "cargo build").map_err(|e| {
        e.context(format!(
            "if the target is missing, run `rustup target add {target}`"
        ))
    })
}

const ANDROID_TEMPLATES: &[(&str, &[u8])] = &[
    (
        "settings.gradle.kts",
        include_bytes!("../templates/android/settings.gradle.kts"),
    ),
    (
        "build.gradle.kts",
        include_bytes!("../templates/android/build.gradle.kts"),
    ),
    (
        "gradle.properties",
        include_bytes!("../templates/android/gradle.properties"),
    ),
    ("gradlew", include_bytes!("../templates/android/gradlew")),
    (
        "gradlew.bat",
        include_bytes!("../templates/android/gradlew.bat"),
    ),
    (
        "gradle/wrapper/gradle-wrapper.jar",
        include_bytes!("../templates/android/gradle/wrapper/gradle-wrapper.jar"),
    ),
    (
        "gradle/wrapper/gradle-wrapper.properties",
        include_bytes!("../templates/android/gradle/wrapper/gradle-wrapper.properties"),
    ),
    (
        "app/build.gradle.kts",
        include_bytes!("../templates/android/app.build.gradle.kts"),
    ),
    (
        "app/proguard-rules.pro",
        include_bytes!("../templates/android/proguard-rules.pro"),
    ),
    (
        "app/src/main/AndroidManifest.xml",
        include_bytes!("../templates/android/AndroidManifest.xml"),
    ),
    (
        "app/src/main/res/values/themes.xml",
        include_bytes!("../templates/android/res/values/themes.xml"),
    ),
    (
        "app/src/main/res/values-night/themes.xml",
        include_bytes!("../templates/android/res/values-night/themes.xml"),
    ),
];

/// The intent filter that opens the activity for links with `schemes`
/// (validated by `config`: nothing to escape).
fn url_scheme_filter(schemes: &[String]) -> String {
    if schemes.is_empty() {
        return String::new();
    }
    let mut out = String::from(
        "            <intent-filter>\n\
         \x20               <action android:name=\"android.intent.action.VIEW\" />\n\
         \x20               <category android:name=\"android.intent.category.DEFAULT\" />\n\
         \x20               <category android:name=\"android.intent.category.BROWSABLE\" />\n",
    );
    for scheme in schemes {
        out.push_str(&format!(
            "                <data android:scheme=\"{scheme}\" />\n"
        ));
    }
    out.push_str("            </intent-filter>\n");
    out
}

/// Writes the Gradle project into `out`.
fn generate(project: &Project, sdk: &Sdk, runtime: &Path, out: &Path) -> Result<()> {
    let app = &project.config.app;
    let assets = project.assets_dir();
    // Assets cargo-nilk makes (the font list), beside the app's own.
    let generated = out.join("generated-assets");
    std::fs::create_dir_all(&generated)?;
    crate::fonts::write_manifest(&crate::fonts::scan(&assets)?, &generated)?;
    let mut asset_dirs = vec![generated];
    if assets.is_dir() {
        asset_dirs.insert(0, assets);
    }
    let assets_kts = asset_dirs
        .iter()
        .map(|d| format!("\"{}\"", files::kotlin_str(&d.to_string_lossy())))
        .collect::<Vec<_>>()
        .join(", ");
    let project_name = project.project_name();
    let min_sdk = project.config.android.min_sdk.to_string();
    let build_number = app.build.to_string();
    let minify = project.config.android.minify.to_string();
    let vars = [
        ("project", project_name.as_str()),
        ("ndk_version", sdk.ndk_version.as_str()),
        ("app_id", app.id.as_str()),
        ("lib_name", project.lib_name.as_str()),
        ("min_sdk", min_sdk.as_str()),
        ("build_number", build_number.as_str()),
        ("assets_dir", assets_kts.as_str()),
        ("minify", minify.as_str()),
    ];
    let app_name = files::kotlin_str(&app.name);
    let version = files::kotlin_str(&app.version);
    let java = out.join("app/src/main/java");
    let parts = plugins::android(&project.plugins, &project.config.android.permissions, &java)?;
    let mut vars = vars.to_vec();
    vars.push(("app_name", app_name.as_str()));
    vars.push(("version", version.as_str()));
    vars.push(("dependencies", parts.dependencies.as_str()));
    let use_androidx = parts.use_androidx.to_string();
    vars.push(("use_androidx", use_androidx.as_str()));
    vars.push(("permissions", parts.permissions.as_str()));
    vars.push(("application", parts.application.as_str()));
    vars.push(("queries", parts.queries.as_str()));
    let url_schemes = url_scheme_filter(&app.url_schemes);
    vars.push(("url_schemes", url_schemes.as_str()));
    let icon = crate::icon::android(
        &project.dir,
        app,
        &project.config.android,
        &out.join("app/src/main/res"),
    )?;
    vars.push(("icon", icon.as_str()));
    let activity_theme = match &project.config.splash {
        Some(splash) => {
            crate::splash::android(&project.dir, splash, &out.join("app/src/main/res"))?
        }
        None => String::new(),
    };
    vars.push(("activity_theme", activity_theme.as_str()));

    for (path, bytes) in ANDROID_TEMPLATES {
        let dest = out.join(path);
        // Only these have placeholders.
        if matches!(
            *path,
            "app/build.gradle.kts"
                | "settings.gradle.kts"
                | "gradle.properties"
                | "app/src/main/AndroidManifest.xml"
        ) {
            files::write(&dest, files::render(std::str::from_utf8(bytes)?, &vars))?;
        } else {
            files::write(&dest, bytes)?;
        }
    }
    files::make_executable(&out.join("gradlew"))?;
    files::write(
        &out.join("local.properties"),
        format!(
            "sdk.dir={}\n",
            sdk.sdk
                .to_string_lossy()
                .replace('\\', "\\\\")
                .replace(':', "\\:")
        ),
    )?;
    files::sync_dir(runtime, &java.join("dev/nilk"))
}

/// A connected device or emulator.
pub struct Device {
    pub serial: String,
    pub abi: Abi,
}

/// Entry in the list returned by [`list_devices`].
#[derive(Debug, serde::Serialize)]
pub struct DeviceEntry {
    pub platform: &'static str,
    pub kind: &'static str,
    pub id: String,
    /// ABI name (`arm64-v8a`, `x86_64`, …); `None` if the device is not ready.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub abi: Option<String>,
    pub state: &'static str,
}

/// Lists all Android devices and emulators visible to adb, with their state
/// and ABI (queried for ready ones).
pub fn list_devices(sdk: &Sdk) -> Vec<DeviceEntry> {
    let adb = sdk.adb();
    let Ok(list) = files::output(Command::new(&adb).arg("devices"), "adb devices") else {
        return Vec::new();
    };
    let mut entries = Vec::new();
    for line in list.lines().skip(1) {
        let Some((serial, state_raw)) = line.split_once('\t') else {
            continue;
        };
        let serial = serial.trim().to_string();
        let state_raw = state_raw.trim();
        let state: &'static str = match state_raw {
            "device" => "ready",
            "offline" => "offline",
            "unauthorized" => "unauthorized",
            _ => continue,
        };
        let kind: &'static str = if serial.starts_with("emulator-") {
            "emulator"
        } else {
            "device"
        };
        let abi = if state == "ready" {
            files::output(
                Command::new(&adb).args(["-s", &serial, "shell", "getprop", "ro.product.cpu.abi"]),
                "adb shell getprop",
            )
            .ok()
            .map(|s| s.trim().to_string())
        } else {
            None
        };
        entries.push(DeviceEntry {
            platform: "android",
            kind,
            id: serial,
            abi,
            state,
        });
    }
    entries
}

/// The device to run on: `serial`, else `$ANDROID_SERIAL`, else the only
/// one connected.
pub fn device(sdk: &Sdk, serial: Option<&str>) -> Result<Device> {
    let adb = sdk.adb();
    let list = files::output(Command::new(&adb).arg("devices"), "adb devices")?;
    let ready: Vec<&str> = list
        .lines()
        .skip(1)
        .filter_map(|l| l.split_once('\t'))
        .filter(|(_, state)| state.trim() == "device")
        .map(|(s, _)| s)
        .collect();
    let unauthorized = list.lines().any(|l| l.ends_with("unauthorized"));
    let wanted = serial
        .map(str::to_string)
        .or_else(|| std::env::var("ANDROID_SERIAL").ok());
    let serial = match (wanted, ready.as_slice()) {
        (Some(s), _) if ready.contains(&s.as_str()) => s,
        (Some(s), _) => bail!("device {s} is not connected. Connected: {ready:?}"),
        (None, [one]) => one.to_string(),
        (None, []) if unauthorized => bail!(
            "a device is connected but not authorized: unlock it and accept the \
             \"Allow USB debugging\" prompt"
        ),
        (None, []) => bail!(
            "no Android device found: connect a phone with USB debugging on, or start \
             an emulator"
        ),
        (None, many) => bail!(
            "{} devices are connected: pick one with --device <serial> ({})",
            many.len(),
            many.join(", ")
        ),
    };
    let abi_name = files::output(
        Command::new(&adb).args(["-s", &serial, "shell", "getprop", "ro.product.cpu.abi"]),
        "adb shell getprop",
    )?;
    let abi = Abi::parse(abi_name.trim())?;
    Ok(Device { serial, abi })
}

/// Installs `apk` on `device`, launches it, and (if `logs`) shows the app's
/// log until Ctrl-C.
impl Device {
    /// `adb -s <serial>`.
    pub fn adb(&self, sdk: &Sdk) -> Command {
        let mut c = Command::new(sdk.adb());
        c.args(["-s", &self.serial]);
        c
    }
}

/// Installs the APK and (re)starts the app.
pub fn install_and_launch(project: &Project, sdk: &Sdk, device: &Device, apk: &Path) -> Result<()> {
    let id = &project.config.app.id;
    step("Installing", format!("on {}", device.serial));
    let out = device.adb(sdk).arg("install").arg("-r").arg(apk).output()?;
    let text =
        String::from_utf8_lossy(&out.stdout).to_string() + &String::from_utf8_lossy(&out.stderr);
    if !out.status.success() || text.contains("Failure") {
        let hint = if text.contains("INSTALL_FAILED_UPDATE_INCOMPATIBLE") {
            format!(
                "\nAn app with the id {id} signed by another key is installed: uninstall it \
                 (`adb uninstall {id}`) and run again."
            )
        } else if text.contains("INSTALL_FAILED_USER_RESTRICTED") {
            "\nThe phone refused the install: unlock it and accept the install prompt \
             (on Xiaomi, also enable \"Install via USB\" in Developer options)."
                .to_string()
        } else {
            String::new()
        };
        bail!("adb install failed:\n{}{hint}", text.trim());
    }
    step("Launching", id);
    files::output(
        device.adb(sdk).args([
            "shell",
            "am",
            "start",
            "-S",
            // As the launcher starts it: opening the app from the launcher
            // later brings back this task instead of starting another.
            "-a",
            "android.intent.action.MAIN",
            "-c",
            "android.intent.category.LAUNCHER",
            "-n",
            &format!("{id}/dev.nilk.NilkActivity"),
        ]),
        "adb shell am start",
    )?;
    Ok(())
}

/// Starts showing the running app's log: Rust logs, and the app's warnings
/// and errors.
pub fn logs(project: &Project, sdk: &Sdk, device: &Device) -> Result<Child> {
    let id = &project.config.app.id;
    let mut pid = String::new();
    for _ in 0..40 {
        pid = files::output(
            device.adb(sdk).args(["shell", "pidof", "-s", id]),
            "adb shell pidof",
        )
        .unwrap_or_default()
        .trim()
        .to_string();
        if !pid.is_empty() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(250));
    }
    if pid.is_empty() {
        bail!("{id} started but is not running: it may have crashed. See `adb logcat`.");
    }
    // nilk-android logs under the tag "nilk"; everything else the process
    // logs only from warnings up, which still shows Java crashes.
    device
        .adb(sdk)
        .args([
            "logcat",
            "-v",
            "brief",
            &format!("--pid={pid}"),
            "nilk:V",
            "*:W",
        ])
        .spawn()
        .context("could not start adb logcat")
}

/// Lets the app reach `port` on this computer as its own localhost.
pub fn reverse(sdk: &Sdk, device: &Device, port: u16) -> Result<()> {
    let port = format!("tcp:{port}");
    files::output(
        device.adb(sdk).args(["reverse", &port, &port]),
        "adb reverse",
    )
    .map(drop)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn url_scheme_filter_lists_the_schemes() {
        assert_eq!(url_scheme_filter(&[]), "");
        let xml = url_scheme_filter(&["notes".into(), "my-app".into()]);
        assert!(
            xml.starts_with("            <intent-filter>\n                <action "),
            "{xml}"
        );
        assert!(
            xml.contains("                <data android:scheme=\"notes\" />\n"),
            "{xml}"
        );
        assert!(xml.contains("<data android:scheme=\"my-app\" />"), "{xml}");
        assert!(xml.contains("android.intent.category.BROWSABLE"), "{xml}");
    }

    #[test]
    fn abis() {
        assert_eq!(Abi::parse("arm64-v8a").unwrap(), Abi::Arm64);
        assert_eq!(Abi::parse("armv7-linux-androideabi").unwrap(), Abi::Armv7);
        assert!(Abi::parse("mips").is_err());
        assert_eq!(Abi::Armv7.clang_target(), "armv7a-linux-androideabi");
    }

    #[test]
    fn newest_ndk_wins() {
        let tmp = tempfile::tempdir().unwrap();
        for v in [
            "25.2.9519653",
            "27.1.12297006",
            "26.3.11579264",
            "not-a-version",
        ] {
            std::fs::create_dir(tmp.path().join(v)).unwrap();
        }
        assert_eq!(
            newest_ndk(tmp.path()).unwrap(),
            tmp.path().join("27.1.12297006")
        );
    }
}
