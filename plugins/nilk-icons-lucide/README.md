# nilk-icons-lucide

[Lucide](https://lucide.dev) icon pack for [Nilk](https://nilk.dev) apps (ISC licence).

```rust
// In your app's init / main:
nilk_icons_lucide::init();

// In any component:
use nilk_core::{Color, Icon};
let icon = Icon::new().name("home").size(24).color(Color(0xFF_1A1A1A));
```

Provides 80+ common icons via the [`Icon`](https://docs.rs/nilk-core/latest/nilk_core/struct.Icon.html)
widget. `cargo nilk build` generates 1×/2×/3× PNGs from the bundled SVGs at build time.

Call [`init`] once at app startup to register the pack globally, then use
`Icon::new().name("<name>")` anywhere in the component tree.
