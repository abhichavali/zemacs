;;;; claude.lisp — ask Claude to change the editor you are sitting in
;;;;
;;;; `SPC a c' opens a prompt. What you type goes to Claude together with a few
;;;; lines about where you are, and Claude answers by *doing it*: it evaluates
;;;; Lisp in this image, so "try rose-pine with a bigger font" changes the theme
;;;; and the font while you watch, and it edits `init.lisp' when the change is
;;;; one to keep — after showing you the change and asking. It can also read
;;;; and edit the source buffer that sent the question. The answer streams
;;;; into a panel at the bottom right (the notice), progress goes to the status
;;;; line, and `SPC a l' shows the whole exchange.
;;;;
;;;; `⌘⏎' keeps it: from the prompt, over the answer panel or anywhere else, it
;;;; opens the conversation as a buffer in a floating window, with a line at the
;;;; bottom to write the next question on. See "The window", below.
;;;;
;;;; This is not `ai.lisp'. That file runs coding agents — Claude Code among
;;;; them — as terminal buffers, to work on *your project*. This one works
;;;; inside the editor, and it has no terminal: the
;;;; model is on the far side of a child process this file starts with
;;;; `rpc-start' and talks JSON-RPC to, `runtime/claude_agent.py', which asks it
;;;; through Anthropic's own command, `ant'. `M-x claude-setup' says whether that
;;;; is installed and signed in, and `M-x claude-login' signs it in.
;;;;
;;;; The division of labour is the one `docs/boundary.org' draws everywhere
;;;; else. The child owns the slow part — the HTTP round trips and the tool
;;;; loop — so nothing here ever blocks the image. This file owns what only the
;;;; image can do, and that is the whole of what the child may ask of it:
;;;;
;;;;   eval          read and evaluate a string, answer what it printed
;;;;   load-config   reload the init file, answer "ok" or the error
;;;;   confirm-edit  show a proposed change to the init file, answer "yes"/"no"
;;;;   read-source   read a page of the originating buffer's current text
;;;;   edit-source   confirm and replace an exact passage of that text
;;;;
;;;; and the two things it tells the editor, which this file decides how to
;;;; show: `status' (a progress line) and `say' (the answer so far, whole).
;;;;
;;;; **What you are trusting.** `eval' is unrestricted: Claude can call anything
;;;; you can, including `ext:run-program'. That is the feature — an assistant
;;;; that could only flip a fixed list of switches would not be able to write
;;;; you a command — and it is also why every form it evaluates is written to the
;;;; log, and why you should not ask it to act on the contents of a file you do
;;;; not trust. Live changes are not confirmed, because they are gone on restart; a
;;;; change to the file that runs at every start is, unless
;;;; `*claude-confirm-edits*' is NIL.
;;;;
;;;; No key and no token ever enters the image, or this repository's code: `ant'
;;;; keeps the sign-in and uses it.

(in-package :zemacs)

