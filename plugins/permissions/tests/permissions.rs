//! nilk-permissions against a mock native side.

use nilk::plugin::PluginError;
use nilk_permissions::{Permission, Status};
use nilk_test::MockPlatform;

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

#[test]
fn permissions_and_statuses_cross_as_snake_case_strings() {
    let native = MockPlatform::install();
    native.on("nilk.permissions", "check", |p: String| {
        Ok(match p.as_str() {
            "camera" => "granted",
            "photos" => "limited",
            "location" => "blocked",
            "microphone" => "restricted",
            _ => "undetermined",
        }
        .to_string())
    });
    let check = |p| run(nilk_permissions::check(p)).unwrap();
    assert_eq!(check(Permission::Camera), Status::Granted);
    assert_eq!(check(Permission::Photos), Status::Limited);
    assert_eq!(check(Permission::Location), Status::Blocked);
    assert_eq!(check(Permission::Microphone), Status::Restricted);
    assert_eq!(check(Permission::Notifications), Status::Undetermined);
    assert_eq!(
        native.args::<String>("nilk.permissions", "check"),
        [
            "camera",
            "photos",
            "location",
            "microphone",
            "notifications"
        ]
    );
}

#[test]
fn request_returns_the_status_after_the_prompt() {
    let native = MockPlatform::install();
    let asked = std::sync::Arc::new(std::sync::Mutex::new(false));
    let a = asked.clone();
    native.on("nilk.permissions", "request", move |p: Permission| {
        let mut asked = a.lock().unwrap();
        let status = if *asked {
            Status::Blocked
        } else {
            Status::Denied
        };
        *asked = true;
        assert_eq!(p, Permission::Camera);
        Ok(status)
    });
    let first = run(nilk_permissions::request(Permission::Camera)).unwrap();
    assert_eq!(first, Status::Denied);
    assert!(!first.is_granted());
    let second = run(nilk_permissions::request(Permission::Camera)).unwrap();
    assert_eq!(second, Status::Blocked);
}

#[test]
fn is_granted() {
    assert!(Status::Granted.is_granted());
    assert!(Status::Limited.is_granted());
    for s in [
        Status::Undetermined,
        Status::Denied,
        Status::Blocked,
        Status::Restricted,
    ] {
        assert!(!s.is_granted(), "{s:?}");
    }
}

#[test]
fn undeclared_permissions_fail() {
    let native = MockPlatform::install();
    native.on(
        "nilk.permissions",
        "request",
        |_: Permission| -> Result<Status, _> {
            Err(PluginError::new(
                nilk_permissions::NOT_DECLARED,
                "add android.permission.CAMERA to [android] permissions in Nilk.toml",
            ))
        },
    );
    let err = run(nilk_permissions::request(Permission::Camera)).unwrap_err();
    assert!(err.is(nilk_permissions::NOT_DECLARED), "{err}");
}

#[test]
fn open_settings() {
    let native = MockPlatform::install();
    native.on("nilk.permissions", "open_settings", |()| Ok(true));
    assert!(run(nilk_permissions::open_settings()).unwrap());
    assert_eq!(native.calls(), ["nilk.permissions.open_settings"]);
}
