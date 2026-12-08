//! The demo screen against a mock native side (http is not mocked; it isn't
//! pressed here).

use nilk_plugins_demo::App;
use nilk_test::{MockPlatform, TestApp};
use serde::Serialize;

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

    let mut app = TestApp::new(App::new());
    app.settle();
    let tree = app.tree();
    assert!(tree.contains("Device: Xiaomi Redmi, android 14"), "{tree}");
    assert!(tree.contains("Launches: 1"), "{tree}");

    app.press_button("Paste");
    app.press_button("Heavy");
    app.press_button("Open nilk.dev");
    app.settle();
    let tree = app.tree();
    assert!(tree.contains("Clipboard: hi"), "{tree}");
    assert!(tree.contains("Link: opened"), "{tree}");
    assert_eq!(native.args::<String>("nilk.haptics", "impact"), ["heavy"]);
}
