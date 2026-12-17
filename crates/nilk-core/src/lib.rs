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
mod color_scheme;
pub mod commands;
mod date_picker;
mod datetime;
pub mod debug;
mod decoration;
#[doc(hidden)]
pub mod fonts;
mod guard;
mod hooks;
#[cfg(feature = "hot-reload")]
#[doc(hidden)]
pub mod hot;
pub mod icons;
mod interactive;
mod keyboard;
mod layout;
mod layout_widgets;
mod lifecycle;
mod link;
pub mod measure_cache;
mod navigation;
pub mod plugin;
mod reactive;
mod rn;
mod routing;
mod scroll;
pub mod stats;
mod style;
pub mod task;
mod text;
mod text_scale;
mod user_action;
mod vdom;
mod widget;

pub use backend::{Backend, EventKind, NodeId, NodeKind, PropValue, Transition};
pub use color_scheme::{ColorScheme, use_color_scheme};
pub use date_picker::{
    DatePicker, DatePickerDisplay, DatePickerMode, decode_date, decode_time, encode_date,
    encode_time,
};
pub use datetime::{Date, DateOutOfRange, Time, Weekday, days_in_month};
pub use decoration::{
    Border, BorderSide, BoxDecoration, BoxShadow, BoxShape, Gradient, LinearGradient, Offset,
    RadialGradient, SweepGradient,
};
pub use guard::{ffi_guard, install_panic_hook};
pub use hooks::{
    provide_context, use_context, use_effect, use_hook, use_memo, use_safe_area, use_signal,
    use_window,
};
pub use icons::{Icon, IconPack, register_icon_pack};
pub use interactive::{
    BoxFit, GestureDetector, Image, InputDecoration, ResizeMode, TextField, TextInputAction,
    TextInputType,
};
pub use keyboard::use_keyboard_inset;
pub use layout::{
    Alignment, Axis, BoxConstraints, CrossAxisAlignment, Dimension, EdgeInsets, FlexFit,
    IntoDimension, IntoDp, MainAxisAlignment, MainAxisSize, Orientation, Rect, Size, StackFit,
    WrapAlignment, WrapCrossAlignment, pct,
};
pub use layout_widgets::{
    Align, AspectRatio, Center, ClipOval, ClipPath, ClipRRect, ColorFiltered, DecoratedBox,
    Expanded, Flexible, Opacity, Padding, Positioned, SafeArea, Set, ShaderMask, SizedBox, Spacer,
    Stack, Transform, Unset, Wrap,
};
pub use lifecycle::{AppState, use_app_state, use_memory_warning, use_saved_signal};
pub use link::{Link, decode_segment, encode_segment, link_path};
pub use navigation::{
    KeyboardAvoidingView, NamedRoute, Navigation, NavigationContainer, Navigator, NavigatorHandle,
    PageRoute, ScreenOptions, StackNavigator, StackScreen, Tab, TabNavigator, TabScreen, Tabs,
    TabsHandle, use_back_handler, use_deep_link, use_navigation, use_navigator, use_route_params,
    use_screen_options, use_tabs,
};
pub use reactive::{Memo, ScopeId, Signal, create_effect, on_cleanup, untrack};
pub use rn::{
    AlignItems, AlignSelf, FlatList, FlexDirection, FlexWrap, IntoStyle, JustifyContent, Overflow,
    Position, Sides, Style, TextInput, TextStyleSource, TextTransform, View,
};
pub use routing::{TabLayout, TabPage, TabRegistry, tab_screen};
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
pub use text_scale::use_text_scale;
pub use user_action::UserAction;
pub use vdom::{VirtualDom, WindowMetrics};
pub use widget::{
    Button, Column, Container, DragEvent, Event, EventHandler, FnMarker, Fragment, HandlerMarker,
    IntoEventHandler, OptionMarker, PressEvent, Properties, Row, ScrollEvent, TapEvent, Text,
    Widget, component, component_fn,
};
