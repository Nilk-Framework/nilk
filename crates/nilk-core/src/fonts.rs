//! The app's own fonts, for the backends: `cargo nilk` lists every `.ttf`
//! and `.otf` file in the app's `assets/` in a generated `nilk/fonts.tsv`,
//! one face per line with what it read from the file:
//!
//! ```text
//! family \t weight \t italic (0/1) \t path in the assets \t PostScript name
//! ```
//!
//! A `TextStyle::font_family` naming one of these families draws in the
//! closest face; any other name is a system family.

/// One font file of the app's.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FontFace {
    pub family: String,
    /// 100-900.
    pub weight: u16,
    pub italic: bool,
    /// Its path in the app's assets, like `fonts/Inter-Bold.ttf`.
    pub path: String,
    /// The name iOS finds it by once registered.
    pub postscript_name: String,
    /// `fvar` weight axis `(min, max)` for variable fonts; `None` for static.
    pub variable_weight: Option<(u16, u16)>,
}

/// Where the list is, in the generated assets.
pub const MANIFEST: &str = "nilk/fonts.tsv";

/// The faces listed in a `fonts.tsv`; lines it can't read are skipped.
pub fn parse_manifest(text: &str) -> Vec<FontFace> {
    text.lines()
        .filter(|l| !l.trim().is_empty() && !l.starts_with('#'))
        .filter_map(|line| {
            let mut f = line.split('\t');
            let family = f.next()?.to_owned();
            let weight = f.next()?.parse().ok()?;
            let italic = f.next()? == "1";
            let path = f.next()?.to_owned();
            let postscript_name = f.next().unwrap_or_default().to_owned();
            let variable_weight = match (
                f.next().and_then(|s| s.parse::<u16>().ok()),
                f.next().and_then(|s| s.parse::<u16>().ok()),
            ) {
                (Some(min), Some(max)) if min < max => Some((min, max)),
                _ => None,
            };
            Some(FontFace {
                family,
                weight,
                italic,
                path,
                postscript_name,
                variable_weight,
            })
        })
        .collect()
}

/// The face of `family` to draw `weight` and slant with, as CSS picks it:
/// the asked-for slant if there is one; then the weight itself, else for
/// 400-500 heavier up to 500, then lighter, then heavier; below 400 lighter
/// first; above 500 heavier first. `None` if the app has no such family.
pub fn closest<'a>(
    faces: &'a [FontFace],
    family: &str,
    weight: u16,
    italic: bool,
) -> Option<&'a FontFace> {
    let of_family = || faces.iter().filter(move |f| f.family == family);
    let slant_matches = of_family().any(|f| f.italic == italic);
    let want = i32::from(weight);
    let rank = |w: u16| {
        let w = i32::from(w);
        let d = w - want;
        match () {
            _ if d == 0 => 0,
            _ if (400..=500).contains(&want) && d > 0 && w <= 500 => d,
            _ if (400..=500).contains(&want) && d < 0 => 1000 - d,
            _ if (400..=500).contains(&want) => 2000 + d,
            _ if want < 400 && d < 0 => -d,
            _ if want < 400 => 1000 + d,
            _ if d > 0 => d,
            _ => 1000 - d,
        }
    };
    of_family()
        .filter(|f| !slant_matches || f.italic == italic)
        .min_by_key(|f| rank(f.weight))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn faces() -> Vec<FontFace> {
        parse_manifest(
            "# generated\n\
             Inter\t400\t0\tfonts/Inter-Regular.ttf\tInter-Regular\n\
             Inter\t600\t0\tfonts/Inter-SemiBold.ttf\tInter-SemiBold\n\
             Inter\t700\t0\tfonts/Inter-Bold.ttf\tInter-Bold\n\
             Inter\t400\t1\tfonts/Inter-Italic.ttf\tInter-Italic\n\
             bad line\n",
        )
    }

    fn pick(weight: u16, italic: bool) -> &'static str {
        let faces = Box::leak(Box::new(faces()));
        &closest(faces, "Inter", weight, italic)
            .unwrap()
            .postscript_name
    }

    #[test]
    fn parses_the_manifest() {
        let f = faces();
        assert_eq!(f.len(), 4);
        assert_eq!(f[1].weight, 600);
        assert!(f[3].italic);
        assert_eq!(f[0].path, "fonts/Inter-Regular.ttf");
    }

    #[test]
    fn picks_the_weight_or_the_closest_as_css_does() {
        assert_eq!(pick(400, false), "Inter-Regular");
        assert_eq!(pick(600, false), "Inter-SemiBold");
        // 500: nothing up to 500 heavier, so lighter first.
        assert_eq!(pick(500, false), "Inter-Regular");
        // Above 500: heavier first.
        assert_eq!(pick(650, false), "Inter-Bold");
        assert_eq!(pick(900, false), "Inter-Bold");
        // Below 400: lighter first, else the lightest heavier.
        assert_eq!(pick(300, false), "Inter-Regular");
    }

    #[test]
    fn prefers_the_slant_and_falls_back_to_upright() {
        assert_eq!(pick(400, true), "Inter-Italic");
        assert_eq!(pick(700, true), "Inter-Italic");
        let upright: Vec<_> = faces().into_iter().filter(|f| !f.italic).collect();
        let f = closest(&upright, "Inter", 700, true).unwrap();
        assert_eq!(f.postscript_name, "Inter-Bold");
    }

    #[test]
    fn other_families_are_not_the_apps() {
        assert!(closest(&faces(), "Georgia", 400, false).is_none());
    }
}
