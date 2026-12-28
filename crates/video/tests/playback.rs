//! A film plays, stands still when it is told to, and is found again by a seek.
//!
//! The real player on the two films beside this file, which
//! `scripts/make_test_clip.m` draws: the white bar in one says what moment a
//! picture is from. Muted, always. A `main` of its own and not `#[test]`s,
//! because the player reports through the main thread's run loop.

#[cfg(not(target_os = "macos"))]
fn main() {
    let why = zemacs_video::Player::open(std::path::Path::new("clip.mp4")).err();
    assert_eq!(why.as_deref(), Some("video plays on macOS only"));
}

#[cfg(target_os = "macos")]
fn main() {
    mac::it_plays_stops_and_seeks();
    mac::it_ends_and_starts_again();
    mac::a_film_from_a_phone_held_upright_says_so();
    mac::a_file_that_is_not_a_film_says_why_and_so_does_one_that_is_not_there();
    println!("playback: ok");
}

#[cfg(target_os = "macos")]
mod mac {
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::{Duration, Instant};

    use zemacs_video::{pump, set_waker, Frame, Player, State};

    static WOKEN: AtomicUsize = AtomicUsize::new(0);

    fn open(path: &Path) -> Player {
        set_waker(|| {
            WOKEN.fetch_add(1, Ordering::Relaxed);
        });
        let player = Player::open(path).expect("a player");
        player.sound(100, true);
        player
    }

    fn film(name: &str) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests").join(name)
    }

    fn turn(time: Duration) {
        let until = Instant::now() + time;
        while Instant::now() < until {
            pump();
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn wait(player: &Player, what: &str, f: impl Fn(&State) -> bool) -> State {
        let until = Instant::now() + Duration::from_secs(20);
        loop {
            let state = player.state();
            if f(&state) {
                return state;
            }
            assert!(Instant::now() < until, "timed out waiting for {what}: {state:?} {}", player.why());
            turn(Duration::from_millis(5));
        }
    }

    /// The picture after a seek, or an opening: the first one newer than `old`.
    fn next(player: &Player, old: u64) -> std::sync::Arc<Frame> {
        player.look();
        let until = Instant::now() + Duration::from_secs(5);
        loop {
            match player.frame() {
                Some(f) if f.serial != old => return f,
                _ => assert!(Instant::now() < until, "no picture came"),
            }
            turn(Duration::from_millis(5));
        }
    }

    /// How far across the white bar is, from 0 to 1: what moment it is from.
    fn bar(frame: &Frame) -> f64 {
        frame
            .with_planes(|p| {
                let row = frame.height as usize / 2 * p.y_pitch;
                let line = &p.y[row..row + frame.width as usize];
                let x = line.iter().position(|v| *v > 200).expect("a white bar");
                x as f64 / f64::from(frame.width)
            })
            .expect("pixels")
    }

    fn seek(player: &Player, ms: u64) -> f64 {
        let old = player.frame().map_or(0, |f| f.serial);
        player.seek(ms);
        wait(player, "the seek", |s| !s.seeking);
        bar(&next(player, old))
    }

    pub fn it_plays_stops_and_seeks() {
        let player = open(&film("clip.mp4"));
        let state = wait(&player, "the film", |s| s.ready);
        assert_eq!((state.size, state.duration), ((320, 180), 4000));
        let first = next(&player, 0);
        assert_eq!((first.width, first.height, first.degrees), (320, 180, 0));
        assert!(bar(&first) < 0.02, "the first picture is the first");

        // Standing still, nothing is taken and nobody is woken.
        turn(Duration::from_millis(100));
        let woken = WOKEN.load(Ordering::Relaxed);
        turn(Duration::from_millis(300));
        assert_eq!(player.frame().unwrap().serial, first.serial);
        assert_eq!(WOKEN.load(Ordering::Relaxed), woken, "a paused film costs nothing");

        player.rate(1.0, true);
        wait(&player, "a second of it", |s| s.position > 1000);
        player.rate(0.0, true);
        turn(Duration::from_millis(100));
        let stopped = player.frame().unwrap();
        assert!(stopped.serial > first.serial + 15, "thirty a second, or most of them");
        let at = player.state().position as f64 / 4000.0;
        assert!((bar(&stopped) - at).abs() < 0.03, "the picture is of the moment it stopped at");
        turn(Duration::from_millis(300));
        assert_eq!(player.frame().unwrap().serial, stopped.serial);

        // Forward and back, to the frame and not to a keyframe near it.
        assert!((seek(&player, 3100) - 0.775).abs() < 0.02);
        assert!((seek(&player, 700) - 0.175).abs() < 0.02);

        // Playing and not looked at: the sound goes on, the pictures do not.
        let old = player.frame().unwrap().serial;
        player.rate(1.0, false);
        wait(&player, "it to go on", |s| s.position > 1200);
        assert_eq!(player.frame().unwrap().serial, old);

        drop(player);
        let woken = WOKEN.load(Ordering::Relaxed);
        turn(Duration::from_millis(300));
        assert_eq!(WOKEN.load(Ordering::Relaxed), woken, "a closed player says nothing more");
    }

    pub fn it_ends_and_starts_again() {
        let player = open(&film("clip.mp4"));
        wait(&player, "the film", |s| s.ready);
        player.seek(3700);
        wait(&player, "the seek", |s| !s.seeking);
        player.rate(1.0, true);
        wait(&player, "the end", |s| s.ended);
        player.seek(0);
        assert!(!player.state().ended, "going back is not being at the end");
        wait(&player, "the start", |s| !s.seeking && s.position < 500);
    }

    pub fn a_film_from_a_phone_held_upright_says_so() {
        let player = open(&film("upright.mp4"));
        let state = wait(&player, "the film", |s| s.ready);
        assert_eq!(state.size, (90, 160), "as it is to be shown");
        let frame = next(&player, 0);
        assert_eq!((frame.width, frame.height, frame.degrees), (160, 90, 90), "as it was written");
    }

    pub fn a_file_that_is_not_a_film_says_why_and_so_does_one_that_is_not_there() {
        let bad = std::env::temp_dir().join(format!("zemacs-video-{}.mp4", std::process::id()));
        std::fs::write(&bad, b"\0\0\0\x1cftypisom and then nothing of the kind").unwrap();
        let player = open(&bad);
        wait(&player, "it to give up", |s| s.failed);
        assert!(player.why().contains("damaged"), "{}", player.why());
        let _ = std::fs::remove_file(&bad);
        let refused = |path: &Path| Player::open(path).err().expect("no film, no player");
        assert!(refused(&bad).contains("No such file"));
        assert_eq!(refused(&std::env::temp_dir()), "it is not a file");
        assert_eq!(refused(&film("playback.rs")), "it is not an mp4 or a QuickTime film");
        // A pipe nobody writes to answers too, rather than waiting for somebody.
        assert!(std::process::Command::new("mkfifo").arg(&bad).status().unwrap().success());
        assert_eq!(refused(&bad), "it is not a file");
        let _ = std::fs::remove_file(&bad);
    }
}
