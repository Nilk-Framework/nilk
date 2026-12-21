//! `cargo nilk`: create, build and run Nilk apps on Android and iOS.
//!
//! ```sh
//! cargo install cargo-nilk
//! cargo nilk new my_app
//! cd my_app && cargo nilk run android
//! ```
//!
//! An app is a library crate with a `Nilk.toml` next to its `Cargo.toml`.
//! The Gradle and Xcode projects are generated into `target/nilk/` on
//! every build, using the Kotlin and Swift runtime that ships inside the
//! `nilk-android` and `nilk-ios` crates the app depends on, so they always
//! match the Rust side.

mod android;
mod config;
mod docs;
mod doctor;
mod files;
mod font_add;
mod fonts;
mod hot;
mod icon;
mod ios;
mod mcp;
mod new;
mod plugins;
mod project;
mod splash;

use std::path::PathBuf;

use anyhow::{Result, bail};
use clap::{Parser, Subcommand, ValueEnum};

use android::{Abi, BuildOptions, Profile};
use project::Project;

#[derive(Parser)]
#[command(name = "cargo nilk", bin_name = "cargo nilk", version, about)]
struct Cli {
    #[command(subcommand)]
    command: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Create a new app.
    New {
        /// Directory to create; its name is the crate name.
        path: PathBuf,
        /// Name shown under the app icon [default: from the directory name].
        #[arg(long)]
        name: Option<String>,
        /// App id, like com.example.my_app [default: com.example.<crate>].
        #[arg(long)]
        id: Option<String>,
        /// Depend on a local Nilk checkout instead of crates.io.
        #[arg(long, value_name = "DIR")]
        nilk_path: Option<PathBuf>,
    },
    /// Build the app.
    Build {
        platform: Platform,
        #[command(flatten)]
        common: Common,
        /// Android ABIs to build, comma-separated [default: arm64-v8a,x86_64].
        #[arg(long, value_delimiter = ',')]
        abi: Vec<String>,
    },
    /// Build, install and launch the app on a device, emulator or simulator.
    Run {
        platform: Platform,
        #[command(flatten)]
        common: Common,
        /// Android device serial (see `adb devices`) [default: the only one].
        #[arg(long)]
        device: Option<String>,
        /// Don't show the app's log after launching (Android).
        #[arg(long)]
        no_logs: bool,
        /// Don't watch the sources for hot reload (debug Android builds
        /// watch by default).
        #[arg(long)]
        no_watch: bool,
    },
    /// Check that the tools a build needs are installed.
    Doctor,
    /// Serve an MCP server over stdio for AI coding assistants.
    Mcp,
    /// Work with plugins: crates with native code apps can depend on.
    Plugin {
        #[command(subcommand)]
        command: PluginCmd,
    },
    /// Work with fonts.
    Font {
        #[command(subcommand)]
        command: FontCmd,
    },
}

#[derive(Subcommand)]
enum FontCmd {
    /// Download a font family from Google Fonts into assets/fonts/.
    Add {
        /// Font family name, as on Google Fonts (e.g. "Inter", "Space Grotesk").
        family: String,
        /// Comma-separated weights to download [default: all available].
        #[arg(long, value_delimiter = ',')]
        weights: Vec<u16>,
        /// The app's directory [default: nearest with Nilk.toml].
        #[arg(long, value_name = "DIR")]
        app: Option<std::path::PathBuf>,
    },
}

#[derive(Subcommand)]
enum PluginCmd {
    /// Create a plugin crate: Rust API, Kotlin and Swift sides, mock tests.
    New {
        /// Directory to create; its name is the crate name.
        path: PathBuf,
        /// Depend on a local Nilk checkout instead of crates.io.
        #[arg(long, value_name = "DIR")]
        nilk_path: Option<PathBuf>,
    },
}

#[derive(clap::Args)]
struct Common {
    /// Optimized build.
    #[arg(long)]
    release: bool,
    /// The app's directory [default: the nearest with a Nilk.toml].
    #[arg(long, value_name = "DIR")]
    app: Option<PathBuf>,
}

impl Common {
    fn profile(&self) -> Profile {
        if self.release {
            Profile::Release
        } else {
            Profile::Debug
        }
    }
}

#[derive(Clone, Copy, ValueEnum)]
enum Platform {
    Android,
    Ios,
}

fn main() {
    // `cargo nilk ..` runs us as `cargo-nilk nilk ..`.
    let mut args: Vec<_> = std::env::args_os().collect();
    if args.get(1).is_some_and(|a| a == "nilk") {
        args.remove(1);
    }
    let cli = Cli::parse_from(args);
    match run(cli.command) {
        Ok(true) => {}
        Ok(false) => std::process::exit(1),
        Err(e) => {
            eprintln!("{}: {e:#}", files::paint("1;31", "error"));
            std::process::exit(1);
        }
    }
}

