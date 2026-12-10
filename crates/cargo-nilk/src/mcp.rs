//! `cargo nilk mcp`: MCP server over stdio for AI coding assistants.

use anyhow::Result;
use rmcp::{
    ErrorData as McpError,
    RoleServer,
    ServerHandler,
    ServiceExt,
    handler::server::wrapper::Parameters,
    model::{
        ListResourceTemplatesResult, ListResourcesResult, PaginatedRequestParams,
        ReadResourceRequestParams, ReadResourceResponse, ReadResourceResult, Resource,
        ResourceContents, ResourceTemplate, ServerCapabilities, ServerConfig,
    },
    schemars::{self, JsonSchema},
    service::RequestContext,
    tool, tool_handler, tool_router,
    transport::stdio,
};
use serde::Deserialize;
use std::path::{Path, PathBuf};

use crate::android;
use crate::docs;
use crate::doctor;
use crate::ios;
use crate::new::{self, NewOptions};
use crate::project::Project;

#[derive(Clone)]
struct Server;

/// Empty input for tools that take no parameters.
#[derive(Debug, Deserialize, JsonSchema)]
struct NoInput {}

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

#[derive(Debug, Deserialize, JsonSchema)]
struct BuildInput {
    /// Target platform: `"android"` or `"ios"`.
    platform: String,
    /// Build profile: `"debug"` (default) or `"release"`.
    #[serde(default)]
    profile: Option<String>,
    /// Android ABIs to build (default: `["arm64-v8a", "x86_64"]`).
    #[serde(default)]
    abi: Vec<String>,
    /// App directory (default: nearest directory with a `Nilk.toml`).
    #[serde(default)]
    app: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
struct RunInput {
    /// Target platform: `"android"` or `"ios"`.
    platform: String,
    /// Build profile: `"debug"` (default) or `"release"`.
    #[serde(default)]
    profile: Option<String>,
    /// Android device serial from `adb devices` (default: the only one).
    #[serde(default)]
    device: Option<String>,
    /// App directory (default: nearest directory with a `Nilk.toml`).
    #[serde(default)]
    app: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
struct RunTestsInput {
    /// App directory (default: nearest directory with a `Nilk.toml`).
    #[serde(default)]
    app: Option<String>,
    /// Only run tests whose name contains this string.
    #[serde(default)]
    filter: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
struct LogsInput {
    /// Android device serial from `adb devices`. Required when more than one
    /// device is connected.
    #[serde(default)]
    device: Option<String>,
    /// App directory (default: nearest directory with a `Nilk.toml`).
    #[serde(default)]
    app: Option<String>,
    /// Maximum number of log lines to return (default: 100, max: 500).
    #[serde(default)]
    lines: Option<usize>,
    /// Minimum log level: `"verbose"` (default), `"debug"`, `"info"`,
    /// `"warn"`, or `"error"`.
    #[serde(default)]
    level: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
struct SearchDocsInput {
    /// The text to search for (case-insensitive).
    query: String,
    /// Maximum number of results to return (default: 5).
    #[serde(default)]
    limit: Option<usize>,
}

#[tool_router]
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

    #[tool(description = "Check that the tools a Nilk build needs are \
        installed. Returns JSON with an `ok` boolean and an `items` array; \
        each item has `section`, `status` (ok/bad/info), `name`, `detail`, \
        and an optional `fix` string.")]
    fn doctor(&self, _: Parameters<NoInput>) -> String {
        let result = doctor::check();
        match serde_json::to_string_pretty(&result) {
            Ok(json) => json,
            Err(e) => format!("error: {e}"),
        }
    }

    #[tool(description = "List connected Android devices and emulators, and \
        (on macOS) available iOS simulators. Returns a JSON array; each entry \
        has `platform`, `kind`, `id`, `state`, and for ready Android devices \
        an `abi` field.")]
    fn devices(&self, _: Parameters<NoInput>) -> String {
        let mut all: Vec<serde_json::Value> = Vec::new();
        if let Ok(sdk) = android::Sdk::find() {
            for d in android::list_devices(&sdk) {
                if let Ok(v) = serde_json::to_value(d) {
                    all.push(v);
                }
            }
        }
        for s in ios::list_simulators() {
            if let Ok(v) = serde_json::to_value(s) {
                all.push(v);
            }
        }
        match serde_json::to_string_pretty(&all) {
            Ok(json) => json,
            Err(e) => format!("error: {e}"),
        }
    }

