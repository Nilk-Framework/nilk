//! Pick photos from the library, or take one with the camera.
//!
//! ```ignore
//! use nilk_image_picker::Options;
//!
//! let options = Options::new().max_size(1600, 1600).quality(85);
//! if let Some(image) = nilk_image_picker::pick_image(options).await? {
//!     // image.bytes is a JPEG, image.width x image.height
//! }
//! ```
//!
//! Images come back as JPEG, turned upright, and scaled down to fit
//! [`Options::max_size`] if set. Picking from the library needs no
//! permission: the system picker shows the photos, and the app only gets
//! the ones picked.
//!
//! [`take_photo`] uses the camera app on Android. On iOS it needs
//! `NSCameraUsageDescription` in the app's Info.plist (`[ios] info` in
//! `Nilk.toml`); without it, it fails with [`NO_CAMERA`]. On Android, an
//! app that declares `android.permission.CAMERA` must have it granted
//! first (nilk-permissions), or it fails with [`CAMERA_PERMISSION`].

use nilk::plugin::{Bytes, Call, Channel};
use serde::{Deserialize, Serialize};

const CHANNEL: Channel = Channel::new("nilk.image_picker");

/// The error code of [`take_photo`] on a device without a camera (or an
/// iOS app without `NSCameraUsageDescription`).
pub const NO_CAMERA: &str = "no_camera";

/// The error code of [`take_photo`] on Android when the app declares the
/// CAMERA permission but it isn't granted.
pub const CAMERA_PERMISSION: &str = "camera_permission";

/// How images come back.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct Options {
    max_width: Option<u32>,
    max_height: Option<u32>,
    quality: u8,
}

impl Default for Options {
    fn default() -> Self {
        Options {
            max_width: None,
            max_height: None,
            quality: 90,
        }
    }
}

impl Options {
    /// Full size, JPEG quality 90.
    pub fn new() -> Self {
        Self::default()
    }

    /// Scales images down (never up) to fit `width` x `height`, keeping
    /// their shape.
    pub fn max_size(mut self, width: u32, height: u32) -> Self {
        self.max_width = Some(width.max(1));
        self.max_height = Some(height.max(1));
        self
    }

    /// The JPEG quality, 1 to 100.
    pub fn quality(mut self, quality: u8) -> Self {
        self.quality = quality.clamp(1, 100);
        self
    }
}

/// An image the user picked or took.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Image {
    /// The encoded image.
    pub bytes: Bytes,
    /// Its type: `image/jpeg`.
    pub mime: String,
    pub width: u32,
    pub height: u32,
}

#[derive(Serialize)]
struct Pick {
    #[serde(flatten)]
    options: Options,
    limit: u32,
}

/// Shows the photo picker; `None` if the user cancels.
pub fn pick_image(options: Options) -> Call<Option<Image>> {
    CHANNEL.call("pick_image", &options)
}

/// Shows the photo picker for up to `limit` photos (0: as many as the
/// system allows), in the order picked. Empty if the user cancels.
pub fn pick_images(limit: u32, options: Options) -> Call<Vec<Image>> {
    CHANNEL.call("pick_images", &Pick { options, limit })
}

/// Opens the camera; `None` if the user cancels.
pub fn take_photo(options: Options) -> Call<Option<Image>> {
    CHANNEL.call("take_photo", &options)
}