fn run(cmd: Cmd) -> Result<bool> {
    match cmd {
        Cmd::New {
            path,
            name,
            id,
            nilk_path,
        } => {
            let nilk_path = nilk_path.map(|p| p.canonicalize()).transpose()?;
            new::create(&new::NewOptions {
                path,
                name,
                id,
                nilk_path,
            })?;
        }
        Cmd::Doctor => return Ok(doctor::run()),
        Cmd::Mcp => mcp::run()?,
        Cmd::Plugin {
            command: PluginCmd::New { path, nilk_path },
        } => {
            let nilk_path = nilk_path.map(|p| p.canonicalize()).transpose()?;
            new::create_plugin(&path, nilk_path.as_deref())?;
        }
        Cmd::Font {
            command:
                FontCmd::Add {
                    family,
                    weights,
                    app,
                },
        } => {
            let project = Project::find(app.as_deref())?;
            let assets = project.dir.join("assets");
            font_add::add(&assets, &family, &weights)?;
        }
        Cmd::Build {
            platform: Platform::Android,
            common,
            abi,
        } => {
            let project = Project::find(common.app.as_deref())?;
            let sdk = android::Sdk::find()?;
            let abis = if abi.is_empty() {
                Abi::DEFAULT.to_vec()
            } else {
                abi.iter().map(|a| Abi::parse(a)).collect::<Result<_>>()?
            };
            let apk = android::build(
                &project,
                &sdk,
                &BuildOptions {
                    profile: common.profile(),
                    abis,
                    features: Vec::new(),
                },
            )?;
            files::step("Finished", apk.display());
        }
        Cmd::Build {
            platform: Platform::Ios,
            common,
            abi,
        } => {
            if !abi.is_empty() {
                bail!("--abi is for Android");
            }
            let project = Project::find(common.app.as_deref())?;
            let built = ios::build(&project, common.profile(), &[ios::DEVICE, ios::SIMULATOR])?;
            files::step("Finished", built.xcodeproj.display());
            eprintln!(
                "Open it in Xcode to run on an iPhone (set ios.team_id in Nilk.toml for signing)."
            );
        }
        Cmd::Run {
            platform: Platform::Android,
            common,
            device,
            no_logs,
            no_watch,
        } => {
            let project = Project::find(common.app.as_deref())?;
            let sdk = android::Sdk::find()?;
            // Find the device first: no point building if there is none,
            // and only its ABI needs building.
            let device = android::device(&sdk, device.as_deref())?;
            let watch = !no_watch && common.profile() == Profile::Debug;
            let hot = match &project.nilk_dep {
                Some(dep) if watch => Some(dep),
                None if watch => {
                    eprintln!(
                        "{}: no hot reload: the app doesn't depend on `nilk` directly",
                        files::paint("1;33", "note")
                    );
                    None
                }
                _ => None,
            };
            // Before building: the server, so a port in use fails early, and
            // the sources the build compiles.
            let server = hot.map(|_| hot::Server::start()).transpose()?;
            let compiled = hot::Snapshot::take(&project);
            let opts = BuildOptions {
                profile: common.profile(),
                abis: vec![device.abi],
                features: hot
                    .map(|dep| format!("{dep}/hot-reload"))
                    .into_iter()
                    .collect(),
            };
            let apk = android::build(&project, &sdk, &opts)?;
            if server.is_some() {
                android::reverse(&sdk, &device, nilk_hot::PORT)?;
            }
            android::install_and_launch(&project, &sdk, &device, &apk)?;
            let logcat = if no_logs {
                None
            } else {
                let child = android::logs(&project, &sdk, &device)?;
                if server.is_none() {
                    files::step(
                        "Logs",
                        "Rust logs, and the app's warnings and errors (Ctrl-C to stop)",
                    );
                }
                Some(child)
            };
            match server {
                Some(server) => hot::Session {
                    project: &project,
                    sdk: &sdk,
                    device: &device,
                    opts,
                    server,
                    compiled,
                    logcat,
                }
                .run()?,
                None => {
                    // Ctrl-C (or the app's process ending) stops logcat:
                    // that's the normal way out, not an error.
                    if let Some(mut child) = logcat {
                        let _ = child.wait();
                    }
                }
            }
        }
        Cmd::Run {
            platform: Platform::Ios,
            common,
            device,
            no_logs: _,
            no_watch: _,
        } => {
            if device.is_some() {
                bail!(
                    "running on an iPhone goes through Xcode: `cargo nilk build ios`, then \
                     open the project it prints"
                );
            }
            let project = Project::find(common.app.as_deref())?;
            ios::run_simulator(&project, common.profile())?;
        }
    }
    Ok(true)
}
