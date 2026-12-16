//! Lucide icon pack for Nilk.
//!
//! Add `nilk-icons-lucide` to your app's `Cargo.toml`, then call
//! [`init`] once at startup. After that, `Icon::new().name("home")` works
//! anywhere in the component tree.
//!
//! ```
//! use nilk_core::{Color, Icon};
//!
//! // In your app's init / main:
//! nilk_icons_lucide::init();
//!
//! // In any component:
//! let icon = Icon::new().name("home").size(24).color(Color(0xFF_1A1A1A));
//! ```
//!
//! Icons are looked up from `assets/nilk-icons-lucide/<name>.png`, which
//! `cargo nilk build` generates from the bundled SVGs at 1×, 2× and 3×.

use nilk_core::icons::IconPack;

/// The Lucide icon pack (ISC licence, <https://lucide.dev>).
pub struct Lucide;

impl IconPack for Lucide {
    fn icon_path(&self, name: &str) -> Option<&'static str> {
        icon_path(name)
    }

    fn pack_name(&self) -> &'static str {
        "lucide"
    }
}

/// Register the Lucide pack so `Icon::new().name("home")` works without `.pack(...)`.
///
/// Call once at app startup, before the first component renders.
pub fn init() {
    nilk_core::register_icon_pack(&Lucide);
}

