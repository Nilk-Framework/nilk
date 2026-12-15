//! Scrolling: `SingleChildScrollView`, `ScrollController` and the
//! virtualized `ListView`.

use std::cell::{Cell, RefCell};
use std::fmt;
use std::rc::Rc;

use crate::backend::{EventKind, NodeId, NodeKind, PropValue};
use crate::hooks::{use_hook, use_signal, use_window};
use crate::layout::{
    Axis, CrossAxisAlignment, EdgeInsets, IntoDp, LayoutKind, MainAxisAlignment, MainAxisSize,
};
use crate::layout_widgets::element_widget;
use crate::reactive::Signal;
use crate::vdom::{Command, queue_command};
use crate::widget::{
    Event, EventHandler, IntoEventHandler, Properties, ScrollEvent, VElement, Widget, component,
    element, key_string,
};

// ---------------------------------------------------------------------------
// ScrollController

/// Reads and drives a scroll view's position. Create one per scroll view
/// with [`use_scroll_controller`] (it must outlive renders) and pass it to
/// `SingleChildScrollView::controller` or `ListView::controller`.
#[derive(Clone)]
pub struct ScrollController(Rc<ControllerState>);

struct ControllerState {
    node: Cell<Option<NodeId>>,
    offset: Signal<f32>,
    max: Signal<f32>,
}

impl ScrollController {
    /// A new controller; in a component use [`use_scroll_controller`].
    #[allow(clippy::new_without_default)]
    pub fn new() -> Self {
        ScrollController(Rc::new(ControllerState {
            node: Cell::new(None),
            offset: Signal::new(0.0),
            max: Signal::new(0.0),
        }))
    }

    /// The current offset (reactive: reading it subscribes).
    pub fn offset(&self) -> f32 {
        self.0.offset.get()
    }

    /// The largest offset (reactive).
    pub fn max_scroll_extent(&self) -> f32 {
        self.0.max.get()
    }

    /// Whether it drives a mounted scroll view.
    pub fn has_clients(&self) -> bool {
        self.0.node.get().is_some()
    }

    /// Scrolls to `offset` at once.
    pub fn jump_to(&self, offset: f32) {
        self.scroll(offset, false);
    }

    /// Scrolls to `offset` with the platform's animation.
    pub fn animate_to(&self, offset: f32) {
        self.scroll(offset, true);
    }

    fn scroll(&self, offset: f32, animated: bool) {
        match self.0.node.get() {
            Some(node) => queue_command(Command::ScrollTo {
                node,
                offset,
                animated,
            }),
            None => log::warn!("ScrollController: no scroll view attached"),
        }
    }

    /// The offset, without subscribing.
    pub(crate) fn offset_untracked(&self) -> f32 {
        self.0.offset.peek()
    }

    pub(crate) fn attach(&self, node: NodeId) {
        self.0.node.set(Some(node));
    }

    pub(crate) fn report(&self, e: ScrollEvent) {
        if self.0.offset.peek() != e.offset {
            self.0.offset.set(e.offset);
        }
        if self.0.max.peek() != e.max_scroll_extent {
            self.0.max.set(e.max_scroll_extent);
        }
    }
}

impl PartialEq for ScrollController {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

impl fmt::Debug for ScrollController {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "ScrollController({})", self.0.offset.peek())
    }
}

/// A [`ScrollController`] kept across renders of the calling component.
#[track_caller]
pub fn use_scroll_controller() -> ScrollController {
    use_hook(ScrollController::new)
}

fn scroll_event(e: &Event) -> Option<ScrollEvent> {
    match e {
        Event::Scroll(s) => Some(*s),
        _ => None,
    }
}

fn scroll_element(axis: Axis) -> VElement {
    let mut e = element(
        "SingleChildScrollView",
        Some(NodeKind::ScrollView),
        LayoutKind::Scroll { axis },
    );
    e.set_prop("axis", PropValue::Int(axis_code(axis)));
    e
}

fn axis_code(axis: Axis) -> i64 {
    match axis {
        Axis::Horizontal => 0,
        Axis::Vertical => 1,
    }
}

