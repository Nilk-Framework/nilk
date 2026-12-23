//! The demo screen against a mock native side (http is not mocked; it isn't
//! pressed here).

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use nilk::plugin::Bytes;
use nilk_plugins_demo::App;
use nilk_test::{MockPlatform, TestApp};
use serde::{Deserialize, Serialize};

#[derive(Serialize)]
struct Device {
    os: &'static str,
    os_version: &'static str,
    sdk_int: u32,
    model: &'static str,
    manufacturer: &'static str,
    is_physical_device: bool,
}

#[test]
fn shows_what_the_plugins_answer() {
    let native = MockPlatform::install();
    native.on("nilk.device_info", "get", |()| {
        Ok(Device {
            os: "android",
            os_version: "14",
            sdk_int: 34,
            model: "Redmi",
            manufacturer: "Xiaomi",
            is_physical_device: true,
        })
    });
    native.on("nilk.storage", "get", |_: String| {
        Ok(None::<nilk::plugin::Bytes>)
    });
    native.on("nilk.storage", "set", |_: serde::de::IgnoredAny| Ok(()));
    native.on("nilk.clipboard", "get_text", |()| Ok(Some("hi")));
    native.on("nilk.haptics", "impact", |_: String| Ok(()));
    native.on("nilk.url_launcher", "launch", |_: String| Ok(true));
    native.on("nilk.permissions", "request", |_: String| Ok("limited"));
    native.on("nilk.network", "get", |()| {
        Ok(nilk_network::NetworkStatus {
            online: true,
            connection: nilk_network::Connection::Wifi,
            metered: false,
        })
    });

    let mut app = TestApp::new(App::new());
    app.settle();
    let tree = app.tree();
    assert!(tree.contains("Device: Xiaomi Redmi, android 14"), "{tree}");
    assert!(tree.contains("Launches: 1"), "{tree}");
    assert!(tree.contains("Network: online (Wifi)"), "{tree}");

    native.emit(
        "nilk.network",
        "change",
        &nilk_network::NetworkStatus {
            online: false,
            connection: nilk_network::Connection::None,
            metered: false,
        },
    );
    app.settle();
    assert!(app.tree().contains("Network: offline"), "{}", app.tree());

    app.press_button("Paste");
    app.press_button("Heavy");
    app.press_button("Open nilk.dev");
    app.press_button("Location");
    app.settle();
    let tree = app.tree();
    assert!(tree.contains("Clipboard: hi"), "{tree}");
    assert!(tree.contains("Link: opened"), "{tree}");
    assert!(tree.contains("Permissions: Location: Limited"), "{tree}");
    assert_eq!(
        native.args::<String>("nilk.permissions", "request"),
        ["location"]
    );
    assert_eq!(native.args::<String>("nilk.haptics", "impact"), ["heavy"]);
}

#[derive(Deserialize)]
struct Set {
    key: String,
    value: Bytes,
}

/// A store for `channel`'s get and set, kept in a map.
fn mock_store(native: &MockPlatform, channel: &'static str) -> Arc<Mutex<BTreeMap<String, Bytes>>> {
    let store = Arc::new(Mutex::new(BTreeMap::new()));
    let s = store.clone();
    native.on(channel, "get", move |key: String| {
        Ok(s.lock().unwrap().get(&key).cloned())
    });
    let s = store.clone();
    native.on(channel, "set", move |set: Set| {
        s.lock().unwrap().insert(set.key, set.value);
        Ok(())
    });
    store
}

#[test]
fn seals_a_note_with_a_key_kept_in_secure_storage() {
    let native = MockPlatform::install();
    let secure = mock_store(&native, "nilk.secure_storage");
    let plain = mock_store(&native, "nilk.storage");

    let mut app = TestApp::new(App::new());
    app.settle();
    app.press_button("Seal a note");
    app.settle();
    let tree = app.tree();
    // 12 bytes of plaintext, plus a 12-byte nonce and a 16-byte tag.
    assert!(
        tree.contains("Crypto: 12 → 40 bytes, opened (Meet at noon), SHA-256 614f2a16…"),
        "{tree}"
    );

    // The key went to secure storage, and only the sealed note to plain storage.
    let key = secure.lock().unwrap()["notes_key"].clone();
    let note = plain.lock().unwrap()["sealed_note"].clone();
    let key: Bytes = nilk::plugin::decode(&key.0).unwrap();
    let note: Bytes = nilk::plugin::decode(&note.0).unwrap();
    assert_eq!(key.0.len(), 32);
    assert_eq!(note.0.len(), 40);
    assert!(!note.0.windows(12).any(|w| w == b"Meet at noon"));

    // A second press reuses the stored key.
    app.press_button("Seal a note");
    app.settle();
    let again: Bytes = nilk::plugin::decode(&secure.lock().unwrap()["notes_key"].0).unwrap();
    assert_eq!(again.0, key.0);
}

#[test]
fn wont_make_a_new_key_over_a_note_it_cant_open() {
    let native = MockPlatform::install();
    let secure = mock_store(&native, "nilk.secure_storage");
    let _plain = mock_store(&native, "nilk.storage");

    let mut app = TestApp::new(App::new());
    app.settle();
    app.press_button("Seal a note");
    app.settle();
    // As after a backup restored onto a new device: the key is gone, the
    // sealed note is not.
    secure.lock().unwrap().clear();
    app.press_button("Seal a note");
    app.settle();
    let tree = app.tree();
    assert!(tree.contains("Crypto: error: the key is gone"), "{tree}");
    assert!(secure.lock().unwrap().is_empty(), "made a new key");
}
