//! Plugins: crates in the app's dependency graph with native code, declared
//! under `[package.metadata.nilk.plugin]` in their `Cargo.toml`:
//!
//! ```toml
//! [package.metadata.nilk.plugin.android]
//! class = "com.example.battery.BatteryPlugin"  # implements dev.nilk.NilkPlugin
//! sources = "android"                          # Kotlin sources (the default)
//! dependencies = ["androidx.core:core-ktx:1.13.1"]
//! permissions = ["android.permission.VIBRATE"]
//! # Elements inside the manifest's <application>: providers, receivers, ..
//! application = ['<receiver android:name="com.example.battery.Receiver" android:exported="false" />']
//!
//! [package.metadata.nilk.plugin.ios]
//! class = "BatteryPlugin"                      # conforms to NilkPlugin
//! sources = "ios"                              # Swift sources (the default)
//! frameworks = ["CoreHaptics"]
//! info = { NSCameraUsageDescription = "Takes photos for your notes" }
//! ```
//!
//! The build copies the sources into the generated Gradle and Xcode
//! projects, adds the dependencies, permissions, manifest elements,
//! frameworks and Info.plist entries, and lists the classes for `NilkPlugins` to create.

use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use serde::Deserialize;

use crate::files;

#[derive(Debug, Clone, PartialEq)]
pub struct Plugin {
    /// The crate's package name.
    pub package: String,
    /// The directory holding its `Cargo.toml`.
    pub dir: PathBuf,
    pub android: Option<AndroidPlugin>,
    pub ios: Option<IosPlugin>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    android: Option<AndroidPlugin>,
    ios: Option<IosPlugin>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AndroidPlugin {
    pub class: String,
    #[serde(default = "android_sources")]
    pub sources: String,
    #[serde(default)]
    pub dependencies: Vec<String>,
    #[serde(default)]
    pub permissions: Vec<String>,
    /// XML elements for the manifest's `<application>`, as written.
    #[serde(default)]
    pub application: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct IosPlugin {
    pub class: String,
    #[serde(default = "ios_sources")]
    pub sources: String,
    #[serde(default)]
    pub frameworks: Vec<String>,
    #[serde(default)]
    pub info: BTreeMap<String, String>,
}

fn android_sources() -> String {
    "android".into()
}

fn ios_sources() -> String {
    "ios".into()
}

/// What `cargo metadata` says about one package, as far as plugins go.
pub struct PackageInfo<'a> {
    pub name: &'a str,
    pub manifest_path: &'a Path,
    pub metadata: Option<&'a serde_json::Value>,
}

/// The plugins among the normal (not dev or build) dependencies of `root`,
/// direct or not, in a stable order. `deps` maps a package id to its
/// normal dependencies' ids.
pub fn find(
    root: &str,
    packages: &HashMap<&str, PackageInfo<'_>>,
    deps: &HashMap<&str, Vec<&str>>,
) -> Result<Vec<Plugin>> {
    let mut seen = BTreeSet::new();
    let mut queue = VecDeque::from([root]);
    let mut plugins = Vec::new();
    while let Some(id) = queue.pop_front() {
        if !seen.insert(id) {
            continue;
        }
        queue.extend(deps.get(id).into_iter().flatten().copied());
        if id == root {
            continue;
        }
        let Some(pkg) = packages.get(id) else {
            continue;
        };
        let Some(value) = pkg.metadata.and_then(|m| m.pointer("/nilk/plugin")) else {
            continue;
        };
        let manifest: Manifest = serde_json::from_value(value.clone()).with_context(|| {
            format!(
                "[package.metadata.nilk.plugin] of {} ({})",
                pkg.name,
                pkg.manifest_path.display()
            )
        })?;
        let dir = pkg.manifest_path.parent().unwrap().to_path_buf();
        let plugin = Plugin {
            package: pkg.name.to_string(),
            dir,
            android: manifest.android,
            ios: manifest.ios,
        };
        plugin.check()?;
        plugins.push(plugin);
    }
    plugins.sort_by(|a, b| a.package.cmp(&b.package));
    Ok(plugins)
}

impl Plugin {
    fn check(&self) -> Result<()> {
        let ident = |s: &str| {
            !s.is_empty()
                && s.split('.').all(|p| {
                    p.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
                        && p.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
                })
        };
        if let Some(a) = &self.android
            && !ident(&a.class)
        {
            bail!(
                "plugin {}: android class {:?} is not a class name",
                self.package,
                a.class
            );
        }
        if let Some(i) = &self.ios
            && (!ident(&i.class) || i.class.contains('.'))
        {
            bail!(
                "plugin {}: ios class {:?} is not a Swift class name",
                self.package,
                i.class
            );
        }
        Ok(())
    }

