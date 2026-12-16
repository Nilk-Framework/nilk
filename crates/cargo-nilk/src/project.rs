//! The app being built: its crate (from `cargo metadata`), its `Nilk.toml`,
//! and where the native runtime of the Nilk version it uses lives.

use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, bail};
use serde::Deserialize;

use crate::config::{self, Config};
use crate::plugins::{self, PackageInfo, Plugin};

pub struct Project {
    /// The directory holding `Cargo.toml` and `Nilk.toml`.
    pub dir: PathBuf,
    pub manifest: PathBuf,
    pub config: Config,
    /// The package name (`cargo build -p`).
    pub package: String,
    /// The library's name: `lib<lib_name>.so` / `.a`.
    pub lib_name: String,
    pub crate_types: Vec<String>,
    /// Cargo's target directory; generated projects go in `<it>/nilk`.
    pub target_dir: PathBuf,
    /// `runtime/` of the `nilk-android` crate the app depends on.
    pub android_runtime: Option<PathBuf>,
    /// `runtime/` of the `nilk-ios` crate the app depends on.
    pub ios_runtime: Option<PathBuf>,
    /// The name the app uses for its `nilk` dependency (for
    /// `--features <it>/hot-reload`), if it has one.
    pub nilk_dep: Option<String>,
    /// The plugins in the app's dependency graph.
    pub plugins: Vec<Plugin>,
}

#[derive(Deserialize)]
struct Metadata {
    packages: Vec<Package>,
    target_directory: PathBuf,
    resolve: Option<Resolve>,
}

#[derive(Deserialize)]
struct Resolve {
    nodes: Vec<Node>,
}

#[derive(Deserialize)]
struct Node {
    id: String,
    #[serde(default)]
    deps: Vec<NodeDep>,
}

#[derive(Deserialize)]
struct NodeDep {
    pkg: String,
    #[serde(default)]
    dep_kinds: Vec<DepKind>,
}

#[derive(Deserialize)]
struct DepKind {
    kind: Option<String>,
}

#[derive(Deserialize)]
struct Package {
    id: String,
    name: String,
    metadata: Option<serde_json::Value>,
    manifest_path: PathBuf,
    targets: Vec<Target>,
    #[serde(default)]
    dependencies: Vec<Dependency>,
}

#[derive(Deserialize)]
struct Dependency {
    name: String,
    rename: Option<String>,
    kind: Option<String>,
}

#[derive(Deserialize)]
struct Target {
    name: String,
    kind: Vec<String>,
    crate_types: Vec<String>,
}

impl Project {
    /// Makes Cargo see pages added to or removed from `src/app`.
    ///
    /// `routes!` reads the folder when the crate compiles, but Cargo only
    /// recompiles a crate when a file it already knows changes, so a new
    /// page alone isn't seen. When the list of files in `src/app` differs
    /// from the last build's, this updates the crate root's modification
    /// time (not its contents), which Cargo does notice.
    pub fn refresh_routes(&self) -> Result<()> {
        refresh_routes(
            &self.dir,
            &self
                .target_dir
                .join("nilk")
                .join(&self.package)
                .join("routes"),
        )
    }

    /// The app in `dir`, or in the nearest parent of the current directory
    /// that has a `Nilk.toml`.
    pub fn find(dir: Option<&Path>) -> Result<Project> {
        let dir = match dir {
            Some(d) => {
                // Not `Path::canonicalize`: on Windows it returns a verbatim
                // path (`\\?\D:\...`), which then reaches the Gradle build
                // through `cargo metadata`, and Gradle can't read it.
                let d = dunce::canonicalize(d)
                    .with_context(|| format!("no directory {}", d.display()))?;
                if !d.join(config::FILE).is_file() {
                    bail!("no {} in {}", config::FILE, d.display());
                }
                d
            }
            None => {
                let cwd = std::env::current_dir()?;
                cwd.ancestors()
                    .find(|d| d.join(config::FILE).is_file())
                    .map(Path::to_path_buf)
                    .with_context(|| {
                        format!(
                            "no {} here or in a parent directory. Run this in a Nilk app \
                             (create one with `cargo nilk new <name>`), or pass --app <dir>",
                            config::FILE
                        )
                    })?
            }
        };
        let config = Config::load(&dir)?;
        let manifest = dir.join("Cargo.toml");
        let output = Command::new(cargo())
            .args(["metadata", "--format-version", "1", "--manifest-path"])
            .arg(&manifest)
            .output()
            .context("running `cargo metadata`")?;
        if !output.status.success() {
            bail!(
                "`cargo metadata` failed:\n{}",
                String::from_utf8_lossy(&output.stderr)
            );
        }
        let meta: Metadata = serde_json::from_slice(&output.stdout)?;
        Project::from_metadata(dir, manifest, config, meta)
    }

