//! `cargo nilk mcp`: MCP server over stdio for AI coding assistants.

use anyhow::Result;
use rmcp::{
    ServiceExt,
    handler::server::wrapper::Parameters,
    schemars::{self, JsonSchema},
    tool, tool_router,
    transport::stdio,
};
use serde::Deserialize;
use std::path::{Path, PathBuf};

use crate::new::{self, NewOptions};

#[derive(Clone)]
struct Server;

#[derive(Debug, Deserialize, JsonSchema)]
struct NewAppInput {
    /// App directory path relative to the working directory. Its last
    /// component becomes the crate name (lowercase letters, digits, `-`
    /// and `_`, starting with a letter).
    path: String,
    /// Display name shown under the app icon (default: derived from path).
    #[serde(default)]
    name: Option<String>,
    /// Reverse-DNS app id like `com.example.my_app` (default:
    /// `com.example.<crate>`).
    #[serde(default)]
    id: Option<String>,
}

#[tool_router(server_handler)]
impl Server {
    #[tool(description = "Create a new Nilk app. `path` is relative to the \
        working directory; its last component becomes the crate name. \
        Errors if the path would escape the working directory.")]
    fn new_app(&self, Parameters(input): Parameters<NewAppInput>) -> String {
        let cwd = match std::env::current_dir() {
            Ok(d) => d,
            Err(e) => return format!("error: {e:#}"),
        };
        match new_app_in(&cwd, input) {
            Ok(msg) => msg,
            Err(e) => format!("error: {e:#}"),
        }
    }
}

fn new_app_in(cwd: &Path, input: NewAppInput) -> Result<String> {
    let dest = cwd.join(&input.path);
    if !is_inside(&dest, cwd) {
        anyhow::bail!("path {} escapes the working directory", dest.display());
    }
    new::create(&NewOptions {
        path: dest.clone(),
        name: input.name,
        id: input.id,
        nilk_path: None,
    })?;
    Ok(format!("Created Nilk app at {}", dest.display()))
}

/// Returns true if `path` (which may not exist yet) is inside `root`.
/// Walks up to the first existing ancestor before comparing, so a
/// not-yet-created directory is still correctly confined.
fn is_inside(path: &Path, root: &Path) -> bool {
    let root = match root.canonicalize() {
        Ok(r) => r,
        Err(_) => return false,
    };
    let mut check = path.to_path_buf();
    loop {
        if let Ok(canon) = check.canonicalize() {
            return canon.starts_with(&root);
        }
        let parent: PathBuf = match check.parent() {
            Some(p) if p != check => p.to_path_buf(),
            _ => return false,
        };
        check = parent;
    }
}

pub fn run() -> Result<()> {
    tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?
        .block_on(async {
            let service = Server.serve(stdio()).await?;
            service.waiting().await?;
            Ok(())
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn path_confinement() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        assert!(is_inside(&root.join("my-app"), root));
        assert!(is_inside(&root.join("nested/deep/my-app"), root));
        assert!(is_inside(root, root));
        assert!(!is_inside(&root.join("../outside"), root));
    }

    #[test]
    fn new_app_bad_crate_name() {
        let tmp = tempfile::tempdir().unwrap();
        let err = new_app_in(tmp.path(), NewAppInput {
            path: "BadName".into(),
            name: None,
            id: None,
        })
        .unwrap_err();
        assert!(format!("{err:#}").contains("BadName"), "{err:#}");
    }

    #[test]
    fn new_app_escape_rejected() {
        let tmp = tempfile::tempdir().unwrap();
        let sub = tmp.path().join("sub");
        std::fs::create_dir(&sub).unwrap();
        let err = new_app_in(&sub, NewAppInput {
            path: "../escape".into(),
            name: None,
            id: None,
        })
        .unwrap_err();
        assert!(format!("{err:#}").contains("escapes"), "{err:#}");
    }

    #[test]
    fn new_app_creates_project() {
        let tmp = tempfile::tempdir().unwrap();
        new_app_in(tmp.path(), NewAppInput {
            path: "my-app".into(),
            name: Some("My App".into()),
            id: Some("com.example.my_app".into()),
        })
        .unwrap();
        assert!(tmp.path().join("my-app/Nilk.toml").is_file());
        assert!(tmp.path().join("my-app/src/lib.rs").is_file());
    }
}
