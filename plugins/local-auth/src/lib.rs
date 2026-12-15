//! Local authentication: check that the person holding the phone is its
//! owner, with a fingerprint, their face, or the device PIN, pattern or
//! passcode.
//!
//! ```ignore
//! use nilk_local_auth::Prompt;
//!
//! let prompt = Prompt::new("Confirm transfer")
//!     .subtitle("Send ₦15,000 to Ada Okafor")
//!     .allow_device_credential(true);
//! match nilk_local_auth::authenticate(prompt).await {
//!     Ok(()) => send(),
//!     Err(e) if e.is(nilk_local_auth::CANCELLED) => {}
//!     Err(e) => show_error(e),
//! }
//! ```
//!
//! [`capabilities`] tells what the device can do without prompting, so an
//! app can hide a "Unlock with Face ID" switch on a phone without it.
//!
//! On Android this is the system's biometric prompt (Android 9 and up),
//! with *strong* (class 3) biometrics only: face unlock that only uses the
//! front camera doesn't count. Before Android 9, and where there are no
//! strong biometrics, only the device credential is offered (when allowed).
//! On iOS it is Face ID, Touch ID or Optic ID, and the app needs
//! `NSFaceIDUsageDescription` in its Info.plist: this plugin adds a
//! generic one, and the app's own (`[ios] info` in `Nilk.toml`) wins.
//!
//! A successful [`authenticate`] only tells the app that it happened: it
//! doesn't unlock anything by itself. Use it to gate the UI. To protect a
//! secret, store it with [`set_protected`]: it is encrypted with a key the
//! system only lets the app use right after the user gets through the
//! prompt, so a modified app can't skip the check.
//!
//! ```ignore
//! let prompt = Prompt::new("Turn on biometric unlock");
//! nilk_local_auth::set_protected("wallet_key", &key, prompt).await?;
//! // later
//! let key: Option<Vec<u8>> =
//!     nilk_local_auth::get_protected("wallet_key", Prompt::new("Unlock your wallet")).await?;
//! ```

use std::future::Future;

use nilk::plugin::{Bytes, Call, Channel, PluginError, decode, encode};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

const CHANNEL: Channel = Channel::new("nilk.local_auth");

/// The user dismissed the prompt, or the system did (another app came to
/// the front, the screen locked).
pub const CANCELLED: &str = PluginError::CANCELLED;
/// The device can do it, but nothing is set up: no fingerprint or face is
/// enrolled, or (with [`Prompt::allow_device_credential`]) no PIN either.
pub const NOT_ENROLLED: &str = "not_enrolled";
/// The device has no way to authenticate the user (no biometric hardware
/// and no device credential allowed), or it can't be used now.
pub const UNAVAILABLE: &str = "unavailable";
/// Too many failed attempts: biometrics are off for a while. The device
/// credential may still work.
pub const LOCKOUT: &str = "lockout";
/// Too many failed attempts: biometrics are off until the user unlocks the
/// device with their PIN, pattern or password (Android only).
pub const LOCKOUT_PERMANENT: &str = "lockout_permanent";
/// The user didn't get through: the attempt ended without a match.
pub const FAILED: &str = "failed";
/// Another prompt is already showing.
pub const BUSY: &str = "busy";
/// The protected value can't be read any more: a fingerprint or face was
/// added or removed since it was stored (or, on Android, the lock screen
/// was turned off). The value is deleted; ask the user to set it up again.
pub const INVALIDATED: &str = "invalidated";

/// A kind of biometric sensor.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Biometric {
    /// A fingerprint sensor (Touch ID on iOS).
    Fingerprint,
    /// Face recognition (Face ID on iOS).
    Face,
    /// An iris scanner (Optic ID on iOS).
    Iris,
}

/// What the device can do. Asking for it shows nothing to the user.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
pub struct Capabilities {
    /// The biometric sensors the device has, enrolled or not. On iOS, at
    /// most one.
    pub biometrics: Vec<Biometric>,
    /// Whether a biometric is enrolled and can be used now: [`authenticate`]
    /// without the device credential can succeed.
    pub enrolled: bool,
    /// Whether a PIN, pattern, password or passcode is set, so
    /// [`Prompt::allow_device_credential`] has something to fall back to.
    pub device_credential: bool,
}

impl Capabilities {
    /// Whether [`authenticate`] can succeed with `prompt`'s settings.
    pub fn can_authenticate(&self, prompt: &Prompt) -> bool {
        self.enrolled || (prompt.allow_device_credential && self.device_credential)
    }
}

/// What the prompt says, and what it accepts.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Prompt {
    title: String,
    subtitle: Option<String>,
    allow_device_credential: bool,
    cancel_label: Option<String>,
}

