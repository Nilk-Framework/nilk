//! nilk-device-info against a mock native side.

use nilk_device_info::DeviceInfo;
use nilk_test::MockPlatform;
use serde::Serialize;

/// Runs `future` in a task of a test app and returns its output.
fn run<T: Send + 'static>(future: impl std::future::Future<Output = T> + Send + 'static) -> T {
    let out = std::rc::Rc::new(std::cell::RefCell::new(None));
    let o = out.clone();
    let future = std::cell::Cell::new(Some(future));
    let mut app = nilk_test::TestApp::with(move || {
        let o = o.clone();
        if let Some(f) = future.take() {
            nilk::use_hook(move || nilk::spawn_then(f, move |v| *o.borrow_mut() = Some(v)));
        }
        nilk::Text::new("x").into()
    });
    app.settle();
    drop(app);
    out.borrow_mut().take().expect("the task finished")
}

/// What the Kotlin side sends: a map, with an integer API level.
#[derive(Serialize)]
struct AndroidReply {
    os: &'static str,
    os_version: &'static str,
    sdk_int: i64,
    model: &'static str,
    manufacturer: &'static str,
    is_physical_device: bool,
}

#[test]
fn decodes_what_android_sends() {
    let native = MockPlatform::install();
    native.on("nilk.device_info", "get", |()| {
        Ok(AndroidReply {
            os: "android",
            os_version: "14",
            sdk_int: 34,
            model: "23053RN02A",
            manufacturer: "Xiaomi",
            is_physical_device: true,
        })
    });
    let info = run(nilk_device_info::get()).unwrap();
    assert_eq!(
        info,
        DeviceInfo {
            os: "android".into(),
            os_version: "14".into(),
            sdk_int: Some(34),
            model: "23053RN02A".into(),
            manufacturer: "Xiaomi".into(),
            is_physical_device: true,
        }
    );
}

#[test]
fn ios_has_no_api_level() {
    let native = MockPlatform::install();
    native.on("nilk.device_info", "get", |()| {
        Ok(DeviceInfo {
            os: "ios".into(),
            os_version: "18.2".into(),
            sdk_int: None,
            model: "iPhone16,1".into(),
            manufacturer: "Apple".into(),
            is_physical_device: false,
        })
    });
    let info = run(nilk_device_info::get()).unwrap();
    assert_eq!(info.sdk_int, None);
    assert!(!info.is_physical_device);
}
