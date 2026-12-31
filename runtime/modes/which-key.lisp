;;;; which-key, and the annotation `M-x' shows beside a command.
;;;;
;;;; Two features, one question: *what is this called, and where is it bound*.
;;;; Both are answered out of `key-bindings', which is a reader — so nothing
;;;; here keeps a keymap of its own. A shadow table filled in as `define-key'
;;;; is called would go stale the first time anything bound a key without
;;;; coming through this file; the editor's own map cannot.
;;;;
;;;; which-key needs one fact Lisp cannot see for itself: that a *prefix* has
;;;; been pressed and the editor is waiting for the rest of the sequence. That
;;;; is three lines in `normal_key' (crates/core/src/evil/normal.rs), which
;;;; hand the pending sequence over as `(which-key "SPC f")' and guard the call
;;;; with `fboundp', so a config that never loads this file pays nothing at all.
;;;; Everything a user sees is below, in Lisp, where it can be bent.
;;;;
;;;; The M-x annotation is the same table read the other way round. Rather than
;;;; teach the Rust minibuffer about a second column, a candidate carries its
;;;; annotation inside a `#| |#' block comment — so the candidate is still the
;;;; *source of a legal call*, which is exactly what core does with it:
;;;; `run_action' hands anything it does not recognise to the image as
;;;; `(candidate)', and a block comment reads as nothing. Marginalia for one
;;;; `format', and not a line of Rust.

(in-package :zemacs)

;;; ---------------------------------------------------------------------------
;;; which-key

