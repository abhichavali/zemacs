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
;;;; This is not `ai.lisp'. That file runs coding agents — Claude Code among
;;;; them — as terminal buffers, to work on *your project*. This one works
;;;; inside the editor, and it has no terminal: the
;;;; model is on the far side of a child process this file starts with
;;;; `rpc-start' and talks JSON-RPC to, `runtime/claude_sdk_agent.py' on the
;;;; Claude Agent SDK. The SDK lives in a venv of its own, `*claude-venv*', which
;;;; `M-x claude-setup' makes.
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
;;;; you a command — and it is also why this talks only to the API with your own
;;;; key, why every form it evaluates is written to the log, and why you should
;;;; not ask it to act on the contents of a file you do not trust. Live changes
;;;; are not confirmed, because they are gone on restart; a change to the file
;;;; that runs at every start is, unless `*claude-confirm-edits*' is NIL.
;;;;
;;;; The key is read from `$ANTHROPIC_API_KEY', else from `*claude-key-file*',
;;;; which `M-x claude-set-key' writes with mode 600. It never enters the image
;;;; after that: the child reads the file itself.

(in-package :zemacs)

(defparameter *claude-key-file* "~/.zemacs.d/anthropic-key"
  "Where the API key is kept when `$ANTHROPIC_API_KEY' is not set.")

(defparameter *claude-venv* "~/.zemacs.d/claude-venv"
  "The Python environment with `claude-agent-sdk' in it, which `SPC a c' runs
on. `M-x claude-setup' makes it.")

(defparameter *claude-confirm-edits* t
  "When true, Claude shows you each config or source edit and applies it only
if you answer yes. NIL lets it edit without asking. Live settings changed by
evaluating Lisp are never asked about.")

(defun %claude-sdk-python ()
  "The venv's interpreter, or NIL when there is no venv."
  (let ((python (%expand-home (format nil "~a/bin/python" *claude-venv*))))
    (and (probe-file python) python)))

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

(defvar *claude-panel* nil
  "Where this turn's notice stands: NIL (not shown yet), :SHOWN, or :DISMISSED
once it was shown and is gone — Escape takes it down without telling the image,
so this is how a stream knows to stop putting it back.")

(defvar *claude-confirm* nil
  "(CONN . ID) of the edit waiting on your answer, or NIL.")

(defvar *claude-source* nil
  "ID of the editable buffer that sent this turn, or NIL.")

(defun %claude-note (text)
  (push text *claude-log*))

(defun %claude-panel (text)
  "Show TEXT in the notice, unless you dismissed it this turn."
  (case *claude-panel*
    (:dismissed nil)
    (:shown (if (notice-shown-p)
                (notice-show text "Claude")
                (setf *claude-panel* :dismissed)))
    (t (notice-show text "Claude")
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
        (notice-show (%claude-diff old new) (format nil "Claude wants to change ~a" file))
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
               (status-message "claude: thinking…") ; not "waiting for you" any more
               ;; The diff replaced the answer in the notice; put it back.
               (if (and (eq *claude-panel* :shown) (plusp (length *claude-said*)))
                   (notice-show *claude-said* "Claude")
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
    (cond ((equal method "status") (status-message text))
          ((equal method "say") (setf *claude-said* text)
                                (%claude-panel text)))))

(defun %claude-drop-confirm ()
  "Answer a pending `confirm-edit' with \"no\": nobody is waiting for yes."
  (when *claude-confirm*
    (rpc-respond (car *claude-confirm*) (cdr *claude-confirm*) "no")
    (setf *claude-confirm* nil)
    (notice-hide)))

(defun %claude-exit (conn report)
  (declare (ignore conn))
  (setf *claude-conn* nil *claude-confirm* nil *claude-source* nil)
  (when *claude-busy*
    (setf *claude-busy* nil)
    (message (format nil "claude: the agent stopped — ~a" report))))

