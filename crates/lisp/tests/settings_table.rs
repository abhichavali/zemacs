//! The settings table seen from Lisp.
//!
//! `crates/core/src/settings.rs` declares each plain-value setting once, and the
//! shim generates `set-NAME` and its reader from `(%query "settings")` when the
//! image starts. This pins that generation end to end: every row's writer and
//! reader round-trip, clamping at both ends of a range; a flag takes a
//! generalised boolean; a one-of setting takes an alias and reads back the
//! canonical word; a wrong type still signals the way the C primitives did; the
//! readers stay out of M-x; `(settings)` has the table's rows in the table's
//! order with every key; and a name the table does not have reports in the status
//! line rather than erroring.
//!
//! One `#[test]`: `cl_boot` initialises a process-wide image.

use std::time::{Duration, Instant};

use zemacs_core::{CompletionStyle, Editor, Shared};

const PATIENCE: Duration = Duration::from_secs(20);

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

#[test]
fn every_setting_in_the_table_has_a_working_writer_and_reader() {
    let dir = std::env::temp_dir().join(format!("zemacs_settings-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let init = dir.join("init.lisp");
    std::fs::write(
        &init,
        r#"(in-package :zemacs)
(defun probe-fn (name) (symbol-function (find-symbol (string-upcase name) :zemacs)))

;; Each row: past both ends of a range (clamped), then back to its default; a
;; flag off, then on with a non-T true; every allowed word. A mismatch is
;; collected as (NAME WROTE GOT).
(defun probe-row (row)
  (let ((w (probe-fn (getf row :writer))) (r (probe-fn (getf row :reader)))
        (range (getf row :range)) (bad '()))
    (flet ((try (value want)
             (funcall w value)
             (let ((got (funcall r)))
               (unless (equalp got want) (push (list (getf row :name) value got) bad)))))
      (ecase (getf row :kind)
        ((:integer :float)
         (try (+ (second range) 1000) (second range))
         (try (- (first range) 1000) (first range)))
        (:boolean (try nil nil) (try 'yes t))
        (:one-of (dolist (word range) (try word word))))
      (try (getf row :default) (getf row :default)))
    bad))

(message (format nil "ROUNDTRIP ~s" (mapcan #'probe-row (settings))))
(message (format nil "NAMES ~{~a~^ ~}" (mapcar (lambda (row) (getf row :name)) (settings))))
(message (format nil "KEYS ~s"
                 (every (lambda (row)
                          (every (lambda (k) (member k row))
                                 '(:name :kind :range :default :value :reader :writer :doc)))
                        (settings))))
(message (format nil "HIDDEN ~s"
                 (every (lambda (row) (member (getf row :reader) *readers* :test #'string=))
                        (settings))))
(message (format nil "DESCRIBE ~s ~s"
                 (let ((row (describe-setting 'tab-width)))
                   (list (getf row :range) (getf row :default) (getf row :reader)))
                 (describe-setting "no-such-setting")))
(message (format nil "SIGNALS ~s"
                 (handler-case (progn (set-tab-width "four") :accepted)
                   (type-error () :signalled))))
(set-completion-style "telescope")
(message (format nil "ALIAS ~s" (completion-style)))
(set-completion-style "sideways")
(message (format nil "WORD ~a" (status)))
(%set-setting "no-such-setting" :integer 1)
(message (format nil "UNKNOWN ~a" (status)))
(set-tab-width 7)
(set-scroll-past-end nil)
(message "SETTINGS-DONE")
"#,
    )
    .unwrap();
    let (tx, _rx) = crossbeam_channel::unbounded();
    let shared: Shared = Default::default();
    let _lisp = zemacs_lisp::spawn(tx, shared.clone(), init);

    wait(&shared, "the init to finish", |ed| {
        ed.messages.iter().any(|m| m == "SETTINGS-DONE").then_some(())
    });
    let said = |prefix: &str| -> String {
        let ed = shared.lock().unwrap();
        ed.messages
            .iter()
            .find_map(|m| m.strip_prefix(prefix).map(str::to_string))
            .unwrap_or_else(|| panic!("no {prefix:?} message in {:#?}", ed.messages))
    };

    assert_eq!(said("ROUNDTRIP "), "NIL", "every row writes, clamps and reads back");
    let names: Vec<&str> = zemacs_core::settings::SETTINGS.iter().map(|s| s.name).collect();
    assert_eq!(said("NAMES "), names.join(" "), "(settings) is the table, in order");
    assert_eq!(said("KEYS "), "T");
    assert_eq!(said("HIDDEN "), "T", "the generated readers must not reach M-x");
    assert_eq!(said("DESCRIBE "), r#"((1 16) 4 "tab-width") NIL"#);
    assert_eq!(said("SIGNALS "), ":SIGNALLED");
    assert_eq!(said("ALIAS "), r#""center""#);
    assert!(said("WORD ").contains("expected one of center bottom minibuffer"));
    assert_eq!(said("UNKNOWN "), "no such setting: no-such-setting");

    let ed = shared.lock().unwrap();
    assert_eq!(ed.settings.tab_width, 7);
    assert!(!ed.settings.scroll_past_end);
    assert_eq!(ed.settings.completion_style, CompletionStyle::Center, "a bad word changes nothing");
    drop(ed);
    let _ = std::fs::remove_dir_all(&dir);
}
