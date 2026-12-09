//! Core runtime of Nilk: reactive state, components, the virtual tree,
//! diffing and the scheduler. Platform-agnostic: everything native goes
//! through [`Backend`].
//!
//! # Threading
//! Single-threaded by design. All reactive state is thread-local and every
//! handle is `!Send`; platforms drive a [`VirtualDom`] from their UI thread.

#![forbid(unsafe_code)]

mod arena;
mod backend;
pub mod commands;
pub mod debug;
mod decoration;
mod guard;
mod hooks;
#[cfg(feature = "hot-reload")]
#[doc(hidden)]
pub mod hot;
mod interactive;
mod layout;
mod layout_widgets;
mod lifecycle;
pub mod measure_cache;
mod navigation;
pub mod plugin;
mod reactive;
mod rn;
mod scroll;
pub mod stats;
mod style;
pub mod task;
mod text;
mod user_action;
mod vdom;
mod widget;

pub use backend::{Backend, EventKind, NodeId, NodeKind, PropValue, Transition};
pub use decoration::{
    Border, BorderSide, BoxDecoration, BoxShadow, BoxShape, Gradient, LinearGradient, Offset,
    RadialGradient, SweepGradient,
};
pub use guard::{ffi_guard, install_panic_hook};
pub use hooks::{
    provide_context, use_context, use_effect, use_hook, use_memo, use_safe_area, use_signal,
    use_window,
};
pub use interactive::{
    BoxFit, GestureDetector, Image, InputDecoration, ResizeMode, TextField, TextInputAction,
    TextInputType,
};
pub use layout::{
    Alignment, Axis, BoxConstraints, CrossAxisAlignment, EdgeInsets, FlexFit, IntoDp,
    MainAxisAlignment, MainAxisSize, Orientation, Rect, Size, StackFit, WrapAlignment,
    WrapCrossAlignment,
};
pub use layout_widgets::{
    Align, AspectRatio, Center, ClipOval, ClipPath, ClipRRect, ColorFiltered, DecoratedBox,
    Expanded, Flexible, Opacity, Padding, Positioned, SafeArea, Set, ShaderMask, SizedBox, Spacer,
    Stack, Transform, Unset, Wrap,
};
pub use lifecycle::{AppState, use_app_state, use_memory_warning, use_saved_signal};
pub use navigation::{
    NamedRoute, Navigation, NavigationContainer, Navigator, NavigatorHandle, PageRoute,
    ScreenOptions, StackNavigator, StackScreen, Tab, TabNavigator, TabScreen, Tabs, TabsHandle,
    use_back_handler, use_deep_link, use_navigation, use_navigator, use_route_params,
    use_screen_options, use_tabs,
};
pub use reactive::{Memo, ScopeId, Signal, create_effect, on_cleanup, untrack};
pub use rn::{
    AlignItems, AlignSelf, FlatList, FlexDirection, FlexWrap, JustifyContent, Overflow, Position,
    Sides, Style, TextInput, TextStyleSource, TextTransform, View,
};
pub use scroll::{ListView, ScrollController, SingleChildScrollView, use_scroll_controller};
pub use style::{
    BlendMode, BorderRadius, ClipShape, Color, ColorFilter, Colors, PathVerb, ShapePath, StyleProp,
    ViewTransform,
};
pub use task::{
    Emitter, Resource, ResourceState, TaskHandle, UiSender, UseFuture, spawn, spawn_each,
    spawn_then, ui_channel, use_future, use_resource,
};
pub use text::{
    FontStyle, FontWeight, TextAlign, TextDecoration, TextDecorationStyle, TextLayout,
    TextOverflow, TextRun, TextShadow, TextSpan, TextStyle, TextWidthBasis, UiNode,
};
pub use user_action::UserAction;
pub use vdom::{VirtualDom, WindowMetrics};
pub use widget::{
    Button, Column, Container, DragEvent, Event, EventHandler, FnMarker, Fragment, HandlerMarker,
    IntoEventHandler, OptionMarker, PressEvent, Properties, Row, ScrollEvent, TapEvent, Text,
    Widget, component, component_fn,
};
