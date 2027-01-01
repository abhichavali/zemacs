;;;; debug.lisp — a debugger for Python, C and C++.
;;;;
;;;; `SPC d b' marks a line, `SPC d d' runs the file until it gets there, and
;;;; then F10, F11 and F12 step. The line it is on is lit up in the file itself;
;;;; beside it are two windows, `*debug*' with the call stack and the variables,
;;;; and `*debug-console*' with what the program prints and a line to type
;;;; expressions on.
;;;;
;;;; The split:
;;;;
;;;; - `runtime/dap_bridge.py' is one child per session, over `rpc.lisp'. It
;;;;   speaks the Debug Adapter Protocol to `debugpy' or `lldb-dap', does every
;;;;   round trip a stop needs, and sends finished answers. It is also what makes
;;;;   sure that nothing of a session is left running.
;;;; - This file is what you see and press. It never waits for the program: it
;;;;   sends a request and draws when something comes back.
;;;;
;;;; Everything a session says is a string and is only ever put in a buffer or a
;;;; message. A path or an argument goes to the child as a string of its own and
;;;; never through a shell.
;;;;
;;;; A breakpoint is an *overlay* over its line, which is why it moves with the
;;;; text as you edit, in Rust and for nothing. The line number is read back off it
;;;; when it is wanted.

(in-package :zemacs)

