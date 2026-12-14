# What replaces `android.widget` in the Android backend

Decision record for [#173](https://github.com/Nilk-Framework/nilk/issues/173),
part of [#183](https://github.com/Nilk-Framework/nilk/issues/183).

**Status:** proposed. Sizes are measured; cold start on a device is still to
measure (see [Measurements](#measurements)).

## Decision

Nilk draws its Android widgets itself, as plain `android.view.View`s and
`ViewGroup`s, the way `NilkView` and `NilkDecoration` already work. It does
not move to Jetpack Compose and adds no AndroidX dependency.

These platform pieces stay, because they're the platform's own drawing,
text, input and scrolling support and aren't part of the `android.widget`
toolkit: `android.view`, `android.graphics` (including `RippleDrawable`),
`android.text` (`StaticLayout`, `BoringLayout`, spans), `android.view.inputmethod`,
`android.widget.OverScroller` and `android.widget.EdgeEffect`. The last two
live in the `android.widget` package but are helpers, not widgets: any
custom scroll container uses them, and Compose uses `EdgeEffect` too.

`TextField` is the one exception for now: it stays an `EditText` until a
separate spike shows that a View with its own `InputConnection` handles IMEs,
selection, autofill and passwords as well. If it doesn't, #183 keeps
`EditText` as an agreed exception.

## Why

### How the backend works today

- Rust owns the tree and the layout (Taffy). Kotlin applies command buffers
  (`NilkCommands.apply`), and `NilkView` places each child at the frame Rust
  computed. Android views do no layout of their own.
- The Nilk runtime runs on its own thread. Text is measured there with a
  `TextView` that is never attached to a window (`NilkView.measureText`).
  Controls are measured on the main thread after a buffer is applied
  (`NilkCommands.measureNodes`).
- The generated Gradle project has `android.useAndroidX=false` and no
  dependencies of its own. `NilkActivity` extends `android.app.Activity`.
- Apps use the framework theme `Theme.Material` (2014). The current Button
  looks like Material 1, not Material 3.

### Options

**1. Jetpack Compose.** Either one `ComposeView` per native node, or one
Compose root built from Rust's commands (a Compose `Applier` over Nilk's
nodes).

- Size: +1.1 MB of APK for a single Material 3 Button (below), about +50%
  on the arm64 download of a small app, before any other widget moves.
- Two layout systems. Taffy already decides every frame, and Compose would
  measure and lay out again inside each node. A single root avoids the
  per-node cost, but means rewriting `NilkView`, `NilkCommands` and
  `NilkNavigation` around Compose's node model.
- It needs AndroidX and `ComponentActivity`. In the spike, the switch broke
  `NilkActivity`: `onRequestPermissionsResult`, which the plugin host
  overrides, has a different signature there. Every app and plugin would
  get AndroidX turned on.
- Text measured on the runtime's thread would need Compose's `TextMeasurer`,
  which measures with Compose's text stack, not the one that draws in the
  native tree.
- For: Material 3 out of the box, maintained semantics and accessibility,
  and a maintained text field.

**2. Views Nilk draws itself.**

- Size: about zero (+1 KB of dex for Button). No new dependencies; works
  from API 24 as today.
- Fits the architecture: Rust already lays out, and `NilkView` and
  `NilkDecoration` already draw. A widget becomes a `View` with `onMeasure`
  and `onDraw`, and the existing measurement path keeps working.
- Text moves from `TextView` to `StaticLayout`, which is safe to use off the
  main thread (better than today's detached `TextView`). The existing spans
  (`RunSpan`, `WordSpaceSpan`, `DecorSpan`) are `android.text` spans and
  carry over.
- Nilk chooses its own look. It can follow Material 3 on Android instead of
  the 2014 framework theme.
- Costs: Nilk owns each widget's accessibility (`AccessibilityNodeInfo`),
  focus and key handling, and pressed/disabled states. #30 needs the
  accessibility work anyway. The text field is the big unknown, hence the
  exception above.

**3. Hybrid** (drawn Views plus Compose or Material Components where it is
hard). Adding Compose for even one widget brings most of its size and all of
its setup cost (AndroidX, `ComponentActivity`). Material Components for
Android is also built on Views, so it doesn't solve the original problem.

## Measurements

`spikes/android-widgets/run.sh` builds the counter example three ways from
the same Rust library, release with R8 (`minify`, the default):

| Variant | APK | `classes.dex` (deflated) |
|---|---:|---:|
| Control: `android.widget.Button` | 3,425,317 B | 55,521 B |
| Drawn: `NilkButton` (a `View`) | 3,425,317 B | 56,640 B |
| Compose: Material 3 `Button` in an `AbstractComposeView` | 4,566,910 B | 643,693 B |

The APK holds arm64-v8a and x86_64 libraries. The drawn variant's APK is
the same size because the uncompressed `.so` files are page-aligned. Its
dex is 1 KB bigger.

**Cold start** (`am start -W -S`, median of 10, Redmi 13C): _to measure_.
Run `spikes/android-widgets/run.sh --device` with the phone connected.

## Order of work

Each step proves the approach on something harder than the last:

1. #175 Button: the spike's `NilkButton`, finished (dark-mode colors from
   the theme, font scale, focus).
2. #178 Image: a `View` drawing the bitmap with the existing `Matrix`.
3. #181 Tabs bar and #180 Screen header: built from drawn text and icons.
4. #179 ScrollView: a `ViewGroup` with `OverScroller` and `EdgeEffect`.
5. #176 Text and text measurement: `StaticLayout`.
6. #177 TextField: the text-input spike first; then move it or keep
   `EditText`.

#174 (AndroidX dependencies in the generated project) isn't needed under
this decision.
