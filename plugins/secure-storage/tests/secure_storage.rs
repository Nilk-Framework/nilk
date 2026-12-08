//! nilk-secure-storage against a mock native side that keeps values in a map.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use nilk::plugin::{Bytes, PluginError};
use nilk::prelude::*;
use nilk_test::{MockPlatform, TestApp};
use serde::{Deserialize, Serialize};

#[derive(Deserialize)]
struct Set {
    key: String,
    value: Bytes,
}

/// A mock of the Keystore-encrypted store / the Keychain.
fn mock_store() -> (MockPlatform, Arc<Mutex<BTreeMap<String, Bytes>>>) {
    let native = MockPlatform::install();
    let store = Arc::new(Mutex::new(BTreeMap::new()));
    let s = store.clone();
    native.on("nilk.secure_storage", "get", move |key: String| {
        Ok(s.lock().unwrap().get(&key).cloned())
    });
    let s = store.clone();
    native.on("nilk.secure_storage", "set", move |set: Set| {
        s.lock().unwrap().insert(set.key, set.value);
        Ok(())
    });
    let s = store.clone();
    native.on("nilk.secure_storage", "remove", move |key: String| {
        s.lock().unwrap().remove(&key);
        Ok(())
    });
    let s = store.clone();
    native.on("nilk.secure_storage", "keys", move |()| {
        Ok(s.lock().unwrap().keys().cloned().collect::<Vec<_>>())
    });
    let s = store.clone();
    native.on("nilk.secure_storage", "clear", move |()| {
        s.lock().unwrap().clear();
        Ok(())
    });
    (native, store)
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
struct Settings {
    theme: String,
    font_size: u32,
}

/// Runs `future` in a task of a test app and returns its output.
fn run<T: Send + 'static>(future: impl std::future::Future<Output = T> + Send + 'static) -> T {
    let out = std::rc::Rc::new(std::cell::RefCell::new(None));
    let o = out.clone();
    let future = std::cell::Cell::new(Some(future));
    let mut app = TestApp::with(move || {
        let o = o.clone();
        if let Some(f) = future.take() {
            use_hook(move || spawn_then(f, move |v| *o.borrow_mut() = Some(v)));
        }
        ui! { Text("x") }
    });
    app.settle();
    drop(app);
    out.borrow_mut().take().expect("the task finished")
}

#[test]
fn values_round_trip_through_the_native_store() {
    let (_native, store) = mock_store();
    let key = String::from("settings"); // not 'static: the future owns what it needs
    let settings = Settings {
        theme: "dark".into(),
        font_size: 18,
    };
    run(nilk_secure_storage::set(&key, &settings)).unwrap();
    // Stored as one byte string.
    assert!(store.lock().unwrap().contains_key("settings"));
    let back: Option<Settings> = run(nilk_secure_storage::get(&key)).unwrap();
    assert_eq!(back, Some(settings));
    let missing: Option<Settings> = run(nilk_secure_storage::get("nope")).unwrap();
    assert_eq!(missing, None);
}

#[test]
fn keys_remove_and_clear() {
    let (_native, _store) = mock_store();
    run(nilk_secure_storage::set("a", &1)).unwrap();
    run(nilk_secure_storage::set("b", &2)).unwrap();
    assert_eq!(run(nilk_secure_storage::keys()).unwrap(), ["a", "b"]);
    run(nilk_secure_storage::remove("a")).unwrap();
    assert_eq!(run(nilk_secure_storage::keys()).unwrap(), ["b"]);
    run(nilk_secure_storage::clear()).unwrap();
    assert!(run(nilk_secure_storage::keys()).unwrap().is_empty());
}

#[test]
fn a_value_of_another_type_fails_to_decode() {
    let (_native, _store) = mock_store();
    run(nilk_secure_storage::set("n", &"text")).unwrap();
    let err: PluginError = run(nilk_secure_storage::get::<u32>("n")).unwrap_err();
    assert!(err.is(PluginError::DECODE), "{err}");
}

#[test]
fn a_secret_goes_to_its_own_channel_as_bytes() {
    let (native, store) = mock_store();
    run(nilk_secure_storage::set("token", &"s3cret")).unwrap();
    assert_eq!(native.calls(), ["nilk.secure_storage.set"]);
    // CBOR text "s3cret": a 6-byte string.
    assert_eq!(store.lock().unwrap()["token"].0, b"\x66s3cret");
}

#[test]
fn native_errors_come_back() {
    let native = MockPlatform::install();
    native.on("nilk.secure_storage", "set", |_: Set| -> Result<(), _> {
        Err(PluginError::new("keychain", "errSecInteractionNotAllowed"))
    });
    let err = run(nilk_secure_storage::set("token", &"x")).unwrap_err();
    assert!(err.is("keychain"), "{err}");
}
