# nilk-image-picker

Pick photos from the library or take one with the camera, from
[Nilk](https://nilk.dev) apps. Images come back as upright JPEGs, scaled
down if asked.

```rust
use nilk_image_picker::Options;

let options = Options::new().max_size(1600, 1600);
if let Some(image) = nilk_image_picker::pick_image(options).await? {
    // image.bytes, image.width, image.height
}
```

Picking from the library needs no permission. Taking a photo on iOS needs
`NSCameraUsageDescription`:

```toml
[ios]
info = { NSCameraUsageDescription = "Adds photos to your notes" }
```
