//! Writing generated projects: templates, and only touching files whose
//! content changed so Gradle and Xcode stay incremental.

use std::path::Path;
use std::process::Command;

use anyhow::{Context, Result, bail};

/// Replaces each `{{key}}` in `template`. Panics on a placeholder with no
/// value: templates are ours, so that is a bug.
pub fn render(template: &str, vars: &[(&str, &str)]) -> String {
    let mut out = template.to_string();
    for (key, value) in vars {
        out = out.replace(&format!("{{{{{key}}}}}"), value);
    }
    if let Some(i) = out.find("{{") {
        let end = out[i..].find("}}").map_or(out.len(), |e| i + e + 2);
        panic!("template placeholder {} has no value", &out[i..end]);
    }
    out
}

/// Escapes `s` for a double-quoted Kotlin string.
pub fn kotlin_str(s: &str) -> String {
    s.replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('$', "\\$")
}

/// Escapes `s` for a double-quoted YAML (or TOML) string.
pub fn quoted_str(s: &str) -> String {
    s.replace('\\', "\\\\").replace('"', "\\\"")
}

/// Writes `contents` to `path` unless it already holds exactly that.
pub fn write(path: &Path, contents: impl AsRef<[u8]>) -> Result<()> {
    let contents = contents.as_ref();
    if std::fs::read(path).is_ok_and(|old| old == contents) {
        return Ok(());
    }
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(path, contents).with_context(|| format!("writing {}", path.display()))
}

#[cfg(unix)]
pub fn make_executable(path: &Path) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let mut perms = std::fs::metadata(path)?.permissions();
    perms.set_mode(perms.mode() | 0o755);
    std::fs::set_permissions(path, perms)?;
    Ok(())
}

#[cfg(not(unix))]
pub fn make_executable(_: &Path) -> Result<()> {
    Ok(())
}

/// Makes `to` an exact copy of the directory `from`: copies what changed
/// and removes files that are no longer in `from`. A missing `from` leaves
/// `to` empty.
pub fn sync_dir(from: &Path, to: &Path) -> Result<()> {
    std::fs::create_dir_all(to)?;
    if from.is_dir() {
        for entry in std::fs::read_dir(from)? {
            let entry = entry?;
            let dest = to.join(entry.file_name());
            if entry.file_type()?.is_dir() {
                sync_dir(&entry.path(), &dest)?;
            } else {
                write(&dest, std::fs::read(entry.path())?)?;
            }
        }
    }
    for entry in std::fs::read_dir(to)? {
        let entry = entry?;
        if !from.join(entry.file_name()).exists() {
            let path = entry.path();
            if entry.file_type()?.is_dir() {
                std::fs::remove_dir_all(&path)?;
            } else {
                std::fs::remove_file(&path)?;
            }
        }
    }
    Ok(())
}

/// `text` in an ANSI style (`"1;32"`: bold green), if stderr is a terminal.
pub fn paint(style: &str, text: &str) -> String {
    use std::io::IsTerminal;
    if std::io::stderr().is_terminal() && std::env::var_os("NO_COLOR").is_none() {
        format!("\x1b[{style}m{text}\x1b[0m")
    } else {
        text.to_string()
    }
}

/// Prints a step, like cargo's status lines.
pub fn step(verb: &str, what: impl std::fmt::Display) {
    eprintln!("{} {what}", paint("1;32", &format!("{verb:>12}")));
}

/// Runs `cmd`, inheriting stdio; fails with `what` if it fails.
pub fn run(cmd: &mut Command, what: &str) -> Result<()> {
    let status = cmd
        .status()
        .with_context(|| format!("could not start {what} ({:?})", cmd.get_program()))?;
    if !status.success() {
        bail!("{what} failed ({status})");
    }
    Ok(())
}

/// Runs `cmd` and returns its stdout.
pub fn output(cmd: &mut Command, what: &str) -> Result<String> {
    let out = cmd
        .output()
        .with_context(|| format!("could not start {what} ({:?})", cmd.get_program()))?;
    if !out.status.success() {
        bail!(
            "{what} failed ({}):\n{}",
            out.status,
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_and_escapes() {
        assert_eq!(
            render("a {{x}} {{x}} {{y}}", &[("x", "1"), ("y", "2")]),
            "a 1 1 2"
        );
        assert_eq!(kotlin_str(r#"Say "hi" $5 \o/"#), r#"Say \"hi\" \$5 \\o/"#);
    }

    #[test]
    #[should_panic(expected = "{{missing}}")]
    fn missing_placeholder_panics() {
        render("{{missing}}", &[]);
    }

    #[test]
    fn write_skips_unchanged_and_sync_removes_stale() {
        let tmp = tempfile::tempdir().unwrap();
        let (from, to) = (tmp.path().join("from"), tmp.path().join("to"));
        write(&from.join("a/b.txt"), "b").unwrap();
        write(&to.join("stale.txt"), "x").unwrap();
        sync_dir(&from, &to).unwrap();
        assert_eq!(std::fs::read_to_string(to.join("a/b.txt")).unwrap(), "b");
        assert!(!to.join("stale.txt").exists());

        let mtime = || {
            std::fs::metadata(to.join("a/b.txt"))
                .unwrap()
                .modified()
                .unwrap()
        };
        let before = mtime();
        std::thread::sleep(std::time::Duration::from_millis(20));
        sync_dir(&from, &to).unwrap();
        assert_eq!(mtime(), before, "unchanged file was rewritten");
    }
}
