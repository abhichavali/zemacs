//! Files carried out of a window by the pointer, to anything that takes files:
//! Finder, a page in a browser, a message being written, another window in here.
//!
//! [`carry`] is the whole drag, from the row it lifts off to wherever it was let
//! go. macOS does the carrying (`drag.m`); this says which files, what they look
//! like in hand, and what each part of our own windows would do with them. It
//! knows no editor and moves no file: it answers where they landed.
//!
//! [`light`] is the same light on a row for a drag that began somewhere else.
//!
//! Anywhere but on macOS there is no drag to begin: [`AVAILABLE`] says so.

use std::ffi::c_void;
use std::path::PathBuf;

/// Whether files can be dragged out of a window on this system at all.
pub const AVAILABLE: bool = cfg!(target_os = "macos");

/// An `NSWindow`, as SDL hands it out, or null.
pub type Window = *mut c_void;

/// Points from the top left corner of a window's content. Not pixels.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

/// A file in hand.
#[derive(Clone, Debug)]
pub struct File {
    pub path: PathBuf,
    pub directory: bool,
    /// What it lifts off, from its name on, and flies back to; `None` when it is
    /// not on screen.
    pub row: Option<Rect>,
}

/// Part of one of our windows, by its place in the list `carry` is given.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Spot {
    pub window: usize,
    pub rect: Rect,
    pub takes: Takes,
}

/// What a drop on a [`Spot`] would mean, which is what the pointer says there.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Takes {
    /// Nothing: let go there, the files fly back.
    Nothing,
    /// The files, moved or with ⌥ copied.
    Files,
    /// Only which files they are: a terminal types their names, an editor opens them.
    Names,
}

/// The theme's colours, red, green and blue from 0 to 1.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Look {
    pub paper: [f32; 3],
    pub ink: [f32; 3],
    pub edge: [f32; 3],
    pub accent: [f32; 3],
}

/// How a drag went.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ended {
    /// Nobody took them, and they flew back.
    Back,
    /// Another application did. What it did with them is its own affair.
    Taken,
    /// They were let go on the spot at this index, with ⌥ down for `copy`.
    Landed { spot: usize, copy: bool },
}

#[cfg(target_os = "macos")]
mod mac {
    use super::*;
    use std::ffi::{c_char, CString};
    use std::os::unix::ffi::OsStrExt;

    // `drag.m` declares the same four; the two must match.
    #[repr(C)]
    pub(crate) struct RawFile {
        path: *const c_char,
        directory: bool,
        row: Rect,
    }
    #[repr(C)]
    pub(crate) struct RawEnd {
        pub(crate) operation: std::ffi::c_ulong,
        pub(crate) spot: std::ffi::c_long,
        pub(crate) copy: bool,
    }

    extern "C" {
        fn zemacs_drag_carry(
            windows: *const Window,
            windowed: usize,
            from: usize,
            files: *const RawFile,
            count: usize,
            leader: usize,
            spots: *const Spot,
            spotted: usize,
            look: *const Look,
            x: f64,
            y: f64,
            end: *mut RawEnd,
        ) -> bool;
        fn zemacs_drag_light(window: Window, rect: Rect, accent: *const f32);
        fn zemacs_drag_unlight(window: Window);
        fn zemacs_drag_copying() -> bool;
    }

    /// `files` as C has them, for as long as the names beside them live. One with
    /// a NUL in its name, which no file has, is left out.
    pub(crate) fn raw(files: &[File]) -> (Vec<CString>, Vec<RawFile>) {
        let named = |f: &File| Some((CString::new(f.path.as_os_str().as_bytes()).ok()?, f.directory, f.row));
        let all: Vec<_> = files.iter().filter_map(named).collect();
        let raw = all
            .iter()
            .map(|(path, directory, row)| RawFile {
                path: path.as_ptr(),
                directory: *directory,
                row: row.unwrap_or_default(),
            })
            .collect();
        (all.into_iter().map(|(path, ..)| path).collect(), raw)
    }

    pub unsafe fn carry(
        windows: &[Window],
        from: usize,
        files: &[File],
        leader: usize,
        spots: &[Spot],
        look: &Look,
        at: (f64, f64),
    ) -> Option<Ended> {
        let (_names, raw) = raw(files);
        if windows.get(from).is_none_or(|w| w.is_null()) || raw.is_empty() {
            return None;
        }
        let mut end = RawEnd { operation: 0, spot: -1, copy: false };
        // Every pointer is to something that outlives the call, which returns
        // when the drag is over and everything that read them has gone.
        let began = zemacs_drag_carry(
            windows.as_ptr(),
            windows.len(),
            from,
            raw.as_ptr(),
            raw.len(),
            leader.min(raw.len() - 1),
            spots.as_ptr(),
            spots.len(),
            look,
            at.0,
            at.1,
            &mut end,
        );
        began.then_some(match (usize::try_from(end.spot), end.operation) {
            (Ok(spot), _) => Ended::Landed { spot, copy: end.copy },
            (_, 0) => Ended::Back,
            _ => Ended::Taken,
        })
    }

    pub unsafe fn light(window: Window, rect: Option<Rect>, accent: [f32; 3]) {
        match rect {
            _ if window.is_null() => {}
            Some(rect) => zemacs_drag_light(window, rect, accent.as_ptr()),
            None => zemacs_drag_unlight(window),
        }
    }

    pub fn copying() -> bool {
        unsafe { zemacs_drag_copying() }
    }
}

#[cfg(not(target_os = "macos"))]
mod none {
    use super::*;

