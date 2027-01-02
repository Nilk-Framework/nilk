//! App icons: the Android launcher icons and the iOS asset catalog from
//! `Nilk.toml`'s `[app] icon`, `[android.icon]` and `[ios.icon]`.
//!
//! Android gets an adaptive icon (API 26+: a 108 dp background and
//! foreground, optionally a monochrome layer for themed icons) and, for
//! API 24-25, a flat `ic_launcher.png` per density. All sizes are made
//! from the source PNGs by area averaging, so a 1024 px icon stays sharp.
//!
//! iOS gets one 1024 px `AppIcon` (Xcode makes the other sizes), with the
//! dark and tinted appearances when given.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};

use crate::config::{Android, App, Ios};
use crate::files;

/// An RGBA image, 8 bits a channel, not premultiplied.
#[derive(Clone, Debug, PartialEq)]
pub struct Image {
    pub width: usize,
    pub height: usize,
    pub rgba: Vec<u8>,
}

impl Image {
    fn blank(width: usize, height: usize, color: [u8; 4]) -> Image {
        Image {
            width,
            height,
            rgba: color.repeat(width * height),
        }
    }

    pub fn pixel(&self, x: usize, y: usize) -> [u8; 4] {
        let i = (y * self.width + x) * 4;
        [
            self.rgba[i],
            self.rgba[i + 1],
            self.rgba[i + 2],
            self.rgba[i + 3],
        ]
    }

    /// Decodes a PNG of any colour type or bit depth.
    pub fn decode(bytes: &[u8]) -> Result<Image> {
        let mut decoder = png::Decoder::new(std::io::Cursor::new(bytes));
        decoder.set_transformations(png::Transformations::normalize_to_color8());
        let mut reader = decoder.read_info().context("not a PNG")?;
        let mut buf = vec![0; reader.output_buffer_size().context("PNG too large")?];
        let info = reader.next_frame(&mut buf).context("decoding the PNG")?;
        let (width, height) = (info.width as usize, info.height as usize);
        let data = &buf[..info.buffer_size()];
        let rgba = match info.color_type {
            png::ColorType::Rgba => data.to_vec(),
            png::ColorType::Rgb => data
                .as_chunks::<3>()
                .0
                .iter()
                .flat_map(|p| [p[0], p[1], p[2], 255])
                .collect(),
            png::ColorType::GrayscaleAlpha => data
                .as_chunks::<2>()
                .0
                .iter()
                .flat_map(|p| [p[0], p[0], p[0], p[1]])
                .collect(),
            png::ColorType::Grayscale => data.iter().flat_map(|&g| [g, g, g, 255]).collect(),
            png::ColorType::Indexed => bail!("indexed PNG was not expanded"),
        };
        Ok(Image {
            width,
            height,
            rgba,
        })
    }

    /// This image centred on a transparent square as wide as its longer side.
    pub(crate) fn squared(&self) -> Image {
        let side = self.width.max(self.height);
        let (ox, oy) = ((side - self.width) / 2, (side - self.height) / 2);
        let mut out = Image::blank(side, side, [0; 4]);
        for y in 0..self.height {
            let from = y * self.width * 4;
            let to = ((y + oy) * side + ox) * 4;
            out.rgba[to..to + self.width * 4]
                .copy_from_slice(&self.rgba[from..from + self.width * 4]);
        }
        out
    }

    pub fn encode(&self) -> Result<Vec<u8>> {
        let mut out = Vec::new();
        let mut encoder = png::Encoder::new(&mut out, self.width as u32, self.height as u32);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        encoder.write_header()?.write_image_data(&self.rgba)?;
        Ok(out)
    }

    /// As a PNG with no alpha channel: see-through pixels are not kept.
    fn encode_opaque(&self) -> Result<Vec<u8>> {
        let rgb: Vec<u8> = self
            .rgba
            .as_chunks::<4>()
            .0
            .iter()
            .flat_map(|p| [p[0], p[1], p[2]])
            .collect();
        let mut out = Vec::new();
        let mut encoder = png::Encoder::new(&mut out, self.width as u32, self.height as u32);
        encoder.set_color(png::ColorType::Rgb);
        encoder.set_depth(png::BitDepth::Eight);
        encoder.write_header()?.write_image_data(&rgb)?;
        Ok(out)
    }

