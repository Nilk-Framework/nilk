# nilk-permissions

Check and request runtime permissions from [Nilk](https://nilk.dev) apps:
the camera, the microphone, photos, location and notifications.

```rust
use nilk_permissions::Permission;

let status = nilk_permissions::request(Permission::Camera).await?;
if status.is_granted() {
    // ..
}
```

The app declares the permissions it uses in `Nilk.toml`:

```toml
[android]
permissions = ["android.permission.CAMERA"]

[ios]
info = { NSCameraUsageDescription = "Scans receipts into your notes" }
```

See the crate docs for each permission's Android name and iOS key.