fn bind_controller(
    e: &mut VElement,
    c: ScrollController,
    extra: Option<EventHandler<ScrollEvent>>,
) {
    let attach = c.clone();
    e.attach = Some(Rc::new(move |id| attach.attach(id)));
    e.on(
        EventKind::Scroll,
        Some(EventHandler::new(move |s: ScrollEvent| {
            c.report(s);
            if let Some(h) = &extra {
                h.call(s);
            }
        })),
        scroll_event,
    );
}

// ---------------------------------------------------------------------------
// SingleChildScrollView

/// Scrolls a single child that may be larger than the view (a native
/// scroll view). Fills the space it gets along `scroll_direction`, where
/// the child is unconstrained.
///
/// `SingleChildScrollView::new().child(Column::new().children(..))`
pub struct SingleChildScrollView(VElement);

impl SingleChildScrollView {
    #[allow(clippy::new_without_default)]
    pub fn new() -> Self {
        SingleChildScrollView(scroll_element(Axis::Vertical))
    }

    pub fn child(mut self, child: impl Into<Widget>) -> Self {
        self.0.children = vec![child.into()];
        self
    }

    /// Vertical (default) or horizontal.
    pub fn scroll_direction(mut self, axis: Axis) -> Self {
        self.0.layout.kind = LayoutKind::Scroll { axis };
        self.0.set_prop("axis", PropValue::Int(axis_code(axis)));
        self
    }

    /// Space around the child, inside the scrolled content.
    pub fn padding(mut self, padding: EdgeInsets) -> Self {
        self.0.layout.padding = padding;
        self
    }

    pub fn controller(mut self, controller: ScrollController) -> Self {
        bind_controller(&mut self.0, controller, None);
        self
    }
}

element_widget!(SingleChildScrollView);

// ---------------------------------------------------------------------------
// ListView

type ItemBuilder = Rc<dyn Fn(usize) -> Widget>;

/// A scrolling list that builds only the items in view (plus
/// `cache_extent` on each side), reusing their native views as they scroll
/// (rows are recycled: an item that scrolls in patches the views of one
/// that scrolled out). Item extents are measured once built; until then
/// the average measured extent stands in (`estimated_item_extent` before
/// any is measured), or give `item_extent` when every item has the same
/// one.
///
/// ```text
/// ListView::builder().item_count(posts.len()).item_builder(move |i| Post::new().post(posts[i].clone()))
/// ListView::separated().item_count(n).item_builder(..).separator_builder(|_| Divider)
/// ListView::new().children([..])
/// ```
///
/// State inside an item belongs to its row, which is reused for other
/// items: keep item state in the app (or key it inside the item).
pub struct ListView {
    props: ListProps,
    key: Option<String>,
}

#[doc(hidden)]
#[derive(Clone)]
pub struct ListProps {
    count: usize,
    builder: ItemBuilder,
    separator: Option<ItemBuilder>,
    item_extent: Option<f32>,
    estimated_item_extent: f32,
    axis: Axis,
    controller: Option<ScrollController>,
    padding: EdgeInsets,
    cache_extent: f32,
    on_end_reached: Option<EventHandler<()>>,
    end_reached_threshold: f32,
}

impl Properties for ListProps {
    fn memo_eq(&self, _: &Self) -> bool {
        // It holds builder closures, which never compare equal.
        false
    }
}

impl ListView {
    fn with_builder(count: usize, builder: ItemBuilder) -> Self {
        ListView {
            props: ListProps {
                count,
                builder,
                separator: None,
                item_extent: None,
                estimated_item_extent: 56.0,
                axis: Axis::Vertical,
                controller: None,
                padding: EdgeInsets::ZERO,
                cache_extent: 250.0,
                on_end_reached: None,
                end_reached_threshold: 300.0,
            },
            key: None,
        }
    }

    /// A list of the given children (still built lazily).
    #[allow(clippy::new_without_default)]
    pub fn new() -> Self {
        ListView::with_builder(0, Rc::new(|_| Widget::Empty))
    }

