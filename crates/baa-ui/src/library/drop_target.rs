//! What is dragged over the sidebar from a page or another app. gpui hears only of files, so a
//! view of our own takes the rest; it hands files to gpui's window as if it were not there.

use super::shelf::{text_thing, Dragged};
use baa_model::Thing;
use futures::channel::mpsc::UnboundedSender;
use gpui::{Bounds, Pixels, Window};
use objc2::{
    define_class,
    encode::{Encode, Encoding},
    extern_class, msg_send,
    rc::Retained,
    runtime::{AnyObject, NSObject},
    AnyThread, DefinedClass, Message,
};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

#[repr(C)]
#[derive(Clone, Copy, PartialEq)]
struct Rect {
    origin: Point,
    size: Point,
}

#[repr(C)]
#[derive(Clone, Copy, PartialEq)]
struct Point(f64, f64);

unsafe impl Encode for Point {
    const ENCODING: Encoding = Encoding::Struct("CGPoint", &[f64::ENCODING, f64::ENCODING]);
}

unsafe impl Encode for Rect {
    const ENCODING: Encoding = Encoding::Struct(
        "CGRect",
        &[Point::ENCODING, Encoding::Struct("CGSize", &[f64::ENCODING, f64::ENCODING])],
    );
}

/// NSDragOperation.
const COPY: usize = 1;
const LINK: usize = 2;
const NS_WINDOW_BELOW: isize = -1;

const FILES: &str = "NSFilenamesPboardType";
/// What `put_on_shelf` can read, as it is before what another app made of it.
const PICTURES: [&str; 5] = ["public.jpeg", "org.webmproject.webp", "com.compuserve.gif", "public.png", "public.tiff"];
const URL: &str = "public.url";
const URL_NAME: &str = "public.url-name";
const TEXT: &str = "public.utf8-plain-text";

extern_class!(
    #[unsafe(super(NSObject))]
    struct NSView;
);

define_class!(
    #[unsafe(super(NSView))]
    #[name = "BaaShelfDropView"]
    #[ivars = UnboundedSender<Dragged>]
    struct DropView;

    impl DropView {
        #[unsafe(method(draggingEntered:))]
        fn entered(&self, info: &AnyObject) -> usize {
            if has_files(info) {
                return unsafe { msg_send![&*self.window(), draggingEntered: info] };
            }
            let operation = self.operation(info);
            if operation != 0 {
                self.tell(Dragged::Over(true));
            }
            operation
        }

        #[unsafe(method(draggingUpdated:))]
        fn updated(&self, info: &AnyObject) -> usize {
            if has_files(info) {
                return unsafe { msg_send![&*self.window(), draggingUpdated: info] };
            }
            self.operation(info)
        }

        #[unsafe(method(draggingExited:))]
        fn exited(&self, info: Option<&AnyObject>) {
            match info {
                Some(info) if has_files(info) => unsafe { msg_send![&*self.window(), draggingExited: info] },
                _ => self.tell(Dragged::Over(false)),
            }
        }

        #[unsafe(method(performDragOperation:))]
        fn perform(&self, info: &AnyObject) -> bool {
            if has_files(info) {
                return unsafe { msg_send![&*self.window(), performDragOperation: info] };
            }
            let own = source(info).is_some();
            let put = read(&pasteboard(info), own);
            let taken = put.is_some();
            self.tell(put.unwrap_or(Dragged::Over(false)));
            taken
        }

        #[unsafe(method(concludeDragOperation:))]
        fn conclude(&self, info: Option<&AnyObject>) {
            if let Some(info) = info.filter(|i| has_files(i)) {
                unsafe { msg_send![&*self.window(), concludeDragOperation: info] }
            }
        }
    }
);

impl DropView {
    /// It is only asked about a drag while it is in one.
    fn window(&self) -> Retained<AnyObject> {
        unsafe { msg_send![self, window] }
    }

    fn tell(&self, dragged: Dragged) {
        self.ivars().unbounded_send(dragged).ok();
    }

