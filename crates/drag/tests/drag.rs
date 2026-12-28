//! What a file drag hands over, as far as that can be asked without a hand on the
//! mouse: the files on the pasteboard, the operations offered, the picture in
//! hand, what each part of a window answers, and that the window hears the button
//! come up.
//!
//! No event is posted and the pointer is never moved. The pictures are left in
//! `$ZEMACS_DRAG_SHOTS`, when that is set, for a person to look at.
//!
//! `ZEMACS_DRAG_SESSION=1` also begins and ends a real dragging session. That is
//! for the person at the machine to ask for: AppKit is told to accept a drop
//! nowhere, but a session is on the one drag pasteboard there is, and follows the
//! one pointer.
//!
//! `harness = false`, so this is an ordinary program on the main thread.

fn main() {
    #[cfg(target_os = "macos")]
    mac::run();
}

#[cfg(target_os = "macos")]
mod mac {
    use std::path::{Path, PathBuf};
    use std::process::Command;
    use zemacs_drag::probe::{self, COPY, DELETE, GENERIC, LINK, MOVE};
    use zemacs_drag::{carry, light, Ended, File, Look, Rect, Spot, Takes, Window};

    const DARK: Look = Look {
        paper: [0.13, 0.14, 0.19],
        ink: [0.86, 0.90, 1.00],
        edge: [0.28, 0.30, 0.38],
        accent: [0.51, 0.75, 1.00],
    };
    const LIGHT: Look = Look {
        paper: [0.98, 0.97, 0.94],
        ink: [0.20, 0.20, 0.24],
        edge: [0.80, 0.79, 0.76],
        accent: [0.10, 0.45, 0.85],
    };

