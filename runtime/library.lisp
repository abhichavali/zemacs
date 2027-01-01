;;; zemacs standard library — the machinery a config calls.
;;;;
;;;; This file ships with the editor and is upgraded with it. `init.lisp' is
;;;; yours and lives in `~/.zemacs.d/'; everything it *calls* lives here, so a
;;;; config you wrote a year ago keeps working while the implementation under it
;;;; goes on improving. That is the whole reason the two are separate files:
;;;; `set-face', `define-leader', `project-make' and `refresh-commands' are not
;;;; preferences, they are the vocabulary preferences are written in.
;;;;
;;;; The rule for deciding which file a form belongs in: if changing it would
;;;; change *your* editor, it is config; if changing it would change *every*
;;;; zemacs, it is library. A theme name is config. `load-theme' is library.
;;;;
;;;; Loaded by `init.lisp' before anything else, and it loads `modes/modes.lisp'
;;;; itself — see below for why that has to happen this early.
;;;;
;;;; Nothing here binds a key, sets a colour or picks a theme. Those are the
;;;; config's decisions and this file must not make them behind its back.

(in-package :zemacs)

;;; ---------------------------------------------------------------------------
;;; Where the shipped Lisp lives
;;;
;;; `*runtime-dir*' is booted by the editor, in `PATHS_FORM' in
;;; `crates/lisp/src/shim.c', out of `$ZEMACS_RUNTIME' — which the application
;;; sets to the directory this file is in before it starts the image. It is *not*
;;; derived from where the config was loaded from, and that distinction is the
;;; entire point: a config in `~/.zemacs.d/' has no themes/ or modes/ next to it,
;;; and a `merge-pathnames' against its own directory would find nothing.
;;;
;;; `init.lisp' falls back to its own directory when the variable is unset, which
;;; is what keeps the test suite — which loads `runtime/init.lisp' by absolute
;;; path with no application around it — working unchanged.