    /// A drag from another baa window is refused: that one may be incognito.
    fn operation(&self, info: &AnyObject) -> usize {
        let from: Option<Retained<AnyObject>> = source(info).and_then(|source| unsafe {
            let is_view: bool = msg_send![&*source, isKindOfClass: objc2::class!(NSView)];
            if is_view { msg_send![&*source, window] } else { None }
        });
        let other = source(info).is_some() && from.is_none_or(|w| !std::ptr::eq(&*w, &*self.window()));
        if other || first_type(&pasteboard(info), &taken()).is_none() {
            return 0;
        }
        let allowed: usize = unsafe { msg_send![info, draggingSourceOperationMask] };
        if allowed & COPY != 0 { COPY } else { allowed & LINK }
    }
}

fn taken() -> Vec<&'static str> {
    [&PICTURES[..], &[URL, TEXT]].concat()
}

fn pasteboard(info: &AnyObject) -> Retained<AnyObject> {
    unsafe { msg_send![info, draggingPasteboard] }
}

/// What began the drag, when it was this app.
fn source(info: &AnyObject) -> Option<Retained<AnyObject>> {
    unsafe { msg_send![info, draggingSource] }
}

fn has_files(info: &AnyObject) -> bool {
    first_type(&pasteboard(info), &[FILES]).is_some()
}

fn ns_string(text: &str) -> Retained<AnyObject> {
    let text = std::ffi::CString::new(text).unwrap_or_default();
    unsafe { msg_send![objc2::class!(NSString), stringWithUTF8String: text.as_ptr()] }
}

fn first_type(from: &AnyObject, types: &[&str]) -> Option<Retained<AnyObject>> {
    unsafe {
        let list: Retained<AnyObject> = msg_send![objc2::class!(NSMutableArray), array];
        for t in types {
            let _: () = msg_send![&*list, addObject: &*ns_string(t)];
        }
        msg_send![from, availableTypeFromArray: &*list]
    }
}

fn string(from: &AnyObject, kind: &str) -> Option<String> {
    unsafe {
        let text: Option<Retained<AnyObject>> = msg_send![from, stringForType: &*ns_string(kind)];
        let text = text?;
        let bytes: *const std::ffi::c_char = msg_send![&*text, UTF8String];
        (!bytes.is_null()).then(|| std::ffi::CStr::from_ptr(bytes).to_string_lossy().into_owned())
    }
}

fn data(from: &AnyObject, kind: &str) -> Option<Vec<u8>> {
    unsafe {
        let data: Option<Retained<AnyObject>> = msg_send![from, dataForType: &*ns_string(kind)];
        let data = data?;
        let (bytes, len): (*const std::ffi::c_void, usize) = (msg_send![&*data, bytes], msg_send![&*data, length]);
        (!bytes.is_null()).then(|| std::slice::from_raw_parts(bytes.cast::<u8>(), len).to_vec())
    }
}

fn read(from: &AnyObject, own: bool) -> Option<Dragged> {
    let title = || string(from, URL_NAME).unwrap_or_default();
    let (thing, title) = if let Some(bytes) = PICTURES.iter().find_map(|kind| data(from, kind)) {
        (Thing::Image(bytes), title())
    } else if let Some(url) = string(from, URL).filter(|u| baa_model::is_web(u)) {
        (Thing::Link(url), title())
    } else {
        (text_thing(&string(from, TEXT)?)?, String::new())
    };
    Some(Dragged::Put { thing, title, own })
}

pub(crate) struct DropTarget {
    view: Retained<DropView>,
    gpui_view: Retained<AnyObject>,
}

impl DropTarget {
    /// Under gpui's view, as the pages are: AppKit asks the topmost view that takes the type, and
    /// the mouse stays gpui's.
    pub(crate) fn new(window: &Window, tell: UnboundedSender<Dragged>) -> Option<Self> {
        let Ok(RawWindowHandle::AppKit(handle)) = HasWindowHandle::window_handle(window).map(|h| h.as_raw()) else {
            return None;
        };
        // SAFETY: gpui's own view, which lives as long as `window`, used in this call only.
        Self::below(unsafe { &*handle.ns_view.as_ptr().cast() }, tell)
    }

