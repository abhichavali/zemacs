;;;; git-gutter.lisp — the changed lines of the file you are in, as things to
;;;; move between and act on.
;;;;
;;;; gitsigns, or the coloured bars in any other editor's margin. Finding the
;;;; changes is Rust: `crates/app/src/git_gutter.rs' asks git on a thread of its
;;;; own, `Buffer::splice' keeps the answer beside the right lines while you
;;;; type, and the renderer draws it. All of that is one reader here,
;;;; `(git-hunks)', and what is done with a hunk is this file.
;;;;
;;;; The comparison is with git's *index* and of the buffer's text, saved or
;;;; not. So staging a hunk takes its bar away, and saving does nothing to it.
;;;;
;;;; Reverting is an edit and not a git command: the old lines come out of
;;;; `(git-hunks)' and go back over the new ones, so `u' undoes it and the file
;;;; is not written until you save it. Staging is a git command, and goes through
;;;; `(magit "stage-hunk")' to the thread that knows the index.

(in-package :zemacs)

(defun git-hunks ()
  "This buffer's changes against git's index, top to bottom.

Each is (LINE COUNT KIND START END OLD): KIND is :added, :changed or :deleted,
START and END are the changed lines as positions, and OLD is the text the index
has there. A :deleted hunk has COUNT 0 and is on the line above the gap."
  (%query "git-hunks" 0 0))

(pushnew "git-hunks" *hidden-commands* :test #'string=)

(defun %git-hunks-or-say ()
  "The hunks, or NIL having said why there are none."
  (or (git-hunks)
      (let ((path (buffer-file-name)))
        (message (cond ((null path) "no file behind this buffer")
                       ((not (git-gutter-p)) "git-gutter is off: (set-git-gutter t)")
                       ((eql 0 (search "/ssh:" path)) "no git marks over ssh")
                       (t "no changes against git's index")))
        nil)))

(defun %git-hunk-here ()
  "The hunk point is in, or NIL having said there is none."
  (let ((hunks (%git-hunks-or-say))
        (at (%query "git-hunk-at" 0 0)))
    (when hunks
      (if at
          (nth at hunks)
          (progn (message "no change on this line; ]c goes to the next") nil)))))

(defun %git-goto-hunk (hunks at wrapped)
  (goto-line (first (nth at hunks)))
  (message (format nil "change ~d of ~d~:[~;, from the other end~]" (1+ at) (length hunks) wrapped)))

(defun git-next-hunk ()
  "Go to the next change git's index does not have, from the last to the first."
  (let ((hunks (%git-hunks-or-say)))
    (when hunks
      (let ((at (position-if (lambda (h) (> (first h) (line-number))) hunks)))
        (%git-goto-hunk hunks (or at 0) (null at))))))

(defun git-previous-hunk ()
  "Go to the previous change git's index does not have, from the first to the last."
  (let ((hunks (%git-hunks-or-say)))
    (when hunks
      (let ((at (position-if (lambda (h) (< (first h) (line-number))) hunks :from-end t)))
        (%git-goto-hunk hunks (or at (1- (length hunks))) (null at))))))

(defun git-stage-hunk ()
  "Stage the change under the cursor, saved or not, and nothing else."
  (magit "stage-hunk"))

(defun git-revert-hunk ()
  "Put back what git's index has for the change under the cursor. `u' undoes it."
  ;; The version is read before the hunks and checked by the edit, so a key
  ;; that lands between the two refuses the edit rather than misplacing it.
  (let ((info (%query "buffer-text-info" 0 0))
        (hunk (%git-hunk-here)))
    (cond ((null hunk))
          ((null info) (message "this buffer is read-only"))
          (t (destructuring-bind (line count kind start end old) hunk
               (declare (ignore line count kind))
               (if (%replace-buffer-range (first info) (second info) start end old)
                   (progn (goto-char start) (message "reverted the hunk; u undoes it"))
                   (message "the text changed meanwhile; not reverted")))))))

(defparameter *git-preview-lines* 12
  "How many lines of a hunk `git-preview-hunk' shows. The notice shows the end of
anything taller than itself, and what was there reads from the top.")

(defun git-preview-hunk ()
  "Show what git's index has for the change under the cursor. Esc puts it away."
  (let ((hunk (%git-hunk-here)))
    (when hunk
      (destructuring-bind (line count kind start end old) hunk
        (declare (ignore start end))
        (if (eq kind :added)
            (message (format nil "~d new line~:p, nothing here before" count))
            (let* ((lines (split-string (string-right-trim '(#\Newline #\Return) old) #\Newline))
                   (more (- (length lines) *git-preview-lines*))
                   (shown (if (plusp more) (subseq lines 0 *git-preview-lines*) lines)))
              (notice-show
               ;; Cut and not wrapped, so a line of code is a row.
               (format nil "~{~a~^~%~}~:[~;~%… ~d more~]"
                       (mapcar (lambda (l) (string-right-trim '(#\Return) (subseq l 0 (min 60 (length l)))))
                               shown)
                       (plusp more) more)
               (format nil "~:[Was, at line ~d~;Deleted below line ~d~]"
                       (eq kind :deleted) line)
               t)))))))

(defun git-toggle-blame ()
  "Show, or stop showing, who last changed the line the cursor is on."
  (let ((on (not (inline-blame-p))))
    (set-inline-blame on)
    (message (if on "blame on: rest the cursor on a line" "blame off"))))

;;; `]c' and `[c' are vim's own keys for this, in `:diffsplit' and in every
;;; plugin since. The leader ones avoid `SPC g g' and `SPC g s', which are
;;; `magit-status' in every config.
(define-leader "] c" "git-next-hunk")
(define-leader "[ c" "git-previous-hunk")
(define-leader "SPC g a" "git-stage-hunk")
(define-leader "SPC g r" "git-revert-hunk")
(define-leader "SPC g p" "git-preview-hunk")
(define-leader "SPC g b" "git-toggle-blame")

(when (fboundp 'which-key-describe)
  (which-key-describe "git-next-hunk" "Next change")
  (which-key-describe "git-previous-hunk" "Previous change")
  (which-key-describe "git-stage-hunk" "Stage hunk")
  (which-key-describe "git-revert-hunk" "Revert hunk")
  (which-key-describe "git-preview-hunk" "Preview hunk")
  (which-key-describe "git-toggle-blame" "Blame on/off"))