    fn has_alpha(&self) -> bool {
        self.rgba.as_chunks::<4>().0.iter().any(|p| p[3] != 255)
    }

    /// The colour of the top left corner, or `or` if that is see-through.
    fn corner_or(&self, or: [u8; 4]) -> [u8; 4] {
        let corner = self.pixel(0, 0);
        if corner[3] == 255 { corner } else { or }
    }

    /// The `w` x `h` area of this image from `(x, y)`, scaled to `size`
    /// square by averaging the pixels each new one covers (colours
    /// weighted by alpha, so transparent edges don't darken).
    pub(crate) fn scaled(&self, (x, y, w, h): (f32, f32, f32, f32), size: usize) -> Image {
        let mut out = Image::blank(size, size, [0; 4]);
        let (sx, sy) = (w / size as f32, h / size as f32);
        for oy in 0..size {
            let (y0, y1) = (y + oy as f32 * sy, y + (oy + 1) as f32 * sy);
            for ox in 0..size {
                let (x0, x1) = (x + ox as f32 * sx, x + (ox + 1) as f32 * sx);
                let mut sum = [0.0f32; 4];
                let mut area = 0.0;
                for py in (y0.floor() as usize)..(y1.ceil() as usize).min(self.height) {
                    let wy = (y1.min(py as f32 + 1.0) - y0.max(py as f32)).max(0.0);
                    for px in (x0.floor() as usize)..(x1.ceil() as usize).min(self.width) {
                        let wx = (x1.min(px as f32 + 1.0) - x0.max(px as f32)).max(0.0);
                        let p = self.pixel(px, py);
                        let weight = wx * wy;
                        let a = p[3] as f32 / 255.0;
                        for c in 0..3 {
                            sum[c] += p[c] as f32 * a * weight;
                        }
                        sum[3] += a * weight;
                        area += weight;
                    }
                }
                if area > 0.0 && sum[3] > 0.0 {
                    let i = (oy * size + ox) * 4;
                    for c in 0..3 {
                        out.rgba[i + c] = (sum[c] / sum[3]).round().clamp(0.0, 255.0) as u8;
                    }
                    out.rgba[i + 3] = (sum[3] / area * 255.0).round().clamp(0.0, 255.0) as u8;
                }
            }
        }
        out
    }

    pub(crate) fn whole(&self) -> (f32, f32, f32, f32) {
        (0.0, 0.0, self.width as f32, self.height as f32)
    }

    /// `top` drawn over this image, `source-over`.
    fn over(&mut self, top: &Image) {
        assert_eq!((self.width, self.height), (top.width, top.height));
        for (d, s) in self
            .rgba
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .zip(top.rgba.as_chunks::<4>().0)
        {
            let (sa, da) = (s[3] as f32 / 255.0, d[3] as f32 / 255.0);
            let oa = sa + da * (1.0 - sa);
            if oa <= 0.0 {
                continue;
            }
            for c in 0..3 {
                let v = (s[c] as f32 * sa + d[c] as f32 * da * (1.0 - sa)) / oa;
                d[c] = v.round().clamp(0.0, 255.0) as u8;
            }
            d[3] = (oa * 255.0).round() as u8;
        }
    }
}

/// `(density, scale in halves)`: 2 is 1x (mdpi), 3 is 1.5x ... 8 is 4x.
const DENSITIES: [(&str, usize); 5] = [
    ("mdpi", 2),
    ("hdpi", 3),
    ("xhdpi", 4),
    ("xxhdpi", 6),
    ("xxxhdpi", 8),
];

/// Launcher size in dp (a flat icon) and adaptive layer size in dp.
const LEGACY_DP: usize = 48;
const LAYER_DP: usize = 108;
/// What the launcher always shows of an adaptive layer, in dp.
const VISIBLE_DP: usize = 72;
/// `dp` at a density's scale (in halves, see `DENSITIES`).
fn px(dp: usize, halves: usize) -> usize {
    dp * halves / 2
}

