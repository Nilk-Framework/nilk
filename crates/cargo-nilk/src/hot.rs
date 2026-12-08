//! Hot reload for `cargo nilk run android` (debug builds): watches the
//! app's Rust sources; edits inside `ui!` / `rsx!` blocks are sent to the
//! running app as patches, anything else rebuilds and relaunches it.
//!
//! The app connects to [`nilk_hot::PORT`] on its localhost, which
//! `adb reverse` forwards here. Each message carries every patch in effect
//! (the difference between the sources the app was built from and the
//! files now); the app answers whether it could apply them.

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::Child;
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, SystemTime};

use anyhow::{Context, Result};
use nilk_hot::{BlockPatch, Message, Reply};

use crate::android::{self, BuildOptions, Device, Sdk};
use crate::files::{paint, step};
use crate::project::Project;

/// Listens for the app; bind it before building, so a port in use fails
/// early.
pub struct Server {
    connections: Receiver<TcpStream>,
}

impl Server {
    pub fn start() -> Result<Server> {
        let listener = TcpListener::bind(("127.0.0.1", nilk_hot::PORT)).with_context(|| {
            format!(
                "hot reload needs port {} (is another `cargo nilk run` watching?); \
                 pass --no-watch to run without it",
                nilk_hot::PORT
            )
        })?;
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                if tx.send(stream).is_err() {
                    return;
                }
            }
        });
        Ok(Server { connections: rx })
    }
}

/// The app's sources: `.rs` files under its directory (not in `target/`
/// or hidden directories).
fn source_files(dir: &Path, skip: &Path, out: &mut BTreeMap<PathBuf, SystemTime>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for e in entries.flatten() {
        let path = e.path();
        let name = e.file_name();
        let name = name.to_string_lossy();
        let Ok(kind) = e.file_type() else { continue };
        if kind.is_dir() {
            if name.starts_with('.') || name == "target" || path == skip {
                continue;
            }
            source_files(&path, skip, out);
        } else if name.ends_with(".rs")
            && let Ok(modified) = e.metadata().and_then(|m| m.modified())
        {
            out.insert(path, modified);
        }
    }
}

/// The text of every source file: what a build compiles.
pub struct Snapshot(BTreeMap<PathBuf, String>);

impl Snapshot {
    pub fn take(project: &Project) -> Snapshot {
        let mut files = BTreeMap::new();
        source_files(&project.dir, &project.target_dir, &mut files);
        Snapshot(
            files
                .into_keys()
                .filter_map(|f| std::fs::read_to_string(&f).ok().map(|s| (f, s)))
                .collect(),
        )
    }
}

/// What to rebuild with.
pub struct Session<'a> {
    pub project: &'a Project,
    pub sdk: &'a Sdk,
    pub device: &'a Device,
    pub opts: BuildOptions,
    pub server: Server,
    /// The sources the running app was built from.
    pub compiled: Snapshot,
    /// `adb logcat`, if logs are shown.
    pub logcat: Option<Child>,
}

/// The app, connected.
struct Client {
    reader: BufReader<TcpStream>,
    writer: TcpStream,
}

impl Client {
    fn new(stream: TcpStream) -> Result<Client> {
        stream.set_read_timeout(Some(Duration::from_secs(10)))?;
        Ok(Client {
            writer: stream.try_clone()?,
            reader: BufReader::new(stream),
        })
    }

    fn send(&mut self, message: &Message) -> Result<Reply> {
        let json = serde_json::to_string(message)?;
        writeln!(self.writer, "{json}")?;
        let mut line = String::new();
        if self.reader.read_line(&mut line)? == 0 {
            anyhow::bail!("the app closed the connection");
        }
        Ok(serde_json::from_str(&line)?)
    }
}

enum Change {
    Patches(BTreeMap<PathBuf, Vec<BlockPatch>>),
    Rebuild(String),
    /// A file doesn't parse (probably mid-edit): wait for the next save.
    Wait(String),
}