(defparameter *which-key-limit* 18
  "How many continuations the status line names before saying how many were
left out. It is one line: past this many it is unreadable anyway, and letting the
renderer truncate would cut a key in half rather than admit there is more. The
panel has them all, on more pages than one if need be.")

(defparameter *which-key-groups*
  '(("SPC b" . "buffer") ("SPC f" . "file")    ("SPC g" . "git")
    ("SPC h" . "help")   ("SPC j" . "jump")    ("SPC m" . "mode")
    ("SPC o" . "open")   ("SPC p" . "project") ("SPC q" . "quit")
    ("SPC s" . "search") ("SPC t" . "toggle")  ("SPC w" . "window")
    ("C-c"   . "eval")   ("C-x"   . "eval")    ("SPC"   . "leader")
    ("SPC L" . "leetcode") ("SPC d" . "debug") ("SPC v" . "video")
    ("SPC a" . "ai")     ("SPC l" . "language") ("SPC n" . "notes"))
  "What to call a prefix that only leads to further prefixes. Emacs' which-key
writes `+file'; an unnamed group comes out as `+...', which is still the useful
half of the answer — that there is something under this key.")

(defun %key-tokens (keys)
  "KEYS split on spaces. `key-bindings' hands out the normalised spelling, so
this is a split and never a parse."
  (let ((out nil) (i 0) (n (length keys)))
    (loop while (< i n)
          do (let ((j (or (position #\Space keys :start i) n)))
               (when (> j i) (push (subseq keys i j) out))
               (setf i (1+ j))))
    (nreverse out)))

(defun %key-continuation (prefix keys)
  "The single token by which KEYS continues PREFIX, or NIL when it does not.
Second value: true when KEYS *ends* there, so the row names a command rather
than another prefix."
  (let* ((p (%key-tokens prefix))
         (k (%key-tokens keys))
         (n (length p)))
    (when (and (> (length k) n) (every #'string= p (subseq k 0 n)))
      (values (nth n k) (= (length k) (1+ n))))))

(defparameter *which-key-replacements* nil
  "(COMMAND . LABEL): what to write beside a key instead of the command's name.

Emacs' which-key shows the command, and for a Lisp command that is the right
answer — the name is what you would type at `M-x'. A built-in verb is different:
`magit-commit-instant-fixup' is a spelling nobody chose, and a panel of twenty of
them is a wall. Magit's own transients write `Fixup' and `Instant fixup', so
`modes/magit.lisp' says so here, and any config can do the same for its own.
An alist rather than a hash table: it is read once per prefix key and written
once per file load, and `assoc' over forty entries is nothing.")

(defun which-key-label (command)
  "What the panel writes beside COMMAND's key."
  (or (cdr (assoc command *which-key-replacements* :test #'string=)) command))

(defun which-key-describe (command label)
  "Show LABEL rather than COMMAND's name in the panel. Replaces an earlier entry
for COMMAND, so a reload does not stack."
  (setf *which-key-replacements*
        (acons command label
               (remove command *which-key-replacements* :key #'car :test #'string=)))
  label)

(defun %which-key-group (prefix token)
  (let* ((key (if (string= prefix "") token (concatenate 'string prefix " " token)))
         (named (cdr (assoc key *which-key-groups* :test #'string=))))
    (concatenate 'string "+" (or named "..."))))

(defun %which-key-maps ()
  "The keymaps that apply to the live buffer, in the order the editor consults
them: minor modes most-recently-enabled first, then the major mode, then the
modal maps. The order is the point — the nearest map holds the binding that will
actually fire, so it is the one whose label must win.

`evil-keymaps' rather than `evil-state', and that is not a detail: dired, magit
and the dashboard *layer over* Normal, so `SPC' in a listing reaches the leader
map and the editor waits for the rest of the sequence. Asking only for the
state's own name found no rows there and this function reported nothing at all —
on the dashboard, which is the buffer the editor starts in."
  (append (reverse (minor-modes)) (list (major-mode)) (evil-keymaps)))

(defun which-key-rows (prefix &optional maps)
  "(TOKEN . LABEL) for every key that continues PREFIX, each token once, nearest
keymap first, sorted by key. The keymaps are the live buffer's unless MAPS names
them, which is how a mode shows *its own* table rather than everything reachable
from it — the difference between Magit's `?' and a list that also has every
Normal-mode key in it."
  (let ((rows nil)
        (bindings (key-bindings)))       ; one reader call, not one per row
    (dolist (map (or maps (%which-key-maps)))
      (dolist (b bindings)
        (when (string= (first b) map)
          (multiple-value-bind (token wholep) (%key-continuation prefix (second b))
            (when (and token (not (assoc token rows :test #'string=)))
              (push (cons token (if wholep
                                    (which-key-label (third b))
                                    (%which-key-group prefix token)))
                    rows))))))
    (sort (nreverse rows) #'string< :key #'car)))

(defun which-key (prefix &optional maps)
  "Show what continues PREFIX: a panel floating above the status line, and the
same answer on one line inside it. `C-h' turns the panel's page when there are more
keys than it holds, and a click on a row presses its key. MAPS, when given, names the keymaps to read
instead of the live buffer's — see `which-key-rows'.

Called by the editor the moment a prefix key is pressed — that is the whole
feature — and by hand from `M-x' or from `which-key-leader' below.

The panel is `which-key-row', which hands the renderer one \"KEY LABEL\" row at
a time and clears the lot when called with nothing. *Not* overlays, which is the
answer this docstring used to give and the wrong one: an overlay is anchored to
a range of buffer text and moves when you type in front of it, and none of this
is about the document. Not a prompt either, and that one matters — a prompt
owns the next keystroke, and the next keystroke is precisely what which-key
exists to help you aim.

Nothing here notices a prefix being resolved or abandoned, because nothing has
to: the editor empties the panel itself as soon as no key sequence is pending,
which is one question asked in one place rather than a rule this file would have
to keep in step with the grammar.

The status line keeps the same one-line summary it always had. Two surfaces for
one answer on purpose: the panel is the readable one, and the line is what a
window too short for a panel — or an `M-x which-key-leader' typed with no
sequence pending at all — still gets.

ponytail: this is the one thing in the editor that runs Lisp per *keystroke*
rather than per command — every key of a leader sequence but the last. It costs
one `key-bindings' read and a walk over it, on the Lisp thread, where nothing
is waiting for it. If that ever shows up, the answer is a cache invalidated by
wrapping `define-key', not a table filled in by hand."
  (which-key-show prefix (which-key-rows prefix maps)))

(defun pending-keys ()
  "The key sequence typed so far and waiting for more, as \"SPC f\"; \"\" when none."
  (%query "pending-keys" 0 0))

(defun which-key-pressed (prefix)
  "What the editor calls when PREFIX is pressed: `which-key', if PREFIX is still
pending. The call is queued behind whatever the image is doing, and keys typed
quickly — `g g' — have finished the sequence before it runs; drawing then would
leave a panel up for a prefix that is gone, since the editor cleared it already."
  (when (string= (pending-keys) prefix)
    (which-key prefix)))
;; Out of M-x when the library that keeps the list is loaded; a test that loads
;; this file alone has no list to join.
(when (boundp '*hidden-commands*)
  (pushnew 'pending-keys *hidden-commands*)
  (pushnew 'which-key-pressed *hidden-commands*))

(defun which-key-show (prefix rows)
  "Draw ROWS — (TOKEN . LABEL), as `which-key-rows' answers them — as the panel
for PREFIX, and the same on one line. The half of `which-key' that draws, on its
own so a caller can choose the rows."
  (let* ((n (length rows))
         (cells (mapcar (lambda (row) (format nil "~a ~a" (car row) (cdr row))) rows)))
    (which-key-row)                     ; retire the previous prefix's rows
    (when rows
      (dolist (cell cells) (which-key-row cell))
      (message
       (format nil "~@[~a-  ~]~{~a~^   ~}~@[   +~a more~]"
               (and (plusp (length prefix)) prefix) (subseq cells 0 (min n *which-key-limit*))
               (when (> n *which-key-limit*) (- n *which-key-limit*)))))))

(defun which-key-leader ()
  "Show the leader bindings without waiting for the leader key."
  (which-key "SPC"))

;;; ---------------------------------------------------------------------------
;;; M-x annotations
;;;
;;; `(documentation 'foo 'function)' is half of it and `where-is' is the other
;;; half; the only question was how to get two more columns past a prompt that
;;; draws one string per candidate. The answer is that the candidate is *Lisp
;;; source* — core runs an unrecognised one as `(candidate)' — so an annotation
;;; that reads as nothing rides along inside it for free.

(defparameter *annotation-column* 24
  "Where the annotation starts. Padding rather than a column, because the
prompt draws one string per candidate and knows nothing about columns.")

(defparameter *core-annotated-commands*
  '("quit" "new-frame" "delete-frame" "delete-window" "other-window"
    "split-window-right" "split-window-below")
  "Names `BUILTIN_COMMANDS' (crates/core/src/evil/actions.rs) already offers
M-x and which this image also defines as functions. Core lists its own first
and drops a duplicate by *exact* match — which an annotated spelling would slip
straight past — so these stay bare and core goes on deduplicating them as it
always did.")

(defun %first-line (s)
  "S up to its first newline. A docstring is a paragraph; a candidate is a row."
  (let ((nl (position #\Newline s)))
    (if nl (subseq s 0 nl) s)))

(defvar *command-keys* nil
  "While the whole M-x list is being built, a table from a command's name to the
first key bound to it; NIL otherwise.")

(defun %command-keys ()
  "A table from every bound command's name to its first key, in one read.
`where-is' reads every binding there is, so asking it once per command was 500
reads of 600 rows and three quarters of the time zemacs took to start."
  (let ((table (make-hash-table :test 'equal)))
    (dolist (b (key-bindings) table)
      (unless (gethash (third b) table)
        (setf (gethash (third b) table) (second b))))))

(defun command-annotation (name)
  "NAME's docstring and the key it is bound to, as one line, or NIL when it has
neither and there is nothing worth saying.

The key goes in parentheses after the summary, which is the order marginalia
puts them in and the order they are read in: what the command *is* first, how to
reach it second."
  (let* ((symbol (find-symbol (string-upcase name) :zemacs))
         (doc (and symbol (fboundp symbol)
                   (ignore-errors (documentation symbol 'function))))
         (key (if *command-keys*
                  (values (gethash (string-downcase (string name)) *command-keys*))
                  (second (first (where-is name))))))
    (cond ((and doc key) (format nil "~a (~a)" (%first-line doc) key))
          (doc (%first-line doc))
          (key (format nil "(~a)" key)))))

(defun %annotated-command (name)
  "NAME as M-x should list it: the name, padded, then its annotation.

Plain text, not a `#| … |#' block comment. The comment was here because core
made a Lisp call out of the whole candidate and the annotation had to survive
being read as source — which meant `#|' and `|#' on screen, in a list whose job
is to be read. Core now takes the first word of the candidate as the command
name (see `accept_prompt'), so the rest of the row is free to be prose."
  (let ((note (and (not (member name *core-annotated-commands* :test #'string=))
                   (command-annotation name))))
    (if note
        (format nil "~va ~a" *annotation-column* name note)
        name)))

(defvar *raw-register-command* (fdefinition 'register-command)
  "`register-command' as the shim defined it. DEFVAR and not DEFPARAMETER: a
config reload re-reads this file, and re-capturing would store the wrapper as
the original and annotate the annotation.")

(defun register-command (name)
  "Offer NAME in M-x, with its docstring and its key beside it.

Wrapping the primitive rather than rewriting `refresh-commands' means every
route into the M-x list is covered at once — `refresh-commands', the
`register-command' that `define-derived-mode' issues, and a config's own call."
  (funcall *raw-register-command*
           (%annotated-command (string-downcase (string name)))))
