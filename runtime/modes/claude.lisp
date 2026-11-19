;;;; claude.lisp — ask Claude to change the editor you are sitting in
;;;;
;;;; `SPC a c' opens a prompt. What you type goes to Claude together with a few
;;;; lines about where you are, and Claude answers by *doing it*: it evaluates
;;;; Lisp in this image, so "try rose-pine with a bigger font" changes the theme
;;;; and the font while you watch, and it edits `init.lisp' when the change is
;;;; one to keep. The one-line answer lands in the status line; `SPC a l' shows
;;;; the whole exchange.
;;;;
;;;; This is not `ai.lisp'. That file runs coding agents — Claude Code among
;;;; them — as terminal buffers, to work on *your project*. This one is a
;;;; conversation with the editor about the editor, and it has no terminal: the
;;;; model is on the far side of a child process this file starts with
;;;; `rpc-start' and talks JSON-RPC to: `runtime/claude_sdk_agent.py', on the
;;;; Claude Agent SDK, when `*claude-venv*' exists, and `runtime/claude_agent.py',
;;;; the Messages API by hand with nothing to install, when it does not. Both
;;;; speak the same protocol, so nothing below knows which it started.
;;;;
;;;; The division of labour is the one `docs/boundary.org' draws everywhere
;;;; else. The child owns the slow part — the HTTP round trips and the tool
;;;; loop — so nothing here ever blocks the image. This file owns the two things
;;;; only the image can do, and they are the whole of what the child may ask of
;;;; the editor:
;;;;
;;;;   eval          read and evaluate a string, answer what it printed
;;;;   load-config   re-LOAD the init file, answer "ok" or the error
;;;;
;;;; **What you are trusting.** `eval' is unrestricted: Claude can call anything
;;;; you can, including `ext:run-program'. That is the feature — an assistant
;;;; that could only flip a fixed list of switches would not be able to write
;;;; you a command — and it is also why this talks only to the API with your own
;;;; key, why every form it evaluates is written to the log, and why you should
;;;; not ask it to act on the contents of a file you do not trust.
;;;;
;;;; The key is read from `$ANTHROPIC_API_KEY', else from `*claude-key-file*',
;;;; which `M-x claude-set-key' writes with mode 600. It never enters the image
;;;; after that: the child reads the file itself.

(in-package :zemacs)

(defparameter *claude-key-file* "~/.zemacs.d/anthropic-key"
  "Where the API key is kept when `$ANTHROPIC_API_KEY' is not set.")

(defparameter *claude-python* "python3"
  "The interpreter `claude_agent.py' is run with. It needs nothing installed.")