    fn from_metadata(
        dir: PathBuf,
        manifest: PathBuf,
        config: Config,
        meta: Metadata,
    ) -> Result<Project> {
        let same = |a: &Path, b: &Path| a.canonicalize().ok() == b.canonicalize().ok();
        let package = meta
            .packages
            .iter()
            .find(|p| same(&p.manifest_path, &manifest))
            .with_context(|| format!("{} is not a package", manifest.display()))?;
        let lib = package
            .targets
            .iter()
            .find(|t| t.kind.iter().any(|k| k == "lib" || k.ends_with("lib")))
            .with_context(|| {
                format!(
                    "{} has no [lib]: a Nilk app is a library that the Android and iOS apps load",
                    package.name
                )
            })?;
        // Runtimes come from the backend crates in the app's own dependency
        // tree, so they always match the Rust code they talk to.
        let runtime = |name: &str| {
            meta.packages
                .iter()
                .filter(|p| p.name == name)
                .map(|p| p.manifest_path.parent().unwrap().join("runtime"))
                .find(|d| d.is_dir())
        };
        let nilk_dep = package
            .dependencies
            .iter()
            .find(|d| d.name == "nilk" && d.kind.is_none())
            .map(|d| d.rename.clone().unwrap_or_else(|| d.name.clone()));
        let plugins = find_plugins(&meta, &package.id)?;
        Ok(Project {
            plugins,
            nilk_dep,
            package: package.name.clone(),
            lib_name: lib.name.replace('-', "_"),
            crate_types: lib.crate_types.clone(),
            target_dir: meta.target_directory,
            android_runtime: runtime("nilk-android"),
            ios_runtime: runtime("nilk-ios"),
            dir,
            manifest,
            config,
        })
    }

    /// Fails unless the library is built as `crate_type`.
    pub fn require_crate_type(&self, crate_type: &str, platform: &str) -> Result<()> {
        if !self.crate_types.iter().any(|t| t == crate_type) {
            bail!(
                "{platform} needs a {crate_type} library: add \"{crate_type}\" to `crate-type` \
                 under [lib] in {}",
                self.manifest.display()
            );
        }
        Ok(())
    }

    /// Where generated platform projects go.
    pub fn out_dir(&self, platform: &str) -> PathBuf {
        self.target_dir
            .join("nilk")
            .join(&self.package)
            .join(platform)
    }

    pub fn assets_dir(&self) -> PathBuf {
        self.dir.join("assets")
    }

    /// The Xcode/Gradle project name: the app name without spaces or
    /// punctuation.
    pub fn project_name(&self) -> String {
        let name: String = self
            .config
            .app
            .name
            .split(|c: char| !c.is_ascii_alphanumeric())
            .filter(|w| !w.is_empty())
            .map(|w| {
                let mut c = w.chars();
                c.next().unwrap().to_ascii_uppercase().to_string() + c.as_str()
            })
            .collect();
        if name.is_empty() || name.starts_with(|c: char| c.is_ascii_digit()) {
            format!("App{name}")
        } else {
            name
        }
    }
}

/// The plugins `root` depends on (not as dev- or build-dependencies).
fn find_plugins(meta: &Metadata, root: &str) -> Result<Vec<Plugin>> {
    let Some(resolve) = &meta.resolve else {
        return Ok(Vec::new());
    };
    let packages = meta
        .packages
        .iter()
        .map(|p| {
            (
                p.id.as_str(),
                PackageInfo {
                    name: &p.name,
                    manifest_path: &p.manifest_path,
                    metadata: p.metadata.as_ref(),
                },
            )
        })
        .collect();
    let deps = resolve
        .nodes
        .iter()
        .map(|n| {
            let normal = n
                .deps
                .iter()
                .filter(|d| d.dep_kinds.is_empty() || d.dep_kinds.iter().any(|k| k.kind.is_none()))
                .map(|d| d.pkg.as_str())
                .collect();
            (n.id.as_str(), normal)
        })
        .collect();
    plugins::find(root, &packages, &deps)
}

/// The `cargo` that ran us (`cargo nilk ..` sets `$CARGO`).
pub fn cargo() -> String {
    std::env::var("CARGO").unwrap_or_else(|_| "cargo".into())
}

