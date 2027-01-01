;;;; Scenes — a page in pixels, described here and laid out by Rust.
;;;;
;;;; Everything else the editor draws is cells. A scene is the other thing a
;;;; window can show: a *tree*, measured in pixels, wrapped by the font rather
;;;; than counted in columns, and read-only for real. `docs/gui.org' is the
;;;; argument for it and `crates/gui' is the layout engine; this file is the
;;;; whole Lisp face of it, and it is four builders, a click table and one verb.
;;;;
;;;; The mechanism is one form. A scene is *described in one form and swapped in
;;;; whole* — never mutated node by node — so `scene-set' takes a printed node
;;;; and installs it on the live buffer, and taking a page down is `(scene-set)'
;;;; with nothing to show. There is no scene handle, no node handle, and nothing
;;;; to keep in step with the document.
;;;;
;;;; ** Two languages with the same shape, and the difference is the point
;;;;
;;;; What you write here is Common Lisp:
;;;;
;;;;   (scene-set
;;;;     (block :pad 48 :gap 12 :width (pct 100)
;;;;       (text (run "The Rank-Nullity Theorem" :size 200 :bold t))
;;;;       (text (run "For a linear map ") (run "T : V → W" :italic t)
;;;;             (run ", the dimensions satisfy:"))
;;;;       (image (latex-preview "\\dim V = \\operatorname{rank} T + \\dim\\ker T"))))
;;;;
;;;; `block', `text', `run' and the rest are ordinary functions: they evaluate
;;;; their arguments and answer a *string*, the printed wire form. So
;;;; `(image (latex-preview "..."))' works for the reason any call works — the
;;;; preview is rendered first and answers an id — and what crosses into Rust is
;;;; `(image 7314)'. The reader on the other side, `crates/lisp/src/scene.rs',
;;;; cannot evaluate anything; every id, length and colour reaches it already
;;;; reduced to an integer.
;;;;
;;;; That is also why these are functions and not a macro. A document is built by
;;;; a loop over a scanner's output, so the children of a block are a *list* the
;;;; program computed — `(apply #'block :pad 48 (mapcar #'%paragraph lines))' —
;;;; and a macro would have made the one case that matters the awkward one.
;;;;
;;;; ** Strings are characters, everywhere, and nothing here has to arrange it
;;;;
;;;; This was the one sharp edge in the file, and it is worth knowing what it
;;;; was. Lisp held buffer text as UTF-8 *bytes*, one character per byte, while
;;;; the encoder carrying this file's output back to Rust encoded each character
;;;; as UTF-8 — so text taken out of a buffer and put into a `run' was encoded
;;;; twice, `—' arrived as `â€"', and the page was wrong in a way no assertion
;;;; about the tree would have noticed. Every caller had to remember to decode.
;;;; The shim decodes now (`crates/lisp/src/shim.c'), a buffer answers
;;;; characters, and a `run' takes whatever the document says.
;;;;
;;;; ** A click is an integer
;;;;
;;;; A `:tag' is an integer this file chose, and Rust does nothing with it except
;;;; hand it back when a click lands inside — the same contract an `OverlayId'
;;;; has, and for the same reason: an arbitrary Lisp value never has to survive a
;;;; round trip through C as printed source. Write the closure in the form:
;;;;
;;;;   (run "done" :face "link" :tag (lambda () (math-toggle-status problem)))
;;;;
;;;; and the answer to "what does that mean" stays where the widget is written.
;;;; `%scene-click' below is what the editor calls with the integer.

(in-package :zemacs)

;;; `block' is a Common Lisp special operator and this package uses CL, so
;;; `(defun block ...)' is a locked-package error rather than a definition. The
;;; name is taken away from CL here because `docs/gui.org' spells the node
;;; `block' and a scene full of `scene-block' would be a document written around
;;; an implementation detail.
;;;
;;; What it costs: a file loaded *after* this one cannot write `(block name
;;; ...)' as the special operator — `(cl:block name ...)' still can, and
;;; `return-from' out of a `defun', a `loop' or a `dolist' is untouched, since
;;; those blocks are established by macros that name CL's symbol themselves.
;;; Nothing in `runtime/' writes one; this is the only thing in the tree that
;;; takes a name back from CL, and it is written down here because a package
;;; that quietly means something different is the worst kind of surprise.
(eval-when (:compile-toplevel :load-toplevel :execute)
  (shadow "BLOCK" "ZEMACS"))

;;; ---------------------------------------------------------------------------
;;; Printing a value the way the reader on the other side wants it
;;;
;;; Every one of these answers a *string*, and the string is Lisp source. They
;;; are deliberately not `prin1': `prin1' upcases every symbol, respects
;;; `*print-base*' and truncates at `*print-length*', so a config that had set
;;; any of the three would print a page nobody could read back. The parser
;;; tolerates the upcasing — it has to, since a form the image printed is the
;;; usual case — but emitting what we mean costs nothing and depends on nothing.

(defun %scene-string (text)
  "TEXT as a Lisp string literal, escaped exactly the way `zemacs_rpc::lisp::string'
escapes one — a backslash before a backslash or a quote, and nothing else
special.

That is not a coincidence and must not become one: `scene.rs' undoes precisely
those two escapes, so the two halves of the bridge agree by construction. A NUL
becomes U+FFFD for the same reason that module replaces it — the string reaches
Rust as a C string, and a NUL in the middle would end the whole page there."
  (with-output-to-string (out)
    (write-char #\" out)
    (loop for c across (string text)
          do (cond ((char= c (code-char 0)) (write-char (code-char #xFFFD) out))
                   (t (when (or (char= c #\\) (char= c #\")) (write-char #\\ out))
                      (write-char c out))))
    (write-char #\" out)))

(defun %scene-int (n)
  "N as a decimal integer. `~d' rather than `~a' so a config that bound
`*print-base*' to 16 does not print `:pad 30' as `:pad 1e'. Rounded rather than
refused, because a size computed as `(* 1.5 32)' is a float and meant 48; the
bridge carries integers and the ranges are checked on the far side."
  (if (numberp n)
      (format nil "~d" (round n))
      (error "scene: expected a number, got ~s" n)))

(defun %scene-int-or-nil (n)
  (if n (%scene-int n) "nil"))

(defun %scene-ints (x)
  "A number, or a list of them in which NIL stands for none."
  (if (listp x) (format nil "(~{~a~^ ~})" (mapcar #'%scene-int-or-nil x)) (%scene-int x)))

(defun %scene-strip (x)
  "`(tabs N)' or `(segments N)', or NIL."
  (if x (format nil "(~a ~a)" (%scene-word (first x)) (%scene-int (second x))) "nil"))

(defun %scene-keep (x)
  "((COLUMN \"VALUE\" ...) ...)"
  (format nil "(~{~a~^ ~})"
          (loop for (column . values) in x
                collect (format nil "(~a~{ ~a~})" (%scene-int column) (mapcar #'%scene-string values)))))

(defun %scene-word (x)
  "X as one of the reader's bare symbols — `row', `center', `fill'. A keyword, a
symbol or a string all spell the same word, so `:dir :row', `:dir 'row' and
`:dir \"row\"' are one thing and a document may pick whichever reads best."
  (string-downcase (string x)))

(defun %scene-bool (x)
  "Strictly `t' or `nil', which is what the reader accepts: it refuses `:bold 0'
rather than reading it as bold, and generalised truth here would put that
mistake back."
  (if x "t" "nil"))

(defun %scene-scroll (x)
  "T, NIL, or `:end' for what stays at its end as more arrives under it."
  (if (eq x :end) "end" (%scene-bool x)))

(defun %scene-length (x)
  "A length in the four spellings the grammar gives it: a number is pixels,
`(pct N)' is a percentage, and `fill' and `auto' are themselves."
  (cond ((numberp x) (%scene-int x))
        ;; What `pct' answered — already printed, and the only string a length
        ;; can be.
        ((stringp x) x)
        ((null x)
         (error "scene: a length is a number, (pct N), fill or auto — not NIL"))
        (t (%scene-word x))))

(defparameter *scene-inks*
  '(("text" . 200) ("secondary" . 201) ("tertiary" . 202)
    ("page" . 203) ("card" . 204) ("sunken" . 205) ("control" . 206)
    ("line" . 207) ("on-accent" . 208))
  "The colours a page has that are not a face of the theme: made out of the
theme's ground and text when the page is drawn, so that they are right on a dark
theme and on a light one. Three strengths of text, the page's own ground and three
shades beside it, a hairline, and words on the accent.")

(defun %scene-face (face)
  "FACE as its number, which is its position in `face-list'.

A *name* rather than an RGB triple, and the same vocabulary every overlay
already uses: the theme owns the colours, so a page follows `load-theme' for
free and no second colour table exists. An integer passes through for the caller
that already has one, and NIL means the pane's own colour — which is what
`:face (when hot \"link\")' prints as when the condition failed. The names of
`*scene-inks*' are faces here too."
  (cond ((null face) "nil")
        ((integerp face) (format nil "~d" face))
        (t (let* ((name (string-downcase (string face)))
                  (i (or (position name (face-list) :test #'string=)
                         (cdr (assoc name *scene-inks* :test #'string=)))))
             (if i
                 (format nil "~d" i)
                 (error "scene: no such face: ~a" face))))))

(defun %scene-tag-id (tag)
  "A tag, as the integer the click table knows it by.

A function or a symbol is *parked* here rather than demanded of the caller, so
the closure can be written where the widget is: `:tag (lambda () ...)'. An
integer from `scene-tag' passes through, which is how two nodes share one tag."
  (cond ((null tag) "nil")
        ((integerp tag) (format nil "~d" tag))
        ((or (functionp tag) (symbolp tag)) (format nil "~d" (scene-tag tag)))
        (t (error "scene: a tag is an integer or a function, got ~s" tag))))

(defun %scene-image-id (id)
  "The id `latex-preview' or `image-file' answered.

NIL is refused loudly rather than drawn as a box of no size: both of those
primitives answer NIL when they could not render, with the reason already in the
status line, and a page that silently omitted the equation would hide the second
half of that report."
  (cond ((and (integerp id) (<= 0 id)) (format nil "~d" id))
        ((null id)
         (error "scene: no image id — `latex-preview' or `image-file' answered NIL"))
        (t (error "scene: an image id is an integer, got ~s" id))))

;;; ---------------------------------------------------------------------------
;;; The builders

(defun %scene-form (head spec lead args)
  "The printed form `(HEAD LEAD ARGS...)'.

SPEC is a plist of keyword -> the function that prints its value, which is what
makes every builder below one line: \"keywords in any order, all optional,
interleaved with children\" is the same loop four times, and it is the same loop
`args' in `scene.rs' runs to read them back. LEAD is an already-printed
positional — a run's string, an image's id — or NIL.

A NIL child is *dropped*, so `(block (when done (text ...)))' is how a document
says \"and this part only sometimes\" without building the argument list by
hand."
  (with-output-to-string (out)
    (write-char #\( out)
    (write-string head out)
    (when lead
      (write-char #\Space out)
      (write-string lead out))
    (loop while args
          do (let ((arg (pop args)))
               (cond
                 ((keywordp arg)
                  (let ((printer (getf spec arg)))
                    (unless printer
                      (error "scene: (~a ...) has no ~s" head arg))
                    (unless args
                      (error "scene: ~s in (~a ...) has no value after it" arg head))
                    (format out " :~(~a~) ~a" (symbol-name arg)
                            (funcall printer (pop args)))))
                 ;; A child that came out NIL. Deliberate, and documented above.
                 ((null arg))
                 ;; Several children in a list, which is what a `mapcar' over the
                 ;; things a page shows answers.
                 ((consp arg) (setf args (append arg args)))
                 ((stringp arg)
                  ;; Every child is what another builder answered, and every one
                  ;; of those starts with `('. Checking here turns `(text
                  ;; "hello")' — the mistake this API invites, since a builder
                  ;; answers a string and so does the reader of a buffer line —
                  ;; into a message naming the fix, rather than a parse error a
                  ;; whole page away saying it expected a run.
                  (unless (and (plusp (length arg)) (char= (char arg 0) #\())
                    (error "scene: (~a ...) takes what another builder answered, ~
                            not the string ~s — did you mean (run ~s)?"
                           head arg arg))
                  (write-char #\Space out)
                  (write-string arg out))
                 (t (error "scene: (~a ...) cannot take ~s" head arg)))))
    (write-char #\) out)))

(defparameter *block-looks*
  '(:radius :border-width :shadow :glow :opacity :blend :move :rotate :scale :skew :origin
    :filter :backdrop :clip :mask :hover :enter :transition :key)
  "The keys of `block' that `graphics.lisp' prints and the drawing engine reads.")

(defun %scene-paint-p (x)
  "Whether X, given where a face goes, is a colour or a gradient and not a face."
  (or (consp x) (and (stringp x) (find-if (lambda (c) (find c "#%(")) x))))

(defun %block-args (args)
  "ARGS of a `block', with all of how it looks under one `:style' if anything in them is
more than a skin can say. All of it and not only that, so that nothing is painted twice
and a hover can change the ground or the line as well as the rest."
  (let ((looks '()) (rest '()) (ground nil) (line nil) (tint nil))
    (loop while args
          do (let ((a (pop args)))
               (if (and (keywordp a) args)
                   (let ((v (pop args)))
                     (case a
                       (:background (setf ground v))
                       (:border (setf line v))
                       (:tint (setf tint v))
                       (:style (error "scene: (block ...) has no :style, its keys are the block's own"))
                       (t (if (member a *block-looks*)
                              (setf (getf looks a) v)
                              (setf rest (list* v a rest))))))
                   (push a rest))))
    (flet ((face (x)
             (if (integerp x) (or (car (rassoc x *scene-inks*)) (nth x (face-list))) x))
           (state (keys)
             (loop for (k v) on keys by #'cddr collect (if (eq k :background) :fill k) collect v)))
      (if (or looks (%scene-paint-p ground) (%scene-paint-p line))
          (let ((through (or tint (when (getf looks :backdrop) 60))))
            (dolist (k '(:hover :enter))
              (when (getf looks k) (setf (getf looks k) (state (getf looks k)))))
            (when ground
              (setf (getf looks :fill)
                    (if (and through (not (%scene-paint-p ground)))
                        (format nil "~a / ~d%" (%scene-word (face ground)) (round through))
                        (face ground))))
            (when line
              (setf (getf looks :border) (face line))
              (unless (getf looks :border-width) (setf (getf looks :border-width) (border-width))))
            (setf rest (list* looks :style rest)))
          (progn
            (when ground (setf rest (list* ground :background rest)))
            (when tint (setf rest (list* tint :tint rest)))
            (when line (setf rest (list* line :border rest))))))
    (nreverse rest)))

(defun block (&rest args)
  "A box holding other nodes, and the only container there is.

  (block :pad 48 :gap 12 :dir :column :width (pct 100)
         (text (run \"hello\")))

`:pad' is inside every edge and `:gap' is between children — n children have
n-1 gaps, never one around them. `:dir' is `:column' (the default, down) or
`:row'; `:align' is `:start', `:center' or `:end' and moves the children
*across* `:dir', which is what centres a figure over its caption. `:width' and
`:height' are lengths; `:background' and `:border' are face names; `:tag' makes
the whole box clickable, padding included.

Children are drawn in the order they are written, and that is also stacking
order: a child's own background paints over its parent's border.

What a flexbox has, this has. `:pad' takes one number, `(VERTICAL HORIZONTAL)' or
all four from the top round. `:justify' (`:start', `:center', `:end', `:between')
places the children along `:dir', `:wrap' lets a row go on to another line, and
`:align :stretch' makes them all as tall as the tallest. A child takes a share of
the room left over with `:grow N' and gives some up with `:shrink', between
`:min-width' and `:max-width'. `:place (TOP RIGHT BOTTOM LEFT)' takes it out of the
flow, over its parent, NIL being an edge it is not held to. `:above N' and
`:below N' are for a column that a narrow window has no room for. `:scroll' makes
the children scroll inside it and is how a header stays put; `:scroll :end' stays at
the end of them as more arrive, until the reader goes up. The first of these on the
page is what the keys scroll, so a row with its first child at the right, `:reverse t',
is for a list drawn to the left of what is read. `:table t' gives all the rows in it
the same columns, each as wide as what is in it where there is room. `:name' is what
this part of the page is called, and `:goto NAME' what a click brings to the top: that
box is marked while the part is the one being read. `:when-empty' is for what
a page says when its lists have no row left to show.

How it looks: `:corners' is `:card', `:control' or `:pill', and the theme says how
round that is; `:bevel' is `:raised' or `:sunken', for the lit edge and the dark one
of an old workstation's button, whatever lines the theme has; `:lift' is how many points it stands off the page; `:tint' is what
percentage of `:background' is laid on. `:strip (tabs N)' or `(segments N)' marks
child N as the current one. `:help' is what a tooltip says, and `:item' makes it
one of the things `j', `k' and `RET' go between: see `ui-item'.

The rest of what CSS has is here too. `:background' and `:border' take a colour or a
gradient where they take a face: `\"accent / 20%\"', `(linear 90 \"accent\" \"keyword\")'.
`:radius', `:border-width', `:shadow', `:glow', `:opacity', `:move', `:rotate',
`:scale', `:filter', `:backdrop' (glass), `:clip' and `:mask' are as they are on a
shape in a drawing; `:hover' and `:enter' are lists of the same keys, for while the
pointer is on it and for what it comes in from, and `:transition' how it goes from one
to another. See `docs/graphics.org'."
  (%scene-form "block"
               '(:pad %scene-ints :gap %scene-int :dir %scene-word
                 :width %scene-length :height %scene-length :align %scene-word
                 :min-width %scene-int :max-width %scene-int
                 :min-height %scene-int :max-height %scene-int
                 :wrap %scene-bool :reverse %scene-bool :table %scene-bool :justify %scene-word
                 :name %scene-string :goto %scene-string
                 :grow %scene-int :shrink %scene-bool :place %scene-ints
                 :above %scene-int :below %scene-int :when-empty %scene-bool :scroll %scene-scroll
                 :background %scene-face :tint %scene-int :border %scene-face
                 :corners %scene-word :bevel %scene-word :lift %scene-int :strip %scene-strip
                 :item %scene-bool :help %scene-string :tag %scene-tag-id
                 ;; What `%block-args' made of the keys that are not above.
                 :style %scene-style)
               nil (%block-args args)))

(defun text (&rest args)
  "A paragraph: one or more runs wrapped as a *single* flow. With `:lines N' it is
cut short after N of them with an ellipsis, and in a row it gives way to what is
beside it: a title next to its buttons. `:leading 40' makes its lines two fifths
taller, which a paragraph to be read wants and a label does not. `:fit t' sets it smaller
where its longest word would have to be broken, as a heading in a narrow window.

  (text (run \"For a linear map \") (run \"T : V → W\" :italic t))

One node and not three, which is the whole reason a run exists: a bold word
mid-sentence must not start a new box, and the line breaks have to fall where
the font says they do rather than at the edges of the emphasis. `:align' moves
the *lines* within the paragraph's own width.

There are no hard breaks — every space is a break opportunity and nothing forces
one — so a code listing is one `text' per line, which is what a listing wants
anyway: each line carries its own syntax runs. Set those runs `:family :mono',
or the columns of the listing will not line up — see `run'."
  (%scene-form "text" '(:align %scene-word :lines %scene-int :leading %scene-int :fit %scene-bool)
               nil args))

(defun text-area (&rest args)
  "The part of a page that the buffer's own text is in: a buffer showing a page with one
can still be typed in, with every key it has otherwise. It is as wide as the box it is
in and as tall as the text, from `:rows' to `:most' of them, and past that the text
scrolls in it. `:placeholder' is what it says while the buffer is empty. One to a page."
  (%scene-form "text-area" '(:rows %scene-int :most %scene-int :placeholder %scene-string) nil args))

(defparameter *scene-run-keys*
  '(:size %scene-int :bold %scene-bool :italic %scene-bool
    :family %scene-word :face %scene-face :ground %scene-word :rise %scene-int
    :tag %scene-tag-id)
  "What any stretch of text takes, and what prints each.")

(defun run (string &rest args)
  "A stretch of text set one way, inside a `text'.

  (run \"The Rank-Nullity Theorem\" :size 200 :bold t)

`:size' is a percentage of the body size — 200 is twice the prose around it —
because the bridge carries integers and because the renderer snaps a size to one
of a handful of steps anyway; that snapping is what bounds its glyph cache, so
175 and 200 may well be the same face. `:face' is a face name, `:tag' makes this
run and not the paragraph around it clickable.

`:family' is `:prose' or `:mono', and **`:prose' is what you get by saying
nothing** — a scene is a page, and prose set in a coding font is a grid of cells
wearing a different hat, which is the thing this whole subsystem exists to stop
being. Write `:mono' on the runs of a *source listing*, where it is not a
preference: a column of code lines up only if every character is the same width,
and a `#+begin_src' body set in a serif is a listing nobody can read a diff in.
An identifier or a file name inside a sentence wants it too, for the same reason
`code' does in any printed book.

  (run \"(defun square (x) (* x x))\" :family :mono :face \"keyword\")

Two words and not a font name, deliberately. The renderer holds one open face
per size, weight, slant and family, and every one of those is a short closed
list so the cache has a number it cannot grow past; a name would make the family
dimension a string somebody typed, a font that exists on the machine the config
was written on and not on the next one, and a page that fails differently
everywhere. On a machine with no proportional font at all the page comes out in
the coding font — worse looking, entirely legible, and never a page that will
not draw.

`:family :ui' is the face the editor's own words are in, for a label. `:ground' puts
a small box behind the words: `:chip' in a tint of their own colour, `:code' for a
word of code in a sentence, `:key' for the name of a key, `:mark' for a stretch that is
wrong or new. `:rise 40' lifts them off
the line, which with a small `:size' is a superscript."
  (%scene-form "run"
               *scene-run-keys* (%scene-string string) args))

(defun image-run (id &rest args)
  "A bitmap *in a sentence* — `$x_1$', a badge — inside a `text'.

  (image-run (latex-preview \"x_1\") :depth 6)

It wraps like a word, sits on the line's baseline and hangs `:depth' pixels
below it, which is what stops a subscript floating above the text it belongs to.
Sizes left unstated are filled in from the bitmap when the page is installed, so
`(image-run ID)' is usually the whole of it."
  (%scene-form "image-run"
               '(:width %scene-int :height %scene-int :depth %scene-int
                 :tag %scene-tag-id)
               (%scene-image-id id) args))

(defun image (id &rest args)
  "A bitmap at block level — a figure, or a display equation.

  (block :align :center (image (image-file \"fig-1.svg\")) (text (run \"Figure 1\")))

The same ids `latex-preview' and `image-file' answer for an overlay, so nothing
is rasterised twice. An unstated size is the bitmap's own."
  (%scene-form "image"
               '(:width %scene-int :height %scene-int :depth %scene-int)
               (%scene-image-id id) args))

(defun rect (&rest args)
  "A box with a size and maybe a colour, and no children — a rule, or a space.

  (rect :width (pct 60) :height 1 :fill \"markup\")

This is how a page says \"space here\" without an empty paragraph, which would
be a paragraph of no lines and therefore of no height at all. With no `:fill' it
paints nothing and is a spacer."
  (%scene-form "rect"
               '(:width %scene-length :height %scene-length :fill %scene-face)
               nil args))

(defun icon (name &rest args)
  "The shape in `icons/NAME.svg', inside a `text': as tall as the letters beside it
and in the colour of its `:face'. `:spin t' turns it for as long as it is up, which
is for something that is running and nothing else."
  (%scene-form "icon" (list* :spin '%scene-bool *scene-run-keys*) (%scene-string name) args))

(defun rows (table &rest args)
  "The rows of TABLE, a number `scene-table' answered: each drawn from `:template', a
node in which `cell' is that row's text, and only those that can be seen. It is one
node however many rows there are.

`:search (COLUMN ...)' is where the words typed into the page's field are looked for,
the columns that count for most first. `:keep ((COLUMN \"VALUE\" ...) ...)' leaves only
rows with one of the values in each column named. `:height' is the points of air in a
row round its line of text, and `:tag' a function of the row's number in the table."
  (%scene-form "rows"
               '(:template identity :height %scene-int :search %scene-ints
                 :keep %scene-keep :tag %scene-tag-id)
               (%scene-int table) args))

(defun cell (column &rest args)
  "In the template of `rows', the text of COLUMN, counted from 0. It is set as a `run'
is, but where the text is one of the values given with `cell-when' that is drawn.
`:around FACE' is for a text too long to show: the part of it about the words typed in
the page's field is, with those words in that colour."
  (%scene-form "cell" (list* :around '%scene-face *scene-run-keys*) (%scene-int column) args))

(defun cell-when (value run)
  "In a `cell': draw RUN, a `run' or an `icon', where the cell's text is VALUE."
  (format nil "(when ~a ~a)" (%scene-string value) run))

(defun field-run (&rest args)
  "In a `text': what has been typed in the page's field, and its caret."
  (%scene-form "typed" *scene-run-keys* nil args))

(defun tally-run (&rest args)
  "In a `text': how many rows the page's lists are showing."
  (%scene-form "tally" *scene-run-keys* nil args))

(defun page (&rest args)
  "A page of an application, around the one node that is in it: `scene-set' it.

Lengths in it are points, so it is the same size on every display; padding has the
theme's density; words are in the editor's own face unless they say otherwise; and it
has the window from edge to edge. `:placeholder' gives it a field, drawn where `field-run'
is: `:typing t' puts the keyboard there, `:typed' fills it, and `:on-type' is a function
of the text. `:select N' puts the keyboard on item N, of a page that has any."
  (%scene-form "page"
               '(:select %scene-int-or-nil :placeholder %scene-string :typed %scene-string
                 :typing %scene-bool :on-type %scene-tag-id)
               nil args))

(defun pct (n)
  "N percent, as a length: `:width (pct 100)'.

Of the parent's *content* box — inside its padding — so a child at `(pct 100)'
fills the room its parent left it and does not overhang."
  (format nil "(pct ~d)" (round n)))

;;; ---------------------------------------------------------------------------
;;; What a click means
;;;
;;; The same shape `*prompt-continuations*' has in `shim.c' and `:pending' has in
;;; `rpc.lisp', and deliberately not a third mechanism: a closure parked under an
;;; integer, the integer riding into Rust, and Rust naming it back on the event.
;;; The table is what lets a tag be an integer — which is what lets it cross C as
;;; printed source — while meaning something arbitrary up here.

(defvar *scene-tags* (make-hash-table)
  "Tag -> the closure a click on that node runs.")

(defvar *scene-tag-next* 0
  "The last tag handed out. Never reset, so an id from a page that is gone names
nothing rather than naming something new — the same reason a prompt id and a
JSON-RPC request id are never reused.")

(defvar *scene-tags-new* nil
  "The tags handed out since a page last went up: those of the page being built.")

(defvar *scene-tags-of* (make-hash-table)
  "Buffer id -> the tags of the page it shows.")

(defun scene-tag (thunk)
  "Park THUNK and answer the integer a `:tag' names it by.

Usually not called by hand: `:tag (lambda () ...)' does it. Call it directly to
give several nodes one tag — a pill and the word inside it, say — so that one
closure answers for both."
  (push (incf *scene-tag-next*) *scene-tags-new*)
  (setf (gethash *scene-tag-next* *scene-tags*) thunk)
  *scene-tag-next*)

(defun %scene-tags-shown (buffer)
  "The page just built goes up on BUFFER, and the closures of the one it replaces are
dead. By buffer, because two pages can be up beside each other and one that is drawn
again must not take the other's buttons away.

ponytail: a buffer killed with a page up leaves that page's closures here. The upgrade
is a hook on a buffer's end, which nothing else has needed."
  (dolist (tag (gethash buffer *scene-tags-of*))
    (remhash tag *scene-tags*))
  (setf (gethash buffer *scene-tags-of*) (shiftf *scene-tags-new* nil)))

(defun scene-keep (build)
  "What the function BUILD answers, a node or a list of them, to be shown on one page
after another: (NODES . TAGS). What a click in it does is not forgotten with the page it
was first on, as it is for the rest of one, so a long page of which only the end changes
builds only its end. Call `scene-forget' on it when it is done with."
  (let* ((*scene-tags-new* nil) (nodes (funcall build)))
    (cons nodes *scene-tags-new*)))

(defun scene-forget (kept)
  "KEPT, from `scene-keep', will not be shown again. Answers NIL."
  (dolist (tag (cdr kept)) (remhash tag *scene-tags*)))

(defun %scene-click (tag &optional value)
  "Called by the editor when a click lands on a scene. TAG is the integer of the
nearest tagged node, or NIL for a click that landed on nothing tagged. VALUE is the
row's number for a row of a list, and the text for a field that was typed in.

A tag naming no closure is *silence*: NIL arrives whenever you click the page
itself, and a stale integer arrives whenever a click races a rebuild. Neither is
a mistake anybody made, so neither is a message.

Everything else is inside a HANDLER-CASE for the same reason `%prompt-reply' and
`%rpc-event' are: a handler that signals must cost you that one click, not the
editor. Answers NIL so `eval-string' has nothing to echo over the message the
handler produced."
  (let ((k (and tag (gethash tag *scene-tags*))))
    (when k
      (handler-case (if value (funcall k value) (funcall k))
        (error (e) (message (format nil "scene click error: ~a" e))))))
  nil)

;;; ---------------------------------------------------------------------------
;;; The verb

(defun scene-set (&optional page)
  "Show PAGE — a node built with `block', `text', `image' or `rect' — on the live
buffer instead of its text. With no argument, take the page down.

  (scene-set (block :pad 48 (text (run \"hello\"))))
  (scene-set)                           ; and the text is back

Installing one makes the buffer read-only, because a scene is not an editing
surface, and taking it away gives the buffer back whatever it was before.
Replacing a page keeps the reader's place: a curriculum that re-renders because
one problem changed must not throw somebody on page nine back to page one.

The buffer is the live one, always. There is no scene handle and no way to name
another buffer's page — a scene lives on a *buffer*, which is what makes it
follow the document between panes and die with it.

A malformed page reports in the status line, naming what was expected and where,
and the page already up is left alone."
  (%scene-tags-shown (%query "buffer-id" 0 0))
  (%scene-set page))

(defun scene-set-in (buffer page &optional top)
  "Show PAGE on the buffer whose id is BUFFER, live or not, without moving the
focus: for a page whose content arrives while you are typing somewhere else. NIL
for PAGE gives the text back. The reader keeps their place, unless TOP.

`(first (%query \"buffer-text-info\" 0 0))' is the live buffer's id, asked before
its page goes up — a buffer showing one is read-only and answers NIL."
  (%scene-tags-shown buffer)
  (%do "scene-set-in" page buffer (if top 1 0))
  nil)

(defun scene-scroll (&optional y)
  "How far the live buffer's page is scrolled, in pixels — NIL when it shows
text. With Y, scroll it there; past the end is fine, the draw clamps it."
  (if y
      (progn (%do "scene-scroll" "" (max 0 (round y)) 0) y)
      (%query "scene-scroll" 0 0)))

;;; ---------------------------------------------------------------------------
;;; What the reader does to a page
;;;
;;; The items of a page are the boxes built with `:item' and the rows of its lists,
;;; and the keyboard is on one of them. Rust moves it, so that a held `j' goes down a
;;; list as it goes down a file; these are what the keys are bound to.

(defvar *scene-table-next* 0 "The last number `scene-table' handed out.")

(defun scene-table (rows &optional table)
  "Hand over ROWS for `rows' to show, and answer their number. ROWS is a list of lists
of strings, or one string with a line to a row and a tab between cells. With TABLE, put
them in the place of those it named, on a page that shows it too."
  (flet ((clean (x)
           (substitute-if #\Space (lambda (c) (member c '(#\Tab #\Newline #\Return))) (or x ""))))
    (let ((table (or table (incf *scene-table-next*)))
          (text (if (stringp rows)
                    rows
                    (format nil "~{~{~a~^~c~}~%~}"
                            (loop for row in rows
                                  collect (loop for (x . more) on row
                                                collect (clean x) when more collect #\Tab))))))
      (%do "scene-table" text table 0)
      table)))

(defun scene-row (table row)
  "The cells of ROW of TABLE, as strings."
  (%query "scene-row" table row))

(defun scene-text ()
  "What is typed in the field of the live buffer's page."
  (%query "scene-text" 0 0))

(defun scene-type (text)
  "Put TEXT in the field of the live buffer's page."
  (%do "scene-type" text 0 0) nil)

(defun scene-select (n)
  "Put the keyboard on item N of the live buffer's page, counted from 0."
  (%do "scene-select" "" n 0) nil)

(defun scene-goto (name &optional (above 0))
  "Bring the part of the live buffer's page that is called NAME, a `block''s `:name', to
the top of the window, under ABOVE lines of what is before it."
  (%do "scene-goto" name above 0) nil)

(defun scene-words ()
  "Every word on the live buffer's page, a paragraph to a line, or NIL when it shows
text."
  (%query "scene-words" 0 0))

(defun scene-activate ()
  "Do what clicking the item the keyboard is on does."
  (let ((item (%query "scene-item" 0 0)))
    (when item (%scene-click (second item) (third item)))
    nil))

;;; The rest of what the keys do is Rust's, which finds these names before it looks here
;;; (`scene_action' in crates/core/src/scene.rs): what is typed after `/' has to find the
;;; field open. These are for a config and for a `:tag'.

(defun scene-search ()
  "Type into the page's filter."
  (%do "call" "scene-search" 0 0) nil)

(defun scene-next ()
  "Go to the next thing on the page, or down a little of one that is only read."
  (%do "call" "scene-next" 0 0) nil)

(defun scene-previous ()
  "Go to the thing before on the page, or up a little of one that is only read."
  (%do "call" "scene-previous" 0 0) nil)

(defun scene-down ()
  "Go down half a window, or eight rows of a list."
  (%do "call" "scene-down" 0 0) nil)

(defun scene-up ()
  "Go up half a window, or eight rows of a list."
  (%do "call" "scene-up" 0 0) nil)

(defun scene-top () "Go to the top of the page." (%do "call" "scene-top" 0 0) nil)
(defun scene-bottom () "Go to the end of the page." (%do "call" "scene-bottom" 0 0) nil)

(defun ui-keys (mode)
  "Bind in MODE's keymap the keys every page has: `j', `k' and the arrows, `C-d' and
`C-u', `g g' and `G', `RET' for the item the keyboard is on, and `/' for the filter of
a page that has one."
  (loop for (keys command) on
        '("j" "scene-next" "k" "scene-previous" "<down>" "scene-next" "<up>" "scene-previous"
          "C-n" "scene-next" "C-p" "scene-previous"
          "C-d" "scene-down" "C-u" "scene-up" "C-f" "scene-down" "C-b" "scene-up"
          "g g" "scene-top" "G" "scene-bottom" "<ret>" "scene-activate" "/" "scene-search")
        by #'cddr
        do (define-key mode keys command)))

(defun window-pixel-size ()
  "`(W H)' of the box the focused window lays a page out in, in device pixels —
the same pixels `image' sizes are in."
  (%query "window-pixel-size" 0 0))

(defun image-size (id)
  "`(W H)' of the bitmap ID names, in device pixels, or NIL."
  (%query "image-size" id 0))

;;; ---------------------------------------------------------------------------
;;; Widgets
;;;
;;; What the pages of an application are made of. Each answers a node, and is made of
;;; the builders above and nothing else, so one that is not quite right here is a
;;; `block' written out. None names a colour or a radius: they say what a thing is and
;;; the theme says how it looks. Lengths are points, for use inside a `page'.
;;;
;;; What each is for, with a picture: docs/gui.org, "Widgets".

(defun %ui-tone (tone)
  "The face a TONE is in: `:good', `:warn', `:bad' and `:info', the accent, or the name
of a face."
  (case tone
    (:good "git-added") (:warn "warning") (:bad "error") (:info "link") (:accent "accent")
    (t tone)))

(defun %ui-split (args)
  "ARGS as a plist of their keywords and a list of the rest."
  (let ((keys nil) (rest nil))
    (loop while args
          do (let ((arg (pop args)))
               (if (keywordp arg)
                   (setf keys (list* arg (pop args) keys))
                   (push arg rest))))
    (values keys (nreverse rest))))

;;; --- words ------------------------------------------------------------------

(defun ui-label (words &rest style)
  "WORDS on one line, cut short with an ellipsis where there is no room for them. STYLE
is a `run''s, and `:align'."
  (let ((align (getf style :align)))
    (remf style :align)
    (text :lines 1 :align (or align :start) (apply #'run words style))))

(defun ui-text (&rest runs)
  "A paragraph of RUNS, its lines as far apart as text to be read wants them."
  (apply #'text :leading 38 runs))

(defun ui-mono (words &rest style)
  "WORDS of a program on one line, as `ui-label' has any others: a name, a value, a line."
  (apply #'ui-label words :family :mono style))

(defun ui-aside (words &rest style)
  "WORDS that say a little more about what is beside or over them: a place, a type, a time."
  (apply #'ui-label words :size 88 (if (getf style :face) style (list* :face "tertiary" style))))

(defun ui-heading (words &optional (level 1))
  "WORDS as the title of a page (LEVEL 1), of a part of it (2) or of a group (3), which
is a small one in a quieter colour."
  (ecase level
    (1 (text (run words :size 120 :bold t :face "heading-1")))
    (2 (text (run words :size 110 :bold t :face "heading-2")))
    (3 (text (run words :bold t :face "heading-3")))))

(defun ui-icon (name &rest style)
  "The icon NAME alone: `ui-label' for a shape."
  (text (apply #'icon name style)))

(defun ui-key (name)
  "The name of a key as Emacs writes it, in bold and in a colour of its own: `C-c C-c',
and `esc' for what a keymap calls `<esc>'."
  (let ((words (loop with from = 0
                     for to = (position #\Space name :start from)
                     for word = (subseq name from to)
                     for end = (1- (length word))
                     when (plusp (length word))
                       collect (if (and (> end 1) (char= (char word 0) #\<) (char= (char word end) #\>))
                                   (subseq word 1 end)
                                   word)
                     while to do (setf from (1+ to)))))
    (text :lines 1 (run (format nil "~{~a~^ ~}" words) :size 88 :bold t :ground :key))))

(defun ui-chip (words &key tone icon tag help current)
  "WORDS in a small solid box: a tag, a difficulty, a count. In TONE's colour with the
letters knocked out of it, or in the chrome's. With TAG it can be clicked, and CURRENT is
one that is chosen."
  (let* ((face (%ui-tone (if current :accent tone)))
         (ink (if face "page" "text")))
    (block :tag tag :help (or help "") :corners :pill :pad '(2 8) :background (or face "control")
           (text :lines 1
                 (when icon (icon icon :size 88 :face ink))
                 (when icon (run (string (code-char 160)) :size 88))
                 (run words :size 88 :bold (and face t) :face ink)))))

(defun ui-chips (&rest chips)
  "CHIPS in a row that wraps."
  (apply #'block :dir :row :wrap t :gap 6 :align :center :width :fill chips))

(defun ui-spinner (&optional words)
  "Something is running: WORDS beside a wheel that turns. Only while it is."
  (text :lines 1 (icon "spinner" :spin t :face "accent")
        (when words (run (format nil "~c~a" (code-char 160) words) :face "secondary"))))

;;; --- boxes ------------------------------------------------------------------

(defun ui-row (&rest args)
  "ARGS side by side, their middles in line. Everything `block' takes."
  (apply #'block :dir :row :align :center :gap 8 args))

(defun ui-column (&rest args)
  "ARGS down the page, as wide as there is room for."
  (apply #'block :width :fill :gap 8 args))

(defun ui-space ()
  "In a row, all the room there is: what comes after it is at the far end."
  (rect :width :fill :height 1))

(defun ui-divider ()
  "A hairline across."
  (rect :width :fill :height 1 :fill "line"))

(defun ui-card (&rest args)
  "ARGS in a panel on the page. With `:tag' the whole of it is a button."
  (apply #'block :corners :card :background "card" :border "line" :pad 16 :gap 10 :width :fill args))

(defun ui-item (&rest args)
  "ARGS in a row that the keyboard goes to and `RET' or a click activates: `:tag' says
what that does."
  (apply #'block :dir :row :align :center :gap 10 :pad '(8 12) :corners :control :width :fill
         :item t args))

(defun ui-callout (tone title &rest body)
  "BODY set apart, for something the reader should not go past. TONE is `:info', `:good',
`:warn' or `:bad', and TITLE its first line, or NIL."
  (let ((face (%ui-tone tone)))
    (block :dir :row :gap 10 :pad '(12 14) :width :fill :corners :card :background "card" :border face
           (text (icon (ecase tone (:info "info") (:good "check") (:warn "warning") (:bad "warning"))
                       :face face))
           (apply #'block :width :fill :gap 4
                  (when title (text (run title :bold t)))
                  body))))

(defun ui-state (icon tone title &key words said busy)
  "How a thing stands, for the top of its page: TITLE beside ICON in TONE's colour, WORDS
under it, and SAID under both, in a box of its colour, what it has to say for itself, as
a program said it. BUSY turns a wheel in the place of ICON."
  (let ((face (%ui-tone tone)))
    (block :width :fill :gap 10
           (block :dir :row :align :center :gap 10 :width :fill
                  (text (icon (if busy "spinner" icon) :spin busy :size 120 :face (or face "secondary")))
                  (block :width :fill :gap 2
                         (ui-label title :bold t :face (or face "text"))
                         (when words (ui-aside words))))
           (when said
             (block :width :fill :corners :card :pad '(7 11) :background "card" :border (or face "line")
                    (text (run said :family :mono)))))))

(defun ui-section (title open toggle &rest body)
  "BODY under TITLE, which shows and hides it. OPEN is whether it is shown, and TOGGLE a
function that changes that and draws the page again. `:count' is how many things are in
it, said as (3), `:actions' what is at the far end of the title, and `:inset' how far BODY is set in,
24 points unless it is said."
  (multiple-value-bind (keys body) (%ui-split body)
    (let ((count (getf keys :count)) (inset (getf keys :inset 24)))
      (block :width :fill :gap (if (zerop inset) 2 8)
             (block :dir :row :align :center :gap 6 :width :fill :pad '(6 8) :corners :control :item t :tag toggle
                    (text (icon (if open "chevron-down" "chevron-right") :face "tertiary"))
                    (text :lines 1 (run title :bold t :face "heading-2")
                          (when count (run (format nil " (~a)" count) :face "secondary")))
                    (when (getf keys :actions) (list (ui-space) (getf keys :actions))))
             (when open
               (apply #'block :width :fill :pad (list 0 0 (if (zerop inset) 0 4) inset)
                      :gap (if (zerop inset) 0 8) body))))))

(defun ui-branch (depth open tag &rest contents)
  "A row of a tree, DEPTH deep: CONTENTS after an arrow which says whether it is OPEN, T
or NIL, or after the room for one where there is nothing in it, `:leaf'. A line comes down
from each row it is under. TAG is what `RET' and a click do. Put the rows of a tree one
after another with no gap between them."
  (block :dir :row :align :stretch :width :fill :pad '(0 8) :corners :control :item t :tag tag
         (loop repeat depth
               collect (block :width 16 :align :center :shrink nil
                              (rect :width 1 :height :fill :fill "line")))
         (block :dir :row :align :center :gap 8 :width :fill :pad '(3 0)
                (block :width 14 :align :center
                       (if (eq open :leaf)
                           (rect :width 14 :height 1)
                           (text (icon (if open "chevron-down" "chevron-right") :size 80 :face "tertiary"))))
                contents)))

(defun ui-notice (icon title words &rest nodes)
  "Something to say in the middle of a page: an ICON, TITLE, WORDS, and NODES under them."
  (apply #'block :width :fill :align :center :pad '(56 24) :gap 10
         (block :corners :card :background "control" :pad 12
                (text (icon icon :size 180 :face "secondary")))
         (rect :height 2)
         (text :align :center (run title :size 120 :bold t))
         (block :width :fill :max-width 420
                (text :align :center (run words :face "secondary")))
         (when nodes (rect :height 4))
         nodes))

(defun ui-empty (icon title words &rest actions)
  "A page or a part of one with nothing on it: what would be here, and ACTIONS, the
buttons that would put it there."
  (ui-notice icon title words
             (when actions (apply #'block :dir :row :wrap t :gap 8 :align :center actions))))

;;; --- controls ---------------------------------------------------------------

(defun ui-button (words &key tag icon key (kind :secondary) help busy disabled)
  "A button that does TAG. KIND is `:primary', for the one thing a page is for,
`:secondary', or `:quiet', which is only words until it is pointed at. KEY is the key
that does the same. WORDS may be NIL, with an ICON and a HELP that says what it does.
BUSY is while it is doing it: a wheel turns in the place of the icon. DISABLED is while
there is nothing for it to do, when it is grey and does nothing."
  (let ((face (cond (disabled "tertiary") ((eq kind :primary) "on-accent")
                    ((eq kind :secondary) "text") (t "secondary"))))
    (block :dir :row :align :center :gap 7 :corners :control
           :pad (if words '(6 12) '(6 7))
           :background (cond ((eq kind :quiet) nil) ((and (eq kind :primary) (not disabled)) "accent") (t "control"))
           :border (unless (eq kind :quiet) "line")
           :tag (unless (or busy disabled) tag) :help (or help "")
           (cond (busy (text (icon "spinner" :spin t :face face)))
                 (icon (text (icon icon :face face))))
           (when words (text (run words :bold (eq kind :primary) :face face)))
           (when key (ui-key key)))))

(defun ui-act (icon tag help)
  "A small quiet button among other things on a row, no higher than their words: ICON, and
HELP, which says what it does."
  (block :pad '(1 4) :corners :control :tag tag :help help
         (text (icon icon :size 90 :face "secondary"))))

(defun ui-tools (&rest tools)
  "What can be done to one thing, as buttons side by side: a debugger's stepping. Each of
TOOLS is (ICON TAG &key HELP KEY TONE DISABLED BUSY), or NIL for a little room between two
groups. HELP is what its tooltip says, KEY, the key that does the same, is written after
its shape, and TONE is the shape's colour. One that is DISABLED stays where it was, grey:
buttons that come and go cannot be learned. Where there is no room they go on below."
  (apply #'block :dir :row :wrap t :gap 3 :align :center :width :fill
         (loop for tool in tools
               collect (if (null tool)
                           (rect :width 3 :height 1)
                           (destructuring-bind (icon tag &key help key tone disabled busy) tool
                             (block :dir :row :align :center :gap 5 :corners :control :pad '(4 6)
                                    :background "control" :border "line"
                                    :tag (unless (or disabled busy) tag) :help (or help "")
                                    (text (icon (if busy "spinner" icon) :spin busy
                                                :face (cond (disabled "tertiary") (tone (%ui-tone tone)) (t "text"))))
                                    (cond ((null key) nil)
                                          ;; The colour of a key is for one that would do something.
                                          (disabled (text :lines 1 (run key :size 88 :bold t :face "tertiary")))
                                          (t (ui-key key)))))))))

(defun ui-switch (on tag &key help)
  "Whether something is on, `[x]' or `[ ]' as org and a transient have it, and TAG to change
it. HELP says what it is."
  (block :corners :control :pad '(1 2) :tag tag :help (or help "")
         (text :lines 1 (run "[" :face "secondary")
               (run (if on "x" (string (code-char 160))) :bold t :face "accent")
               (run "]" :face "secondary"))))

(defun %ui-choice (choice current face)
  "One of CHOICES in `ui-tabs' or `ui-segments': (WORDS TAG &key ICON TONE COUNT KEY HELP).
FACE is for the words of the CURRENT one."
  (destructuring-bind (words tag &key icon tone count key (help key)) choice
    (values (list (when icon
                    (text (icon icon :face (cond ((and current (equal face "on-accent")) face)
                                                 (tone (%ui-tone tone))
                                                 (current "accent")
                                                 (t "tertiary")))))
                  (when words
                    (text :lines 1 (run words :bold current :face (if current face "secondary"))))
                  (when count (text (run (princ-to-string count) :size 80 :ground :chip))))
            tag help)))

(defun ui-tabs (current choices)
  "The parts of a page, CURRENT being the one shown, counted from 0. Each of CHOICES is
(WORDS TAG), with `:icon' and its `:tone', `:count' and `:key', the key that goes there,
which its tooltip says unless there is a `:help'. WORDS may be NIL where there is an icon.
The theme says what marks the current one."
  (apply #'block :dir :row :gap 2 :strip (list :tabs current)
         (loop for choice in choices for n from 0
               collect (multiple-value-bind (words tag help) (%ui-choice choice (= n current) "text")
                         (block :dir :row :align :center :gap 6 :pad '(8 11 10 11) :corners :control
                                ;; Where there is no room, what is not looked at
                                ;; is cut short first.
                                :shrink (/= n current) :min-width 44 :tag tag :help (or help "")
                                words)))))

(defun ui-segments (current choices)
  "One of a few, side by side in one control: CURRENT, which is a solid block of the
accent, and CHOICES as `ui-tabs' has them."
  (apply #'block :dir :row :corners :control :background "control" :pad 2 :strip (list :segments current)
         (loop for choice in choices for n from 0
               collect (multiple-value-bind (words tag help) (%ui-choice choice (= n current) "on-accent")
                         (block :dir :row :align :center :gap 6 :pad '(4 11) :corners :control
                                :tag tag :help (or help "")
                                words)))))

(defun ui-input (&rest args)
  "The box that the buffer's own text is typed in, with ARGS beside it: `text-area' has
the keywords. It is as tall as what is in it."
  (multiple-value-bind (keys nodes) (%ui-split args)
    (block :dir :row :gap 8 :pad '(7 10) :width :fill :corners :control :background "sunken" :border "line"
           (block :width :fill (apply #'text-area keys))
           nodes)))

(defun ui-field (&rest args)
  "The page's filter, which `/' goes into: a box with what is typed. The page has to be
given a `:placeholder'."
  (apply #'block :dir :row :align :center :gap 8 :pad '(6 10) :width :fill :corners :control
         :background "sunken" :border "line" :tag 'scene-search
         (text (icon "search" :face "tertiary"))
         (block :width :fill (text :lines 1 (field-run)))
         args))

;;; --- things said with a shape ------------------------------------------------

(defun ui-progress (done total &key (tone :accent) (width :fill))
  "How much of TOTAL is DONE, as a bar."
  (let ((part (if (plusp total) (round (* 100 (min done total)) total) 0)))
    (block :width width :height 6 :corners :pill :background "control"
           (when (plusp part)
             (block :width (pct part) :height 6 :corners :pill :background (%ui-tone tone))))))

;;; --- lists and tables ---------------------------------------------------------
;;;
;;; COLUMNS is a list of (WIDTH CONTENT &key TITLE ALIGN ABOVE). WIDTH is points, or
;;; `:fill' for what the others leave; ABOVE is the width of window under which the
;;; column is left out. The same list makes the headings, which are above the part of
;;; the page that scrolls.

(defun %ui-columns (columns contents)
  "CONTENTS, a node to a column, in a row as COLUMNS says."
  (loop for (width nil . keys) in columns
        for content in contents
        collect (block :dir :row :width width :above (or (getf keys :above) 0)
                       :justify (or (getf keys :align) :start) :align :center
                       content)))

(defun ui-headings (columns)
  "The titles of COLUMNS, for above a `ui-list' or in a `ui-table'."
  (apply #'block :dir :row :gap 12 :pad '(6 12) :width :fill
         (%ui-columns columns
                      (loop for (nil nil . keys) in columns
                            collect (ui-label (or (getf keys :title) "") :size 88 :face "tertiary")))))

(defun ui-list (table columns &key tag search keep (height 16))
  "Every row of TABLE, a number `scene-table' answered, however many there are. The
CONTENT of each of COLUMNS is a `cell', or a list of them and of `run's. TAG is a
function of a row's number; SEARCH and KEEP are what `rows' takes."
  (rows table :height height :search search :keep keep :tag tag
        :template (apply #'block :dir :row :align :center :gap 12 :pad '(0 12) :width :fill
                         (%ui-columns columns
                                      (loop for (nil content) in columns
                                            collect (apply #'text :lines 1
                                                           (if (listp content) content (list content))))))))

(defun ui-table (columns rows)
  "A few ROWS, built here: each a list of nodes, one to a column, after a function to
make the row an item that does it, or NIL. COLUMNS as for `ui-list', with no content."
  (block :width :fill
         (ui-headings columns)
         (ui-divider)
         (loop for (tag . contents) in rows
               collect (apply #'block :dir :row :align :center :gap 12 :pad '(8 12) :width :fill
                              :corners :control :item (and tag t) :tag tag
                              (%ui-columns columns contents)))))

(defun ui-cells (rows &key head mark)
  "A table to be read: ROWS, each a list of cells and a cell a list of `run's, in columns as
wide as what is in them. Where there is no room for that a short column still has what it
needs and the long ones share the rest. HEAD is the rows of titles, if it has any. MARK is
a row to light up, counted from 0, and the part called \"mark\" that `scene-goto' goes to."
  (flet ((lines (rows &optional mark)
           (loop for cells in rows
                 for n from 0
                 collect (apply #'block :dir :row :gap 20 :width (pct 100) :pad '(3 4)
                                :name (when (eql n mark) "mark")
                                :background (when (eql n mark) "region")
                                (loop for runs in cells
                                      collect (block (if runs (apply #'text :leading 16 runs) (rect :height 1))))))))
    (apply #'block :table t :width :fill
           (append (lines head) (when head (list (ui-divider))) (lines rows mark)))))

;;; --- code ----------------------------------------------------------------------

(defun ui-highlight (code language)
  "CODE as a list of lines, each a list of `run's in the colours of LANGUAGE."
  (let ((spans (and language (highlight language code)))
        (at 0))
    (flet ((piece (from to face) (run (subseq code from to) :family :mono :size 94 :face face)))
      (loop for line in (split-string code #\Newline)
            for end = (+ at (length line))
            collect (or (let ((i at) (out nil))
                          (loop for (a b face) in spans
                                do (let ((a (max a i)) (b (min b end)))
                                     (when (< a b)
                                       (when (< i a) (push (piece i a nil) out))
                                       (push (piece a b face) out)
                                       (setf i b))))
                          (when (< i end) (push (piece i end nil) out))
                          (nreverse out))
                        (list (run " " :family :mono :size 94)))
            do (setf at (1+ end)
                     spans (member-if (lambda (s) (> (second s) at)) spans))))))

(defun ui-code (code &key language title numbers mark on-line actions)
  "CODE in a panel, coloured as LANGUAGE. TITLE and ACTIONS, some buttons, are along its
top; NUMBERS puts the lines' numbers beside them, from 1 or from the number given. MARK is
a line to light up. ON-LINE is a function of a line's number that answers what clicking it
does, a function, or NIL."
  (let ((first (if (integerp numbers) numbers 1)))
    (block :width :fill :corners :card :background "sunken" :border "line"
           (when (or title actions)
             (block :dir :row :align :center :gap 8 :width :fill :pad '(7 10 7 14)
                    (ui-label (or title "") :size 88 :face "secondary")
                    (ui-space)
                    actions))
           (when (or title actions) (ui-divider))
           (block :width :fill :pad '(10 1)
                  (loop for runs in (ui-highlight code language)
                        for n from first
                        collect (block :dir :row :gap 14 :width :fill :pad '(1 14)
                                       :background (when (eql n mark) "error") :tint 14
                                       :tag (when on-line (funcall on-line n))
                                       (when numbers
                                         (block :width 22
                                                (text :align :end
                                                      (run (princ-to-string n) :family :mono :size 88
                                                           :face (if (eql n mark) "error" "tertiary")))))
                                       (block :width :fill (apply #'text runs))))))))

(defun ui-diff (old new &key lines)
  "What a change takes away and what it puts there, with the lines of both that stay the
same once. LINES is the most to show of each, for a question that has to fit: how many
more there are is said."
  (let* ((old (split-string old #\Newline)) (new (split-string new #\Newline))
         (most (min (length old) (length new)))
         (head (or (mismatch old new :test #'string=) most))
         (tail (let ((back (mismatch (reverse old) (reverse new) :test #'string=)))
                 (min (or back most) (- most head)))))
    (flet ((side (mark face from)
             (let* ((n (length from)) (cut (if (and lines (> n lines)) lines n)))
               (append (loop for line in from repeat cut
                             collect (text (run (format nil "~a ~a" mark line) :family :mono :size 94 :face face)))
                       (when (< cut n)
                         (list (ui-label (format nil "  and ~d more" (- n cut)) :size 88 :face "tertiary")))))))
      (block :width :fill :corners :card :background "sunken" :border "line" :pad '(10 14) :gap 2
             (side " " "secondary" (subseq old 0 head))
             (side "-" "git-removed" (subseq old head (- (length old) tail)))
             (side "+" "git-added" (subseq new head (- (length new) tail)))
             (side " " "secondary" (last old tail))))))

;;; --- the page itself -------------------------------------------------------------

(defun ui-bar (&rest args)
  "A strip across the top of a page or its foot: ARGS in a row."
  (apply #'block :dir :row :align :center :gap 8 :pad '(10 16) :width :fill args))

(defparameter *ui-aside* 760
  "How wide a window has to be, in points, for a page to have its `:aside' beside it.")

(defun ui-page (&rest args)
  "A page of an application: ARGS down a column that scrolls, under a header that does
not. For `scene-set'.

`:header' and `:footer' are what stays: a `ui-bar', or a list of them. `:aside' is nodes
for a column at the left, a list of contents, with a scroll of its own and there only when
there is room for it beside the rest. `:width' is how wide the main column may be, 760
points unless it is said, and `:fill' for a list. `:pad' is the air round it. `:scroll
:end' is for one that more is added to, and stays at its end. The rest, `:placeholder',
`:select' and so on, is `page''s."
  (multiple-value-bind (keys body) (%ui-split args)
    (let ((header (getf keys :header)) (footer (getf keys :footer)) (aside (getf keys :aside))
          (width (getf keys :width 760)) (scroll (getf keys :scroll t)) (pad (getf keys :pad '(20 24 40 24))) (gap (getf keys :gap 14)))
      (dolist (k '(:header :footer :aside :width :scroll :pad :gap)) (remf keys k))
      (apply #'page
             (append keys
                     (list (block :width :fill :height :fill
                                  header
                                  (when header (ui-divider))
                                  ;; The other way round, for the page is what the keys
                                  ;; scroll and that is the first thing that does.
                                  (block :dir :row :reverse t :width :fill :height :fill :align :stretch
                                         (block :scroll scroll :width :fill :height :fill :align :center
                                                (apply #'block :width :fill :max-width (if (eq width :fill) 0 width)
                                                       :pad pad :gap gap body))
                                         (when aside (block :width 1 :height :fill :above *ui-aside* :background "line"))
                                         (when aside
                                           (apply #'block :scroll t :width 248 :height :fill :above *ui-aside*
                                                  :pad '(12 8 24 8) :gap 1 aside)))
                                  (when footer (ui-divider))
                                  footer)))))))

;;; None of the builders is a command: they take `&rest' and so *look*
;;; zero-argument to the introspection `refresh-commands' does, and running one
;;; by hand builds a string nobody sees. The same lever `rpc.lisp' uses for
;;; `jobj' and `jarr', and only bound when this file is loaded from a config.
;;;
;;; `scene-set' is deliberately not in the list. Called with no argument it takes
;;; the page down, which is exactly what you want from `M-x' when a mode has left
;;; one up and you would like the text back.
(when (boundp '*hidden-commands*)
  (dolist (n '("text-area" "scene-words" "block" "text" "run" "rect" "page" "field-run" "tally-run" "scene-scroll" "window-pixel-size"
               "scene-text" "scene-next" "scene-previous" "scene-down" "scene-up" "scene-top"
               "scene-bottom" "scene-activate" "scene-search" "ui-row" "ui-column" "ui-text" "ui-card"
               "ui-item" "ui-divider" "ui-field" "ui-input" "ui-spinner" "ui-page" "ui-bar" "ui-chips"))
    (pushnew n *hidden-commands* :test #'string=)))
