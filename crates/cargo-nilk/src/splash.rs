//! The splash screen from `Nilk.toml`'s `[splash]`.
//!
//! Android 12+ draws the system splash from the launch theme's
//! `windowSplashScreen*` attributes; older versions show the theme's
//! `windowBackground` until the first frame. Both come from one theme,
//! `Theme.Nilk.Launch`, that only the activity uses: `NilkActivity` switches
//! to the app theme before its content is made, so the splash doesn't stay
//! behind the app.
//!
//! iOS draws its launch screen from Info.plist's `UILaunchScreen`, which
//! names a colour and an image in the asset catalog; it is a storyboard the
//! system renders before the app runs, so nothing of ours can hold it up.

use std::path::Path;

use anyhow::{Context, Result, bail};

use crate::config::Splash;
use crate::files;
use crate::icon::Image;

/// The logo's canvas in px: the system fits the splash icon in the middle
/// two thirds of it (a circle 2/3 as wide as the icon's 288 dp area).
const CANVAS: usize = 576;

/// The logo centred in the safe middle two thirds of a `CANVAS` canvas.
fn logo_canvas(dir: &Path, key: &str, rel: &str) -> Result<Image> {
    let path = dir.join(rel);
    let bytes = std::fs::read(&path)
        .with_context(|| format!("{key}: reading {} (set in Nilk.toml)", path.display()))?;
    let image = Image::decode(&bytes).with_context(|| format!("{key}: {}", path.display()))?;
    let side = image.width.max(image.height);
    if side < CANVAS / 3 * 2 {
        eprintln!(
            "warning: {key}: {} is {side} px; {} px or more keeps it sharp",
            path.display(),
            CANVAS / 3 * 2
        );
    }
    let squared = image.squared();
    let inner = squared.scaled(squared.whole(), CANVAS / 3 * 2);
    let mut canvas = crate::icon::padded(&inner);
    if canvas.width != CANVAS {
        canvas = canvas.scaled(canvas.whole(), CANVAS);
    }
    Ok(canvas)
}

fn logo(dir: &Path, key: &str, rel: &str) -> Result<Vec<u8>> {
    logo_canvas(dir, key, rel)?.encode()
}

fn color_xml(hex: &str) -> String {
    format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<resources>\n    <color name=\"nilk_splash_background\">{}</color>\n</resources>\n",
        hex.to_ascii_uppercase()
    )
}

/// Writes the splash's resources under `res` (a `src/main/res`). Returns
/// the activity's `android:theme` attribute line for the manifest.
pub fn android(dir: &Path, splash: &Splash, res: &Path) -> Result<String> {
    if splash.dark_image.is_some() && splash.image.is_none() {
        bail!("splash.dark_image needs splash.image");
    }
    let has_image = splash.image.is_some();
    files::write(
        &res.join("values/nilk_splash_colors.xml"),
        color_xml(&splash.background),
    )?;
    if let Some(dark) = &splash.dark_background {
        files::write(
            &res.join("values-night/nilk_splash_colors.xml"),
            color_xml(dark),
        )?;
    }
    if let Some(image) = &splash.image {
        files::write(
            &res.join("drawable-nodpi/nilk_splash_logo.png"),
            logo(dir, "splash.image", image)?,
        )?;
    }
    if let Some(image) = &splash.dark_image {
        files::write(
            &res.join("drawable-night-nodpi/nilk_splash_logo.png"),
            logo(dir, "splash.dark_image", image)?,
        )?;
    }

    // Before Android 12 (and under the system splash on 12+): the colour,
    // with the logo centred on it.
    let mut layers = String::from(
        "    <item>\n        <shape android:shape=\"rectangle\">\n            <solid android:color=\"@color/nilk_splash_background\" />\n        </shape>\n    </item>\n",
    );
    if has_image {
        layers.push_str(
            "    <item>\n        <bitmap android:src=\"@drawable/nilk_splash_logo\" android:gravity=\"center\" />\n    </item>\n",
        );
    }
    files::write(
        &res.join("drawable/nilk_splash.xml"),
        format!(
            "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<layer-list xmlns:android=\"http://schemas.android.com/apk/res/android\">\n{layers}</layer-list>\n"
        ),
    )?;

    let theme = |extra: &str| {
        format!(
            "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<resources>\n    <!-- The activity's theme while the app starts; NilkActivity switches to Theme.Nilk. -->\n    <style name=\"Theme.Nilk.Launch\" parent=\"Theme.Nilk\">\n        <item name=\"android:windowBackground\">@drawable/nilk_splash</item>\n{extra}    </style>\n</resources>\n"
        )
    };
    files::write(&res.join("values/nilk_splash_theme.xml"), theme(""))?;
    let mut v31 = String::from(
        "        <item name=\"android:windowSplashScreenBackground\">@color/nilk_splash_background</item>\n",
    );
    if has_image {
        v31.push_str(
            "        <item name=\"android:windowSplashScreenAnimatedIcon\">@drawable/nilk_splash_logo</item>\n",
        );
    }
    files::write(&res.join("values-v31/nilk_splash_theme.xml"), theme(&v31))?;
    Ok("            android:theme=\"@style/Theme.Nilk.Launch\"\n".to_owned())
}