/// [`Project::refresh_routes`] for the crate in `dir`, keeping the list of
/// files in `stamp`.
fn refresh_routes(dir: &Path, stamp: &Path) -> Result<()> {
    let app = dir.join("src/app");
    if !app.is_dir() {
        return Ok(());
    }
    let mut files = Vec::new();
    list_files(&app, &app, &mut files);
    files.sort();
    let list = files.join("\n");
    if std::fs::read_to_string(stamp).is_ok_and(|old| old == list) {
        return Ok(());
    }
    let root = ["src/lib.rs", "src/main.rs"]
        .iter()
        .map(|f| dir.join(f))
        .find(|f| f.is_file());
    // The first build has no stamp, and compiles the crate anyway.
    if let Some(root) = root
        && stamp.exists()
    {
        std::fs::File::options()
            .write(true)
            .open(&root)
            .and_then(|f| f.set_modified(std::time::SystemTime::now()))
            .with_context(|| format!("updating {}", root.display()))?;
    }
    if let Some(parent) = stamp.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(stamp, list).with_context(|| format!("writing {}", stamp.display()))
}

/// The `.rs` files below `dir`, relative to `base`.
fn list_files(base: &Path, dir: &Path, out: &mut Vec<String>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for e in entries.flatten() {
        let path = e.path();
        if path.is_dir() {
            list_files(base, &path, out);
        } else if path.extension().is_some_and(|x| x == "rs")
            && let Ok(rel) = path.strip_prefix(base)
        {
            out.push(rel.to_string_lossy().replace('\\', "/"));
        }
    }
}

#[cfg(test)]
mod routes_tests {
    use super::refresh_routes;
    use std::time::{Duration, SystemTime};

    fn age(path: &std::path::Path) {
        let old = SystemTime::now() - Duration::from_secs(3600);
        std::fs::File::options()
            .write(true)
            .open(path)
            .unwrap()
            .set_modified(old)
            .unwrap();
    }

    fn fresh(path: &std::path::Path) -> bool {
        let m = std::fs::metadata(path).unwrap().modified().unwrap();
        SystemTime::now().duration_since(m).unwrap() < Duration::from_secs(60)
    }

    #[test]
    fn a_new_page_touches_the_crate_root() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        let stamp = dir.join("target/routes");
        let lib = dir.join("src/lib.rs");
        crate::files::write(&lib, "nilk::routes!();").unwrap();
        crate::files::write(&dir.join("src/app/index.rs"), "").unwrap();

        // First build: the list is kept; the crate compiles anyway.
        age(&lib);
        refresh_routes(dir, &stamp).unwrap();
        assert!(!fresh(&lib));
        assert_eq!(std::fs::read_to_string(&stamp).unwrap(), "index.rs");

        // Nothing new: untouched.
        refresh_routes(dir, &stamp).unwrap();
        assert!(!fresh(&lib));

        // A new page, in a folder: touched, contents kept.
        crate::files::write(&dir.join("src/app/notes/[id].rs"), "").unwrap();
        refresh_routes(dir, &stamp).unwrap();
        assert!(fresh(&lib));
        assert_eq!(std::fs::read_to_string(&lib).unwrap(), "nilk::routes!();");
        assert_eq!(
            std::fs::read_to_string(&stamp).unwrap(),
            "index.rs\nnotes/[id].rs"
        );

        // A page removed: touched again.
        age(&lib);
        std::fs::remove_file(dir.join("src/app/index.rs")).unwrap();
        refresh_routes(dir, &stamp).unwrap();
        assert!(fresh(&lib));
    }

    #[test]
    fn apps_without_src_app_are_left_alone() {
        let tmp = tempfile::tempdir().unwrap();
        let stamp = tmp.path().join("target/routes");
        crate::files::write(&tmp.path().join("src/lib.rs"), "").unwrap();
        refresh_routes(tmp.path(), &stamp).unwrap();
        assert!(!stamp.exists());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn project(name: &str) -> Project {
        let config = Config::parse(&format!("[app]\nname = \"{name}\"\nid = \"a.b\"\n")).unwrap();
        Project {
            dir: PathBuf::new(),
            manifest: PathBuf::new(),
            config,
            package: "p".into(),
            lib_name: "p".into(),
            crate_types: vec![],
            target_dir: PathBuf::new(),
            android_runtime: None,
            ios_runtime: None,
            nilk_dep: None,
            plugins: Vec::new(),
        }
    }

    #[test]
    fn app_paths_are_not_verbatim() {
        let app = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/counter");
        let project = Project::find(Some(&app)).unwrap();
        for path in [&project.dir, &project.manifest, &project.target_dir] {
            assert!(
                !path.to_string_lossy().starts_with(r"\\?\"),
                "{}",
                path.display()
            );
        }
    }

    #[test]
    fn project_names() {
        assert_eq!(project("My App").project_name(), "MyApp");
        assert_eq!(project("todo-list 2").project_name(), "TodoList2");
        assert_eq!(project("2048").project_name(), "App2048");
        assert_eq!(project("🎉").project_name(), "App");
    }
}
