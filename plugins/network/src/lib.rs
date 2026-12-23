//! Whether the device is online, and over what, as it changes.
//!
//! ```ignore
//! #[component]
//! fn Banner() -> Widget {
//!     if nilk_network::use_online() {
//!         ui! { Spacer() }
//!     } else {
//!         ui! { Text("You're offline. Changes will be sent when you reconnect.") }
//!     }
//! }
//! ```
//!
//! "Online" means the system has a network that offers internet access:
//! Android's default network has `NET_CAPABILITY_INTERNET`, iOS's
//! `NWPathMonitor` path is `satisfied`. It doesn't promise that a server
//! answers. Wi-Fi behind a captive portal counts as online, so a request
//! can still fail: handle errors as usual. Until the system answers, and
//! in tests without a mock, the status is [`NetworkStatus::UNKNOWN`],
//! which counts as online, so nothing waits for an answer that may not
//! come.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use nilk::plugin::{Call, Channel};
use nilk::{Signal, TaskHandle, spawn_then, use_hook};
use serde::{Deserialize, Serialize};

const CHANNEL: Channel = Channel::new("nilk.network");

/// What carries the device's internet traffic.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Connection {
    Wifi,
    Cellular,
    Ethernet,
    /// A VPN without a known underlying network, Bluetooth tethering, ..
    Other,
    /// No network: offline.
    None,
    /// Not known yet (or no native side, as in tests).
    #[default]
    Unknown,
}

/// The device's network, as the system sees it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct NetworkStatus {
    /// Whether a network offers internet access.
    pub online: bool,
    pub connection: Connection,
    /// Whether data may cost the user or is limited: a cellular network,
    /// a hotspot, or a network the user marked metered (Android) or put
    /// in Low Data Mode (iOS). Hold off large downloads on it.
    pub metered: bool,
}

impl NetworkStatus {
    /// The status before the system has answered: online, over an unknown
    /// connection.
    pub const UNKNOWN: NetworkStatus = NetworkStatus {
        online: true,
        connection: Connection::Unknown,
        metered: false,
    };
}

impl Default for NetworkStatus {
    fn default() -> Self {
        NetworkStatus::UNKNOWN
    }
}

/// The network status now.
pub fn status() -> Call<NetworkStatus> {
    CHANNEL.call("get", &())
}

/// A listener's callback, and whether a change has reached it yet.
struct Listener<F> {
    f: RefCell<F>,
    heard: Cell<bool>,
}

/// Calls `f` on the UI thread with the network status: soon after it
/// starts, then each time it changes. It runs until the returned task is
/// cancelled; started while a component renders (in `use_hook`, say) or
/// from its effects, it stops when the component unmounts.
///
/// The system is only watched while something listens.
pub fn listen(f: impl FnMut(NetworkStatus) + 'static) -> TaskHandle {
    let listener = Rc::new(Listener {
        f: RefCell::new(f),
        heard: Cell::new(false),
    });
    let weak = Rc::downgrade(&listener);
    let handle = CHANNEL.listen("change", move |s: NetworkStatus| {
        listener.heard.set(true);
        (listener.f.borrow_mut())(s);
    });
    // The first listener gets the status from the native side as it
    // starts watching; later ones ask. An answer that comes after a
    // change, or after the listener stopped, is out of date.
    spawn_then(status(), move |answer| {
        if let (Some(l), Ok(s)) = (weak.upgrade(), answer)
            && !l.heard.replace(true)
        {
            (l.f.borrow_mut())(s);
        }
    });
    handle
}

/// The network status, kept up to date: the component re-renders when it
/// changes. [`NetworkStatus::UNKNOWN`] until the system answers.
pub fn use_network() -> NetworkStatus {
    let status = use_hook(|| {
        let status = Signal::new(NetworkStatus::UNKNOWN);
        listen(move |s| {
            if status.peek() != s {
                status.set(s);
            }
        });
        status
    });
    status.get()
}

/// Whether the device is online ([`NetworkStatus::online`]), kept up to
/// date: the component re-renders when it changes.
pub fn use_online() -> bool {
    use_network().online
}
