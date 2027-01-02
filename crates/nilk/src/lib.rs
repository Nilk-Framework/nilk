//! Nilk: native mobile UI in Rust, Flutter-style.
//!
//! One widget API, three ways to write it. Every widget is a builder:
//! required arguments go in `new(..)`, everything else is a chained setter,
//! and it converts into [`Widget`]. The [`ui!`] macro is Flutter-like call
//! syntax for exactly those builders, and [`rsx!`] is React Native-like
//! markup for the same calls. Nothing more: all three emit the same native
//! operations.
//!
//! ```ignore
//! use nilk::prelude::*;
//!
//! #[component]
//! fn Counter(start: i32) -> Widget {
//!     let mut count = use_signal(|| start);
//!     ui! {
//!         Column(children: [
//!             Text("Count: {count}"),
//!             Button(label: "+1", on_pressed: move |_| count += 1),
//!             if count() > 5 { Text("That's a lot") },
//!         ])
//!     }
//! }
//!
//! // The same, with builders:
//! #[component]
//! fn CounterB(start: i32) -> Widget {
//!     let mut count = use_signal(|| start);
//!     Column::new()
//!         .children(widgets![
//!             text!("Count: {count}"),
//!             Button::new().label("+1").on_pressed(move |_| count += 1),
//!             (count() > 5).then(|| Text::new("That's a lot")),
//!         ])
//!         .into()
//! }
//! ```
//!
//! # `ui!`
//! - `Name(positional.., named: value, ..)` is `Name::new(positional..)`
//!   followed by `.named(value)` for each named argument. This works the
//!   same for built-in widgets and components.
//! - `children: [..]` takes widgets, `if cond { .. } else { .. }`,
//!   `for pat in iter { .. }` and `{expr}` (anything `Into<Widget>`).
//! - An argument value that is a call to an `UpperCamelCase` name, like
//!   `child: Text("hi")`, is a nested widget. `Some`, `Ok` and `Err` are
//!   not. Wrap any other Rust expression in `{ .. }` to force it.
//! - String literals interpolate like `format!`, plus expressions:
//!   `"Count: {count}"`, `"{item.label}"`. In builders, use [`text!`].
//! - Every widget takes `key: ..` for list diffing.
//! - `Name::ctor(..)` calls a named constructor: `Text::rich(span)` is
//!   `Text::rich(span)`, then the named arguments as setters.
//! - `TextSpan(text: .., style: .., children: [TextSpan(..), ..])` builds
//!   span trees for `Text::rich`.
//!
//! # `rsx!`
//! ```ignore
//! #[component]
//! fn Counter() -> Widget {
//!     let mut count = use_signal(|| 0);
//!     rsx! {
//!         <View style={styles.container}>
//!             <Text>"Count: {count}"</Text>
//!             <Button label="+1" on_press={move |_| count += 1} />
//!         </View>
//!     }
//! }
//!
//! StyleSheet! {
//!     styles {
//!         container: { gap: 12, padding: 16 },
//!     }
//! }
//! ```
//! - `<Name attr={expr} />` is `Name::new().attr(expr)`, for every widget
//!   and component. `<Name::ctor(args)>` calls a named constructor.
//! - Attribute values: `"text"` (interpolated), `{expr}`, `{<Element />}`,
//!   or a closure whose body is an element. A bare attribute is `true`.
//! - Children go to `.child(..)` for single-child widgets and to
//!   `.children(..)` otherwise; `if`, `for` and `{expr}` work there.
//! - Text goes inside `<Text>`: `<Text>"Hi {name}"</Text>`.
//! - React Native's widgets: [`View`] (styled by a [`Style`]),
//!   [`TextInput`], [`FlatList`], and `Button`'s `on_press`.
//!   [`StyleSheet!`] builds a static of named [`Style`]s.
//! - A `View` lays out like a `Column`: `align_items` defaults to `Center`.
//!
//! # `#[component]`
//! Function arguments become props.
//! - `Option<T>`, `child: Widget` and `children` props are optional.
//!   `#[props(default)]` and `#[props(default = expr)]` make others
//!   optional.
//! - `EventHandler<T>` props take a closure.
//! - A missing required prop is a compile error that names it.
//! - Props must be `Clone + PartialEq`. A component re-renders when its
//!   props change or a signal it read changes.
//!
//! # `routes!`
//! File-based routing. `routes!()` in `main.rs` makes a page of every `.rs`
//! file in `src/app`: `index.rs` is `/`, `notes/[id].rs` is `/notes/:id`.
//! Each page defines `fn Page`, taking its `[params]` as arguments. It
//! generates `mod app`, an `enum Route` (`Index`, `NotesId { id }`, with
//! `href`, `from_href` and `stack`) and a `Router` component, which opens
//! deep links and [`Link`] hrefs.
//!
//! # Hooks
//! See [`use_hook`] for the rules: call hooks unconditionally, at the top
//! of the component, in the same order on every render.
//!
//! # Hot reload
//! The `hot-reload` feature lets `cargo nilk run` patch `ui!` / `rsx!`
//! blocks of the running app when you save: literals and the widget tree
//! change in place and components keep their state. `cargo nilk run`
//! turns it on in debug builds; don't enable it yourself. Without a patch
//! every block runs its usual code, and without the feature the macros
//! expand exactly as before.

