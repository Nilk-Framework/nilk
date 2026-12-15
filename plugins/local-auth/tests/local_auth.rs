//! nilk-local-auth against a mock native side whose answers each test picks.

use nilk::plugin::PluginError;
use nilk::prelude::*;
use nilk_local_auth::{Biometric, Capabilities, Prompt};
use nilk_test::{MockPlatform, TestApp};
use serde::{Deserialize, Serialize};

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

/// What the native side gets for a prompt.
#[derive(Deserialize, Debug, PartialEq)]
struct Sent {
    title: String,
    subtitle: Option<String>,
    allow_device_credential: bool,
    cancel_label: Option<String>,
}

#[test]
fn capabilities_decode_what_the_device_reports() {
    let native = MockPlatform::install();
    /// The map the Kotlin and Swift sides answer with.
    #[derive(Serialize)]
    struct Reported {
        biometrics: Vec<&'static str>,
        enrolled: bool,
        device_credential: bool,
    }
    native.on("nilk.local_auth", "capabilities", |()| {
        Ok(Reported {
            biometrics: vec!["fingerprint", "face"],
            enrolled: true,
            device_credential: true,
        })
    });
    let caps = run(nilk_local_auth::capabilities()).unwrap();
    assert_eq!(
        caps,
        Capabilities {
            biometrics: vec![Biometric::Fingerprint, Biometric::Face],
            enrolled: true,
            device_credential: true,
        }
    );
}

#[test]
fn can_authenticate_falls_back_to_the_device_credential_only_when_allowed() {
    let pin_only = Capabilities {
        biometrics: vec![Biometric::Fingerprint],
        enrolled: false,
        device_credential: true,
    };
    assert!(!pin_only.can_authenticate(&Prompt::new("Unlock")));
    assert!(pin_only.can_authenticate(&Prompt::new("Unlock").allow_device_credential(true)));

    let nothing = Capabilities::default();
    assert!(!nothing.can_authenticate(&Prompt::new("Unlock").allow_device_credential(true)));
}

#[test]
fn the_prompt_is_sent_as_built() {
    let native = MockPlatform::install();
    native.on("nilk.local_auth", "authenticate", |_: Sent| Ok(()));
    let prompt = Prompt::new("Confirm transfer")
        .subtitle("Send ₦15,000 to Ada Okafor")
        .allow_device_credential(true)
        .cancel_label("Not now");
    run(nilk_local_auth::authenticate(prompt)).unwrap();
    assert_eq!(
        native.args::<Sent>("nilk.local_auth", "authenticate"),
        [Sent {
            title: "Confirm transfer".into(),
            subtitle: Some("Send ₦15,000 to Ada Okafor".into()),
            allow_device_credential: true,
            cancel_label: Some("Not now".into()),
        }]
    );
}

#[test]
fn biometrics_only_by_default() {
    let native = MockPlatform::install();
    native.on("nilk.local_auth", "authenticate", |_: Sent| Ok(()));
    run(nilk_local_auth::authenticate(Prompt::new("Unlock"))).unwrap();
    let sent = native.args::<Sent>("nilk.local_auth", "authenticate");
    assert!(!sent[0].allow_device_credential);
    assert_eq!(sent[0].subtitle, None);
    assert_eq!(sent[0].cancel_label, None);
}

#[test]
fn failures_come_back_with_their_codes() {
    for code in [
        nilk_local_auth::CANCELLED,
        nilk_local_auth::NOT_ENROLLED,
        nilk_local_auth::UNAVAILABLE,
        nilk_local_auth::LOCKOUT,
        nilk_local_auth::LOCKOUT_PERMANENT,
        nilk_local_auth::FAILED,
        nilk_local_auth::BUSY,
    ] {
        let native = MockPlatform::install();
        // What the docs show: ignore the prompt, answer with the outcome.
        native.on(
            "nilk.local_auth",
            "authenticate",
            move |_: serde::de::IgnoredAny| Err::<(), _>(PluginError::new(code, "from the device")),
        );
        let err = run(nilk_local_auth::authenticate(Prompt::new("Unlock"))).unwrap_err();
        assert!(err.is(code), "{err}");
    }
}

/// The pattern the docs show: a screen that hides the balance until the
/// user gets through, and stays locked if they cancel.
#[test]
fn an_app_can_gate_a_screen_on_it() {
    #[component]
    fn Balance() -> Widget {
        let unlocked = use_signal(|| false);
        let note = use_signal(String::new);
        let unlock = move |_| {
            let prompt = Prompt::new("Show balance").allow_device_credential(true);
            spawn_then(nilk_local_auth::authenticate(prompt), move |r| match r {
                Ok(()) => unlocked.set(true),
                Err(e) if e.is(nilk_local_auth::CANCELLED) => {}
                Err(e) => note.set(e.code),
            });
        };
        if unlocked() {
            ui! { Text("₦248,500.00") }
        } else {
            ui! {
                Column(children: [
                    Button(label: "Unlock", on_pressed: unlock),
                    Text(note()),
                ])
            }
        }
    }

    // The user cancels: still locked, no error shown.
    let native = MockPlatform::install();
    native.on("nilk.local_auth", "authenticate", |_: Sent| {
        Err::<(), _>(PluginError::new(nilk_local_auth::CANCELLED, "user"))
    });
    let mut app = TestApp::with(|| ui! { Balance() });
    app.press_button("Unlock");
    app.settle();
    assert!(!app.tree().contains("₦248,500.00"));

    // Locked out: the code shows.
    native.on("nilk.local_auth", "authenticate", |_: Sent| {
        Err::<(), _>(PluginError::new(nilk_local_auth::LOCKOUT, "too many tries"))
    });
    app.press_button("Unlock");
    app.settle();
    assert!(app.tree().contains("lockout"));

    // Through: the balance shows.
    native.on("nilk.local_auth", "authenticate", |_: Sent| Ok(()));
    app.press_button("Unlock");
    app.settle();
    assert!(app.tree().contains("₦248,500.00"));
}