(defparameter *debug-python* nil
  "The Python your programs are debugged with. NIL is the project's own: its
virtual environment, or else the `python3' on $PATH.")

(defparameter *debug-debugpy* "~/.zemacs.d/debugpy/"
  "The environment that has debugpy, which `M-x debug-setup' makes. One of the
editor's own, so that no project has to have a debugger in its requirements.")

(defparameter *debug-lldb* nil
  "The `lldb-dap' that debugs C and C++. NIL is the one on $PATH, or Xcode's.")

(defparameter *debug-my-code-only* t
  "When true, stepping in a Python program passes over the standard library and
what is installed, and the stack leaves them out.")

(defparameter *debug-bridge-python* "python3"
  "The Python that runs `dap_bridge.py'; any 3.9+, standard library only.")

;;; DEFVAR for what the session knows, so reloading a config loses neither the
;;; breakpoints nor the program that is stopped at one.

(defstruct db-point
  "A breakpoint. OVERLAY is where it is while its buffer is open, and LINE where
it was when last looked at. NEAR is the text of that line and of those on either
side of it, and LINES how long the file was, to find it again by when an edit
swallowed the overlay whole. OFF is one that is kept and not stopped at."
  path line condition log overlay near lines (ok t) said off)

(defvar *db-points* nil "Every breakpoint, kept from one session to the next.")
(defvar *db-watches* nil "The expressions watched, as typed.")
(defvar *db-raised* nil "Whether to stop where an exception is raised, caught or not.")
(defvar *db-args* (make-hash-table :test #'equal)
  "Path -> the arguments its program was last given, as typed.")
(defvar *db-program* nil "The path last typed at `debug-program'.")

(defvar *db-conn* nil "The child of the session, or NIL when there is none.")
(defvar *db-state* nil
  "NIL, :STARTING, :RUNNING, :STOPPED, or :MOVING between asking for a step and
hearing how it went, when a key pressed again would be a step too many.")
(defvar *db-last* nil "How the last session was started: what `%db-launch' was given.")
(defvar *db-next* nil "What to start once this session has ended.")
(defvar *db-note* nil "One line for the top of the panel: why it stopped, how it ended.")
(defvar *db-bad* nil "Whether that is bad news.")
(defvar *db-view* nil "The stack, variables and watches as last sent.")
(defvar *db-open* '("Locals") "The rows that are open, as the bridge names them.")
(defvar *db-all-frames* nil "Whether the panel lists the whole of a long stack.")
(defvar *db-shut* nil "The parts of the panel that are closed, by their titles.")
(defvar *db-over* nil
  "How the last session came to an end: :CANNOT when it never started, or else :ENDED.")
(defvar *db-missing* nil
  "Whether a program was not started for want of debugpy: T, or :INSTALLING.")

(defvar *db-here* nil "The overlay on the line the program is at.")
(defvar *db-at* nil "Where that is: (PATH LINE).")
(defvar *db-arriving* nil
  "A place in a file on its way to the screen: (PATH LINE WINDOW), WINDOW to go
back to or NIL.")
(defvar *db-window* nil "The window the code was last shown in.")
(defvar *db-height* 0
  "How many lines it shows. Asked while it has the keyboard: after a move from one
window to another the editor answers with the first one's until it has drawn.")

(defvar *db-panel* nil "The panel's buffer id.")
(defvar *db-rows* nil
  "What the items of the panel's page are: (TAG KIND ARGUMENTS...), last to first.")
(defvar *db-console* nil "The console's buffer id.")
(defvar *db-prompt* nil "The overlay on the console's prompt.")
(defvar *db-partial* nil "Whether the program's last line of output is unfinished.")
(defvar *db-asked* nil "What was typed in the console, newest first.")
(defvar *db-recalled* -1 "Which of those is on the line, or -1.")

(defparameter *db-panel-name* "*debug*")
(defparameter *db-console-name* "*debug-console*")
(defparameter *db-terminal-name* "debug-terminal")
(defparameter *db-frames-shown* 12)

(defun %db-live-id ()
  "The live buffer's id, or NIL for one that is read-only."
  (first (%query "buffer-text-info" 0 0)))

(defun %db-short (path)
  "PATH without its directory."
  (subseq path (1+ (or (position #\/ path :from-end t) -1))))

(defun %db-say (text &rest args)
  (message (concatenate 'string "debug: " (apply #'format nil text args)))
  nil)

;;; ---------------------------------------------------------------------------
;;; Breakpoints

(defun %db-blank-p (line)
  (every (lambda (c) (member c '(#\Space #\Tab #\Return))) line))

(defun %db-trimmed (line)
  "The text of LINE, or NIL off either end of the live buffer."
  (when (<= 1 line (line-count)) (string-trim '(#\Space #\Tab #\Return) (line-string line))))

(defun %db-near (line)
  (list (%db-trimmed (1- line)) (%db-trimmed line) (%db-trimmed (1+ line))))

(defun %db-points-in (path)
  "PATH's breakpoints, top to bottom."
  (sort (loop for point in *db-points* when (equal path (db-point-path point)) collect point)
        #'< :key #'db-point-line))

(defun %db-mark (point)
  "Draw POINT on its line of the live buffer, which is its file's."
  (when (db-point-overlay point) (ignore-errors (delete-overlay (db-point-overlay point))))
  (let* ((line (setf (db-point-line point) (max 1 (min (db-point-line point) (line-count)))))
         (text (line-string line)) (start (line-start line))
         (indent (or (position-if-not (lambda (c) (member c '(#\Space #\Tab))) text) 0))
         (ov (make-overlay (+ start indent) (max (line-end line) (+ start indent 1)))))
    (setf (db-point-overlay point) ov
          (db-point-near point) (%db-near line)
          (db-point-lines point) (line-count))
    (when ov (%db-dress point))))

(defun %db-shape (point)
  "The mark POINT has in the margin and in the panel: a dot, which is a diamond where
there is more to it than stopping, and hollow where it did not take."
  (cond ((not (db-point-ok point)) "○")
        ((db-point-log point) "◇")
        ((db-point-condition point) "◆")
        (t "●")))

(defun %db-colour (point)
  (if (and (db-point-ok point) (not (db-point-off point))) "error" "comment"))

(defun %db-dress (point)
  "The mark beside POINT's line, by what kind it is and whether it took."
  (let ((ov (db-point-overlay point)))
    (overlay-put ov 'gutter (%db-shape point))
    (overlay-put ov 'gutter-face (%db-colour point))
    (overlay-put ov 'help-echo
                 (cond ((db-point-off point) "off")
                       ((not (db-point-ok point))
                        (format nil "not stopped at: ~a" (or (db-point-said point) "no code here")))
                       ((db-point-log point) (format nil "prints ~a" (db-point-log point)))
                       ((db-point-condition point)
                        (format nil "stops when ~a" (db-point-condition point)))))))

(defun %db-drop (point)
  (when (db-point-overlay point) (ignore-errors (delete-overlay (db-point-overlay point))))
  (setf *db-points* (remove point *db-points*)))

(defun %db-search (point)
  "The line of the live buffer POINT was on before the edit that took its overlay,
or NIL if that is what was deleted.

The nearest line reading the same with one of the same neighbours, which is how a
reformatted file keeps its breakpoints. Failing that the line it was on, unless
lines have gone: retyping a line keeps its mark, and deleting it does not."
  (destructuring-bind (&optional above text below) (db-point-near point)
    (flet ((same-p (line)
             (and (equal (%db-trimmed line) text)
                  (or (equal (%db-trimmed (1- line)) above)
                      (equal (%db-trimmed (1+ line)) below)))))
      (let ((was (db-point-line point)))
        (or (and text
                 (loop for away from 0 to 300
                       when (same-p (- was away)) return (- was away)
                       when (same-p (+ was away)) return (+ was away)))
            (and (>= (line-count) (db-point-lines point)) was))))))

(defun %db-follow (points)
  "Bring POINTS, all the live buffer's, up to date with its text. Answers whether
one of them is on another line now, or gone."
  (let ((moved nil) (taken nil))
    (dolist (point points)
      (let ((place (and (db-point-overlay point) (overlay-place (db-point-overlay point))))
            (was (db-point-line point)))
        (if place
            (destructuring-bind (first last) (nthcdr 3 place)
              (setf (db-point-line point) first)
              (cond ((/= first last)    ; a newline was typed in it, or before it
                     (when (%db-blank-p (line-string first)) (setf (db-point-line point) last))
                     (%db-mark point))
                    (t (setf (db-point-near point) (%db-near first)
                             (db-point-lines point) (line-count)))))
            (let ((line (%db-search point)))
              (cond (line (setf (db-point-line point) line) (%db-mark point))
                    (t (%db-drop point) (setf moved t)))))
        (when (/= was (db-point-line point)) (setf moved t))
        ;; Two lines joined into one, each with a mark.
        (if (member (db-point-line point) taken)
            (progn (%db-drop point) (setf moved t))
            (push (db-point-line point) taken))))
    moved))

(defun %db-lines (path)
  "PATH's breakpoints as the bridge takes them: the ones that are not off."
  (or (loop for point in (%db-points-in path)
            unless (db-point-off point)
              collect (jobj "line" (db-point-line point) "condition" (db-point-condition point)
                            "log" (db-point-log point)))
      :empty-array))

(defun %db-tell (path)
  "A session that is running hears of a change to PATH's breakpoints."
  (%db-call "breakpoints" (jobj "path" path "lines" (%db-lines path)))
  (%db-draw))

(defun %db-file-here ()
  "The live buffer's file if it is one to debug, or NIL having said why not."
  (let ((path (buffer-file-name)))
    (cond ((not (or (derived-mode-p 'python-mode) (derived-mode-p 'c-mode)))
           (%db-say "Python, C and C++ files only"))
          ((null path) (%db-say "this buffer has no file; :w NAME gives it one"))
          ((eql 0 (search "/ssh:" path)) (%db-say "files on this machine only"))
          (t path))))

(defun %db-point-here ()
  "The breakpoint on this line, or NIL."
  (find (line-number) (%db-points-in (buffer-file-name)) :key #'db-point-line))

(defun %db-add (path &key condition log)
  "Put a breakpoint on this line in place of any there is."
  (if (%db-blank-p (line-string))
      (%db-say "there is nothing on this line to stop at")
      (let ((old (%db-point-here)))
        (when old (%db-drop old))
        (let ((point (make-db-point :path path :line (line-number) :condition condition :log log)))
          (push point *db-points*)
          (%db-mark point)
          (%db-tell path)))))

(defun debug-breakpoint ()
  "Stop the program here, or no longer: a breakpoint on this line, on or off. It
moves with the text as you edit and is kept from one run to the next. `F9'."
  (let ((path (%db-file-here)) (old nil))
    (when path
      (setf old (%db-point-here))
      (cond (old (%db-drop old) (%db-tell path))
            (t (%db-add path)))))
  nil)

(defun %db-ask (label seed then)
  "Ask LABEL with SEED already typed, and call THEN with an answer that says
something, or with NIL for an empty one. Backing out calls nothing."
  (read-string label
               (lambda (answer)
                 (when answer
                   (let ((answer (string-trim " " answer)))
                     (funcall then (and (string/= answer "") answer))))))
  (when seed (%do "prompt-text" seed 0 0))
  nil)

(defun debug-breakpoint-when ()
  "Stop on this line only when an expression is true: `i == 40'. Asked again on
the same line it is edited, and an empty answer makes it stop every time."
  (let ((path (%db-file-here)))
    (when path
      (let ((old (%db-point-here)))
        (%db-ask "Stop here when: " (and old (db-point-condition old))
                 (lambda (text) (%db-add path :condition text))))))
  nil)

(defun debug-log-point ()
  "Print a line in the console whenever the program gets here, without stopping:
`i is {i}', where what is in braces is worked out each time. An empty answer takes
it away."
  (let ((path (%db-file-here)))
    (when path
      (let ((old (%db-point-here)))
        (%db-ask "Print here ({x} is x's value): " (and old (db-point-log old))
                 (lambda (text)
                   (cond (text (%db-add path :log text))
                         ((%db-point-here) (%db-drop (%db-point-here)) (%db-tell path))))))))
  nil)

(defun %db-switch (point)
  "Turn POINT off, or on again."
  (setf (db-point-off point) (not (db-point-off point))
        (db-point-ok point) t)
  (when (db-point-overlay point) (ignore-errors (%db-dress point)))
  (%db-tell (db-point-path point)))

(defun debug-breakpoint-off ()
  "Turn the breakpoint on this line off without forgetting it, or on again."
  (let* ((path (%db-file-here)) (point (and path (%db-point-here))))
    (cond (point (%db-switch point))
          (path (%db-say "there is no breakpoint on this line"))))
  nil)

(defun debug-breakpoints-clear ()
  "Take every breakpoint away, in every file."
  (let ((paths (remove-duplicates (mapcar #'db-point-path *db-points*) :test #'equal))
        (count (length *db-points*)))
    (mapc #'%db-drop (copy-list *db-points*))
    (mapc #'%db-tell paths)
    (%db-say "~[there are no breakpoints~;the breakpoint is gone~:;~:*~a breakpoints are gone~]"
             count))
  nil)

(defun %db-text-changed ()
  "On `*after-change-functions*', which is every keystroke: a file with no
breakpoints costs one question, and none at all while there are no breakpoints."
  (when *db-points*
    (let ((mine (%db-points-in (buffer-file-name))))
      (when (and mine (%db-follow mine)) (%db-draw))))
  (when (and *db-console* (string= (buffer-name) *db-console-name*)) (%db-console-changed)))

(defun %db-switched ()
  "On `*buffer-switch-functions*': a file came on screen. It may be the one a stop
is waiting for, and one just opened has marks to be drawn."
  (when *db-missing* (%db-draw))        ; it may be there by now
  (when (or *db-arriving* *db-points* *db-at*)
    (let ((path (buffer-file-name)))
      (when path
        (when (and *db-arriving* (%db-same-file-p path (first *db-arriving*)))
          (destructuring-bind (line window) (rest *db-arriving*)
            (setf *db-arriving* nil)
            (%db-land path line)
            (when window (select-window window))))
        ;; What `%db-follow' does with one that has lost its overlay is right for a
        ;; file that was closed and may have changed since.
        (let ((lost (remove-if (lambda (point)
                                 (and (db-point-overlay point)
                                      (overlay-place (db-point-overlay point))))
                               (%db-points-in path))))
          (when lost (%db-follow lost)))
        (when (and *db-at* (equal path (first *db-at*))
                   (not (and *db-here* (overlay-place *db-here*))))
          (%db-light (second *db-at*)))))))

(add-hook '*after-change-functions* '%db-text-changed)
(add-hook '*buffer-switch-functions* '%db-switched)

;;; ---------------------------------------------------------------------------
;;; Where the program is

(defun %db-same-file-p (a b)
  (or (equal a b) (ignore-errors (equal (truename a) (truename b)))))

(defun %db-ours-p (window)
  "Whether WINDOW, an (ID NAME), is one of the debugger's or floats over the rest."
  (or (member (second window)
              (list *db-panel-name* *db-console-name* (format nil "*~a*" *db-terminal-name*))
              :test #'string=)
      (%query "window-floating-p" (first window) 0)))

(defun %db-code-window ()
  "The window to show code in: this one, unless it is the debugger's own; then the
one it was last shown in, any other, or a new one."
  (let* ((windows (window-list)) (here (find (window-id) windows :key #'first))
         (last (find *db-window* windows :key #'first)))
    (when (and here (not (%db-ours-p here))) (setf *db-height* (window-height)))
    (setf *db-window*
          (cond ((and here (not (%db-ours-p here))) (first here))
                ((and last (not (%db-ours-p last))) (first last))
                ((first (find-if-not #'%db-ours-p windows)))
                (t (let ((id (window-id)))
                     (split-window-right)
                     (prog1 (window-id) (select-window id))))))))

(defun %db-light (line)
  "Light LINE of the live buffer up as where the program is."
  (%db-dark)
  (when (<= 1 line (line-count))
    (let ((ov (make-overlay (line-start line) (max (line-end line) (1+ (line-start line))))))
      (when ov
        (overlay-put ov 'line-background "region")
        (overlay-put ov 'gutter "▶")
        (overlay-put ov 'gutter-face "warning")
        (setf *db-here* ov)))))

(defun %db-dark ()
  (when *db-here* (ignore-errors (delete-overlay *db-here*)))
  (setf *db-here* nil))

(defun %db-land (path line)
  "Point on LINE of PATH, which is the live buffer, away from the window's edges."
  (setf *db-at* (list path line))
  (goto-line line)
  (goto-char (+ (line-start) (or (position #\Space (line-string) :test #'char/=) 0)))
  (%db-light line)
  (let ((row (- line (window-scroll))))
    (when (and (> *db-height* 8) (not (< 3 row (- *db-height* 3))))
      (scroll-lines (- row (floor *db-height* 2))))))

(defun %db-go-to (path line &optional go)
  "Show LINE of PATH as where the program is. The keyboard stays with the panel or
the console if it is there, unless GO; a terminal gives it up, since the program is
not reading any more."
  (let* ((here (window-id)) (code (%db-code-window))
         (back (and (/= here code) (not go)
                    (string/= (buffer-name) (format nil "*~a*" *db-terminal-name*))
                    here)))
    (when (/= here code) (select-window code))
    ;; Asked in that window: the live buffer is the first of the list.
    (let ((at (position path (buffer-info) :test #'equal :key #'second)))
      (cond (at (unless (eql at 0) (%do "switch-buffer" nil at 0))
                (setf *db-arriving* nil)
                (%db-land path line)
                (when back (select-window back)))
            ;; Lands a frame later, in the window that is live then.
            (t (setf *db-arriving* (list path line back))
               (find-file path))))))

(defun %db-frame ()
  "The stack frame that is shown."
  (nth (or (jget *db-view* "frame") 0) (jget *db-view* "frames")))

(defun %db-show-frame (&optional go)
  (let* ((frame (%db-frame)) (path (jget frame "path")))
    (if path
        (%db-go-to path (jget frame "line") go)
        (progn (%db-dark) (setf *db-at* nil)))))

;;; ---------------------------------------------------------------------------
;;; The session

(defun %db-call (method params &optional then)
  "Ask the child METHOD, if there is one. THEN gets the result; what it refuses to
do is said."
  (let ((conn *db-conn*))
    (when (rpc-live-p conn)
      (rpc-request conn method (or params :empty-object)
                   (lambda (result error)
                     (when (eq conn *db-conn*)
                       (cond (error (%db-say "~a" (jget error "message")))
                             (then (funcall then result)))))))))

(defun %db-notify (conn method params)
  "The child says something. One from a session that has been replaced is late."
  (when (eq conn *db-conn*)
    (flet ((is (name) (string= method name)))
      (cond
        ((is "output")
         (%db-print (or (jget params "text") "")
                    (cond ((string= (or (jget params "kind") "") "stderr") "error")
                          ((string= (or (jget params "kind") "") "console") "comment"))
                    t))
        ((is "stopped") (%db-stopped params))
        ((is "view") (%db-take params))
        ((is "running")
         (setf *db-state* :running *db-note* nil *db-bad* nil *db-at* nil)
         (%db-dark)
         (%db-draw))
        ((is "breakpoint") (%db-placed params))
        ((is "note") (setf *db-note* (jget params "text")) (%db-draw))
        ((is "terminal") (%db-terminal (jget params "words") (jget params "cwd")))
        ((is "ended") (%db-ended (jget params "code") (jget params "text")))))))

(defun %db-gone (conn report)
  "The child has gone, which after `ended' is only what it does next."
  (when (eq conn *db-conn*)
    (%db-ended nil (format nil "the debugger's child stopped — ~a" report))))

(defun %db-take (view)
  "VIEW is how things stand: the stack, the variables, the watches."
  (setf *db-view* view)
  (%db-draw))

(defun %db-why (reason text)
  (cond ((string= reason "exception") text)
        ((string= reason "breakpoint") "At a breakpoint")
        ((string= reason "pause") "Paused")
        ((member reason '("step" "goto" "entry" "") :test #'string=) "Stopped")
        ((string= text "") (format nil "Stopped: ~a" reason))
        (t (format nil "Stopped: ~a" text))))

(defun %db-stopped (stop)
  (let* ((reason (or (jget stop "reason") "")) (raised (string= reason "exception"))
         (step (string= reason "step"))
         (first (member *db-state* '(:starting :running))))
    (setf *db-state* :stopped
          *db-note* (%db-why reason (or (jget stop "text") "")) *db-bad* raised
          ;; The variables are on their way: the old ones until then, not a gap.
          *db-view* (append (jobj "frames" (jget stop "frames") "frame" (jget stop "frame"))
                            *db-view*))
    (%db-show-frame)
    (%db-draw)
    (when raised (%db-print (format nil "~a~%" *db-note*) "error"))
    ;; A program that goes from one breakpoint to the next in no time is never seen
    ;; running, and its second stop is news all the same. A step is not, but what was
    ;; said of the stop before it is no longer true.
    (let ((frame (%db-frame)))
      (if (or raised first (not step))
          (message (format nil "~a~@[ — ~a~]" *db-note*
                           (and frame (format nil "~a, line ~a" (jget frame "name") (jget frame "line")))))
          (message "")))))

(defun %db-placed (answer)
  "How the adapter took a breakpoint. It may have put it on the next line that has
code, and then that is where it is."
  (let* ((path (jget answer "path"))
         (point (find (jget answer "line") (%db-points-in path) :key #'db-point-line))
         (at (jget answer "at")))
    (when point
      (setf (db-point-ok point) (jget answer "ok") (db-point-said point) (jget answer "text"))
      (cond ((and at (/= at (db-point-line point)))
             (let ((there (find at (%db-points-in path) :key #'db-point-line)))
               (cond (there (%db-drop point))
                     (t (setf (db-point-line point) at)
                        (if (equal path (buffer-file-name))
                            (%db-mark point)
                            ;; Drawn when its file is next on screen.
                            (progn (when (db-point-overlay point)
                                     (delete-overlay (db-point-overlay point)))
                                   (setf (db-point-overlay point) nil (db-point-near point) nil
                                         (db-point-lines point) 0)))))))
            ((db-point-overlay point) (%db-dress point)))
      (%db-draw))))

(defun %db-ended (code text)
  "It is over: the program ended, was stopped, or never started."
  (let ((next *db-next*) (text (or text "")))
    (rpc-stop *db-conn*)
    (%db-dark)
    (setf *db-over* (if (and (eq *db-state* :starting) (string/= text "")) :cannot :ended)
          *db-conn* nil *db-state* nil *db-next* nil *db-view* nil *db-at* nil *db-arriving* nil
          *db-bad* (or (string/= text "") (not (member code '(0 nil))))
          *db-note* (cond ((string/= text "") text)
                          (code (format nil "Ended, exit code ~a" code))
                          (t "Ended")))
    (dolist (point *db-points*)
      (setf (db-point-ok point) t)
      (when (db-point-overlay point) (ignore-errors (%db-dress point))))
    (%db-draw)
    (%db-print (format nil "~a~%" *db-note*) (if *db-bad* "error" "comment"))
    (if next
        (%db-launch next)
        (%db-say "~a" *db-note*))))

(defun %db-terminal (words directory)
  "Run WORDS, which are the program, in a terminal where the console is: it wants to
read what you type. The keyboard goes there with it."
  (let ((console (find *db-console-name* (window-list) :key #'second :test #'string=)))
    (when console (select-window (first console))))
  (terminal (format nil "cd:~a" directory))
  (terminal (format nil "rerun:~a:~{~s~^ ~}" *db-terminal-name* words)))

;;; Starting. A START is a plist: :TITLE for you to read, :SAVE the file that has
;;; to be on disk first, and :PARAMS, what the bridge's `start' takes and does not
;;; change from one run to the next.

(defun %db-launch (start)
  "Begin a session as START says, after the one there is has been put away."
  (cond
    ((rpc-live-p *db-conn*)
     (setf *db-next* start)
     (%db-call "stop" nil))
    (t
     (setf *db-last* start *db-view* nil *db-note* "Starting…" *db-bad* nil *db-state* :starting
           *db-missing* nil)
     (%db-show-windows)
     (%db-print (format nil "~:[~;~%~]— ~a —~%" (< 1 (or (%db-prompt-start) 0)) (getf start :title))
                "comment")
     (setf *db-conn* (rpc-start *debug-bridge-python*
                                :args (list (namestring (runtime-file "dap_bridge.py")))
                                :name "debugger"
                                :on-notify #'%db-notify
                                :on-exit #'%db-gone))
     (if (null *db-conn*)
         (%db-ended nil (format nil "cannot run ~a" *debug-bridge-python*))
         ;; Why it did not start comes in `ended', which is said once and there.
         (rpc-request *db-conn* "start"
                      (append (jobj "breakpoints"
                                    (or (loop for path in (remove-duplicates
                                                           (mapcar #'db-point-path *db-points*)
                                                           :test #'equal)
                                              collect (jobj "path" path "lines" (%db-lines path)))
                                        :empty-array)
                                    "open" *db-open* "watches" (or *db-watches* :empty-array)
                                    "raised" *db-raised* "mine" *debug-my-code-only*
                                    "target" (getf start :target))
                              (getf start :params))
                      (lambda (result error) (declare (ignore result error)))))
     (%db-draw)))
  nil)

(defvar *db-saving* nil "What to start once the file it is about is on disk.")

(defun %db-start (start)
  "Save the file START is about, and begin."
  (setf *db-saving* start)
  (cond ((and (getf start :save) (equal (getf start :save) (buffer-file-name)) (buffer-modified-p))
         ;; The save is the application's and lands a frame from now. This goes down
         ;; the same channel behind it, so nothing is compiled that is not saved.
         (save-file)
         (%do "call" "%db-saved" 0 0))
        (t (%db-saved)))
  nil)

(defun %db-saved ()
  (let ((start (shiftf *db-saving* nil)))
    (when start
      (if (and (equal (getf start :save) (buffer-file-name)) (buffer-modified-p))
          (%db-say "the file is not saved, so nothing was started")
          (%db-launch start)))))

(defun %db-debugpy-python ()
  (format nil "~abin/python" (%lsp-directory (%expand-home *debug-debugpy*))))

(defun %db-debugpy ()
  "The Python that has debugpy, or NIL having offered to install it: asked here, and
said at more length in the panel, where there is a button for it."
  (let ((python (%db-debugpy-python)))
    (cond ((probe-file python) python)
          (t (setf *db-missing* t)
             (%db-show-windows)
             (completing-read (format nil "Debugging Python needs debugpy. Install it in ~a? "
                                      *debug-debugpy*)
                              '("yes" "no")
                              (lambda (answer) (when (equal answer "yes") (debug-setup))))
             nil))))

(defun debug-setup ()
  "Install debugpy, which debugs Python, in an environment of the editor's own. No
project is touched, and running it again brings it up to date."
  (let ((uv (executable-find "uv"))
        (dir (string-right-trim "/" (%expand-home *debug-debugpy*))))
    (when *db-missing* (setf *db-missing* :installing) (%db-draw))
    ;; The paths are arguments and not part of the script, as in `ide-run'.
    (if uv
        (%ide-output "debug-setup" "/" "/bin/sh" "-c"
                     "\"$1\" venv --allow-existing \"$2\" && \"$1\" pip install --upgrade --python \"$2/bin/python\" debugpy"
                     "sh" (namestring uv) dir)
        (%ide-output "debug-setup" "/" "/bin/sh" "-c"
                     "python3 -m venv \"$1\" && \"$1/bin/python\" -m pip install --upgrade debugpy"
                     "sh" dir)))
  nil)

(defun %db-python-start (path title directory &rest what)
  "How to debug Python: WHAT is the rest of what the bridge takes, with a FILE to
run or a MODULE."
  (let ((debugpy (%db-debugpy)))
    (when debugpy
      (list :title title :save path
            :params (append (apply #'jobj what)
                            (jobj "kind" "python" "cwd" directory "debugpy" debugpy
                                  "python" (or *debug-python* (%ide-python path))))))))

(defun %db-native-start (title directory program &rest what)
  (list :title title
        :params (append (apply #'jobj what)
                        (jobj "kind" "native" "cwd" directory "program" program
                              "lldb" *debug-lldb*))))

(defun %db-start-here (&key terminal target)
  "How to debug the file you are in, or NIL having said why not."
  (let ((path (%db-file-here)))
    (when path
      (let* ((args (gethash path *db-args*)) (dir (directory-namestring path))
             (title (format nil "~a~@[ ~a~]" (%db-short path) args))
             (start
               (cond
                 ((derived-mode-p 'python-mode)
                  (%db-python-start path title dir "file" path "args" args "terminal" terminal))
                 ;; `~/.zemacs.d/run/' holds one program per name, `ide-run''s too.
                 (t (multiple-value-bind (words program) (%ide-compile path)
                      (append (%db-native-start title dir program "file" path "args" args
                                                "build" words "terminal" terminal)
                              (list :save path)))))))
        (and start (append start (list :target target)))))))

(defun debug-start ()
  "Debug this file, or go on when the program is stopped. It is saved first. Python
runs with the project's interpreter; C and C++ are compiled as `SPC m r' does. In
any other buffer, and in a header, the last program is started again. `F5'."
  (cond ((eq *db-state* :stopped) (debug-continue))
        (*db-state* (%db-say "it is running; SPC d p pauses it, SPC d r starts it over"))
        ((and *db-last* (or (null (buffer-file-name)) (%db-header-p)
                            (not (or (derived-mode-p 'python-mode) (derived-mode-p 'c-mode)))))
         (debug-restart))
        ((%db-header-p) (%db-say "a header is not a program; start it from its source"))
        (t (let ((start (%db-start-here))) (when start (%db-start start)))))
  nil)

(defun %db-header-p ()
  (let ((path (buffer-file-name)))
    (and path (member (pathname-type path) '("h" "hh" "hpp" "hxx") :test #'equalp) t)))

(defun debug-start-with-arguments ()
  "Debug this file with arguments: they are asked for, split as a shell would split
them, and kept for the next time."
  (let ((path (%db-file-here)))
    (when path
      (%db-ask (format nil "~a " (%db-short path)) (gethash path *db-args*)
               (lambda (text)
                 (setf (gethash path *db-args*) text)
                 (let ((start (%db-start-here))) (when start (%db-start start)))))))
  nil)

(defun debug-start-in-terminal ()
  "Debug this file in a terminal, for a program that reads what you type or draws
on the screen. `C-M-t' is the way out of a terminal."
  (let ((start (%db-start-here :terminal t))) (when start (%db-start start)))
  nil)

(defun debug-program ()
  "Debug a program that is already built: asks for its path. For a C++ project with
a build of its own."
  (%db-ask "Program: " (or *db-program* (let ((path (buffer-file-name)))
                                          (if path (lsp-project-root path) "~/")))
           (lambda (text)
             (when text
               (setf *db-program* text)
               (let ((program (%expand-home text)))
                 (%db-ask (format nil "~a " (%db-short program)) (gethash program *db-args*)
                          (lambda (args)
                            (setf (gethash program *db-args*) args)
                            (%db-start (%db-native-start (format nil "~a~@[ ~a~]" (%db-short program) args)
                                                         (directory-namestring program) program
                                                         "args" args))))))))
  nil)

(defun %db-indent (line)
  (position-if-not (lambda (c) (member c '(#\Space #\Tab))) line))

(defun %db-word-after (word line)
  "The name after WORD at the start of LINE, or NIL: `def' and `  def test_it(x):'."
  (let* ((line (string-left-trim '(#\Space #\Tab) line)) (n (length word)))
    (when (and (> (length line) n) (string= word line :end2 n) (char= (char line n) #\Space))
      (let* ((from (position #\Space line :start n :test #'char/=))
             (end (and from (position-if-not (lambda (c) (or (alphanumericp c) (char= c #\_)))
                                             line :start from))))
        (and from (subseq line from end))))))

(defun %db-test-here ()
  "The test point is in, as pytest names it — `TestCart::test_empty' — or NIL.
Outwards from point: a line indented less than all of those below it holds them."
  (let ((names nil) (inside nil))
    (loop for n from (line-number) downto 1
          for line = (line-string n)
          for indent = (%db-indent line)
          until (eql inside 0)
          when (and indent (char/= (char line indent) #\#) (or (null inside) (< indent inside)))
            do (setf inside indent)
               (let ((test (or (%db-word-after "def" line) (%db-word-after "async def" line)))
                     (class (%db-word-after "class" line)))
                 (cond ((and test (null names) (eql 0 (search "test" test))) (push test names))
                       ;; A function in the test is not the test.
                       (test (setf names nil))
                       (class (push class names)))))
    (when names (format nil "~{~a~^::~}" names))))

(defun %db-pytest (title &rest words)
  (let ((path (%db-file-here)))
    (cond ((null path) nil)
          ((not (derived-mode-p 'python-mode)) (%db-say "the tests are pytest's, for Python"))
          (t (let ((start (%db-python-start path title (lsp-project-root path)
                                            "module" "pytest" "tests" t
                                            "words" (cons "-q" words))))
               (when start (%db-start start)))))
    nil))

(defun debug-test ()
  "Debug the pytest test point is in. It stops where an assertion fails."
  (let ((test (and (derived-mode-p 'python-mode) (buffer-file-name) (%db-test-here))))
    (if (or test (not (derived-mode-p 'python-mode)))
        (%db-pytest (format nil "pytest ~a" test)
                    (format nil "~a::~a" (buffer-file-name) test))
        (%db-say "point is not in a test; SPC d T runs them all")))
  nil)

(defun debug-tests ()
  "Debug all of the project's pytest tests, stopping where one fails."
  (%db-pytest "pytest")
  nil)

(defun debug-restart ()
  "Start the last program over, as it was started then."
  (if *db-last*
      (let ((start (copy-list *db-last*)))
        (setf (getf start :target) nil)   ; that was for once
        (%db-start start))
      (%db-say "nothing has been debugged yet"))
  nil)

(defun debug-stop ()
  "Stop debugging: the program is killed with whatever it started. When nothing is
running, the debugger's windows go."
  (cond (*db-state* (setf *db-next* nil)
                    (or (%db-call "stop" nil) (%db-ended nil nil)))
        (t (%db-hide-windows)))
  nil)

;;; Going on.

(defun %db-resume (how &optional target)
  (case *db-state*
    ((nil) (%db-say "nothing is being debugged; SPC d d starts this file"))
    ;; Held down, F10 repeats faster than a step takes.
    (:moving nil)
    (:stopped
     (setf *db-state* :moving)
     (let ((conn *db-conn*))
       (rpc-request conn "resume" (jobj "how" how "target" target)
                    (lambda (result error)
                      (declare (ignore result))
                      (when (and error (eq conn *db-conn*))
                        (when (eq *db-state* :moving) (setf *db-state* :stopped))
                        (%db-say "~a" (jget error "message")))))))
    (t (%db-say "it is running; SPC d p pauses it")))
  nil)

(defun debug-continue () "Go on to the next breakpoint. `F5'." (%db-resume "continue"))
(defun debug-over () "Run this line, and stop at the next one. `F10'." (%db-resume "next"))
(defun debug-into () "Go into the function this line calls. `F11'." (%db-resume "stepIn"))
(defun debug-out () "Run until this function returns. `F12'." (%db-resume "stepOut"))

(defun debug-to-cursor ()
  "Run until the program gets to this line, starting it if it is not running."
  (let ((path (%db-file-here)))
    (when path
      (let ((target (jobj "path" path "line" (line-number))))
        (if *db-state*
            (%db-resume "continue" target)
            (let ((start (%db-start-here :target target))) (when start (%db-start start)))))))
  nil)

(defun debug-pause ()
  "Stop the program where it is now."
  (if *db-state* (%db-call "pause" nil) (%db-say "nothing is being debugged"))
  nil)

(defun debug-raised ()
  "Stop where an exception is raised even if something catches it, or no longer. One
that nothing catches always stops the program."
  (setf *db-raised* (not *db-raised*))
  (%db-call "exceptions" (jobj "raised" *db-raised*))
  (%db-draw)
  (%db-say (if *db-raised*
               "stopping at every exception raised"
               "stopping at exceptions nothing catches"))
  nil)

;;; ---------------------------------------------------------------------------
;;; Looking

(defun %db-look (&optional at go)
  "Ask for the variables again: for a row opened or a watch, or AT another frame or
thread, which is shown. GO takes the keyboard there."
  (when (eq *db-state* :stopped)
    (%db-call "view" (append at
                             (jobj "open" (or *db-open* :empty-array)
                                   "watches" (or *db-watches* :empty-array)))
              (lambda (view)
                (when (eq *db-state* :stopped)
                  (%db-take view)
                  (when at (%db-show-frame go)))))))

(defun %db-step-frame (by)
  (if (eq *db-state* :stopped)
      (let ((to (+ (or (jget *db-view* "frame") 0) by)))
        (cond ((< to 0) (%db-say "this is where the program is"))
              ((>= to (length (jget *db-view* "frames"))) (%db-say "nothing called this"))
              (t (%db-look (jobj "frame" to)))))
      (%db-say "the program is not stopped"))
  nil)

(defun debug-caller () "Show what called this function, and its variables." (%db-step-frame 1))
(defun debug-callee () "Back towards where the program is, after `SPC d K'." (%db-step-frame -1))

(defun %db-evaluate (text console then)
  "The value of TEXT where the program is stopped. THEN gets what to print and
whether it is an error."
  (if (null *db-state*)
      (funcall then "nothing is being debugged" t)
      (let ((conn *db-conn*))
        (unless (rpc-request
                 conn "evaluate" (jobj "expression" text "console" console)
                 (lambda (result error)
                   (if error
                       (funcall then (jget error "message") t)
                       (funcall then (format nil "~a~{~%  ~a~}" (or (jget result "value") "")
                                             (jget result "inside"))
                                nil))))
          (funcall then "the debugger has gone" t)))))

(defun %db-show-value (text)
  "Say what TEXT is worth: in the echo area if it fits there, or else in a notice."
  (%db-evaluate text nil
                (lambda (value bad)
                  (cond (bad (%db-say "~a" value))
                        ((and (< (+ (length text) (length value)) 100) (not (find #\Newline value)))
                         (message (format nil "~a = ~a" text value)))
                        (t (notice-show value text t))))))

(defun debug-evaluate ()
  "Ask for an expression and show its value where the program is stopped."
  (%db-ask "Evaluate: " nil (lambda (text) (when text (%db-show-value text))))
  nil)

(defun %db-name-at-point ()
  "The name point is on with what it is reached through: `self.cart.total' with point
on `total', and `self.cart' with it on `cart'."
  (let* ((text (line-string)) (at (column)))
    (flet ((word-p (i) (and (< -1 i (length text))
                            (or (alphanumericp (char text i)) (char= (char text i) #\_)))))
      (when (word-p at)
        (let ((start at) (end at))
          (loop while (word-p end) do (incf end))
          (loop (loop while (word-p (1- start)) do (decf start))
                (let ((joint (cond ((and (> start 1) (char= (char text (1- start)) #\.)) 1)
                                   ((and (> start 2) (member (subseq text (- start 2) start)
                                                             '("->" "::") :test #'string=))
                                    2))))
                  (if (and joint (word-p (- start joint 1))) (decf start joint) (return))))
          (subseq text start end))))))

(defun %db-expression-here ()
  "The selection, or the name at point."
  (let ((region (region)))
    (if region
        (prog1 (string-trim '(#\Space #\Newline) (buffer-substring (car region) (cdr region)))
          (set-evil-state "normal"))
        (%db-name-at-point))))

(defun debug-value ()
  "Show the value of the selection, or of the name under the cursor."
  (let ((text (%db-expression-here)))
    (if text (%db-show-value text) (%db-say "there is no name here")))
  nil)

(defun %db-watch (text)
  (when text
    (setf *db-watches* (append (remove text *db-watches* :test #'string=) (list text)))
    (%db-look)
    (%db-draw)))

(defun debug-watch ()
  "Keep an expression in the panel, worked out again at every stop. The selection or
the name under the cursor is there to start from."
  (%db-ask "Watch: " (unless (string= (buffer-name) *db-panel-name*) (%db-expression-here))
           #'%db-watch)
  nil)

;;; ---------------------------------------------------------------------------
;;; The windows

(define-minor-mode debug-panel
  "The keys of the debugger's panel: `RET' goes to a frame or opens a value, `a'
watches an expression, `x' takes a watch or a breakpoint away, `q' closes it.")

(define-minor-mode debug-console-keys
  "The keys of the debugger's console: `RET' works out the line you typed.")

(set-mode-local 'debug-panel 'line-overflow "truncate")

(defun %db-buffer (name mode id)
  "Show the buffer called NAME in this window, in MODE, and answer its id, which is
ID when it is there already: a read-only one does not say."
  (create-buffer name)
  (unless (minor-mode-p mode)
    (text-mode)
    (enable-minor-mode mode))
  (or (%db-live-id) id))

(defun %db-show-windows ()
  "The panel over the console, to the right of the code. The keyboard stays. Where both
are new the code has the larger share of the width, and the panel of the height: there is
more to see in them."
  (let ((here (window-id)))
    (flet ((shown (name) (first (find name (window-list) :key #'second :test #'string=)))
           (shrink (right down) (unless (= 0 right down) (%do "window-size" nil (- right) (- down)))))
      (let ((panel (shown *db-panel-name*)) (console (shown *db-console-name*)) (wide 0) (high 0))
        (unless (and panel console)
          (cond (panel (select-window panel) (split-window-below))
                (console (select-window console) (split-window-below))
                (t (select-window (%db-code-window))
                   ;; In steps, which are about three columns and a little over a line.
                   (setf wide (floor (window-width) 38) high (floor (window-height) 7))
                   (split-window-right)))
          (unless panel
            (setf *db-panel* (%db-buffer *db-panel-name* 'debug-panel *db-panel*))
            (shrink wide 0)
            (unless console (split-window-below)))
          (unless console
            (setf *db-console* (%db-buffer *db-console-name* 'debug-console-keys *db-console*))
            (shrink 0 high)
            (%db-prompt-start)
            (goto-char (point-max)))
          (select-window here))))
    (%db-draw)))

(defun %db-hide-windows ()
  (let ((here (window-id)))
    (dolist (window (window-list))
      (when (and (member (second window) (list *db-panel-name* *db-console-name*) :test #'string=)
                 (rest (window-list)))
        (select-window (first window))
        (delete-window)))
    (when (find here (window-list) :key #'first) (select-window here))))

(defun debug-windows ()
  "Show the debugger's panel and console, or put them away."
  (if (find-if (lambda (w) (member (second w) (list *db-panel-name* *db-console-name*) :test #'string=))
               (window-list))
      (%db-hide-windows)
      (%db-show-windows))
  nil)

;;; The panel is a page: how things stand and the buttons that go on from there, over
;;; the variables, the watches, the stack and the breakpoints. It is built whole and
;;; swapped in, and keeps your place. Everything on it that the keyboard goes to is in
;;; `*db-rows*' by its tag, which is how `RET' and `x' know what they are on.

(defun %db-item (&rest action)
  "A tag for something on the panel that `RET' and a click do ACTION to."
  (let ((tag (scene-tag (lambda () (%db-do action)))))
    (push (cons tag action) *db-rows*)
    tag))

(defun %db-row ()
  "What the keyboard is on in the panel, the live buffer."
  (rest (assoc (second (%query "scene-item" 0 0)) *db-rows*)))

(defun %db-in-code (command)
  "A button of the panel that is about the file beside it: COMMAND, in there."
  (lambda () (select-window (%db-code-window)) (funcall command)))

(defun %db-value-face (type value)
  "The colour a value is in, by what the language calls its TYPE and how VALUE reads."
  (let ((type (or type "")))
    (flet ((type-p (names) (some (lambda (name) (search name type)) names)))
      (cond ((or (type-p '("str" "bytes" "char"))
                 (and (plusp (length value)) (find (char value 0) "'\"")))
             "string")
            ((or (type-p '("bool" "NoneType")) (member value '("nullptr" "NULL") :test #'string=))
             "constant")
            ((type-p '("int" "float" "double" "complex" "long" "short" "size_t" "Decimal")) "number")
            (t "text")))))

(defun %db-node (n depth kind)
  "The rows of N, a value or a scope of the bridge's tree, and of what is open in it."
  (let* ((path (jget n "path")) (name (or (jget n "name") "")) (type (or (jget n "type") ""))
         (value (or (jget n "value") "")) (more (jget n "more")) (scope (and (eq kind :value) (= depth 0))))
    (cons (ui-branch depth (cond ((jget n "open") t) ((not more) :leaf))
                     (cond ((eq kind :watch) (%db-item :watch name path more))
                           (more (%db-item :value path)))
                     (if scope
                         (ui-label name :bold t :face "secondary")
                         (ui-mono name :face "variable" :bold (and (jget n "changed") t)))
                     (unless (or scope (string= value "")) (ui-mono "=" :face "tertiary"))
                     ;; What is not as it was at the last stop is lit, as gdb has it:
                     ;; that is what a step is taken to see.
                     (block :width :fill :help (if (> (length value) 30) value "")
                            (cond ((string= value "") nil)
                                  ((jget n "bad") (ui-mono value :face "tertiary"))
                                  ((jget n "changed") (ui-mono value :face "warning" :bold t))
                                  (t (ui-mono value :face (%db-value-face type value)))))
                     (unless (or scope (string= type ""))
                       (block :above 400 (ui-aside type)))
                     (when (eq kind :watch) (%db-away (list :watch name))))
          (loop for child in (jget n "children")
                append (%db-node child (1+ depth) :value)))))

(defun %db-away (action)
  "What takes a row away, at the end of it."
  (ui-act "cross" (lambda () (%db-take-away action)) "Take it away  x"))

(defmacro %db-section ((title &key count actions) &body body)
  "A part of the panel, unless it is closed. A macro so that its title is numbered
before the items in it, as the keyboard goes."
  `(let ((tag (%db-item :section ,title)))
     (ui-section ,title (not (member ,title *db-shut* :test #'string=)) tag
                 :count ,count :actions ,actions :inset 0 ,@body)))

(defun %db-faint (words)
  (block :width :fill :pad '(3 12 6 28) (text (run words :face "tertiary"))))

(defun %db-tools ()
  (let ((stopped (eq *db-state* :stopped)) (still (not (member *db-state* '(:stopped :moving)))))
    (ui-tools (if (member *db-state* '(:running :starting))
                  ;; A key as long as the one it takes the place of: nothing moves along.
                  (list "pause" 'debug-pause :help "Pause" :key "F6" :disabled (eq *db-state* :starting))
                  (list "play" (if (or stopped *db-last*) 'debug-start (%db-in-code #'debug-start))
                        :help (if *db-state* "Go on to the next breakpoint" "Start") :key "F5" :tone :good))
              (list "step-over" 'debug-over :help "Run this line, and stop at the next" :key "F10" :disabled still)
              (list "step-into" 'debug-into :help "Go into the function it calls" :key "F11" :disabled still)
              (list "step-out" 'debug-out :help "Run until this function returns" :key "F12" :disabled still)
              nil
              (list "refresh" 'debug-restart :help "Start over" :key "SPC d r" :disabled (null *db-last*))
              (list "stop" 'debug-stop :help "Stop" :key "SPC d q" :tone :bad :disabled (null *db-state*)))))

(defun %db-standing ()
  "How things are, as (ICON TONE TITLE WORDS SAID): WORDS go under TITLE, and SAID is what
there is to read about it, if anything."
  (let* ((title (getf *db-last* :title)) (frame (%db-frame))
         (raised (and *db-bad* *db-note*))
         (place (and frame (format nil "~a~@[  ·  ~a~]" (jget frame "name")
                                   (and (jget frame "path")
                                        (format nil "~a, line ~a" (%db-short (jget frame "path"))
                                                (jget frame "line")))))))
    (case *db-state*
      (:starting (list "play" :accent (or *db-note* "Starting…") title))
      (:running (list "play" :good (or *db-note* "Running") title))
      ((:stopped :moving)
       (if raised
           (list "warning" :bad "Stopped by an exception" place raised)
           (list "pause" :warn (or *db-note* "Stopped") place)))
      (t (cond ((eq *db-over* :cannot) (list "warning" :bad "It could not start" title *db-note*))
               ((null *db-note*) (list "bug" nil "The debugger" "Nothing is being debugged"))
               ;; A sentence and not an exit code, which a title has room for.
               ((and *db-bad* (> (length *db-note*) 32)) (list "warning" :bad "It ended" title *db-note*))
               (*db-bad* (list "warning" :bad *db-note* title))
               (t (list "check" :good *db-note* title)))))))

(defun %db-header ()
  (destructuring-bind (icon tone title &optional words said) (%db-standing)
    (block :width :fill :pad '(12 14) :gap 10
           (ui-state icon tone title :words words :said said :busy (eq *db-state* :starting))
           (%db-tools))))

(defun %db-debugpy-page ()
  "What is said where debugpy is not there, and the button that gets it."
  (let ((there (probe-file (%db-debugpy-python))) (coming (eq *db-missing* :installing)))
    (ui-card
     (ui-heading (cond (there "debugpy is there") (coming "Installing debugpy")
                       (t "Python needs debugpy to be debugged"))
                 2)
     (ui-text (run (cond (there "Start the program again, and it will stop where you have marked it.")
                         (coming "What it says is in the pane called debug-setup. When that has ended, start the program again.")
                         (t "It is what runs your program and says where it is. It goes into an environment of the editor's own, and none of your projects is touched:"))
                   :face "secondary"))
     (unless there (ui-mono *debug-debugpy*))
     (block :dir :row :wrap t :gap 8
            (if (or there coming)
                (ui-button "Start" :icon "play" :key "F5" :kind (if there :primary :secondary)
                                   :tag (%db-in-code #'debug-start))
                (ui-button "Install debugpy" :icon "package" :kind :primary :tag 'debug-setup))
            (ui-button "Not now" :kind :quiet
                                 :tag (lambda () (setf *db-missing* nil) (%db-draw)))))))

(defun %db-point-row (point)
  (let* ((log (db-point-log point)) (condition (db-point-condition point)) (ok (db-point-ok point))
         (more (cond ((db-point-off point) nil)
                     ((not ok) (or (db-point-said point) "Nothing stops here"))
                     (log (format nil "prints ~a" log))
                     (condition (format nil "when ~a" condition))))
         (code (second (db-point-near point))))
    (ui-item :pad '(3 8) :gap 8 :tag (%db-item :point point)
             (ui-switch (not (db-point-off point)) (lambda () (%db-switch point))
                        :help (if (db-point-off point) "Stop here again" "Do not stop here for now"))
             (text (run (%db-shape point) :family :mono :face (%db-colour point)))
             (block :width :fill :gap 1
                    (when (and code (string/= code ""))
                      (ui-mono code :face (if (db-point-off point) "tertiary" "text")))
                    (when more (ui-aside more :face (if ok "secondary" "warning"))))
             (ui-aside (format nil "~a:~a" (%db-short (db-point-path point)) (db-point-line point)))
             (%db-away (list :point point)))))

(defun %db-pointer (here)
  "The arrow at the row the program is at, or the room for one."
  (block :width 14 :align :center
         (if here (text (run "▶" :face "warning")) (rect :width 14 :height 1))))

(defun %db-stack ()
  (let* ((frames (jget *db-view* "frames")) (current (or (jget *db-view* "frame") 0))
         (shown (if *db-all-frames* (length frames) (max *db-frames-shown* (1+ current)))))
    (list
     (loop for frame in frames for i from 0 below shown
           for path = (jget frame "path")
           collect (ui-item :pad '(3 8) :gap 8 :tag (%db-item :frame i)
                            (%db-pointer (= i current))
                            (block :width :fill
                                   (ui-mono (jget frame "name") :bold (= i current)
                                             :face (if path "function" "tertiary")))
                            (when path
                              (ui-aside (format nil "~a:~a" (%db-short path) (jget frame "line"))))))
     (when (< shown (length frames))
       (ui-item :pad '(3 8 3 30) :tag (%db-item :all-frames)
                (ui-label (format nil "~a more" (- (length frames) shown)) :face "link"))))))

(defun %db-sections ()
  (let ((here (member *db-state* '(:stopped :moving))) (watches (jget *db-view* "watches")))
    (list
     (when here
       (%db-section ("Variables")
                    (if (jget *db-view* "scopes")
                        (loop for scope in (jget *db-view* "scopes") append (%db-node scope 0 :value))
                        (%db-faint "There are none here."))))
     (%db-section ("Watch" :actions (ui-act "plus" 'debug-watch "Watch an expression  a"))
       (cond ((and here watches) (loop for w in watches append (%db-node w 0 :watch)))
             (*db-watches*
              (loop for w in *db-watches*
                    collect (ui-branch 0 :leaf (%db-item :watch w nil nil)
                                       (ui-mono w :face "secondary") (ui-space)
                                       (%db-away (list :watch w)))))
             (t (%db-faint "An expression here is worked out again at every stop."))))
     (when here
       (%db-section ("Call stack" :count (length (jget *db-view* "frames")))
         (%db-stack)))
     (when (and here (rest (jget *db-view* "threads")))
       (%db-section ("Threads" :count (length (jget *db-view* "threads")))
         (loop for thread in (jget *db-view* "threads")
               for on = (eql (jget thread "id") (jget *db-view* "thread"))
               collect (ui-item :pad '(3 8) :gap 8 :tag (%db-item :thread (jget thread "id"))
                                (%db-pointer on)
                                (ui-label (jget thread "name") :bold on)))))
     (%db-section ("Breakpoints"
                   :count (and *db-points* (length *db-points*))
                   :actions (when *db-points*
                              (ui-act "trash" 'debug-breakpoints-clear "Take them all away  SPC d X")))
       (if *db-points*
           (mapcar #'%db-point-row
                   (sort (copy-list *db-points*)
                         (lambda (a b)
                           (if (equal (db-point-path a) (db-point-path b))
                               (< (db-point-line a) (db-point-line b))
                               (string< (db-point-path a) (db-point-path b))))))
           (%db-faint "F9 puts one on the line you are on."))
       (ui-item :pad '(3 8) :gap 8 :tag (%db-item :raised)
                (ui-switch *db-raised* 'debug-raised
                           :help "Stop where an exception is raised, caught or not")
                (ui-label "Every exception, caught or not" :face "secondary"))))))

(defun %db-draw ()
  "Put the panel up as things stand, if there is one."
  (when (and *db-panel* (%query "buffer-place" *db-panel* 0))
    (let ((on (and (eql (%query "buffer-id" 0 0) *db-panel*) (%db-row))))
      (setf *db-rows* nil)
      ;; Top to bottom, which is the order the items are numbered in.
      (let* ((header (%db-header)) (page (and *db-missing* (%db-debugpy-page))) (sections (%db-sections)))
        (scene-set-in *db-panel*
                      (ui-page :header header :width :fill :pad '(8 8 24 8) :gap 6
                               ;; The keyboard stays on what it was on, whatever a
                               ;; value above it has opened into.
                               :select (and on (position on (reverse *db-rows*) :key #'rest :test #'equal))
                               page sections)))))
  nil)

(defun %db-toggle (path)
  (setf *db-open* (if (member path *db-open* :test #'string=)
                      (remove path *db-open* :test #'string=)
                      (cons path *db-open*)))
  (%db-look))

(defun %db-do (row)
  "What `RET' does on ROW of the panel."
  (case (first row)
    (:section (setf *db-shut* (if (member (second row) *db-shut* :test #'string=)
                                  (remove (second row) *db-shut* :test #'string=)
                                  (cons (second row) *db-shut*)))
              (%db-draw))
    (:frame (%db-look (jobj "frame" (second row)) t))
    (:thread (%db-look (jobj "thread" (second row))))
    (:all-frames (setf *db-all-frames* t) (%db-draw))
    (:value (%db-toggle (second row)))
    (:watch (if (fourth row) (%db-toggle (third row)) (%db-say "that is all of it")))
    (:raised (debug-raised))
    (:point (let ((point (second row)))
              (select-window (%db-code-window))
              (if (equal (db-point-path point) (buffer-file-name))
                  (goto-line (db-point-line point))
                  (find-file-at (format nil "~a:~a:" (db-point-path point) (db-point-line point)))))))
  nil)

(defun %db-take-away (row)
  (case (first row)
    (:watch (setf *db-watches* (remove (second row) *db-watches* :test #'string=))
            (%db-look)
            (%db-draw))
    (:point (%db-drop (second row)) (%db-tell (db-point-path (second row))))
    (t (%db-say "x takes away a watch or a breakpoint")))
  nil)

(defun debug-panel-open ()
  "Go to the frame, thread or breakpoint the keyboard is on, or open or close it."
  (%db-do (%db-row)))

(defun debug-panel-remove ()
  "Take away the watch or the breakpoint the keyboard is on."
  (%db-take-away (%db-row)))

(defun debug-panel-switch ()
  "Turn the breakpoint the keyboard is on off, or on again."
  (let ((row (%db-row)))
    (case (first row)
      (:point (%db-switch (second row)))
      (:raised (debug-raised))
      (t (%db-say "t turns a breakpoint off and on"))))
  nil)

(defun debug-help ()
  "How to use the debugger."
  (help "Debugging"))

;;; ---------------------------------------------------------------------------
;;; The console
;;;
;;; What the program printed, then `❯ ' and what you are typing. Output goes in
;;; above that line, wherever you are, by the prompt's overlay.

(defun %db-prompt-start ()
  "Where the console's prompt is. One that has been deleted is put back, and NIL is
a console that has been killed."
  (let ((info (and *db-console* (%query "buffer-text-info" *db-console* 0)))
        (place (and *db-prompt* (overlay-place *db-prompt*))))
    (cond ((null info) nil)
          ((and place (eql (first place) *db-console*)) (second place))
          (t (let* ((text (%query-string "buffer-text" *db-console* 0)) (end (length text))
                    (new (if (or (= end 0) (char= (char text (1- end)) #\Newline)) "" (string #\Newline))))
               (when (%replace-buffer-range *db-console* (second info) end end
                                            (concatenate 'string new "❯ "))
                 (setf *db-partial* nil)
                 (%db-set-prompt (+ end (length new)))))))))

(defun %db-set-prompt (at)
  (when *db-prompt* (ignore-errors (delete-overlay *db-prompt*)))
  (setf *db-prompt* (make-overlay at (1+ at) *db-console*))
  (when *db-prompt* (overlay-put *db-prompt* 'face "accent"))
  at)

(defun %db-print (text &optional face more)
  "Put TEXT above the line being typed, on a line of its own or, with MORE, going on
from an unfinished one. An edit that loses a race with your typing is worked out
again."
  (when (plusp (length text))
    (loop repeat 5
          for info = (and *db-console* (%query "buffer-text-info" *db-console* 0))
          for at = (and info (%db-prompt-start))
          while at
          do (let* (;; The newline after an unfinished line is not the program's, and
                    ;; goes when the rest of the line comes.
                    (start (- at (if (and more *db-partial*) 1 0)))
                    (whole (char= (char text (1- (length text))) #\Newline))
                    (new (if whole text (concatenate 'string text (string #\Newline)))))
               (when (%replace-buffer-range *db-console* (second info) start at new)
                 (setf *db-partial* (not whole))
                 (%db-set-prompt (+ start (length new)))
                 (when face
                   (let ((ov (make-overlay start (+ start (length text)) *db-console*)))
                     (when ov (overlay-put ov 'face face))))
                 (when (> start 400000) (%db-trim))
                 (return t))))))

(defun %db-trim ()
  "Drop the older half of the console."
  (let* ((info (%query "buffer-text-info" *db-console* 0))
         (text (%query-string "buffer-text" *db-console* 0))
         (end (position #\Newline text :start (floor (length text) 2))))
    (when end (%replace-buffer-range *db-console* (second info) 0 (1+ end) ""))))

(defun %db-console-submit (end)
  "Work out what is typed on the console's last line, up to END."
  (let* ((from (+ 2 (%db-prompt-start)))
         (text (and (<= from end) (string-trim '(#\Space #\Newline #\Tab) (buffer-substring from end)))))
    (when text
      (replace-region from (min (point-max) end) "")
      (when (string/= text "")
        (setf *db-asked* (cons text (remove text *db-asked* :test #'string=)) *db-recalled* -1)
        (%db-print (format nil "❯ ~a~%" text))
        (%db-evaluate text t (lambda (value bad)
                               (when (string/= value "")
                                 (%db-print (format nil "~a~%" value) (when bad "error"))))))
      (goto-char (point-max)))))

(defun debug-console-send ()
  "Work out the expression on the console's last line where the program is stopped.
It may change the program. In C++, a line starting with ` is a command for lldb."
  (%db-console-submit (point-max))
  nil)

(defun %db-console-changed ()
  "The console's text changed. A keymap cannot give `RET' a meaning of its own in one
buffer's Insert, so the newline it types is what says a line is finished."
  (let ((from (%db-prompt-start)))
    (when from
      (let* ((typed (buffer-substring from (point-max)))
             (end (position #\Newline typed :from-end t)))
        (cond (end (%db-console-submit (+ from end 1)))
              ((< (length typed) 2) (insert-at (point-max) " ")))))))

(defun debug-console-insert ()
  "Type at the end of the console's last line, or where the cursor is if it is there."
  (let ((from (%db-prompt-start)))
    (when (and from (< (point) (+ from 2))) (goto-char (point-max)))
    (set-evil-state "insert")
    (when (and from (>= (1+ (point)) (point-max))) (goto-char (point-max))))
  nil)

(defun %db-recall (by)
  (let ((to (+ *db-recalled* by)) (from (%db-prompt-start)))
    (when (and from (< -2 to (length *db-asked*)))
      (setf *db-recalled* to)
      (replace-region (+ from 2) (point-max) (if (< to 0) "" (nth to *db-asked*)))
      (goto-char (point-max)))))

(defun debug-console-previous ()
  "Put the expression asked before this one on the console's line."
  (%db-recall 1)
  nil)

(defun debug-console-next ()
  "Put the expression asked after this one on the console's line."
  (%db-recall -1)
  nil)

(defun debug-console ()
  "Go to the debugger's console, ready to type an expression."
  (%db-show-windows)
  (let ((window (find *db-console-name* (window-list) :key #'second :test #'string=)))
    (when window
      (select-window (first window))
      (set-evil-state "insert")
      (goto-char (point-max))))
  nil)

;;; ---------------------------------------------------------------------------
;;; Keys

(loop for (keys command label) on
      '("SPC d d" "debug-start" "Start, or go on"
        "SPC d b" "debug-breakpoint" "Breakpoint here, on or off"
        "SPC d B" "debug-breakpoint-when" "Breakpoint with a condition"
        "SPC d l" "debug-log-point" "Print here without stopping"
        "SPC d O" "debug-breakpoint-off" "This breakpoint off for now, or on"
        "SPC d X" "debug-breakpoints-clear" "Every breakpoint away"
        "SPC d a" "debug-start-with-arguments" "Start with arguments"
        "SPC d i" "debug-start-in-terminal" "Start in a terminal, for input"
        "SPC d P" "debug-program" "Start a program already built"
        "SPC d t" "debug-test" "Debug this test"
        "SPC d T" "debug-tests" "Debug all the tests"
        "SPC d c" "debug-continue" "Go on"
        "SPC d n" "debug-over" "Step over"
        "SPC d s" "debug-into" "Step into"
        "SPC d o" "debug-out" "Step out"
        "SPC d h" "debug-to-cursor" "Run to here"
        "SPC d p" "debug-pause" "Pause"
        "SPC d r" "debug-restart" "Start over"
        "SPC d q" "debug-stop" "Stop, then close the windows"
        "SPC d K" "debug-caller" "Up to the caller"
        "SPC d J" "debug-callee" "Back down"
        "SPC d e" "debug-evaluate" "Evaluate an expression"
        "SPC d k" "debug-value" "Value of what is here"
        "SPC d w" "debug-watch" "Watch an expression"
        "SPC d x" "debug-raised" "Stop at caught exceptions too"
        "SPC d u" "debug-windows" "Show or hide the windows"
        "SPC d C" "debug-console" "Go to the console"
        "SPC d ?" "debug-help" "Help")
      by #'cdddr
      do (define-leader keys command)
         (when (fboundp 'which-key-describe) (which-key-describe command label)))

;;; The keys other debuggers have. Not Shift-F11 for out: Shift is dropped from a
;;; function key before a keymap sees it.
(loop for (keys command) on
      '("<f5>" "debug-start" "<f6>" "debug-pause" "<f9>" "debug-breakpoint" "<f10>" "debug-over"
        "<f11>" "debug-into" "<f12>" "debug-out")
      by #'cddr
      do (dolist (state '("normal" "insert" "visual" "visual-line"))
           (define-key state keys command)))

(loop for (keys command) on
      '("<ret>" "debug-console-send" "i" "debug-console-insert" "C-p" "debug-console-previous"
        "C-n" "debug-console-next" "q" "debug-windows" "SPC m ?" "debug-help")
      by #'cddr
      do (define-mode-key 'debug-console-keys keys command))

(ui-keys "debug-panel")
(loop for (keys command) on
      '("<ret>" "debug-panel-open" "<tab>" "debug-panel-open" "a" "debug-watch" "t" "debug-panel-switch"
        "x" "debug-panel-remove" "q" "debug-windows" "SPC m ?" "debug-help")
      by #'cddr
      do (define-mode-key 'debug-panel keys command))

;;; What is a key of the panel or the console, and nothing anywhere else.
(dolist (n '("debug-panel" "debug-panel-open" "debug-panel-remove" "debug-panel-switch"
             "debug-console-keys"
             "debug-console-send" "debug-console-insert" "debug-console-previous"
             "debug-console-next"))
  (pushnew n *hidden-commands* :test #'string=))