    fn below(gpui_view: &AnyObject, tell: UnboundedSender<Dragged>) -> Option<Self> {
        unsafe {
            let content: Option<Retained<AnyObject>> = msg_send![gpui_view, superview];
            let content = content?;
            let view = DropView::alloc().set_ivars(tell);
            let view: Retained<DropView> = msg_send![super(view), init];
            let types: Retained<AnyObject> = msg_send![objc2::class!(NSMutableArray), array];
            for t in [&[FILES], &taken()[..]].concat() {
                let _: () = msg_send![&*types, addObject: &*ns_string(t)];
            }
            let _: () = msg_send![&*view, registerForDraggedTypes: &*types];
            let _: () = msg_send![&*content, addSubview: &*view, positioned: NS_WINDOW_BELOW, relativeTo: gpui_view];
            Some(Self { view, gpui_view: gpui_view.retain() })
        }
    }

    /// Above the pages opened since, where it lies over them.
    fn raise(&self, content: &AnyObject) {
        unsafe {
            let views: Retained<AnyObject> = msg_send![content, subviews];
            let at: usize = msg_send![&*views, indexOfObject: &*self.gpui_view];
            let count: usize = msg_send![&*views, count];
            if at == 0 || at >= count {
                return;
            }
            let top: Retained<AnyObject> = msg_send![&*views, objectAtIndex: at - 1];
            if !std::ptr::addr_eq(&*top, &*self.view) {
                let _: () = msg_send![content, addSubview: &*self.view, positioned: NS_WINDOW_BELOW, relativeTo: &*self.gpui_view];
            }
        }
    }

    /// Over `bounds`, in gpui's window coordinates; `over_page` where a page is there too.
    pub(crate) fn place(&self, bounds: Bounds<Pixels>, over_page: bool) {
        let px = |p: Pixels| f32::from(p) as f64;
        unsafe {
            let content: Option<Retained<AnyObject>> = msg_send![&*self.view, superview];
            let Some(content) = content else { return };
            if over_page {
                self.raise(&content);
            }
            // The content view is not flipped: y grows upwards.
            let whole: Rect = msg_send![&*content, bounds];
            let at = Rect {
                origin: Point(px(bounds.origin.x), whole.size.1 - px(bounds.bottom())),
                size: Point(px(bounds.size.width), px(bounds.size.height)),
            };
            let was: Rect = msg_send![&*self.view, frame];
            if was != at {
                let _: () = msg_send![&*self.view, setFrame: at];
            }
        }
    }
}