// Protected values.

#[derive(Deserialize)]
struct SetProtected {
    key: String,
    value: nilk::plugin::Bytes,
    prompt: Sent,
}

#[derive(Deserialize)]
struct GetProtected {
    key: String,
    prompt: Sent,
}

type Vault =
    std::sync::Arc<std::sync::Mutex<std::collections::BTreeMap<String, nilk::plugin::Bytes>>>;

/// A mock of the Keystore / Keychain side: the prompt always succeeds,
/// and values are kept in a map.
fn mock_vault() -> (MockPlatform, Vault) {
    let native = MockPlatform::install();
    let vault: Vault = Default::default();
    let v = vault.clone();
    native.on(
        "nilk.local_auth",
        "set_protected",
        move |set: SetProtected| {
            assert!(!set.prompt.title.is_empty());
            v.lock().unwrap().insert(set.key, set.value);
            Ok(())
        },
    );
    let v = vault.clone();
    native.on(
        "nilk.local_auth",
        "get_protected",
        move |get: GetProtected| {
            assert!(!get.prompt.title.is_empty());
            Ok(v.lock().unwrap().get(&get.key).cloned())
        },
    );
    let v = vault.clone();
    native.on("nilk.local_auth", "remove_protected", move |key: String| {
        v.lock().unwrap().remove(&key);
        Ok(())
    });
    (native, vault)
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
struct WalletKey {
    seed: Vec<u8>,
    label: String,
}

#[test]
fn protected_values_round_trip() {
    let (_native, vault) = mock_vault();
    let key = WalletKey {
        seed: vec![7; 32],
        label: "main".into(),
    };
    let name = String::from("wallet"); // not 'static: the future owns what it needs
    run(nilk_local_auth::set_protected(
        &name,
        &key,
        Prompt::new("Turn on biometric unlock"),
    ))
    .unwrap();
    // Stored as one byte string, under its name.
    assert!(vault.lock().unwrap().contains_key("wallet"));
    let back: Option<WalletKey> = run(nilk_local_auth::get_protected(
        "wallet",
        Prompt::new("Unlock your wallet"),
    ))
    .unwrap();
    assert_eq!(back, Some(key));

    run(nilk_local_auth::remove_protected("wallet")).unwrap();
    let gone: Option<WalletKey> = run(nilk_local_auth::get_protected(
        "wallet",
        Prompt::new("Unlock your wallet"),
    ))
    .unwrap();
    assert_eq!(gone, None);
}

#[test]
fn set_protected_sends_the_prompt_it_was_given() {
    let native = MockPlatform::install();
    native.on("nilk.local_auth", "set_protected", |_: SetProtected| Ok(()));
    let prompt = Prompt::new("Turn on biometric unlock")
        .allow_device_credential(true)
        .cancel_label("Not now");
    run(nilk_local_auth::set_protected("pin", &1234u32, prompt)).unwrap();
    let sent = native.args::<SetProtected>("nilk.local_auth", "set_protected");
    assert_eq!(sent[0].key, "pin");
    assert!(sent[0].prompt.allow_device_credential);
    assert_eq!(sent[0].prompt.cancel_label.as_deref(), Some("Not now"));
}

#[test]
fn a_value_of_another_type_fails_to_decode() {
    let (_native, _vault) = mock_vault();
    run(nilk_local_auth::set_protected(
        "pin",
        &"not a number",
        Prompt::new("Save"),
    ))
    .unwrap();
    let err = run(nilk_local_auth::get_protected::<u32>(
        "pin",
        Prompt::new("Read"),
    ))
    .unwrap_err();
    assert!(err.is(PluginError::DECODE), "{err}");
}

#[test]
fn a_value_that_does_not_encode_fails_without_calling_the_device() {
    struct Bad;
    impl Serialize for Bad {
        fn serialize<S: serde::Serializer>(&self, _: S) -> Result<S::Ok, S::Error> {
            Err(serde::ser::Error::custom("no"))
        }
    }
    let native = MockPlatform::install();
    let err = run(nilk_local_auth::set_protected(
        "x",
        &Bad,
        Prompt::new("Save"),
    ))
    .unwrap_err();
    assert!(err.is(PluginError::ENCODE), "{err}");
    assert!(native.calls().is_empty());
}

#[test]
fn changed_biometrics_come_back_as_invalidated() {
    let native = MockPlatform::install();
    native.on(
        "nilk.local_auth",
        "get_protected",
        |_: serde::de::IgnoredAny| {
            Err::<Option<nilk::plugin::Bytes>, _>(PluginError::new(
                nilk_local_auth::INVALIDATED,
                "biometrics changed since the value was stored",
            ))
        },
    );
    let err = run(nilk_local_auth::get_protected::<String>(
        "token",
        Prompt::new("Sign in"),
    ))
    .unwrap_err();
    assert!(err.is(nilk_local_auth::INVALIDATED), "{err}");
}
