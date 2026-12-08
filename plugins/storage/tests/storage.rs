//! nilk-storage against a mock native side that keeps values in a map.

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

/// A mock of SharedPreferences / UserDefaults.
fn mock_store() -> (MockPlatform, Arc<Mutex<BTreeMap<String, Bytes>>>) {
    let native = MockPlatform::install();
    let store = Arc::new(Mutex::new(BTreeMap::new()));
    let s = store.clone();
    native.on("nilk.storage", "get", move |key: String| {
        Ok(s.lock().unwrap().get(&key).cloned())
    });
    let s = store.clone();
    native.on("nilk.storage", "set", move |set: Set| {
        s.lock().unwrap().insert(set.key, set.value);
        Ok(())
    });
    let s = store.clone();
    native.on("nilk.storage", "remove", move |key: String| {
        s.lock().unwrap().remove(&key);
        Ok(())
    });
    let s = store.clone();
    native.on("nilk.storage", "keys", move |()| {
        Ok(s.lock().unwrap().keys().cloned().collect::<Vec<_>>())
    });
    let s = store.clone();
    native.on("nilk.storage", "clear", move |()| {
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
    run(nilk_storage::set(&key, &settings)).unwrap();
    // Stored as one byte string.
    assert!(store.lock().unwrap().contains_key("settings"));
    let back: Option<Settings> = run(nilk_storage::get(&key)).unwrap();
    assert_eq!(back, Some(settings));
    let missing: Option<Settings> = run(nilk_storage::get("nope")).unwrap();
    assert_eq!(missing, None);
}

#[test]
fn keys_remove_and_clear() {
    let (_native, _store) = mock_store();
    run(nilk_storage::set("a", &1)).unwrap();
    run(nilk_storage::set("b", &2)).unwrap();
    assert_eq!(run(nilk_storage::keys()).unwrap(), ["a", "b"]);
    run(nilk_storage::remove("a")).unwrap();
    assert_eq!(run(nilk_storage::keys()).unwrap(), ["b"]);
    run(nilk_storage::clear()).unwrap();
    assert!(run(nilk_storage::keys()).unwrap().is_empty());
}

#[test]
fn a_value_of_another_type_fails_to_decode() {
    let (_native, _store) = mock_store();
    run(nilk_storage::set("n", &"text")).unwrap();
    let err: PluginError = run(nilk_storage::get::<u32>("n")).unwrap_err();
    assert!(err.is(PluginError::DECODE), "{err}");
}
