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
;;;; opens the conversation as a page in a floating window, with a box at the
;;;; bottom to write the next question in. See "The window", below.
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
;;;; and the three things it tells the editor, which this file decides how to
;;;; show: `status' (a progress line), `say' (the answer so far, whole) and `tool'
;;;; (one it runs, and what came of it).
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
  "The exchange so far, newest first: (TIME KIND TEXT ANSWER), what `claude-log' shows.")

(defvar *claude-said* ""
  "This turn's answer so far, as the last `say' carried it.")

(defvar *claude-progress* nil
  "What Claude is doing at the moment, as a few words, or NIL between turns.")

(defvar *claude-panel* nil
  "Where this turn's notice stands: NIL (not shown yet), :SHOWN, or :DISMISSED
once it was shown and is gone — Escape takes it down without telling the image,
so this is how a stream knows to stop putting it back.")

(defvar *claude-confirm* nil
  "The edit waiting on your answer, or NIL: a plist of the request it answers, `:conn' and
`:id', of the change, `:file', `:old' and `:new', and of `:reply', which makes the answer
out of \"yes\" or \"no\".")

(defvar *claude-orphan* nil
  "The edit that has been asked about in a prompt, since there was no window to ask in.")

(defvar *claude-source* nil
  "ID of the editable buffer that sent this turn, or NIL.")

(defvar *claude-last-source* nil
  "ID of the last editable buffer you were in that was not the Claude window:
what a question written in that window is about.")

(defstruct (claude-turn (:conc-name %turn-))
  "A question and what came of it. ANSWER is the text of it as the panel has it; PARTS are
what a page has: the text, the tools that ran and the notes between them, in order. TROUBLE
is (KIND . WORDS) when it ended otherwise than by being answered. KEPT is the nodes of one
that is over, until something in it is opened."
  question (answer "") parts trouble kept)

(defstruct (claude-part (:conc-name %part-))
  "A part of an answer, the Nth. KIND is :TEXT, :NOTE or :TOOL, and a tool has a NAME, its
INPUT, its STATE as the agent says it and its ANSWER. OPEN is whether you opened it.

KEPT is its nodes, from `scene-keep', until it changes. Of a text it is (TEXT . BLOCKS), a
block with its own nodes each, because a text changes ten times a second and only at its
end: see `%claude-text-nodes'."
  n kind (text "") name input state answer open kept)

(defvar *claude-chat* nil
  "The conversation, a `claude-turn' for each question, newest first.")

(defvar *claude-buffer* nil
  "ID of the window's buffer once there has been one.")

(defparameter *claude-buffer-name* "*ask-claude*")

(defun %claude-note (kind text)
  "Write TEXT in the log: what you asked, what Claude answered, or what it did. The entry
is answered, whose fourth is what came of it."
  (first (push (list (get-universal-time) kind text nil) *claude-log*)))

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
  (let ((entry (%claude-note "eval" code))) ; before it runs, which may be the end of us
    ;; `eval-to-string' in `library.lisp' is the one implementation; the control
    ;; server's `eval_value' is its other caller.
    (setf (fourth entry) (values (eval-to-string code)))))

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
  "Show an edit and pass \"yes\" or \"no\" to REPLY before answering the agent, later:
`%claude-decide' does, when you have said which. Where the window is on screen it asks
there, and nothing takes the keyboard from you; otherwise a prompt does."
  (cond
    ((not *claude-confirm-edits*) (rpc-respond conn id (funcall reply "yes")))
    (*claude-confirm* (rpc-respond conn id "ERROR: Another edit is awaiting confirmation."))
    (t (setf *claude-confirm*
             (list :conn conn :id id :reply reply
                   :file (or (jget params "buffer") (file-namestring (or (jget params "file") "init.lisp")))
                   :old (or (jget params "old") "") :new (or (jget params "new") "")))
       (cond ((%claude-window-p)
              (%claude-draw)
              (unless (%claude-here-p)
                (message (format nil "Claude wants to change ~a: its window asks" (getf *claude-confirm* :file)))))
             (t (%claude-prompt-edit))))))

(defun %claude-prompt-edit ()
  "Ask about the edit that is waiting in a prompt, with the change in the panel.

The label names who is asking and what, because the prompt can come up while you are
typing elsewhere, and keystrokes meant for something else must not read as consent: only
\"yes\" applies the edit; anything else, Escape included, is a no."
  (let* ((edit *claude-confirm*) (file (getf edit :file)))
    (setf *claude-orphan* edit)
    (notice-show (%claude-diff (getf edit :old) (getf edit :new)) (format nil "Claude wants to change ~a" file) t)
    (completing-read
     (format nil "Claude wants to change ~a (bottom right). Apply it? " file)
     ;; "no" first, so an Enter meant for some other prompt declines.
     '("no" "yes")
     (lambda (answer)
       ;; A stale prompt — the turn was stopped, or the agent restarted, or the window was
       ;; opened and answered — has already had its answer.
       (when (eq *claude-confirm* edit)
         (%claude-decide (equal answer "yes"))
         ;; The diff replaced the answer in the notice; put it back.
         (if (and (eq *claude-panel* :shown) (plusp (length *claude-said*)) (not (%claude-window-p)))
             (notice-show *claude-said* "Claude  ⌘⏎ to keep")
             (notice-hide)))))))

(defun %claude-decide (yes)
  "Answer the edit that is waiting: YES applies it."
  (let ((edit *claude-confirm*) (answer (if yes "yes" "no")))
    (when edit
      (setf *claude-confirm* nil)
      (setf (fourth (%claude-note "edit" (format nil "~a~%- ~a~%+ ~a" (getf edit :file) (getf edit :old) (getf edit :new))))
            (format nil "you: ~a" answer))
      (rpc-respond (getf edit :conn) (getf edit :id) (funcall (getf edit :reply) answer))
      (%claude-progress "thinking…")))) ; not "waiting for you" any more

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

(defun %claude-part (n kind)
  "Part N of the answer that is arriving, made if this is the first of it."
  (let* ((turn (first *claude-chat*)) (parts (%turn-parts turn)) (n (or n 0)))
    (or (find n parts :key #'%part-n)
        (let ((part (make-claude-part :n n :kind kind)))
          (setf (%turn-parts turn) (sort (cons part parts) #'< :key #'%part-n))
          part))))

(defun %claude-notify (conn method params)
  (declare (ignore conn))
  ;; What an agent says that was stopped and replaced is about nothing that is here.
  (when (and *claude-busy* *claude-chat*)
    (let ((text (or (jget params "text") "")) (n (jget params "part")))
      (cond ((equal method "status") (%claude-progress text))
            ((equal method "say")
             (let ((part (%claude-part n (if (jget params "note") :note :text))))
               (setf (%part-text part) text)
               (when (jget params "note") (%claude-stale part))
               (%claude-answer text)))
            ((equal method "tool") (%claude-tool (%claude-part n :tool) params))))))

(defun %claude-tool (part params)
  "PART is a tool, and PARAMS how far it has got."
  (setf (%part-name part) (jget params "name") (%part-input part) (jget params "input")
        (%part-state part) (jget params "state") (%part-answer part) (jget params "answer"))
  (%claude-stale part)
  ;; The forms and the edits are in the log already, from where they were done.
  (when (and (member (%part-state part) '("ok" "error") :test #'equal)
             (not (member (%part-name part) '("eval_lisp" "edit_config" "edit_source") :test #'equal)))
    (multiple-value-bind (verb what) (%claude-tool-words part)
      (%claude-note (subseq verb 0 (position #\Space verb)) (or what verb))))
  (%claude-draw))

(defun %claude-progress (text)
  "Say that Claude is doing TEXT, on the status line and in the window."
  (when *claude-busy*
    (setf *claude-progress* text)
    (status-message (format nil "claude: ~a" text))
    (%claude-draw)))

(defun %claude-answer (text)
  "TEXT is this turn's answer as far as it has got: show it where it is shown."
  (setf *claude-said* text)
  (when *claude-chat* (setf (%turn-answer (first *claude-chat*)) text))
  (%claude-draw)
  (%claude-panel text))

(defun %claude-finish (text &optional trouble)
  "The turn is over, with TEXT for its answer and, if it came to nothing, the kind of
TROUBLE there was."
  (setf *claude-busy* nil *claude-progress* nil *claude-source* nil)
  (%claude-note "claude" text)
  (let ((turn (first *claude-chat*)) (start (if (eql 0 (search "claude: " text)) 8 0)))
    (when turn
      (cond (trouble (setf (%turn-trouble turn) (cons trouble (subseq text start))))
            ;; What nobody said in parts, which the agent always does.
            ((null (%turn-parts turn)) (setf (%part-text (%claude-part 0 :text)) text)))))
  (%claude-answer text)
  ;; Logged once, as one line: the status line has no room for more, and the
  ;; panel and `SPC a l' have it.
  (message (format nil "~:[claude: ~;~]~a" (eql 0 (search "claude: " text))
                   (substitute #\Space #\Newline text))))

(defun %claude-drop-confirm ()
  "Answer an edit that is waiting with \"no\": nobody is, any more."
  (when *claude-confirm*
    (rpc-respond (getf *claude-confirm* :conn) (getf *claude-confirm* :id) "no")
    (setf *claude-confirm* nil)
    (notice-hide)))

(defun %claude-exit (conn report)
  (declare (ignore conn))
  (setf *claude-conn* nil *claude-confirm* nil)
  (when *claude-busy*
    (%claude-finish (format nil "claude: the agent stopped — ~a" report) "error")))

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
         ;; The one before is over, and is drawn once more without what is only the last's.
         (when *claude-chat* (setf (%turn-kept (first *claude-chat*)) nil))
         (push (make-claude-turn :question prompt) *claude-chat*)
         (setf *claude-earlier* 0)
         (%claude-note "you" prompt)
         (%claude-draw)
         ;; However far up you were reading, you want to see this answered.
         (when (%claude-here-p) (scene-bottom))
         (status-message "claude: thinking…")
         (rpc-request *claude-conn* "ask"
                      (jobj "prompt" prompt
                            "context" (%claude-context (or keep (%claude-window-p)))
                            "model" *claude-model*)
                      (lambda (result error)
                        (if error
                            (%claude-finish (format nil "error: ~a" (jget error "message")) "error")
                            (%claude-finish (or (jget result "text") "") (jget result "trouble")))))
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
;;; An ordinary buffer holding the one thing that is yours, the question you are
;;; writing, and a page round it: the conversation above, the keys below. So all of vim
;;; works on what you write, and nothing of the conversation can be edited by accident or
;;; is in the way of `G' and `d G'. It opens floating, and floating is only how it is
;;; shown; dragged to an edge it is a pane like any other (`docs/model.org').
;;;
;;; The page is a conversation in a buffer and not a chat: your questions are its
;;; headings, with the `>' of a prompt in the margin; an answer is text under one; and a
;;; tool that ran is one quiet line which opens.
;;;
;;; It is built again for every few words that arrive, and what makes that cheap is that
;;; only the last part of it is: each part keeps its nodes (`scene-keep') until it changes.

(defun %claude-window-p ()
  "The window showing the conversation, as (ID NAME), or NIL."
  (find *claude-buffer-name* (window-list) :key #'second :test #'equal))

(defun %claude-here-p () (equal (buffer-name) *claude-buffer-name*))

(defvar *claude-about* nil
  "What the agent said of `ant' when it was last asked, as `about' answers it.")

(defvar *claude-earlier* 0
  "How many more of the conversation's turns than fit are on the page: you asked for them.")

(defparameter *claude-page-room* 12000
  "How many characters of the conversation are on the page at once: as many of the last
turns as fit, and a button for those before them. A page is laid out whole each time a
few more words arrive, so how long one is is how long that takes.")

(defparameter *claude-tools*
  '(("eval_lisp" "eval" "code") ("read_source" "read the buffer") ("edit_source" "edit the buffer")
    ("read_file" "read" "path") ("grep" "grep" "pattern") ("glob" "find" "pattern")
    ("edit_config" "edit the config"))
  "What the line of each tool says: a few words, and which part of what it was given.")

(defvar *claude-margin* 22
  "The room for a mark beside a turn: an icon at the size of the largest font, since a theme
that sits close takes some of the gap after it.")

(defun %claude-beside (mark &rest body)
  "BODY with MARK, a run, in the margin."
  (block :dir :row :gap 6 :width :fill
         (block :width *claude-margin* (when mark (text mark)))
         (apply #'block :width :fill body)))

(defun %claude-stale (part)
  "PART is not what was drawn of it any more, and nor is its turn."
  (when (%part-kept part)
    (if (eq (%part-kind part) :text)
        (loop for (nil . kept) in (cdr (%part-kept part)) do (scene-forget kept))
        (scene-forget (%part-kept part)))
    (setf (%part-kept part) nil))
  (let ((turn (find part *claude-chat* :key #'%turn-parts :test #'member)))
    (when turn (setf (%turn-kept turn) nil))))

(defun %claude-text-nodes (part)
  "The nodes of PART, a text, made again only from the first block that is not what it was."
  (destructuring-bind (&optional text &rest old) (%part-kept part)
    (unless (eq text (%part-text part))
      (let ((same t))
        (setf (%part-kept part)
              (cons (%part-text part)
                    (loop for block in (doc-blocks (%part-text part) :markdown)
                          for (was . kept) = (pop old)
                          do (setf same (and same kept (equal was block)))
                          unless same do (scene-forget kept)
                          collect (cons block (if same kept (scene-keep (lambda () (doc-nodes (list block)))))))))
        (loop for (nil . kept) in old do (scene-forget kept))))
    (loop for (nil . (nodes)) in (cdr (%part-kept part)) append nodes)))

(defun %claude-tool-words (part)
  "The line of a tool that ran: what it did, and to what."
  (destructuring-bind (verb &optional key) (or (rest (assoc (%part-name part) *claude-tools* :test #'equal))
                                               (list (%part-name part)))
    (values verb
            (let ((given (and key (jget (%part-input part) key))))
              (and (stringp given) (substitute #\Space #\Newline given))))))

(defun %claude-tool-node (part)
  "What a tool was asked and what it answered, as one line that opens."
  (let* ((state (%part-state part)) (input (%part-input part)) (answer (%part-answer part))
         (open (%part-open part)) (old (jget input "old")) (new (jget input "new")))
    (multiple-value-bind (verb what) (%claude-tool-words part)
      (block :width :fill :gap 6
             (block :dir :row :align :center :gap 6 :width :fill :corners :control
                    :help "What was asked and answered (SPC m t)"
                    :tag (lambda ()
                           (setf (%part-open part) (not (%part-open part)))
                           (%claude-stale part)
                           (%claude-draw))
                    (block :width *claude-margin*
                           (text (icon (if open "chevron-down" "chevron-right") :face "tertiary")))
                    (text :lines 1
                          (run verb :face "secondary" :bold t)
                          (when what (run (format nil " ~a" what) :face "tertiary")))
                    (when (equal state "error")
                      (let ((declined (and answer (search "declined" answer))))
                        (text (run (if declined "declined" "failed") :face (if declined "warning" "error"))))))
             (when open
               (%claude-beside nil
                 (block :width :fill :gap 6
                        (cond ((and (stringp old) (stringp new)) (ui-diff old new))
                              ((equal (%part-name part) "eval_lisp")
                               (ui-code (or (jget input "code") "") :language "lisp")))
                        (if answer
                            (%claude-top-of answer)
                            (text (run "No answer yet." :face "tertiary"))))))))))

(defun %claude-top-of (answer &optional (most 24))
  "The first MOST lines of ANSWER, and how many more the tool gave."
  (let* ((lines (split-string (string-right-trim '(#\Newline) answer) #\Newline)) (more (- (length lines) most)))
    (block :width :fill :gap 4
           (ui-code (format nil "~{~a~^~%~}" (subseq lines 0 (min most (length lines)))) :title "answered")
           (when (plusp more) (ui-label (format nil "and ~d more line~:p" more) :size 88 :face "tertiary")))))

(defun %claude-part-nodes (part)
  (if (eq (%part-kind part) :text)
      (let ((*doc-follow* (lambda (target)
                            (when (eql 0 (search "http" target)) (lambda () (browse-url target)))))
            ;; A key is a key wherever it is read. Of one letter it is as likely a
            ;; variable, which help does not write about.
            (*doc-code* (lambda (words)
                          (when (and (> (length words) 1) (doc-key-p words)) '(:ground :key :bold t)))))
        (%claude-beside nil (apply #'ui-column :gap 10 (%claude-text-nodes part))))
      (car (or (%part-kept part)
               (setf (%part-kept part)
                     (scene-keep
                      (lambda ()
                        (if (eq (%part-kind part) :tool)
                            (%claude-tool-node part)
                            (%claude-beside nil (ui-text (run (%part-text part) :italic t :face "secondary")))))))))))

(defun %claude-question-node (question)
  "What you asked: its lines as you wrote them, and a listing in it as one."
  (%claude-beside (run ">" :bold t :face "accent")
    (if (search "```" question)
        (apply #'ui-column :gap 8 (doc-nodes (doc-blocks question :markdown)))
        (block :width :fill
               (loop for line in (split-string question #\Newline)
                     collect (text :leading 25 (run (if (string= line "") " " line) :bold t :face "heading-2")))))))

(defun %claude-trouble-node (turn)
  "What to do about what went wrong with TURN."
  (destructuring-bind (kind . said) (%turn-trouble turn)
    (let ((again (when (eq turn (first *claude-chat*))
                   (ui-button "Ask it again" :icon "refresh" :tag #'claude-ask-again)))
          ;; The sentence and not what the agent adds for a reader who has no buttons.
          (why (ui-text (run (subseq said 0 (search " -- " said :from-end t)) :face "secondary"))))
      (flet ((say (title words &rest buttons)
               (%claude-beside nil
                 (ui-callout (if (string= kind "error") :bad :warn) title
                             (when words (ui-text (run words)))
                             why
                             (apply #'ui-row :pad '(4 0 0 0) :wrap t buttons)))))
        (cond ((string= kind "stopped") (%claude-beside nil (text (run "Stopped." :face "tertiary"))))
              ((string= kind "ant")
               (say "There is no ant to ask through" nil
                    (ui-button "What to install" :kind :primary :tag #'claude-setup) again))
              ((string= kind "sign-in")
               (say "You are not signed in"
                    "Signing in is once, in your browser. Anthropic's ant command keeps it, and this editor never sees it."
                    (ui-button "Sign in" :kind :primary :tag #'claude-login) again))
              ((string= kind "key")
               (say "The key in ANTHROPIC_API_KEY was refused"
                    "ant uses that key instead of your sign-in. Start zemacs without it, or with one that works."
                    (ui-button "What ant uses" :tag #'claude-setup)))
              ((string= kind "network")
               (say "Anthropic could not be reached" "Nothing of the conversation is lost." again))
              ((string= kind "busy") (say "Too many are asking" "It is worth trying again in a minute." again))
              ((string= kind "model")
               (say (format nil "~a cannot be asked" *claude-model*) nil
                    (ui-button "Choose another" :kind :primary :tag #'claude-model) again))
              (t (say "That did not work" nil again)))))))

(defun %claude-tools-of (turn)
  "The parts of TURN that are tools, and what the page calls the first of them."
  (values (remove :tool (%turn-parts turn) :key #'%part-kind :test-not #'eq)
          (format nil "tools-~d" (length (member turn *claude-chat*)))))

(defun %claude-turn-nodes (turn)
  "TURN as one node, which the last one is made again each time and the rest are not."
  (if (eq turn (first *claude-chat*))
      (%claude-turn-node turn)
      (or (%turn-kept turn) (setf (%turn-kept turn) (%claude-turn-node turn)))))

(defun %claude-turn-node (turn)
  (multiple-value-bind (tools name) (%claude-tools-of turn)
    (block :width :fill :gap 8
           (%claude-question-node (%turn-question turn))
           (loop for part in (%turn-parts turn)
                 collect (if (eq part (first tools))
                             (block :name name :width :fill (%claude-part-nodes part))
                             (%claude-part-nodes part)))
           (when (and *claude-busy* (eq turn (first *claude-chat*)))
             (%claude-beside (icon "spinner" :spin t :face "accent")
               (ui-label (or *claude-progress* "thinking…") :face "tertiary")))
           (when (%turn-trouble turn) (%claude-trouble-node turn)))))

(defun %claude-turn-size (turn)
  (loop for part in (%turn-parts turn)
        sum (+ 60 (length (%part-text part)) (if (%part-open part) (length (%part-answer part)) 0))))

(defun %claude-turns ()
  "The turns that are on the page, oldest first, and how many before them are not."
  (let ((room *claude-page-room*) (more *claude-earlier*) (shown nil))
    (dolist (turn *claude-chat*)
      (decf room (%claude-turn-size turn))
      (cond ((or (null shown) (plusp room)))
            ((plusp more) (decf more))
            (t (return)))
      (push turn shown))
    (values shown (- (length *claude-chat*) (length shown)))))

(defparameter *claude-examples*
  '("Make the text larger, and keep it that way"
    "What does SPC p g do?"
    "Write a command that inserts today's date"
    "What does the code in this buffer do?")
  "What the window offers to ask while nothing has been.")

(defun %claude-draft (words)
  "Put WORDS where a question is written, for you to change and send."
  (when (%claude-window-p) (select-window (first (%claude-window-p))))
  (replace-region 0 (point-max) words)
  (set-evil-state "insert")
  (goto-char (point-max)))

(defun %claude-key-rows (rows)
  "ROWS of (KEY ... WORDS) as a table of keys."
  (ui-cells (loop for row in rows
                  collect (list (loop for (key . more) on (butlast row)
                                      collect (run key :bold t :ground :key)
                                      when more collect (run " or " :face "tertiary"))
                                (list (run (first (last row))))))))

(defun %claude-welcome ()
  "The page before anything has been asked."
  (list (ui-heading "Ask Claude")
        (ui-text (run "About this editor, to change it while you watch, or about the buffer you came from. An edit is shown to you first."))
        (apply #'block :width :fill :gap 4
               (loop for words in *claude-examples*
                     collect (let ((words words))
                               (%claude-beside (run ">" :face "tertiary")
                                 (text :leading 25 (run words :face "link" :tag (lambda () (%claude-draft words))))))))
        (%claude-key-rows
         '(("M-RET" "send, and RET from Normal")
           ("C-c C-k" "stop")
           ("C-u" "C-d" "up and down, from Normal")
           ("SPC m m" "another model")
           ("SPC m ?" "the other keys")))))

(defun %claude-before-asking ()
  "The page of an empty conversation, which is no use without a way to ask."
  (cond ((null (%claude-ant)) (%claude-setup-nodes))
        ((and *claude-about* (not (jget *claude-about* "signed_in")))
         (list (ui-heading "Ask Claude")
               (ui-callout :warn "You are not signed in"
                           (ui-text (run "Signing in is once, in your browser. Anthropic's "
                                         :face "secondary")
                                    (run "ant" :ground :code)
                                    (run " command keeps it, and this editor never sees it." :face "secondary"))
                           (ui-row :pad '(4 0 0 0) :wrap t
                                   (ui-button "Sign in" :kind :primary :tag #'claude-login)
                                   (ui-button "I have: look again" :icon "refresh" :tag #'%claude-look)))))
        (t (%claude-welcome))))

(defun %claude-confirm-node ()
  "The edit that is waiting for you, over the box you write in: it stays in sight however
far up the conversation you are."
  (let ((edit *claude-confirm*))
    (list (ui-divider)
          (block :width :fill :align :center :pad '(12 24)
                 (block :width :fill :max-width 760 :gap 10
                        (text (run "Claude wants to change ") (run (getf edit :file) :bold t))
                        (ui-diff (getf edit :old) (getf edit :new) :lines 8)
                        (ui-row :wrap t
                                (ui-button "Apply it" :kind :primary :key "C-c C-c" :tag #'claude-apply)
                                (ui-button "Leave it" :key "C-c C-k" :tag #'claude-cancel)))))))

(defun %claude-bar ()
  "The top of the page: what answers, what it is about, and what there is to do."
  (flet ((tool (icon help command)
           (ui-button nil :icon icon :kind :quiet :help help :tag command)))
    (let ((source (and *claude-last-source* (third (%query "buffer-text-info" *claude-last-source* 0)))))
      (ui-bar (ui-button *claude-model* :kind :quiet :help "Another model (SPC m m)" :tag #'claude-model)
              (when source
                (block :above 640 (ui-label (format nil "about ~a" source) :face "tertiary")))
              (ui-space)
              (when *claude-chat*
                (list (block :above 560 (ui-button "New" :icon "plus" :kind :quiet :key "SPC m n" :tag #'claude-new))
                      (block :below 560 (tool "plus" "A new conversation (SPC m n)" #'claude-new))
                      (block :above 340 (tool "text" "The conversation as text (SPC m z)" #'claude-as-text))))
              (block :above 340 (tool "history" "Everything Claude did this session (SPC m l)" #'claude-log))
              (tool "help" "Help (SPC m ?)" #'claude-help)))))

(defun %claude-foot ()
  "The foot of the page: where you write, and what sends it or stops what is going on."
  (flet ((button (key)
           (if *claude-busy*
               (ui-button "Stop" :icon "stop" :key (when key "C-c C-k") :tag #'claude-stop)
               (ui-button "Send" :kind :primary :key (when key "M-RET") :tag #'claude-window-send))))
    (list (when *claude-confirm* (%claude-confirm-node))
          (when *claude-confirm* (ui-divider))
          (block :width :fill :align :center :pad '(10 24)
                 (block :dir :row :align :end :gap 8 :width :fill :max-width 760
                        (ui-input :rows 1 :most 10
                                  :placeholder (cond (*claude-busy* "Write the next one meanwhile")
                                                     (*claude-chat* "Go on")
                                                     (t "Ask, or say what to change")))
                        (block :above 560 (button t))
                        (block :below 560 (button nil)))))))

(defun %claude-page ()
  "The whole window as a page."
  (multiple-value-bind (turns before) (%claude-turns)
    ;; What is read from the top is not held at its end.
    (apply #'ui-page :scroll (if turns :end t) :gap 20 :pad '(16 24 20 24)
           :header (%claude-bar) :footer (%claude-foot)
           (if (null turns)
               (%claude-before-asking)
               (append (when (plusp before)
                         (list (%claude-beside nil
                                 (ui-button (format nil "~d before this" before) :icon "up" :kind :quiet
                                            :tag (lambda () (incf *claude-earlier* 10) (%claude-draw))))))
                       (mapcar #'%claude-turn-nodes turns))))))

(defun %claude-draw ()
  "Bring the window up to date, wherever you are. Hidden, it is drawn when it is next shown."
  (when (and *claude-buffer* (%claude-window-p))
    (scene-set-in *claude-buffer* (%claude-page))))

(defun %claude-look ()
  "Ask the agent what it would ask with, for the page of an empty conversation."
  (when (%claude-ant)
    (let ((conn (%claude-start)))
      (when conn
        (rpc-request conn "about" (jobj)
                     (lambda (result error)
                       (declare (ignore error))
                       (setf *claude-about* result)
                       (%claude-draw)
                       (when (%claude-setup-here-p) (%claude-setup-draw)))))))
  nil)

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
    (%claude-remember-source)
    ;; What waits is asked here now, and elsewhere again when this is closed.
    (setf *claude-orphan* nil)
    (cond (shown (select-window (first shown)))
          (t (%do "open-float" nil 0 0)
             (create-buffer *claude-buffer-name*)
             (unless (minor-mode-p 'claude-chat)
               (text-mode)
               (set-language "markdown")
               (enable-minor-mode 'claude-chat)
               (setf *claude-buffer* (%query "buffer-id" 0 0)))))
    (unless *claude-chat* (%claude-look))
    (%claude-draw)
    ;; In this order: Normal keeps point off the end of a line.
    (set-evil-state "insert")
    (goto-char (point-max)))
  nil)

(defun claude-window-send ()
  "Send the question written at the bottom of the Claude window."
  (let ((question (string-trim '(#\Space #\Tab #\Newline) (buffer-string))))
    (cond (*claude-busy* (message "claude: still working on the last one"))
          ((string= question "") (set-evil-state "insert") (goto-char (point-max)))
          (t (claude-send question)
             ;; Only what was sent is taken away: with no agent installed this
             ;; is still the only copy of what you wrote.
             (when *claude-busy* (replace-region 0 (point-max) "")))))
  nil)

(defun claude-window-close ()
  "Close the Claude window. The conversation is kept: `⌘⏎' brings it back."
  (if (rest (window-list)) (delete-window) (kill-buffer *claude-buffer-name*))
  ;; An edit that was waiting on the page is waiting still, and has to be asked elsewhere.
  (when (and *claude-confirm* (not (eq *claude-orphan* *claude-confirm*))) (%claude-prompt-edit)))

(defun claude-meta-return ()
  "`⌘⏎': send, in the Claude window; anywhere else, open it. In org text it is
org's own `M-<ret>', unless Claude's answer is up."
  (cond ((%claude-here-p) (claude-window-send))
        ((and (derived-mode-p 'org-mode)
              (not (and (eq *claude-panel* :shown) (notice-shown-p))))
         (org-meta-return))
        (t (claude-window))))

(defun claude-ask-again ()
  "Send the last question again, in the place of what came of it."
  (let ((turn (first *claude-chat*)))
    (cond (*claude-busy* (message "claude: still working on the last one"))
          ((null turn) (message "claude: nothing has been asked"))
          (t (mapc #'%claude-stale (%turn-parts (pop *claude-chat*)))
             (claude-send (%turn-question turn))
             (unless *claude-busy* (push turn *claude-chat*) (%claude-draw)))))
  nil)

(defun claude-tools ()
  "Open what Claude's tools were asked and answered in the last turn that used any, or
close it."
  (let ((turn (find-if #'%claude-tools-of *claude-chat*)))
    (if (null turn)
        (message "claude: no tool has been used")
        (multiple-value-bind (tools name) (%claude-tools-of turn)
          (let ((open (notevery #'%part-open tools)))
            (dolist (part tools) (setf (%part-open part) open) (%claude-stale part))
            (%claude-draw)
            (scene-goto name 2)))))
  nil)

(defun claude-copy ()
  "Copy Claude's last answer, as the Markdown it was written in."
  (let ((turn (find "" *claude-chat* :key #'%turn-answer :test #'string/=)))
    (if turn (doc-copy (%turn-answer turn)) (message "claude: nothing has been answered")))
  nil)

(defun claude-as-text ()
  "Show the conversation as text, to search and copy from, or the page again."
  (cond ((string= (buffer-name) "*claude-text*") (claude-window-show))
        (t (let ((text (%claude-text)))
             (create-buffer "*claude-text*")
             (text-mode)
             (set-language "markdown")
             (enable-minor-mode 'claude-text)
             (set-buffer-read-only nil)
             (replace-region 0 (point-max) text)
             (set-buffer-read-only t)
             (set-evil-state "normal")
             (goto-char (point-max)))))
  nil)

(defun claude-window-show ()
  "Go back from the conversation's text to its page, in the same window."
  (switch-to-buffer *claude-buffer-name*)
  (set-evil-state "insert")
  nil)

(define-minor-mode claude-text
  "The keys of the conversation as text: `q' and `SPC m z' go back to its page.")

(defun %claude-text ()
  "The conversation as Markdown, with a `❯' at each line of yours."
  (format nil "~{~a~^~%~%~}~%"
          (loop for turn in (reverse *claude-chat*)
                collect (format nil "~{❯ ~a~^~%~}" (split-string (%turn-question turn) #\Newline))
                append (loop for part in (%turn-parts turn)
                             collect (if (eq (%part-kind part) :tool)
                                         (multiple-value-bind (verb what) (%claude-tool-words part)
                                           (format nil "  · ~a~@[ ~a~]" verb what))
                                         (%part-text part)))
                when (%turn-trouble turn) collect (cdr (%turn-trouble turn)))))

(defun %claude-remember-source ()
  (unless (or (%claude-here-p) (minor-mode-p 'claude-text))
    (let ((info (%query "buffer-text-info" 0 0)))
      (when info (setf *claude-last-source* (first info))))))

(defvar *claude-seen* nil "The buffer the cursor was in when it last moved.")

(defun %claude-remember-opened ()
  "`%claude-remember-source' for a file opened for the first time, which is no switch to
a buffer: the cursor moves, in another than before."
  (let ((id (%query "buffer-id" 0 0)))
    (unless (eql id *claude-seen*)
      (setf *claude-seen* id)
      (%claude-remember-source))))

(defun %claude-shown ()
  "The window is where you are again: what came meanwhile was not drawn. Or it has gone,
by any of the ways a window goes, with an edit waiting in it: that is asked elsewhere, once."
  (cond ((%claude-here-p) (%claude-draw))
        ((and *claude-confirm* (not (eq *claude-orphan* *claude-confirm*)) (not (%claude-window-p)))
         (%claude-prompt-edit))))

(add-hook '*buffer-switch-functions* '%claude-remember-source)
(add-hook '*buffer-switch-functions* '%claude-shown)
(add-hook '*point-moved-functions* '%claude-remember-opened)

(defun claude-help ()
  "How to use the assistant and its window."
  (help "Ask Claude"))

(defun claude-new ()
  "Forget the conversation and start a fresh one with the next question."
  (%claude-drop-confirm)
  ;; An `ant' it was in the middle of finds nobody reading, and ends.
  (when *claude-conn* (rpc-stop *claude-conn*))
  (setf *claude-conn* nil *claude-busy* nil *claude-progress* nil *claude-source* nil)
  (dolist (turn *claude-chat*) (mapc #'%claude-stale (%turn-parts turn)))
  (setf *claude-chat* nil *claude-earlier* 0)
  ;; What is being written stays.
  (%claude-draw)
  (message "claude: new conversation"))

(defun claude-stop ()
  "Stop Claude mid-answer. The conversation is kept."
  (cond ((not *claude-busy*) (message "claude: nothing to stop"))
        (t (%claude-drop-confirm)
           (setf *claude-source* nil)
           (rpc-notify *claude-conn* "interrupt")
           (%claude-progress "stopping…"))))

(defun claude-cancel ()
  "Decline the edit Claude is asking about or, when it is not, stop Claude."
  (if *claude-confirm* (%claude-decide nil) (claude-stop))
  nil)

(defun claude-apply ()
  "Apply the edit Claude is asking about."
  ;; Nothing else, and not a way to send: pressed for that as an edit came up, it would
  ;; be a yes to something nobody has read.
  (if *claude-confirm* (%claude-decide t) (message "claude: no edit is waiting; M-RET sends"))
  nil)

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

;;; ---------------------------------------------------------------------------
;;; What it runs on

(defun claude-login ()
  "Sign in to Anthropic: runs `ant auth login' in a terminal, which opens your
browser. Once; `ant' keeps the sign-in, and `SPC a c' uses it from then on."
  (setf *claude-about* nil)
  (if (%claude-ant)
      (terminal (format nil "rerun:claude-login:'~a' auth login" (%claude-ant)))
      (claude-setup))
  nil)

(defun %claude-setup-nodes ()
  "What `SPC a c' runs on, or what to install for it."
  (let* ((ant (%claude-ant)) (about (and ant *claude-about*)))
    (flet ((again () (ui-button "Look again" :icon "refresh" :key "g r" :tag #'claude-setup)))
      (if (null ant)
          (list (ui-heading "Claude needs Anthropic's ant command")
                (ui-text (run "It holds your sign-in and does the asking, and there is none on this machine. In a terminal, either"))
                (%doc-listing "bash" "curl -fsSL https://platform.claude.com/install/ant.sh | sh")
                (ui-text (run "or, with Homebrew,"))
                (%doc-listing "bash" "brew install anthropics/tap/ant")
                (ui-text (run "Then ") (run "M-x claude-login" :ground :code)
                         (run ", which opens your browser to sign in."))
                (ui-row :wrap t (again)))
          (let ((signed (jget about "signed_in")))
            (list (ui-heading "What Claude runs on")
                  (ui-cells
                   (flet ((row (name &rest runs) (list (list (run name :face "secondary")) runs)))
                     (list (row "command" (run ant))
                           (row "version" (run (or (jget about "version") "…")))
                           (row "signed in"
                                (cond ((null about) (run "…"))
                                      ((jget about "by_key") (run "by the key in ANTHROPIC_API_KEY" :face "warning"))
                                      (signed (run "yes" :face "git-added"))
                                      (t (run "no" :face "error"))))
                           (row "model" (run *claude-model*)))))
                  (when (jget about "by_key")
                    (ui-text (run "ant uses that key instead of your sign-in. Start zemacs without it to use the sign-in."
                                  :face "secondary")))
                  (ui-row :wrap t
                          (ui-button "Sign in" :kind (if (and about (not signed)) :primary :secondary)
                                     :tag #'claude-login)
                          (ui-button "Choose the model" :tag #'claude-model)
                          (again))
                  (when (jget about "status")
                    (ui-code (jget about "status") :title "ant auth status"))))))))

(defun %claude-setup-here-p () (string= (buffer-name) "*claude-setup*"))

(defun %claude-setup-draw ()
  (scene-set (apply #'ui-page
                    :header (ui-bar (ui-label "Claude setup" :bold t) (ui-space)
                                    (ui-button nil :icon "help" :kind :quiet :help "Help (SPC m ?)" :tag #'claude-help)
                                    (ui-button nil :icon "cross" :kind :quiet :help "Close (q)" :tag #'claude-page-quit))
                    (%claude-setup-nodes))))

(define-derived-mode claude-page-mode nil)

(defvar *claude-from-window* nil
  "Whether the log or the setup was opened from the window, and goes back to it.")

(defun %claude-page-open (name)
  "A page about Claude called NAME, where you are."
  (unless (derived-mode-p 'claude-page-mode) (setf *claude-from-window* (%claude-here-p)))
  (setf *claude-log-at* nil)
  (create-buffer name)
  (claude-page-mode)
  (scene-set))

(defun claude-page-quit ()
  "Close this page about Claude. Of an entry of the log, go back to the log."
  (let ((name (buffer-name)))
    (cond (*claude-log-at* (setf *claude-log-at* nil) (%claude-log-draw))
          ;; In this order: a floating window goes with the buffer that is in it.
          (t (scene-set) ; which forgets its buttons, as killing it would not
             (when *claude-from-window* (switch-to-buffer *claude-buffer-name*))
             (kill-buffer name)))))

(defun claude-setup ()
  "Check what `SPC a c' runs on, Anthropic's `ant' command: which one was found
and whether it is signed in, or how to install it. `q' closes the page."
  (%claude-page-open "*claude-setup*")
  (setf *claude-about* nil)
  (%claude-setup-draw)
  (%claude-look)
  nil)

;;; ---------------------------------------------------------------------------
;;; The log
;;;
;;; What was asked and what was *done*, in the order it was: every form that was
;;; evaluated, and every edit with what you said to it. It is what makes an assistant
;;; that may evaluate anything one you can check on.

(defvar *claude-log-at* nil "Which entry of the log its page shows, or NIL for the list.")
(defvar *claude-log-table* nil "The table of the log's rows.")

(defun %claude-time (time)
  (multiple-value-bind (second minute hour) (decode-universal-time time)
    (declare (ignore second))
    (format nil "~2,'0d:~2,'0d" hour minute)))

(defun %claude-log-text ()
  "The log as text, oldest first."
  (flet ((under (text) (format nil "~{~a~^~%              ~}" (split-string text #\Newline))))
    (format nil "~:{~a  ~5a  ~a~%~@[              => ~a~%~]~}"
            (loop for (time kind text answer) in (reverse *claude-log*)
                  collect (list (%claude-time time) kind (under text) (and answer (under answer)))))))

(defun %claude-log-draw ()
  (let ((entries (reverse *claude-log*)))
    (flet ((bar (words &rest more)
             (ui-bar (ui-label words :bold t) (ui-space) more
                     (ui-button nil :icon "cross" :kind :quiet :help "Close (q)" :tag #'claude-page-quit)))
           (kind (&rest style)
             (apply #'cell 1 (append (loop for (kind face) in '(("you" "accent") ("claude" "text") ("eval" "function")
                                                                ("edit" "warning"))
                                           collect (cell-when kind (apply #'run kind :face face style)))
                                     (list :face "secondary") style))))
      (scene-set
       (if *claude-log-at*
           (destructuring-bind (time kind text &optional answer) (nth *claude-log-at* entries)
             (apply #'ui-page
                    :header (bar (format nil "~a  ~a" (%claude-time time) kind)
                                 (ui-button "Log" :icon "chevron-left" :kind :quiet :key "q" :tag #'claude-page-quit))
                    (cond ((member kind '("you" "claude") :test #'string=) (doc-nodes (doc-blocks text :markdown)))
                          (t (list (ui-code text :language (when (string= kind "eval") "lisp") :title kind
                                                 :actions (ui-button "Copy" :kind :quiet :tag (lambda () (doc-copy text))))
                                   (when answer (ui-code answer :title "answered")))))))
           (ui-page :width :fill :pad '(8 12)
                    :header (ui-bar (ui-label "What Claude did" :bold t)
                                    (text (tally-run :face "tertiary"))
                                    (ui-space)
                                    (block :width 220 (ui-field))
                                    (ui-button nil :icon "cross" :kind :quiet :help "Close (q)" :tag #'claude-page-quit))
                    :placeholder "Filter" :select (max 0 (1- (length entries)))
                    (if entries
                        (ui-list *claude-log-table*
                                 (list (list 60 (cell 0 :face "tertiary"))
                                       (list 70 (kind :bold t))
                                       (list :fill (cell 2)))
                                 :search '(2 1)
                                 :tag (lambda (row) (setf *claude-log-at* row) (%claude-log-draw)))
                        (ui-empty "history" "Nothing yet"
                                  "What you ask, what Claude answers, and every form it evaluates in this editor will be here."))))))))

(defun claude-log ()
  "Show this session's exchange with Claude, every evaluated form included."
  (%claude-page-open "*claude-log*")
  (with-inhibited-read-only (replace-region 0 (point-max) (%claude-log-text)))
  (setf *claude-log-table* (scene-table (loop for (time kind text) in (reverse *claude-log*)
                                              collect (list (%claude-time time) kind (subseq text 0 (min 300 (length text)))))
                                        *claude-log-table*))
  (%claude-log-draw)
  (scene-bottom)
  nil)

(defun claude-page-refresh ()
  "Look again at what this page about Claude is of."
  (if (%claude-setup-here-p) (claude-setup) (claude-log)))

(defun claude-page-text ()
  "Show the log's text, to search and copy from, or the page again."
  (cond ((%claude-setup-here-p) (message "claude: this page is only a page"))
        ((scene-words) (scene-set))
        (t (%claude-log-draw)))
  nil)

(define-leader "SPC a c" "claude-ask")
(define-leader "SPC a l" "claude-log")
(define-leader "SPC a =" "ai-reformat")

;;; Every state you can be reading or typing in, and org over its own binding,
;;; which `claude-meta-return' still answers with.
(dolist (mode '("normal" "insert" "visual" "visual-line" "org-mode"))
  (define-key mode "M-<ret>" "claude-meta-return"))
(loop for (keys command) on
      '("<ret>" "claude-window-send"  "q" "claude-window-close"
        ;; The conversation is above what these would move in.
        "C-u" "scene-up" "C-d" "scene-down" "C-b" "scene-up" "C-f" "scene-down"
        "C-c C-c" "claude-apply"      "C-c C-k" "claude-cancel"
        "SPC m m" "claude-model"      "SPC m t" "claude-tools"
        "SPC m n" "claude-new"        "SPC m s" "claude-stop"
        "SPC m y" "claude-copy"       "SPC m z" "claude-as-text"
        "SPC m r" "claude-ask-again"
        "SPC m l" "claude-log"        "SPC m ?" "claude-help")
      by #'cddr
      do (define-mode-key 'claude-chat keys command))
(dolist (keys '("q" "SPC m z")) (define-mode-key 'claude-text keys "claude-window-show"))
(define-mode-key 'claude-text "SPC m ?" "claude-help")

(when (fboundp 'ui-keys) (ui-keys "claude-page-mode"))
(loop for (keys command) on
      '("q" "claude-page-quit" "g r" "claude-page-refresh" "s" "scene-search"
        "SPC m z" "claude-page-text" "SPC m ?" "claude-help")
      by #'cddr
      do (define-mode-key 'claude-page-mode keys command))

(when (boundp '*hidden-commands*)
  (dolist (n '("claude-page-mode" "claude-page-quit" "claude-page-refresh" "claude-page-text" "claude-window-show"
               "claude-text" "claude-chat"))
    (pushnew n *hidden-commands* :test #'string=)))