/// A `#RRGGBB` (or `#AARRGGBB`) colour.
pub(crate) fn parse_color(s: &str) -> Option<[u8; 4]> {
    let hex = s.strip_prefix('#')?;
    if !hex.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let v = u32::from_str_radix(hex, 16).ok()?;
    match hex.len() {
        6 => Some([(v >> 16) as u8, (v >> 8) as u8, v as u8, 255]),
        8 => Some([(v >> 16) as u8, (v >> 8) as u8, v as u8, (v >> 24) as u8]),
        _ => None,
    }
}

fn load(dir: &Path, what: &str, rel: &str) -> Result<Image> {
    let path = dir.join(rel);
    let bytes = std::fs::read(&path)
        .with_context(|| format!("{what}: reading {} (set in Nilk.toml)", path.display()))?;
    let image = Image::decode(&bytes).with_context(|| format!("{what}: {}", path.display()))?;
    if image.width != image.height {
        bail!(
            "{what}: {} is {}x{}, but icons must be square",
            path.display(),
            image.width,
            image.height
        );
    }
    if image.width < 192 {
        bail!(
            "{what}: {} is {} px wide; use at least 1024 px (192 px is the smallest launcher icon)",
            path.display(),
            image.width
        );
    }
    if image.width < 1024 {
        eprintln!(
            "warning: {what}: {} is {} px wide; 1024 px or more keeps it sharp on every screen",
            path.display(),
            image.width
        );
    }
    Ok(image)
}

/// The icon's files for Android under `res` (a `src/main/res`), and the
/// attributes for the manifest's `<application>`. `dir` holds
/// `Nilk.toml`. Without `app.icon` nothing is written and the attributes
/// are empty.
pub fn android(dir: &Path, app: &App, android: &Android, res: &Path) -> Result<String> {
    let Some(icon_path) = &app.icon else {
        return Ok(String::new());
    };
    let source = load(dir, "app.icon", icon_path)?;

    // The layers, each a square image the 108 dp canvas shows.
    let (background, foreground, monochrome) = match &android.icon {
        Some(layers) => {
            let fg = load(dir, "android.icon.foreground", &layers.foreground)?;
            let bg = match parse_color(&layers.background) {
                Some(color) => Layer::Color(color),
                None if layers.background.starts_with('#') => bail!(
                    "android.icon.background: {:?} is not a colour; use \"#RRGGBB\" or an image",
                    layers.background
                ),
                None => Layer::Image(load(dir, "android.icon.background", &layers.background)?),
            };
            let mono = match &layers.monochrome {
                Some(p) => Some(load(dir, "android.icon.monochrome", p)?),
                None => None,
            };
            (bg, fg, mono)
        }
        None => {
            // The icon centred in the safe zone, on the colour of its
            // corner (white if that is see-through).
            let color = source.corner_or([255; 4]);
            (Layer::Color(color), padded(&source), None)
        }
    };

    for (density, halves) in DENSITIES {
        let dir = res.join(format!("mipmap-{density}"));
        let layer = px(LAYER_DP, halves);
        let bg = background.render(layer);
        let fg = foreground.scaled(foreground.whole(), layer);
        if let Layer::Image(_) = background {
            files::write(&dir.join("ic_launcher_background.png"), bg.encode()?)?;
        }
        files::write(&dir.join("ic_launcher_foreground.png"), fg.encode()?)?;
        if let Some(mono) = &monochrome {
            let mono = mono.scaled(mono.whole(), layer);
            files::write(&dir.join("ic_launcher_monochrome.png"), mono.encode()?)?;
        }
        // Android before 8: a flat icon, the layers' visible middle.
        let mut flat = bg;
        flat.over(&fg);
        let crop = (layer - px(VISIBLE_DP, halves)) as f32 / 2.0;
        let visible = layer as f32 - 2.0 * crop;
        let legacy = flat.scaled((crop, crop, visible, visible), px(LEGACY_DP, halves));
        files::write(&dir.join("ic_launcher.png"), legacy.encode()?)?;
    }

    let mut xml = String::from(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<adaptive-icon xmlns:android=\"http://schemas.android.com/apk/res/android\">\n",
    );
    match &background {
        Layer::Color(_) => {
            xml.push_str("    <background android:drawable=\"@color/ic_launcher_background\" />\n")
        }
        Layer::Image(_) => {
            xml.push_str("    <background android:drawable=\"@mipmap/ic_launcher_background\" />\n")
        }
    }
    xml.push_str("    <foreground android:drawable=\"@mipmap/ic_launcher_foreground\" />\n");
    if monochrome.is_some() {
        xml.push_str("    <monochrome android:drawable=\"@mipmap/ic_launcher_monochrome\" />\n");
    }
    xml.push_str("</adaptive-icon>\n");
    files::write(&res.join("mipmap-anydpi-v26/ic_launcher.xml"), &xml)?;
    files::write(&res.join("mipmap-anydpi-v26/ic_launcher_round.xml"), &xml)?;
    if let Layer::Color(c) = background {
        files::write(
            &res.join("values/ic_launcher_background.xml"),
            format!(
                "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<resources>\n    <color name=\"ic_launcher_background\">#{:02X}{:02X}{:02X}{:02X}</color>\n</resources>\n",
                c[3], c[0], c[1], c[2]
            ),
        )?;
    }
    Ok("        android:icon=\"@mipmap/ic_launcher\"\n        android:roundIcon=\"@mipmap/ic_launcher_round\"\n".to_owned())
}