(unless (boundp '*runtime-dir*)
  (defparameter *runtime-dir* nil
    "Directory of the shipped Lisp library. Set by the editor; see above."))

(defun runtime-file (name)
  "NAME inside the shipped runtime directory, or NIL if we cannot tell where it
is. Every caller degrades to doing nothing rather than to guessing."
  (and *runtime-dir* (merge-pathnames name *runtime-dir*)))

;;; ---------------------------------------------------------------------------
;;; Modes, first of all
;;;
;;; `modes/modes.lisp' is the major/minor mode machinery — `define-derived-mode',
;;; `set-mode-local', `add-hook' and the two hook lists the editor reports a
;;; buffer's changes on. It is loaded here, at the top of the library, for three
;;; reasons:
;;;
;;;   * `add-hook' has to exist before anything below joins a hook list, and
;;;     `project-clone-poll' does exactly that a few hundred lines down.
;;;   * It must be read before any `<mode>-hook' is *defined*, because
;;;     `define-derived-mode' generates those — a hand-written one afterwards
;;;     would replace the generated one and quietly detach the machinery.
;;;   * `%wrap-setting-primitives' takes over `set-tab-width' and its siblings so
;;;     that a plain call in a config records the *baseline* a mode-local setting
;;;     reverts to. A table setting changed before this file loads is read and
;;;     seen; the few hand-written rows in `*mode-settings*' are not, so the load
;;;     still goes above the appearance settings. Here is above them.
;;;
;;;   (define-derived-mode NAME PARENT &body BODY)
;;;   (define-minor-mode NAME DOC (:on ...) (:off ...))
;;;   (set-mode-local MODE SETTING VALUE)   reverts when the mode is left
;;;   (define-mode-key MODE KEYS COMMAND)   inherited by derived modes
;;;   (add-auto-mode SUFFIX MODE)           pick a mode from the file name
;;;   (derived-mode-p MODE &optional OF) (minor-mode-p MODE)
;;;   (enable-minor-mode MODE)              on if off; what a mode hook calls,
;;;                                         since the mode's own command toggles
;;;
;;;   (add-hook '*after-change-functions* 'my-function)   the document moved
;;;   (add-hook '*point-moved-functions*  'my-function)   point moved

(let ((path (runtime-file "modes/modes.lisp")))
  (when path (load path :verbose nil :print nil)))

;;; ---------------------------------------------------------------------------
;;; Is the editor new enough to read this config?
;;;
;;; An installed binary keeps reading the runtime out of the checkout it was
;;; built from — see `scripts/install.sh', which says so and means it — so the
;;; two drift apart the moment a primitive is added here and the install is not
;;; re-run. Loading then dies at the first call to something the binary does not
;;; have, and everything below that line silently never happens.
;;;
;;; That failure is nasty out of all proportion to its cause, because what you
;;; see depends entirely on *where* the file stopped. A missing `zemacs-file'
;;; kills the config at the scratch-file definition — which is above the
;;; dashboard and above the keymap, so the logo does not appear and no key is
;;; bound, and neither symptom mentions a version. The status line does say
;;; "The function ZEMACS::ZEMACS-FILE is undefined", and that is a sentence
;;; nobody reads as "your application is out of date".
;;;
;;; So: check first, name the cause, say what to do about it.

(defparameter *required-primitives*
  '("%git" "zemacs-file" "set-face-style" "%dashboard-item" "new-build-p" "cursors"
    "%make-overlay")
  "Host functions this library calls that older builds do not have. There is no
need to list the ones that have always existed.")

(defun check-required-primitives ()
  "Say so, once, if the binary predates this library."
  (let ((missing (remove-if (lambda (name)
                              (let ((s (find-symbol (string-upcase name) :zemacs)))
                                (and s (fboundp s))))
                            *required-primitives*)))
    (when missing
      ;; A message and not an error: the editor is running and mostly usable, and
      ;; refusing to load the rest of the config would take the theme away too.
      (message (format nil "zemacs is older than this config — no ~{~a~^, ~}. ~
                            Run scripts/install.sh, then restart."
                       missing)))))

(check-required-primitives)

;;; ---------------------------------------------------------------------------
;;; `interactive' — where M-x gets a command's arguments
;;;
;;; M-x sends the name you picked into the image as `(name)', with no arguments,
;;; and that is the whole reason the offered list has always been the
;;; *zero-argument* functions: offering `set-scale' would produce a
;;; wrong-number-of-arguments error the moment you ran it. So `set-scale',
;;; `set-language' and `lsp-register-server' were useful commands you could not
;;; reach. `load-theme' escaped by taking its argument `&optional' and *asking*
;;; when it was missing, which is what Emacs' own `load-theme' does — and that
;;; trick, generalised, is this section:
;;;
;;;   (defun set-scale (n) ...)
;;;   (interactive set-scale ("Font size: " :number))
;;;
;;;   (set-scale 20)   ; from a config or another function: called, unchanged
;;;   (set-scale)      ; from M-x or a key: asks for `n', then calls
;;;
;;; `interactive' replaces the symbol's function with a wrapper that dispatches
;;; on *whether it was given any arguments*. Nothing in core changes, nothing in
;;; the shim changes, and a command that takes no arguments is not touched at
;;; all: it is still offered by arity, still called as `(name)', still runs with
;;; no prompt in front of it. That last point is the one worth protecting — the
;;; regression nobody would forgive is `M-x quit' growing a question.
;;;
;;; Wrapping a function that is already there is the same move `which-key.lisp'
;;; makes on `register-command', and it is why this needed no new mechanism.
;;;
;;; Rejected, in the order they were tried:
;;;
;;;   * **Emacs' `(interactive "sTheme: ")' inside the body.** Emacs can read a
;;;     function's body back; ECL cannot, so the declaration has to sit outside
;;;     the `defun' whatever it looks like. Once it is outside, the code-letter
;;;     alphabet is a second language to learn where a keyword says the same
;;;     thing, and `advice' would still be how it took effect.
;;;
;;;   * **Typing the arguments on the M-x line**, `M-x set-scale 20'. The
;;;     candidate rows carry a docstring and a key — `%annotated-command' in
;;;     `modes/which-key.lisp' — so core takes the *first word* of the row as
;;;     the command name, and an argument and an annotation are the same thing
;;;     to it. Recovering one would mean a Lisp reader in core, which is the
;;;     wrong side of the boundary for parsing Lisp.
;;;
;;;   * **No declaration at all: prompt for every required parameter, reading
;;;     the lambda list.** The parameter names are already introspectable and
;;;     they make good labels — which is why they *are* the default label below.
;;;     But a name is all they are. It cannot say that `n' is a number or that a
;;;     language has eight legal values, so `set-scale' would be handed the
;;;     string "20" and `set-language' would stay the free-text footgun it is
;;;     hidden for. It would also offer every N-argument helper in the package,
;;;     which is the mess `*hidden-commands*' exists to clean up.
;;;
;;;   * **A `defcommand' defining form.** It would have to re-implement `defun's
;;;     docstring and declaration handling to buy one line of nesting, and a
;;;     command is still just a function.
;;;
;;;   * **A dispatcher in core: send `(%run-command "name")' instead of
;;;     `(name)'.** Then every key bound to a Lisp command depends on a function
;;;     defined in *this* file — which several tests, and any config that stops
;;;     early on an error, do not have. The wrapper needs nothing from core, and
;;;     that is the argument for it.
;;;
;;; ponytail: "called with no arguments" is this file's entire definition of
;;; "called interactively", where Emacs distinguishes `call-interactively' from
;;; `funcall'. It costs a command that means something with *none* of its
;;; arguments — `(set-language)' used to mean "plain text" and now asks, so that
;;; call is spelled `(set-language nil)'. Nothing else in the tree relied on the
;;; difference. The upgrade is a second entry point, not a change of shape.

(defparameter *lambda-list-fn* (find-symbol "FUNCTION-LAMBDA-LIST" "EXT")
  "ECL's introspection entry point, looked up rather than named literally so a
build without it still reads this file. Two things want it: the labels
`interactive' puts on its prompts, and the arity test in `%zero-arg-p'.")

(defun %arg-labels (sym n)
  "Prompt labels for SYM's first N parameters, taken from their own names.

`(defun set-scale (n) ...)' therefore asks `n: ', which is exactly why every
declaration in the tree overrides it: a parameter name is a fine default and a
poor prompt. Falls back to counting when there is no lambda list to read — a
host primitive is a C function and ECL has none for it."
  (let ((args (and *lambda-list-fn*
                   (ignore-errors (funcall *lambda-list-fn* sym)))))
    (loop for i from 0 below n
          for p = (nth i args)
          collect (if (and p (symbolp p) (not (member p lambda-list-keywords)))
                      (format nil "~(~a~): " p)
                      (format nil "argument ~d: " (1+ i))))))

(defun %interactive-value (answer source)
  "ANSWER as SOURCE describes it, or NIL meaning stop.

NIL in is a cancelled prompt, and that stops with nothing to say — Escape is not
an error. A `:number' that will not parse is the other stop, and that one
reports: the user typed something, and silence would look like it had run."
  (cond ((null answer) nil)
        ((eq source :number)
         (or (parse-integer answer :junk-allowed t)
             (progn (message (format nil "not a number: ~a" answer)) nil)))
        (t answer)))

(defun %read-args (prompts specs acc k)
  "Ask for each of SPECS in turn, then call K with the answers as a list.

The recursion *is* the nesting the continuation model forces on us:
`read-string' cannot return an answer (see docs/threading.org), so N arguments
are N callbacks inside one another. Written as a tail call they are one copy of
these lines instead of N levels of hand-written indentation, and that is the
whole readability argument for having a collector at all — it is worth little at
one argument and a lot at three.

Cancelling stops here and K is never called, so a command that was going to ask
three questions and got one answer does *nothing*. Collecting the arguments and
then running the command once is the same rule `docs/threading.org' states for
edits: build the whole answer first, apply it in one go.

A spec that named a `:preview' form gets consult's live preview, and the whole
of what makes one is `APPLY-WITH' below: running the command with the
highlighted candidate in the slot being asked for. K *is* the command, so a
preview costs no second description of what the command does and cannot drift
from it — `load-theme' previews by loading the theme, which is the only
definition of \"show me that theme\" there could be.

BEFORE is what the `:preview' form answered at the moment the prompt opened,
and cancelling applies it again. Escape has to be a round trip or a preview is a
trap rather than a preview."
  (if (null specs)
      (funcall k (nreverse acc))
      (let* ((spec (first specs))
             (label (or (first spec) (first prompts)))
             (source (second spec))
             (was (third spec))
             (more-specs (rest specs))
             (more-prompts (rest prompts))
             (apply-with (lambda (v) (funcall k (append (reverse acc) (list v)))))
             ;; Last argument only: with more questions still to come the other
             ;; arguments are not known yet, so there is nothing to apply.
             (before (and was (null more-specs) (functionp source) (funcall was)))
             (step (lambda (answer)
                     (let ((v (%interactive-value answer source)))
                       (cond (v (%read-args more-prompts more-specs (cons v acc) k))
                             (before (funcall apply-with before)))))))
        (if (functionp source)
            (completing-read label (funcall source) step
                             (and before apply-with))
            (read-string label step)))))

(defun %interactive (sym specs)
  "Make `(SYM)' with no arguments ask for SPECS and then call SYM with them.

SPECS is a list of `(LABEL . SOURCE)', where LABEL may be NIL to take the
parameter's own name and SOURCE is `:string', `:number', or a function of no
arguments answering a list of completion candidates.

The entry point under the `interactive' macro, and a function rather than only a
macro on purpose: a file that cannot count on this one having been loaded calls
it behind an `fboundp' guard, where an undefined *macro* at the top level would
take the rest of that file with it. `runtime/lsp.lisp' is the case — the LSP
tests load it without the library."
  (let ((fn (symbol-function sym))
        (doc (ignore-errors (documentation sym 'function)))
        (prompts (%arg-labels sym (length specs))))
    (setf (get sym 'interactive) specs)
    (setf (symbol-function sym)
          (lambda (&rest args)
            (if args
                (apply fn args)
                ;; NIL and not what `%read-args' answered, which is the *prompt
                ;; id* `read-string' hands back. `eval-string' echoes the value
                ;; of the last form it evaluated unless that value is NIL — see
                ;; docs/threading.org — so returning the id put a bare `1' in the
                ;; status line the instant `M-x load-theme' opened its prompt.
                ;; Every command that has already asked its question returns NIL
                ;; for the same reason.
                (progn (%read-args prompts specs nil
                                   (lambda (vals) (apply fn vals)))
                       nil))))
    ;; Carried across by hand: `setf symbol-function' installs a *new* function
    ;; object and the docstring lived on the old one. The docstring is what M-x
    ;; prints beside the name (`command-annotation'), so losing it would make
    ;; every command this touches the one row in the list with nothing to say.
    (when doc (setf (documentation sym 'function) doc))
    sym))

(defmacro interactive (name &rest specs)
  "Declare how M-x should obtain NAME's arguments. One SPEC per argument:

  :string   free text
  :number   free text, read as an integer
  FORM      evaluated when the prompt opens; the list of strings it answers are
            the completion candidates, and nothing is required to match

Any of the three may be written `(LABEL SPEC)' to say what the prompt should
read; without a LABEL it is the parameter's own name.

A candidate spec may add `:preview FORM' — `(LABEL SPEC :preview FORM)' — which
turns the prompt into a live one: scrolling the list *runs the command* on the
highlighted candidate, so you see the theme rather than its name. FORM is
evaluated when the prompt opens and must answer what is showing *now*, because
that is what cancelling puts back. Only the last argument of a command can
preview; there is nothing to run while other arguments are still unknown.

Put it directly under the `defun'. It captures the function that is there when
it runs, so the two travel together — a config reload re-reads the `defun' and
then re-wraps the fresh definition, in that order, which is what keeps a reload
from stacking wrappers on wrappers."
  `(%interactive
    ',name
    (list ,@(mapcar (lambda (s)
                      (let* ((label (and (consp s) (stringp (car s)) (car s)))
                             (tail (if label (rest s) (list s)))
                             (src (first tail))
                             (was (getf (rest tail) :preview)))
                        ;; A keyword stays a keyword; anything else is a form to
                        ;; evaluate *when the prompt opens* and not now, so
                        ;; `(theme-names)' re-reads the directory each time. The
                        ;; preview form is deferred for the same reason and read
                        ;; at the same moment.
                        `(list ,label
                               ,(if (keywordp src) src `(lambda () ,src))
                               ,(and was `(lambda () ,was)))))
                    specs))))

;;; ---------------------------------------------------------------------------
;;; Themes
;;;
;;; A theme is an ordinary Lisp file of `set-background', `set-foreground' and
;;; `set-syntax-color' calls, so loading one *is* applying it, and loading
;;; another afterwards switches: every theme sets every face, so nothing is left
;;; behind from the one before.
;;;
;;; Because dired and magit colour themselves out of the same faces as source
;;; code — a directory is a "type", a size is a "number" — a theme reaches every
;;; buffer without knowing that dired exists.

;;; One face, said once.
;;;
;;; `set-syntax-color' takes three floats and `set-face-style' takes two flags,
;;; and a theme that calls both for all 22 faces is 44 lines of which half say
;;; nothing. This is the spelling a theme actually wants:
;;;
;;;   (set-face "keyword"  '(0.78 0.57 0.94) :bold t)
;;;   (set-face "comment"  '(0.42 0.46 0.58) :italic t)
;;;   (set-face "modeline" '(0.16 0.18 0.26))
;;;
;;; A Lisp wrapper over two primitives rather than a third primitive, which is
;;; the standing rule: the editor learned exactly one new verb for weight, and
;;; the ergonomics are a `defun'. NIL colour styles a face without recolouring
;;; it, which is how a theme adds weight to a face it is happy with.
;;;
;;; Both flags are always sent, not only when true — a theme that leaves `:bold'
;;; off means *not bold*, and inheriting the last theme's weight is exactly the
;;; bug the exhaustive face lists exist to prevent.
;;;
;;; The slant is also remembered here, in `*face-italic*'. `set-face-style' sets
;;; weight and slant together and the editor publishes no reader for either, so
;;; anything that wants to make a face bold *afterwards* — which is exactly what
;;; `*bold-constructs*' below does — would otherwise straighten a face the theme
;;; had deliberately slanted. Tokyo Night's italic keywords are the case: forcing
;;; bold on them without this would silently undo the single thing that theme is
;;; most recognisable for. ponytail: a `(face-style face)' reader in the editor
;;; is the honest fix and is perhaps six lines of Rust; a hash table here needs
;;; none of them and is wrong only if something sets a style behind this
;;; function's back, which nothing does.
;;;
;;; RGB is required rather than `&optional', even though NIL is a legal value
;;; for it: `&optional' before `&key' is a Common Lisp trap, and this is the
;;; exact call that springs it. `(set-face "keyword" :bold t)' would bind RGB to
;;; the keyword `:bold' and then find `t' where a keyword name should be, which
;;; is a confusing error a long way from the theme file that caused it. Required
;;; means the mistake is a wrong-number-of-arguments at load time instead.
(defparameter *face-italic* (make-hash-table :test #'equal)
  "The slant last asked for, per face name. See `set-face'.")

(defun set-face (name rgb &key bold italic)
  "Colour and weight the face called NAME.
RGB is a (R G B) list of floats, or NIL to leave the colour alone."
  (when rgb (apply #'set-syntax-color name rgb))
  (setf (gethash name *face-italic*) (and italic t))
  (set-face-style name (and bold t) (and italic t))
  name)

;;; Bold constructs.
;;;
;;; Almost none of the ported themes bold anything in code, and that is faithful
;;; rather than lazy: Catppuccin's style guide has no font-style section at all,
;;; folke's Tokyo Night defaults `styles.keywords` to no weight, and Modus ships
;;; `modus-themes-bold-constructs' set to nil. Every one of them carries meaning
;;; in hue, on the assumption that the reader wants the page calm.
;;;
;;; That is a taste, and it is a taste about *their* editor rather than about
;;; this one. So it is a variable, the way it is a variable in Modus: the themes
;;; stay honest ports, and the weight the reader wants is applied on top of
;;; whichever one is loaded. `(setf *bold-constructs* nil)' in your init gives
;;; you the ports exactly as published.
;;;
;;; Applied after the theme file rather than inside it, which is why a theme
;;; needs to know nothing about this: `load-theme' is the only door in.
(defparameter *bold-constructs* '("keyword" "function" "type")
  "Faces made bold after any theme loads, whatever that theme asked for.
NIL for the themes as their authors published them. A short list on purpose —
a screen where everything is heavy has no emphasis left to give.")

(defparameter *current-theme* nil
  "The theme that is showing, or NIL before the config has loaded one.

Tracked here rather than asked of the editor because there is nothing to ask: a
theme *is* a file of `set-background' and `set-syntax-color' calls, so once it
has run there is no name left anywhere — only the colours it set. `load-theme'
is the one door in, which is what makes one variable beside it sufficient.

Its reason for existing is the preview on `load-theme's prompt: scrolling the
theme list loads each theme in turn, and cancelling has to put back the one you
started with.")

(defvar *theme-look* nil
  "What the theme showing asked for: an alist of a setting's symbol and its value.")

(defun %apply-bold-constructs ()
  "Re-assert weight on `*bold-constructs*', preserving each face's slant.
Not for a theme that says `:bold-code nil' in its `theme-look': one set in the dots
of an old terminal, whose letters have no room for a second stroke."
  (unless (equal (assoc 'bold-code *theme-look*) '(bold-code))
    (dolist (face *bold-constructs*)
      (set-face-style face t (gethash face *face-italic*)))))

;;; Why a theme change starts by throwing everything away.
;;;
;;; A theme is a pile of assignments into a table, so a face the incoming theme
;;; does not mention keeps the *outgoing* theme's answer. For the 22 faces about
;;; text that is closed by making the pile total — every shipped theme names all
;;; 22, and `crates/lisp/tests/themes.rs' fails the build if one does not.
;;;
;;; The UI faces cannot be closed that way, because they are deliberately
;;; optional: `cursor', `region', `popup' and the rest fall back to the ratios
;;; the renderer was mixing before they existed, which is what let eleven themes
;;; become cursor-themeable without one of them being edited. An optional face
;;; is exactly the face a test cannot insist on — so the bleed is stopped at the
;;; other end instead. Empty the table, then load; anything the new theme is
;;; silent about falls through to a ratio of *its own* ground and body colour,
;;; which is right no matter what was showing a moment ago.
;;;
;;; `*face-italic*' goes with it. It shadows a slant the editor publishes no
;;; reader for (see `set-face'), so a stale entry here is the same bug wearing a
;;; Lisp hat: `*bold-constructs*' would re-slant a face the new theme left
;;; upright, because the hash still remembered the old one asking for it.
(defun %forget-faces ()
  "Drop every face colour and style, here and in the editor."
  (clrhash *face-italic*)
  (reset-faces))

;;; What a theme says besides its colours.
;;;
;;; The shape of a panel and its shadow, what the strip under a window is made of,
;;; how the cursor travels, which font. Each is a setting like any other, and a
;;; theme states the ones it has an opinion about in one form, `(theme-look ...)'.
;;; So a theme can be a terminal of 1978 or a sheet of newsprint, and not the same
;;; editor in amber and in grey.
;;;
;;; Two rules make that safe. *A config always wins*: a setting somebody has
;;; called the writer of is theirs, and a theme that mentions it is not heard.
;;; *Nothing is left behind*: what a theme does not mention goes back to the
;;; default, as its faces do, so the look of a theme is the same whatever was worn
;;; before it. Both are `%effective-setting's work in `modes.lisp', which already
;;; layers a mode's claims over the config's own values; a theme is one more layer
;;; under both.
(defvar *theme-looks* t
  "Whether a theme may change more than colours. NIL keeps the shapes, the motion
and the font the same in every theme; set it before `load-theme'.")

(defparameter *theme-fonts*
  '(("JetBrains Mono" "JetBrainsMono-Regular.ttf" 100)
    ("Geist Mono" "GeistMono-Regular.ttf" 103)
    ("IBM Plex Mono" "IBMPlexMono-Regular.ttf" 105)
    ("Maple Mono" "MapleMono-Regular.ttf" 98)
    ("Fantasque Sans Mono" "FantasqueSansMono-Regular.ttf" 110)
    ("Atkinson Hyperlegible Mono" "AtkinsonHyperlegibleMono-Regular.ttf" 105)
    ("Space Mono" "SpaceMono-Regular.ttf" 103)
    ("Courier Prime" "CourierPrime-Regular.ttf" 114)
    ("Departure Mono" "DepartureMono-Regular.otf" 103)
    ("VT323" "VT323-Regular.ttf" 156)
    ("Inter" "Inter-Regular.ttf" 100))
  "The fonts that come with the editor, in `fonts/': the name a theme calls one by,
which is what `M-x choose-font' lists it as; its file; and its `font-scale', the
size that sets it as large to the eye as JetBrains Mono. A theme may also name a
file the system has, by its whole path. What each is like is in the Look section of
`docs/config.org'.")

(defvar *current-font-file* nil "The file `*current-font*' is in.")

(defun %theme-font-file (name)
  "The file NAME is in, or the first of a list of names that is anywhere."
  (cond ((null name) nil)
        ((consp name) (some #'%theme-font-file name))
        (t (let* ((shipped (second (assoc name *theme-fonts* :test #'string-equal)))
                  (path (if shipped (runtime-file (format nil "fonts/~a" shipped)) name))
                  (path (and path (namestring path))))
             (when (and path (find #\/ path) (probe-file path)) path)))))

(defun %font-own-scale (path)
  "The `font-scale' of the font in the file PATH. Somebody's own copy of one that
is shipped has the same name, and is drawn to the same size."
  (or (third (find-if (lambda (font) (search (second font) (string path))) *theme-fonts*)) 100))

(defun theme-look (&rest look)
  "Say how the theme being loaded looks, besides its colours: a setting's name as a
keyword, and its value. For a theme's file, once.

  (theme-look :border-width 2 :shadow-style \"hard\" :backdrop \"scanlines\"
              :font \"IBM Plex Mono\")

Any setting of the Look table in `docs/config.org' will do. `:bold-code nil' leaves
`*bold-constructs*' alone. Three more keys name a font: `:font' for text, `:prose-font' for typeset pages, `:ui-font' for the
editor's own words. Each takes a name from `*theme-fonts*', a file's whole path,
or a list of either, of which the first there is wins. A font that comes with the
editor brings its own `:font-scale'; one stated here is instead of that, and is not
heard when a config has chosen the font itself."
  (setf *theme-look*
        (loop for (key value) on look by #'cddr
              ;; Under a name of its own: which scale is right depends on whose
              ;; font is in use, and `%apply-theme-fonts' says which.
              collect (cons (if (eq key :font-scale) 'theme-font-scale (intern (symbol-name key) :zemacs))
                            value))))

(defun %theme-wants (name) (cdr (assoc name *theme-look*)))

(defun %apply-theme-fonts ()
  "Set the three faces to the theme's, where the config has not chosen one."
  (let* ((body (and (null *current-font*) (%theme-font-file (%theme-wants 'font))))
         ;; The scale belongs to the font in use, whoever chose it: a theme's is a
         ;; mistake without the theme's font.
         (scale (cond (body (or (%theme-wants 'theme-font-scale) (%font-own-scale body)))
                      (*current-font* (%font-own-scale *current-font-file*)))))
    (setf *theme-look* (remove 'font-scale *theme-look* :key #'car))
    (when scale (push (cons 'font-scale scale) *theme-look*))
    (unless *current-font* (%do "font-path" (or body "") 0 0))
    (%do "font-path" (or (%theme-font-file (%theme-wants 'prose-font)) "") 1 0)
    (%do "font-path" (or (%theme-font-file (%theme-wants 'ui-font)) "") 2 0)))

(defun %apply-theme-look ()
  "Bring the editor to what `*theme-look*' says."
  (unless *theme-looks* (setf *theme-look* nil))
  (%apply-theme-fonts)
  ;; `modes.lisp' may not be loaded yet: then it does this when it is.
  (when (fboundp '%refresh-settings) (funcall '%refresh-settings)))

;;; What a theme says about itself, beyond its colours.
;;;
;;; The tagline is the first line of its file, `;;;; NAME — TAGLINE', and nowhere
;;; else. The theme list has to show every theme's, and a line at a fixed place
;;; can be read without loading the file — which, for a theme, would mean
;;; *wearing* it. The picture is a form in the file, because it is made of the
;;; theme's own faces: see `theme-art.lisp', loaded here so that the form is a
;;; macro by the time a theme file is read.
(let ((path (runtime-file "theme-art.lisp")))
  (when (and path (probe-file path)) (load path :verbose nil :print nil)))

(defun theme-tagline (name)
  "What theme NAME says about itself, or NIL when it says nothing."
  (let ((path (runtime-file (format nil "themes/~a.lisp" name))))
    (when (and path (probe-file path))
      (with-open-file (in path :external-format :utf-8)
        (let* ((line (read-line in nil ""))
               (dash (position (code-char #x2014) line)))
          (when dash
            (string-trim " " (subseq line (1+ dash)))))))))

(defvar *theme-choices* nil
  "`theme-choices's last answer and the names it was for. Kept because reading
a line from each of seventy files is a pause you can feel when a prompt opens.")

(defun theme-choices ()
  "Every theme as the prompt lists it: its name, padded, then its tagline."
  (let ((names (theme-names)))
    (unless (equal names (car *theme-choices*))
      (setf *theme-choices*
            (cons names
                  (mapcar (lambda (n)
                            (let ((line (theme-tagline n)))
                              (if line (format nil "~22a ~a" n line) n)))
                          names))))
    (cdr *theme-choices*)))

(defun %show-theme-character (tagline)
  "Tell the editor the TAGLINE and what kind of picture the theme just loaded has.
Not the picture: that is drawn when somebody can see it, by `%draw-theme-art'."
  (setf *art-reel* nil *art-live* nil)
  (destructuring-bind (&optional (ms 0) colors draw full inks play) *theme-art*
    (declare (ignore draw))
    (%do "theme-character"
         (format nil "~a~c~:{~a ~a~%~}~{ink ~a~%~}~@[play ~a~%~]"
                 (or tagline "") #\Page (mapcar #'reverse colors) inks play)
         ms (if full 1 0))))

(defun play-theme ()
  "Play the game in the theme's picture, for a theme that has one: `arcade' does.
The same as `i' on the dashboard. Escape leaves it."
  (show-dashboard)
  (%do "theme-play" "" 1 0))

(defvar *theme-changed-functions* nil
  "Functions called with no arguments after a theme is loaded, for what has the
old one's colours in it: an equation is a picture of ink that was one of them.")

(defun load-theme (name)
  "Load theme NAME from the shipped themes/ directory.

With no NAME, ask — which is what makes this an `M-x' command as well as the
function a config calls. Emacs spells it the same way and for the same reason:
there is one door in, and whether you came through it with the answer already
in hand is not a second function's worth of difference.

The asking is the `interactive' declaration below and no longer a line in this
body. It used to be `(&optional name)' plus `(unless name (return-from ...))',
which is the hand-written version of the same thing — and was the precedent the
declaration was generalised out of."
  ;; The prompt offers `theme-choices', so the answer is a whole row of it.
  (let* ((name (let ((s (string name))) (subseq s 0 (position #\Space s))))
         (path (runtime-file (format nil "themes/~a.lisp" name))))
    (cond ((null path) (message "load-theme: cannot tell where the runtime lives"))
          ((probe-file path) (%forget-faces)
                             (setf *theme-art* nil *theme-look* nil)
                             (load path :verbose nil :print nil)
                             (%apply-theme-look)
                             (%apply-bold-constructs)
                             (setf *current-theme* name)
                             (dolist (f *theme-changed-functions*) (ignore-errors (funcall f)))
                             (let ((tagline (theme-tagline name)))
                               (%show-theme-character tagline)
                               (message (format nil "theme: ~a~@[ — ~a~]" name tagline))))
          (t (message (format nil "no such theme: ~a" name))))))

;;; Which themes exist is a question the *directory* answers, not a list kept in
;;; step with it by hand. There were three themes and three `defun's, and at
;;; eleven that trade stops being worth making: a list you have to remember to
;;; edit is a list that will be wrong, and the failure mode — a theme file that
;;; is present and unofferable — is invisible.
(defun theme-names ()
  "Every theme in the shipped themes/ directory, by name, sorted."
  (let ((glob (runtime-file "themes/*.lisp")))
    (when glob
      (sort (mapcar #'pathname-name (directory glob)) #'string<))))

;; Previewing, which is the whole of what makes a theme list usable: eleven names
;; tell you nothing about eleven themes. Escape puts back the one that was on.
(interactive load-theme ("Theme: " (theme-choices) :preview *current-theme*))

(defun theme ()
  "Pick a theme. Bound to `SPC t t'.

Nothing but `(load-theme)' now that `load-theme' asks for itself. Kept as a name
rather than deleted because `SPC t t' and the dashboard's `t' are *strings* in
`init.lisp', and a config already seeded into someone's `~/.zemacs.d/' is not
ours to rewrite."
  (load-theme))

;;; ---------------------------------------------------------------------------
;;; Magnification, the way `text-scale-adjust' works in Emacs.

(defparameter *font-size* 16
  "Current point size. Kept here rather than read back from the editor, the
same way Emacs tracks `text-scale-mode-amount' in a variable. A config that
calls `(set-font-size n)' should `(setf *font-size* n)' beside it, or the first
`text-scale-increase' will step from this default rather than from what you
asked for — which is what `set-scale' is for.")

(defun set-scale (n)
  (setf *font-size* (max 6 (min 96 n)))
  (set-font-size *font-size*)
  (message (format nil "font size ~d" *font-size*)))

;;; ---------------------------------------------------------------------------
;;; The font itself, as opposed to its size.
;;;
;;; Which fonts exist is the one question here Lisp cannot answer: it takes a
;;; font library to tell a monospace face from a proportional one, and guessing
;;; from the filename offers you Helvetica and hides Iosevka. So the editor is
;;; asked — `(%do "list-fonts")' — and answers on a later turn by calling
;;; `%fonts-listed' with the pairs. Everything after that is here.

(defparameter *fonts* nil
  "`(FAMILY . PATH)' for every monospace font installed, or NIL before the
editor has been asked. Filled by `%fonts-listed'.")

(defparameter *current-font* nil
  "The family showing now, or NIL for whichever one the editor picked at
startup. What `choose-font's preview puts back when you cancel.")

(defparameter *font-prompt* nil
  "The thunk waiting on the scan, when something asked before the list existed.

One slot and not a queue: what waits is a prompt, and there is one of those. A
second `M-x choose-font' before the first has drawn replaces it, which is what
the editor does with the prompt itself.")

(defun %fonts-listed (pairs)
  "Called by the editor with the scan it was asked for. See `list-fonts'."
  (setf *fonts* pairs)
  (let ((then (shiftf *font-prompt* nil)))
    (when then (funcall then)))
  nil)

(defun list-fonts (&optional then)
  "Answer the installed monospace families, asking the editor if need be.

THEN is called once the list is in hand — immediately when it already was, and
on a later turn of the Lisp queue when the editor had to be asked. That is the
same continuation shape `read-string' has and for the same reason: nothing here
may block the image (`docs/threading.org').

The scan costs a few hundred file opens, so it is done once a session. `(setf
*fonts* nil)' forces a fresh one after installing a font."
  (cond (*fonts* (when then (funcall then)) (mapcar #'car *fonts*))
        (t (setf *font-prompt* then)
           (%do "list-fonts" "" 0 0)
           nil)))

;;; The scan is the slowest thing a config can ask for: it opens every font on
;;; the machine, on the main thread, and measured between half a second and a
;;; second and a half here. `(set-font ...)' in an init file used to pay that on
;;; every launch — and because the main thread was inside the scan, the theme
;;; queued behind it went undrawn too, which is why the editor came up in the
;;; default colours and font and changed a second later. So the one answer a
;;; config needs, which file a family is, is remembered across sessions.
;;;
;;; ponytail: the scan itself still runs on the main thread the first time
;;; `choose-font' opens. A worker thread in `App::dispatch' is the upgrade.

(defun %font-cache-file ()
  (zemacs-file "font-cache.lisp"))

(defun %cached-font (family)
  "`(FAMILY . PATH)' as the last scan resolved FAMILY, or NIL.
NIL too when the file it names has gone, so an uninstalled font falls back to a
fresh scan instead of to a path that opens nothing."
  (ignore-errors
    (with-open-file (in (%font-cache-file) :if-does-not-exist nil)
      (when in
        (let ((hit (let ((*read-eval* nil)) (read in nil nil))))
          (and (consp hit) (stringp (car hit)) (stringp (cdr hit))
               (string-equal (car hit) (string family))
               (probe-file (cdr hit))
               hit))))))

(defun %remember-font (hit)
  (ignore-errors
    (with-open-file (out (%font-cache-file) :direction :output
                                            :if-exists :supersede
                                            :if-does-not-exist :create)
      (prin1 hit out))))

(defun %use-font (hit)
  (setf *current-font* (car hit)
        *current-font-file* (cdr hit))
  (%apply-theme-look) ; for the scale, which goes with the font
  (%do "font-path" (cdr hit) 0 0)
  (message (format nil "font: ~a" (car hit))))

(defun set-font (family)
  "Set the body font to FAMILY, one of `list-fonts'.

The editor is handed a *path*: it has no font library to resolve a name with,
and the name-to-path table is the scan this file already holds. NIL goes back to
the theme's font, or the editor's own when the theme does not name one.

Safe to call from an init file. The first time a family is asked for this
fetches the scan and sets the font when it lands, a second or so later; where
the family was is then remembered in `~/.zemacs.d/font-cache.lisp', so every
later launch sets it at once, without scanning."
  (cond ((null family) (setf *current-font* nil) (%apply-theme-look))
        ;; Asked before the scan exists, which is every `(set-font ...)' in an
        ;; init file: the remembered answer if there is one, else fetch the
        ;; list and come back, rather than answering "no such font" about a
        ;; font nobody has looked for yet.
        ((null *fonts*)
         (let ((hit (%cached-font family)))
           (if hit
               (%use-font hit)
               (list-fonts (lambda () (when *fonts* (set-font family)))))))
        (t (let ((hit (assoc (string family) *fonts* :test #'string-equal)))
             (cond ((null hit) (message (format nil "no such font: ~a" family)))
                   (t (%remember-font hit)
                      (%use-font hit)))))))

(defun choose-font ()
  "Scroll the installed monospace fonts, with the editor set in each as you go.

`M-x choose-font'. The preview is the point — a list of font names is exactly as
useful as a list of theme names, which is to say not at all — so this is
`load-theme's prompt with a different list behind it, and Escape puts back the
font you were using.

Hand-written rather than declared with `interactive' `:preview' because the
list has to be *fetched* before the prompt can open, and `interactive' evaluates
its source form at that moment and expects the answer there and then."
  (list-fonts
   (lambda ()
     (let ((before *current-font*))
       (completing-read "Font: " (mapcar #'car *fonts*)
                        (lambda (answer)
                          (set-font (or answer before)))
                        (lambda (candidate)
                          (when candidate (set-font candidate)))))))
  nil)

;;; `set-font-size' is deliberately *not* declared interactive, though it is the
;;; primitive and this is the wrapper. It sets the size and nothing else, so an
;;; `M-x set-font-size 30' would leave `*font-size*' at whatever it was and the
;;; next `text-scale-increase' would step from the stale number — the exact trap
;;; the docstring above warns configs about. `set-scale' is the same gesture done
;;; correctly, and it is the one that is now reachable.
(interactive set-scale ("Font size: " :number))

(defun text-scale-increase () (set-scale (+ *font-size* 2)))
(defun text-scale-decrease () (set-scale (- *font-size* 2)))
(defun text-scale-reset    () (set-scale 22))

;;; ---------------------------------------------------------------------------
;;; Setting the language by hand
;;;
;;; `set-language' is a shim `defun' taking `&optional language', so it has always
;;; been zero-argument by introspection and has always been in `*hidden-commands*'
;;; — because the zero-argument call means *plain text*, and `M-x set-language'
;;; landed on by a stray fuzzy match silently uncoloured the buffer. Asking is the
;;; whole fix, and it is what takes the name back off the hidden list.

(defparameter *languages*
  '("rust" "lisp" "python" "json" "toml" "c" "cpp" "javascript" "org" "markdown")
  "What tree-sitter can colour, for completion only.

ponytail: a hand-kept copy of `LANGS' in `crates/syntax/src/lib.rs'. Core has no
reader for it and cannot grow one without depending on the syntax crate, which is
a dependency edge worth more than a completion list. Drift is harmless in the
direction that matters — nothing is required to match, so a language added to the
build is still typeable here — and the upgrade is a `language-list' reader.")

(interactive set-language ("Language: " *languages*))

;;; ---------------------------------------------------------------------------
;;; The config file itself
;;;
;;; `*config-file*' is set by `init.lisp', which is the only file that knows
;;; where it was loaded from. Everything that re-reads or opens the config goes
;;; through it, so a config anywhere on the disk — `~/.zemacs.d/init.lisp', the
;;; shipped default, or whatever `$ZEMACS_INIT' names — is reloadable and
;;; editable without anything here knowing which.

(defvar *config-file* nil
  "Truename of the init file that was loaded at startup.")

;;; Reloading a config is not LOAD, because LOAD applies a file as it reads it:
;;; a slip on line 600 left lines 1–599 in force — keys rebound, the theme
;;; changed — and everything below missing, `(load-runtime-modules)' and the
;;; final `(refresh-commands)' among them. So the file is read twice. First as
;;; a pure syntax check, which applies nothing; only if that passes is it read
;;; again and evaluated form by form, the way LOAD would, but knowing which form
;;; is running so an error can name its line.
;;;
;;; The check reads with `*read-suppress*' bound to T. A real READ with
;;; `*package*' pinned to ZEMACS would be wrong for a file that switches
;;; package or defines one and uses `pkg::sym' further down — it would intern
;;; into the wrong package, or fail on a package that does not exist *yet* —
;;; and it would run every `#.' at check time. Suppressed, the reader still
;;; matches parens, strings, `|...|' and `#|...|#', and still refuses a stray
;;; `)' or an unknown `#<', but interns nothing, resolves no package and
;;; evaluates no `#.'. What it lets through — an unknown package or `#'
;;; dispatch character, a bad character name, `(a . b . c)' — fails on the
;;; second read instead, with its line, after the forms above it ran.
;;;
;;; ponytail: an evaluation error stops the file and leaves the forms above it
;;; applied; nothing is rolled back. A config is mostly writes into the Rust
;;; editor (settings, keymaps, faces), and snapshotting all of that is a feature
;;; of its own. The one repair made is `refresh-commands', always, so M-x is
;;; never left stale. Upgrade: a Rust-side settings/keymap snapshot that
;;; `%load-file-checked' takes before the second read and puts back on error.

(defun %line-at (text pos)
  "The 1-based line of TEXT that character index POS is on."
  (1+ (count #\Newline text :end (min pos (length text)))))

(defun %form-start (text pos)
  "The first index at or after POS that is neither blank nor inside a comment:
where the next form starts, so the line reported is the form's own and not the
comment above it. An unterminated `#|' answers its own start."
  (let ((n (length text)))
    (loop
      (setf pos (or (position-if-not (lambda (c) (member c '(#\Space #\Tab #\Newline
                                                             #\Return #\Page)))
                                     text :start pos)
                    n))
      (cond ((and (< pos n) (char= (char text pos) #\;))
             (setf pos (or (position #\Newline text :start pos) n)))
            ((and (< (1+ pos) n) (string= "#|" text :start2 pos :end2 (+ pos 2)))
             ;; ponytail: the first `|#' closes it; a nested `#|' miscounts the
             ;; line of a later error, nothing else.
             (let ((end (search "|#" text :start2 (+ pos 2))))
               (if end (setf pos (+ end 2)) (return pos))))
            (t (return pos))))))

(defun %condition-text (e)
  "E as one line for the status line. ECL opens a reader error with `Reader
error in file #<string-input stream ...>, position N:', which names a stream the
user never saw and an offset already turned into a line, so that line is cut."
  (let ((s (princ-to-string e)))
    (if (typep e 'reader-error)
        (subseq s (1+ (or (position #\Newline s) -1)))
        s)))

(defun %file-text (path)
  (with-open-file (in path :external-format :utf-8)
    (let* ((buf (make-string (file-length in)))
           (n (read-sequence buf in)))
      (subseq buf 0 n))))

(defun %syntax-error (text name)
  "NIL if every top-level form of TEXT reads, else what failed and where.
Reads with `*read-suppress*', so it interns, resolves and evaluates nothing."
  (with-input-from-string (in text)
    (let ((*read-suppress* t) (pos 0))
      (handler-case
          (loop (setf pos (file-position in))
                (when (eq (read in nil in) in) (return nil)))
        ;; Before ERROR, which it is a kind of. Running out of file means a form
        ;; never closed, and the line worth showing is where it opened, not the
        ;; last line of the file where the reader noticed.
        (end-of-file ()
          (format nil "~a line ~d, nothing applied: this form is never closed ~
                       (a missing `)' or `\"')"
                  name (%line-at text (%form-start text pos))))
        (error (e)
          (format nil "~a line ~d, nothing applied: ~a"
                  name (%line-at text (file-position in)) (%condition-text e)))))))

(defun %eval-forms (text path)
  "Read and evaluate TEXT's forms in order, as LOAD of PATH would. NIL when all
ran, else the first error with the line and head of the form that raised it.
Stops there: a later form may lean on the one that failed."
  (let ((*package* (find-package :zemacs))
        (*readtable* *readtable*)
        (*load-pathname* (pathname path))
        (*load-truename* (truename path))
        (eof (list nil))
        (form nil)
        (pos 0))
    (with-input-from-string (in text)
      (handler-case
          (loop (setf pos (file-position in) form eof)
                (setf form (read in nil eof))
                (when (eq form eof) (return nil))
                (eval form))
        (error (e)
          ;; FORM is still EOF when the error was the read's own, so no head.
          ;; The condition goes last so its own punctuation ends the line.
          (format nil "~a line ~d~@[ (~(~a~))~], the forms above it applied and ~
                       the rest not: ~a"
                  (file-namestring path) (%line-at text (%form-start text pos))
                  (and (consp form) (symbolp (car form)) (car form))
                  (%condition-text e)))))))

(defun %load-file-checked (path)
  "LOAD PATH safely: NIL on success, else a one-line string saying what failed
and on which line. A file that does not read is not run at all; one that reads
runs until its first error. `refresh-commands' runs whenever anything did.

*PACKAGE* starts as ZEMACS, so a file that never says `(in-package :zemacs)' —
the scratch buffer — can still call `message' and the rest unqualified; an
`in-package' inside the file holds until the file ends, as under LOAD."
  (handler-case
      (let ((text (%file-text path)))
        (or (%syntax-error text (file-namestring path))
            (prog1 (%eval-forms text path)
              (refresh-commands))))
    (error (e) (format nil "~a: ~a" (file-namestring path) (%condition-text e)))))

(defun %eval-file (path)
  "Load PATH with `%load-file-checked' and say in the status line how it went."
  (message (or (%load-file-checked path)
               (format nil "evaluated ~a" (file-namestring path)))))

(defun reload-config ()
  "Re-read the init file, picking up edits without restarting the editor.
A file that does not read (an unbalanced paren, a bad `#') is reported with its
line and nothing in it is applied. A form that signals stops the reload there,
with its line; the forms above it stay applied."
  (if *config-file*
      (%eval-file *config-file*)
      (message "no config file to reload")))

(defun load-new-build (&optional anyway)
  "Restart into the build of zemacs now on disk — after `cargo build' or
`scripts/install.sh' — keeping every buffer, unsaved edits, cursors, scroll,
windows, splits and zoom. The old window stays up until the new one is ready in
its place; if the new build fails to start, you stay where you were.
Terminals, coding agents and notebook kernels do not come across. With no new
build on disk it says so, and `(load-new-build t)' restarts anyway. The build it
looks for is this process's own file: `cargo build' replaces target/debug/zemacs,
and only `scripts/install.sh' replaces the app.

`reload-config' is the one for a change to Lisp alone: that needs no restart."
  (if (or anyway (new-build-p))
      (%do "restart" nil 0 0)
      (message "load-new-build: the binary has not changed since this editor started. The app is replaced by scripts/install.sh, not by cargo build; (load-new-build t) restarts anyway"))
  nil)

(defun edit-config ()
  "Open the init file for editing."
  (if *config-file*
      (find-file (namestring *config-file*))
      (message "no config file to edit")))

;;; The notes file, which is `edit-config' pointed at prose instead of Lisp: one
;;; path, reachable from every buffer and every mode, for the thing you noticed
;;; while you were busy doing something else. `init.lisp' binds it everywhere,
;;; because a notes file you can only reach from some buffers is one you stop
;;; trusting and therefore stop using.

(defparameter *todo-file* "~/Code/zemacs/TODO.org"
  "The file `open-todo' opens. `~/' is expanded, and the file is created if it is
not there.

One fixed path and deliberately not the current project's TODO.org: the whole
value of this key is that it goes to the *same* file wherever you press it, so a
complaint thought of while editing something else lands with the others rather
than in whatever directory you happened to be in. Set it in your init to keep
your notes somewhere else.")

(defun open-todo ()
  "Open `*todo-file*', creating it if this is the first note.

Created and not merely opened, because `find-file' on a path with nothing behind
it is an error in the status line rather than an empty buffer — and the single
moment anyone reaches for this is the moment they least want to be told to go
and make a file first. `:if-exists nil' so an existing file is opened and never
truncated: this command must be safe to hold down."
  (let ((path (%expand-home *todo-file*)))
    (with-open-file (s path :direction :output
                            :if-does-not-exist :create
                            :if-exists nil)
      (declare (ignore s)))
    (find-file path)))

(defun lisp-version ()
  "Prove there is a real Common Lisp in here."
  (message (format nil "~a ~a — ~d symbol~:p in ZEMACS"
                   (lisp-implementation-type)
                   (lisp-implementation-version)
                   (let ((n 0))
                     (do-symbols (s (find-package :zemacs)) (declare (ignore s))
                       (incf n))
                     n))))

;;; ---------------------------------------------------------------------------
;;; The scratch buffer
;;;
;;; Emacs's *scratch* has no file behind it. Ours does, because `find-file' is
;;; the only primitive that can put the editor in a *different* buffer —
;;; `insert' would drop a Lisp header into whatever you happened to be editing.
;;; A real .lisp file also gets syntax highlighting and survives a restart.

(defparameter *scratch-file* (zemacs-file "scratch.lisp")
  "Where the scratch buffer lives on disk.")

(defun %scratch-text ()
  "What a fresh scratch file is seeded with."
  (format nil ";;; *scratch* — ~a ~a
;;;
;;; A real Common Lisp buffer. Save it with `SPC f s', then press C-c to
;;; evaluate the file: errors, and anything you `message', land in the status
;;; line. Every symbol in the ZEMACS package is in scope unqualified.

(message (format nil \"hello from ~~a\" (lisp-implementation-type)))
"
          (lisp-implementation-type)
          (lisp-implementation-version)))

(defun lisp-scratch ()
  "Open the scratch buffer, creating it with a header the first time.
Deliberately not called `scratch': core resolves its own built-in verbs before
asking the image, so a Lisp function of that name could never be reached from a
key binding or a dashboard item."
  (handler-case
      (progn
        (ensure-directories-exist *scratch-file*)
        (unless (probe-file *scratch-file*)
          (with-open-file (out *scratch-file* :direction :output
                                              :if-does-not-exist :create
                                              :external-format :utf-8)
            (write-string (%scratch-text) out)))
        (find-file (namestring *scratch-file*)))
    (error (e) (message (format nil "scratch: ~a" e)))))

;;; ---------------------------------------------------------------------------
;;; *Messages*
;;;
;;; The log has always existed — capped at 500, readable as `(messages)' — and
;;; nothing showed it. This is the whole of showing it, and there is nothing in
;;; Rust behind it: `create-buffer' makes a buffer with no file, and unlike
;;; `find-file' it is applied on the spot, so the very next form writes into the
;;; buffer it just made rather than into the one you were leaving.
;;;
;;; Emacs' `*Messages*' is read-only and appends; this one is an ordinary buffer
;;; rewritten from the log each time you ask, which is the same thing to look at
;;; and one form to write.

(defun messages-buffer ()
  "Show the message log in a buffer, newest at the bottom."
  (let ((log (messages)))
    (create-buffer "*Messages*")
    (replace-region 0 (point-max)
                    (if log
                        (format nil "~{~a~%~}" log)
                        "no messages yet"))
    (goto-char (point-max))
    (message (format nil "~a message~:p" (length log)))))

;;; `M-x help' reads docs/guide.org and docs/reference.org rather than copies
;;; of them, so the help a user sees is the documentation the code is held to
;;; and cannot drift from it. The guide comes first: it is the user's half (one
;;; heading per feature, its keys), and the reference after it is the Lisp
;;; author's. The runtime is read from the checkout (see `*runtime-dir*'), and
;;; docs/ sits beside it there.
(defun %reference-sections ()
  "docs/guide.org then docs/reference.org as (HEADING . TEXT) pairs, one per
top-level heading, in order; NIL when neither file can be found."
  (let (sections)
    (dolist (name '("../docs/guide.org" "../docs/reference.org"))
      (let ((path (ignore-errors (probe-file (runtime-file name)))))
        (when path
          (with-open-file (in path :external-format :utf-8)
            ;; A file's preamble (before its first heading) is not a section,
            ;; and must not run on into the previous file's last one.
            (let ((mine nil))
              (loop for line = (read-line in nil) while line
                    do (if (and (> (length line) 2) (string= "* " line :end2 2))
                           (progn (push (list (subseq line 2) line) sections)
                                  (setf mine t))
                           (when mine (push line (cdr (first sections)))))))))))
    (mapcar (lambda (s) (cons (first s) (format nil "~{~a~%~}" (reverse (rest s)))))
            (nreverse sections))))

(defun help (topic)
  "Show one section of the user guide or the Lisp reference as a rendered page
in a split to the right, reusing the help split if one is open. It asks,
completing on every heading, the guide's first: `SPC h h', RET is Start here,
the map of the rest; `SPC h h', type org, RET for org.
A word that is not a whole heading picks the first heading containing it.
j/k, C-d/C-u, gg/G scroll; SPC m z shows the text, to search or copy."
  (let* ((secs (%reference-sections))
         (hit (or (assoc topic secs :test #'string-equal)
                  (find-if (lambda (s) (search topic (car s) :test #'char-equal))
                           secs))))
    (cond ((null secs) (message "help: cannot find docs/guide.org or docs/reference.org"))
          ((null hit) (message (format nil "help: no section matches ~a" topic)))
          (t ;; Beside what you were reading, as Emacs' *Help* is: a help window
             ;; already open is reused, so asking again does not keep splitting.
             (let ((shown (find-if (lambda (w) (eql 0 (search "*help: " (second w))))
                                   (window-list))))
               (if shown (select-window (first shown)) (split-window-right)))
             (create-buffer (format nil "*help: ~a*" (car hit)))
             ;; A second `M-x help' on the same topic lands in the page the first
             ;; one froze, and a page refuses every edit: thaw it to write.
             (when (derived-mode-p 'org-frozen-mode) (org-mode))
             (set-buffer-read-only nil)
             (replace-region 0 (point-max) (cdr hit))
             (goto-char 0)
             ;; Drawn as a page — tables as tables, no =markup= — because the
             ;; reference's wide tables wrap into noise as text. `SPC m z' shows
             ;; the text, for `/' and copying.
             (org-frozen-mode)))))

(interactive help ("Help on: " (mapcar #'car (%reference-sections))))

(defun yank-buffer-file-name ()
  "Put this buffer's path in the register, and say what it copied.

The register is this editor's kill ring: `p' pastes it, and it is what every
other copy in here writes to. `set-register' takes the text and a `linewise'
flag, and a path is emphatically not a line — pasting it must land inside the
line you are on, not open a new one below it.

ponytail: the register and the system clipboard are the same thing here, so
this reaches other applications only as far as that already does. Nothing to
add until the two are separated."
  (let ((path (buffer-file-name)))
    (if path
        (progn (set-register path nil) (message path))
        (message "no file behind this buffer"))))

(defun %newest-file (&rest paths)
  "The most recently written of PATHS that exists, or NIL."
  (let ((live (remove-if-not #'probe-file (remove nil paths))))
    (first (sort live #'> :key #'file-write-date))))

(defun eval-file-dwim ()
  "Evaluate the Lisp *file* you saved most recently — the scratch buffer or the
init file — and report what happened.

Note this reads from disk, so it needs a save first. `C-c' does not use it:
that is the built-in `eval-dwim' verb, which evaluates the *live* buffer text
(the selection if there is one, else the form under point, else the whole
buffer) without touching the filesystem. This one is still handy for picking up
a config edit made in another editor."
  (let ((path (%newest-file *scratch-file* *config-file*)))
    (if path
        (%eval-file path)
        (message "nothing to evaluate: no scratch file and no config file"))))

(defun eval-to-string (code)
  "Evaluate every form in the string CODE in package ZEMACS and answer what was
printed followed by the last value printed with ~S, as one string. An error is
caught: the answer is then \"ERROR: \" and the condition, and the second value
is the condition's text (NIL on success) so a caller can tell the two apart."
  (let ((out (make-string-output-stream)))
    (handler-case
        (let ((*package* (find-package :zemacs))
              (*standard-output* out)
              (value nil))
          (with-input-from-string (in code)
            (loop for form = (read in nil in)
                  until (eq form in)
                  do (setf value (eval form))))
          (values (format nil "~a~s" (get-output-stream-string out) value) nil))
      (error (e)
        ;; ECL reports some conditions (DIVISION-BY-ZERO) only as `#<a ...>';
        ;; the type's name says more than the address.
        (let* ((shown (format nil "~a" e))
               (text (if (and (> (length shown) 1) (string= shown "#<" :end1 2))
                         (string (type-of e))
                         shown)))
          (values (format nil "ERROR: ~a" text) text))))))

;;; ---------------------------------------------------------------------------
;;; The control server
;;;
;;; `(server-start)' in init.lisp lets another program on this machine attach to
;;; the editor you are sitting in and speak the `--control' protocol to it
;;; (`docs/control-mode.md'): `scripts/zemacs_ctl.py --attach', or the MCP server
;;; in `scripts/zemacs_mcp.py'. Anything that can connect can run any Lisp, so
;;; the socket is the user's alone — see `bind' in `crates/app/src/control.rs'.

(defun server-start (&optional name)
  "Listen for control clients on ~/.zemacs.d/server/NAME.sock (NAME defaults to
\"server\"). Anything that connects can evaluate any Lisp as you, so the socket
and its directory are readable by you alone. A second editor wanting its own
server needs another NAME; a socket left behind by a crash is replaced."
  (%do "server-start" name 0 0))

(defun server-stop ()
  "Stop the control server, disconnect its clients and remove its socket."
  (%do "server-stop" nil 0 0))

(defun server-running-p ()
  "True while a control server is listening. Lands a frame after `server-start'."
  (and (server-socket) t))

;;; ---------------------------------------------------------------------------
;;; M-x
;;;
;;; M-x calls the name you pick as `(name)', with no arguments. So the list is
;;; the functions for which that is a legal call — the zero-argument ones, plus
;;; the ones declared `interactive' above, which are zero-argument on purpose:
;;; their wrapper takes `&rest' and asks for what it needs.

;;; The host primitives are C functions: ECL has no lambda list for them and
;;; reports "unknown", so the filter below excludes all of them — including the
;;; zero-argument ones. These few are worth offering anyway.
(defparameter *extra-commands* '("quit" "show-dashboard")
  "Names published to M-x on top of what introspection finds. Modes push onto
this — `terminal-paste' and the `ai' family do — so it is a DEFPARAMETER that a
config may add to rather than replace.")

(defparameter *hidden-commands*
  (append (when (boundp '*readers*) (symbol-value '*readers*))
          ;; `load-theme' is deliberately *not* here: with no argument it asks,
          ;; so `M-x load-theme' is a real command and not a call that errors.
          ;; Neither is `set-language', which used to be — with no argument it
          ;; meant "plain text", so a stray fuzzy match silently uncoloured the
          ;; buffer, and it now asks for the language instead. `kill-buffer' was
          ;; never here either: no argument means the live buffer, which is
          ;; exactly what Emacs' `C-x k' does.
          '("make-marker" "point-marker" "theme-names" "theme-choices" "runtime-file"
            "buffer-lines" "buffer-names" "beginning-of-line" "end-of-line"
            "check-required-primitives" "server-running-p"
            ;; Zero-argument only in the sense that calling it with none means
            ;; "stop waiting for a keystroke". The useful call takes the function
            ;; the key goes to, and a bare one is a no-op — see `avy.lisp', which
            ;; is what a user reaches this through.
            "grab-key"))
  "Zero-argument by introspection, but not things to run from M-x: they answer a
question or build a value for other code, and running one by hand does nothing
you can see. `*readers*' is the reader set the shim interns, taken wholesale so
this list does not have to be kept in step with it by hand.")

(defun %zero-arg-p (sym)
  "True when (SYM) is a legal call: no lambda list at all, or nothing but
&OPTIONAL/&REST/&KEY/&AUX parameters. Unknown arity counts as false — guessing
here would put a command in the list that errors the moment you run it."
  (let ((info (and *lambda-list-fn*
                   (ignore-errors
                    (multiple-value-list (funcall *lambda-list-fn* sym))))))
    (and (second info)                  ; second value: was it known?
         (let ((args (first info)))
           (or (null args) (member (first args) lambda-list-keywords))))))

(defvar *command-keys* nil)             ; `which-key.lisp' says what it is

(defun refresh-commands ()
  "Publish the functions of this package that `(name)' can call as M-x
candidates. Clears first, so reloading the config does not duplicate the list."
  (let ((*command-keys* (and (fboundp '%command-keys) (funcall '%command-keys))))
    (%refresh-commands)))

(defun %refresh-commands ()
  (clear-commands)
  (dolist (name *extra-commands*) (register-command name))
  (do-symbols (s (find-package :zemacs))
    (let ((name (symbol-name s)))
      (when (and (eq (symbol-package s) (find-package :zemacs)) ; not CL's
                 (fboundp s)
                 (plusp (length name))
                 (char/= (char name 0) #\%) ; internal helper
                 (not (member (string-downcase name) *hidden-commands*
                              :test #'string=))
                 ;; The same promise arrived at two ways: nothing is required,
                 ;; or the arguments are asked for. Asked as a *property* rather
                 ;; than by re-introspecting — the wrapper's lambda list is
                 ;; `(&rest args)' and whether ECL reports one for a closure it
                 ;; did not compile is not a thing to bet the M-x list on.
                 (or (%zero-arg-p s) (get s 'interactive)))
        ;; Lowercase is what the user types and what the list displays; ECL
        ;; stores the name upcased.
        (register-command (string-downcase name))))))

;;; ---------------------------------------------------------------------------
;;; Dashboard
;;;
;;; The banner is plain text; the renderer centres it. Items are (key label
;;; action) and are matched by pressing the key.

;;; Built rather than pasted: the epigraph is picked per session and the version
;;; line is read out of the running image, so the screen says something true
;;; about *this* boot instead of being a picture of one.
(defparameter *koans*
  '("the listener is always listening"
    "no compile, no link, no wait"
    "(eq 'code 'data)"
    "parentheses are the shape of thought"
    "the image remembers"
    "every function is redefinable, including this one"
    "λ is not a keyword. λ is the point."
    "a REPL is a conversation, not a command")
  "One is chosen at random each boot. `format' the whole banner, not just this,
so the width stays right whichever line comes up.")

(defun %banner ()
  "The text under the logo.

Block-capital ASCII used to spell the name here, then letter-spaced type did,
and now neither does. The name is the one thing on this screen nobody needs
told: it is in the window title, it is what you typed to get here, and the logo
above already says which language the application is made of. What is left is
the four lines that say something you did not already know — what it is for,
one koan, and which image is actually running.

The art is gone for a second reason worth keeping written down: block-drawing
characters degrade into the wrong letters in a font that is missing some of
them, which is a worse first impression than no artwork at all.

No leading whitespace on any line: the dashboard centres each line itself, so
padding here would shift the block off-centre rather than move it."
  (let ((koan (nth (random (length *koans*)) *koans*)))
    (format nil "
a common lisp machine that edits text

;; ~a

(~a ~a) on ~a
"
            koan
            (string-downcase (lisp-implementation-type))
            (lisp-implementation-version)
            (string-downcase (software-type)))))

;;; The logo. `image-file' answers NIL when it cannot read the file, and
;;; `dashboard-logo' takes NIL to mean "no logo" — so a checkout without the
;;; assets directory falls back to the ASCII banner alone instead of leaving a
;;; hole where a picture should be. That is the same contract `latex-preview'
;;; has, for the same reason: an asset is a thing that can be missing, and a
;;; config must survive it.
;;;
;;; Sized in ems, like every other figure, so it grows with the font rather than
;;; staying a fixed slab of pixels when the display or the point size changes.
(defun dashboard-default-logo (&optional (ems 10))
  "Put the shipped logo above the banner, at EMS ems wide. A no-op when the
assets directory is not there."
  (let ((path (runtime-file "../assets/zemacs.png")))
    (when path (dashboard-logo (image-file path ems)))))

(defun dashboard-item (key label action &optional hint)
  "Add a row: press KEY to run ACTION, shown as LABEL.
HINT is the key sequence printed dim on the right; it defaults to the leader
sequence bound to ACTION, and NIL means none. The editor primitive underneath
takes four arguments and this takes three or four, which is the only reason
this exists — see `%dashboard-item'.

The default is what makes the startup screen teach the keymap instead of being
a menu you use once: every row prints the leader sequence that runs the same
command, looked up rather than typed out beside the label. Written twice it
would be wrong within a month — someone moves `SPC f f' and the dashboard goes
on advertising the old one, which is the exact failure a printed hint is
supposed to prevent. It follows that the items must be built *after* the
bindings; a menu built first prints a column of blanks."
  (%dashboard-item key label action (or hint (leader-key action) "")))

;;; ---------------------------------------------------------------------------
;;; The modeline
;;;
;;; What the strip says is a list of little templates set from here; the editor
;;; expands them per pane per frame. That division is the point: a callback per
;;; frame is what makes a slow `mode-line-format' in Emacs make the whole editor
;;; feel slow, and `docs/threading.org' is a document about never doing that. So
;;; the *shape* is yours and costs nothing, and the expansion is a scan of a few
;;; dozen bytes in Rust.
;;;
;;; The codes, which `crates/core/src/modeline.rs' documents in full:
;;;
;;;   %m  the modal state, active pane only    %M  the major mode, as a word
;;;   %b  the buffer's name                    %n  the minor modes
;;;   %B  its git branch                       %N  a mode's standing note
;;;   %f  its path                             %i  what its mode says about it
;;;   %+  ● when there are unsaved changes     %l  the line, %c the column
;;;   %r  ◈ when it is read-only               %p  Top / Bot / All / a percentage
;;;   %s  the last message, active pane only   %P  unix permissions
;;;   %k  the half-typed key sequence          %%  a literal %
;;;
;;; **A segment whose codes all come back empty is dropped whole**, which is the
;;; whole of the conditional logic and is why no code needs an `if' around it:
;;; `"  %P"' carries its own two spaces and leaves with them on a buffer that has
;;; no file behind it.

(defun %face-number (face)
  "FACE as the editor spells one on the modeline.

NIL is the strip's own colour, `:mode' is *the colour of the mode you are in* —
the one face that cannot be named ahead of time, since it is a different one in
each state — and anything else is a name from `face-list', the same vocabulary
an overlay takes."
  (cond ((null face) -1)
        ((eq face :mode) -2)
        ((integerp face) face)
        (t (or (position (string-downcase (string face)) (face-list)
                         :test #'string=)
               (error "modeline: no such face: ~a" face)))))

(defun clear-modeline ()
  "Take both sides of the modeline down, to build one from scratch."
  (%do "modeline-clear" nil 0 0)
  nil)

(defun %modeline-code (template)
  "The first `%' code in TEMPLATE, as a character, or NIL for a literal.

`%%' is a literal per cent and is stepped over rather than answered, which is
the only subtlety: a segment spelled `100%%' has no code in it at all, and
reporting `%' as its code would make it click as whatever `%' comes to mean
next."
  (let ((n (length template)) (i 0))
    (loop while (< i (1- n))
          do (if (char= (char template i) #\%)
                 (let ((c (char template (1+ i))))
                   (if (char= c #\%) (incf i 2) (return c)))
                 (incf i)))))

(defparameter *modeline-help*
  '((#\m . "%m. Escape goes back to normal, i inserts")
    (#\b . "%f") (#\f . "%f")
    (#\+ . "Not saved. Click to save")
    (#\r . "Read-only")
    (#\s . "%s. Click for every message")
    (#\k . "The keys typed so far")
    (#\B . "The branch %B. Click for Magit")
    (#\M . "%M mode. Click for the minor modes")
    (#\l . "Line %l, column %c") (#\c . "Line %l, column %c") (#\p . "Line %l, column %c")
    (#\P . "Permissions %P"))
  "What pointing at a segment of the modeline says, by the first code in it, for one
that was given no `:help'. Codes are filled in here too, when it is pointed at.")

(defun %fields (&rest fields)
  "FIELDS with tabs between, as the verbs that take more than one string read them."
  (format nil (formatter "~{~a~^~c~}")
          (loop for (f . more) on fields
                collect (substitute-if #\Space (lambda (c) (find c '(#\Tab #\Newline #\Return)))
                                       (string (or f "")))
                when more collect #\Tab)))

(defun modeline-segment (side template &key face bold filled help)
  "Add TEMPLATE to the modeline's SIDE — `:left' or `:right'.

FACE is a name from `face-list', `:mode', or NIL for the strip's own colour.
BOLD stacks with whatever weight the theme gave that face rather than replacing
it: the flag is the modeline's *structural* emphasis — the buffer name is bold
because it is the buffer name — while the theme's is a claim about the face, and
both are true at once.

FILLED paints the face as a block behind the text and knocks the text out to the
strip's colour. It is what makes the mode indicator a shape rather than a word:
a colour chosen to be legible *on* the bar is by construction not legible *as*
the bar, so the ink has to swap to the ground it is now sitting on.

HELP is what pointing at it says, a template like the other; without it the code says
what it is."
  (%do "modeline-segment"
       (%fields template
                (or help (cdr (assoc (%modeline-code (string template)) *modeline-help*))))
       (logior (if (eq side :right) 1 0)
               (if bold 2 0)
               (if filled 4 0))
       (%face-number face))
  nil)

(defvar *modeline-note-functions* nil
  "Functions called with the note's text when the `%N' segment is clicked.

The one segment whose meaning this file cannot know: the note belongs to
whichever mode put it there, so that mode is what has anything to say about it.
Each is called with what the strip is showing and answers a string to say
instead, or NIL to pass. The first answer wins; if nobody answers, the note
itself is repeated — which is worth doing on its own, since the strip truncates
and a narrow pane shows half of it.

DEFVAR and not DEFPARAMETER: reloading a config must not throw away the
handlers the modes already registered.")

(defun modeline-note (text)
  "Put TEXT on the modeline wherever the strip has a `%N', or take it down when
TEXT is NIL or empty.

For a *mode* with a standing fact to report — a watcher's backlog, a job in
flight — as opposed to `message', which is for the thing that just happened and
is gone by the time anyone looks. A `%N' segment disappears entirely while the
note is empty, so a mode that is quiet costs nothing on the strip."
  (%do "modeline-note" (or text "") 0 0)
  nil)

(defun modeline-fact (key text &key icon face help command buffer)
  "Say TEXT about a buffer on its modeline, under the name KEY, wherever the strip has
a `%i'. Saying it again under the same KEY changes it where it stands, and a TEXT of
NIL takes it down.

For what is true of a *page* and worth a glance: how many files are in a listing,
which kernel a notebook runs on. Small, and only what somebody would want to know: a
fact is there all day. Say it when it changes, and it is drawn from then on without
asking you; nothing calls back. One called `:where' is where you are in the page, and
stands at the end of the strip where a document has its percentage.

ICON is a shape by name, FACE a name from `face-list'. HELP is what pointing at it
says and COMMAND the name of the command a click calls, \"dired-filter\". It is about
the live buffer, or the one with the id BUFFER. A buffer's facts go when it changes its
major mode.

  (modeline-fact :files \"41 files\" :help \"12 of them hidden\")"
  (%do "modeline-fact"
       (%fields (string-downcase (string key)) text (and text icon) help command)
       (or buffer (%query "buffer-id" 0 0))
       (%face-number face))
  nil)

(defun mode-line-process (text &optional buffer)
  "Put TEXT after the major mode's name on the modeline, `Notebook: Python 3, busy',
or nothing there when it is NIL.

For what a mode's own process is doing. It belongs to one buffer, the live one or
the one whose id is BUFFER, and goes when its mode does; `modeline-note' is the
editor's, and there is one."
  (%do "mode-line-process" (or text "") (or buffer 0) 0)
  nil)

(defun default-modeline ()
  "Build the strip the editor ships with.

Here rather than in `init.lisp' because this file is loaded from the *runtime*
directory whatever config is running, and that one is the copy in your
`~/.zemacs.d/' the moment it exists — so a config written before the modeline
became configurable would otherwise boot into the two-segment fallback the
editor keeps for a headless session. Your init runs after this and may
`clear-modeline' and say something else entirely; that is the whole point."
  (clear-modeline)

  ;; Left: what you are doing, and to what.
  ;;
  ;; The pill first, in the colour of the state, because modal editing's one
  ;; recurring cost is losing track of which mode you are in and the thing that
  ;; fixes it is a shape at the left edge that is a different colour in each —
  ;; recognisable at the edge of vision, which coloured text on a dark strip is
  ;; not. The spaces are its padding: the strip is a character grid, so a pill is
  ;; as wide as its label and the label carries its own margin.
  (modeline-segment :left " %m " :face :mode :bold t :filled t)
  (modeline-segment :left "  %b" :bold t)
  ;; `warning' rather than bold for the dot. Bold is a near-white in most themes
  ;; — the same near-white the buffer name beside it is already set in — so the
  ;; one mark on the strip meaning "you have work that is not on disk" was drawn
  ;; in the colour of everything around it.
  (modeline-segment :left " %+" :face "warning")
  (modeline-segment :left " %r" :face "comment")
  ;; The message and the half-typed key sequence, both transient, both on the
  ;; left after the file — pushing the position around as they come and go is
  ;; exactly what the right-hand group avoids.
  (modeline-segment :left "  %s" :face "comment")
  (modeline-segment :left "  %k" :face "constant" :bold t)

  ;; Right: what this buffer is, and where in it you are.
  ;; A mode's standing note, before the buffer's own facts: it is the only thing
  ;; on the right that is *transient*, and a segment that comes and goes is less
  ;; disturbing at the edge of the group than in the middle of it. Empty almost
  ;; always, and an empty `%N' drops the whole segment.
  (modeline-segment :right "%N  " :face "accent")
  ;; What a page's mode has to say about it, and nothing in a document: how much is in a
  ;; listing, what a terminal runs.
  (modeline-segment :right "%i  " :face "comment")
  (modeline-segment :right "%P  " :face "comment")
  (modeline-segment :right "%M  " :face "type")
  (modeline-segment :right "%n" :face "comment")
  (modeline-segment :right "%l:%c " :bold t)
  ;; The other bookend. Where you are in the file is the one fact on the right
  ;; that is about *reading* rather than about the buffer's identity, and a block
  ;; at the far edge gives the strip two ends instead of one — the mode at the
  ;; left, the position at the right, and everything that is merely information
  ;; laid out flat between them.
  (modeline-segment :right "  %p " :face "accent" :bold t :filled t)
  nil)

(default-modeline)

;;; ---------------------------------------------------------------------------
;;; ...and clicking one
;;;
;;; The renderer answers which *segment* the pointer landed on, as the template
;;; it was drawn from plus the text it expanded to, and calls this. Same
;;; division of labour as a scene's hit test and a terminal's: the gesture is
;;; the renderer's arithmetic, what it means is policy, and policy is here.
;;;
;;; The template and not the text is the identity, and it has to be: `●' and
;;; `◈' are two glyphs *this file* chose a page ago, and a segment expanding to
;;; `Rust' one frame and `Org' the next is the same segment. `" %+"' is what
;;; the config wrote down, so it is the only stable name the strip has.
;;;
;;; Every arm either says something or does the one obvious thing. Nothing here
;;; is destructive except `%+', which saves — and saving is exactly what the dot
;;; is telling you about.

(defun %modeline-click (template text &optional command)
  "Somebody clicked the modeline segment drawn from TEMPLATE, which said TEXT, or a
fact with a COMMAND of its own.

TEXT is passed rather than re-read because a click lands on the pane under the
pointer and that is not necessarily the focused one — the readers here all
answer about the *live* buffer, so anything the segment itself already knows is
better taken from what was drawn."
  (case (if command #\i (%modeline-code template))
    ;; What a mode said, and what it said to do about it. Nothing, for most.
    (#\i (when (and command (string/= command "")) (call-command command)))
    ;; The dot. It is there to tell you the buffer is not on disk; clicking it
    ;; is the shortest possible way to act on that.
    (#\+ (if (buffer-modified-p)
             (save-file)
             (message "nothing to save")))
    ;; ...and its neighbour, which is the opposite claim.
    (#\r (message "read-only — nothing typed into this buffer will land"))
    ;; The buffer's name is shortened to fit; its path is not.
    ((#\b #\f) (message (or (buffer-file-name) (buffer-name))))
    ;; The last message, clicked, is a request to see the ones before it.
    (#\s (messages-buffer))
    ;; The branch is the way to what is on it.
    (#\B (call-command "magit-status"))
    ;; The mode chip, and the two mode segments beside the position.
    (#\m (message (format nil "~:(~a~) state — Esc for normal, `i' to insert"
                          (evil-state))))
    ((#\M #\n)
     (let ((minor (minor-modes)))
       (message (format nil "~a~@[ + ~{~a~^ ~}~]" (major-mode) minor))))
    ;; Where you are, spelled out: the strip has room for `12:4' and not for
    ;; what it is 12 of.
    ((#\l #\c #\p)
     (message (format nil "line ~d of ~d, column ~d" (line-number) (line-count)
                      (1+ (column)))))
    (#\P (message (format nil "permissions ~a" text)))
    ;; A mode's standing note. Whoever put it there owns what it says, so the
    ;; hook is the answer rather than a table here — see `modeline-note'.
    (#\N (dolist (f *modeline-note-functions* (message text))
            (let ((said (ignore-errors (funcall f text))))
              (when said (return (message said))))))
    (t nil))
  nil)

;;; ---------------------------------------------------------------------------
;;; Keys
;;;
;;; Modes: "normal" "insert" "visual" "visual-line" "visual-block" "magit"
;;; "dashboard". Sequences are space-separated tokens: SPC, C-x, <esc>, <ret>,
;;; <tab>, or a literal key. These are consulted before the built-in vim
;;; grammar, so config wins.

(defparameter *leader-modes* '("normal" "visual" "visual-line" "visual-block")
  "Modes with a SPC leader. Insert is excluded — SPC there types a space — and
so is dashboard, where single letters pick items.")

(defparameter *all-modes*
  '("normal" "insert" "visual" "visual-line" "visual-block" "dashboard" "magit")
  "Everywhere a modifier chord should work, including while typing and while a
selection is up. Listed once so a new mode cannot be quietly left out of half
the bindings.")

(defun define-key-everywhere (keys command)
  "Bind KEYS in every mode."
  (dolist (mode *all-modes*) (define-key mode keys command)))

(defparameter *leader-keys* (make-hash-table :test #'equal)
  "Command name -> the leader sequence that runs it, for the dashboard to show.
First binding wins: `switch-buffer' is on both `SPC b b' and `SPC j j', and the
one worth printing is the one in the group the command belongs to, which is the
one written first.")

(defun leader-key (command)
  "The leader sequence bound to COMMAND, or NIL. For display only — nothing
here makes the binding work, `define-key' does that."
  (gethash command *leader-keys*))

(defun define-leader (keys command)
  "Bind a SPC-prefixed sequence in the modes that have a leader."
  (unless (gethash command *leader-keys*)
    (setf (gethash command *leader-keys*) keys))
  (dolist (mode *leader-modes*) (define-key mode keys command)))

;;; Rename or move the file on screen. Here and not in `init.lisp' so a config
;;; copied before the key existed has it too. The verb is dired's `R': from a
;;; file buffer it acts on that file, and an answer naming a directory (or
;;; ending in `/') moves the file into it.
(define-leader "SPC f R" "dired-rename")

;;; Where the windows are, beside `SPC w w', and here for the same reason. Each
;;; is on `C-w' too, which core has itself so that a window moves while the image
;;; is busy; what these add is a name, a docstring and, for the ones a hand wants
;;; often, `SPC w'. All of them would be more than the which-key panel shows.
(define-leader "SPC w f" "float-window")
(macrolet ((commands (&rest rows)
             `(progn
                ,@(loop for (key name verb right down doc) in rows
                        collect `(defun ,name () ,doc (%do ,verb nil ,right ,down) nil)
                        when key
                          collect `(define-leader ,(format nil "SPC w ~a" key)
                                                  ,(string-downcase name))))))
  (commands
   ("h" window-focus-left   "window-focus" -1  0 "Go to the window on the left.")
   ("j" window-focus-below  "window-focus"  0  1 "Go to the window below.")
   ("k" window-focus-above  "window-focus"  0 -1 "Go to the window above.")
   ("l" window-focus-right  "window-focus"  1  0 "Go to the window on the right.")
   ("<tab>" next-float      "next-float"    0  0 "Go to the next floating window.")
   ("H" window-dock-left    "window-dock"  -1  0 "Make this window, floating or not, the left half of the frame.")
   ("J" window-dock-bottom  "window-dock"   0  1 "Make this window, floating or not, the bottom half of the frame.")
   ("K" window-dock-top     "window-dock"   0 -1 "Make this window, floating or not, the top half of the frame.")
   ("L" window-dock-right   "window-dock"   1  0 "Make this window, floating or not, the right half of the frame.")
   (nil window-dock-top-left     "window-dock" -1 -1 "Put this window in the top left corner of the frame: `C-w Y'.")
   (nil window-dock-top-right    "window-dock"  1 -1 "Put this window in the top right corner of the frame: `C-w U'.")
   (nil window-dock-bottom-left  "window-dock" -1  1 "Put this window in the bottom left corner of the frame: `C-w B'.")
   (nil window-dock-bottom-right "window-dock"  1  1 "Put this window in the bottom right corner of the frame: `C-w N'.")
   (nil window-move-left    "window-move"  -1  0 "Move a floating window left, or trade places with the pane there: `C-w S-<left>'.")
   (nil window-move-down    "window-move"   0  1 "Move a floating window down, or trade places with the pane there: `C-w S-<down>'.")
   (nil window-move-up      "window-move"   0 -1 "Move a floating window up, or trade places with the pane there: `C-w S-<up>'.")
   (nil window-move-right   "window-move"   1  0 "Move a floating window right, or trade places with the pane there: `C-w S-<right>'.")
   (nil window-narrower     "window-size"  -1  0 "Make this window a little narrower: `C-w <', `5 C-w <' for more.")
   (nil window-wider        "window-size"   1  0 "Make this window a little wider: `C-w >', `5 C-w >' for more.")
   (nil window-shorter      "window-size"   0 -1 "Make this window a little shorter: `C-w -', `5 C-w -' for more.")
   (nil window-taller       "window-size"   0  1 "Make this window a little taller: `C-w +', `5 C-w +' for more.")
   ("=" window-balance  "window-balance" 0 0 "Give the panes side by side, and those stacked, equal shares.")
   ("m" window-maximize "window-full"    0 0 "Give this window all of the frame, and again to put it back.")
   ("x" window-swap     "window-swap"    0 0 "Trade places with the next pane, or from a floating window with the pane under it.")))

(defun float-buffer ()
  "Pick a buffer and open it in a floating window over this one."
  (completing-read "Float: " (buffer-names)
                   (lambda (name)
                     (when name
                       (%do "open-float" nil 0 0)
                       (switch-to-buffer name))))
  nil)
(define-leader "SPC w b" "float-buffer")

;;; `M-x help', above, on the key Doom gives it: beside `SPC h t', the tutorial,
;;; and here for the same reason as `SPC f R'.
(define-leader "SPC h h" "help")

;;; ---------------------------------------------------------------------------
;;; A project you do not have yet
;;;
;;; The hole beside `SPC p o': that one browses for a project on the disk, and a
;;; repository you have never cloned is not on the disk. So this is the third
;;; door in — a URL — and it lands you in exactly the same place the other two
;;; do, a directory that `project-switch' will remember from now on.
;;;
;;; In Lisp and not in `crates/project', because none of it is a fast primitive:
;;; it is one `git clone', a name derived from a URL, and a `find-file'. The
;;; Rust side already knows what a project *is*; it does not need to learn git.
;;;
;;; `:wait nil' and a poll, which is the shape `math-code.lisp' established and
;;; for its reason: a clone is seconds to minutes, and the Lisp thread is where
;;; every keystroke's `after-change-hook' runs. Waiting for git here would stall
;;; completion and diagnostics for the length of the clone.

(defparameter *project-directory* "~/Code"
  "Where `project-clone' puts a repository. `~/' is expanded; the directory is
created if it is not there. Set it in your init to keep your checkouts
somewhere else.")

(defun %expand-home (path)
  "PATH with a leading `~/' replaced by the home directory."
  (if (and (>= (length path) 2) (string= "~/" path :end2 2))
      (namestring (merge-pathnames (subseq path 2) (user-homedir-pathname)))
      path))

(defun %project-repo-name (url)
  "The directory a clone of URL lands in: the last path segment, `.git' off.

Handles both spellings git accepts — `https://host/owner/repo.git' and
`git@host:owner/repo.git' — because the second's separator is a colon and the
first's is a slash, and taking the last of either is the whole difference."
  (let* ((trimmed (string-right-trim "/" url))
         (cut (position-if (lambda (c) (member c '(#\/ #\:))) trimmed :from-end t))
         (name (if cut (subseq trimmed (1+ cut)) trimmed))
         (dot (search ".git" name :from-end t)))
    (if (and dot (= dot (- (length name) 4))) (subseq name 0 dot) name)))

(defvar *project-clone* nil
  "The clone in flight, as a plist of :PROCESS :TARGET :URL, or NIL.
One at a time: two clones would want two messages and there is one echo area.")

(defun project-clone-poll ()
  "Notice that a clone has finished, and open what it produced.

On `*point-moved-functions*', for `math-code-build-poll''s reason: there is no
timer in this editor, and the moment the answer becomes interesting is the
moment you do something. Costs one read of a special variable per movement."
  (let ((clone *project-clone*))
    (when (and clone
               (handler-case
                   (not (eq :running (ext:external-process-wait
                                      (getf clone :process) nil)))
                 ;; A handle we can no longer ask about is a clone we can no
                 ;; longer follow. The directory test below is the real verdict.
                 (serious-condition () t)))
      (let ((target (getf clone :target)))
        (setf *project-clone* nil)
        ;; The filesystem and not the exit status, so a clone that half-failed
        ;; is not announced as a project: git leaves nothing behind when it
        ;; cannot fetch, and a directory that exists is one you can open.
        (if (probe-file (merge-pathnames ".git/" target))
            (progn (message (format nil "cloned into ~a" target))
                   (find-file target))
            (message (format nil "clone failed: ~a" (getf clone :url)))))))
  nil)

;;; `add-hook' and not a PUSHNEW: it binds the list if it is the first to mention
;;; it, and joining twice — which a config reload does — does not stack a second
;;; copy of the function on the hook.
(add-hook '*point-moved-functions* 'project-clone-poll)

(defun project-clone ()
  "Clone a git repository into `*project-directory*' and open it.

The third way into a project, beside `SPC p p' (one you have visited) and
`SPC p o' (one on the disk). Bound to `SPC p n'."
  (read-string "Git URL: "
    (lambda (url)
      (let ((url (and url (string-trim " " url))))
        (cond
          ((or (null url) (zerop (length url))))
          (*project-clone*
           (message (format nil "already cloning ~a" (getf *project-clone* :url))))
          (t
           (let* ((dir (%expand-home *project-directory*))
                  (target (merge-pathnames
                           (format nil "~a/" (%project-repo-name url))
                           (pathname (format nil "~a/" (string-right-trim "/" dir))))))
             (cond
               ((probe-file target)
                ;; Already here, which is not a failure — it is the answer to
                ;; the question you asked, one step early.
                (message (format nil "already cloned: ~a" target))
                (find-file target))
               (t
                (ensure-directories-exist target)
                (handler-case
                    ;; `:output nil' is the null device, so there is no pipe to
                    ;; fill and deadlock on — the same trade `math-code.lisp'
                    ;; makes, and it costs git's progress bar, which is not
                    ;; something a one-line echo area could have shown anyway.
                    (multiple-value-bind (stream code process)
                        (ext:run-program
                         "git" (list "clone" url (namestring target))
                         :input nil :output nil :error nil :wait nil)
                      (declare (ignore stream code))
                      (setf *project-clone*
                            (list :url url :target target :process process))
                      (message (format nil "cloning ~a into ~a…" url target)))
                  (serious-condition (e)
                    (message (format nil "cannot run git: ~a" e))))))))))))
  nil)

;;; ---------------------------------------------------------------------------
;;; The recipes in the Makefile
;;;
;;; `SPC p c' already runs *the* build — cargo build, npm run build, make — and
;;; one key for the usual thing is right. But a Makefile is a menu, and the entry
;;; you want is as often `test' or `fmt' or `deploy' as it is the default. So this
;;; reads the menu and asks.
;;;
;;; In Lisp for `project-clone''s reason: it is a line scanner, a picker and a
;;; shell command, and not one of the three is hot. Rust already knows how to run
;;; a program and how to draw a completing prompt; it does not need make's
;;; grammar as well.

(defun %directory-of (file)
  "The directory FILE sits in, as a pathname."
  (make-pathname :name nil :type nil :defaults file))

(defun %makefile-near (start)
  "The nearest Makefile at or above START, or NIL.

Climbs rather than asking for the project root, and that is the useful answer in
a monorepo: there is a Makefile per package, and the one you mean is the one
beside the file you are looking at, not the one at the top of the checkout.

Walks the *directory components* rather than repeatedly taking a pathname's
parent. Shortening a list is total — `(:absolute \"a\" \"b\")' to `(:absolute)'
and then to nothing — where climbing by pathname has to decide when it has
reached the root, and gets there by asking a question the root itself answers
badly."
  (let ((parts (pathname-directory (merge-pathnames start))))
    (loop for n from (length parts) downto 1
          for dir = (make-pathname :directory (subseq parts 0 n)
                                   :name nil :type nil)
          thereis (or (probe-file (merge-pathnames "Makefile" dir))
                      (probe-file (merge-pathnames "makefile" dir))))))

(defun %makefile-targets (path)
  "Every target PATH declares, in the order it declares them.

A line scanner rather than an understanding of make, deliberately. A rule starts
in column zero and carries a colon; a recipe line starts with a tab; everything
else is a comment, an assignment or a directive. That reads multi-target rules
correctly and is wrong only about computed names — and a `$(BINS):' names nothing
a picker could have offered anyway.

Targets beginning with a dot are skipped, which is how `.PHONY' and `.DEFAULT'
stay out of the list without needing to be known by name: the real targets a
`.PHONY' line mentions have rules of their own further down."
  (with-open-file (in path :if-does-not-exist nil)
    (when in
      (let ((found '()))
        (loop for line = (read-line in nil nil)
              while line
              do (let* ((colon (position #\: line))
                        ;; `:=', `::=' and `:::=' all assign. Skipping the run of
                        ;; colons and asking what follows reads every one of them
                        ;; — where a fixed-width window after the first colon
                        ;; reads `:=' and quietly lets `::=' through as a rule.
                        (after-colons
                         (and colon (position-if-not (lambda (c) (char= c #\:))
                                                     line :start colon))))
                   (when (and colon (plusp colon)
                              (not (find (char line 0) '(#\Tab #\Space #\#)))
                              (not (find #\= line :end colon))
                              (not (and after-colons (char= (char line after-colons) #\=)))
                              (not (find #\$ line :end colon))
                              (not (find #\% line :end colon)))
                     (dolist (name (split-string (subseq line 0 colon) #\Space))
                       (let ((name (string-trim '(#\Space #\Tab) name)))
                         (when (and (plusp (length name))
                                    (char/= (char name 0) #\.)
                                    (not (member name found :test #'string=)))
                           (push name found)))))))
        (nreverse found)))))

(defun project-make ()
  "Pick a target out of the nearest Makefile and run it in an output pane.

A child rather than `run-process', for the reason that function's own docstring
gives: a build is minutes, and `run-process' parks the Lisp thread for its whole
length. Through a PTY the output streams as it arrives and a failure is left on
screen where it can be read.

`output:' rather than `shell:' because a build is something you *read*. It opens
beside what you were working on, the editor keeps the keyboard — so the motions
and the searches all work while make is still printing — and `q' dismisses the
pane. Pressing the key again re-runs into the same one instead of stacking a
second."
  (let* ((here (let ((file (buffer-file-name)))
                 (if file
                     (%directory-of (pathname file))
                     *default-pathname-defaults*)))
         (makefile (%makefile-near here))
         (dir (and makefile (%directory-of makefile))))
    (cond
      ((null makefile) (message "no Makefile here or above"))
      (t
       (let ((targets (%makefile-targets makefile)))
         (if (null targets)
             (message (format nil "no targets in ~a" makefile))
             (completing-read
              "make: " targets
              (lambda (target)
                (when (and target (plusp (length target)))
                  (terminal (format nil "output:make:make -C ~a ~a"
                                    (namestring dir) target))))))))))
  nil)

;;; ---------------------------------------------------------------------------
;;; Clickable links in the terminal
;;;
;;; A click the child did not ask for used to do nothing at all — a shell never
;;; turns mouse reporting on — so the row it landed on comes here instead. What
;;; counts as a link is decided in Lisp rather than in Rust, because it is policy
;;; and the tables below are the hook a config changes it through.

(defparameter *browse-url-program*
  #+darwin "open" #+(or linux freebsd) "xdg-open" #-(or darwin linux freebsd) nil
  "The program handed a URL, or NIL to refuse.

Not a browser name: the point of `open' and `xdg-open' is that the *desktop*
decides, so an `https:' reaches the browser you actually use, a `file:' reaches
whatever opens that kind of file, and a `mailto:' reaches your mail client.")

(defun browse-url (url)
  "Hand URL to the desktop.

`:wait nil' because nothing here wants the browser's exit status and waiting for
one would park the Lisp thread on a program you are still reading. The URL is
echoed either way, so a machine with no opener still leaves you something to
copy."
  (if *browse-url-program*
      (progn (ignore-errors
              (ext:run-program *browse-url-program* (list url)
                               :wait nil :input nil :output nil :error nil))
             (message (format nil "opened ~a" url)))
      (message (format nil "no opener for ~a" url))))

(defun link-at-point ()
  "The URL of the link the cursor is in, or NIL.

A link in a buffer is found by the editor itself: it is underlined, `g x' opens
it and so does a click with ⌘ held. The tables below are the terminal's."
  (%query "link-at" (point) 0))
(push "link-at-point" *hidden-commands*)

(defparameter *url-schemes* '("http://" "https://" "file://" "mailto:")
  "Prefixes that make a run of text worth clicking. The policy hook: add one and
that scheme becomes clickable too.")

(defparameter *url-breaks* '(#\Space #\Tab #\" #\' #\< #\> #\( #\) #\[ #\])
  "Characters a URL cannot contain, so one printed inside quotes or brackets
still ends where the eye says it does.")

(defun %url-at (line col)
  "The URL in LINE that column COL falls inside, or NIL.

A click on the space *after* a link is a click on nothing: without that check
the run scanned backwards from a delimiter is the link, and half the blank right
half of a terminal row would open the last URL on the line."
  (let ((n (length line)))
    (when (and (< -1 col n) (not (member (char line col) *url-breaks*)))
      (flet ((break-p (c) (member c *url-breaks*)))
        (let* ((beg (1+ (or (position-if #'break-p line :end col :from-end t) -1)))
               (end (or (position-if #'break-p line :start col) n))
               ;; Trailing punctuation belongs to the sentence, not to the URL.
               ;; A link at the end of a log line is followed by a period often
               ;; enough that keeping it would break every one of them.
               (url (string-right-trim ".,;:!?" (subseq line beg end))))
          (when (some (lambda (s) (and (<= (length s) (length url))
                                       (string-equal s url :end2 (length s))))
                      *url-schemes*)
            url))))))

(defun %terminal-click (line col &optional uri)
  "A click the child did not want, on the screen row LINE at column COL.

URI is the OSC 8 link the child hung on that cell, and it wins: `cargo' marks
its error codes and `ls --hyperlink' marks its filenames that way, so the text
you clicked is a word and the link behind it is nowhere on the screen. Only when
there is no such link does the row itself get read for one."
  (let ((url (or uri (%url-at line col))))
    (when url (browse-url url))))

;;; ---------------------------------------------------------------------------
;;; Editing the selection
;;;
;;; `region' answers a (BEG . END) of character offsets, or NIL when nothing is
;;; selected; `region-text' is the text between them.
;;;
;;; `replace-region' does the delete and the insert as *one* operation. Doing it
;;; as `delete-region' then `insert' would also work, but Lisp here runs
;;; alongside your typing rather than freezing the editor the way Emacs does, so
;;; a keystroke can land between two separate commands. One call cannot be
;;; interrupted; two can.

(defun surround-region (left right)
  "Wrap the selection in LEFT and RIGHT.

The generic one, and the shape `docs/reference.org' and the tutorial teach
`replace-region' with. Org's own emphasis keys do not go through it: emphasis
has to be trimmed to one line and taken back off again, which is
`%org-emphasize' below."
  (let ((r (region)))
    (if r
        (replace-region (car r) (cdr r)
                        (concatenate 'string left (region-text) right))
        (message "no selection"))))

(defun set-cursors (positions)
  "Put a cursor at each of POSITIONS, a list of offsets; the first is point.

Every key is then typed at all of them, until `<esc>' in Normal mode. NIL goes
back to one, where point is. `(cursors)' is the reader: the same list, one long
when there is only point."
  (%do "set-cursors" (format nil "~{~d~^ ~}" positions) 0 0))

(defun %org-emphasis-span (&optional word)
  "What emphasis should go around: (BEG . END), or NIL when there is nothing.

The selection when there is one — shrunk to what org will actually *render*,
which the raw selection frequently is not. Emphasis may not cross a line break
and does not render with whitespace against a marker, so Visual-Line, whose
region reaches the newline, used to put the closing marker on the *next line*,
and a Visual selection that caught the trailing space gave `* word *'. Both show
as literal asterisks. Shrinking rather than refusing: you pressed bold on a
line, and the line's text is what you meant by it.

With nothing selected and WORD, the run of non-whitespace point is in. `SPC m b'
is pressed in Normal, where by construction there is never a selection, so
without this the leader spelling could only ever answer `no selection'.

NIL when nothing is left of it, which is what selecting only whitespace is."
  (let ((r (region)))
    (when (or r word)
      (let* ((beg (if r (car r) (line-start)))
             (raw (if r (buffer-substring beg (cdr r)) (line-string)))
             ;; Only the first line of what was selected is a candidate at all.
             (text (subseq raw 0 (or (position #\Newline raw) (length raw))))
             (n (length text))
             ;; Point's offset into TEXT. `(- (point) (line-start))' rather than
             ;; `(column)', which is a screen column and counts a tab as several.
             (at (if r 0 (min (- (point) beg) n))))
        (flet ((blank (c) (member c '(#\Space #\Tab))))
          (let ((lo (if r
                        (or (position-if-not #'blank text) n)
                        (1+ (or (position-if #'blank text :end at :from-end t) -1))))
                (hi (if r
                        (1+ (or (position-if-not #'blank text :from-end t) -1))
                        (or (position-if #'blank text :start at) n))))
            (when (< lo hi)
              (cons (+ beg lo) (+ beg hi)))))))))

(defun %org-emphasize (mark &optional pair)
  "Put MARK around what is selected — or take it back off again.

Pressing bold on text that is already bold means *unbold it*: the alternative is
`**word**', which org renders as neither. The markers can be inside the span —
you selected `*word*' — or just outside it, which is what selecting or standing
in the `word' between them gives, and both count.

PAIR is what the typing chords pass, and it does two things. It opens an empty
pair when there is nothing to wrap, which is what makes `C-b' a key you press
*while typing* rather than after selecting: org's emphasis is a pair of
characters and the tedious part is always the closing one, which you type after
the word and then have to walk back over. `insert-at' puts both down in one edit
— one undo step, and no window for a keystroke to land between the two halves —
and point is then moved the one character inwards. It also reaches for no word:
mid-word, mid-sentence, the run you are standing in is not the one you meant.

PAIR is the org guard as well, and NIL outside org silently: `C-b' and `C-i' are
bound in the *insert* state rather than in org's keymap, because in Normal they
are already vim's page-up and jump-forward and org is not worth either. A state
binding is global, so this is what keeps them from putting a stray asterisk in a
`.rs' file. It costs nothing anywhere else — an unbound Ctrl chord in Insert
already does exactly nothing. `SPC m b' is in org's own keymap and needs no
guard, which is what lets `M-x org-bold' mean the same thing in a markdown
buffer."
  (unless (and pair (not (derived-mode-p 'org-mode)))
    (let ((visual (and (region) t))
          (span (%org-emphasis-span (not pair))))
      (cond
        (span
         (let* ((beg (car span))
                (end (cdr span))
                (text (buffer-substring beg end))
                (m (length mark)))
           (cond ((and (>= (length text) (* 2 m))
                       (string= mark text :end2 m)
                       (string= mark text :start2 (- (length text) m)))
                  (replace-region beg end (subseq text m (- (length text) m))))
                 ((and (string= mark (buffer-substring (- beg m) beg))
                       (string= mark (buffer-substring end (+ end m))))
                  (replace-region (- beg m) (+ end m) text))
                 (t
                  (replace-region beg end
                                  (concatenate 'string mark text mark))))
           ;; The selection it came from now covers text that has moved, and a
           ;; `d' pressed next would delete the wrong run. An operator leaves
           ;; Visual in vim, and this is one.
           (when visual (set-evil-state "normal"))))
        (pair
         (let ((at (point)))
           (insert-at at (concatenate 'string mark mark))
           (goto-char (+ at (length mark)))))
        (t (message "nothing to emphasise")))))
  nil)

;;; The three the leader spelling reaches, in whatever buffer you are in. With
;;; nothing selected they take the word point is in, which is the only thing
;;; `SPC m b' can mean: it is pressed in Normal, and Normal has no selection.
(defun org-bold () (%org-emphasize "*"))
(defun org-italic () (%org-emphasize "/"))
(defun org-code () (%org-emphasize "~"))

;;; ...and the three `C-b'/`C-i'/`C-~'-shaped ones, which are org's alone and
;;; open an empty pair instead of reaching for a word. Separate functions rather
;;; than a flag on the three above, because a key binding names a zero-argument
;;; function and both spellings have to be bindable.
(defun org-emphasis-bold () (%org-emphasize "*" t))
(defun org-emphasis-italic () (%org-emphasize "/" t))
(defun org-emphasis-code () (%org-emphasize "~" t))

;;; ---------------------------------------------------------------------------
;;; The rest of the runtime
;;;
;;; Everything below `library.lisp' in the shipped tree, loaded in one place so
;;; that a config need not name the files — which is what keeps a config written
;;; a year ago from missing the modes added since. A config that wants fewer can
;;; SETF the list before calling; one that wants its own file as well can PUSH
;;; onto the end of it.
;;;
;;; Order matters and each entry earns its place:
;;;
;;;   plugins/project.lisp
;;;                   wave 2 of the migration: the half of `crates/app/src/project.rs'
;;;                   that is policy. Where a project starts and what "build it"
;;;                   means there — `project-root', `project-dired',
;;;                   `project-compile', `project-test' — over two tables a config
;;;                   can PUSH a new kind of project onto. First, because it
;;;                   depends on nothing above `library.lisp' and the file finder
;;;                   it leaves in Rust depends on nothing here.
;;;
;;;   gui.lisp        the Lisp face of `crates/gui': `block', `text', `run',
;;;                   `image' and `rect' build a page, `scene-set' installs it on
;;;                   the live buffer, and a `:tag' makes a node clickable. Rust
;;;                   lays it out, wraps its text in a real font and routes a
;;;                   click back; *what* is on the page is entirely Lisp's. Then
;;;                   the widgets, `ui-button', `ui-tabs', `ui-list' and the rest,
;;;                   which a page of an application is made of. First
;;;                   because a mode that renders a document — `org-frozen-mode'
;;;                   — is a builder written on top of it. It takes the name
;;;                   `block' back from Common Lisp, which is the one symbol the
;;;                   runtime shadows; the file says why.
;;;
;;;   rpc.lisp        JSON-RPC over a child's stdin and stdout, knowing nothing
;;;                   about language servers.
;;;   lsp.lisp        the whole client written on top of it: the handshake,
;;;                   document synchronisation, go-to-definition, completion and
;;;                   diagnostics, all in Lisp. Rust owns the pipe, the framing
;;;                   and the process, and nothing else. Two servers ship —
;;;                   `pylsp' and `clangd' — and a third is one line in your
;;;                   init: `(lsp-register-server 'rust-mode "rust-analyzer")'.
;;;
;;;   xref.lisp       a list of places in an ordinary buffer: rows are
;;;                   `PATH:LINE:TEXT', `RET' opens one and `r' replaces across
;;;                   them. `xref-show' is what `lsp.lisp', the agenda and
;;;                   project search hand their results to.
;;;   which-key.lisp  what continues the prefix you just pressed, in the status
;;;                   line — and the same table read the other way round, as the
;;;                   docstring and key `M-x' now shows beside a command.
;;;   show-paren.lisp the matching delimiter, lit.
;;;   avy.lisp        `SPC j c': type a character, every one on screen grows a
;;;                   label, press the label. `display' overlays plus the
;;;                   `grab-key' verb, which hands it the next keystroke.
;;;   transient.lisp  commands that are menus of their own arguments, as data:
;;;                   `define-transient', and what is kept of what you switch on.
;;;                   Before magit, which is made of them.
;;;   magit.lisp      what magit's commands are written with — `magit-run', the
;;;                   thing at the cursor, the prompts — its keymap, and the modes
;;;                   of a commit message and a rebase's list. Pages, staging and
;;;                   the question before anything that loses work are Rust.
;;;   magit-commands.lisp
;;;                   the commands, all of them, in Magit's own panels.
;;;   git-gutter.lisp what to do with the bars beside changed lines: `]c'/`[c'
;;;                   between them, and stage, revert or preview the one under
;;;                   the cursor (`SPC g a', `r', `p'), and `SPC g b' for blame
;;;                   after the line. Finding and drawing them is Rust.
;;;   dired.lisp      what a directory looks like: icons, columns, sizes and dates
;;;                   in words, git, order, headings, filters, and each of them a
;;;                   knob. `%draw-page' puts it on screen; the files, the marks
;;;                   and the verbs are `crates/app/src/dired.rs', which asks for
;;;                   a page whenever there is something new to show. Nothing
;;;                   here waits on another module.
;;;   tabs.lisp       what each kind of page is called in the tabs along the top of a
;;;                   frame, with its icon, and the keys that go between them. After
;;;                   `which-key.lisp', which describes those, and for no other
;;;                   reason: a mode is named here and need not be there yet.
;;;   pdf.lisp        PDFs as pages: mutool draws one fitted to the window and
;;;                   a scene shows it. `j'/`k' scroll and turn the page, `/'
;;;                   searches, `m' inverts. After `gui.lisp', which it is
;;;                   written on.
;;;   video.lisp      films: what `p', `h'/`l' and `j'/`k' do to one in a window,
;;;                   and `SPC v' to one in a document.
;;;                   It asks with one verb and the player is Rust's. Nothing
;;;                   here waits on another module.
;;;   lisp-mode.lisp  one scanner for the shape of Lisp text, and the motion,
;;;                   kill, slurp/barf and indentation commands built on it.
;;;   repl.lisp       `C-c C-e' and friends, evaluating in *this* image and
;;;                   writing form and value into a transcript buffer.
;;;   parinfer.lisp   the inverse of that indenter — the indentation says where
;;;                   the closing parentheses go — on the same scanner.
;;;   org-latex.lisp  `$x^2$' as an image, on two primitives and an overlay.
;;;                   Before `org-modern.lisp', which calls its
;;;                   `org-latex-preview-new' from the org-mode body.
;;;   org-modern.lisp `display' overlays: heading stars become bullets, `[X]'
;;;                   becomes a tick, and `*bold*' shows its asterisks only
;;;                   while the cursor is in it. After `lsp.lisp' so it finds the
;;;                   `after-change-hook' that file installs.
;;;   org-document.lisp
;;;                   an org file drawn as the document it is, while it is being
;;;                   written: title, boxes, figures over captions, aligned
;;;                   tables, references as what they refer to, and none of the
;;;                   lines that say so. After `org-modern.lisp', which draws the
;;;                   words themselves and whose mode body turns it on.
;;;   org-fold.lisp   code folding's policy half: what an org subtree *is*, and
;;;                   the `z a' / `z M' / `z R' commands over the one thing Rust
;;;                   owns — an overlay carrying `fold' makes the lines after its
;;;                   first stop occupying rows. `*fold-subtree-functions*' is
;;;                   where another mode joins in.
;;;   org-structure.lisp
;;;                   the keys that edit the outline rather than the text in it:
;;;                   `M-RET' for another heading or item, `M-left'/`M-right' to
;;;                   promote and demote, `C-c C-t' for the TODO cycle, `C-c C-c'
;;;                   for a checkbox, `S-TAB' for the whole buffer.
;;;   org-table.lisp  a table laid out on every edit, and TAB / S-TAB / RET
;;;                   walking its cells. After both files above because its
;;;                   keys hand off to `org-cycle', `org-global-cycle' and
;;;                   `org-open-at-point' outside a table.
;;;   org-writing.lisp
;;;                   `/' for something to put in, `@' for something to refer to,
;;;                   captions, comments. After `lsp.lisp', whose popup those are
;;;                   in, and after everything that draws what they insert.
;;;   org-agenda.lisp `org-todo-list' (`SPC m g') and `org-agenda-tags'
;;;                   (`SPC m G'): every unfinished headline, as a scanner over
;;;                   `xref-show'. Reads `*org-todo-keywords*' from
;;;                   `org-modern.lisp'.
;;;   org-frozen.lisp org as a *printed page*: `org-frozen-mode', which derives
;;;                   from `org-mode' and is read-only for real. Drawers,
;;;                   `#+keyword:' lines and block delimiters stop occupying
;;;                   rows; `#+TITLE:' is typeset as a title; a `#+begin_src'
;;;                   body gets a band, a gutter and *its own language's*
;;;                   highlighting; a table is drawn with aligned columns under a
;;;                   rule. `SPC m z' toggles it either way. After
;;;                   `org-fold.lisp' because it rebinds TAB over that file's
;;;                   `org-cycle', and before `math.lisp' because a curriculum is
;;;                   what it was built to display.
;;;   org-export.lisp `SPC m X': this org buffer as LaTeX in `*org-latex*',
;;;                   one line at a time. Its `ponytail:' says what it skips.
;;;   notebook.lisp   `.ipynb' as cells you edit as text, outputs under them, and
;;;                   kernels on a Jupyter server — local, a URL, or over ssh
;;;                   (`SPC m k'). `jupyter_bridge.py' is the child that speaks
;;;                   HTTP and the kernel websocket; `set-codec' is what makes
;;;                   `:w' write the notebook's JSON rather than the buffer.
;;;                   Markdown cells are org, drawn and typeset as org. After
;;;                   `rpc.lisp', which it talks to that child through, and
;;;                   after the org files, whose `*org-hosts*' it joins.
;;;   video-inline.lisp
;;;                   the films an org file or a notebook asks for, drawn among
;;;                   its text. After `video.lisp', whose commands act on them,
;;;                   and the org files and `notebook.lisp', whose hooks and
;;;                   `*org-hosts*' it reads.
;;;   mathsync.lisp   photographs dropped in `~/Public/MathSync' become org
;;;                   LaTeX (`SPC n m'): the directory is the queue, and
;;;                   `mathsync_transcribe.py' asks a vision model. After
;;;                   `org-modern.lisp' for its `*org-mode-functions*' hook.
;;;                   On in notebooks too, whose markdown cells are org.
;;;   math.lisp       a whole maths curriculum as one org file — units, problems,
;;;                   and a place for your answer, all of it ordinary org with
;;;                   `#+ZEMACS_*' properties on the headings. The format is
;;;                   specified in `docs/curriculum.org'.
;;;   ai.lisp         coding agents — Claude Code, Codex, Cursor, opencode — as
;;;                   ordinary buffers, on the terminal the editor already has.
;;;                   `C-a' is the menu. The harness list is *data* in that file,
;;;                   so a fifth tool is one line and no Rust.
;;;   claude.lisp     `SPC a c' — edit source, the running editor or your
;;;                   config with Claude. The model is a child process
;;;                   (`claude_agent.py', over Anthropic's `ant' command)
;;;                   spoken to over `rpc.lisp'. This module
;;;                   handles source edits, live eval, config reload, approval
;;;                   and display, and `⌘⏎', the conversation as a floating
;;;                   window; and `ai-reformat'. After `ai.lisp', whose `SPC a'
;;;                   group it adds to, and `org-structure.lisp', whose `M-<ret>' it wraps.
;;;   tutor.lisp      `SPC h t' — the tutorial, as a buffer that marks your
;;;                   homework rather than a page of prose that trusts you.
;;;                   After `repl.lisp' (`%eval-source') and `ai.lisp'
;;;                   (`executable-find').
;;;   math-code.lisp  the other half of a `programming' problem: its
;;;                   `#+begin_src python' block tangled to a file beside the
;;;                   curriculum, a venv built for it in the background, a window
;;;                   beside the question and one key that runs it in a terminal.
;;;                   Last, because it reads the schema from `math.lisp' and
;;;                   `executable-find' from `ai.lisp'.
;;;   math-written.lisp
;;;                   the other half of a `written' problem: a photograph of your
;;;                   handwriting, dropped in `~/Public/MathSync' by a phone,
;;;                   transcribed into org with LaTeX by a vision model and
;;;                   written into the Response of the problem point is inside.
;;;   leetcode.lisp   `SPC L' — problems from a LeetCode server of your own as
;;;                   Python, C and C++ files, each with its statement on a page
;;;                   beside it; `C-c C-c' tests, `C-c C-s' submits.
;;;                   `leetcode_bridge.py' is the child that speaks HTTP and holds
;;;                   the token. After `org-frozen.lisp', whose page measures and
;;;                   code listing it uses, `rpc.lisp', and `math-code.lisp' for its
;;;                   hook. It joins `ide.lisp''s `*c-mode-functions*' from above.
;;;   ide.lisp        what makes Python and C++ buffers an IDE's: reformat, fixes,
;;;                   signatures, run and test, and the project's own line length.
;;;                   After `lsp.lisp', which it asks, and `math-code.lisp' for
;;;                   `*python-mode-functions*'.
;;;   debug.lisp      `SPC d' — a debugger for Python, C and C++: breakpoints, the
;;;                   stack and the variables beside the code, a console.
;;;                   `dap_bridge.py' is the child that speaks the Debug Adapter
;;;                   Protocol to debugpy or lldb-dap. After `ide.lisp', whose
;;;                   interpreter and compiler it uses, and `rpc.lisp'.

(defparameter *runtime-modules*
  '("plugins/project.lisp"
    "gui.lisp" "rpc.lisp" "lsp.lisp"
    ;; Above `lsp.lisp' would be tidier and is wrong: `xref-show' is called from
    ;; there and `xref.lisp' calls nothing back, so the only ordering that
    ;; matters is that both are loaded before a key is pressed.
    "modes/xref.lisp"
    "modes/which-key.lisp" "modes/show-paren.lisp" "modes/avy.lisp"
    "modes/transient.lisp" "modes/magit.lisp" "modes/magit-commands.lisp"
    "modes/git-gutter.lisp" "modes/dired.lisp" "modes/tabs.lisp" "modes/pdf.lisp"
    "modes/video.lisp"
    "modes/lisp-mode.lisp" "modes/repl.lisp" "modes/parinfer.lisp"
    "modes/org-latex.lisp" "modes/org-modern.lisp" "modes/org-document.lisp"
    "modes/org-fold.lisp"
    ;; ...and `org-table.lisp' after both of them, because its three keys are
    ;; dispatchers that hand TAB, S-TAB and RET on to `org-cycle',
    ;; `org-global-cycle' and `org-open-at-point' when point is not in a table.
    ;; Loading it first would leave the bindings it displaces displaced.
    "modes/org-structure.lisp" "modes/org-table.lisp"
    ;; What inserts, over what draws and what makes headings.
    "modes/org-writing.lisp"
    ;; ...and the agenda after the table, because it is a scanner over
    ;; `xref-show' and reads `*org-todo-keywords*' out of `org-modern.lisp'.
    "modes/org-agenda.lisp" "modes/org-frozen.lisp" "modes/org-export.lisp"
    ;; After every org file: a notebook's markdown cells are org, drawn by
    ;; `org-modern.lisp' and typeset by `org-latex.lisp''s `*org-hosts*'.
    "modes/notebook.lisp"
    ;; After both, whose buffers it draws in and whose hooks it joins.
    "modes/video-inline.lisp"
    ;; After `org-modern.lisp', which is where `*org-mode-functions*' is
    ;; declared and therefore where the hook this adds itself to has to exist.
    "modes/mathsync.lisp"
    "modes/math.lisp" "modes/ai.lisp" "modes/claude.lisp" "modes/tutor.lisp"
    "modes/math-code.lisp" "modes/math-written.lisp"
    ;; After `math-code.lisp', whose `*python-mode-functions*' it joins.
    "modes/leetcode.lisp" "modes/ide.lisp"
    ;; After `ide.lisp', whose interpreter and compiler it runs programs with.
    "modes/debug.lisp")
  "The shipped runtime, in load order. `modes/modes.lisp' is not here: it comes
up at the top of this file, because everything in it is needed before anything
else can be declared.")

(defun load-runtime-modules ()
  "LOAD every file in `*runtime-modules*'.

One `handler-case' per file rather than one around the lot, which is the whole
difference this function makes: a mode that fails to read used to take every
mode after it down with it, and the status line said only the first one's name.
Now the failure is named and the rest still load."
  (dolist (name *runtime-modules*)
    (let ((path (runtime-file name)))
      (when path
        (handler-case (load path :verbose nil :print nil)
          (error (e) (message (format nil "~a: not loaded — ~a" name e))))))))
