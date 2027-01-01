;;;; graphics.lisp — drawing: shapes, gradients, shadows, glass, motion, shaders.
;;;;
;;;; A page of `gui.lisp' is boxes and words. This is the rest of what a browser
;;;; gives a page: `canvas', a drawing in a page; the looks of a `block', which are
;;;; what CSS puts on a box; and `backdrop-paint', a drawing behind the text.
;;;; `docs/graphics.org' is the account of it with examples, and `M-x
;;;; graphics-gallery' shows every one of them working.
;;;;
;;;; ** A drawing is data
;;;;
;;;; `block' and `text' are functions, because what is in a page is computed. A
;;;; drawing is a *list*, written with a quote or a backquote, for the same reason:
;;;; a chart is a `loop' that collects `(rect ...)'s, and a list needs no function
;;;; for each kind of shape taking its name out of the language. Nothing in it is
;;;; evaluated, here or in Rust, so anything computed is spliced in with a comma:
;;;;
;;;;   (canvas :units (list 100 (length xs))
;;;;     (loop for x in xs for i from 0
;;;;           collect `(rect 0 ,i ,x 0.8 :radius 0.4 :fill accent)))
;;;;
;;;; Printed once, read once by `crates/lisp/src/graphics.rs', and kept by Rust.
;;;; What moves in it, moves there: the image is never asked for a frame.

(in-package :zemacs)

;;; ---------------------------------------------------------------------------
;;; Printing

(defun %draw-value (x out)
  "X of a drawing, to OUT, as `graphics.rs' reads it."
  (cond ((null x) (write-string "nil" out))
        ((integerp x) (format out "~d" x))
        ;; Never `1.0d0' or `1/3', which are numbers to Lisp and to nobody else.
        ((realp x) (format out "~,4f" x))
        ((stringp x) (write-string (%scene-string x) out))
        ((keywordp x) (format out ":~(~a~)" (symbol-name x)))
        ((symbolp x) (format out "~(~a~)" (symbol-name x)))
        ((functionp x) (write-string (%scene-tag-id x) out))
        ((consp x) (%draw-list x out))
        (t (error "drawing: cannot draw ~s" x))))

(defun %draw-list (form out)
  "FORM in brackets. In a `group' a NIL is dropped and a list of shapes spliced, as
they are in `canvas'; anywhere else they are what they say."
  (write-char #\( out)
  (let ((group (and (symbolp (first form)) (string-equal (first form) "GROUP"))))
    (loop with rest = form and first = t
          while rest
          do (let ((x (pop rest)))
               (cond
                 ((and group (not (keywordp x)) (not first)) (%draw-item x out))
                 (t (unless first (write-char #\Space out))
                    (%draw-value x out)
                    (when (keywordp x)
                      (unless rest
                        (error "drawing: ~s in (~(~a~) ...) has no value after it" x (first form)))
                      (write-char #\Space out)
                      (let ((v (pop rest)))
                        ;; `:tag 'my-command' names a function, not a colour.
                        (if (and (eq x :tag) v)
                            (write-string (%scene-tag-id v) out)
                            (%draw-value v out)))))))
             (setf first nil)))
  (write-char #\) out))

(defun %draw-item (item out)
  "One shape, or a list of them, or NIL for none."
  (cond ((null item))
        ((not (consp item))
         (error "drawing: expected a shape like (rect 0 0 10 10), got ~s" item))
        ((listp (first item)) (dolist (i item) (%draw-item i out)))
        (t (write-char #\Space out) (%draw-list item out))))

(defun %scene-style (style)
  "What `%block-args' gathered of how a `block' looks, in one string."
  (%scene-string (with-output-to-string (out) (%draw-list style out))))

;;; ---------------------------------------------------------------------------
;;; The canvas

(defun canvas (&rest args)
  "A drawing in a page: shapes, given as lists.

  (canvas :width (points 320) :units '(100 40)
    '(rect 0 0 100 40 :radius 6 :fill (linear 90 accent keyword))
    `(text \"hello\" 50 20 :size 12 :anchor middle :sits middle :fill page)
    (when done '(circle 90 10 4 :fill string)))

The shapes are `rect', `circle', `ellipse', `line', `polyline', `polygon', `arc',
`path', `text', `image' and `group', drawn in the order they are written; NIL is left
out and a list of shapes is taken as those shapes. `docs/graphics.org' has what each
takes.

`:width' and `:height' are lengths of the page. `:units (W H)' is how many of its own
units the drawing is across and down: it is made as large as fits, and without
`:height' is as high as that makes it. Without `:units' its numbers are points.

`:transition' is how everything in it goes from one place to another when the page is
drawn again. `:on-hover' and `:on-drag' are functions of X, Y and a phase, in the
drawing's units: `:over' and `:out', or `:down', `:move' and `:up'."
  (let ((head '()) (size '())
        (items (make-string-output-stream)))
    (loop while args
          do (let ((a (pop args)))
               (cond
                 ((not (keywordp a)) (%draw-item a items))
                 ((null args) (error "drawing: ~s in (canvas ...) has no value after it" a))
                 (t (let ((v (pop args)))
                      (cond ((member a '(:width :height))
                             (push (format nil " :~(~a~) ~a" a (%scene-length v)) size))
                            ((member a '(:on-hover :on-drag))
                             (push (format nil " :~(~a~) ~a" a (%scene-tag-id v)) head))
                            ((member a '(:units :transition))
                             (push (with-output-to-string (o)
                                     (format o " :~(~a~) " a)
                                     (%draw-value v o))
                                   head))
                            (t (error "drawing: (canvas ...) has no ~s" a))))))))
    (format nil "(canvas ~a~{~a~})"
            (%scene-string (format nil "(canvas~{~a~}~a)" (nreverse head)
                                   (get-output-stream-string items)))
            (nreverse size))))

(defun display-scale ()
  "How many pixels of the display there are to a point: 2 on a Retina one."
  (/ (or (%query "display-scale" 0 0) 100) 100))

(defun points (n)
  "N points as a length of a page, whose own are pixels: the same size on any display."
  (round (* n (display-scale))))

(defun %scene-point (tag x y phase)
  "Called by the editor when the pointer is on a canvas that asked to know: at X, Y in
its units, PHASE being `:over', `:out', `:down', `:move' or `:up'."
  (let ((k (gethash tag *scene-tags*)))
    (when k
      (handler-case (funcall k x y phase)
        (error (e) (message (format nil "drawing: ~a" e))))))
  nil)

;;; ---------------------------------------------------------------------------
;;; Behind the text

(defun backdrop-paint (&optional paint)
  "Draw PAINT behind the text of every window: a colour, a gradient, an image or a
shader. With no argument there is none.

  (backdrop-paint '(linear 160 \"accent 14%\" page))
  (backdrop-paint '(shader \"embers\" :fps 20 :else (linear page \"accent 10%\")))

A shader by name is `NAME.metal' in `~/.zemacs.d/shaders/', or one that ships. The
setting `backdrop' says \"paint\" while there is one, so choosing another word there takes
it away. Another theme does not, since it was you who chose it."
  (%do "backdrop-paint"
       (if paint (with-output-to-string (o) (%draw-value paint o)) "")
       0 0)
  nil)

;;; ---------------------------------------------------------------------------
;;; The gallery
;;;
;;; The examples are in `graphics-gallery.lisp' as they would be typed, and shown as
;;; they are written there, so what is on the page is what made it.

(defparameter *graphics-gallery-file* "graphics-gallery.lisp"
  "The examples, in the runtime directory. Each begins with a line `;;; TITLE -- what
it shows', and is one form that answers a node.")

(defun %gallery-examples ()
  "The examples, each (TITLE NOTE SOURCE)."
  (let ((path (runtime-file *graphics-gallery-file*)) (all '()) (title nil) (lines '()))
    (flet ((done ()
             (when title
               (push (list (first title) (second title)
                           (string-trim '(#\Newline #\Space) (format nil "~{~a~%~}" (nreverse lines))))
                     all))
             (setf title nil lines '())))
      (dolist (line (split-string (%file-text path) #\Newline))
        (let ((dash (and (eql 0 (search ";;; " line)) (search " -- " line))))
          (cond (dash (done)
                      (setf title (list (subseq line 4 dash) (subseq line (+ dash 4)))))
                (title (push line lines)))))
      (done))
    (nreverse all)))

(defun %gallery-node (source)
  "What SOURCE draws, or a paragraph saying why it draws nothing."
  (handler-case (let ((*package* (find-package :zemacs)))
                  (eval (read-from-string source)))
    (error (e) (text (run (format nil "~a" e) :face "error")))))

(defvar *gallery-tubes*
  '(("Flat" 0 0 0 0) ("Rows" 30 0 0 0) ("Glow" 0 50 0 0) ("Curve" 0 0 35 30) ("All of it" 25 35 20 30))
  "What the buttons on the gallery set: their words, and `screen-scanlines',
`screen-glow', `screen-curve' and `screen-vignette'.")

(defun %gallery-tube (dials)
  (destructuring-bind (rows glow curve corners) dials
    (set-screen-scanlines rows)
    (set-screen-glow glow)
    (set-screen-curve curve)
    (set-screen-vignette corners)))

(defun %gallery-page (examples &aux (wide (< (points 820) (first (window-pixel-size)))))
  (apply #'block :pad (points 28) :gap (points 34) :width (pct 100)
         (block :gap (points 6)
           (text (run "Graphics" :size 150 :bold t :family :mono))
           (text (run "What a page can draw, and the Lisp that drew it." :size 88 :face "comment" :family :mono))
           (rect :height (points 6))
           (block :dir :row :wrap t :gap (points 8) :align :center
             (loop for (words . dials) in *gallery-tubes*
                   collect (let ((dials dials))
                             (block :background "control" :bevel :raised :pad (list (points 4) (points 10))
                                    :tag (lambda () (%gallery-tube dials))
                               (text (run words :size 84 :family :mono)))))
             (text (run "the window behind the glass of a tube" :size 88 :face "comment" :family :mono))))
         (loop for (title note source) in examples
               collect
               (block :gap (points 10) :width (pct 100)
                 (text (run title :bold t :face "heading-2" :family :mono)
                       (run (format nil "  ~a" note) :size 88 :face "comment" :family :mono))
                 (block :dir (if wide :row :column) :gap (points 24) :width (pct 100)
                   (block :width (if wide (points 340) (pct 100)) (%gallery-node source))
                   (apply #'block :width (if wide :fill (pct 100))
                          (loop for line in (split-string source #\Newline)
                                collect (text (run (if (string= line "") " " line)
                                                   :family :mono :size 70 :face "comment")))))))))

(define-derived-mode graphics-gallery-mode nil)

(defun graphics-gallery ()
  "Show what a page can draw, each thing beside the Lisp that made it."
  (create-buffer "*graphics*")
  (scene-set)
  (graphics-gallery-mode)
  (scene-set (%gallery-page (%gallery-examples)))
  nil)

(defun %gallery-scroll (share)
  (scene-scroll (+ (or (scene-scroll) 0) (round (* share (second (window-pixel-size)))))))

(defun graphics-gallery-down () "Scroll the gallery down a little." (%gallery-scroll 0.12))
(defun graphics-gallery-up () "Scroll the gallery up a little." (%gallery-scroll -0.12))
(defun graphics-gallery-page-down () "Scroll the gallery down half a window." (%gallery-scroll 0.5))
(defun graphics-gallery-page-up () "Scroll the gallery up half a window." (%gallery-scroll -0.5))
(defun graphics-gallery-top () "Go to the top of the gallery." (scene-scroll 0))
(defun graphics-gallery-bottom () "Go to the end of the gallery." (scene-scroll 10000000))
(defun graphics-help () "How to draw." (help "Drawing"))

(loop for (key command) on
      '("j" "graphics-gallery-down"      "k" "graphics-gallery-up"
        "C-d" "graphics-gallery-page-down" "C-u" "graphics-gallery-page-up"
        "g g" "graphics-gallery-top"     "G" "graphics-gallery-bottom"
        "g r" "graphics-gallery"         "q" "kill-buffer"
        "?" "graphics-help"              "SPC m ?" "graphics-help")
      by #'cddr
      do (define-mode-key 'graphics-gallery-mode key command))

;;; They take `&rest' or `&optional', and none is something to run by hand.
(when (boundp '*hidden-commands*)
  (dolist (n '("canvas" "backdrop-paint" "display-scale"))
    (pushnew n *hidden-commands* :test #'string=)))
