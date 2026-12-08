//! Check and request runtime permissions.
//!
//! ```ignore
//! use nilk_permissions::{Permission, Status};
//!
//! if nilk_permissions::request(Permission::Camera).await?.is_granted() {
//!     // ..
//! }
//! ```
//!
//! The app declares each permission it uses in `Nilk.toml`; a permission
//! that isn't declared fails with [`NOT_DECLARED`]:
//!
//! ```toml
//! [android]
//! permissions = ["android.permission.CAMERA"]
//!
//! [ios]
//! info = { NSCameraUsageDescription = "Scans receipts into your notes" }
//! ```
//!
//! | Permission | Android | iOS Info.plist |
//! |---|---|---|
//! | `Camera` | `CAMERA` | `NSCameraUsageDescription` |
//! | `Microphone` | `RECORD_AUDIO` | `NSMicrophoneUsageDescription` |
//! | `Photos` | `READ_MEDIA_IMAGES` (API 33+), `READ_EXTERNAL_STORAGE` (older) | `NSPhotoLibraryUsageDescription` |
//! | `Location` | `ACCESS_FINE_LOCATION` and/or `ACCESS_COARSE_LOCATION` | `NSLocationWhenInUseUsageDescription` |
//! | `Notifications` | `POST_NOTIFICATIONS` (API 33+; nothing before) | none |
//!
//! On iOS the code for each permission is only built when its purpose
//! string is in Info.plist: App Store review rejects apps that reference
//! those APIs without one.

use nilk::plugin::{Call, Channel};
use serde::{Deserialize, Serialize};

const CHANNEL: Channel = Channel::new("nilk.permissions");

/// The error code of a call for a permission the app doesn't declare (see
/// the crate docs).
pub const NOT_DECLARED: &str = "not_declared";

/// A permission the app can ask the user for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum Permission {
    Camera,
    Microphone,
    /// Reading the photo library. (Picking a photo with nilk-image-picker
    /// needs no permission.)
    Photos,
    /// The location while the app is in use.
    Location,
    /// Showing notifications.
    Notifications,
}

/// Where a permission stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    /// The app hasn't asked yet: [`request`] shows the system prompt.
    Undetermined,
    Granted,
    /// Granted in part: some photos only, or the approximate location.
    Limited,
    /// The user said no, but [`request`] can still show the prompt
    /// (Android).
    Denied,
    /// The user said no and the system won't ask again: only the app's
    /// settings ([`open_settings`]) can change it.
    Blocked,
    /// Not the user's choice: parental controls or a device policy (iOS).
    Restricted,
}

impl Status {
    /// [`Granted`](Status::Granted) or [`Limited`](Status::Limited).
    pub fn is_granted(self) -> bool {
        matches!(self, Status::Granted | Status::Limited)
    }
}

/// The status of `permission`, without asking the user.
pub fn check(permission: Permission) -> Call<Status> {
    CHANNEL.call("check", &permission)
}

/// Asks the user for `permission` if the system still lets the app ask,
/// and returns the status after. Already granted (or blocked): returns at
/// once, without a prompt.
pub fn request(permission: Permission) -> Call<Status> {
    CHANNEL.call("request", &permission)
}

/// Opens the app's page in the system settings, where the user can change
/// a [`Blocked`](Status::Blocked) permission. `false` if it couldn't.
pub fn open_settings() -> Call<bool> {
    CHANNEL.call("open_settings", &())
}