    pub unsafe fn carry(
        _: &[Window],
        _: usize,
        _: &[File],
        _: usize,
        _: &[Spot],
        _: &Look,
        _: (f64, f64),
    ) -> Option<Ended> {
        None
    }
    pub unsafe fn light(_: Window, _: Option<Rect>, _: [f32; 3]) {}
    pub fn copying() -> bool {
        false
    }
}

#[cfg(target_os = "macos")]
use mac as os;
#[cfg(not(target_os = "macos"))]
use none as os;

/// Carry `files` from `windows[from]`, where the button went down at `at` with
/// `files[leader]` under it, until they are let go. `spots` are ours to be
/// dropped on, what is in front first; a point in none of them takes nothing.
///
/// **This returns when the drag is over**, which is as long as somebody holds the
/// button, so no lock may be held across it. AppKit has the thread meanwhile:
/// events and other threads go on, and nothing here is drawn.
///
/// `None` when there was no drag: no window, or a button that is already up,
/// which macOS would take for a drop on whatever is under the pointer.
///
/// # Safety
///
/// On the main thread, and every window alive or null.
pub unsafe fn carry(
    windows: &[Window],
    from: usize,
    files: &[File],
    leader: usize,
    spots: &[Spot],
    look: &Look,
    at: (f64, f64),
) -> Option<Ended> {
    os::carry(windows, from, files, leader, spots, look, at)
}

/// Light `rect` of `window`, and nothing else in it; `None` puts the light out.
///
/// # Safety
///
/// On the main thread, and the window alive or null.
pub unsafe fn light(window: Window, rect: Option<Rect>, accent: [f32; 3]) {
    os::light(window, rect, accent)
}

/// Whether ⌥ is down, which says that a drop is to be a copy.
pub fn copying() -> bool {
    os::copying()
}

/// What the test asks in place of a hand on the mouse. Never in the editor.
#[cfg(all(target_os = "macos", feature = "probe"))]
pub mod probe {
    use super::*;
    use std::ffi::{c_char, c_ulong, CString};
    use std::path::Path;

    extern "C" {
        fn zemacs_drag_test_rehearse(on: bool);
        fn zemacs_drag_test_write(pasteboard: *const c_char, files: *const mac::RawFile, count: usize) -> bool;
        fn zemacs_drag_test_picture(file: *const mac::RawFile, look: *const Look, png: *const c_char) -> bool;
        fn zemacs_drag_test_offers(outside: bool) -> c_ulong;
        fn zemacs_drag_test_drop(
            window: Window,
            spots: *const Spot,
            count: usize,
            accent: *const f32,
            offered: c_ulong,
            x: f64,
            y: f64,
            png: *const c_char,
            end: *mut mac::RawEnd,
        ) -> c_ulong;
        fn zemacs_drag_test_button(window: Window, down: bool);
        fn zemacs_drag_test_in_use() -> bool;
    }

    /// `NSDragOperation`'s bits.
    pub const COPY: u64 = 1;
    pub const LINK: u64 = 2;
    pub const GENERIC: u64 = 4;
    pub const MOVE: u64 = 16;
    pub const DELETE: u64 = 32;

    fn c(text: impl AsRef<Path>) -> CString {
        CString::new(text.as_ref().to_str().expect("a UTF-8 path")).expect("no NUL")
    }

    /// From here on [`carry`] needs no button, shows nothing and may be dropped
    /// nowhere.
    pub fn rehearse(on: bool) {
        unsafe { zemacs_drag_test_rehearse(on) }
    }

    /// Put what the drag would carry on the pasteboard called `name`.
    pub fn write(name: &str, files: &[File]) -> bool {
        let (_names, raw) = mac::raw(files);
        unsafe { zemacs_drag_test_write(c(name).as_ptr(), raw.as_ptr(), raw.len()) }
    }

    /// The picture of one file in hand, twice its size, as a PNG.
    pub fn picture(file: &File, look: &Look, png: &Path) -> bool {
        let (_names, raw) = mac::raw(std::slice::from_ref(file));
        unsafe { zemacs_drag_test_picture(raw.as_ptr(), look, c(png).as_ptr()) }
    }

    /// The operations offered, to another application or to ourselves.
    pub fn offers(outside: bool) -> u64 {
        unsafe { zemacs_drag_test_offers(outside) }
    }

    /// Hold files over a point of `window` with `offered` left after the keys, and
    /// let go: what was answered while they were held, and how it ended.
    pub fn drop_at(
        window: Window,
        spots: &[Spot],
        accent: [f32; 3],
        offered: u64,
        at: (f64, f64),
        png: Option<&Path>,
    ) -> (u64, Option<(usize, bool)>) {
        let png = png.map(c);
        let mut end = mac::RawEnd { operation: 0, spot: -1, copy: false };
        let said = unsafe {
            zemacs_drag_test_drop(
                window,
                spots.as_ptr(),
                spots.len(),
                accent.as_ptr(),
                offered,
                at.0,
                at.1,
                png.as_ref().map_or(std::ptr::null(), |p| p.as_ptr()),
                &mut end,
            )
        };
        (said, usize::try_from(end.spot).ok().map(|spot| (spot, end.copy)))
    }

    /// Tell the window's own code that the left button went down, or up.
    pub fn button(window: Window, down: bool) {
        unsafe { zemacs_drag_test_button(window, down) }
    }

    /// Somebody is at the mouse or the keyboard right now.
    pub fn in_use() -> bool {
        unsafe { zemacs_drag_test_in_use() }
    }
}
