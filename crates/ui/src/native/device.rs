//! Which iPhone this is, for the few looks that are one model's: the page
//! gets `data-device` on its root, which the CSS reads. So far only the
//! iPhone Duo, whose status bar stacks the clock over the icons in a tall
//! top-right corner (see base.css).

use std::ptr;

use dioxus::prelude::*;

/// The iPhone Duo's model identifier.
const DUO: &str = "iPhone19,4";

/// Marks the page with the device's name, once, if it's one the CSS knows.
pub fn use_device_attribute() {
    use_effect(|| {
        if model().as_deref() == Some(DUO) {
            document::eval("document.documentElement.dataset.device = 'duo';");
        }
    });
}

/// The model identifier, like "iPhone19,4".
fn model() -> Option<String> {
    // The simulator's `hw.machine` is the Mac's; it says which iPhone it's
    // being in this instead.
    if let Ok(model) = std::env::var("SIMULATOR_MODEL_IDENTIFIER") {
        return Some(model);
    }
    let name = c"hw.machine";
    let mut size = 0usize;
    // SAFETY: `name` is a NUL-terminated C string; with a null output
    // buffer, sysctlbyname only writes the value's length into `size`.
    if unsafe { libc::sysctlbyname(name.as_ptr(), ptr::null_mut(), &mut size, ptr::null_mut(), 0) } != 0 {
        return None;
    }
    let mut buf = vec![0u8; size];
    // SAFETY: `buf` is `size` bytes long, the length sysctlbyname gave
    // above, and `size` tells it so; it writes at most that many.
    if unsafe { libc::sysctlbyname(name.as_ptr(), buf.as_mut_ptr().cast(), &mut size, ptr::null_mut(), 0) } != 0 {
        return None;
    }
    buf.truncate(size);
    let text = String::from_utf8(buf).ok()?;
    Some(text.trim_end_matches('\0').to_owned())
}
