# nilk-haptics

Haptic feedback for [Nilk](https://nilk.dev) apps.

```rust
Button(label: "Save", on_pressed: move |_| {
    nilk_haptics::impact(Impact::Medium);
    save();
})
```