/// The size of the one image iOS needs.
const IOS_PX: usize = 1024;

/// The asset catalog in the Xcode project at `out`, which the app icon and
/// the splash screen (see [`crate::splash::ios`]) share.
pub fn catalog(out: &Path) -> PathBuf {
    out.join("Assets.xcassets")
}

fn catalog_info() -> serde_json::Value {
    serde_json::json!({ "author": "xcode", "version": 1 })
}

/// Writes one set's `Contents.json` (an appiconset, colorset or imageset),
/// adding the `info` every set carries.
pub fn write_set(set: &Path, mut contents: serde_json::Value) -> Result<()> {
    contents["info"] = catalog_info();
    files::write(&set.join("Contents.json"), format!("{contents:#}\n"))
}

/// Finishes the asset catalog: its own `Contents.json` when the icon or the
/// splash put something in it, or no catalog at all when neither did.
pub fn finish_catalog(out: &Path, used: bool) -> Result<()> {
    let catalog = catalog(out);
    if !used {
        if catalog.exists() {
            std::fs::remove_dir_all(&catalog)
                .with_context(|| format!("removing {}", catalog.display()))?;
        }
        return Ok(());
    }
    files::write(
        &catalog.join("Contents.json"),
        format!("{:#}\n", serde_json::json!({ "info": catalog_info() })),
    )
}

/// Writes `Assets.xcassets/AppIcon.appiconset` under `out` (the Xcode
/// project's folder). `dir` holds `Nilk.toml`. Without `app.icon` the icon
/// set is removed and the answer is `false`; the catalog itself is
/// [`finish_catalog`]'s, since the splash screen shares it.
pub fn ios(dir: &Path, app: &App, ios: &Ios, out: &Path) -> Result<bool> {
    let set = catalog(out).join("AppIcon.appiconset");
    let layers = ios.icon.as_ref();
    let Some(icon_path) = &app.icon else {
        if layers.is_some() {
            bail!("ios.icon needs app.icon: the icon for the light home screen");
        }
        if set.exists() {
            std::fs::remove_dir_all(&set).with_context(|| format!("removing {}", set.display()))?;
        }
        return Ok(false);
    };
    // `(file, appearance, path in Nilk.toml, what it is called there,
    // colour behind see-through pixels)`. The dark icon keeps its alpha:
    // iOS draws the dark background itself.
    let variants = [
        (
            "icon.png",
            None,
            Some(icon_path),
            "app.icon",
            Some([255; 4]),
        ),
        (
            "dark.png",
            Some("dark"),
            layers.and_then(|l| l.dark.as_ref()),
            "ios.icon.dark",
            None,
        ),
        (
            "tinted.png",
            Some("tinted"),
            layers.and_then(|l| l.tinted.as_ref()),
            "ios.icon.tinted",
            Some([0, 0, 0, 255]),
        ),
    ];
    let mut images = Vec::new();
    for (file, appearance, path, what, behind) in variants {
        let dest = set.join(file);
        let Some(path) = path else {
            if dest.exists() {
                std::fs::remove_file(&dest)
                    .with_context(|| format!("removing {}", dest.display()))?;
            }
            continue;
        };
        let source = load(dir, what, path)?;
        let scaled = source.scaled(source.whole(), IOS_PX);
        let png = match behind {
            Some(behind) => {
                let mut flat = Image::blank(IOS_PX, IOS_PX, source.corner_or(behind));
                if scaled.has_alpha() {
                    eprintln!(
                        "warning: {what}: {path} has see-through pixels, which iOS icons \
                         can't have; they are filled in"
                    );
                }
                flat.over(&scaled);
                flat.encode_opaque()?
            }
            None => scaled.encode()?,
        };
        files::write(&dest, png)?;

        let mut image = serde_json::json!({
            "filename": file,
            "idiom": "universal",
            "platform": "ios",
            "size": "1024x1024",
        });
        if let Some(value) = appearance {
            image["appearances"] =
                serde_json::json!([{ "appearance": "luminosity", "value": value }]);
        }
        images.push(image);
    }
    write_set(&set, serde_json::json!({ "images": images }))?;
    Ok(true)
}

