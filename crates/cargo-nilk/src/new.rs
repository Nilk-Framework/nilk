//! `cargo nilk new`: a ready-to-run app crate.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};

use crate::config;
use crate::files;

pub struct NewOptions {
    pub path: PathBuf,
    pub name: Option<String>,
    pub id: Option<String>,
    /// A Nilk checkout to depend on by path instead of crates.io.
    pub nilk_path: Option<PathBuf>,
}

pub fn create(opts: &NewOptions) -> Result<()> {
    let crate_name = opts
        .path
        .file_name()
        .and_then(|n| n.to_str())
        .context("the path has no directory name")?
        .to_string();
    check_crate_name(&crate_name)?;
    let app_name = opts
        .name
        .clone()
        .unwrap_or_else(|| display_name(&crate_name));
    let app_id = opts
        .id
        .clone()
        .unwrap_or_else(|| format!("com.example.{}", crate_name.replace('-', "_")));
    config::check_app_id(&app_id)?;

    let dir = &opts.path;
    if dir.exists() && std::fs::read_dir(dir)?.next().is_some() {
        bail!("{} already exists and is not empty", dir.display());
    }

    let dep = nilk_dep(opts.nilk_path.as_deref())?;
    let (nilk, test, android, ios) = (
        dep("nilk"),
        dep("nilk-test"),
        dep("nilk-android"),
        dep("nilk-ios"),
    );
    let lib_name = crate_name.replace('-', "_");
    let name_toml = files::quoted_str(&app_name);
    let vars = [
        ("crate_name", crate_name.as_str()),
        ("nilk_dep", nilk.as_str()),
        ("nilk_test_dep", test.as_str()),
        ("nilk_android_dep", android.as_str()),
        ("nilk_ios_dep", ios.as_str()),
        ("app_name", name_toml.as_str()),
        ("app_id", app_id.as_str()),
    ];
    let write = |rel: &str, template: &str, vars: &[(&str, &str)]| {
        files::write(&dir.join(rel), files::render(template, vars))
    };
    write(
        "Cargo.toml",
        include_str!("../templates/new/Cargo.toml.tmpl"),
        &vars,
    )?;
    write(
        config::FILE,
        include_str!("../templates/new/Nilk.toml"),
        &vars,
    )?;
    write("src/lib.rs", include_str!("../templates/new/lib.rs"), &[])?;
    write(
        "tests/app.rs",
        include_str!("../templates/new/test.rs"),
        &[("crate_name", lib_name.as_str())],
    )?;
    write(
        ".gitignore",
        include_str!("../templates/new/gitignore"),
        &[],
    )?;
    files::write(&dir.join("assets/.gitkeep"), "")?;

    files::step(
        "Created",
        format!("{app_name} ({app_id}) in {}", dir.display()),
    );
    eprintln!(
        "\nNext:\n  cd {}\n  cargo test                 # on the mock backend\n  \
         cargo nilk run android     # on a phone or emulator\n  \
         cargo nilk doctor          # if something is missing",
        display_path(dir)
    );
    Ok(())
}

/// The dependency on Nilk crate `name`: the version of this cargo-nilk, or
/// a path into a local checkout.
fn nilk_dep(nilk_path: Option<&Path>) -> Result<impl Fn(&str) -> String + '_> {
    if let Some(root) = nilk_path
        && !root.join("crates/nilk/Cargo.toml").is_file()
    {
        bail!("{} is not a Nilk checkout (no crates/nilk)", root.display());
    }
    Ok(move |name: &str| match nilk_path {
        Some(root) => {
            let path = root.join("crates").join(name);
            format!(
                "{{ path = \"{}\" }}",
                files::quoted_str(&path.to_string_lossy())
            )
        }
        None => format!("\"{}\"", env!("CARGO_PKG_VERSION")),
    })
}

