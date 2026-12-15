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
//! # Elements inside the manifest's <queries>: apps this one may look for.
//! queries = ['<package android:name="io.metamask" />']
//!
//! [package.metadata.nilk.plugin.ios]
//! class = "BatteryPlugin"                      # conforms to NilkPlugin
//! sources = "ios"                              # Swift sources (the default)
//! frameworks = ["CoreHaptics"]
//! # Swift packages, added to the Xcode project.
//! packages = [{ url = "https://github.com/example/battery-kit", from = "1.2.0", products = ["BatteryKit"] }]
//! # Info.plist entries: a string, or a list of strings that is merged
//! # with the same list from other plugins and the app.
//! info = { NSCameraUsageDescription = "Takes photos for your notes", LSApplicationQueriesSchemes = ["metamask"] }
//! ```
//!
//! `class` may be left out for a plugin that only adds manifest or
//! Info.plist entries (and then has no native sources).
//!
//! The build copies the sources into the generated Gradle and Xcode
//! projects, adds the dependencies, packages, permissions, manifest
//! elements, frameworks and Info.plist entries, and lists the classes for
//! `NilkPlugins` to create.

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
    /// Leave out for a plugin without native code.
    #[serde(default)]
    pub class: Option<String>,
    #[serde(default = "android_sources")]
    pub sources: String,
    #[serde(default)]
    pub dependencies: Vec<String>,
    #[serde(default)]
    pub permissions: Vec<String>,
    /// XML elements for the manifest's `<application>`, as written.
    #[serde(default)]
    pub application: Vec<String>,
    /// XML elements for the manifest's `<queries>` (package visibility),
    /// as written: `<package>`s and `<intent>`s.
    #[serde(default)]
    pub queries: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct IosPlugin {
    /// Leave out for a plugin without native code.
    #[serde(default)]
    pub class: Option<String>,
    #[serde(default = "ios_sources")]
    pub sources: String,
    #[serde(default)]
    pub frameworks: Vec<String>,
    #[serde(default)]
    pub packages: Vec<SwiftPackage>,
    #[serde(default)]
    pub info: BTreeMap<String, InfoValue>,
}

/// A Swift package a plugin's code uses.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SwiftPackage {
    /// The package's git URL.
    pub url: String,
    /// The lowest version to use (up to the next major).
    pub from: String,
    /// The package's products to link.
    pub products: Vec<String>,
}

impl SwiftPackage {
    /// The name XcodeGen knows it by: the URL's last part, without
    /// `.git`.
    pub fn name(&self) -> &str {
        let url = self.url.trim_end_matches('/');
        let last = url.rsplit('/').next().unwrap_or(url);
        last.strip_suffix(".git").unwrap_or(last)
    }
}

/// An Info.plist value: a string, or a list of strings (such as
/// `LSApplicationQueriesSchemes`).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(untagged)]
pub enum InfoValue {
    Str(String),
    Array(Vec<String>),
}

