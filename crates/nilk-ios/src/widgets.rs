//! Event targets (gestures, text fields, scroll views) and image loading.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, VecDeque};
use std::hash::{Hash, Hasher};
use std::path::PathBuf;

use dispatch2::{DispatchQoS, DispatchQueue, GlobalQueueIdentifier};
use nilk_core::{DragEvent, Event, NodeId, Offset, ScrollEvent, Size, TapEvent};
use objc2::rc::Retained;
use objc2::runtime::NSObject;
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_core_foundation::CGPoint;
use objc2_foundation::{NSData, NSObjectProtocol, NSString, NSURL};
use objc2_ui_kit::{
    UIDatePicker, UIGestureRecognizer, UIGestureRecognizerState, UIImage, UIImageRenderingMode,
    UIImageView, UIPanGestureRecognizer, UIScrollView, UIScrollViewDelegate, UITextField,
    UITextFieldDelegate, UIView, UIViewContentMode,
};

use crate::STATE;

/// Event bits an [`EventTarget`] reports (see [`EventTarget::set`]).
pub(crate) mod bits {
    pub const TAP: u32 = 1 << 0;
    pub const DOUBLE_TAP: u32 = 1 << 1;
    pub const LONG_PRESS: u32 = 1 << 2;
    pub const PAN_START: u32 = 1 << 3;
    pub const PAN_UPDATE: u32 = 1 << 4;
    pub const PAN_END: u32 = 1 << 5;
    pub const TEXT_CHANGED: u32 = 1 << 6;
    pub const TEXT_SUBMITTED: u32 = 1 << 7;
    pub const SCROLL: u32 = 1 << 8;
    pub const IMAGE: u32 = 1 << 9;
    pub const DATE_CHANGED: u32 = 1 << 10;
    pub const TIME_CHANGED: u32 = 1 << 11;
    pub const PANS: u32 = PAN_START | PAN_UPDATE | PAN_END;
}

/// Delivers `event` to the `VirtualDom`, or right after the current call
/// into Rust if one is running (UIKit reports some changes synchronously,
/// e.g. `setContentOffset:` calls `scrollViewDidScroll:`).
pub(crate) fn send(node: NodeId, event: Event) {
    let busy = STATE.with(|cell| cell.try_borrow_mut().is_err());
    if busy {
        DispatchQueue::main().exec_async(move || send(node, event));
        return;
    }
    nilk_core::ffi_guard("event", (), || {
        crate::with_state("event", |dom, b| {
            dom.handle_event(b, node, event);
        });
    });
}

pub(crate) struct TargetIvars {
    node: NodeId,
    /// The events being reported ([`bits`]).
    mask: Cell<u32>,
    /// The scroll position last reported.
    reported: Cell<(f64, f64)>,
    /// A scroll view's axis.
    vertical: Cell<bool>,
}

