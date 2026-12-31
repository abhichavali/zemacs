//! The window's own title bar, where it is ours to draw: on macOS the page runs up
//! under a bar made transparent, its three lights stand in the middle of our strip,
//! and the strip is what the window is moved by. `titlebar.m` is the AppKit of it.
//!
//! Everywhere else, and under the dummy driver, there is no window of that kind: the
//! system draws its bar, if it has one, and the strip is only a strip.

use super::*;
use std::ffi::c_void;

#[cfg(target_os = "macos")]
extern "C" {
    fn zemacs_titlebar_keep(window: *mut c_void, height: f64, taken: *const f64, n: usize, ground: *const f64, dark: bool) -> f64;
    fn zemacs_titlebar_drop(window: *mut c_void);
}

/// Hold `window` to a strip `height` points tall in `ground`, with something to click
/// in each stretch of `taken`. Answers how many points at its left are the lights'.
///
/// Every frame, and not once: SDL gives a window its style back when it comes out of
/// full screen. It costs three microseconds.
pub(crate) fn keep(window: *mut c_void, height: f32, taken: &[(f32, f32)], ground: [f32; 3]) -> f32 {
    if window.is_null() {
        return 0.0;
    }
    #[cfg(target_os = "macos")]
    unsafe {
        let taken: Vec<f64> = taken.iter().flat_map(|&(a, b)| [f64::from(a), f64::from(b)]).collect();
        let dark = luma(ground) < 0.5;
        zemacs_titlebar_keep(window, height.into(), taken.as_ptr(), taken.len(), ground.map(f64::from).as_ptr(), dark) as f32
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (height, taken, ground);
        0.0
    }
}

/// The window is about to be destroyed.
pub(crate) fn drop(window: *mut c_void) {
    #[cfg(target_os = "macos")]
    if !window.is_null() {
        unsafe { zemacs_titlebar_drop(window) }
    }
    #[cfg(not(target_os = "macos"))]
    let _ = window;
}