impl Drop for DropTarget {
    fn drop(&mut self) {
        unsafe { msg_send![&*self.view, removeFromSuperview] }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A pasteboard of its own, never the user's.
    fn board(entries: &[(&str, &str)]) -> Retained<AnyObject> {
        unsafe {
            let board: Retained<AnyObject> = msg_send![objc2::class!(NSPasteboard), pasteboardWithUniqueName];
            let _: isize = msg_send![&*board, clearContents];
            for (kind, text) in entries {
                let set: bool = msg_send![&*board, setString: &*ns_string(text), forType: &*ns_string(kind)];
                assert!(set, "{kind}");
            }
            board
        }
    }

    fn put(entries: &[(&str, &str)], own: bool) -> Option<Dragged> {
        let board = board(entries);
        let read = read(&board, own);
        let _: () = unsafe { msg_send![&*board, releaseGlobally] };
        read
    }

    define_class!(
        #[unsafe(super(NSObject))]
        #[name = "BaaTestDraggingInfo"]
        #[ivars = Retained<AnyObject>]
        struct Info;

        impl Info {
            #[unsafe(method_id(draggingPasteboard))]
            fn pasteboard(&self) -> Retained<AnyObject> {
                self.ivars().clone()
            }

            #[unsafe(method_id(draggingSource))]
            fn source(&self) -> Option<Retained<AnyObject>> {
                None
            }

            #[unsafe(method(draggingSourceOperationMask))]
            fn mask(&self) -> usize {
                COPY | LINK
            }
        }
    );

    #[test]
    fn a_drag_from_another_app_is_taken_where_the_sidebar_is() {
        use gpui::{point, px, size};
        let view = |w, h| -> Retained<AnyObject> {
            let frame = Rect { origin: Point(0., 0.), size: Point(w, h) };
            unsafe {
                let view: objc2::rc::Allocated<AnyObject> = msg_send![objc2::class!(NSView), alloc];
                msg_send![view, initWithFrame: frame]
            }
        };
        let (content, gpui_view) = (view(800., 600.), view(800., 600.));
        let _: () = unsafe { msg_send![&*content, addSubview: &*gpui_view] };
        let (tell, mut told) = futures::channel::mpsc::unbounded();
        let target = DropTarget::below(&gpui_view, tell).unwrap();
        target.place(Bounds::new(point(px(0.), px(10.)), size(px(240.), px(580.))), false);
        let frame: Rect = unsafe { msg_send![&*target.view, frame] };
        assert!(frame == Rect { origin: Point(0., 10.), size: Point(240., 580.) });

        // A page opened since lies over it, until the sidebar floats over the page.
        let page = view(800., 600.);
        let _: () = unsafe { msg_send![&*content, addSubview: &*page, positioned: NS_WINDOW_BELOW, relativeTo: &*gpui_view] };
        let on_top = || {
            let views: Retained<AnyObject> = unsafe { msg_send![&*content, subviews] };
            let top: Retained<AnyObject> = unsafe { msg_send![&*views, objectAtIndex: 1usize] };
            std::ptr::addr_eq(&*top, &*target.view)
        };
        let edge = Bounds::new(point(px(0.), px(0.)), size(px(20.), px(600.)));
        target.place(edge, false);
        assert!(!on_top());
        target.place(edge, true);
        assert!(on_top());

        let board = board(&[(TEXT, "Two nights minimum")]);
        let info = Info::alloc().set_ivars(board.clone());
        let info: Retained<Info> = unsafe { msg_send![super(info), init] };
        let entered: usize = unsafe { msg_send![&*target.view, draggingEntered: &*info] };
        let updated: usize = unsafe { msg_send![&*target.view, draggingUpdated: &*info] };
        let _: () = unsafe { msg_send![&*target.view, draggingExited: &*info] };
        let taken: bool = unsafe { msg_send![&*target.view, performDragOperation: &*info] };
        let _: () = unsafe { msg_send![&*target.view, concludeDragOperation: &*info] };
        assert_eq!((entered, updated, taken), (COPY, COPY, true));
        let _: () = unsafe { msg_send![&*board, releaseGlobally] };
        let said: Vec<_> = std::iter::from_fn(|| told.try_recv().ok()).collect();
        let put = Dragged::Put { thing: Thing::Text("Two nights minimum".into()), title: String::new(), own: false };
        assert_eq!(said, [Dragged::Over(true), Dragged::Over(false), put]);

        drop(target);
        let left: Retained<AnyObject> = unsafe { msg_send![&*content, subviews] };
        let left: usize = unsafe { msg_send![&*left, count] };
        assert_eq!(left, 2, "gone with the sidebar");
    }

    #[test]
    fn a_drag_is_read_as_a_picture_a_link_or_text() {
        let dragged = |thing, title: &str| Some(Dragged::Put { thing, title: title.into(), own: true });
        let link = [(URL, "https://a.test/x"), (URL_NAME, "A page"), (TEXT, "https://a.test/x")];
        assert_eq!(put(&link, true), dragged(Thing::Link("https://a.test/x".into()), "A page"));

        // As Chromium writes a picture that is a link: its bytes, under their own type.
        let picture = [(URL, "https://a.test/x"), (URL_NAME, "A cabin"), ("public.jpeg", "bytes")];
        assert_eq!(put(&picture, true), dragged(Thing::Image(b"bytes".to_vec()), "A cabin"));

        assert_eq!(put(&[(TEXT, "Two nights minimum")], true), dragged(Thing::Text("Two nights minimum".into()), ""));
        let script = [(URL, "javascript:alert(1)"), (TEXT, "Click")];
        assert_eq!(put(&script, true), dragged(Thing::Text("Click".into()), ""), "never a link that is not http(s)");
        assert_eq!(put(&[("public.html", "<b>x</b>")], true), None);
    }
}