define_class!(
    /// Receives a view's gesture, text and scroll callbacks and forwards the
    /// ones being listened to, with the view's `NodeId`.
    // SAFETY:
    // - NSObject has no subclassing requirements.
    // - `NilkEventTarget` does not implement `Drop`.
    // - The class is main-thread-only, as UIKit sends these on the main
    //   thread.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "NilkEventTarget"]
    #[ivars = TargetIvars]
    pub(crate) struct EventTarget;

    // SAFETY: NSObjectProtocol has no safety requirements.
    unsafe impl NSObjectProtocol for EventTarget {}

    impl EventTarget {
        // SAFETY (all actions): one object argument, void return, as UIKit
        // calls gesture and control actions.
        #[unsafe(method(onTap:))]
        fn on_tap(&self, r: &UIGestureRecognizer) {
            self.tap(bits::TAP, r, Event::Tap);
        }

        #[unsafe(method(onDoubleTap:))]
        fn on_double_tap(&self, r: &UIGestureRecognizer) {
            self.tap(bits::DOUBLE_TAP, r, Event::DoubleTap);
        }

        #[unsafe(method(onLongPress:))]
        fn on_long_press(&self, r: &UIGestureRecognizer) {
            if r.state() == UIGestureRecognizerState::Began {
                self.tap(bits::LONG_PRESS, r, Event::LongPress);
            }
        }

        #[unsafe(method(onPan:))]
        fn on_pan(&self, r: &UIPanGestureRecognizer) {
            let view = r.view();
            let at = point(r.locationInView(view.as_deref()));
            let (kind, event) = match r.state() {
                UIGestureRecognizerState::Began => {
                    // Translation so far (the slop) is part of the start.
                    r.setTranslation_inView(CGPoint::new(0.0, 0.0), view.as_deref());
                    (bits::PAN_START, Event::PanStart(drag(at, Offset::ZERO, Offset::ZERO)))
                }
                UIGestureRecognizerState::Changed => {
                    let delta = point(r.translationInView(view.as_deref()));
                    r.setTranslation_inView(CGPoint::new(0.0, 0.0), view.as_deref());
                    (bits::PAN_UPDATE, Event::PanUpdate(drag(at, delta, Offset::ZERO)))
                }
                UIGestureRecognizerState::Ended | UIGestureRecognizerState::Cancelled => {
                    let velocity = point(r.velocityInView(view.as_deref()));
                    (bits::PAN_END, Event::PanEnd(drag(at, Offset::ZERO, velocity)))
                }
                _ => return,
            };
            self.emit(kind, event);
        }

        #[unsafe(method(onDateChanged:))]
        fn on_date_changed(&self, picker: &UIDatePicker) {
            let (date, time) = crate::date_picker::read(picker);
            if let Some(d) = date {
                self.emit(bits::DATE_CHANGED, Event::DateChanged(d));
            }
            if let Some(t) = time {
                self.emit(bits::TIME_CHANGED, Event::TimeChanged(t));
            }
        }

        #[unsafe(method(onEditingChanged:))]
        fn on_editing_changed(&self, field: &UITextField) {
            let text = field.text().map(|t| t.to_string()).unwrap_or_default();
            self.emit(bits::TEXT_CHANGED, Event::TextChanged(text));
        }
    }

    // SAFETY: the method matches the protocol's signature.
    unsafe impl UITextFieldDelegate for EventTarget {
        #[unsafe(method(textFieldShouldReturn:))]
        fn text_field_should_return(&self, field: &UITextField) -> bool {
            let text = field.text().map(|t| t.to_string()).unwrap_or_default();
            // Like Flutter's default action: the keyboard closes.
            field.resignFirstResponder();
            self.emit(bits::TEXT_SUBMITTED, Event::TextSubmitted(text));
            false
        }
    }

    // SAFETY: the method matches the protocol's signature.
    unsafe impl UIScrollViewDelegate for EventTarget {
        #[unsafe(method(scrollViewDidScroll:))]
        fn scroll_view_did_scroll(&self, scroll: &UIScrollView) {
            self.report_scroll(scroll);
        }
    }
);

fn point(p: CGPoint) -> Offset {
    Offset {
        dx: p.x as f32,
        dy: p.y as f32,
    }
}

fn drag(at: Offset, delta: Offset, velocity: Offset) -> DragEvent {
    DragEvent {
        local_position: at,
        delta,
        velocity,
    }
}