impl From<&str> for InfoValue {
    fn from(s: &str) -> InfoValue {
        InfoValue::Str(s.to_owned())
    }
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
        if let Some(class) = self.android.as_ref().and_then(|a| a.class.as_ref())
            && !ident(class)
        {
            bail!(
                "plugin {}: android class {:?} is not a class name",
                self.package,
                class
            );
        }
        if let Some(class) = self.ios.as_ref().and_then(|i| i.class.as_ref())
            && (!ident(class) || class.contains('.'))
        {
            bail!(
                "plugin {}: ios class {:?} is not a Swift class name",
                self.package,
                class
            );
        }
        for package in self.ios.iter().flat_map(|i| &i.packages) {
            let name = package.name();
            if !package.url.starts_with("https://")
                || name.is_empty()
                || !name
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
            {
                bail!(
                    "plugin {}: Swift package url {:?} is not an https git URL",
                    self.package,
                    package.url
                );
            }
            if package.products.is_empty() {
                bail!(
                    "plugin {}: Swift package {} lists no products",
                    self.package,
                    package.url
                );
            }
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
    /// Whether Gradle must allow AndroidX: it refuses AndroidX libraries
    /// unless `android.useAndroidX` is set, and any dependency can be one
    /// or pull one in (Material does).
    pub use_androidx: bool,
    /// `<uses-permission>` lines: the plugins' and the app's own.
    pub permissions: String,
    /// The plugins' elements inside `<application>`.
    pub application: String,
    /// The plugins' `<queries>` element, or nothing.
    pub queries: String,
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
        .filter_map(|p| {
            let a = p.android.as_ref()?;
            a.class.as_ref().map(|_| (p, a.sources.as_str()))
        })
        .collect();
    sync_sources(&used, &java_dir.join("nilk_plugins"))?;
    let creates: Vec<String> = plugins
        .iter()
        .filter_map(|p| p.android.as_ref()?.class.as_ref())
        .map(|class| format!("{class}()"))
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
    let use_androidx = !deps.is_empty();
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
    // One <queries>, each element once.
    let queries: BTreeSet<&str> = plugins
        .iter()
        .filter_map(|p| p.android.as_ref())
        .flat_map(|a| a.queries.iter().map(|q| q.trim()))
        .collect();
    let queries = if queries.is_empty() {
        String::new()
    } else {
        let lines: String = queries.iter().map(|q| format!("        {q}\n")).collect();
        format!("    <queries>\n{lines}    </queries>\n")
    };
    Ok(AndroidParts {
        dependencies: deps,
        use_androidx,
        permissions: perms,
        application,
        queries,
    })
}

/// What [`ios`] puts in project.yml.
pub struct IosParts {
    /// XcodeGen dependency lines: frameworks and package products.
    pub frameworks: String,
    /// XcodeGen's top-level `packages:` section, or nothing.
    pub packages: String,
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
    app_info: &BTreeMap<String, InfoValue>,
    sources_dir: &Path,
) -> Result<IosParts> {
    let used: Vec<(&Plugin, &str)> = plugins
        .iter()
        .filter_map(|p| {
            let i = p.ios.as_ref()?;
            i.class.as_ref().map(|_| (p, i.sources.as_str()))
        })
        .collect();
    sync_sources(&used, &sources_dir.join("Plugins"))?;
    let creates: Vec<String> = plugins
        .iter()
        .filter_map(|p| p.ios.as_ref()?.class.as_ref())
        .map(|class| format!("{class}()"))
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
    let mut frameworks: String = frameworks
        .iter()
        .map(|f| format!("      - sdk: \"{}.framework\"\n", files::quoted_str(f)))
        .collect();
    let (packages, products) = swift_packages(plugins)?;
    for (package, product) in &products {
        frameworks.push_str(&format!(
            "      - package: \"{}\"\n        product: \"{}\"\n",
            files::quoted_str(package),
            files::quoted_str(product)
        ));
    }
    let info = merge_info(plugins, app_info)?;
    let conditions = info
        .keys()
        .filter(|k| k.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'))
        .map(|k| format!(" NILK_INFO_{k}"))
        .collect::<String>();
    let conditions = format!("\"$(inherited){conditions}\"");
    let info = info
        .iter()
        .map(|(k, v)| {
            let value = match v {
                InfoValue::Str(s) => format!("\"{}\"", files::quoted_str(s)),
                InfoValue::Array(list) => format!(
                    "[{}]",
                    list.iter()
                        .map(|s| format!("\"{}\"", files::quoted_str(s)))
                        .collect::<Vec<_>>()
                        .join(", ")
                ),
            };
            format!("        \"{}\": {value}\n", files::quoted_str(k))
        })
        .collect();
    Ok(IosParts {
        frameworks,
        packages,
        info,
        conditions,
    })
}

/// The app's Info.plist entries and the plugins': for a string the app's
/// value wins, then the first plugin's (by package name); lists are
/// merged, each value once, in order. A key that is a string in one place
/// and a list in another is an error.
fn merge_info<'a>(
    plugins: &'a [Plugin],
    app_info: &'a BTreeMap<String, InfoValue>,
) -> Result<BTreeMap<&'a str, InfoValue>> {
    let mut info: BTreeMap<&str, InfoValue> = app_info
        .iter()
        .map(|(k, v)| (k.as_str(), v.clone()))
        .collect();
    for (package, i) in plugins
        .iter()
        .filter_map(|p| p.ios.as_ref().map(|i| (&p.package, i)))
    {
        for (k, v) in &i.info {
            match (info.get_mut(k.as_str()), v) {
                (None, v) => {
                    info.insert(k.as_str(), v.clone());
                }
                (Some(InfoValue::Str(_)), InfoValue::Str(_)) => {}
                (Some(InfoValue::Array(have)), InfoValue::Array(more)) => {
                    for value in more {
                        if !have.contains(value) {
                            have.push(value.clone());
                        }
                    }
                }
                _ => bail!(
                    "Info.plist key {k}: plugin {package} gives a {} where the app or another plugin gives a {}",
                    kind(v),
                    kind(&info[k.as_str()])
                ),
            }
        }
    }
    Ok(info)
}