(defparameter *claude-venv* "~/.zemacs.d/claude-venv"
  "A Python environment with `claude-agent-sdk' in it, or a path where there is
none. When it exists the agent is `claude_sdk_agent.py', which streams its
answer, can be stopped mid-turn and survives a long conversation; when it does
not, the agent is `claude_agent.py', which needs nothing and does none of those.
The header of `claude_sdk_agent.py' has the two commands that make one.")

(defun %claude-sdk-python ()
  "The venv's interpreter, or NIL when there is no venv."
  (let ((python (%expand-home (format nil "~a/bin/python" *claude-venv*))))
    (and (probe-file python) python)))

;;; DEFVAR, all three, and that is load-bearing rather than habit: `edit_config'
;;; ends with a `reload-config', which re-LOADs this file in the middle of the
;;; conversation that asked for it. A DEFPARAMETER would forget the connection
;;; the answer is about to come back on.
(defvar *claude-conn* nil
  "The running agent, or NIL. The conversation's memory lives in that process,
so this is also what `claude-new' throws away.")

(defvar *claude-busy* nil
  "T between a question and its answer. One at a time: the agent is one loop.")

(defvar *claude-log* nil
  "The exchange so far, newest first, as strings. What `claude-log' prints.")

(defun %claude-note (text)
  (push text *claude-log*))

(defun %claude-eval (code)
  "Evaluate every form in CODE and answer what was printed and the last value,
as one string. An error is caught and answered as text beginning `ERROR:' — the
model reads it and tries something else, which is the loop working."
  (%claude-note (format nil "  eval  ~a" code))
  (let ((out (make-string-output-stream)))
    (handler-case
        (let ((*package* (find-package :zemacs))
              (*standard-output* out)
              (value nil))
          (with-input-from-string (in code)
            (loop for form = (read in nil in)
                  until (eq form in)
                  do (setf value (eval form))))
          (format nil "~a~s" (get-output-stream-string out) value))
      (error (e) (format nil "ERROR: ~a" e)))))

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

(defun %claude-request (conn id method params)
  "The agent asking the editor to act. See the header for the two methods."
  (rpc-respond conn id
               (cond ((equal method "eval") (%claude-eval (or (jget params "code") "")))
                     ((equal method "load-config") (%claude-load-config))
                     (t (format nil "ERROR: ~a is not something the editor does" method)))))

(defun %claude-notify (conn method params)
  (declare (ignore conn))
  (when (equal method "status")
    (message (or (jget params "text") ""))))

(defun %claude-exit (conn report)
  (declare (ignore conn))
  (setf *claude-conn* nil)
  (when *claude-busy*
    (setf *claude-busy* nil)
    (message (format nil "claude: the agent stopped — ~a" report))))

(defun %claude-start ()
  "The live agent, starting one if need be. NIL if it would not start."
  (or (and (rpc-live-p *claude-conn*) *claude-conn*)
      (setf *claude-conn*
            (rpc-start (or (%claude-sdk-python) *claude-python*)
                       :args (list (namestring (runtime-file (if (%claude-sdk-python)
                                                                 "claude_sdk_agent.py"
                                                                 "claude_agent.py")))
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
  (format nil "buffer: ~a~%file: ~a~%major mode: ~a~%modal state: ~a~%~
               line ~a of ~a~%theme: ~a~%font: ~a at ~a pt, line spacing ~a%~%~
               config file: ~a"
          (buffer-name) (or (buffer-file-name) "none") (major-mode) (evil-state)
          (line-number) (line-count)
          (or *current-theme* "none") (or *current-font* "the default") (font-size)
          (%query "line-spacing" 0 0)
          (or *config-file* "none")))

(defun claude-send (prompt)
  "Send PROMPT to Claude. The answer arrives later, in the status line.

What `claude-ask' calls once it has the text, and what a command of your own
calls when the question is known in advance:

  (defun explain-key () (claude-send \"What does SPC p g do?\"))"
  (cond (*claude-busy* (message "claude: still working on the last one"))
        ((null (%claude-start))
         (message (format nil "claude: could not start ~a" *claude-python*)))
        (t (setf *claude-busy* t)
           (%claude-note (format nil "you: ~a" prompt))
           (message "claude: thinking…")
           (rpc-request *claude-conn* "ask"
                        (jobj "prompt" prompt "context" (%claude-context))
                        (lambda (result error)
                          (setf *claude-busy* nil)
                          (let ((text (or (jget result "text")
                                          (format nil "error: ~a" (jget error "message")))))
                            (%claude-note (format nil "claude: ~a" text))
                            ;; The status line is one line; the log has the rest.
                            (message (format nil "claude: ~a"
                                             (substitute #\Space #\Newline text)))))))))

(defun claude-ask ()
  "Ask Claude to change the editor, its settings or your config. `SPC a c'.

Say what you want in plain words — \"a warmer dark theme\", \"bind C-c g to
magit\", \"why is my font small in org files\". Claude acts on the running
editor and saves lasting changes to your init file. Follow-up questions
continue the same conversation until `M-x claude-new'."
  (read-string "Ask Claude: "
               (lambda (prompt)
                 (when (and prompt (string/= "" (string-trim " " prompt)))
                   (claude-send prompt))))
  nil)

(defun claude-new ()
  "Forget the conversation and start a fresh one with the next question."
  (when *claude-conn* (rpc-stop *claude-conn*))
  (setf *claude-conn* nil *claude-busy* nil)
  (message "claude: new conversation"))

(defun claude-stop ()
  "Stop Claude mid-answer.

With the SDK agent the turn is interrupted and the conversation kept. Without
it the agent is one blocking loop, so stopping is hanging up and the
conversation goes too."
  (cond ((not *claude-busy*) (message "claude: nothing to stop"))
        ((%claude-sdk-python) (rpc-notify *claude-conn* "interrupt")
                              (message "claude: stopping…"))
        (t (claude-new) (message "claude: stopped"))))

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