impl EventTarget {
    pub(crate) fn new(mtm: MainThreadMarker, node: NodeId) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(TargetIvars {
            node,
            mask: Cell::new(0),
            reported: Cell::new((f64::NAN, f64::NAN)),
            vertical: Cell::new(true),
        });
        // SAFETY: `init` is NSObject's designated initialiser, and the ivars
        // have just been set.
        unsafe { msg_send![super(this), init] }
    }

    pub(crate) fn mask(&self) -> u32 {
        self.ivars().mask.get()
    }

    pub(crate) fn set(&self, bit: u32, on: bool) {
        let m = self.ivars().mask.get();
        self.ivars().mask.set(if on { m | bit } else { m & !bit });
    }

    fn emit(&self, bit: u32, event: Event) {
        if self.mask() & bit != 0 {
            send(self.ivars().node, event);
        }
    }

    fn tap(&self, bit: u32, r: &UIGestureRecognizer, f: fn(TapEvent) -> Event) {
        let at = point(r.locationInView(r.view().as_deref()));
        self.emit(bit, f(TapEvent { local_position: at }));
    }

    pub(crate) fn set_vertical(&self, vertical: bool) {
        self.ivars().vertical.set(vertical);
    }

    pub(crate) fn vertical(&self) -> bool {
        self.ivars().vertical.get()
    }

    /// Reports `scroll`'s position along its axis, if it changed.
    pub(crate) fn report_scroll(&self, scroll: &UIScrollView) {
        let vertical = self.vertical();
        let (offset, content, view) = if vertical {
            (
                scroll.contentOffset().y,
                scroll.contentSize().height,
                scroll.bounds().size.height,
            )
        } else {
            (
                scroll.contentOffset().x,
                scroll.contentSize().width,
                scroll.bounds().size.width,
            )
        };
        let max = (content - view).max(0.0);
        if self.ivars().reported.get() == (offset, max) {
            return;
        }
        self.ivars().reported.set((offset, max));
        self.emit(
            bits::SCROLL,
            Event::Scroll(ScrollEvent {
                offset: offset as f32,
                max_scroll_extent: max as f32,
            }),
        );
    }
}

// ---------------------------------------------------------------------------
// Images

/// Decoded images by source, the most recently used last.
struct MemoryCache {
    images: HashMap<String, Retained<UIImage>>,
    order: VecDeque<String>,
}

const MEMORY_IMAGES: usize = 64;

thread_local! {
    static MEMORY: RefCell<MemoryCache> = RefCell::new(MemoryCache {
        images: HashMap::new(),
        order: VecDeque::new(),
    });
}

fn cached(src: &str) -> Option<Retained<UIImage>> {
    MEMORY.with_borrow_mut(|m| {
        let image = m.images.get(src)?.clone();
        m.order.retain(|s| s != src);
        m.order.push_back(src.to_owned());
        Some(image)
    })
}

fn remember(src: &str, image: &Retained<UIImage>) {
    MEMORY.with_borrow_mut(|m| {
        if m.images.insert(src.to_owned(), image.clone()).is_none() {
            m.order.push_back(src.to_owned());
        }
        while m.order.len() > MEMORY_IMAGES {
            if let Some(old) = m.order.pop_front() {
                m.images.remove(&old);
            }
        }
    });
}

/// Loads `src` for image view `node`: from the memory cache, or on a
/// background queue from the app bundle (`asset:<path>`, under `assets/`),
/// the disk cache (`Library/Caches/nilk-images`) or the network.
pub(crate) fn load_image(node: NodeId, src: String) {
    if cached(&src).is_some() {
        // Delivered after the current call into Rust, like any load.
        DispatchQueue::main().exec_async(move || deliver(node, src, Ok(None)));
        return;
    }
    let queue = DispatchQueue::global_queue(GlobalQueueIdentifier::QualityOfService(
        DispatchQoS::UserInitiated,
    ));
    queue.exec_async(move || {
        let bytes = fetch(&src).map(Some);
        DispatchQueue::main().exec_async(move || deliver(node, src, bytes));
    });
}

fn fetch(src: &str) -> Result<Vec<u8>, String> {
    if let Some(path) = src.strip_prefix("asset:") {
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        let bundle = exe.parent().ok_or("no app bundle")?;
        let file = bundle.join("assets").join(path);
        return std::fs::read(&file).map_err(|e| format!("{}: {e}", file.display()));
    }
    let dir = std::env::var_os("HOME")
        .map(PathBuf::from)
        .ok_or("no HOME")?
        .join("Library/Caches/nilk-images");
    let mut h = std::collections::hash_map::DefaultHasher::new();
    src.hash(&mut h);
    let file = dir.join(format!("{:016x}", h.finish()));
    if let Ok(bytes) = std::fs::read(&file) {
        return Ok(bytes);
    }
    let url = NSURL::URLWithString(&NSString::from_str(src)).ok_or("invalid URL")?;
    let data = NSData::dataWithContentsOfURL(&url).ok_or("download failed")?;
    let bytes = data.to_vec();
    let _ = std::fs::create_dir_all(&dir);
    let tmp = file.with_extension("tmp");
    if std::fs::write(&tmp, &bytes).is_ok() {
        let _ = std::fs::rename(&tmp, &file);
    }
    Ok(bytes)
}