    /// The directory for this plugin's sources in a generated project.
    fn dest(&self, root: &Path) -> PathBuf {
        root.join(self.package.replace('-', "_"))
    }
}

/// Copies the sources of `plugins` into `root/<package>`, removing the
/// directories of plugins no longer used.
fn sync_sources(plugins: &[(&Plugin, &str)], root: &Path) -> Result<()> {
    std::fs::create_dir_all(root)?;
    let keep: BTreeSet<PathBuf> = plugins.iter().map(|(p, _)| p.dest(root)).collect();
    for entry in std::fs::read_dir(root)? {
        let path = entry?.path();
        if !keep.contains(&path) {
            if path.is_dir() {
                std::fs::remove_dir_all(&path)?;
            } else {
                std::fs::remove_file(&path)?;
            }
        }
    }
    for (plugin, sources) in plugins {
        let from = plugin.dir.join(sources);
        if !from.is_dir() {
            bail!(
                "plugin {}: no {} directory for its native sources",
                plugin.package,
                from.display()
            );
        }
        files::sync_dir(&from, &plugin.dest(root))?;
    }
    Ok(())
}

/// What [`android`] puts in the Gradle build and the manifest.
pub struct AndroidParts {
    /// Gradle dependency lines.
    pub dependencies: String,
    /// `<uses-permission>` lines: the plugins' and the app's own.
    pub permissions: String,
    /// The plugins' elements inside `<application>`.
    pub application: String,
}

/// The Android parts: copies the Kotlin sources and writes the registry.
/// `app_permissions` are the app's own permissions.
pub fn android(
    plugins: &[Plugin],
    app_permissions: &[String],
    java_dir: &Path,
) -> Result<AndroidParts> {
    let used: Vec<(&Plugin, &str)> = plugins
        .iter()
        .filter_map(|p| p.android.as_ref().map(|a| (p, a.sources.as_str())))
        .collect();
    sync_sources(&used, &java_dir.join("nilk_plugins"))?;
    let creates: Vec<String> = plugins
        .iter()
        .filter_map(|p| p.android.as_ref())
        .map(|a| format!("{}()", a.class))
        .collect();
    files::write(
        &java_dir.join("nilk_generated/NilkGeneratedPlugins.kt"),
        format!(
            "// Generated by cargo-nilk from the app's plugins: edits here are overwritten.\n\
             package dev.nilk.generated\n\n\
             object NilkGeneratedPlugins {{\n    \
             fun create(): List<dev.nilk.NilkPlugin> = listOf({})\n}}\n",
            creates.join(", ")
        ),
    )?;
    let deps: BTreeSet<&str> = plugins
        .iter()
        .filter_map(|p| p.android.as_ref())
        .flat_map(|a| a.dependencies.iter().map(String::as_str))
        .collect();
    let deps = deps
        .iter()
        .map(|d| format!("    implementation(\"{}\")\n", files::kotlin_str(d)))
        .collect();
    // The template has INTERNET already.
    let perms: BTreeSet<&str> = plugins
        .iter()
        .filter_map(|p| p.android.as_ref())
        .flat_map(|a| a.permissions.iter().map(String::as_str))
        .chain(app_permissions.iter().map(String::as_str))
        .filter(|p| *p != "android.permission.INTERNET")
        .collect();
    let perms = perms
        .iter()
        .map(|p| format!("    <uses-permission android:name=\"{}\" />\n", xml_attr(p)))
        .collect();
    let application = plugins
        .iter()
        .filter_map(|p| p.android.as_ref())
        .flat_map(|a| &a.application)
        .map(|e| format!("        {}\n", e.trim()))
        .collect();
    Ok(AndroidParts {
        dependencies: deps,
        permissions: perms,
        application,
    })
}

/// What [`ios`] puts in project.yml.
pub struct IosParts {
    /// XcodeGen dependency lines.
    pub frameworks: String,
    /// Info.plist property lines.
    pub info: String,
    /// `SWIFT_ACTIVE_COMPILATION_CONDITIONS`: `NILK_INFO_<key>` for each
    /// Info.plist entry, so plugin code that Apple only allows with a
    /// purpose string (the camera, photos, ..) builds only when there is
    /// one.
    pub conditions: String,
}

/// The iOS parts: copies the Swift sources and writes the registry.
/// `app_info` are the app's own Info.plist entries; they win over the
/// plugins' ones.
pub fn ios(
    plugins: &[Plugin],
    app_info: &BTreeMap<String, String>,
    sources_dir: &Path,
) -> Result<IosParts> {
    let used: Vec<(&Plugin, &str)> = plugins
        .iter()
        .filter_map(|p| p.ios.as_ref().map(|i| (p, i.sources.as_str())))
        .collect();
    sync_sources(&used, &sources_dir.join("Plugins"))?;
    let creates: Vec<String> = plugins
        .iter()
        .filter_map(|p| p.ios.as_ref())
        .map(|i| format!("{}()", i.class))
        .collect();
    files::write(
        &sources_dir.join("NilkGeneratedPlugins.swift"),
        format!(
            "// Generated by cargo-nilk from the app's plugins: edits here are overwritten.\n\n\
             enum NilkGeneratedPlugins {{\n    \
             static func create() -> [NilkPlugin] {{ [{}] }}\n}}\n",
            creates.join(", ")
        ),
    )?;
    let frameworks: BTreeSet<&str> = plugins
        .iter()
        .filter_map(|p| p.ios.as_ref())
        .flat_map(|i| i.frameworks.iter().map(String::as_str))
        .collect();
    let frameworks = frameworks
        .iter()
        .map(|f| format!("      - sdk: \"{}.framework\"\n", files::quoted_str(f)))
        .collect();
    let mut info: BTreeMap<&str, &str> = app_info
        .iter()
        .map(|(k, v)| (k.as_str(), v.as_str()))
        .collect();
    for i in plugins.iter().filter_map(|p| p.ios.as_ref()) {
        for (k, v) in &i.info {
            info.entry(k.as_str()).or_insert(v.as_str());
        }
    }
    let conditions = info
        .keys()
        .filter(|k| k.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'))
        .map(|k| format!(" NILK_INFO_{k}"))
        .collect::<String>();
    let conditions = format!("\"$(inherited){conditions}\"");
    let info = info
        .iter()
        .map(|(k, v)| {
            format!(
                "        \"{}\": \"{}\"\n",
                files::quoted_str(k),
                files::quoted_str(v)
            )
        })
        .collect();
    Ok(IosParts {
        frameworks,
        info,
        conditions,
    })
}

fn xml_attr(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('"', "&quot;")
        .replace('<', "&lt;")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn json(s: &str) -> serde_json::Value {
        serde_json::from_str(s).unwrap()
    }

    #[test]
    fn finds_plugins_among_normal_dependencies() {
        let haptics = json(
            r#"{"nilk":{"plugin":{"android":{"class":"a.b.HapticsPlugin","permissions":["android.permission.VIBRATE"]},"ios":{"class":"HapticsPlugin"}}}}"#,
        );
        let other = json(r#"{"docs":{"rs":{}}}"#);
        let paths: Vec<PathBuf> = ["/app", "/h", "/o", "/dev"]
            .iter()
            .map(|d| Path::new(d).join("Cargo.toml"))
            .collect();
        let packages = HashMap::from([
            (
                "app",
                PackageInfo {
                    name: "app",
                    manifest_path: &paths[0],
                    metadata: None,
                },
            ),
            (
                "h",
                PackageInfo {
                    name: "nilk-haptics",
                    manifest_path: &paths[1],
                    metadata: Some(&haptics),
                },
            ),
            (
                "o",
                PackageInfo {
                    name: "other",
                    manifest_path: &paths[2],
                    metadata: Some(&other),
                },
            ),
            (
                "d",
                PackageInfo {
                    name: "dev-only",
                    manifest_path: &paths[3],
                    metadata: Some(&haptics),
                },
            ),
        ]);
        // `d` is only a dev-dependency: callers leave it out of `deps`.
        let deps = HashMap::from([("app", vec!["o"]), ("o", vec!["h"])]);
        let found = find("app", &packages, &deps).unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].package, "nilk-haptics");
        assert_eq!(found[0].dir, Path::new("/h"));
        let android = found[0].android.as_ref().unwrap();
        assert_eq!(android.sources, "android");
        assert_eq!(android.permissions, ["android.permission.VIBRATE"]);
        assert_eq!(found[0].ios.as_ref().unwrap().sources, "ios");
    }

    #[test]
    fn rejects_bad_manifests() {
        let path = PathBuf::from("/p/Cargo.toml");
        for bad in [
            r#"{"nilk":{"plugin":{"android":{"klass":"X"}}}}"#,
            r#"{"nilk":{"plugin":{"android":{"class":"a b"}}}}"#,
            r#"{"nilk":{"plugin":{"ios":{"class":"a.B"}}}}"#,
        ] {
            let meta = json(bad);
            let packages = HashMap::from([
                (
                    "app",
                    PackageInfo {
                        name: "app",
                        manifest_path: &path,
                        metadata: None,
                    },
                ),
                (
                    "p",
                    PackageInfo {
                        name: "p",
                        manifest_path: &path,
                        metadata: Some(&meta),
                    },
                ),
            ]);
            let deps = HashMap::from([("app", vec!["p"])]);
            assert!(find("app", &packages, &deps).is_err(), "{bad}");
        }
    }

    #[test]
    fn writes_sources_registry_and_build_lines() {
        let tmp = tempfile::tempdir().unwrap();
        let plugin_dir = tmp.path().join("nilk-haptics");
        files::write(
            &plugin_dir.join("android/HapticsPlugin.kt"),
            "class HapticsPlugin",
        )
        .unwrap();
        files::write(
            &plugin_dir.join("ios/HapticsPlugin.swift"),
            "class HapticsPlugin",
        )
        .unwrap();
        let plugin = Plugin {
            package: "nilk-haptics".into(),
            dir: plugin_dir,
            android: Some(AndroidPlugin {
                class: "a.b.HapticsPlugin".into(),
                sources: "android".into(),
                dependencies: vec!["androidx.core:core-ktx:1.13.1".into()],
                permissions: vec![
                    "android.permission.VIBRATE".into(),
                    "android.permission.INTERNET".into(),
                ],
                application: vec!["<receiver android:name=\"a.b.R\" />".into()],
            }),
            ios: Some(IosPlugin {
                class: "HapticsPlugin".into(),
                sources: "ios".into(),
                frameworks: vec!["CoreHaptics".into()],
                info: BTreeMap::from([("NSFooUsageDescription".into(), "Say \"hi\"".into())]),
            }),
        };
        let java = tmp.path().join("java");
        // A plugin removed since the last build.
        files::write(&java.join("nilk_plugins/old/Old.kt"), "x").unwrap();
        let app_perms = vec![
            "android.permission.CAMERA".to_string(),
            "android.permission.VIBRATE".to_string(),
        ];
        let parts = android(std::slice::from_ref(&plugin), &app_perms, &java).unwrap();
        assert_eq!(
            parts.application,
            "        <receiver android:name=\"a.b.R\" />\n"
        );
        assert_eq!(
            parts.dependencies,
            "    implementation(\"androidx.core:core-ktx:1.13.1\")\n"
        );
        assert_eq!(
            parts.permissions,
            "    <uses-permission android:name=\"android.permission.CAMERA\" />\n    \
             <uses-permission android:name=\"android.permission.VIBRATE\" />\n"
        );
        assert!(
            java.join("nilk_plugins/nilk_haptics/HapticsPlugin.kt")
                .is_file()
        );
        assert!(!java.join("nilk_plugins/old").exists());
        let registry =
            std::fs::read_to_string(java.join("nilk_generated/NilkGeneratedPlugins.kt")).unwrap();
        assert!(
            registry.contains("listOf(a.b.HapticsPlugin())"),
            "{registry}"
        );

        let sources = tmp.path().join("Sources");
        let app_info = BTreeMap::from([
            ("NSFooUsageDescription".to_string(), "App's".to_string()),
            ("NSBarUsageDescription".to_string(), "Bar".to_string()),
        ]);
        let parts = ios(std::slice::from_ref(&plugin), &BTreeMap::new(), &sources).unwrap();
        assert_eq!(parts.frameworks, "      - sdk: \"CoreHaptics.framework\"\n");
        assert_eq!(
            parts.info,
            "        \"NSFooUsageDescription\": \"Say \\\"hi\\\"\"\n"
        );
        assert_eq!(
            parts.conditions,
            "\"$(inherited) NILK_INFO_NSFooUsageDescription\""
        );
        let parts = ios(&[plugin], &app_info, &sources).unwrap();
        assert_eq!(
            parts.info,
            "        \"NSBarUsageDescription\": \"Bar\"\n        \
             \"NSFooUsageDescription\": \"App's\"\n"
        );
        assert_eq!(
            parts.conditions,
            "\"$(inherited) NILK_INFO_NSBarUsageDescription NILK_INFO_NSFooUsageDescription\""
        );
        assert!(
            sources
                .join("Plugins/nilk_haptics/HapticsPlugin.swift")
                .is_file()
        );
        let registry = std::fs::read_to_string(sources.join("NilkGeneratedPlugins.swift")).unwrap();
        assert!(registry.contains("[HapticsPlugin()]"), "{registry}");

        // No plugins: an empty registry.
        android(&[], &[], &java).unwrap();
        let registry =
            std::fs::read_to_string(java.join("nilk_generated/NilkGeneratedPlugins.kt")).unwrap();
        assert!(registry.contains("listOf()"), "{registry}");
        assert!(!java.join("nilk_plugins/nilk_haptics").exists());
    }
}