(defun %claude-start ()
  "The live agent, starting one if need be. NIL if it would not start."
  (or (and (rpc-live-p *claude-conn*) *claude-conn*)
      (setf *claude-conn*
            (rpc-start (%claude-sdk-python)
                       :args (list (namestring (runtime-file "claude_sdk_agent.py"))
                                   (%expand-home *claude-key-file*)
                                   (if *config-file* (namestring *config-file*) "")
                                   (namestring *runtime-dir*))
                       :name "claude"
                       :on-request #'%claude-request
                       :on-notify #'%claude-notify
                       :on-exit #'%claude-exit))))

(defun %claude-context ()
  "A few lines about where the user is, sent with every question.

With the question and not in the system prompt, so the part of the request that
never changes stays byte-identical and cacheable."
  (format nil "buffer: ~a~%file: ~a~%editable source: ~:[no~;yes~]~%major mode: ~a~%modal state: ~a~%~
               line ~a of ~a~%theme: ~a~%font: ~a at ~a pt, line spacing ~a%~%~
               config file: ~a"
          (buffer-name) (or (buffer-file-name) "none") *claude-source* (major-mode) (evil-state)
          (line-number) (line-count)
          (or *current-theme* "none") (or *current-font* "the default") (font-size)
          (%query "line-spacing" 0 0)
          (or *config-file* "none")))

(defun claude-send (prompt)
  "Send PROMPT to Claude. The answer arrives later, in a panel at the bottom
right, and is kept in the message log.

What `claude-ask' calls once it has the text, and what a command of your own
calls when the question is known in advance:

  (defun explain-key () (claude-send \"What does SPC p g do?\"))"
  (cond (*claude-busy* (message "claude: still working on the last one"))
        ((null (%claude-sdk-python))
         (message (format nil "claude: no agent at ~a — run M-x claude-setup to install it"
                          *claude-venv*)))
        ((null (%claude-start))
         (message (format nil "claude: could not start ~a" (%claude-sdk-python))))
        (t (setf *claude-busy* t *claude-said* "" *claude-panel* nil
                 *claude-source* (first (%query "buffer-text-info" 0 0)))
           (%claude-note (format nil "you: ~a" prompt))
           (status-message "claude: thinking…")
           (rpc-request *claude-conn* "ask"
                        (jobj "prompt" prompt "context" (%claude-context))
                        (lambda (result error)
                          (setf *claude-busy* nil *claude-source* nil)
                          (let ((text (or (jget result "text")
                                          (format nil "error: ~a" (jget error "message")))))
                            (%claude-note (format nil "claude: ~a" text))
                            (%claude-panel text)
                            ;; Logged once, as one line: the status line has no
                            ;; room for more, and the panel and `SPC a l' have it.
                            (message (format nil "claude: ~a"
                                             (substitute #\Space #\Newline text)))))))))

(defun claude-ask ()
  "Ask Claude about the editor or edit the current source buffer. `SPC a c'.

Describe the change you want in plain words. Source edits appear in the buffer
after confirmation and can be undone or saved in the usual way. Lasting settings
go in your init file. Follow-ups continue the conversation until `M-x claude-new'."
  (read-string "Ask Claude: "
               (lambda (prompt)
                 (when (and prompt (string/= "" (string-trim " " prompt)))
                   (claude-send prompt))))
  nil)

(defun claude-new ()
  "Forget the conversation and start a fresh one with the next question."
  (%claude-drop-confirm)
  (when *claude-conn* (rpc-stop *claude-conn*))
  (setf *claude-conn* nil *claude-busy* nil *claude-source* nil)
  (message "claude: new conversation"))

(defun claude-stop ()
  "Stop Claude mid-answer. The conversation is kept."
  (cond ((not *claude-busy*) (message "claude: nothing to stop"))
        (t (%claude-drop-confirm)
           (setf *claude-source* nil)
           (rpc-notify *claude-conn* "interrupt")
           (status-message "claude: stopping…"))))

(defun claude-setup ()
  "Install what `SPC a c' runs on: a Python venv at `*claude-venv*' with the
Claude Agent SDK in it, made with `uv'. The output is shown in a pane; `q'
dismisses it."
  (let ((venv (%expand-home *claude-venv*)))
    (if (not (executable-find "uv"))
        (message "claude: claude-setup needs uv on $PATH — brew install uv")
        ;; `--allow-existing' so running it again over a half-made venv
        ;; repairs it instead of stopping at a question nobody can answer.
        (terminal (format nil "output:claude-setup:/bin/sh -c ~s"
                          (format nil "uv venv --allow-existing '~a' && uv pip install --python '~a/bin/python' claude-agent-sdk && echo 'Done: SPC a c is ready.'"
                                  venv venv)))))
  nil)

(defun claude-log ()
  "Show this session's exchange with Claude, every evaluated form included."
  (let ((text (format nil "~{~a~%~}" (reverse *claude-log*))))
    (create-buffer "*claude-log*")
    (replace-region 0 (point-max) text)
    (goto-char (point-max))))

(defun claude-set-key ()
  "Save your Anthropic API key to `*claude-key-file*', readable only by you.

Asked for once. The key goes to that file and nowhere else — not into a
variable, not into the log — and the agent reads the file itself."
  (read-string "Anthropic API key: "
               (lambda (key)
                 (when (and key (string/= "" key))
                   (let ((path (%expand-home *claude-key-file*)))
                     (with-open-file (s path :direction :output :if-exists :supersede)
                       (write-string (string-trim " " key) s))
                     (ext:chmod path #o600)
                     (message (format nil "claude: key saved to ~a" *claude-key-file*))))))
  nil)

(define-leader "SPC a c" "claude-ask")
(define-leader "SPC a l" "claude-log")