    #[tool(description = "Build the app for a platform. Returns the path to \
        the built APK (Android) or Xcode project (iOS) on success, or an \
        error message. `platform` is `\"android\"` or `\"ios\"`. \
        `profile` is `\"debug\"` (default) or `\"release\"`.")]
    fn build(&self, Parameters(input): Parameters<BuildInput>) -> String {
        let app_dir = input.app.as_deref().map(Path::new);
        let project = match Project::find(app_dir) {
            Ok(p) => p,
            Err(e) => return format!("error: {e:#}"),
        };
        let profile = build_profile(input.profile.as_deref());
        match input.platform.as_str() {
            "android" => {
                let sdk = match android::Sdk::find() {
                    Ok(s) => s,
                    Err(e) => return format!("error: {e:#}"),
                };
                let abis = if input.abi.is_empty() {
                    android::Abi::DEFAULT.to_vec()
                } else {
                    match input
                        .abi
                        .iter()
                        .map(|a| android::Abi::parse(a))
                        .collect::<Result<Vec<_>>>()
                    {
                        Ok(a) => a,
                        Err(e) => return format!("error: {e:#}"),
                    }
                };
                match android::build(
                    &project,
                    &sdk,
                    &android::BuildOptions {
                        profile,
                        abis,
                        features: Vec::new(),
                    },
                ) {
                    Ok(apk) => format!("Built APK: {}", apk.display()),
                    Err(e) => format!("error: {e:#}"),
                }
            }
            "ios" => match ios::build(&project, profile, &[ios::DEVICE, ios::SIMULATOR]) {
                Ok(built) => format!("Built Xcode project: {}", built.xcodeproj.display()),
                Err(e) => format!("error: {e:#}"),
            },
            other => format!("error: unknown platform {other:?}: use \"android\" or \"ios\""),
        }
    }

    #[tool(description = "Build, install, and launch the app on a connected \
        Android device or emulator. Returns once the app is launched. Use the \
        `devices` tool to find device IDs. After launching, use the `logs` \
        tool to read its output.")]
    fn run(&self, Parameters(input): Parameters<RunInput>) -> String {
        let app_dir = input.app.as_deref().map(Path::new);
        let project = match Project::find(app_dir) {
            Ok(p) => p,
            Err(e) => return format!("error: {e:#}"),
        };
        let profile = build_profile(input.profile.as_deref());
        match input.platform.as_str() {
            "android" => {
                let sdk = match android::Sdk::find() {
                    Ok(s) => s,
                    Err(e) => return format!("error: {e:#}"),
                };
                let device = match android::device(&sdk, input.device.as_deref()) {
                    Ok(d) => d,
                    Err(e) => return format!("error: {e:#}"),
                };
                let opts = android::BuildOptions {
                    profile,
                    abis: vec![device.abi],
                    features: Vec::new(),
                };
                let apk = match android::build(&project, &sdk, &opts) {
                    Ok(a) => a,
                    Err(e) => return format!("error: {e:#}"),
                };
                match android::install_and_launch(&project, &sdk, &device, &apk) {
                    Ok(()) => format!("Launched {} on {}", project.config.app.id, device.serial),
                    Err(e) => format!("error: {e:#}"),
                }
            }
            "ios" => {
                "error: iOS run is not yet supported via MCP; use `cargo nilk run ios` instead"
                    .to_string()
            }
            other => format!("error: unknown platform {other:?}: use \"android\" or \"ios\""),
        }
    }

    #[tool(description = "Run the app's test suite with `cargo test` and \
        return a summary: pass/fail counts, the names of failing tests, and \
        their output. Use the `app` parameter if the working directory is not \
        the app.")]
    fn run_tests(&self, Parameters(input): Parameters<RunTestsInput>) -> String {
        let app_dir = input.app.as_deref().map(Path::new);
        let project = match Project::find(app_dir) {
            Ok(p) => p,
            Err(e) => return format!("error: {e:#}"),
        };
        run_tests_in(&project, input.filter.as_deref())
    }

    #[tool(description = "Return recent log lines from the running Nilk app \
        on an Android device. The app must already be launched (use `run` \
        first). Rust panics are prefixed with `[PANIC]`. Only this app's \
        lines are returned — other apps are never included.")]
    fn logs(&self, Parameters(input): Parameters<LogsInput>) -> String {
        let app_dir = input.app.as_deref().map(Path::new);
        let project = match Project::find(app_dir) {
            Ok(p) => p,
            Err(e) => return format!("error: {e:#}"),
        };
        let sdk = match android::Sdk::find() {
            Ok(s) => s,
            Err(e) => return format!("error: {e:#}"),
        };
        let device = match android::device(&sdk, input.device.as_deref()) {
            Ok(d) => d,
            Err(e) => return format!("error: {e:#}"),
        };
        let lines = input.lines.unwrap_or(100).min(500);
        let level = log_level_filter(input.level.as_deref());
        match fetch_logs(&project, &sdk, &device, lines, level) {
            Ok(text) => text,
            Err(e) => format!("error: {e:#}"),
        }
    }