(defparameter *claude-ant* "ant"
  "Anthropic's `ant' command: a name to look for, or a whole path when another
program of that name (Apache's build tool is one) comes first on your $PATH.")

(defparameter *claude-python* "python3"
  "The Python that runs the agent. 3.9 is enough, with nothing installed in it.")

;;; DEFVAR: `claude-model' sets it too, and a reload of the config is no reason to
;;; forget what you picked.
(defvar *claude-model*
  (let ((named (ext:getenv "ZEMACS_CLAUDE_MODEL")))
    (if (plusp (length named)) named "claude-opus-5-6"))
  "The model `SPC a c', the chat window and `ai-reformat' ask, from the next
question on. `M-x claude-model' picks one from a list.")

(defparameter *claude-confirm-edits* t
  "When true, Claude shows you each config or source edit and applies it only
if you answer yes. NIL lets it edit without asking. Live settings changed by
evaluating Lisp are never asked about.")

(defun %claude-ant ()
  "Where `ant' is, or NIL.

Beyond $PATH, the places its installers put it: they may have run since this
editor started, and one started from the Dock may never have had them on it."
  (let ((found (or (executable-find (%expand-home *claude-ant*))
                   (and (not (find #\/ *claude-ant*))
                        (some (lambda (dir) (probe-file (%expand-home (format nil "~a/~a" dir *claude-ant*))))
                              '("~/.local/bin" "/opt/homebrew/bin" "/usr/local/bin" "~/homebrew/bin"))))))
    (and found (namestring found))))

;;; DEFVAR, all of them, and that is load-bearing rather than habit: an edit of
;;; the config ends with `load-config', which re-LOADs the init file, whose
;;; `(load-runtime-modules)' re-LOADs this file in the middle of the turn that
;;; asked for it. A DEFPARAMETER would forget the connection the answer is about
;;; to come back on, and the panel and prompt state of that turn.
(defvar *claude-conn* nil
  "The running agent, or NIL. The conversation's memory lives in that process,
so this is also what `claude-new' throws away.")

(defvar *claude-busy* nil
  "T between a question and its answer. One at a time: the agent is one loop.")

(defvar *claude-log* nil
  "The exchange so far, newest first, as strings. What `claude-log' prints.")

(defvar *claude-said* ""
  "This turn's answer so far, as the last `say' carried it.")

(defvar *claude-progress* nil
  "What Claude is doing at the moment, as a few words, or NIL between turns.")

(defvar *claude-panel* nil
  "Where this turn's notice stands: NIL (not shown yet), :SHOWN, or :DISMISSED
once it was shown and is gone — Escape takes it down without telling the image,
so this is how a stream knows to stop putting it back.")

(defvar *claude-confirm* nil
  "(CONN . ID) of the edit waiting on your answer, or NIL.")

(defvar *claude-source* nil
  "ID of the editable buffer that sent this turn, or NIL.")

(defvar *claude-last-source* nil
  "ID of the last editable buffer you were in that was not the Claude window:
what a question written in that window is about.")

(defvar *claude-chat* nil
  "The conversation as (QUESTION . ANSWER) pairs, newest first. What the window
is written from when it opens.")

(defvar *claude-buffer* nil
  "ID of the window's buffer once there has been one.")

(defparameter *claude-buffer-name* "*ask-claude*")

(defun %claude-note (text)
  (push text *claude-log*))

(defun %claude-panel (text)
  "Show TEXT in the notice, unless you dismissed it this turn or the window is
showing it."
  (case (if (%claude-window-p) :dismissed *claude-panel*)
    (:dismissed nil)
    (:shown (if (notice-shown-p)
                (notice-show text "Claude  ⌘⏎ to keep")
                (setf *claude-panel* :dismissed)))
    (t (notice-show text "Claude  ⌘⏎ to keep")
       (setf *claude-panel* :shown))))

(defun %claude-eval (code)
  "Evaluate every form in CODE and answer what was printed and the last value,
as one string. An error is caught and answered as text beginning `ERROR:' — the
model reads it and tries something else, which is the loop working."
  (%claude-note (format nil "  eval  ~a" code))
  ;; `eval-to-string' in `library.lisp' is the one implementation; the control
  ;; server's `eval_value' is its other caller.
  (values (eval-to-string code)))

(defun %claude-load-config ()
  "Re-read the init file and answer \"ok\" or \"ERROR: \" and what failed, with
its line, as a string.

`reload-config' with the outcome returned instead of shown, because the agent
has to *decide* on it: a config that no longer loads is put back as it was. A
syntax error applied nothing, so putting the file back and reloading is exact;
after an evaluation error the forms above it ran, and the reload of the restored
file is what overwrites them."
  (let ((err (if *config-file*
                 (%load-file-checked *config-file*)
                 "no config file is loaded")))
    (if err (format nil "ERROR: ~a" err) "ok")))

(defun %claude-diff (old new)
  "OLD and NEW as `- ' and `+ ' lines for the notice: five lines of each at most,
each cut to the panel's width, so the question fits without scrolling.

The notice wraps at 64 cells and shows the *tail* of anything taller than 14
rows, which for a diff would hide the lines being removed — so this cuts it
first, and the log keeps the whole of both."
  (flet ((side (mark text)
           (let* ((lines (split-string text #\Newline))
                  (more (- (length lines) 5)))
             (format nil "~{~a~%~}~@[  … and ~d more~%~]"
                     (mapcar (lambda (line)
                               (concatenate 'string mark
                                            (if (> (length line) 58)
                                                (concatenate 'string (subseq line 0 57) "…")
                                                line)))
                             (subseq lines 0 (min 5 (length lines))))
                     (and (plusp more) more)))))
    (string-right-trim '(#\Newline)
                       (concatenate 'string (side "- " old) (side "+ " new)))))

(defun %claude-confirm-edit (conn id params &optional (reply #'identity))
  "Show an edit and pass \"yes\" or \"no\" to REPLY before answering the agent.

The answer goes back from the prompt's callback, later: `completing-read'
returns before you type, so the request is answered from there with the saved
CONN and ID. The label names who is asking and what, because the prompt can
come up while you are typing elsewhere, and keystrokes meant for something else
must not read as consent — only \"yes\" applies the edit; anything else, Escape
included, is a no."
  (cond
    ((not *claude-confirm-edits*) (rpc-respond conn id (funcall reply "yes")))
    (*claude-confirm* (rpc-respond conn id "ERROR: Another edit is awaiting confirmation."))
    (t
      (let ((file (or (jget params "buffer")
                      (file-namestring (or (jget params "file") "init.lisp"))))
            (old (or (jget params "old") ""))
            (new (or (jget params "new") ""))
            (key (cons conn id)))
        (%claude-note (format nil "  edit? ~a~%- ~a~%+ ~a" file old new))
        (setf *claude-confirm* key)
        (notice-show (%claude-diff old new) (format nil "Claude wants to change ~a" file) t)
        (completing-read
         (format nil "Claude wants to change ~a (bottom right). Apply it? " file)
         ;; "no" first, so an Enter meant for some other prompt declines.
         '("no" "yes")
         (lambda (answer)
           ;; A stale prompt — the turn was stopped, or the agent restarted —
           ;; has already been answered "no" by whoever cleared this.
           (when (equal *claude-confirm* key)
             (let ((yes (equal answer "yes")))
               (setf *claude-confirm* nil)
               (%claude-note (format nil "  you: ~a" (if yes "yes" "no")))
               (rpc-respond conn id (funcall reply (if yes "yes" "no")))
               (%claude-progress "thinking…") ; not "waiting for you" any more
               ;; The diff replaced the answer in the notice; put it back.
               (if (and (eq *claude-panel* :shown) (plusp (length *claude-said*))
                        (not (%claude-window-p)))
                   (notice-show *claude-said* "Claude  ⌘⏎ to keep")
                   (notice-hide))))))))))

(defun %claude-read-source (params)
  (let* ((offset (or (jget params "offset") 0))
         (text (and *claude-source*
                    (%query "buffer-text-info" *claude-source* 0)
                    (%query-string "buffer-text" *claude-source* 0))))
    (cond ((not text) "ERROR: This request has no open, editable source buffer.")
          ((not (and (integerp offset) (<= 0 offset (length text))))
           "ERROR: Offset is outside the buffer.")
          (t (let ((end (min (+ offset 12000) (length text))))
               (format nil "Characters ~d to ~d of ~d~%~a"
                       offset end (length text) (subseq text offset end)))))))

(defun %claude-edit-source (conn id params)
  (let* ((buffer *claude-source*)
         (info (and buffer (%query "buffer-text-info" buffer 0)))
         (text (and info (%query-string "buffer-text" buffer 0)))
         (old (jget params "old"))
         (new (jget params "new"))
         (start (and text (stringp old) (search old text))))
    (cond
      ((not text) (rpc-respond conn id "ERROR: This request has no open, editable source buffer."))
      ((not (and (stringp old) (stringp new) (not (find (code-char 0) new))))
       (rpc-respond conn id "ERROR: Supply old and new text as strings."))
      ((or (null start)
           (and (zerop (length old)) (plusp (length text)))
           (/= start (search old text :from-end t)))
       (rpc-respond conn id "ERROR: Old text must match exactly once. Read the source and select a unique passage."))
      (t
       (%claude-confirm-edit
        conn id (jobj "buffer" (third info) "old" old "new" new)
        (lambda (answer)
          (cond ((not (equal answer "yes")) "ERROR: The user declined the source edit.")
                ((%replace-buffer-range buffer (second info) start (+ start (length old)) new)
                 (format nil "Updated ~a in the editor buffer. Save it to write it to disk." (third info)))
                (t "ERROR: The buffer changed, closed, or became read-only. Read it again before editing."))))))))

(defun %claude-request (conn id method params)
  "The agent asking the editor to act."
  (cond ((equal method "eval")
         (rpc-respond conn id (%claude-eval (or (jget params "code") ""))))
        ((equal method "load-config") (rpc-respond conn id (%claude-load-config)))
        ((equal method "confirm-edit") (%claude-confirm-edit conn id params))
        ((and *claude-busy* (eql conn *claude-conn*) (equal method "read-source"))
         (rpc-respond conn id (%claude-read-source params)))
        ((and *claude-busy* (eql conn *claude-conn*) (equal method "edit-source"))
         (%claude-edit-source conn id params))
        (t (rpc-respond conn id (format nil "ERROR: ~a is not something the editor does"
                                        method)))))

(defun %claude-notify (conn method params)
  (declare (ignore conn))
  (let ((text (or (jget params "text") "")))
    (cond ((equal method "status") (%claude-progress text))
          ((equal method "say") (%claude-answer text)))))

(defun %claude-progress (text)
  "Say that Claude is doing TEXT, on the status line and in the window."
  (when *claude-busy*
    (setf *claude-progress* text)
    (status-message (format nil "claude: ~a" text))
    (%claude-draw)))

(defun %claude-answer (text)
  "TEXT is this turn's answer as far as it has got: show it where it is shown."
  (setf *claude-said* text)
  (when *claude-chat* (setf (cdr (first *claude-chat*)) text))
  (%claude-draw)
  (%claude-panel text))

(defun %claude-finish (text)
  "The turn is over, with TEXT for its answer."
  (setf *claude-busy* nil *claude-progress* nil *claude-source* nil)
  (%claude-note (format nil "claude: ~a" text))
  (%claude-answer text)
  ;; Logged once, as one line: the status line has no room for more, and the
  ;; panel and `SPC a l' have it.
  (message (format nil "~:[claude: ~;~]~a" (eql 0 (search "claude: " text))
                   (substitute #\Space #\Newline text))))

(defun %claude-drop-confirm ()
  "Answer a pending `confirm-edit' with \"no\": nobody is waiting for yes."
  (when *claude-confirm*
    (rpc-respond (car *claude-confirm*) (cdr *claude-confirm*) "no")
    (setf *claude-confirm* nil)
    (notice-hide)))

(defun %claude-exit (conn report)
  (declare (ignore conn))
  (setf *claude-conn* nil *claude-confirm* nil)
  (when *claude-busy*
    (%claude-finish (format nil "claude: the agent stopped — ~a" report))))

(defun %claude-start ()
  "The live agent, starting one if need be. NIL if it would not start."
  (or (and (rpc-live-p *claude-conn*) *claude-conn*)
      (setf *claude-conn*
            (rpc-start *claude-python*
                       :args (list (namestring (runtime-file "claude_agent.py"))
                                   (%claude-ant)
                                   (if *config-file* (namestring *config-file*) "")
                                   (namestring *runtime-dir*))
                       :name "claude"
                       :on-request #'%claude-request
                       :on-notify #'%claude-notify
                       :on-exit #'%claude-exit))))

(defun %claude-context (window)
  "A few lines about where the user is, sent with every question. WINDOW is true
when the answer will be read in the window.

With the question and not in the system prompt, so the part of the request that
never changes stays byte-identical and cacheable."
  ;; From the window, the source's: the live buffer is the conversation.
  (let ((place (and (%claude-here-p) *claude-source* (%query "buffer-place" *claude-source* 0)))
        (name (and *claude-source* (third (%query "buffer-text-info" *claude-source* 0)))))
    (format nil "reply shown in: ~:[panel~;window~]~%~
                 buffer: ~a~%file: ~a~%editable source: ~:[no~;yes~]~%major mode: ~a~%modal state: ~a~%~
                 line ~a of ~a~%theme: ~a~%font: ~a at ~a pt, line spacing ~a%~%~
                 config file: ~a"
            window
            (if place name (buffer-name))
            (or (if place (first place) (buffer-file-name)) "none")
            *claude-source*
            (if place (second place) (major-mode)) (evil-state)
            (if place (third place) (line-number)) (if place (fourth place) (line-count))
            (or *current-theme* "none") (or *current-font* "the default") (font-size)
            (%query "line-spacing" 0 0)
            (or *config-file* "none"))))

(defun %claude-ready ()
  "The live agent, or NIL having said what it is missing."
  (cond ((null (%claude-ant))
         (message "claude: there is no `ant' command — M-x claude-setup says how to install it")
         nil)
        ((%claude-start))
        (t (message (format nil "claude: could not start ~a" *claude-python*)) nil)))

(defun claude-send (prompt &optional keep)
  "Send PROMPT to Claude. The answer arrives later, in a panel at the bottom
right, and is kept in the message log. With KEEP it arrives in the window
`claude-window' opens, as it does whenever that is on screen.

What `claude-ask' calls once it has the text, and what a command of your own
calls when the question is known in advance:

  (defun explain-key () (claude-send \"What does SPC p g do?\"))"
  (cond (*claude-busy* (message "claude: still working on the last one"))
        ((%claude-ready)
         (setf *claude-busy* t *claude-said* "" *claude-panel* nil *claude-progress* "thinking…"
               *claude-source* (if (%claude-here-p)
                                   (and *claude-last-source*
                                        (%query "buffer-text-info" *claude-last-source* 0)
                                        *claude-last-source*)
                                   (first (%query "buffer-text-info" 0 0))))
         ;; In this order: `%claude-draft-start' may need the question before.
         (%claude-write-question prompt)
         (push (cons prompt "") *claude-chat*)
         (%claude-note (format nil "you: ~a" prompt))
         (status-message "claude: thinking…")
         (rpc-request *claude-conn* "ask"
                      (jobj "prompt" prompt
                            "context" (%claude-context (or keep (%claude-window-p)))
                            "model" *claude-model*)
                      (lambda (result error)
                        (%claude-finish (or (jget result "text")
                                            (format nil "error: ~a" (jget error "message"))))))
         (when keep (claude-window)))))

(defun claude-ask ()
  "Ask Claude about the editor or edit the current source buffer. `SPC a c'.

Describe the change you want in plain words. Source edits appear in the buffer
after confirmation and can be undone or saved in the usual way. Lasting settings
go in your init file. Follow-ups continue the conversation until `M-x claude-new'.
`⌘⏎' in place of `RET' keeps the answer in a window you can write more in."
  (read-string "Ask Claude: "
               (lambda (prompt)
                 (when (and prompt (string/= "" (string-trim " " prompt)))
                   (claude-send prompt *prompt-meta*))))
  nil)

;;; ---------------------------------------------------------------------------
;;; Reformat
;;;
;;; For what no formatter knows how to tidy: notes, a pasted table, a log, a
;;; config file. The model is asked to move things about and change none of them,
;;; and that is checked here rather than believed: an answer that says the same
;;; goes straight into the buffer, one undo away, and one that does not is a
;;; question first.

(defparameter *ai-reformat-limit* 60000
  "The most characters `ai-reformat' sends at once. The whole of it has to come
back in one answer.")

(defun %reformat-tokens (text code)
  "What TEXT says, whatever its layout: its words, and in CODE every other mark
too, where a `-' for a `+' is not layout."
  (let ((tokens nil) (start nil))
    (loop for i from 0 to (length text)
          for c = (if (< i (length text)) (char text i) #\Space)
          do (cond ((alphanumericp c) (unless start (setf start i)))
                   (t (when start (push (subseq text start i) tokens) (setf start nil))
                      (when (and code (not (find c '(#\Space #\Tab #\Newline))))
                        (push (string c) tokens)))))
    (nreverse tokens)))

(defun %reformat-changes (old new code)
  "NIL when OLD and NEW say the same, else (WAS NOW): the run that differs."
  (let* ((a (%reformat-tokens old code)) (b (%reformat-tokens new code))
         (head (mismatch a b :test #'string=)))
    (when head
      (let ((tail (min (- (min (length a) (length b)) head)
                       (mismatch (reverse (nthcdr head a)) (reverse (nthcdr head b)) :test #'string=))))
        (flet ((run (tokens) (format nil "~{~a~^ ~}" (subseq tokens head (- (length tokens) tail)))))
          (list (run a) (run b)))))))

(defun %reformat-put (id version start old new)
  "NEW in place of OLD, if the buffer is still what was sent."
  (let ((at (and (eql id (first (%query "buffer-text-info" 0 0)))
                 (<= start (point) (+ start (length old)))
                 (+ start (%lsp-same-place old (- (point) start) new)))))
    (cond ((%replace-buffer-range id version start (+ start (length old)) new)
           (when at (goto-char at))
           (message "reformatted; u undoes it"))
          (t (message "reformat: the text changed meanwhile, so it was left alone")))))

(defun ai-reformat ()
  "Have Claude tidy the layout of this buffer, or of the selected lines. `SPC a ='.

For notes, tables, lists, logs, configuration: anything that reads badly. The
words stay as they are; if Claude changed any you see which and are asked.
`u' undoes the whole of it. For Python and C++ `SPC m f' is quicker and exact."
  (let* ((info (%query "buffer-text-info" 0 0)) (text (buffer-string)) (region (region))
         ;; Whole lines, since half of one has no layout.
         (start (if region
                    (let ((nl (position #\Newline text :end (car region) :from-end t))) (if nl (1+ nl) 0))
                    0))
         (end (or (and region (position #\Newline text :start (max start (1- (cdr region)))))
                  (length text)))
         (old (subseq text start end)) (code (derived-mode-p 'prog-mode)))
    (when region (set-evil-state "normal"))
    (cond ((null info) (message "reformat: this buffer cannot be edited"))
          ((string= "" (string-trim '(#\Space #\Tab #\Newline) old)) (message "reformat: nothing here"))
          ((> (length old) *ai-reformat-limit*)
           (message (format nil "reformat: ~d characters is too many at once (~d); select a part"
                            (length old) *ai-reformat-limit*)))
          ((%claude-ready)
           (status-message "claude: reformatting…")
           (rpc-request
            *claude-conn* "reformat"
            (jobj "text" old "mode" (major-mode) "width" (%query "fill-column" 0 0)
                  "model" *claude-model*)
            (lambda (result error)
              (let* ((new (jget result "text"))
                     (changes (and new (%reformat-changes old new code))))
                (cond (error (message (format nil "reformat: ~a" (jget error "message"))))
                      ((string= old new) (message "reformat: nothing to change"))
                      ((null changes) (%reformat-put (first info) (second info) start old new))
                      (t (notice-show (%claude-diff (first changes) (second changes))
                                      (format nil "Claude changed more than the layout of ~a" (third info))
                                      t)
                         (completing-read "This changes the text and not only its layout (bottom right). Apply it? "
                                          '("no" "yes")
                                          (lambda (answer)
                                            (notice-hide)
                                            (if (equal answer "yes")
                                                (%reformat-put (first info) (second info) start old new)
                                                (message "reformat: left alone")))))))))))
    nil))

;;; ---------------------------------------------------------------------------
;;; The window
;;;
;;; An ordinary buffer: the conversation, then a line beginning with `❯' to write
;;; the next question on. It opens floating, and floating is only how it is shown;
;;; dragged to an edge it is a pane like any other (`docs/model.org').
;;;
;;; The text carries its own structure, so nothing here holds an offset that
;;; an edit could make wrong: a question is the lines beginning with `❯', and the
;;; last of them is the one being written. Over it stands the foot of the
;;; conversation, a line beginning with `⋯' that names the model and, while Claude
;;; works, what it is doing. The answer in progress is what is between that and the
;;; last question above it.
;;;
;;; ponytail: the conversation above that line can be edited like any text. That
;;; changes what you see and not what Claude remembers.

(defun %claude-window-p ()
  "The window showing the conversation, as (ID NAME), or NIL."
  (find *claude-buffer-name* (window-list) :key #'second :test #'equal))

(defun %claude-here-p () (equal (buffer-name) *claude-buffer-name*))

(defun %claude-quoted (question)
  "QUESTION with every line marked as one of yours."
  (format nil "~{❯ ~a~^~%~}" (split-string question #\Newline)))

(defun %claude-clean (answer)
  "ANSWER with nothing in it that would read as a question."
  (substitute #\› #\❯ answer))

(defun %claude-foot ()
  "The line under the conversation, and what separates it from what you write."
  (format nil "⋯ ~a~@[ · ~a~]~%~%" *claude-model* *claude-progress*))

(defun %claude-text ()
  "The conversation so far as the buffer's text, ready for a question."
  (format nil "~:{~a~%~%~:[~a~%~%~;~*~]~}~a❯ "
          (mapcar (lambda (pair)
                    (list (%claude-quoted (car pair)) (equal (cdr pair) "") (%claude-clean (cdr pair))))
                  (reverse *claude-chat*))
          (%claude-foot)))

(defun %claude-last-line (mark text &optional (end (length text)))
  "Where the last line of TEXT before END that begins with MARK begins, or NIL."
  (let ((at (search (format nil "~%~a" mark) text :end2 end :from-end t)))
    (cond (at (1+ at))
          ((and (plusp end) (char= mark (char text 0))) 0))))

(defun %claude-below (text line)
  "Where what is under the LINE beginning there starts: after it and one blank."
  (let* ((end (or (position #\Newline text :start line) (length text)))
         (far (min (length text) (+ end 2))))
    (or (position #\Newline text :start end :end far :test #'char/=) far)))

(defun %claude-draft-start (text)
  "Where what is being written begins in TEXT: the last line marked `❯'.

You may have deleted that mark. Then it is what is under the foot or, with that
deleted too, the last paragraph, which is when the last `❯' is of the question
already asked."
  (let* ((mark (%claude-last-line #\❯ text)) (foot (%claude-last-line #\⋯ text))
         (gap (search (format nil "~%~%") text :from-end t))
         (asked (and *claude-chat* (%claude-quoted (car (first *claude-chat*))))))
    (cond ((and foot (> foot (or mark -1))) (%claude-below text foot))
          ((null mark) 0)
          ((and asked gap (> gap mark) (eql (mismatch asked text :start2 mark) (length asked)))
           (+ gap 2))
          (t mark))))

(defun %claude-edit-window (change)
  "CHANGE takes the conversation's text and where what is being written starts,
and answers (START END NEW), or NIL for nothing to do. The buffer need not be on
screen; an edit that loses a race with your typing is worked out again."
  (loop repeat 5
        for info = (and *claude-buffer* (%query "buffer-text-info" *claude-buffer* 0))
        while info
        do (let* ((text (%query-string "buffer-text" *claude-buffer* 0))
                  (edit (funcall change text (%claude-draft-start text))))
             (when (or (null edit)
                       (apply #'%replace-buffer-range *claude-buffer* (second info) edit))
               (return t)))))

(defun %claude-write-question (question)
  "Put QUESTION above the line being written, as asked, and the foot under it."
  (%claude-edit-window
   (lambda (text draft)
     (let ((foot (%claude-last-line #\⋯ text draft)))
       (list (if (and foot (= (%claude-below text foot) draft)) foot draft)
             draft
             (format nil "~a~%~%~a" (%claude-quoted question) (%claude-foot)))))))

(defun %claude-draw ()
  "Bring the last answer and the foot up to date, touching only what changed."
  (let ((new (format nil "~@[~a~%~%~]~a"
                     (and *claude-chat* (string/= "" (cdr (first *claude-chat*)))
                          (%claude-clean (cdr (first *claude-chat*))))
                     (%claude-foot))))
    (%claude-edit-window
     (lambda (text draft)
       (let* ((asked (and *claude-chat* (%claude-last-line #\❯ text draft)))
              (start (if asked (min draft (%claude-below text asked)) 0))
              (head (string/= text new :start1 start :end1 draft)))
         (when head
           (let* ((same (- head start))
                  (after (mismatch text new :start1 head :end1 draft :start2 same :from-end t))
                  (kept (if after (- draft after) 0)))
             (list head (- draft kept) (subseq new same (- (length new) kept))))))))))

(defvar *claude-bands* nil
  "The overlays behind your questions in the window, to be made again from the text.")

(defun %claude-paint ()
  "Draw a band behind each question asked, when the window is where you are.

ponytail: one asked from another window with this one open gets its band when you
come back to it, since the text it is made from is read off the live buffer. Its colour
is the text's (`❯' in `crates/syntax/src/markdown.rs') and is there at once."
  (when (%claude-here-p)
    (mapc #'delete-overlay *claude-bands*)
    (setf *claude-bands* nil)
    (let* ((text (buffer-string)) (draft (%claude-draft-start text)))
      (loop for start = 0 then (1+ end)
            for end = (position #\Newline text :start (min start draft) :end draft)
            while end
            when (and (< start end) (char= #\❯ (char text start)))
              do (let ((band (make-overlay start end)))
                   (overlay-put band 'line-background "popup")
                   (push band *claude-bands*))))))

;;; Minor, over `text-mode': what the text wants — wrapping, no gutter — is what
;;; prose wants, and a config has already said which modes those are.
(define-minor-mode claude-chat
  "The keys of the Claude window: `RET' or `⌘⏎' sends, `q' closes it.")

(defun claude-window ()
  "Show the conversation with Claude in a floating window, ready for the next
question. `⌘⏎'. Drag its title bar to move it, an edge to size it, or drag it to
a side or corner of the frame to make it a pane there."
  (let ((shown (%claude-window-p)))
    (notice-hide)
    (cond (shown (select-window (first shown)))
          (t (%do "open-float" nil 0 0)
             (create-buffer *claude-buffer-name*)
             (unless (minor-mode-p 'claude-chat)
               (text-mode)
               (set-language "markdown")
               (enable-minor-mode 'claude-chat)
               (setf *claude-buffer* (first (%query "buffer-text-info" 0 0)))
               (replace-region 0 (point-max) (%claude-text)))))
    (%claude-paint)
    ;; In this order: Normal keeps point off the end of a line.
    (set-evil-state "insert")
    (goto-char (point-max)))
  nil)

(defun claude-window-send ()
  "Send the question written at the bottom of the Claude window."
  (let* ((text (buffer-string)) (draft (%claude-draft-start text))
         (question (string-trim '(#\Space #\Newline #\❯) (subseq text draft))))
    (cond (*claude-busy* (message "claude: still working on the last one"))
          ((string= question "") (set-evil-state "insert") (goto-char (point-max)))
          (t (claude-send question)
             ;; Only what was sent is taken away: with no agent installed this
             ;; is still the only copy of what you wrote.
             (when *claude-busy*
               (let ((text (buffer-string)))
                 (replace-region (%claude-draft-start text) (length text) "❯ "))
               (%claude-paint))
             (goto-char (point-max)))))
  nil)

(defun claude-window-close ()
  "Close the Claude window. The conversation is kept: `⌘⏎' brings it back."
  (if (rest (window-list)) (delete-window) (kill-buffer *claude-buffer-name*)))

(defun claude-meta-return ()
  "`⌘⏎': send, in the Claude window; anywhere else, open it. In org text it is
org's own `M-<ret>', unless Claude's answer is up."
  (cond ((%claude-here-p) (claude-window-send))
        ((and (derived-mode-p 'org-mode)
              (not (and (eq *claude-panel* :shown) (notice-shown-p))))
         (org-meta-return))
        (t (claude-window))))

(defun %claude-remember-source ()
  (unless (%claude-here-p)
    (let ((info (%query "buffer-text-info" 0 0)))
      (when info (setf *claude-last-source* (first info))))))

(add-hook '*buffer-switch-functions* '%claude-remember-source)
(add-hook '*buffer-switch-functions* '%claude-paint)

(defun claude-help ()
  "How to use the assistant and its window."
  (help "Ask Claude"))

(defun claude-new ()
  "Forget the conversation and start a fresh one with the next question."
  (%claude-drop-confirm)
  ;; An `ant' it was in the middle of finds nobody reading, and ends.
  (when *claude-conn* (rpc-stop *claude-conn*))
  (setf *claude-conn* nil *claude-busy* nil *claude-progress* nil *claude-source* nil)
  ;; What is being written stays; found first, while the last question is known.
  (%claude-edit-window (lambda (text draft) (declare (ignore text)) (list 0 draft (%claude-foot))))
  (setf *claude-chat* nil)
  (message "claude: new conversation"))

(defun claude-stop ()
  "Stop Claude mid-answer. The conversation is kept."
  (cond ((not *claude-busy*) (message "claude: nothing to stop"))
        (t (%claude-drop-confirm)
           (setf *claude-source* nil)
           (rpc-notify *claude-conn* "interrupt")
           (%claude-progress "stopping…"))))

(defun claude-model ()
  "Pick the model that answers `SPC a c' and the chat window, from those your
account has. The conversation goes on with it. For good, set `*claude-model*' in
your config, or `$ZEMACS_CLAUDE_MODEL'."
  (when (%claude-ready)
    (rpc-request
     *claude-conn* "models" nil
     (lambda (result error)
       (if error
           (message (format nil "claude: ~a" (jget error "message")))
           (completing-read
            (format nil "Model (now ~a): " *claude-model*) (jget result "models")
            (lambda (name)
              (when (plusp (length name))
                (setf *claude-model* name)
                (%claude-draw)
                (message (format nil "claude: ~a answers the next question" name)))))))))
  nil)

(defun claude-login ()
  "Sign in to Anthropic: runs `ant auth login' in a terminal, which opens your
browser. Once; `ant' keeps the sign-in, and `SPC a c' uses it from then on."
  (if (%claude-ant)
      (terminal (format nil "rerun:claude-login:'~a' auth login" (%claude-ant)))
      (claude-setup))
  nil)

(defun claude-setup ()
  "Check what `SPC a c' runs on, Anthropic's `ant' command: which one was found
and whether it is signed in, or how to install it. `q' closes the page."
  (let ((ant (%claude-ant)))
    (cond (ant
           (terminal (format nil "output:claude-setup:/bin/sh -c ~s"
                             (format nil "echo '~a'; '~a' --version; '~a' auth status; echo; echo 'M-x claude-login signs in.'"
                                     ant ant ant))))
          (t (create-buffer "*claude-setup*")
             (replace-region 0 (point-max) (format nil "~
SPC a c needs Anthropic's `ant' command, and there is none on this machine. Either

    curl -fsSL https://platform.claude.com/install/ant.sh | sh

or, with Homebrew,

    brew install anthropics/tap/ant

Then M-x claude-login, which opens your browser to sign in.
"))
             (goto-char 0))))
  nil)

(defun claude-log ()
  "Show this session's exchange with Claude, every evaluated form included."
  (let ((text (format nil "~{~a~%~}" (reverse *claude-log*))))
    (create-buffer "*claude-log*")
    (replace-region 0 (point-max) text)
    (goto-char (point-max))))

(define-leader "SPC a c" "claude-ask")
(define-leader "SPC a l" "claude-log")
(define-leader "SPC a =" "ai-reformat")

;;; Every state you can be reading or typing in, and org over its own binding,
;;; which `claude-meta-return' still answers with.
(dolist (mode '("normal" "insert" "visual" "visual-line" "org-mode"))
  (define-key mode "M-<ret>" "claude-meta-return"))
(loop for (keys command) on
      '("<ret>" "claude-window-send"  "q" "claude-window-close"
        "SPC m m" "claude-model"
        "SPC m n" "claude-new"        "SPC m s" "claude-stop"
        "SPC m l" "claude-log"        "SPC m ?" "claude-help")
      by #'cddr
      do (define-mode-key 'claude-chat keys command))