    pub fn children<I>(mut self, children: I) -> Self
    where
        I: IntoIterator,
        I::Item: Into<Widget>,
    {
        let children: Rc<Vec<Widget>> = Rc::new(children.into_iter().map(Into::into).collect());
        self.props.count = children.len();
        self.props.builder = Rc::new(move |i| children[i].clone());
        self
    }

    /// Items built on demand by `item_builder`.
    pub fn builder() -> Self {
        ListView::new()
    }

    /// Like [`builder`](Self::builder), with `separator_builder` between
    /// items.
    pub fn separated() -> Self {
        ListView::new()
    }

    pub fn item_count(mut self, count: usize) -> Self {
        self.props.count = count;
        self
    }

    pub fn item_builder<W: Into<Widget>>(mut self, f: impl Fn(usize) -> W + 'static) -> Self {
        self.props.builder = Rc::new(move |i| f(i).into());
        self
    }

    /// Built between item `i` and `i + 1`.
    pub fn separator_builder<W: Into<Widget>>(mut self, f: impl Fn(usize) -> W + 'static) -> Self {
        self.props.separator = Some(Rc::new(move |i| f(i).into()));
        self
    }

    /// Every item's extent along the scroll axis (items are forced to it).
    pub fn item_extent(mut self, extent: impl IntoDp) -> Self {
        self.props.item_extent = Some(extent.into_dp());
        self
    }

    /// The extent assumed for items not built yet (default 56).
    pub fn estimated_item_extent(mut self, extent: impl IntoDp) -> Self {
        self.props.estimated_item_extent = extent.into_dp();
        self
    }

    pub fn scroll_direction(mut self, axis: Axis) -> Self {
        self.props.axis = axis;
        self
    }

    pub fn controller(mut self, controller: ScrollController) -> Self {
        self.props.controller = Some(controller);
        self
    }

    pub fn padding(mut self, padding: EdgeInsets) -> Self {
        self.props.padding = padding;
        self
    }

    /// How far beyond the visible area items are built (default 250).
    pub fn cache_extent(mut self, extent: impl IntoDp) -> Self {
        self.props.cache_extent = extent.into_dp();
        self
    }

    /// Called when scrolled within `end_reached_threshold` of the end
    /// (once per item count: load more, and it fires again at the new end).
    pub fn on_end_reached<M>(mut self, handler: impl IntoEventHandler<(), M>) -> Self {
        self.props.on_end_reached = handler.into_event_handler();
        self
    }

    /// Distance from the end that counts as reaching it (default 300).
    pub fn end_reached_threshold(mut self, distance: impl IntoDp) -> Self {
        self.props.end_reached_threshold = distance.into_dp();
        self
    }

    /// Key for list diffing.
    pub fn key(mut self, key: impl fmt::Display) -> Self {
        self.key = key_string(key);
        self
    }
}

impl From<ListView> for Widget {
    fn from(l: ListView) -> Widget {
        component(render_list, l.props).set_key(l.key)
    }
}

/// What a list keeps across renders.
#[derive(Default)]
struct ListState {
    /// Measured extent of each item (with its separator).
    measured: Vec<Option<f32>>,
    /// The row (its key) each built item uses: `(first index, slots)`.
    /// Items that stay in range keep their row; items that come into range
    /// take the rows of items that left it, so native views are reused.
    rows: (usize, Vec<usize>),
    /// Rows ever made (the next new row's key).
    row_count: usize,
    count: usize,
    offset: f32,
    viewport: f32,
    /// The extent the built rows cover (content coordinates, padding
    /// excluded), and whether items exist before and after them.
    built: (f32, f32),
    more: (bool, bool),
    /// How close the view may come to the edge of the built rows before
    /// the list renders again.
    slack: f32,
    content: f32,
    threshold: f32,
    /// Item count for which `on_end_reached` last fired.
    fired_for: Option<usize>,
    on_end: Option<EventHandler<()>>,
}

impl ListState {
    /// Calls `on_end_reached` if the end is near and it hasn't fired for
    /// this item count.
    fn check_end(state: &RefCell<ListState>) {
        let call = {
            let mut s = state.borrow_mut();
            let near = s.content > 0.0 && s.offset + s.viewport >= s.content - s.threshold;
            if near && s.count > 0 && s.fired_for != Some(s.count) {
                s.fired_for = Some(s.count);
                s.on_end.clone()
            } else {
                None
            }
        };
        if let Some(h) = call {
            h.call(());
        }
    }
}

