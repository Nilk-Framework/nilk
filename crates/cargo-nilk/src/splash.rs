//! The splash screen from `Nilk.toml`'s `[splash]`, for Android.
//!
//! Android 12+ draws the system splash from the launch theme's
//! `windowSplashScreen*` attributes; older versions show the theme's
//! `windowBackground` until the first frame. Both come from one theme,
//! `Theme.Nilk.Launch`, that only the activity uses: `NilkActivity` switches
//! to the app theme before its content is made, so the splash doesn't stay
//! behind the app.

use std::path::Path;

use anyhow::{Context, Result, bail};

use crate::config::Splash;
use crate::files;
use crate::icon::Image;

/// The logo's canvas in px: the system fits the splash icon in the middle
/// two thirds of it (a circle 2/3 as wide as the icon's 288 dp area).
const CANVAS: usize = 576;

fn logo(dir: &Path, key: &str, rel: &str) -> Result<Vec<u8>> {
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
    // Centred in the safe middle two thirds of the canvas.
    let squared = image.squared();
    let inner = squared.scaled(squared.whole(), CANVAS / 3 * 2);
    let mut canvas = crate::icon::padded(&inner);
    if canvas.width != CANVAS {
        canvas = canvas.scaled(canvas.whole(), CANVAS);
    }
    canvas.encode()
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