/// On the main queue: shows the loaded image (if `node` still shows `src`)
/// and reports it.
fn deliver(node: NodeId, src: String, bytes: Result<Option<Vec<u8>>, String>) {
    let busy = STATE.with(|cell| cell.try_borrow_mut().is_err());
    if busy {
        DispatchQueue::main().exec_async(move || deliver(node, src, bytes));
        return;
    }
    let image = match bytes {
        Ok(None) => cached(&src).ok_or_else(|| "evicted".to_string()),
        Ok(Some(b)) => UIImage::imageWithData(&NSData::with_bytes(&b))
            .ok_or_else(|| "not an image".to_string())
            .inspect(|i| remember(&src, i)),
        Err(e) => Err(e),
    };
    let event = STATE.with_borrow_mut(|s| {
        let state = s.as_mut()?;
        let crate::NativeView::Image(img) = state.nodes.get_mut(&node)? else {
            return None;
        };
        if img.src.as_deref() != Some(src.as_str()) {
            return None; // reused for another source meanwhile
        }
        Some(match &image {
            Ok(image) => {
                show_image(&img.view, Some(image), img.tinted);
                // SAFETY: `size` has no preconditions (it is a property).
                let size = unsafe { image.size() };
                let natural = Size::new(size.width as f32, size.height as f32);
                img.natural = Some(natural);
                apply_fit(&img.view, img.fit, img.natural);
                Event::ImageLoaded(natural)
            }
            Err(e) => Event::ImageFailed(e.clone()),
        })
    });
    if let Some(event) = event {
        send(node, event);
    }
}

/// An `Image` node.
pub(crate) struct ImageNode {
    pub view: Retained<UIImageView>,
    pub src: Option<String>,
    /// A `BoxFit` code.
    pub fit: i64,
    /// The image's size in image pixels (shown one per point at scale 1).
    pub natural: Option<Size>,
    /// Whether a tint color is set: the image is then drawn as a template.
    pub tinted: bool,
}

/// `image` as shown by a view tinted (`tinted`) or not.
pub(crate) fn show_image(view: &UIImageView, image: Option<&UIImage>, tinted: bool) {
    let mode = if tinted {
        UIImageRenderingMode::AlwaysTemplate
    } else {
        UIImageRenderingMode::Automatic
    };
    let image = image.map(|i| i.imageWithRenderingMode(mode));
    view.setImage(image.as_deref());
}

/// Flutter's `BoxFit` as the content mode for the view's current size.
pub(crate) fn apply_fit(view: &UIView, fit: i64, natural: Option<Size>) {
    let b = view.bounds().size;
    let (vw, vh) = (b.width as f32, b.height as f32);
    let (iw, ih) = natural.map_or((1.0, 1.0), |s| (s.width.max(1.0), s.height.max(1.0)));
    let cover_wins = |a: f32, b: f32| a >= b;
    let mode = match fit {
        0 => UIViewContentMode::ScaleToFill,
        1 => UIViewContentMode::ScaleAspectFit,
        2 => UIViewContentMode::ScaleAspectFill,
        // Fit the width: covers when the width needs the larger scale.
        3 if cover_wins(vw / iw, vh / ih) => UIViewContentMode::ScaleAspectFill,
        3 => UIViewContentMode::ScaleAspectFit,
        4 if cover_wins(vh / ih, vw / iw) => UIViewContentMode::ScaleAspectFill,
        4 => UIViewContentMode::ScaleAspectFit,
        5 => UIViewContentMode::Center,
        _ if iw > vw || ih > vh => UIViewContentMode::ScaleAspectFit,
        _ => UIViewContentMode::Center,
    };
    view.setContentMode(mode);
}