/// The splash logo's scales in the asset catalog: 1x is a third of
/// `CANVAS`, so the logo is the same size on screen as Android's.
const IOS_SCALES: [usize; 3] = [1, 2, 3];

fn appearance(dark: bool) -> Option<serde_json::Value> {
    dark.then(|| serde_json::json!([{ "appearance": "luminosity", "value": "dark" }]))
}

/// A `#RRGGBB` as an asset catalog colour, sRGB with hex components.
fn color_set(key: &str, hex: &str, dark: bool) -> Result<serde_json::Value> {
    let Some([r, g, b, _]) = crate::icon::parse_color(hex) else {
        bail!("splash.{key}: {hex:?} is not a colour; use \"#RRGGBB\"");
    };
    let mut color = serde_json::json!({
        "color": {
            "color-space": "srgb",
            "components": {
                "alpha": "1.000",
                "red": format!("0x{r:02X}"),
                "green": format!("0x{g:02X}"),
                "blue": format!("0x{b:02X}"),
            },
        },
        "idiom": "universal",
    });
    if let Some(value) = appearance(dark) {
        color["appearances"] = value;
    }
    Ok(color)
}

/// Writes the splash's colour and logo into the Xcode project's asset
/// catalog under `out`, and returns Info.plist's `UILaunchScreen` entry
/// for `project.yml`. Without `[splash]` the sets are removed and the
/// answer is `None`, which leaves the launch screen empty.
pub fn ios(dir: &Path, splash: Option<&Splash>, out: &Path) -> Result<Option<String>> {
    let catalog = crate::icon::catalog(out);
    let (color_dir, image_dir) = (
        catalog.join("SplashBackground.colorset"),
        catalog.join("SplashLogo.imageset"),
    );
    let Some(splash) = splash else {
        for dir in [&color_dir, &image_dir] {
            if dir.exists() {
                std::fs::remove_dir_all(dir)
                    .with_context(|| format!("removing {}", dir.display()))?;
            }
        }
        return Ok(None);
    };
    if splash.dark_image.is_some() && splash.image.is_none() {
        bail!("splash.dark_image needs splash.image");
    }

    let mut colors = vec![color_set("background", &splash.background, false)?];
    if let Some(dark) = &splash.dark_background {
        colors.push(color_set("dark_background", dark, true)?);
    }
    crate::icon::write_set(&color_dir, serde_json::json!({ "colors": colors }))?;

    let mut entry =
        String::from("        UILaunchScreen:\n          UIColorName: SplashBackground\n");
    if splash.image.is_some() {
        entry.push_str("          UIImageName: SplashLogo\n");
    }

    let mut images = Vec::new();
    for (key, rel, dark) in [
        ("splash.image", splash.image.as_ref(), false),
        ("splash.dark_image", splash.dark_image.as_ref(), true),
    ] {
        let Some(rel) = rel else { continue };
        let canvas = logo_canvas(dir, key, rel)?;
        for scale in IOS_SCALES {
            let file = match (dark, scale) {
                (false, 1) => "logo.png".to_owned(),
                (true, 1) => "dark.png".to_owned(),
                (false, s) => format!("logo@{s}x.png"),
                (true, s) => format!("dark@{s}x.png"),
            };
            let px = CANVAS / IOS_SCALES.len() * scale;
            let image = if px == canvas.width {
                canvas.encode()?
            } else {
                canvas.scaled(canvas.whole(), px).encode()?
            };
            files::write(&image_dir.join(&file), image)?;
            let mut value = serde_json::json!({
                "filename": file,
                "idiom": "universal",
                "scale": format!("{scale}x"),
            });
            if let Some(appearances) = appearance(dark) {
                value["appearances"] = appearances;
            }
            images.push(value);
        }
    }
    if images.is_empty() {
        if image_dir.exists() {
            std::fs::remove_dir_all(&image_dir)
                .with_context(|| format!("removing {}", image_dir.display()))?;
        }
    } else {
        crate::icon::write_set(&image_dir, serde_json::json!({ "images": images }))?;
    }
    Ok(Some(entry))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn solid(w: usize, h: usize, c: [u8; 4]) -> Image {
        Image {
            width: w,
            height: h,
            rgba: c.repeat(w * h),
        }
    }

    fn splash(image: Option<&str>) -> Splash {
        Splash {
            background: "#F6F6F3".into(),
            image: image.map(str::to_owned),
            dark_background: None,
            dark_image: None,
        }
    }

    #[test]
    fn a_colour_only_splash() {
        let tmp = tempfile::tempdir().unwrap();
        let res = tmp.path().join("res");
        let attr = android(tmp.path(), &splash(None), &res).unwrap();
        assert!(attr.contains("@style/Theme.Nilk.Launch"));
        let read = |p: &str| std::fs::read_to_string(res.join(p)).unwrap();
        assert!(read("values/nilk_splash_colors.xml").contains("#F6F6F3"));
        assert!(!read("drawable/nilk_splash.xml").contains("bitmap"));
        let v31 = read("values-v31/nilk_splash_theme.xml");
        assert!(v31.contains("windowSplashScreenBackground"));
        assert!(!v31.contains("AnimatedIcon"));
        assert!(!res.join("values-night").exists());
        assert!(!res.join("drawable-nodpi").exists());
    }

    #[test]
    fn logo_and_dark_variants() {
        let tmp = tempfile::tempdir().unwrap();
        // A wide logo: squared, then centred in the canvas's middle.
        std::fs::write(
            tmp.path().join("logo.png"),
            solid(600, 300, [255, 0, 0, 255]).encode().unwrap(),
        )
        .unwrap();
        std::fs::write(
            tmp.path().join("dark.png"),
            solid(400, 400, [0, 0, 255, 255]).encode().unwrap(),
        )
        .unwrap();
        let mut s = splash(Some("logo.png"));
        s.dark_background = Some("#111111".into());
        s.dark_image = Some("dark.png".into());
        let res = tmp.path().join("res");
        android(tmp.path(), &s, &res).unwrap();
        let read = |p: &str| std::fs::read_to_string(res.join(p)).unwrap();
        assert!(read("values-night/nilk_splash_colors.xml").contains("#111111"));
        assert!(read("drawable/nilk_splash.xml").contains("nilk_splash_logo"));
        assert!(
            read("values-v31/nilk_splash_theme.xml").contains("windowSplashScreenAnimatedIcon")
        );
        let light =
            Image::decode(&std::fs::read(res.join("drawable-nodpi/nilk_splash_logo.png")).unwrap())
                .unwrap();
        assert_eq!((light.width, light.height), (CANVAS, CANVAS));
        // Centre is the logo's red; the corner and the padding are clear.
        assert_eq!(light.pixel(CANVAS / 2, CANVAS / 2), [255, 0, 0, 255]);
        assert_eq!(light.pixel(2, 2)[3], 0);
        // 600x300 squared and fitted in 384 px: the logo is 192 px tall.
        assert_eq!(light.pixel(CANVAS / 2, CANVAS / 2 - 90)[3], 255);
        assert_eq!(light.pixel(CANVAS / 2, CANVAS / 2 - 100)[3], 0);
        let dark = Image::decode(
            &std::fs::read(res.join("drawable-night-nodpi/nilk_splash_logo.png")).unwrap(),
        )
        .unwrap();
        assert_eq!(dark.pixel(CANVAS / 2, CANVAS / 2), [0, 0, 255, 255]);
    }

    fn contents(set: &Path) -> serde_json::Value {
        serde_json::from_str(&std::fs::read_to_string(set.join("Contents.json")).unwrap()).unwrap()
    }

    #[test]
    fn ios_without_a_splash_leaves_the_launch_screen_empty() {
        let tmp = tempfile::tempdir().unwrap();
        assert!(ios(tmp.path(), None, tmp.path()).unwrap().is_none());
        assert!(
            !crate::icon::catalog(tmp.path())
                .join("SplashBackground.colorset")
                .exists()
        );
    }

    #[test]
    fn ios_a_colour_only_splash() {
        let tmp = tempfile::tempdir().unwrap();
        let out = tmp.path().join("out");
        let entry = ios(tmp.path(), Some(&splash(None)), &out).unwrap().unwrap();
        assert_eq!(
            entry,
            "        UILaunchScreen:\n          UIColorName: SplashBackground\n"
        );
        let catalog = crate::icon::catalog(&out);
        assert!(!catalog.join("SplashLogo.imageset").exists());
        let colors = contents(&catalog.join("SplashBackground.colorset"));
        assert_eq!(colors["colors"].as_array().unwrap().len(), 1);
        let components = &colors["colors"][0]["color"]["components"];
        assert_eq!(components["red"], "0xF6");
        assert_eq!(components["blue"], "0xF3");
        assert_eq!(colors["info"]["author"], "xcode");
    }

    #[test]
    fn ios_logo_and_dark_variants() {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::write(
            tmp.path().join("logo.png"),
            solid(600, 300, [255, 0, 0, 255]).encode().unwrap(),
        )
        .unwrap();
        std::fs::write(
            tmp.path().join("dark.png"),
            solid(400, 400, [0, 0, 255, 255]).encode().unwrap(),
        )
        .unwrap();
        let mut s = splash(Some("logo.png"));
        s.dark_background = Some("#111111".into());
        s.dark_image = Some("dark.png".into());
        let out = tmp.path().join("out");
        let entry = ios(tmp.path(), Some(&s), &out).unwrap().unwrap();
        assert_eq!(
            entry,
            "        UILaunchScreen:\n          UIColorName: SplashBackground\n          \
             UIImageName: SplashLogo\n"
        );
        let catalog = crate::icon::catalog(&out);

        // The dark colour is the one iOS picks in dark mode.
        let colors = contents(&catalog.join("SplashBackground.colorset"));
        let dark = &colors["colors"][1];
        assert_eq!(dark["appearances"][0]["value"], "dark");
        assert_eq!(dark["color"]["components"]["red"], "0x11");

        // Three scales of each, the dark ones marked.
        let set = catalog.join("SplashLogo.imageset");
        let images = contents(&set);
        let images = images["images"].as_array().unwrap();
        assert_eq!(images.len(), 6);
        for (i, (file, scale)) in [
            ("logo.png", "1x"),
            ("logo@2x.png", "2x"),
            ("logo@3x.png", "3x"),
        ]
        .into_iter()
        .enumerate()
        {
            assert_eq!(images[i]["filename"], file);
            assert_eq!(images[i]["scale"], scale);
            assert!(images[i].get("appearances").is_none());
        }
        assert_eq!(images[3]["filename"], "dark.png");
        assert_eq!(images[3]["appearances"][0]["value"], "dark");

        // 1x is a third of the canvas, and the art keeps its place in it.
        let png = |name: &str| Image::decode(&std::fs::read(set.join(name)).unwrap()).unwrap();
        let (one, three) = (png("logo.png"), png("logo@3x.png"));
        assert_eq!((one.width, one.height), (CANVAS / 3, CANVAS / 3));
        assert_eq!((three.width, three.height), (CANVAS, CANVAS));
        assert_eq!(one.pixel(one.width / 2, one.height / 2), [255, 0, 0, 255]);
        assert_eq!(one.pixel(1, 1)[3], 0);
        assert_eq!(
            png("dark@2x.png").pixel(CANVAS / 3, CANVAS / 3),
            [0, 0, 255, 255]
        );
    }

    #[test]
    fn ios_drops_the_sets_when_the_splash_goes() {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::write(
            tmp.path().join("logo.png"),
            solid(400, 400, [255, 0, 0, 255]).encode().unwrap(),
        )
        .unwrap();
        let out = tmp.path().join("out");
        ios(tmp.path(), Some(&splash(Some("logo.png"))), &out).unwrap();
        let catalog = crate::icon::catalog(&out);
        assert!(catalog.join("SplashLogo.imageset").is_dir());
        assert!(ios(tmp.path(), None, &out).unwrap().is_none());
        assert!(!catalog.join("SplashLogo.imageset").exists());
        assert!(!catalog.join("SplashBackground.colorset").exists());
    }

    #[test]
    fn ios_missing_image_names_the_key_and_file() {
        let tmp = tempfile::tempdir().unwrap();
        let err = ios(
            tmp.path(),
            Some(&splash(Some("nope.png"))),
            &tmp.path().join("out"),
        )
        .unwrap_err();
        let msg = format!("{err:#}");
        assert!(
            msg.contains("splash.image") && msg.contains("nope.png"),
            "{msg}"
        );
    }

    #[test]
    fn config_checks() {
        let ok = "[app]\nname = \"A\"\nid = \"a.b\"\n[splash]\nbackground = \"#F6F6F3\"\n";
        assert!(crate::config::Config::parse(ok).is_ok());
        for bad in [
            "[splash]\nbackground = \"white\"\n",
            "[splash]\nbackground = \"#FFF\"\n",
            "[splash]\nbackground = \"#00F6F6F3\"\n",
            "[splash]\nbackground = \"#F6F6F3\"\ndark_background = \"black\"\n",
            "[splash]\nbackground = \"#F6F6F3\"\ndark_image = \"d.png\"\n",
            "[splash]\nimage = \"i.png\"\n",
        ] {
            let text = format!("[app]\nname = \"A\"\nid = \"a.b\"\n{bad}");
            assert!(crate::config::Config::parse(&text).is_err(), "{bad}");
        }
    }

    #[test]
    fn missing_image_names_the_key_and_file() {
        let tmp = tempfile::tempdir().unwrap();
        let err = android(
            tmp.path(),
            &splash(Some("nope.png")),
            &tmp.path().join("res"),
        )
        .unwrap_err();
        let msg = format!("{err:#}");
        assert!(
            msg.contains("splash.image") && msg.contains("nope.png"),
            "{msg}"
        );
    }
}