fn kind(v: &InfoValue) -> &'static str {
    match v {
        InfoValue::Str(_) => "string",
        InfoValue::Array(_) => "list",
    }
}

/// XcodeGen's `packages:` section and the (package, product) pairs to
/// link. Plugins naming the same package must agree on its URL and
/// version.
fn swift_packages(plugins: &[Plugin]) -> Result<(String, BTreeSet<(String, String)>)> {
    let mut packages: BTreeMap<String, (&str, &str)> = BTreeMap::new();
    let mut products = BTreeSet::new();
    for (owner, package) in plugins.iter().flat_map(|p| {
        p.ios
            .iter()
            .flat_map(move |i| i.packages.iter().map(move |k| (&p.package, k)))
    }) {
        let name = package.name().to_owned();
        match packages.get(&name) {
            Some(&(url, from)) if url != package.url || from != package.from => bail!(
                "plugin {owner}: Swift package {name} is {} from {}, but another plugin wants {url} from {from}",
                package.url,
                package.from
            ),
            _ => {
                packages.insert(name.clone(), (&package.url, &package.from));
            }
        }
        for product in &package.products {
            products.insert((name.clone(), product.clone()));
        }
    }
    if packages.is_empty() {
        return Ok((String::new(), products));
    }
    let mut out = String::from("packages:\n");
    for (name, (url, from)) in &packages {
        out.push_str(&format!(
            "  \"{}\":\n    url: \"{}\"\n    from: \"{}\"\n",
            files::quoted_str(name),
            files::quoted_str(url),
            files::quoted_str(from)
        ));
    }
    Ok((out, products))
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
                class: Some("a.b.HapticsPlugin".into()),
                sources: "android".into(),
                dependencies: vec!["androidx.core:core-ktx:1.13.1".into()],
                permissions: vec![
                    "android.permission.VIBRATE".into(),
                    "android.permission.INTERNET".into(),
                ],
                application: vec!["<receiver android:name=\"a.b.R\" />".into()],
                queries: Vec::new(),
            }),
            ios: Some(IosPlugin {
                class: Some("HapticsPlugin".into()),
                sources: "ios".into(),
                frameworks: vec!["CoreHaptics".into()],
                packages: Vec::new(),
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
        assert!(parts.use_androidx);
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
            ("NSFooUsageDescription".to_string(), "App's".into()),
            ("NSBarUsageDescription".to_string(), "Bar".into()),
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

        // No plugins: an empty registry, and no AndroidX.
        assert!(!android(&[], &[], &java).unwrap().use_androidx);
        let registry =
            std::fs::read_to_string(java.join("nilk_generated/NilkGeneratedPlugins.kt")).unwrap();
        assert!(registry.contains("listOf()"), "{registry}");
        assert!(!java.join("nilk_plugins/nilk_haptics").exists());
    }

    /// A plugin with only manifest entries: wallet schemes and packages.
    fn wallet_plugin(package: &str, schemes: &[&str], packages: &[&str]) -> Plugin {
        Plugin {
            package: package.into(),
            dir: PathBuf::from("/nonexistent"),
            android: Some(AndroidPlugin {
                class: None,
                sources: android_sources(),
                dependencies: Vec::new(),
                permissions: Vec::new(),
                application: Vec::new(),
                queries: packages
                    .iter()
                    .map(|p| format!("<package android:name=\"{p}\" />"))
                    .collect(),
            }),
            ios: Some(IosPlugin {
                class: None,
                sources: ios_sources(),
                frameworks: Vec::new(),
                packages: Vec::new(),
                info: BTreeMap::from([(
                    "LSApplicationQueriesSchemes".into(),
                    InfoValue::Array(schemes.iter().map(|s| s.to_string()).collect()),
                )]),
            }),
        }
    }

    #[test]
    fn queries_and_list_values_merge_without_native_code() {
        let tmp = tempfile::tempdir().unwrap();
        let a = wallet_plugin("nilk-a", &["metamask", "phantom"], &["io.metamask"]);
        let b = wallet_plugin(
            "nilk-b",
            &["phantom", "lobstr"],
            &["io.metamask", "app.phantom"],
        );
        let plugins = [a, b];

        let parts = android(&plugins, &[], &tmp.path().join("java")).unwrap();
        assert_eq!(
            parts.queries,
            "    <queries>\n        <package android:name=\"app.phantom\" />\n        \
             <package android:name=\"io.metamask\" />\n    </queries>\n"
        );
        let registry = std::fs::read_to_string(
            tmp.path()
                .join("java/nilk_generated/NilkGeneratedPlugins.kt"),
        )
        .unwrap();
        assert!(registry.contains("listOf()"), "{registry}");

        let app_info = BTreeMap::from([(
            "LSApplicationQueriesSchemes".to_string(),
            InfoValue::Array(vec!["mail".into(), "metamask".into()]),
        )]);
        let parts = ios(&plugins, &app_info, &tmp.path().join("Sources")).unwrap();
        assert_eq!(
            parts.info,
            "        \"LSApplicationQueriesSchemes\": [\"mail\", \"metamask\", \"phantom\", \"lobstr\"]\n"
        );
        // No plugin without code gets an Xcode registry entry.
        let registry =
            std::fs::read_to_string(tmp.path().join("Sources/NilkGeneratedPlugins.swift")).unwrap();
        assert!(registry.contains("{ [] }"), "{registry}");

        // No queries: no element at all.
        assert_eq!(
            android(&[], &[], &tmp.path().join("java")).unwrap().queries,
            ""
        );
    }

    #[test]
    fn a_string_and_a_list_for_one_key_is_an_error() {
        let tmp = tempfile::tempdir().unwrap();
        let plugin = wallet_plugin("nilk-a", &["metamask"], &[]);
        let app_info = BTreeMap::from([(
            "LSApplicationQueriesSchemes".to_string(),
            InfoValue::from("metamask"),
        )]);
        let err = ios(&[plugin], &app_info, &tmp.path().join("Sources"))
            .err()
            .unwrap()
            .to_string();
        assert!(err.contains("plugin nilk-a gives a list"), "{err}");
    }

    #[test]
    fn swift_packages_are_declared_once_and_linked() {
        let tmp = tempfile::tempdir().unwrap();
        let package = |url: &str, from: &str, products: &[&str]| SwiftPackage {
            url: url.into(),
            from: from.into(),
            products: products.iter().map(|p| p.to_string()).collect(),
        };
        let mut a = wallet_plugin("nilk-a", &[], &[]);
        a.ios.as_mut().unwrap().packages = vec![package(
            "https://github.com/reown-com/reown-swift.git",
            "1.0.0",
            &["WalletConnectSign"],
        )];
        let mut b = wallet_plugin("nilk-b", &[], &[]);
        b.ios.as_mut().unwrap().packages = vec![package(
            "https://github.com/reown-com/reown-swift.git",
            "1.0.0",
            &["ReownAppKit", "WalletConnectSign"],
        )];
        let parts = ios(
            &[a.clone(), b],
            &BTreeMap::new(),
            &tmp.path().join("Sources"),
        )
        .unwrap();
        assert_eq!(
            parts.packages,
            "packages:\n  \"reown-swift\":\n    url: \"https://github.com/reown-com/reown-swift.git\"\n    \
             from: \"1.0.0\"\n"
        );
        assert_eq!(
            parts.frameworks,
            "      - package: \"reown-swift\"\n        product: \"ReownAppKit\"\n      \
             - package: \"reown-swift\"\n        product: \"WalletConnectSign\"\n"
        );

        // Two versions of one package: an error naming both.
        let mut c = wallet_plugin("nilk-c", &[], &[]);
        c.ios.as_mut().unwrap().packages = vec![package(
            "https://github.com/reown-com/reown-swift.git",
            "2.0.0",
            &["WalletConnectSign"],
        )];
        let err = ios(&[a, c], &BTreeMap::new(), &tmp.path().join("Sources"))
            .err()
            .unwrap()
            .to_string();
        assert!(err.contains("2.0.0") && err.contains("1.0.0"), "{err}");
    }

    #[test]
    fn rejects_bad_swift_packages() {
        let mut plugin = wallet_plugin("nilk-a", &[], &[]);
        plugin.ios.as_mut().unwrap().packages = vec![SwiftPackage {
            url: "git@github.com:a/b.git".into(),
            from: "1.0.0".into(),
            products: vec!["B".into()],
        }];
        assert!(plugin.check().is_err());
        plugin.ios.as_mut().unwrap().packages[0].url = "https://github.com/a/b".into();
        assert!(plugin.check().is_ok());
        plugin.ios.as_mut().unwrap().packages[0].products.clear();
        assert!(plugin.check().is_err());
    }
}
