//! Movements of system symbols. The Symbols framework has no bindings yet, so its classes are looked up at
//! runtime; without them, symbols change without a movement.

use objc2::msg_send;
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject};
use objc2_app_kit::{NSImage, NSImageView};

/// Shows a new symbol; the old one is drawn over into it.
pub(crate) fn replace(v: &NSImageView, i: &NSImage) {
    let Some(c) = AnyClass::get(c"NSSymbolReplaceContentTransition") else { return v.setImage(Some(i)) };
    // SAFETY: both methods exist since macOS 14 with these signatures.
    unsafe {
        let t: Option<Retained<AnyObject>> = msg_send![c, transition];
        match t {
            Some(t) => {
                let () = msg_send![v, setSymbolImage: i, withContentTransition: &*t];
            }
            None => v.setImage(Some(i)),
        }
    }
}