/// Return the asset path for a Lucide icon name, or `None` if unknown.
pub fn icon_path(name: &str) -> Option<&'static str> {
    // Asset paths are under `assets/nilk-icons-lucide/` — cargo nilk build
    // generates 1×/2×/3× PNGs from the bundled SVGs at build time.
    Some(match name {
        "activity" => "nilk-icons-lucide/activity.png",
        "alert-circle" => "nilk-icons-lucide/alert-circle.png",
        "alert-triangle" => "nilk-icons-lucide/alert-triangle.png",
        "arrow-left" => "nilk-icons-lucide/arrow-left.png",
        "arrow-right" => "nilk-icons-lucide/arrow-right.png",
        "arrow-up" => "nilk-icons-lucide/arrow-up.png",
        "arrow-down" => "nilk-icons-lucide/arrow-down.png",
        "bell" => "nilk-icons-lucide/bell.png",
        "bookmark" => "nilk-icons-lucide/bookmark.png",
        "calendar" => "nilk-icons-lucide/calendar.png",
        "camera" => "nilk-icons-lucide/camera.png",
        "check" => "nilk-icons-lucide/check.png",
        "check-circle" => "nilk-icons-lucide/check-circle.png",
        "chevron-down" => "nilk-icons-lucide/chevron-down.png",
        "chevron-left" => "nilk-icons-lucide/chevron-left.png",
        "chevron-right" => "nilk-icons-lucide/chevron-right.png",
        "chevron-up" => "nilk-icons-lucide/chevron-up.png",
        "circle" => "nilk-icons-lucide/circle.png",
        "clock" => "nilk-icons-lucide/clock.png",
        "close" => "nilk-icons-lucide/x.png",
        "copy" => "nilk-icons-lucide/copy.png",
        "credit-card" => "nilk-icons-lucide/credit-card.png",
        "delete" => "nilk-icons-lucide/delete.png",
        "download" => "nilk-icons-lucide/download.png",
        "edit" => "nilk-icons-lucide/edit.png",
        "eye" => "nilk-icons-lucide/eye.png",
        "eye-off" => "nilk-icons-lucide/eye-off.png",
        "file" => "nilk-icons-lucide/file.png",
        "filter" => "nilk-icons-lucide/filter.png",
        "grid" => "nilk-icons-lucide/grid.png",
        "heart" => "nilk-icons-lucide/heart.png",
        "help-circle" => "nilk-icons-lucide/help-circle.png",
        "home" => "nilk-icons-lucide/home.png",
        "image" => "nilk-icons-lucide/image.png",
        "info" => "nilk-icons-lucide/info.png",
        "layers" => "nilk-icons-lucide/layers.png",
        "layout" => "nilk-icons-lucide/layout.png",
        "link" => "nilk-icons-lucide/link.png",
        "list" => "nilk-icons-lucide/list.png",
        "loader" => "nilk-icons-lucide/loader.png",
        "lock" => "nilk-icons-lucide/lock.png",
        "log-in" => "nilk-icons-lucide/log-in.png",
        "log-out" => "nilk-icons-lucide/log-out.png",
        "mail" => "nilk-icons-lucide/mail.png",
        "map" => "nilk-icons-lucide/map.png",
        "map-pin" => "nilk-icons-lucide/map-pin.png",
        "maximize" => "nilk-icons-lucide/maximize.png",
        "menu" => "nilk-icons-lucide/menu.png",
        "message-circle" => "nilk-icons-lucide/message-circle.png",
        "message-square" => "nilk-icons-lucide/message-square.png",
        "minimize" => "nilk-icons-lucide/minimize.png",
        "minus" => "nilk-icons-lucide/minus.png",
        "moon" => "nilk-icons-lucide/moon.png",
        "more-horizontal" => "nilk-icons-lucide/more-horizontal.png",
        "more-vertical" => "nilk-icons-lucide/more-vertical.png",
        "music" => "nilk-icons-lucide/music.png",
        "package" => "nilk-icons-lucide/package.png",
        "phone" => "nilk-icons-lucide/phone.png",
        "play" => "nilk-icons-lucide/play.png",
        "plus" => "nilk-icons-lucide/plus.png",
        "refresh-cw" => "nilk-icons-lucide/refresh-cw.png",
        "search" => "nilk-icons-lucide/search.png",
        "send" => "nilk-icons-lucide/send.png",
        "settings" => "nilk-icons-lucide/settings.png",
        "share" => "nilk-icons-lucide/share.png",
        "shield" => "nilk-icons-lucide/shield.png",
        "shopping-cart" => "nilk-icons-lucide/shopping-cart.png",
        "sliders" => "nilk-icons-lucide/sliders.png",
        "star" => "nilk-icons-lucide/star.png",
        "sun" => "nilk-icons-lucide/sun.png",
        "tag" => "nilk-icons-lucide/tag.png",
        "trash" => "nilk-icons-lucide/trash.png",
        "trash-2" => "nilk-icons-lucide/trash-2.png",
        "trending-up" => "nilk-icons-lucide/trending-up.png",
        "unlock" => "nilk-icons-lucide/unlock.png",
        "upload" => "nilk-icons-lucide/upload.png",
        "user" => "nilk-icons-lucide/user.png",
        "users" => "nilk-icons-lucide/users.png",
        "volume-2" => "nilk-icons-lucide/volume-2.png",
        "wifi" => "nilk-icons-lucide/wifi.png",
        "x" => "nilk-icons-lucide/x.png",
        "x-circle" => "nilk-icons-lucide/x-circle.png",
        "zap" => "nilk-icons-lucide/zap.png",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_icons_resolve() {
        for name in ["home", "search", "settings", "user", "bell"] {
            assert!(icon_path(name).is_some(), "icon '{name}' should resolve");
        }
    }

    #[test]
    fn unknown_icon_returns_none() {
        assert!(icon_path("does-not-exist").is_none());
    }

    #[test]
    fn lucide_pack_impl() {
        let pack = Lucide;
        assert_eq!(pack.pack_name(), "lucide");
        assert!(pack.icon_path("home").is_some());
        assert!(pack.icon_path("not-a-real-icon").is_none());
    }

    #[test]
    fn all_paths_have_png_extension() {
        for name in ["home", "search", "menu", "x", "plus", "minus"] {
            let path = icon_path(name).expect("known icon");
            assert!(
                path.ends_with(".png"),
                "path for '{name}' should end with .png"
            );
        }
    }
}
