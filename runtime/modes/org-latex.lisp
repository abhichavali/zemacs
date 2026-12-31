;;;; org-latex — `$x^2$' drawn rather than spelled.
;;;;
;;;; Rust contributes three things it alone can do. `latex-fragments' scans the
;;;; buffer for `$...$', `\[...\]' and `\begin{env}...\end{env}'. `latex-overlay'
;;;; typesets one of them into an overlay: at once when it has been typeset before,
;;;; and otherwise on a thread of its own, a screenful in one run of LaTeX, so that
;;;; nothing here ever waits. `latex-preamble' says what the document's own macros
;;;; are. The policy is all below: which fragments, how large, when to show the
;;;; source instead, and what to do about one that LaTeX refuses.
;;;;
;;;; An overlay is a range that moves with the text plus a property list. The ones
;;;; made here are marked `:latex', so that a new pass replaces its own overlays and
;;;; leaves anybody else's alone, and carry what they were typeset from:
;;;;
;;;;   :source    the text LaTeX was given
;;;;   :size      the size, as a multiple of the body text's
;;;;   :counter   the equation number before it, for one that is numbered
;;;;
;;;; Loaded before `org-modern.lisp', whose `org-mode' body calls
;;;; `org-latex-preview-new' so that a file arrives typeset.

(in-package :zemacs)

;;; ---------------------------------------------------------------------------
;;; Org prose in a buffer that is not org
;;;
;;; A notebook's markdown cells are written in org, and the rest of its buffer is
;;; Python. Everything that makes org prose look like org — typesetting LaTeX as
;;; you leave a line, revealing markup under the cursor — is gated on being in
;;; `org-mode', and a notebook is not. So a mode can *host* org: it names a
;;; function answering where its prose is, and those gates open for it, with
;;; LaTeX found only inside that prose. A `$' in Python code stays a dollar sign.
;;;
;;; Declared here because this is the first org file loaded, and `org-modern.lisp'
;;; asks the same question for its reveal.

(defvar *org-hosts* nil
  "(MODE . RANGES) per mode whose buffers hold org prose in places. RANGES is a
function of no arguments answering (BEG . END) for each stretch of org in the
live buffer. `notebook.lisp' adds its markdown cells.")

(defun %org-host ()
  "The live buffer's `*org-hosts*' entry, or NIL — always NIL in org itself.
One `major-mode' query however many hosts there are, because this runs on every
keystroke of every buffer."
  (when *org-hosts*
    (let ((mode (major-mode)))
      (and (not (derived-mode-p 'org-mode mode))
           (find-if (lambda (h) (derived-mode-p (car h) mode)) *org-hosts*)))))

(defun %org-here-p ()
  "True in an org buffer, or in one hosting org prose."
  (or (derived-mode-p 'org-mode) (%org-host)))

(defun %org-latex-fragments ()
  "`latex-fragments', less any outside a host's org prose."
  (let ((host (%org-host)))
    (if (null host)
        (latex-fragments)
        (let ((prose (funcall (cdr host))))
          (remove-if-not (lambda (f)
                           (some (lambda (r) (and (<= (car r) (first f)) (<= (second f) (cdr r))))
                                 prose))
                         (latex-fragments))))))

;;; ---------------------------------------------------------------------------
;;; What is on, and what LaTeX has said no to

