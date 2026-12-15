//! Icon widget and icon pack registration.
//!
//! # Example
//!
//! ```
//! use nilk_core::{Color, Icon};
//! let w = Icon::new().name("home").size(24).color(Color(0xFF_1A1A1A));
//! ```

use std::sync::{Mutex, OnceLock};

use crate::interactive::Image;
use crate::layout::IntoDp;
use crate::style::Color;
use crate::widget::Widget;

/// A named set of vector icons drawable with [`Icon`].
///
/// Implement this trait for a crate that bundles an icon set, then call
/// [`register_icon_pack`] at app startup so [`Icon`] can find icons by name.
pub trait IconPack: Send + Sync + 'static {
    /// Asset path for an icon, or `None` if this pack doesn't include it.
    fn icon_path(&self, name: &str) -> Option<&'static str>;
    /// Short human-readable name used in diagnostics.
    fn pack_name(&self) -> &'static str;
}

static PACKS: OnceLock<Mutex<Vec<&'static dyn IconPack>>> = OnceLock::new();

fn packs() -> &'static Mutex<Vec<&'static dyn IconPack>> {
    PACKS.get_or_init(|| Mutex::new(Vec::new()))
}

/// Register an icon pack so [`Icon`] can find its icons by name.
///
/// Call once at app startup, or from a plugin's `init` function.
pub fn register_icon_pack(pack: &'static dyn IconPack) {
    packs().lock().unwrap().push(pack);
}

fn resolve_icon(name: &str, explicit: Option<&'static dyn IconPack>) -> Option<&'static str> {
    if let Some(pack) = explicit {
        return pack.icon_path(name);
    }
    packs()
        .lock()
        .unwrap()
        .iter()
        .find_map(|p| p.icon_path(name))
}

/// An icon from a registered [`IconPack`], tinted and sized without blurring.
///
/// ```
/// use nilk_core::{Color, Icon};
/// let icon = Icon::new().name("home").size(24).color(Color(0xFF_1A1A1A));
/// ```
pub struct Icon {
    name: String,
    size: f32,
    color: Option<Color>,
    pack: Option<&'static dyn IconPack>,
}

impl Icon {
    /// Create an icon builder; call `.name()` to set the icon name.
    pub fn new() -> Self {
        Icon {
            name: String::new(),
            size: 24.0,
            color: None,
            pack: None,
        }
    }

    /// Icon name, looked up in the globally registered packs (e.g. `"home"`).
    pub fn name(mut self, name: impl Into<String>) -> Self {
        self.name = name.into();
        self
    }

    /// Size in logical pixels (default 24).
    pub fn size(mut self, size: impl IntoDp) -> Self {
        self.size = size.into_dp();
        self
    }

    /// Tint color applied to opaque pixels (Flutter `color` with `BlendMode.srcIn`).
    pub fn color(mut self, color: Color) -> Self {
        self.color = Some(color);
        self
    }

    /// Look up the icon in a specific pack instead of searching all registered packs.
    pub fn pack(mut self, pack: &'static dyn IconPack) -> Self {
        self.pack = Some(pack);
        self
    }
}

impl Default for Icon {
    fn default() -> Self {
        Self::new()
    }
}

impl From<Icon> for Widget {
    fn from(icon: Icon) -> Widget {
        let path = resolve_icon(&icon.name, icon.pack).unwrap_or("nilk-icons/missing");
        let mut img = Image::asset(path).width(icon.size).height(icon.size);
        if let Some(c) = icon.color {
            img = img.color(c);
        }
        img.into()
    }
}