    #[tool(description = "Search the Nilk documentation. Returns up to \
        `limit` matching excerpts with their page slug and title. Use the \
        `nilk://docs/{slug}` resources to read a full page.")]
    fn search_docs(&self, Parameters(input): Parameters<SearchDocsInput>) -> String {
        let limit = input.limit.unwrap_or(5).min(20);
        let results = docs::search(&input.query, limit);
        if results.is_empty() {
            return format!("No results for {:?}", input.query);
        }
        let mut out = String::new();
        for (slug, title, excerpt) in results {
            out.push_str(&format!(
                "nilk://docs/{slug} — {title}\n{excerpt}\n\n"
            ));
        }
        out.trim_end().to_string()
    }
}

#[tool_handler]
impl ServerHandler for Server {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(
            ServerCapabilities::builder()
                .enable_tools()
                .enable_resources()
                .build(),
        )
    }

    async fn list_resources(
        &self,
        _request: Option<PaginatedRequestParams>,
        _context: RequestContext<RoleServer>,
    ) -> Result<ListResourcesResult, McpError> {
        let resources = docs::DOCS
            .iter()
            .map(|page| {
                Resource::new(
                    format!("nilk://docs/{}", page.slug),
                    format!("docs/{}", page.slug),
                )
                .with_title(page.title)
                .with_description(format!("Nilk documentation: {}", page.title))
                .with_mime_type("text/markdown")
            })
            .collect();
        Ok(ListResourcesResult {
            resources,
            next_cursor: None,
            result_type: None,
            meta: None,
            cache_scope: None,
            ttl_ms: None,
        })
    }

    async fn list_resource_templates(
        &self,
        _request: Option<PaginatedRequestParams>,
        _context: RequestContext<RoleServer>,
    ) -> Result<ListResourceTemplatesResult, McpError> {
        let templates = vec![
            ResourceTemplate::new("nilk://docs/{slug}", "nilk-doc")
                .with_title("Nilk documentation page")
                .with_description("A Nilk documentation page. Replace {slug} with a page slug such as \"first-app\" or \"plugins/storage\".")
                .with_mime_type("text/markdown"),
        ];
        Ok(ListResourceTemplatesResult {
            resource_templates: templates,
            next_cursor: None,
            result_type: None,
            meta: None,
            cache_scope: None,
            ttl_ms: None,
        })
    }

