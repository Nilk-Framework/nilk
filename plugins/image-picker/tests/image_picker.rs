//! nilk-image-picker against a mock native side.

use nilk::plugin::{Bytes, PluginError};
use nilk_image_picker::{Image, Options};
use nilk_test::MockPlatform;
use serde::{Deserialize, Serialize};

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

/// What the native side gets.
#[derive(Deserialize, Debug, PartialEq)]
struct Args {
    max_width: Option<u32>,
    max_height: Option<u32>,
    quality: u8,
    limit: Option<u32>,
}

/// What the native side sends back.
#[derive(Serialize, Clone)]
struct NativeImage {
    bytes: Bytes,
    mime: &'static str,
    width: u32,
    height: u32,
}

/// A photo-sized payload: more than ciborium's 4 KiB scratch buffer.
fn jpeg_bytes() -> Vec<u8> {
    let mut b = vec![0xff, 0xd8];
    b.resize(100_000, 0x42);
    b.extend([0xff, 0xd9]);
    b
}

fn jpeg(width: u32, height: u32) -> NativeImage {
    NativeImage {
        bytes: Bytes(jpeg_bytes()),
        mime: "image/jpeg",
        width,
        height,
    }
}

#[test]
fn options_cross_as_plain_fields() {
    let native = MockPlatform::install();
    native.on("nilk.image_picker", "pick_image", |_: Args| {
        Ok(Some(jpeg(1600, 1200)))
    });
    native.on("nilk.image_picker", "pick_images", |_: Args| {
        Ok(vec![jpeg(10, 20), jpeg(30, 40)])
    });
    let image = run(nilk_image_picker::pick_image(
        Options::new().max_size(1600, 1600).quality(0),
    ))
    .unwrap()
    .unwrap();
    assert_eq!(
        image,
        Image {
            bytes: Bytes(jpeg_bytes()),
            mime: "image/jpeg".into(),
            width: 1600,
            height: 1200,
        }
    );
    let images = run(nilk_image_picker::pick_images(3, Options::new())).unwrap();
    assert_eq!(
        images
            .iter()
            .map(|i| (i.width, i.height))
            .collect::<Vec<_>>(),
        [(10, 20), (30, 40)]
    );
    assert_eq!(
        native.args::<Args>("nilk.image_picker", "pick_image"),
        [Args {
            max_width: Some(1600),
            max_height: Some(1600),
            quality: 1, // clamped
            limit: None,
        }]
    );
    assert_eq!(
        native.args::<Args>("nilk.image_picker", "pick_images"),
        [Args {
            max_width: None,
            max_height: None,
            quality: 90,
            limit: Some(3),
        }]
    );
}

#[test]
fn cancelling_is_none_or_empty() {
    let native = MockPlatform::install();
    native.on("nilk.image_picker", "take_photo", |_: Args| {
        Ok(None::<NativeImage>)
    });
    native.on("nilk.image_picker", "pick_images", |_: Args| {
        Ok(Vec::<NativeImage>::new())
    });
    assert_eq!(
        run(nilk_image_picker::take_photo(Options::new())).unwrap(),
        None
    );
    assert!(
        run(nilk_image_picker::pick_images(0, Options::new()))
            .unwrap()
            .is_empty()
    );
}

#[test]
fn no_camera() {
    let native = MockPlatform::install();
    native.on(
        "nilk.image_picker",
        "take_photo",
        |_: Args| -> Result<Option<NativeImage>, _> {
            Err(PluginError::new(
                nilk_image_picker::NO_CAMERA,
                "no camera app",
            ))
        },
    );
    let err = run(nilk_image_picker::take_photo(Options::new())).unwrap_err();
    assert!(err.is(nilk_image_picker::NO_CAMERA), "{err}");
}