impl Session<'_> {
    fn relative<'p>(&self, path: &'p Path) -> &'p Path {
        path.strip_prefix(&self.project.dir).unwrap_or(path)
    }

    fn scan(&self) -> BTreeMap<PathBuf, SystemTime> {
        let mut files = BTreeMap::new();
        source_files(&self.project.dir, &self.project.target_dir, &mut files);
        files
    }

    /// The sources now, compared with the compiled ones.
    fn change(&self, files: &BTreeMap<PathBuf, SystemTime>) -> Change {
        let mut patches = BTreeMap::new();
        for path in self.compiled.0.keys() {
            if !files.contains_key(path) {
                return Change::Rebuild(format!("{} was removed", self.relative(path).display()));
            }
        }
        for path in files.keys() {
            let Some(old) = self.compiled.0.get(path) else {
                return Change::Rebuild(format!("{} is new", self.relative(path).display()));
            };
            let Ok(new) = std::fs::read_to_string(path) else {
                continue;
            };
            if *old == new {
                continue;
            }
            match nilk_syntax::hot::diff_file(&path.display().to_string(), old, &new) {
                Ok(p) if p.is_empty() => {}
                Ok(p) => {
                    patches.insert(path.clone(), p);
                }
                // Messages name the file by its absolute path: shorten it.
                Err(e) => {
                    let why = e.reason.replace(
                        &path.display().to_string(),
                        &self.relative(path).display().to_string(),
                    );
                    return if e.syntax_error {
                        Change::Wait(why)
                    } else {
                        Change::Rebuild(why)
                    };
                }
            }
        }
        Change::Patches(patches)
    }

    /// Rebuilds, reinstalls and relaunches. On a build error the app keeps
    /// running what it had.
    fn rebuild(&mut self, why: &str) -> bool {
        step("Rebuilding", why);
        let snapshot = Snapshot::take(self.project);
        let apk = match android::build(self.project, self.sdk, &self.opts) {
            Ok(apk) => apk,
            Err(e) => {
                eprintln!("{}: {e:#}", paint("1;31", "error"));
                return false;
            }
        };
        // Again: the device may have reconnected (unlocking a phone can do
        // that), which drops its reverse rules, and the app could not
        // reach us any more.
        if let Err(e) = android::reverse(self.sdk, self.device, nilk_hot::PORT) {
            eprintln!("{}: {e:#}", paint("1;33", "warning"));
        }
        if let Err(e) = android::install_and_launch(self.project, self.sdk, self.device, &apk) {
            eprintln!("{}: {e:#}", paint("1;31", "error"));
            return false;
        }
        self.compiled = snapshot;
        if let Some(mut old) = self.logcat.take() {
            let _ = old.kill();
            let _ = old.wait();
            self.logcat = android::logs(self.project, self.sdk, self.device)
                .map_err(|e| eprintln!("{}: {e:#}", paint("1;33", "warning")))
                .ok();
        }
        true
    }

    /// Watches until interrupted.
    pub fn run(mut self) -> Result<()> {
        step(
            "Watching",
            "ui!/rsx! edits reload in place; other edits rebuild (Ctrl-C to stop)",
        );
        let mut client: Option<Client> = None;
        // Patches in effect in the app.
        let mut applied: BTreeMap<PathBuf, Vec<BlockPatch>> = BTreeMap::new();
        let mut seen = self.scan();
        loop {
            // A new connection: the app (re)started, from the compiled code.
            while let Ok(stream) = self.server.connections.try_recv() {
                client = Client::new(stream).ok();
                if !applied.is_empty()
                    && let Some(c) = &mut client
                    && !matches!(c.send(&message(&applied)), Ok(Reply::Applied))
                {
                    applied.clear();
                    if self.rebuild("the app restarted") {
                        seen = self.scan();
                    }
                }
            }
            std::thread::sleep(Duration::from_millis(250));
            let mut files = self.scan();
            if files == seen {
                continue;
            }
            // Let a save settle (editors write, then rename).
            std::thread::sleep(Duration::from_millis(100));
            files = self.scan();
            seen = files.clone();

            let patches = match self.change(&files) {
                Change::Wait(why) => {
                    eprintln!("{}: {why}", paint("1;33", "waiting"));
                    continue;
                }
                Change::Rebuild(why) => {
                    client = None;
                    applied.clear();
                    self.rebuild(&why);
                    seen = self.scan();
                    continue;
                }
                Change::Patches(p) => p,
            };
            if patches == applied {
                continue;
            }
            let reply = match &mut client {
                Some(c) => c.send(&message(&patches)),
                None => Err(anyhow::anyhow!("the app isn't connected")),
            };
            match reply {
                Ok(Reply::Applied) => {
                    let changed: Vec<String> = patches
                        .keys()
                        .chain(applied.keys())
                        .filter(|f| patches.get(*f) != applied.get(*f))
                        .map(|f| self.relative(f).display().to_string())
                        .collect::<std::collections::BTreeSet<_>>()
                        .into_iter()
                        .collect();
                    step("Reloaded", changed.join(", "));
                    applied = patches;
                }
                Ok(Reply::Failed(why)) => {
                    client = None;
                    applied.clear();
                    self.rebuild(&format!("the app couldn't apply the edit: {why}"));
                    seen = self.scan();
                }
                Err(e) => {
                    client = None;
                    applied.clear();
                    self.rebuild(&format!("{e:#}"));
                    seen = self.scan();
                }
            }
        }
    }
}

fn message(patches: &BTreeMap<PathBuf, Vec<BlockPatch>>) -> Message {
    Message::new(patches.values().flatten().cloned().collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_sources_but_not_build_output() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        for f in [
            "src/lib.rs",
            "src/screens/home.rs",
            "target/debug/build/x.rs",
            ".git/hooks/x.rs",
            "build/out/gen.rs",
            "README.md",
        ] {
            crate::files::write(&root.join(f), "").unwrap();
        }
        let mut found = BTreeMap::new();
        source_files(root, &root.join("build"), &mut found);
        let found: Vec<_> = found
            .keys()
            .map(|p| {
                p.strip_prefix(root)
                    .unwrap()
                    .to_string_lossy()
                    .replace('\\', "/")
            })
            .collect();
        assert_eq!(found, ["src/lib.rs", "src/screens/home.rs"]);
    }
}
