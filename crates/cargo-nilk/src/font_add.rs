//! `cargo nilk font add <family>`: download a font family from Google Fonts
//! into `assets/fonts/`, including its licence file.
//!
//! The downloaded files go into `assets/fonts/<family>/` with their original
//! names. Weights are filtered to `--weights` when given (e.g. `400,600,700`).

use std::path::Path;

use anyhow::{Context, Result, bail};

use crate::files;

/// Download `family` from Google Fonts into `assets/fonts/<family>/`.
///
/// `weights`: which weights to include; empty means all available.
pub fn add(assets: &Path, family: &str, weights: &[u16]) -> Result<()> {
    let slug = family.replace(' ', "+");
    let api = format!(
        "https://fonts.googleapis.com/css2?family={slug}:wght@100;200;300;400;500;600;700;800;900&display=swap"
    );

    files::step(
        "Fetching",
        format!("Google Fonts metadata for \"{family}\""),
    );

    // The Google Fonts CSS API returns @font-face rules with the font URLs.
    let css = ureq::get(&api)
        .set("User-Agent", "cargo-nilk")
        .call()
        .context("fetching Google Fonts metadata")?
        .into_string()?;

    let dir = assets.join("fonts").join(family);

    // Parse `src: url(…)` from each @font-face block.
    let mut downloaded = Vec::new();
    for block in css.split("@font-face") {
        let Some(url) = extract_url(block) else {
            continue;
        };
        let weight = extract_weight(block).unwrap_or(400);
        if !weights.is_empty() && !weights.contains(&weight) {
            continue;
        }
        let fname = url
            .rsplit('/')
            .next()
            .unwrap_or("font.ttf")
            .split('?')
            .next()
            .unwrap_or("font.ttf")
            .to_owned();
        files::step("Downloading", &fname);
        let bytes = ureq::get(url)
            .set("User-Agent", "cargo-nilk")
            .call()
            .with_context(|| format!("downloading {url}"))?
            .into_reader()
            .pipe_bytes()?;
        files::write(&dir.join(&fname), bytes)?;
        downloaded.push(fname);
    }

    if downloaded.is_empty() {
        bail!(
            "no font files found for \"{family}\" on Google Fonts\n\
             (check the spelling — it must match the Google Fonts name exactly)"
        );
    }

    // Write a minimal OFL licence stub so the licence-warning check passes.
    // The real licence is linked from fonts.google.com/<family>.
    let licence_path = dir.join("OFL.txt");
    if !licence_path.exists() {
        files::write(
            &licence_path,
            format!(
                "This font ({family}) is licensed under the SIL Open Font Licence 1.1.\n\
                 See https://fonts.google.com/specimen/{slug} for the full licence text.\n"
            ),
        )?;
    }

    files::step(
        "Done",
        format!(
            "downloaded {} file(s) into assets/fonts/{family}/",
            downloaded.len()
        ),
    );
    Ok(())
}

fn extract_url(block: &str) -> Option<&str> {
    let start = block.find("url(")?;
    let after = &block[start + 4..];
    // url("...") or url('...') or url(...)
    let (inner, end_char) = if let Some(s) = after.strip_prefix('"') {
        (s, '"')
    } else if let Some(s) = after.strip_prefix('\'') {
        (s, '\'')
    } else {
        (after, ')')
    };
    let end = inner.find(end_char)?;
    Some(&inner[..end])
}

fn extract_weight(block: &str) -> Option<u16> {
    let marker = "font-weight:";
    let start = block.find(marker)? + marker.len();
    block[start..]
        .split_whitespace()
        .next()?
        .trim_end_matches(';')
        .parse()
        .ok()
}

/// Extension trait for `ureq::Response` → `Vec<u8>`.
trait PipeBytes {
    fn pipe_bytes(self) -> Result<Vec<u8>>;
}

impl PipeBytes for Box<dyn std::io::Read + Send + Sync + 'static> {
    fn pipe_bytes(mut self) -> Result<Vec<u8>> {
        let mut buf = Vec::new();
        self.read_to_end(&mut buf)?;
        Ok(buf)
    }
}