(defvar *org-latex-auto* t
  "Whether org buffers typeset their fragments by themselves.

Turned off when there is no `latex' on this machine to do it, and back on by
asking by hand, since that is how you say you have installed one. An equation
LaTeX refuses never touches this: see `*org-latex-failed*'.")

(defvar *org-latex-failed* nil
  "Fragment sources LaTeX has already turned down.

A fragment that will not compile shows its source, which is the right thing to
show for it, and is not tried again until it is a different string. Keyed on the
text and not on where it is, so correcting the typo is all it takes.

Forgotten by `org-latex-preview': asking by hand is how you say you have fixed
it, and that has to include fixing it by installing a package.")

(defparameter *org-latex-display-scale* 1.25
  "How much larger a display fragment is set than an inline one.

`$x^2$' is a word in a sentence and has to be the size of the words either side
of it. `\\[ … \\]' has a line of its own, it is what the paragraph is *about*, and
it is set larger for that reason, as a heading is.

1 makes them the same size again.")

(defvar *org-latex-live* t
  "Whether a display equation is drawn under its source while you write it.")

(defun %org-latex-heading-scales ()
  "org-modern's type size per heading level, or NIL when it is not loaded.

Read through the symbol rather than named directly, because this file loads
*before* `org-modern.lisp', and a config that switched org-modern off must leave
equations working rather than unbound."
  (and (boundp '*org-modern-heading-scale*)
       (symbol-value '*org-modern-heading-scale*)))

(defvar *org-title-scale* 1.75
  "The type size of a document's `#+title:', as a multiple of the body's.")

(defun %org-latex-scale (text at display)
  "The size to set the fragment at offset AT in TEXT, as a multiple of the body.

Two independent factors and they multiply: where it is, because a fragment in a
heading or in the title is a part of it and has to be its size; and what it is,
display or inline.

TEXT is the whole buffer, passed in rather than read here: this is called once
per fragment being drawn and `buffer-string' is a copy of the document."
  (* (let* ((limit (length text))
            (from (min at limit))
            ;; The start of AT's line, a character at a time. Not `position
            ;; :from-end', which in ECL walks forward from the top of TEXT: once
            ;; per fragment, that was seconds to open a long file full of them.
            (bol (loop with i = from
                       while (and (plusp i) (char/= (char text (1- i)) #\Newline))
                       do (decf i)
                       finally (return i)))
            (after (or (position #\* text :start bol :test #'char/=) limit))
            (stars (- after bol)))
       ;; A heading is stars *then a space*: `**bold**' at the start of a line is
       ;; not a level-2 heading, and sizing it as one would blow up every
       ;; equation in a paragraph that happens to open with emphasis.
       (cond ((and (plusp stars) (< after limit) (char= (char text after) #\Space))
              (or (nth (1- stars) (%org-latex-heading-scales)) 1))
             ((and (<= (+ bol 8) limit) (string-equal "#+title:" text :start2 bol :end2 (+ bol 8)))
              *org-title-scale*)
             (t 1)))
     (if display *org-latex-display-scale* 1)))

;;; ---------------------------------------------------------------------------
;;; Equation numbers
;;;
;;; LaTeX sets one fragment at a time and would call every one of them (1). So a
;;; numbered one is told what the counter was before it, out of `org-parse',
;;; which has counted them; and since that number is part of what LaTeX is given,
;;; an equation put in at the front is a new source for every one behind it.

(defun %org-latex-counters ()
  "What the equation counter is before each numbered fragment of this buffer, as
an EQL table on where the fragment starts."
  (let ((table (make-hash-table)))
    (when (derived-mode-p 'org-mode)
      (dolist (item (first (org-parse)))
        (when (eq (first item) :equation)
          (setf (gethash (second item) table) (fourth item)))))
    table))

(defun %org-latex-source (source counter)
  "SOURCE as LaTeX is given it, numbered from COUNTER."
  (if (and counter (plusp counter))
      (format nil "\\setcounter{equation}{~d}~a" counter source)
      source))

;;; ---------------------------------------------------------------------------
;;; Putting one up

(defun org-latex-previews (beg end)
  "Handles of the preview overlays this file made, overlapping BEG..END."
  (remove-if-not (lambda (o) (overlay-get o :latex))
                 (mapcar #'first (overlays-in beg end))))

(defun org-latex-preview-clear ()
  "Take the previews off, showing the LaTeX source again."
  (let ((ovs (org-latex-previews (point-min) (point-max))))
    (mapc #'delete-overlay ovs)
    ;; ...and disarm the automatic pass, or it undoes this on your next
    ;; keystroke. Both flags below mean "something is owed a render", and you
    ;; press this from precisely where one of them is set — inside the equation
    ;; you walked into, or on the line you were just typing on.
    (setf *org-latex-edited-line* nil
          *org-latex-revealed* nil
          *org-latex-open* nil)
    (message (format nil "~d preview~:p cleared" (length ovs)))))

(defun %org-latex-send (ov &optional urgent)
  "Have OV's `:source' typeset at its `:size'. What it shows now stays up until
then, and nothing happens at all if that is what it shows. URGENT goes before
whatever else is waiting."
  (latex-overlay ov
                 (%org-latex-source (overlay-get ov :source) (overlay-get ov :counter))
                 (or (overlay-get ov :size) 1)
                 urgent))

(defun %org-latex-draw (fbeg fend &optional (scale 1) counter)
  "Hang an overlay on the fragment between FBEG and FEND and have it typeset.
Answers the overlay, or NIL for a source LaTeX has refused before, which is not
asked again — see `*org-latex-failed*'.

SCALE is a multiple of the body text — see `%org-latex-scale'. It reaches the
renderer as a resolution rather than as a transform on the bitmap, so a heading's
equation is *typeset* large instead of being a small one scaled up."
  (let ((source (buffer-substring fbeg fend)))
    (unless (member source *org-latex-failed* :test #'string=)
      (let ((ov (make-overlay fbeg fend)))
        (when ov
          (overlay-put ov :latex t)
          (overlay-put ov :source source)
          (overlay-put ov :size scale)
          (overlay-put ov :counter counter)
          (%org-latex-send ov))
        ov))))

(defun latex-overlay-failed (ov why)
  "The editor's answer to `latex-overlay' when there is no image to show. WHY is
what LaTeX said, or that there is no LaTeX.

An equation being written keeps the last image it had: it is wrong at every other
keystroke, and a preview that comes and goes is worse than one that is a word
behind."
  (let ((source (overlay-get ov :source)))
    (cond
      ((null source))
      ((eql ov *org-latex-open*)
       (overlay-put ov :why why))
      (t
       (pushnew source *org-latex-failed* :test #'string=)
       (delete-overlay ov)
       (if (search "not found — install" why)
           (when *org-latex-auto*
             (setf *org-latex-auto* nil)
             (message (format nil "latex: ~a — equations stay as text" why)))
           (message (format nil "latex: ~a" why))))))
  nil)

(defun %org-latex-order (fragments)
  "FRAGMENTS, the ones on screen first: what is typeset in that order is what you
are looking at before what you are not."
  (destructuring-bind (&optional (top 0) (end 0)) (window-text)
    (stable-sort (copy-list fragments) #'<
                 :key (lambda (f) (if (and (< (first f) end) (> (second f) top)) 0 1)))))

(defun %org-latex-render (beg end)
  "Preview every fragment between BEG and END, answering how many were sent."
  (let ((done 0) (text nil) (counters nil))
    (dolist (f (%org-latex-order (%org-latex-fragments)) done)
      (destructuring-bind (fbeg fend display) f
        (when (and (< fbeg end) (> fend beg))
          (unless text
            (setf text (buffer-string) counters (%org-latex-counters))
            (%org-latex-macros))
          (when (%org-latex-draw fbeg fend (%org-latex-scale text fbeg display)
                                 (gethash fbeg counters))
            (incf done)))))))

(defun %org-latex-macros ()
  "Tell the typesetter what the document's own `#+latex_header:' lines define."
  (latex-preamble
   (with-output-to-string (out)
     (when (derived-mode-p 'org-mode)
       (dolist (item (first (org-parse)))
         (when (and (eq (first item) :setting)
                    (member (fourth item) '("latex_header" "latex_header_extra") :test #'string=))
           (write-line (fifth item) out)))))))

(defun %org-latex-fragment-at-point ()
  "(BEG . END) of the fragment point is inside, or NIL.

Both delimiters count as inside. Point on the closing `$' of `$x^2$' is in that
equation to anyone who just typed it, and a rule that said otherwise would make
`C-c r' silently do the whole buffer from the one position you are most likely
to press it from."
  (let ((f (%org-latex-fragment-here)))
    (and f (cons (first f) (second f)))))

(defun %org-latex-fragment-here ()
  "The (BEG END DISPLAY) point is inside, or NIL."
  (let ((p (point)))
    (find-if (lambda (f) (and (<= (first f) p) (<= p (second f)))) (%org-latex-fragments))))

(defun org-latex-preview ()
  "Show LaTeX fragments as images: the selection's, the one point is inside, or
— failing both — the whole buffer's.

Fragments already previewed are re-done, so this doubles as `refresh' at
whichever of the three scopes it picked, and forgets every refusal: the typo you
just corrected and the TeX you just installed are both `try these again'."
  (let* ((r (or (region) (%org-latex-fragment-at-point)))
         (beg (if r (car r) (point-min)))
         (end (if r (cdr r) (point-max))))
    (setf *org-latex-failed* nil
          *org-latex-auto* t
          *org-latex-open* nil)
    (mapc #'delete-overlay (org-latex-previews beg end))
    (message (format nil "~d fragment~:p previewed" (%org-latex-render beg end)))))

;;; ---------------------------------------------------------------------------
;;; ...and previewing without being asked
;;;
;;; Two triggers:
;;;
;;;   entering org-mode   — the buffer arrives already typeset. `org-modern.lisp'
;;;                         is where that call lives, because its `org-mode' body
;;;                         is the last one declared and so the one that runs.
;;;   leaving the line    — you finish editing `$\alpha$', move off the line, and
;;;   you were editing      it becomes an image. Rendering an inline one *while*
;;;                         you type would flicker it in and out under the cursor.
;;;
;;; `after-change-hook' only records that something changed and which line it was,
;;; and `point-moved-hook' does the work once the two disagree. Typing prose
;;; therefore costs a comparison per keystroke.

(defvar *org-latex-edited-line* nil
  "The line an edit last touched, or NIL when nothing is waiting to be typeset.")

(defvar *org-latex-revealed* nil
  "(BEG . END) of the fragment point walked into, or NIL.

Not a duplicate of the line above. `$a$ and $b$' is two equations on one line, so
stepping off the first onto the word between them leaves the line unchanged.

Cleared by an edit rather than adjusted by one: typing inside a revealed fragment
moves its end, and a stale end would make point look as though it had walked out.
The line flag owns that case.")

(defvar *org-latex-open* nil
  "The overlay of the display equation point is in, drawn under its source.")

(defun %org-latex-previewed-ranges ()
  "(BEG . END) of every preview overlay in the buffer, in one query.

`overlays-in' already answers (ID BEG END), so asking once for the whole buffer
and matching in the image costs one round trip; asking per fragment — which is
what `org-latex-previews' does — would cost one per equation on a hook."
  (let ((out nil))
    (dolist (o (overlays-in (point-min) (point-max)) (nreverse out))
      (when (overlay-get (first o) :latex)
        (push (cons (second o) (third o)) out)))))

(defun %org-latex-undrawn (fragments have)
  "Those of FRAGMENTS that nothing in HAVE, a list of (BEG . END), touches.

Overlap and not containment: an overlay shifts with the text around it, so a
fragment whose source has grown by a character is still the same equation. Both
lists are in the order of the text, so this is one walk down the two of them."
  (loop with ranges = (sort (copy-list have) #'< :key #'car)
        for f in fragments
        do (loop while (and ranges (<= (cdar ranges) (first f))) do (pop ranges))
        unless (and ranges (< (caar ranges) (second f)))
          collect f))

(defun org-latex-preview-new ()
  "Typeset the fragments that have no preview yet, quietly.

Two queries for the whole pass — the fragments and the overlays — and then a
render only for what is genuinely new, which is what makes this cheap enough to
hang off a hook."
  (when (and *org-latex-auto* (%org-here-p))
    (let ((new (%org-latex-undrawn (%org-latex-fragments) (%org-latex-previewed-ranges)))
          (at (point))
          ;; Fetched on the first fragment that needs drawing. The overwhelmingly
          ;; common answer is that everything is drawn, so the copy has to stay
          ;; off that path.
          (text nil) (counters nil))
      (dolist (f (%org-latex-order new))
        (destructuring-bind (fbeg fend display) f
          (cond
            ;; The one point is inside. A display equation is drawn under itself;
            ;; an inline one is left alone, since you are still typing in it and
            ;; `$\alph' is an error. Arm the walk flag on it, or nothing is left
            ;; saying that it is owed a render.
            ((and (<= fbeg at) (<= at fend))
             (unless (and display (%org-latex-open-here f))
               (setf *org-latex-revealed* (cons fbeg fend))))
            (t
             (unless text
               (setf text (buffer-string) counters (%org-latex-counters))
               (%org-latex-macros))
             (%org-latex-draw fbeg fend (%org-latex-scale text fbeg display)
                              (gethash fbeg counters))))))))
  nil)

(defun org-latex-note-change ()
  "Remember that this line now wants typesetting, and typeset the equation being
written. On `after-change-hook', so for everything but an open equation it must
stay this cheap: one reader and one SETF, no scan."
  (when (%org-here-p)
    (setf *org-latex-edited-line* (line-number)
          ;; ...and the walk flag goes, because its offsets have just moved. See
          ;; `*org-latex-revealed*'.
          *org-latex-revealed* nil)
    (cond (*org-latex-open* (%org-latex-retype))
          ;; One that has just been started is under its source from its first
          ;; letter, and not only once it has been left and come back to.
          ((and *org-latex-live* *org-latex-auto* (%org-latex-may-be-display-p))
           (let ((f (%org-latex-fragment-here)))
             (when (and f (third f)) (%org-latex-open-here f)))))))

(defun %org-latex-may-be-display-p ()
  "Whether something above point, in its paragraph, opens a display equation. A look
at a line or two, to stay out of the way of typing words."
  (loop for n downfrom (line-number) to (max 1 (- (line-number) 40))
        for line = (line-string n)
        do (cond ((or (search "\\[" line) (search "$$" line) (search "\\begin{" line)) (return t))
                 ((string= (string-trim " " line) "") (return nil)))))

;;; ---------------------------------------------------------------------------
;;; An equation while it is being written
;;;
;;; An overlay with an image *substitutes* for the characters under it, so a
;;; letter typed inside a preview would land in the buffer and never appear. Point
;;; going in therefore shows the source: of an inline fragment, by taking the
;;; preview away; and of a display one by moving the picture *under* it, where it
;;; goes on being the equation as it now stands, a few hundredths of a second
;;; behind the keys.

(defun %org-latex-open-here (f)
  "Show the display fragment F, (BEG END DISPLAY), as its source with the picture
under it. NIL when that is turned off."
  (when (and *org-latex-live* *org-latex-auto*)
    (let ((ov (or (first (org-latex-previews (first f) (second f)))
                  (make-overlay (first f) (second f)))))
      (when ov
        (setf *org-latex-open* ov
              *org-latex-revealed* nil)
        (overlay-put ov :latex t)
        ;; The picture's place first: a fold would hide all but the first line of
        ;; the source, and what is typeset next must not put one back.
        (overlay-put ov 'image-place 'under)
        (overlay-put ov 'fold nil)
        (overlay-put ov 'align nil)
        (unless (overlay-get ov :source)
          (overlay-put ov :source (buffer-substring (first f) (second f)))
          (overlay-put ov :size (%org-latex-scale (buffer-string) (first f) t))
          (overlay-put ov :counter (gethash (first f) (%org-latex-counters))))
        (%org-latex-send ov t)
        ov))))

(defun %org-latex-retype ()
  "Typeset the open equation as it now reads."
  (let* ((ov *org-latex-open*)
         (at (overlay-position ov))
         (source (and at (buffer-substring (car at) (cdr at)))))
    (cond
      ((null at) (setf *org-latex-open* nil))
      ((equal source (overlay-get ov :source)))
      (t (overlay-put ov :source source)
         (overlay-put ov :why nil)
         (%org-latex-send ov t)))))

(defun %org-latex-close ()
  "Put the open equation's picture back in place of its source."
  (let* ((ov (shiftf *org-latex-open* nil))
         (at (and ov (overlay-position ov))))
    (when at
      (let ((f (find-if (lambda (f) (and (< (first f) (cdr at)) (> (second f) (car at))))
                        (%org-latex-fragments)))
            (why (overlay-get ov :why)))
        (cond
          ;; It is still that one equation, and LaTeX took it.
          ((and f (= (first f) (car at)) (= (second f) (cdr at)) (null why))
           (overlay-put ov 'image-place nil)
           ;; The image it has is right already, and typesetting would see that and
           ;; do nothing. What was undone to show the source is done again by
           ;; hanging it afresh.
           (overlay-put ov 'image nil)
           (%org-latex-send ov t))
          ;; Its delimiters went, or it is one LaTeX refuses.
          (t (when (and why f) (pushnew (overlay-get ov :source) *org-latex-failed* :test #'string=))
             (when why (message (format nil "latex: ~a" why)))
             (delete-overlay ov)))))))

(defun org-latex-reveal-at-point ()
  "Show the source of the fragment point has moved into.

Inside **or against either edge**: `overlays-in' does not count touching at a
boundary as overlapping, and the boundaries are where you type. Records where an
inline one was on the way past, which is how its image comes back."
  (let ((ovs (remove-if-not (lambda (o) (overlay-get (first o) :latex))
                            (overlays-in (max 0 (1- (point))) (1+ (point))))))
    (when ovs
      (let ((f (and *org-latex-live*
                    (find (%org-latex-fragment-here) (mapcar #'cdr ovs)
                          :test (lambda (f o)
                                  (and (third f) (< (first f) (second o)) (> (second f) (first o))))))))
        (if f
            (unless (member *org-latex-open* ovs :key #'first)
              (%org-latex-open-here (%org-latex-fragment-here)))
            (progn
              (mapc (lambda (o) (delete-overlay (first o))) ovs)
              (setf *org-latex-revealed*
                    (cons (reduce #'min ovs :key #'second)
                          (reduce #'max ovs :key #'third)))))))))

(defun %org-latex-walked-off-p ()
  "True when point has left the fragment `org-latex-reveal-at-point' opened."
  (let ((r *org-latex-revealed*))
    (and r (let ((p (point))) (or (< p (car r)) (> p (cdr r)))))))

(defun %org-latex-left-open-p ()
  "True when point is outside the equation that is open."
  (let ((at (and *org-latex-open* (overlay-position *org-latex-open*))))
    (and *org-latex-open*
         (or (null at) (< (point) (car at)) (> (point) (cdr at))))))

(defun org-latex-maybe-preview ()
  "Typeset the fragments on the line point has left, and show the source of the
one it has arrived in. On `point-moved-hook'.

The reveal runs *after* the render, and the order is the whole of the
two-equation case: revealing first would mark the line point just arrived on as
the dirty one, and the equation point just *left* would then never be drawn."
  (when (%org-latex-left-open-p) (%org-latex-close))
  (when (or (and *org-latex-edited-line*
                 (/= *org-latex-edited-line* (line-number)))
            (%org-latex-walked-off-p))
    (setf *org-latex-edited-line* nil
          *org-latex-revealed* nil)
    (org-latex-preview-new))
  (when (%org-here-p)
    (org-latex-reveal-at-point))
  nil)

(add-hook '*after-change-functions* 'org-latex-note-change)
(add-hook '*point-moved-functions* 'org-latex-maybe-preview)

;;; ---------------------------------------------------------------------------
;;; Previews that stay right
;;;
;;; A preview is a bitmap, set at the size the text had, in its colour, and, when
;;; it has a number, to its width. When any of the three changes they are all sent
;;; again. One that comes out the same is no work, and one that does not keeps its
;;; old picture until the new one is there, so nothing flashes back to source.
;;;
;;; ponytail: only the buffer on screen is done at once; another org buffer catches
;;; up when it next comes on screen, so one showing in a second window is stale
;;; until you visit it.

(defun %org-latex-retypeset ()
  "Send every preview in this buffer again. Answers how many there are."
  (let ((ovs (remove-if-not (lambda (o) (overlay-get (first o) :latex))
                            (overlays-in (point-min) (point-max)))))
    (when ovs
      (%org-latex-macros)
      (dolist (o ovs) (when (overlay-get (first o) :source) (%org-latex-send (first o)))))
    (length ovs)))

(defun org-latex-refresh ()
  "Re-typeset every equation in this buffer, in place.

This happens by itself when the font size, a zoom, the theme or the width of the
text changes; this is the same thing by hand."
  (message (format nil "~d preview~:p re-typeset" (%org-latex-retypeset))))

(defun org-latex-look-changed ()
  "The text has another size, width or colour: re-typeset what is on screen."
  (when (%org-here-p) (%org-latex-retypeset))
  nil)

(defun org-latex-renumber ()
  "Set again the equations whose number has changed, because one before them came
or went. `org-document.lisp' calls this when the shape of the file changes."
  (let ((counters (%org-latex-counters)))
    (dolist (o (overlays-in (point-min) (point-max)))
      (when (overlay-get (first o) :latex)
        (let ((n (gethash (second o) counters)))
          (unless (eql n (overlay-get (first o) :counter))
            (overlay-put (first o) :counter n)
            (when (overlay-get (first o) :source) (%org-latex-send (first o)))))))))

(add-hook '*em-changed-functions* 'org-latex-look-changed)
(add-hook '*text-width-changed-functions* 'org-latex-look-changed)
(add-hook '*buffer-switch-functions* 'org-latex-look-changed)
;; Declared by the library, which a test may do without.
(when (boundp '*theme-changed-functions*)
  (add-hook '*theme-changed-functions* 'org-latex-look-changed))
