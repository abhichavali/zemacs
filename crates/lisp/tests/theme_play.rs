//! The game in a theme's picture, from Lisp's side: `theme-play`, `play-theme` and
//! the fight on the `arcade` dashboard.
//!
//! The application asks for a frame at a time with `%play-theme-art` and shows
//! what comes back. So this asks as it would, and pins what it relies on: every
//! question has exactly one answer, a game that errors is over rather than stuck,
//! and a fight can be played through, by either fighter and in all three of the
//! sizes it is drawn in, without one. Then the fight as a fight: a key does what
//! it says, a block stops a blow, and the machine is worth playing against
//! without being too good at it.
//!
//! One `#[test]`: `cl_boot` initialises a process-wide image.

use std::path::Path;
use std::time::{Duration, Instant};

use zemacs_core::{Editor, EditorCommand, Shared};

const PATIENCE: Duration = Duration::from_secs(60);

fn wait<T>(shared: &Shared, what: &str, f: impl Fn(&Editor) -> Option<T>) -> T {
    let deadline = Instant::now() + PATIENCE;
    loop {
        if let Some(v) = f(&shared.lock().unwrap()) {
            return v;
        }
        if Instant::now() >= deadline {
            let ed = shared.lock().unwrap();
            let seen = &ed.messages[ed.messages.len().saturating_sub(8)..];
            panic!("timed out waiting for {what}; status={:?} last={seen:#?}", ed.status);
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn runtime(file: &str) -> String {
    std::fs::canonicalize(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../runtime").join(file))
        .unwrap_or_else(|e| panic!("runtime/{file} must exist: {e}"))
        .display()
        .to_string()
}

#[test]
fn the_arcade_dashboard_can_be_played() {
    let dir = std::env::temp_dir().join(format!("zemacs_theme_play-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let init = dir.join("init.lisp");
    std::fs::write(
        &init,
        format!(
            "(in-package :zemacs)\n(defparameter *runtime-dir* #p\"{}/\")\n\
             (load {:?} :verbose nil :print nil)\n(message \"play test init loaded\")\n",
            runtime(""),
            runtime("library.lisp"),
        ),
    )
    .unwrap();
    let (tx, _rx) = crossbeam_channel::unbounded();
    let shared: Shared = Default::default();
    let lisp = zemacs_lisp::spawn(tx, shared.clone(), init);
    wait(&shared, "the init file", |ed| {
        ed.messages.iter().any(|m| m == "play test init loaded").then_some(())
    });
    // What FORM comes to, printed, under a tag of its own.
    let ask = |tag: &str, form: &str| -> String {
        lisp.eval(format!(
            "(message (format nil \"{tag}: ~a\" (handler-case (let ((*print-pretty* nil)) (princ-to-string {form})) (error (e) (format nil \"ERROR ~a\" e)))))"
        ));
        let head = format!("{tag}: ");
        wait(&shared, tag, |ed| ed.messages.iter().rev().find_map(|m| m.strip_prefix(&head).map(str::to_owned)))
    };
    let answers = || shared.lock().unwrap().dashboard.art.as_ref().map_or(0, |a| a.chunks);
    let playing = || shared.lock().unwrap().playing();

    // --- a theme with no game, and one that has one ---
    ask("nord", "(progn (load-theme \"nord\") (play-theme))");
    assert!(!playing());
    assert!(shared.lock().unwrap().status.contains("nord: ") || !playing());
    ask("arcade", "(progn (load-theme \"arcade\") (play-theme))");
    assert!(playing(), "`play-theme` starts the game of a theme that has one");
    assert_eq!(shared.lock().unwrap().dashboard.art.as_ref().unwrap().play_ms, Some(33));

    // --- one answer for each question, whatever became of it ---
    let before = answers();
    ask("one", "(%play-theme-art t '() '() 108 32 '(33 12 41 14))");
    {
        let ed = shared.lock().unwrap();
        let art = ed.dashboard.art.as_ref().unwrap();
        assert_eq!(art.chunks, before + 1);
        assert_eq!(art.size, (108, 32));
        assert!(art.now().len() > 200, "a frame with something in it");
        assert!(art.frames.is_empty(), "and none of the loop's");
    }
    // Asked without the menu the picture is drawn round: no frame, so it is over.
    ask("stale", "(%play-theme-art nil '() '())");
    assert_eq!(answers(), before + 2);
    assert!(!playing());

    // --- a match, by both of them, drawn small, by hand and with limbs ---
    for (style, stage) in [("small", "60 20 '(7 5 46 14)"), ("drawn", "108 32 '(33 12 41 14)"), ("limbs", "200 58 '(77 23 46 21)")] {
        for (side, who) in [("h", "OX"), ("l", "WREN")] {
            shared.lock().unwrap().apply(EditorCommand::PlayTheme { on: true, frame: String::new() });
            // The limbs cost ten times the rest, and a round of them is enough.
            let end = if style == "limbs" { "(member (%g-phase *arcade-fight*) '(:ko :time))" } else { "(eq (%g-phase *arcade-fight*) :done)" };
            let form = format!(
                "(let ((*arcade-skill* 0.7))
                   (%play-theme-art t '(\"{side}\") '() {stage})
                   (%play-theme-art nil '(\"a\") '() {stage})
                   (loop for i from 1 to 9000 until {end}
                         do (%play-theme-art nil
                              (when (zerop (mod i 7)) (list (nth (mod (floor i 7) 4) '(\"a\" \"s\" \"d\" \"k\"))))
                              (list (nth (mod (floor i 11) 5) '(\"h\" \"l\" \"l\" \"j\" \"f\"))) {stage}))
                   (dotimes (i 90) (%play-theme-art nil '() '() {stage}))
                   (list (%g-you *arcade-fight*) (and (member (%g-phase *arcade-fight*) '(:ko :time :done)) t)))"
            );
            assert_eq!(ask(&format!("{style}{side}"), &form), format!("({who} T)"), "{style}");
            assert!(playing(), "{style}: still going, with no error to end it");
        }
    }

    // --- the keys, from a standing start ten columns apart ---
    // `after` plays TURNS of KEYS held down, the last of BLOW pressed on the first.
    ask(
        "helpers",
        "(progn
           (defun %t-fight (you gap)
             (let ((g (%fight-new :you you)))
               (%fight-phase g :fight)
               (setf (%f-x (%g-ox g)) (- (/ gap 2.0)) (%f-x (%g-wren g)) (/ gap 2.0))
               g))
           (defun %t-play (g turns held &optional pressed)
             (dotimes (i turns g) (%fight-turn g held (when (zerop i) pressed)))))",
    );
    let fight = |tag: &str, form: &str, want: &str| assert_eq!(ask(tag, form), want, "{tag}");
    // The one left alone has no mind here, so it stands there and takes it.
    fight("walk", "(let ((g (%t-fight :ox 24))) (%t-play g 10 '(\"l\")) (> (%f-x (%g-ox g)) -12.0))", "T");
    fight("arrows", "(let ((g (%t-fight :ox 24))) (%t-play g 10 '(\"<left>\")) (< (%f-x (%g-ox g)) -12.0))", "T");
    fight("apart", "(let ((g (%t-fight :ox 24))) (%t-play g 200 '(\"l\")) (and (> (%fight-gap g) 9.9) (<= (%f-x (%g-wren g)) 16.0)))", "T");
    for (key, name) in [("a", "PUNCH"), ("s", "KICK"), ("d", "SPECIAL")] {
        for who in [":ox", ":wren"] {
            let form = format!(
                "(let* ((g (%t-fight {who} 13)) (me (if (eq {who} :ox) (%g-ox g) (%g-wren g))))
                   (%t-play g 1 '() '(\"{key}\"))
                   (let ((name (first (%f-move me))))
                     (%t-play g 30 '())
                     (list name (< (%f-health (%fight-other g me)) 100) (%f-health me))))"
            );
            fight(&format!("{name}{who}"), &form, &format!("({name} T 100)"));
        }
    }
    // A blow held off costs nothing or next to it, and one ducked nothing at all.
    let taken = |tag: &str, turns_before: usize, held: &str, pressed: &str| -> i64 {
        ask(
            tag,
            &format!(
                "(let* ((g (%t-fight :wren 14)) (ox (%g-ox g)))
                   (%t-play g {turns_before} '({held}))
                   (%fight-begin ox {pressed})
                   (%t-play g 25 '({held}))
                   (- 100 (%f-health (%g-wren g))))"
            ),
        )
        .parse()
        .unwrap_or_else(|e| panic!("{tag}: {e}"))
    };
    let open = taken("open", 2, "", ":kick");
    assert!(open >= 10, "a swing with nothing in the way costs {open}");
    assert!(taken("blocked", 2, "\"f\"", ":kick") <= 2);
    assert_eq!(taken("ducked", 2, "\"j\"", ":kick"), 0);
    assert!(taken("low", 2, "\"f\"", ":low") >= 5, "a standing block is over a low one");
    assert!(taken("lowblock", 2, "\"f\" \"j\"", ":low") <= 2);

    // --- the machine: beats somebody hitting keys, and can be beaten ---
    // Thirty matches with nothing drawn, which is a second or two.
    let wins = |tag: &str, skill: f32| -> i32 {
        let form = format!(
            "(let ((won 0) (*arcade-skill* {skill}))
               (dotimes (n 30 won)
                 (let ((g (%fight-new :you (if (evenp n) :ox :wren))) (dice (%make-fight :dice (make-random-state t))))
                   (loop repeat 20000 until (eq (%g-phase g) :done)
                         do (flet ((roll (n) (random n (%g-dice dice))))
                              (%fight-turn g (when (< (roll 10) 5) (list (nth (roll 4) '(\"h\" \"l\" \"j\" \"f\"))))
                                           (cond ((eq (%g-phase g) :choose) '(\"<ret>\"))
                                                 ((zerop (roll 6)) (list (nth (roll 3) '(\"a\" \"s\" \"d\"))))))))
                   (when (and (%g-winner g) (not (eq (%f-who (%g-winner g)) (%g-you g)))) (incf won)))))"
        );
        ask(tag, &form).parse().unwrap_or_else(|e| panic!("{tag}: {e}"))
    };
    let (poor, middling, good) = (wins("poor", 0.0), wins("middling", 0.5), wins("good", 1.0));
    // Wide of what it does (7, 18 and 29, give or take 3), because these are dice.
    assert!(middling >= 6, "at its usual skill it lost {} of 30 to a hand on the keys", 30 - middling);
    assert!(poor < good && poor <= 15 && good >= 16, "{poor}, {middling}, {good} of 30");

    // --- a game that errors says why, and is over ---
    ask(
        "broken",
        "(progn (theme-art (:play 33) (art-frames 1 (lambda (c f) c f) :play (lambda (&rest r) r (error \"tilt\"))))
                (%show-theme-character \"broken\") (play-theme) (%play-theme-art t '() '()))",
    );
    assert!(!playing());
    let ed = shared.lock().unwrap();
    assert!(ed.messages.iter().any(|m| m.contains("theme-art: tilt")));
    let errors: Vec<_> = ed.messages.iter().filter(|m| m.starts_with("lisp error") || m.starts_with("ERROR")).collect();
    assert!(errors.is_empty(), "{errors:#?}");
    let _ = std::fs::remove_dir_all(&dir);
}
