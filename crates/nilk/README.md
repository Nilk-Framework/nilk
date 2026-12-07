# Nilk

A mobile UI framework written in Rust. Apps are written in Rust with a
Flutter-style widget API and render real native widgets: Android Views on
Android and UIKit on iOS. Website: <https://nilk.dev>

> **Early preview (0.0.x).** The API will change. The Android and iOS app
> shells (Gradle and Xcode projects and build scripts) are not published
> yet, so these crates can't build a phone app on their own. You can write
> components and test them on your machine with `nilk-test`.

```rust
use nilk::prelude::*;

#[component]
fn Counter(start: i32) -> Widget {
    let mut count = use_signal(|| start);
    ui! {
        Column(spacing: 12, children: [
            Text("Count: {count}"),
            Button(label: "+1", on_pressed: move |_| count += 1),
            if count() > 5 { Text("That's a lot of presses") },
        ])
    }
}
```

Every widget is also a plain builder, and `ui!` is a shorter way to write
the same calls:

```rust
Column::new()
    .spacing(12)
    .children(widgets![
        text!("Count: {count}"),
        Button::new().label("+1").on_pressed(move |_| count += 1),
    ])
```

Or, coming from React Native, `rsx!` with `View`, `TextInput`, `FlatList`
and `StyleSheet!`. All three styles emit the same native operations:

```rust
rsx! {
    <View style={styles.container}>
        <Text>"Count: {count}"</Text>
        <Button label="+1" on_press={move |_| count += 1} />
    </View>
}

StyleSheet! {
    styles {
        container: { gap: 12 },
    }
}
```

## What's in it

- Signals, components and hooks; only components that read a signal
  re-render, and a diff sends the native views just the changes.
- Flutter's layout rules (constraints down, sizes up) computed in Rust on
  Taffy. `Row`, `Column`, `Padding`, `Stack`, `Wrap`, `Expanded` and more.
- `Text`, `Button`, `GestureDetector`, `TextField`, `Image` (asset and
  network), `SingleChildScrollView` and a virtualized `ListView`.
- A mock backend (`nilk-test`) to tap, type and scroll in `cargo test`.

## Status

Android has been run on a device. The iOS backend compiles but has not been
run on an iPhone yet. Hot reload is next.

## Crates

| Crate | |
|---|---|
| `nilk` | The one to depend on: `use nilk::prelude::*;` |
| `nilk-core` | Runtime, widgets, layout and the `Backend` trait |
| `nilk-macros` / `nilk-syntax` | `ui!`, `rsx!`, `StyleSheet!`, `text!`, `widgets!`, `#[component]` |
| `nilk-test` | Mock backend for tests |
| `nilk-android` / `nilk-ios` | Platform backends |

## License

MIT or Apache-2.0, at your option.