fn main_of(axis: Axis, w: f32, h: f32) -> f32 {
    match axis {
        Axis::Horizontal => w,
        Axis::Vertical => h,
    }
}

fn render_list(p: ListProps) -> Widget {
    let own = use_hook(ScrollController::new);
    let controller = p.controller.clone().unwrap_or(own);
    let viewport = use_signal(|| 0.0f32);
    let version = use_signal(|| 0u64);
    let state = use_hook(|| Rc::new(RefCell::new(ListState::default())));
    let window = use_window();
    version.get(); // re-render when measured extents change

    let axis = p.axis;
    // Not subscribed: scrolling renders again only when the view nears the
    // edge of the built rows (see the scroll handler).
    let offset = controller.offset_untracked();
    let view = match viewport.get() {
        v if v > 0.0 => v,
        // Not laid out yet: assume the window.
        _ => main_of(axis, window.size.width, window.size.height),
    };
    let (pad_start, pad_end) = match axis {
        Axis::Horizontal => (p.padding.left, p.padding.right),
        Axis::Vertical => (p.padding.top, p.padding.bottom),
    };

    // Extents and the visible range (in content coordinates).
    let (first, last, before, after) = {
        let mut s = state.borrow_mut();
        s.measured.resize(p.count, None);
        s.count = p.count;
        s.threshold = p.end_reached_threshold;
        s.on_end = p.on_end_reached.clone();
        s.offset = offset;
        // Items not built yet: the average of those measured, which keeps
        // the range (and so the rows) steady as items come into view.
        let (sum, n) = s
            .measured
            .iter()
            .flatten()
            .fold((0.0f32, 0usize), |(sum, n), e| (sum + e, n + 1));
        let estimate = if n > 0 {
            sum / n as f32
        } else {
            p.estimated_item_extent
        };
        let extent = |i: usize| p.item_extent.or(s.measured[i]).unwrap_or(estimate);
        let lo = offset - pad_start - p.cache_extent;
        let hi = offset - pad_start + view + p.cache_extent;
        let mut start = 0.0f32;
        let (mut first, mut last) = (usize::MAX, 0);
        let mut before = 0.0;
        let mut total = 0.0;
        for i in 0..p.count {
            let e = extent(i);
            if start + e > lo && start < hi {
                if first == usize::MAX {
                    first = i;
                    before = start;
                }
                last = i;
            }
            start += e;
            total = start;
        }
        // Nothing measured yet: build the first item alone. Its layout,
        // later in the same flush, sizes the estimate that fills the view,
        // so a guess far below the real extent doesn't build (and measure
        // the texts of) many items that won't be on screen.
        if n == 0 && p.item_extent.is_none() && first != usize::MAX {
            last = first;
        }
        let range = if first == usize::MAX {
            (0, 0, total, 0.0)
        } else {
            let mut end = before;
            for i in first..=last {
                end += extent(i);
            }
            (first, last + 1, before, total - end)
        };
        s.built = (range.2, total - range.3);
        s.more = (range.0 > 0, range.1 < p.count);
        s.slack = p.cache_extent / 2.0;
        s.viewport = view;
        // Until the content reports its layout (it may not, if its size
        // stays the same), the estimate stands in for it.
        s.content = total + pad_start + pad_end;
        range
    };
    let rows_of = {
        let mut s = state.borrow_mut();
        let (old_first, old_rows) = std::mem::take(&mut s.rows);
        let old_last = old_first + old_rows.len();
        let mut free: Vec<usize> = (old_first..old_last)
            .filter(|i| !(first..last).contains(i))
            .map(|i| old_rows[i - old_first])
            .collect();
        free.reverse();
        let rows: Vec<usize> = (first..last)
            .map(|i| {
                if (old_first..old_last).contains(&i) {
                    old_rows[i - old_first]
                } else {
                    free.pop().unwrap_or_else(|| {
                        s.row_count += 1;
                        s.row_count - 1
                    })
                }
            })
            .collect();
        s.rows = (first, rows.clone());
        rows
    };

    let spacer = |key: &str, extent: f32| {
        let mut e = element("ListSpacer", None, LayoutKind::Box);
        match axis {
            Axis::Horizontal => e.layout.width = Some(crate::layout::Dimension::Dp(extent)),
            Axis::Vertical => e.layout.height = Some(crate::layout::Dimension::Dp(extent)),
        }
        e.key = Some(key.into());
        Widget::Element(Box::new(e))
    };

    let mut rows = Vec::with_capacity(last - first + 2);
    rows.push(spacer("before", before));
    for i in first..last {
        let mut row = element("ListItem", None, LayoutKind::Box);
        row.key = Some(rows_of[i - first].to_string());
        let item = (p.builder)(i);
        row.children = match (&p.separator, i + 1 < p.count) {
            (Some(sep), true) => {
                let mut col = element(
                    "ListItemColumn",
                    None,
                    LayoutKind::Flex {
                        axis,
                        main: MainAxisAlignment::Start,
                        cross: CrossAxisAlignment::Stretch,
                        size: MainAxisSize::Min,
                        spacing: 0.0,
                    },
                );
                col.children = vec![item, sep(i)];
                vec![Widget::Element(Box::new(col))]
            }
            _ => vec![item],
        };
        match p.item_extent {
            Some(extent) => match axis {
                Axis::Horizontal => row.layout.width = Some(crate::layout::Dimension::Dp(extent)),
                Axis::Vertical => row.layout.height = Some(crate::layout::Dimension::Dp(extent)),
            },
            None => {
                let state = state.clone();
                row.on(
                    EventKind::Layout,
                    Some(EventHandler::new(move |r: crate::layout::Rect| {
                        let e = main_of(axis, r.width, r.height);
                        let mut s = state.borrow_mut();
                        if i < s.measured.len() && s.measured[i] != Some(e) {
                            s.measured[i] = Some(e);
                            drop(s);
                            version.set(version.peek() + 1);
                        }
                    })),
                    layout_event,
                );
            }
        }
        rows.push(Widget::Element(Box::new(row)));
    }
    rows.push(spacer("after", after));

    let mut content = element(
        "ListContent",
        None,
        LayoutKind::Flex {
            axis,
            main: MainAxisAlignment::Start,
            cross: CrossAxisAlignment::Stretch,
            size: MainAxisSize::Min,
            spacing: 0.0,
        },
    );
    content.children = rows;
    {
        let state = state.clone();
        content.on(
            EventKind::Layout,
            Some(EventHandler::new(move |r: crate::layout::Rect| {
                state.borrow_mut().content = main_of(axis, r.width, r.height) + pad_start + pad_end;
                ListState::check_end(&state);
            })),
            layout_event,
        );
    }

    let mut scroll = scroll_element(axis);
    scroll.layout.padding = p.padding;
    scroll.children = vec![Widget::Element(Box::new(content))];
    {
        let state = state.clone();
        bind_controller(
            &mut scroll,
            controller,
            Some(EventHandler::new(move |e: ScrollEvent| {
                let stale = {
                    let mut s = state.borrow_mut();
                    s.offset = e.offset;
                    let o = e.offset - pad_start;
                    (s.more.0 && o - s.slack < s.built.0)
                        || (s.more.1 && o + s.viewport + s.slack > s.built.1)
                };
                if stale {
                    version.set(version.peek() + 1);
                }
                ListState::check_end(&state);
            })),
        );
    }
    {
        let state = state.clone();
        scroll.on(
            EventKind::Layout,
            Some(EventHandler::new(move |r: crate::layout::Rect| {
                let v = main_of(axis, r.width, r.height);
                state.borrow_mut().viewport = v;
                if viewport.peek() != v {
                    viewport.set(v);
                }
                ListState::check_end(&state);
            })),
            layout_event,
        );
    }
    Widget::Element(Box::new(scroll))
}

fn layout_event(e: &Event) -> Option<crate::layout::Rect> {
    match e {
        Event::Layout(r) => Some(*r),
        _ => None,
    }
}
