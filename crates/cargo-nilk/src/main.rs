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
mod doctor;
mod files;
mod ios;
mod new;
mod project;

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
    },
    /// Check that the tools a build needs are installed.
    Doctor,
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
        } => {
            let project = Project::find(common.app.as_deref())?;
            let sdk = android::Sdk::find()?;
            // Find the device first: no point building if there is none,
            // and only its ABI needs building.
            let device = android::device(&sdk, device.as_deref())?;
            let apk = android::build(
                &project,
                &sdk,
                &BuildOptions {
                    profile: common.profile(),
                    abis: vec![device.abi],
                },
            )?;
            android::install_and_launch(&project, &sdk, &device, &apk, !no_logs)?;
        }
        Cmd::Run {
            platform: Platform::Ios,
            common,
            device,
            no_logs: _,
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
