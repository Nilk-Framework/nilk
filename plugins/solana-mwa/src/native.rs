//! [`NativeBackend`]: the [`MwaBackend`] over the `nilk.solana_mwa`
//! plugin channel (Kotlin on Android, an `unsupported` stub on iOS).

use nilk::plugin::{Call, Channel, PluginError};
use nilk_web3::wallet::BoxFuture;

use crate::backend::{Authorization, AuthorizeArgs, DeauthorizeArgs, MwaBackend, SignArgs, Signed};

/// The channel the native plugin answers.
pub const CHANNEL: Channel = Channel::new("nilk.solana_mwa");

/// The [`MwaBackend`] that calls the native plugin.
#[derive(Debug, Clone, Copy, Default)]
pub struct NativeBackend;

impl NativeBackend {
    /// The backend over the plugin channel.
    pub fn new() -> NativeBackend {
        NativeBackend
    }
}

/// Boxes a call made now, so calls reach native code in the order they
/// are made.
fn boxed<R: Send + 'static>(call: Call<R>) -> BoxFuture<'static, Result<R, PluginError>> {
    Box::pin(call)
}

impl MwaBackend for NativeBackend {
    fn available(&self) -> BoxFuture<'_, Result<bool, PluginError>> {
        boxed(CHANNEL.call("available", &()))
    }

    fn authorize(&self, args: AuthorizeArgs) -> BoxFuture<'_, Result<Authorization, PluginError>> {
        boxed(CHANNEL.call("authorize", &args))
    }

    fn deauthorize(&self, args: DeauthorizeArgs) -> BoxFuture<'_, Result<(), PluginError>> {
        boxed(CHANNEL.call("deauthorize", &args))
    }

    fn sign_transactions(&self, args: SignArgs) -> BoxFuture<'_, Result<Signed, PluginError>> {
        boxed(CHANNEL.call("sign_transactions", &args))
    }

    fn sign_and_send_transactions(
        &self,
        args: SignArgs,
    ) -> BoxFuture<'_, Result<Signed, PluginError>> {
        boxed(CHANNEL.call("sign_and_send_transactions", &args))
    }

    fn sign_messages(&self, args: SignArgs) -> BoxFuture<'_, Result<Signed, PluginError>> {
        boxed(CHANNEL.call("sign_messages", &args))
    }
}