/// `cargo nilk plugin new`: a plugin crate with a working example method,
/// struct result and event on both platforms, and mock tests.
pub fn create_plugin(path: &Path, nilk_path: Option<&Path>) -> Result<()> {
    let crate_name = path
        .file_name()
        .and_then(|n| n.to_str())
        .context("the path has no directory name")?
        .to_string();
    check_crate_name(&crate_name)?;
    if path.exists() && std::fs::read_dir(path)?.next().is_some() {
        bail!("{} already exists and is not empty", path.display());
    }
    let dep = nilk_dep(nilk_path)?;
    let (nilk, test) = (dep("nilk"), dep("nilk-test"));
    let lib_name = crate_name.replace('-', "_");
    let mut class = display_name(&crate_name).replace(' ', "");
    if !class.ends_with("Plugin") {
        class.push_str("Plugin");
    }
    let kotlin_package = format!("com.example.{lib_name}");
    let vars = [
        ("crate_name", crate_name.as_str()),
        ("lib_name", lib_name.as_str()),
        ("channel", lib_name.as_str()),
        ("class", class.as_str()),
        ("kotlin_package", kotlin_package.as_str()),
        ("nilk_dep", nilk.as_str()),
        ("nilk_test_dep", test.as_str()),
    ];
    let write =
        |rel: &str, template: &str| files::write(&path.join(rel), files::render(template, &vars));
    write(
        "Cargo.toml",
        include_str!("../templates/plugin/Cargo.toml.tmpl"),
    )?;
    write("src/lib.rs", include_str!("../templates/plugin/lib.rs"))?;
    write(
        &format!("android/{class}.kt"),
        include_str!("../templates/plugin/Plugin.kt"),
    )?;
    write(
        &format!("ios/{class}.swift"),
        include_str!("../templates/plugin/Plugin.swift"),
    )?;
    write(
        "tests/plugin.rs",
        include_str!("../templates/plugin/test.rs"),
    )?;
    write("README.md", include_str!("../templates/plugin/README.md"))?;
    write(".gitignore", include_str!("../templates/plugin/gitignore"))?;
    files::step(
        "Created",
        format!("plugin {crate_name} in {}", path.display()),
    );
    eprintln!(
        "\nNext:\n  cd {}\n  cargo test                 # against a mock native side\n\n\
         Then add it to an app's [dependencies]: `cargo nilk run` builds its native code in.",
        display_path(path)
    );
    Ok(())
}

/// Cargo's rules, narrowed to what is also a valid Rust identifier once
/// `-` becomes `_`.
fn check_crate_name(name: &str) -> Result<()> {
    let ok = name.starts_with(|c: char| c.is_ascii_lowercase())
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-');
    if !ok {
        bail!(
            "{name:?} can't be a crate name: use lowercase letters, digits, - and _, \
             starting with a letter (the display name can be anything: --name \"My App\")"
        );
    }
    Ok(())
}

/// `my_cool-app` → `My Cool App`.
fn display_name(crate_name: &str) -> String {
    crate_name
        .split(['_', '-'])
        .filter(|w| !w.is_empty())
        .map(|w| {
            let mut c = w.chars();
            c.next().unwrap().to_ascii_uppercase().to_string() + c.as_str()
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn display_path(p: &Path) -> String {
    let s = p.to_string_lossy();
    if s.contains(' ') {
        format!("\"{s}\"")
    } else {
        s.into_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Config;

    #[test]
    fn names() {
        assert_eq!(display_name("my_cool-app"), "My Cool App");
        assert!(check_crate_name("my-app2").is_ok());
        for bad in ["MyApp", "2app", "my app", "my.app", ""] {
            assert!(check_crate_name(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn creates_a_plugin() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("nilk-battery");
        create_plugin(&path, None).unwrap();
        let cargo = std::fs::read_to_string(path.join("Cargo.toml")).unwrap();
        let cargo: toml::Table = toml::from_str(&cargo).unwrap();
        let plugin = &cargo["package"]["metadata"]["nilk"]["plugin"];
        assert_eq!(
            plugin["android"]["class"].as_str(),
            Some("com.example.nilk_battery.NilkBatteryPlugin")
        );
        assert_eq!(plugin["ios"]["class"].as_str(), Some("NilkBatteryPlugin"));
        let kt = std::fs::read_to_string(path.join("android/NilkBatteryPlugin.kt")).unwrap();
        assert!(kt.contains("package com.example.nilk_battery"));
        assert!(kt.contains("override val channel = \"nilk_battery\""));
        assert!(path.join("ios/NilkBatteryPlugin.swift").is_file());
        let lib = std::fs::read_to_string(path.join("src/lib.rs")).unwrap();
        assert!(lib.contains("Channel::new(\"nilk_battery\")"));
        let test = std::fs::read_to_string(path.join("tests/plugin.rs")).unwrap();
        assert!(test.contains("nilk_battery::greet"));
        assert!(create_plugin(&path, None).is_err());
    }

    #[test]
    fn creates_a_valid_project() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("my-app");
        create(&NewOptions {
            path: path.clone(),
            name: Some("Say \"hi\"".into()),
            id: None,
            nilk_path: None,
        })
        .unwrap();
        let config = Config::load(&path).unwrap();
        assert_eq!(config.app.name, "Say \"hi\"");
        assert_eq!(config.app.id, "com.example.my_app");

        let cargo = std::fs::read_to_string(path.join("Cargo.toml")).unwrap();
        let cargo: toml::Table = toml::from_str(&cargo).unwrap();
        assert_eq!(cargo["package"]["name"].as_str(), Some("my-app"));
        assert_eq!(
            cargo["dependencies"]["nilk"].as_str(),
            Some(env!("CARGO_PKG_VERSION"))
        );
        let test = std::fs::read_to_string(path.join("tests/app.rs")).unwrap();
        assert!(test.contains("use my_app::App;"));

        // Not into a non-empty directory.
        assert!(
            create(&NewOptions {
                path,
                name: None,
                id: None,
                nilk_path: None
            })
            .is_err()
        );
    }
}