pub use nilk_core::*;
pub use nilk_macros::{StyleSheet, component, routes, rsx, text, ui};

/// Re-exported so apps can log (to Logcat / the unified log) without
/// another dependency: `nilk::log::info!(...)`.
pub use log;

pub mod prelude {
    pub use crate::{
        Align, AlignItems, AlignSelf, Alignment, AppState, AspectRatio, Axis, BlendMode, Border,
        BorderRadius, BorderSide, BoxConstraints, BoxDecoration, BoxFit, BoxShadow, BoxShape,
        Button, Center, ClipOval, ClipPath, ClipRRect, ClipShape, Color, ColorFilter,
        ColorFiltered, ColorScheme, Colors, Column, Container, CrossAxisAlignment, Date,
        DecoratedBox, Dimension, DragEvent, EdgeInsets, EventHandler, Expanded, FittedBox,
        FlatList, FlexDirection, FlexFit, FlexWrap, Flexible, FontStyle, FontWeight, Fragment,
        GestureDetector, Gradient, Icon, IconPack, Image, InputDecoration, IntrinsicHeight,
        IntrinsicWidth, JustifyContent, KeyboardAvoidingView, LayoutBuilder, LinearGradient, Link,
        ListView, MainAxisAlignment, MainAxisSize, Memo, NamedRoute, Navigation,
        NavigationContainer, Navigator, NavigatorHandle, Offset, Opacity, Orientation, Overflow,
        Padding, PageRoute, PathVerb, Position, Positioned, PressEvent, RadialGradient, ResizeMode,
        Resource, ResourceState, Row, SafeArea, ScreenOptions, ScrollController, ScrollEvent,
        ShaderMask, ShapePath, Signal, SingleChildScrollView, SizedBox, Spacer, Stack, StackFit,
        StackNavigator, StackScreen, Style, StyleGradient, StyleSheet, SweepGradient, Tab,
        TabLayout, TabNavigator, TabScreen, Tabs, TabsHandle, TapEvent, TaskHandle, Text,
        TextAlign, TextDecoration, TextDecorationStyle, TextField, TextInput, TextInputAction,
        TextInputType, TextOverflow, TextShadow, TextSpan, TextStyle, TextTransform,
        TextWidthBasis, TileMode, Time, Transform, UseFuture, UserAction, View, ViewTransform,
        Widget, Wrap, WrapAlignment, WrapCrossAlignment, component, link_path, on_cleanup, pct,
        provide_context, register_icon_pack, rsx, spawn, spawn_each, spawn_then, text, ui, untrack,
        use_app_state, use_back_handler, use_color_scheme, use_context, use_deep_link, use_effect,
        use_future, use_hook, use_keyboard_inset, use_memo, use_memory_warning, use_navigation,
        use_navigator, use_resource, use_route_params, use_safe_area, use_saved_signal,
        use_screen_options, use_scroll_controller, use_signal, use_tabs, use_text_scale,
        use_window, widgets,
    };
}

#[doc(hidden)]
pub mod __private {
    /// Used by generated code instead of `Widget::from`, which would trip
    /// `clippy::useless_conversion` in user crates when the value already
    /// is a `Widget`. Widgets become `Widget`; `TextSpan`s (children of a
    /// span) stay spans.
    #[inline]
    pub fn widget<W: nilk_core::UiNode>(w: W) -> W::Node {
        w.into_node()
    }

    pub use nilk_core::{
        Set, TabPage, TabRegistry, Unset, decode_segment, encode_segment, tab_screen,
    };

    #[cfg(feature = "hot-reload")]
    pub use nilk_core::hot;

    /// `hot_block!({ hot } { compiled })`: with the `hot-reload` feature,
    /// the hot version (which falls back to the compiled code when no patch
    /// applies); without it, only the compiled code, exactly as written.
    #[cfg(feature = "hot-reload")]
    #[macro_export]
    #[doc(hidden)]
    macro_rules! __nilk_hot_block {
        ({ $($hot:tt)* } { $($compiled:tt)* }) => { $($hot)* };
    }

    #[cfg(not(feature = "hot-reload"))]
    #[macro_export]
    #[doc(hidden)]
    macro_rules! __nilk_hot_block {
        ({ $($hot:tt)* } { $($compiled:tt)* }) => { $($compiled)* };
    }

    pub use crate::__nilk_hot_block as hot_block;
}