    pub fn run() {
        let dir = std::env::temp_dir().canonicalize().unwrap().join(format!("zemacs-drag-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("a directory")).unwrap();

        // A window like the editor's, never shown, and not an application in the dock.
        sdl3::hint::set("SDL_MAC_BACKGROUND_APP", "1");
        let sdl = sdl3::init().unwrap();
        let video = sdl.video().unwrap();
        let sdl_window = video.window("drag", 600, 400).hidden().high_pixel_density().build().unwrap();
        let window = native(&sdl_window);
        assert!(!window.is_null(), "SDL has no NSWindow for its window");

        the_pasteboard_holds_every_file_by_its_own_name(&dir);
        what_is_offered_never_asks_us_to_delete();
        each_part_of_a_window_answers_for_itself(window);
        the_light_comes_and_goes(window);
        the_window_hears_a_button_come_up_from_a_call(&sdl, window);
        nothing_begins_with_the_button_up(window, &dir);
        the_pictures(&dir);
        if std::env::var_os("ZEMACS_DRAG_SESSION").is_some() {
            a_session_runs_to_its_end_and_the_button_comes_up(&sdl, window, &dir);
        } else {
            println!("skipped: a real session (ZEMACS_DRAG_SESSION=1 runs one)");
        }
        std::fs::remove_dir_all(&dir).unwrap();
        println!("ok");
    }

    fn native(window: &sdl3::video::Window) -> Window {
        use sdl3::sys::{properties::SDL_GetPointerProperty, video::*};
        unsafe {
            let props = SDL_GetWindowProperties(window.raw());
            SDL_GetPointerProperty(props, SDL_PROP_WINDOW_COCOA_WINDOW_POINTER, std::ptr::null_mut())
        }
    }

    fn file(path: PathBuf) -> File {
        File { directory: path.is_dir(), path, row: Some(Rect { x: 40.0, y: 60.0, w: 90.0, h: 20.0 }) }
    }

    /// Read back by a second process, which is what a browser is.
    fn the_pasteboard_holds_every_file_by_its_own_name(dir: &Path) {
        let names = ["plain.txt", "two words & more.pdf", "naïve café 漢字.md", "50% off #1?.png", "a directory"];
        for name in &names[..4] {
            std::fs::write(dir.join(name), name).unwrap();
        }
        let board = format!("zemacs-drag-test-{}", std::process::id());
        let files: Vec<File> = names.iter().map(|n| file(dir.join(n))).collect();
        assert!(probe::write(&board, &files));
        let script = format!(
            "ObjC.import('AppKit');
             const b = $.NSPasteboard.pasteboardWithName('{board}');
             const urls = b.readObjectsForClassesOptions($([$.NSURL.class]), $());
             const paths = ObjC.deepUnwrap(b.propertyListForType('NSFilenamesPboardType')) || [];
             const out = [];
             for (let i = 0; i < urls.count; i++) out.push(ObjC.unwrap(urls.objectAtIndex(i).path)
                 + '|' + urls.objectAtIndex(i).isFileURL + '|' + urls.objectAtIndex(i).hasDirectoryPath);
             b.releaseGlobally;
             out.join('\\n') + '\\n--\\n' + paths.join('\\n');"
        );
        let out = Command::new("osascript").args(["-l", "JavaScript", "-e", &script]).output().unwrap();
        let said = String::from_utf8(out.stdout).unwrap();
        println!("the pasteboard:\n{said}{}", String::from_utf8_lossy(&out.stderr));
        let (urls, old) = said.trim_end().split_once("\n--\n").expect("two lists");
        let paths: Vec<String> = names.iter().map(|n| dir.join(n).to_string_lossy().into_owned()).collect();
        let wanted: Vec<String> =
            paths.iter().map(|p| format!("{p}|true|{}", Path::new(p).is_dir())).collect();
        assert_eq!(nfc(urls), nfc(&wanted.join("\n")));
        // The older type, which SDL, Java and many a web view still ask for.
        assert_eq!(nfc(old), nfc(&paths.join("\n")));
    }

    /// macOS spells an accent as a letter and a mark; the disk finds either.
    fn nfc(text: &str) -> String {
        text.replace("i\u{308}", "ï").replace("e\u{301}", "é")
    }

    fn what_is_offered_never_asks_us_to_delete() {
        let (outside, inside) = (probe::offers(true), probe::offers(false));
        println!("offered: outside {outside:#x}, inside {inside:#x}");
        // What a browser takes; and what Finder moves by, with its keys.
        assert_eq!(outside, COPY | MOVE | GENERIC | LINK);
        assert_eq!(inside, COPY | MOVE | GENERIC);
        assert_eq!((outside | inside) & DELETE, 0);
    }

    fn each_part_of_a_window_answers_for_itself(window: Window) {
        let row = |y: f64| Rect { x: 8.0, y, w: 284.0, h: 20.0 };
        let half = |x: f64| Rect { x, y: 0.0, w: 300.0, h: 400.0 };
        let spot = |rect, takes| Spot { window: 0, rect, takes };
        let spots = [
            spot(row(100.0), Takes::Files),
            spot(half(0.0), Takes::Nothing),
            spot(half(300.0), Takes::Names),
            // Another window's, at a point this one has too.
            Spot { window: 1, rect: half(0.0), takes: Takes::Files },
        ];
        let at = |offered, x, y| probe::drop_at(window, &spots, DARK.accent, offered, (x, y), None);
        let all = COPY | MOVE | GENERIC;
        assert_eq!(at(all, 50.0, 110.0), (MOVE, Some((0, false))), "a directory's row takes them");
        assert_eq!(at(COPY, 50.0, 110.0), (COPY, Some((0, true))), "...and with ⌥, copies");
        assert_eq!(at(GENERIC, 50.0, 110.0), (GENERIC, Some((0, false))), "...and with ⌘, moves");
        assert_eq!(at(all, 50.0, 90.0), (0, None), "a row above it does not");
        assert_eq!(at(all, 50.0, 121.0), (0, None), "nor the one below");
        assert_eq!(at(all, 450.0, 110.0), (GENERIC, Some((2, false))), "a terminal asks what they are called");
        assert_eq!(at(all, 650.0, 110.0), (0, None), "past the edge of the window");
        if let Some(shots) = shots() {
            probe::drop_at(window, &spots, DARK.accent, all, (50.0, 110.0), Some(&shots.join("lit-row.png")));
        }
    }

    fn the_light_comes_and_goes(window: Window) {
        unsafe {
            light(window, Some(Rect { x: 8.0, y: 8.0, w: 100.0, h: 20.0 }), DARK.accent);
            light(window, Some(Rect { x: 8.0, y: 28.0, w: 100.0, h: 20.0 }), DARK.accent);
            light(window, None, DARK.accent);
            light(window, None, DARK.accent);
            light(std::ptr::null_mut(), None, DARK.accent);
        }
    }

    /// macOS would take it for a drop on whatever is under the pointer.
    fn nothing_begins_with_the_button_up(window: Window, dir: &Path) {
        if probe::in_use() {
            return println!("skipped: somebody is at the mouse");
        }
        let files = [file(dir.join("plain.txt"))];
        let none = std::ptr::null_mut();
        assert_eq!(unsafe { carry(&[window], 0, &files, 0, &[], &DARK, (50.0, 70.0)) }, None);
        assert_eq!(unsafe { carry(&[none], 0, &files, 0, &[], &DARK, (50.0, 70.0)) }, None);
        assert_eq!(unsafe { carry(&[window], 0, &[], 0, &[], &DARK, (50.0, 70.0)) }, None);
    }

    fn the_pictures(dir: &Path) {
        let shots = shots().unwrap_or_else(|| dir.to_path_buf());
        // A photograph, tall enough that its shape shows.
        let photo = dir.join("holiday photo.png");
        let mut ppm = b"P6 90 60 255\n".to_vec();
        ppm.extend((0..60u32).flat_map(|y| (0..90u32).flat_map(move |x| [(x * 2) as u8, 90 + y as u8 * 2, 200])));
        std::fs::write(dir.join("photo.ppm"), ppm).unwrap();
        let mut sips = Command::new("sips");
        sips.args(["-s", "format", "png"]).arg(dir.join("photo.ppm")).arg("--out").arg(&photo);
        assert!(sips.output().unwrap().status.success());
        std::fs::write(dir.join("not really.png"), "text").unwrap();
        let long = "a report with a name so long that no card could ever hold the whole of it, final version.pdf";
        std::fs::write(dir.join(long), "x").unwrap();
        for (shot, name) in [
            ("card-text", "plain.txt"),
            ("card-photo", "holiday photo.png"),
            ("card-directory", "a directory"),
            ("card-long", long),
            ("card-broken-image", "not really.png"),
        ] {
            for (theme, look) in [("dark", &DARK), ("light", &LIGHT)] {
                let png = shots.join(format!("{shot}-{theme}.png"));
                assert!(probe::picture(&file(dir.join(name)), look, &png), "{name}");
                assert!(std::fs::metadata(&png).unwrap().len() > 1000, "{name} is a picture of nothing");
            }
        }
    }

    fn shots() -> Option<PathBuf> {
        std::env::var_os("ZEMACS_DRAG_SHOTS").map(PathBuf::from)
    }

    fn held() -> bool {
        unsafe { sdl3::sys::mouse::SDL_GetMouseState(std::ptr::null_mut(), std::ptr::null_mut()).0 & 1 == 1 }
    }

    /// AppKit's loop eats the event that ends a drag, and `carry` makes up for it by
    /// calling the view. That SDL believes a call is what this holds down.
    fn the_window_hears_a_button_come_up_from_a_call(sdl: &sdl3::Sdl, window: Window) {
        sdl.event_pump().unwrap().pump_events();
        probe::button(window, true);
        assert!(held(), "the window heard the press");
        probe::button(window, false);
        assert!(!held(), "the window heard the button come up");
    }

    /// The drag as AppKit runs it. With no button down it is over as soon as it has
    /// begun, and that is the point: begun, ended, back in our own hands, and SDL
    /// told that the button came up.
    fn a_session_runs_to_its_end_and_the_button_comes_up(sdl: &sdl3::Sdl, window: Window, dir: &Path) {
        if probe::in_use() {
            return println!("skipped: somebody is at the mouse");
        }
        sdl.event_pump().unwrap().pump_events();
        probe::button(window, true);
        assert!(held(), "the window heard the press");
        probe::rehearse(true);
        let files = [file(dir.join("plain.txt")), file(dir.join("a directory"))];
        let start = std::time::Instant::now();
        let ended = unsafe { carry(&[window], 0, &files, 1, &[], &DARK, (50.0, 70.0)) };
        println!("a session: {ended:?} in {:?}", start.elapsed());
        probe::rehearse(false);
        assert_eq!(ended, Some(Ended::Back), "nothing may take it, so it goes back");
        assert!(!held(), "the window heard the button come up");
    }
}