    async fn read_resource(
        &self,
        request: ReadResourceRequestParams,
        _context: RequestContext<RoleServer>,
    ) -> Result<ReadResourceResponse, McpError> {
        let uri = &request.uri;
        let slug = uri
            .strip_prefix("nilk://docs/")
            .unwrap_or("")
            .trim_start_matches('/');
        match docs::markdown(slug) {
            Some(content) => {
                let contents = vec![ResourceContents::text(content, uri.clone())
                    .with_mime_type("text/markdown")];
                Ok(ReadResourceResult::new(contents).into())
            }
            None => Err(McpError::invalid_params(
                format!("unknown resource {uri:?}: use list_resources to see available URIs"),
                None,
            )),
        }
    }
}

fn log_level_filter(level: Option<&str>) -> &'static str {
    match level {
        Some("error") => "*:E",
        Some("warn") => "*:W",
        Some("info") => "*:I",
        Some("debug") => "*:D",
        _ => "*:V",
    }
}

/// Fetch up to `lines` recent log lines for the app's PID on `device`.
fn fetch_logs(
    project: &crate::project::Project,
    sdk: &android::Sdk,
    device: &android::Device,
    lines: usize,
    level: &str,
) -> Result<String> {
    use anyhow::Context as _;

    let id = &project.config.app.id;

    // Look up the app's PID. If it isn't running, say so clearly.
    let pid_out = device
        .adb(sdk)
        .args(["shell", "pidof", "-s", id])
        .output()
        .context("adb shell pidof")?;
    let pid = String::from_utf8_lossy(&pid_out.stdout).trim().to_string();
    if pid.is_empty() {
        anyhow::bail!(
            "{id} is not running on {}. Launch it with the `run` tool first.",
            device.serial
        );
    }

    // Dump the recent log buffer for this PID and exit (-d).
    let raw = device
        .adb(sdk)
        .args([
            "logcat",
            "-d",
            "-v",
            "brief",
            &format!("--pid={pid}"),
            "-t",
            &lines.to_string(),
            level,
        ])
        .output()
        .context("adb logcat")?;

    if !raw.status.success() {
        let stderr = String::from_utf8_lossy(&raw.stderr);
        anyhow::bail!("adb logcat failed: {}", stderr.trim());
    }

    let text = String::from_utf8_lossy(&raw.stdout);
    Ok(format_logcat(&text))
}

/// Format logcat output: highlight Rust panic lines with `[PANIC]`.
fn format_logcat(raw: &str) -> String {
    let mut out = String::new();
    for line in raw.lines() {
        // logcat -v brief format: `P/tag(pid): message`
        // Rust panics log under tag "RustPanic" or as "FATAL EXCEPTION" text.
        let is_panic = line.contains("RustPanic")
            || line.contains("thread 'main' panicked")
            || line.contains("FATAL EXCEPTION");
        if is_panic {
            out.push_str("[PANIC] ");
        }
        out.push_str(line);
        out.push('\n');
    }
    if out.is_empty() {
        "No log lines found. The app may not have written anything yet.".to_string()
    } else {
        out.trim_end().to_string()
    }
}

fn build_profile(s: Option<&str>) -> android::Profile {
    match s {
        Some("release") => android::Profile::Release,
        _ => android::Profile::Debug,
    }
}

fn run_tests_in(project: &Project, filter: Option<&str>) -> String {
    use std::process::Command;
    let mut cmd = Command::new("cargo");
    cmd.arg("test").current_dir(&project.dir);
    if let Some(f) = filter {
        cmd.arg(f);
    }
    // Capture stderr too: rustc errors go there, test output goes to stdout.
    cmd.stdout(std::process::Stdio::piped());
    cmd.stderr(std::process::Stdio::piped());

    let output = match cmd.output() {
        Ok(o) => o,
        Err(e) => return format!("error: failed to run cargo test: {e:#}"),
    };

    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);

    if output.status.success() {
        // Extract test summary line from stdout (last non-empty line).
        let summary = stdout
            .lines()
            .rev()
            .find(|l| l.contains("test result:"))
            .unwrap_or("test result: ok");
        format!("{summary}")
    } else {
        // Build failures appear on stderr; test failures appear on stdout.
        let mut out = String::new();
        // Include compile errors (stderr).
        let compile_errors: String = stderr
            .lines()
            .filter(|l| l.starts_with("error") || l.contains(" --> "))
            .take(20)
            .collect::<Vec<_>>()
            .join("\n");
        if !compile_errors.is_empty() {
            out.push_str("Compile errors:\n");
            out.push_str(&compile_errors);
            out.push('\n');
        }
        // Include failing tests from stdout.
        let failures: String = stdout
            .lines()
            .filter(|l| l.starts_with("FAILED") || l.starts_with("failures:") || l.contains("FAILED"))
            .take(20)
            .collect::<Vec<_>>()
            .join("\n");
        if !failures.is_empty() {
            out.push_str(&failures);
        }
        // Always include the summary line.
        if let Some(summary) = stdout.lines().rev().find(|l| l.contains("test result:")) {
            out.push('\n');
            out.push_str(summary);
        }
        out.trim().to_string()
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
        let err = new_app_in(
            tmp.path(),
            NewAppInput {
                path: "BadName".into(),
                name: None,
                id: None,
            },
        )
        .unwrap_err();
        assert!(format!("{err:#}").contains("BadName"), "{err:#}");
    }

    #[test]
    fn new_app_escape_rejected() {
        let tmp = tempfile::tempdir().unwrap();
        let sub = tmp.path().join("sub");
        std::fs::create_dir(&sub).unwrap();
        let err = new_app_in(
            &sub,
            NewAppInput {
                path: "../escape".into(),
                name: None,
                id: None,
            },
        )
        .unwrap_err();
        assert!(format!("{err:#}").contains("escapes"), "{err:#}");
    }

    #[test]
    fn new_app_creates_project() {
        let tmp = tempfile::tempdir().unwrap();
        new_app_in(
            tmp.path(),
            NewAppInput {
                path: "my-app".into(),
                name: Some("My App".into()),
                id: Some("com.example.my_app".into()),
            },
        )
        .unwrap();
        assert!(tmp.path().join("my-app/Nilk.toml").is_file());
        assert!(tmp.path().join("my-app/src/lib.rs").is_file());
    }
}
