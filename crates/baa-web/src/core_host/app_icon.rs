use objc2::{
    class,
    encode::{Encode, Encoding, RefEncode},
    msg_send,
    rc::{Allocated, Retained},
    runtime::AnyObject,
};

use super::{
    native::{CGRect, CGSize},
    webkit::ns_string,
};

#[repr(C)]
struct CGImage(std::ffi::c_void);
unsafe impl RefEncode for CGImage {
    const ENCODING_REF: Encoding = Encoding::Pointer(&Encoding::Struct("CGImage", &[]));
}
unsafe impl RefEncode for CGRect {
    const ENCODING_REF: Encoding = Encoding::Pointer(&Self::ENCODING);
}

/// The icon of the app with this bundle id, as a 128-pixel PNG; `None` when it is not installed.
pub fn app_icon(bundle: &str) -> Option<Vec<u8>> {
    const PNG: usize = 4;
    let none = std::ptr::null_mut::<AnyObject>();
    // SAFETY: AppKit calls with the documented types; `image` is borrowed from `icon`, which outlives it.
    unsafe {
        let workspace: Retained<AnyObject> = msg_send![class!(NSWorkspace), sharedWorkspace];
        let url: Option<Retained<AnyObject>> = msg_send![&*workspace, URLForApplicationWithBundleIdentifier: &*ns_string(bundle)];
        let path: Option<Retained<AnyObject>> = msg_send![&*url?, path];
        let icon: Retained<AnyObject> = msg_send![&*workspace, iconForFile: &*path?];
        let _: () = msg_send![&*icon, setSize: CGSize { width: 128., height: 128. }];
        let image: *mut CGImage = msg_send![&*icon, CGImageForProposedRect: std::ptr::null_mut::<CGRect>(), context: none, hints: none];
        if image.is_null() {
            return None;
        }
        let rep: Allocated<AnyObject> = msg_send![class!(NSBitmapImageRep), alloc];
        let rep: Retained<AnyObject> = msg_send![rep, initWithCGImage: image];
        let options: Retained<AnyObject> = msg_send![class!(NSDictionary), dictionary];
        let png: Option<Retained<AnyObject>> = msg_send![&*rep, representationUsingType: PNG, properties: &*options];
        let png = png?;
        let bytes: *const std::ffi::c_void = msg_send![&*png, bytes];
        let len: usize = msg_send![&*png, length];
        Some(std::slice::from_raw_parts(bytes.cast::<u8>(), len).to_vec())
    }
}