impl Prompt {
    /// A prompt for biometrics only, titled `title`.
    ///
    /// On iOS the system shows its own title ("Face ID"), and `title` is the
    /// reason shown under it, unless a [`subtitle`](Prompt::subtitle) is set.
    pub fn new(title: impl Into<String>) -> Self {
        Prompt {
            title: title.into(),
            subtitle: None,
            allow_device_credential: false,
            cancel_label: None,
        }
    }

    /// A line under the title saying what the user is confirming. On iOS
    /// it is the reason shown in the Touch ID prompt, and when Face ID
    /// falls back to the passcode.
    pub fn subtitle(mut self, subtitle: impl Into<String>) -> Self {
        self.subtitle = Some(subtitle.into());
        self
    }

    /// Lets the user use their PIN, pattern, password or passcode instead
    /// of a biometric (off by default). On phones without enrolled
    /// biometrics, it's the only way through.
    pub fn allow_device_credential(mut self, allow: bool) -> Self {
        self.allow_device_credential = allow;
        self
    }

    /// The cancel button's label ("Cancel" by default). On Android, with
    /// the device credential allowed, the system shows its own button.
    pub fn cancel_label(mut self, label: impl Into<String>) -> Self {
        self.cancel_label = Some(label.into());
        self
    }
}

/// What the device can do, without prompting.
pub fn capabilities() -> impl Future<Output = Result<Capabilities, PluginError>> + Send + 'static {
    CHANNEL.call::<_, Capabilities>("capabilities", &())
}

/// Shows the system prompt, and succeeds once the user is through.
///
/// Fails with [`CANCELLED`], [`NOT_ENROLLED`], [`UNAVAILABLE`],
/// [`LOCKOUT`], [`LOCKOUT_PERMANENT`], [`FAILED`] or [`BUSY`]. A wrong
/// finger or face doesn't end it: the prompt lets the user try again,
/// until the system gives up.
pub fn authenticate(
    prompt: Prompt,
) -> impl Future<Output = Result<(), PluginError>> + Send + 'static {
    CHANNEL.call::<_, ()>("authenticate", &prompt)
}

#[derive(Serialize)]
struct SetProtected<'a> {
    key: &'a str,
    value: Bytes,
    prompt: &'a Prompt,
}

#[derive(Serialize)]
struct GetProtected<'a> {
    key: &'a str,
    prompt: &'a Prompt,
}

/// Stores `value` under `key`, encrypted with a key that only unlocks
/// after the user gets through a prompt. It replaces what was there, and
/// shows `prompt` first: the user confirms with a strong biometric (or,
/// with [`Prompt::allow_device_credential`], their device credential).
///
/// What the prompt accepts is fixed now, for every later
/// [`get_protected`] of this value. The value only lives on this device:
/// it isn't backed up, and it is gone ([`INVALIDATED`]) if the user adds
/// or removes a fingerprint or face.
///
/// Needs an enrolled biometric ([`NOT_ENROLLED`] otherwise). On Android it
/// needs Android 9, and Android 11 for the device credential
/// ([`UNAVAILABLE`] otherwise).
pub fn set_protected<T>(
    key: &str,
    value: &T,
    prompt: Prompt,
) -> impl Future<Output = Result<(), PluginError>> + Send + 'static
where
    T: Serialize + ?Sized,
{
    let call: Result<Call<()>, PluginError> = encode(value).map(|bytes| {
        CHANNEL.call(
            "set_protected",
            &SetProtected {
                key,
                value: Bytes(bytes),
                prompt: &prompt,
            },
        )
    });
    async move { call?.await }
}

/// The value stored under `key` with [`set_protected`], or `None`, after
/// the user gets through `prompt`. Without a value it shows no prompt.
///
/// The prompt's [`allow_device_credential`](Prompt::allow_device_credential)
/// is ignored: the value accepts what it was stored with. Fails with
/// [`INVALIDATED`] (and the value is deleted) if the user changed their
/// biometrics since, with code `decode` if it isn't a `T`, and otherwise
/// as [`authenticate`] does.
pub fn get_protected<T>(
    key: &str,
    prompt: Prompt,
) -> impl Future<Output = Result<Option<T>, PluginError>> + Send + 'static
where
    T: DeserializeOwned + Send + 'static,
{
    let call = CHANNEL.call::<_, Option<Bytes>>(
        "get_protected",
        &GetProtected {
            key,
            prompt: &prompt,
        },
    );
    async move {
        match call.await? {
            Some(bytes) => decode(&bytes.0).map(Some),
            None => Ok(None),
        }
    }
}

/// Removes the value stored under `key` with [`set_protected`], and its
/// key, without a prompt.
pub fn remove_protected(key: &str) -> Call<()> {
    CHANNEL.call("remove_protected", key)
}
