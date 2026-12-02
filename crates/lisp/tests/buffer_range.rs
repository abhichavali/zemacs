//! Version-checked background edits to a writable buffer, through real ECL.
//! One test because cl_boot initializes a process-wide image.

use std::time::{Duration, Instant};
use zemacs_core::Shared;

#[test]
fn a_buffer_range_edit_is_targeted_version_checked_and_undoable() {
    let dir = std::env::temp_dir().join(format!("zemacs-buffer-range-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let init = dir.join("init.lisp");
    std::fs::write(
        &init,
        r#"(in-package :zemacs)
(create-buffer "source")
(insert "αold!")
(destructuring-bind (id version name) (%query "buffer-text-info" 0 0)
  (assert (string= name "source"))
  (create-buffer "other")
  (insert "other text")
  (assert (string= "αold!" (%query-string "buffer-text" id 0)))
  (assert (not (%replace-buffer-range id version 1 4 (string (code-char 0)))))
  (assert (%replace-buffer-range id version 1 4 "新"))
  (assert (not (%replace-buffer-range id version 1 4 "stale")))
  (assert (string= "other text" (buffer-string)))
  (switch-to-buffer "source")
  (assert (buffer-modified-p))
  (assert (string= "α新!" (buffer-string)))
  (undo)
  (assert (string= "αold!" (buffer-string)))
  (set-buffer-read-only t)
  (assert (null (%query "buffer-text-info" id 0)))
  (assert (not (%replace-buffer-range id (+ version 2) 1 4 "read-only"))))
(message "BUFFER-RANGE-OK")
"#,
    )
    .unwrap();
    let (tx, _rx) = crossbeam_channel::unbounded();
    let shared: Shared = Default::default();
    let _lisp = zemacs_lisp::spawn(tx, shared.clone(), init);
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        {
            let ed = shared.lock().unwrap();
            if ed.messages.iter().any(|m| m == "BUFFER-RANGE-OK") {
                break;
            }
            assert!(Instant::now() < deadline, "Lisp messages: {:?}", ed.messages);
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    std::fs::remove_dir_all(dir).unwrap();
}
