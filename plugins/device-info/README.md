# nilk-device-info

The device's model, maker and operating system, for [Nilk](https://nilk.dev) apps.

```rust
let info = nilk_device_info::get().await?;
println!("{} {} on {} {}", info.manufacturer, info.model, info.os, info.os_version);
```