enum Layer {
    Color([u8; 4]),
    Image(Image),
}

impl Layer {
    fn render(&self, size: usize) -> Image {
        match self {
            Layer::Color(c) => Image::blank(size, size, *c),
            Layer::Image(i) => i.scaled(i.whole(), size),
        }
    }
}

/// `icon` in the middle two halves of a transparent canvas: the part of an
/// adaptive layer every launcher mask shows.
pub(crate) fn padded(icon: &Image) -> Image {
    let size = icon.width * 3 / 2;
    let inner = icon.width;
    let off = (size - inner) / 2;
    let mut out = Image::blank(size, size, [0; 4]);
    for y in 0..inner {
        let from = y * inner * 4;
        let to = ((y + off) * size + off) * 4;
        out.rgba[to..to + inner * 4].copy_from_slice(&icon.rgba[from..from + inner * 4]);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn solid(size: usize, color: [u8; 4]) -> Image {
        Image::blank(size, size, color)
    }

    fn write_png(dir: &Path, name: &str, image: &Image) {
        std::fs::write(dir.join(name), image.encode().unwrap()).unwrap();
    }

    fn app(icon: Option<&str>) -> App {
        App {
            name: "A".into(),
            id: "a.b".into(),
            version: "1".into(),
            build: 1,
            url_schemes: vec![],
            icon: icon.map(str::to_owned),
        }
    }

    #[test]
    fn png_round_trips() {
        let mut image = solid(4, [10, 20, 30, 255]);
        image.rgba[0..4].copy_from_slice(&[1, 2, 3, 4]);
        assert_eq!(Image::decode(&image.encode().unwrap()).unwrap(), image);
    }

    #[test]
    fn scaling_averages_and_keeps_alpha_weighted_colour() {
        // Left half opaque red, right half transparent: the 1x1 average is
        // half-opaque red, not dark red.
        let mut image = solid(2, [0; 4]);
        for y in 0..2 {
            let i = y * 2 * 4;
            image.rgba[i..i + 4].copy_from_slice(&[255, 0, 0, 255]);
        }
        let one = image.scaled(image.whole(), 1);
        assert_eq!(one.pixel(0, 0), [255, 0, 0, 128]);
    }

    #[test]
    fn no_icon_writes_nothing() {
        let tmp = tempfile::tempdir().unwrap();
        let res = tmp.path().join("res");
        let attrs = android(tmp.path(), &app(None), &Android::default(), &res).unwrap();
        assert_eq!(attrs, "");
        assert!(!res.exists());
    }

    #[test]
    fn a_plain_icon_becomes_an_adaptive_icon_on_its_corner_colour() {
        let tmp = tempfile::tempdir().unwrap();
        write_png(tmp.path(), "icon.png", &solid(256, [46, 77, 224, 255]));
        let res = tmp.path().join("res");
        let attrs = android(
            tmp.path(),
            &app(Some("icon.png")),
            &Android::default(),
            &res,
        )
        .unwrap();
        assert!(attrs.contains("android:icon=\"@mipmap/ic_launcher\""));
        let xml = std::fs::read_to_string(res.join("mipmap-anydpi-v26/ic_launcher.xml")).unwrap();
        assert!(xml.contains("@color/ic_launcher_background"));
        assert!(!xml.contains("monochrome"));
        assert!(
            std::fs::read_to_string(res.join("values/ic_launcher_background.xml"))
                .unwrap()
                .contains("#FF2E4DE0")
        );
        for (density, halves) in DENSITIES {
            let d = res.join(format!("mipmap-{density}"));
            let layer =
                Image::decode(&std::fs::read(d.join("ic_launcher_foreground.png")).unwrap())
                    .unwrap();
            assert_eq!(layer.width, px(108, halves));
            let flat = Image::decode(&std::fs::read(d.join("ic_launcher.png")).unwrap()).unwrap();
            assert_eq!(flat.width, px(48, halves));
            // The same colour as the icon fills the flat icon.
            assert_eq!(flat.pixel(0, 0), [46, 77, 224, 255]);
        }
        // mdpi 48, hdpi 72, xhdpi 96, xxhdpi 144, xxxhdpi 192.
        assert_eq!(px(48, 8), 192);
    }

    #[test]
    fn adaptive_layers_and_monochrome() {
        let tmp = tempfile::tempdir().unwrap();
        write_png(tmp.path(), "icon.png", &solid(256, [0, 0, 0, 255]));
        write_png(tmp.path(), "fg.png", &solid(432, [255, 255, 255, 255]));
        write_png(tmp.path(), "mono.png", &solid(432, [0, 0, 0, 255]));
        let layers: crate::config::AndroidIcon = toml::from_str(
            "foreground = \"fg.png\"\nbackground = \"#2E4DE0\"\nmonochrome = \"mono.png\"\n",
        )
        .unwrap();
        let android_cfg = Android {
            icon: Some(layers),
            ..Android::default()
        };
        let res = tmp.path().join("res");
        android(tmp.path(), &app(Some("icon.png")), &android_cfg, &res).unwrap();
        let xml =
            std::fs::read_to_string(res.join("mipmap-anydpi-v26/ic_launcher_round.xml")).unwrap();
        assert!(xml.contains("@mipmap/ic_launcher_monochrome"));
        assert!(
            res.join("mipmap-xxxhdpi/ic_launcher_monochrome.png")
                .is_file()
        );
        // The foreground fills the flat icon over the blue.
        let flat =
            Image::decode(&std::fs::read(res.join("mipmap-xxxhdpi/ic_launcher.png")).unwrap())
                .unwrap();
        assert_eq!(flat.pixel(96, 96), [255, 255, 255, 255]);
    }

    fn png(path: &Path) -> (png::ColorType, Image) {
        let bytes = std::fs::read(path).unwrap();
        let decoder = png::Decoder::new(std::io::Cursor::new(&bytes));
        let color = decoder.read_info().unwrap().info().color_type;
        (color, Image::decode(&bytes).unwrap())
    }

    fn contents(out: &Path) -> serde_json::Value {
        let text =
            std::fs::read_to_string(out.join("Assets.xcassets/AppIcon.appiconset/Contents.json"))
                .unwrap();
        serde_json::from_str(&text).unwrap()
    }

    #[test]
    fn ios_gets_one_opaque_1024_icon() {
        let tmp = tempfile::tempdir().unwrap();
        // Blue with a see-through pixel in the middle.
        let mut icon = solid(1024, [46, 77, 224, 255]);
        let middle = (512 * 1024 + 512) * 4;
        icon.rgba[middle..middle + 4].copy_from_slice(&[0, 0, 0, 0]);
        write_png(tmp.path(), "icon.png", &icon);
        let out = tmp.path().join("ios");
        let wrote = ios(tmp.path(), &app(Some("icon.png")), &Ios::default(), &out).unwrap();
        assert!(wrote);
        // The catalog's own Contents.json is written once both halves ran.
        finish_catalog(&out, wrote).unwrap();
        assert!(out.join("Assets.xcassets/Contents.json").is_file());
        let json = contents(&out);
        assert_eq!(json["images"].as_array().unwrap().len(), 1);
        assert_eq!(json["images"][0]["size"], "1024x1024");
        assert!(json["images"][0].get("appearances").is_none());
        let (color, image) = png(&out.join("Assets.xcassets/AppIcon.appiconset/icon.png"));
        assert_eq!((color, image.width), (png::ColorType::Rgb, 1024));
        assert_eq!(image.pixel(512, 512), [46, 77, 224, 255]);
    }

    #[test]
    fn ios_dark_keeps_alpha_tinted_does_not_and_both_go_when_removed() {
        let tmp = tempfile::tempdir().unwrap();
        write_png(tmp.path(), "icon.png", &solid(1024, [0, 0, 0, 255]));
        write_png(tmp.path(), "dark.png", &solid(1024, [0; 4]));
        write_png(tmp.path(), "tinted.png", &solid(1024, [0; 4]));
        let layers: crate::config::IosIcon =
            toml::from_str("dark = \"dark.png\"\ntinted = \"tinted.png\"\n").unwrap();
        let config = Ios {
            icon: Some(layers),
            ..Ios::default()
        };
        let out = tmp.path().join("ios");
        ios(tmp.path(), &app(Some("icon.png")), &config, &out).unwrap();
        let set = out.join("Assets.xcassets/AppIcon.appiconset");
        let images = contents(&out)["images"].clone();
        assert_eq!(images[1]["appearances"][0]["value"], "dark");
        assert_eq!(images[2]["appearances"][0]["value"], "tinted");
        assert_eq!(png(&set.join("dark.png")).0, png::ColorType::Rgba);
        let (color, tinted) = png(&set.join("tinted.png"));
        assert_eq!(color, png::ColorType::Rgb);
        assert_eq!(tinted.pixel(0, 0), [0, 0, 0, 255]);

        ios(tmp.path(), &app(Some("icon.png")), &Ios::default(), &out).unwrap();
        assert!(!set.join("dark.png").exists() && !set.join("tinted.png").exists());
        let wrote = ios(tmp.path(), &app(None), &Ios::default(), &out).unwrap();
        assert!(!wrote);
        assert!(!set.exists());
        // Nothing left in the catalog, and no splash: no catalog either.
        finish_catalog(&out, wrote).unwrap();
        assert!(!out.join("Assets.xcassets").exists());
        let err = ios(tmp.path(), &app(None), &config, &out).unwrap_err();
        assert!(err.to_string().contains("needs app.icon"), "{err}");
    }

    #[test]
    fn rejects_non_square_and_tiny_icons_and_bad_colours() {
        let tmp = tempfile::tempdir().unwrap();
        let wide = Image {
            width: 300,
            height: 200,
            rgba: vec![0; 300 * 200 * 4],
        };
        write_png(tmp.path(), "wide.png", &wide);
        write_png(tmp.path(), "tiny.png", &solid(64, [0, 0, 0, 255]));
        let res = tmp.path().join("res");
        let err = android(
            tmp.path(),
            &app(Some("wide.png")),
            &Android::default(),
            &res,
        )
        .unwrap_err();
        assert!(format!("{err:#}").contains("must be square"), "{err:#}");
        let err = android(
            tmp.path(),
            &app(Some("tiny.png")),
            &Android::default(),
            &res,
        )
        .unwrap_err();
        assert!(format!("{err:#}").contains("at least 1024"), "{err:#}");
        let err = android(
            tmp.path(),
            &app(Some("missing.png")),
            &Android::default(),
            &res,
        )
        .unwrap_err();
        assert!(format!("{err:#}").contains("missing.png"), "{err:#}");
        assert_eq!(parse_color("#2E4DE0"), Some([46, 77, 224, 255]));
        assert_eq!(parse_color("#802E4DE0"), Some([46, 77, 224, 128]));
        assert_eq!(parse_color("2E4DE0"), None);
        assert_eq!(parse_color("#12"), None);
    }
}
