//! Native context menus (NSMenu) for the app's own UI.

use std::cell::{Cell, RefCell};

use objc2::{
    class, msg_send,
    runtime::{AnyClass, AnyObject, Bool, ClassBuilder, Sel},
    sel,
};

use super::native::{CGPoint, CGRect};
use crate::MenuItem;

thread_local! {
    /// The tag of the item picked in the menu that is open, if any.
    static PICKED: Cell<Option<isize>> = const { Cell::new(None) };
    static PENDING: RefCell<Vec<Box<dyn FnOnce()>>> = const { RefCell::new(Vec::new()) };
}

/// Runs `run` on a later run loop turn, with nothing borrowed.
pub(super) fn popup_soon(run: impl FnOnce() + 'static) {
    use core_foundation::runloop::{kCFRunLoopCommonModes, CFRunLoop, CFRunLoopTimer, CFRunLoopTimerContext};
    PENDING.with(|p| p.borrow_mut().push(Box::new(run)));
    extern "C" fn fire(_timer: core_foundation::runloop::CFRunLoopTimerRef, _info: *mut std::ffi::c_void) {
        for run in PENDING.with(|p| std::mem::take(&mut *p.borrow_mut())) {
            run();
        }
    }
    let mut context = CFRunLoopTimerContext {
        version: 0,
        info: std::ptr::null_mut(),
        retain: None,
        release: None,
        copyDescription: None,
    };
    let now = unsafe { core_foundation::date::CFAbsoluteTimeGetCurrent() };
    let timer = CFRunLoopTimer::new(now, 0., 0, 0, fire, &mut context);
    unsafe { CFRunLoop::get_main().add_timer(&timer, kCFRunLoopCommonModes) };
}

/// The object every item's action goes to; it records the item's tag.
fn target() -> *mut AnyObject {
    thread_local! {
        static TARGET: Cell<*mut AnyObject> = const { Cell::new(std::ptr::null_mut()) };
    }
    TARGET.with(|t| {
        if t.get().is_null() {
            unsafe extern "C-unwind" fn pick(_this: *mut AnyObject, _cmd: Sel, item: *mut AnyObject) {
                let tag: isize = unsafe { msg_send![item, tag] };
                PICKED.with(|p| p.set(Some(tag)));
            }
            let class: &AnyClass = match ClassBuilder::new(c"BaaMenuTarget", class!(NSObject)) {
                Some(mut builder) => {
                    unsafe {
                        builder.add_method(
                            sel!(pick:),
                            pick as unsafe extern "C-unwind" fn(*mut AnyObject, Sel, *mut AnyObject),
                        )
                    };
                    builder.register()
                }
                None => AnyClass::get(c"BaaMenuTarget").expect("registered"),
            };
            let object: *mut AnyObject = unsafe { msg_send![class, new] };
            t.set(object);
        }
        t.get()
    })
}

fn ns_string(text: &str) -> *mut AnyObject {
    let text = std::ffi::CString::new(text.replace('\0', "")).unwrap_or_default();
    unsafe { msg_send![class!(NSString), stringWithUTF8String: text.as_ptr()] }
}

/// An NSMenu for `items`; picked items report their index in `tags`.
fn build(items: &[MenuItem], tags: &mut Vec<usize>) -> *mut AnyObject {
    unsafe {
        let menu: *mut AnyObject = msg_send![class!(NSMenu), alloc];
        let menu: *mut AnyObject = msg_send![menu, initWithTitle: ns_string("")];
        let _: () = msg_send![menu, setAutoenablesItems: Bool::NO];
        for item in items {
            let entry: *mut AnyObject = match item {
                MenuItem::Separator => msg_send![class!(NSMenuItem), separatorItem],
                MenuItem::Action { label, enabled, checked, id } => {
                    let entry: *mut AnyObject = msg_send![class!(NSMenuItem), alloc];
                    let entry: *mut AnyObject = msg_send![entry, initWithTitle: ns_string(label), action: sel!(pick:), keyEquivalent: ns_string("")];
                    let _: () = msg_send![entry, setTarget: target()];
                    let _: () = msg_send![entry, setTag: tags.len() as isize];
                    tags.push(*id);
                    let _: () = msg_send![entry, setEnabled: Bool::new(*enabled)];
                    let _: () = msg_send![entry, setState: *checked as isize];
                    let _: *mut AnyObject = msg_send![entry, autorelease];
                    entry
                }
                MenuItem::Submenu { label, items } => {
                    let entry: *mut AnyObject = msg_send![class!(NSMenuItem), alloc];
                    let entry: *mut AnyObject = msg_send![entry, initWithTitle: ns_string(label), action: None::<Sel>, keyEquivalent: ns_string("")];
                    let sub = build(items, tags);
                    let _: () = msg_send![entry, setSubmenu: sub];
                    let _: *mut AnyObject = msg_send![entry, autorelease];
                    entry
                }
            };
            let _: () = msg_send![menu, addItem: entry];
        }
        let _: *mut AnyObject = msg_send![menu, autorelease];
        menu
    }
}

/// Shows `items` at `(x, y)` (window coordinates, from the top left) over
/// `view`, until the menu closes; the picked item's id.
pub(super) fn popup(view: *mut AnyObject, x: f32, y: f32, items: &[MenuItem]) -> Option<usize> {
    if view.is_null() || items.is_empty() {
        return None;
    }
    let mut tags = Vec::new();
    let menu = build(items, &mut tags);
    PICKED.with(|p| p.set(None));
    unsafe {
        let flipped: Bool = msg_send![view, isFlipped];
        let bounds: CGRect = msg_send![view, bounds];
        let at = CGPoint { x: x as f64, y: if flipped.as_bool() { y as f64 } else { bounds.size.height - y as f64 } };
        let _: Bool = msg_send![menu, popUpMenuPositioningItem: std::ptr::null_mut::<AnyObject>(), atLocation: at, inView: view];
    }
    PICKED.with(|p| p.take()).and_then(|tag| tags.get(tag as usize).copied())
}
