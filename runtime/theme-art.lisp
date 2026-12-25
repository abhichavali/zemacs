;;;; theme-art.lisp — the kit a theme draws its animation with
;;;;
;;;; A theme file ends with one `theme-art' form. It says which faces colour
;;;; which characters, how long a frame stays up, and how to draw the frames:
;;;;
;;;;   (theme-art (:ms 110 :colors (("|'" "accent") ("_=" "comment")))
;;;;     (art-frames 24 (lambda (c f)
;;;;                      (art-fall c f 24 40 "|'" :speed 2)
;;;;                      (art-text c 0 7 "________________"))))
;;;;
;;;; The editor asks for the frames once somebody can see the dashboard, a few
;;;; milliseconds' worth at a time (`%draw-theme-art'), and then plays them by
;;;; itself. Nothing here runs while they play. It is also why a picture must be
;;;; a loop: frame N is followed by frame 0. Everything below that moves takes the
;;;; frame F and the count N, and moves a whole number of laps in N frames.
;;;;
;;;; A picture stands where the logo would, 56 columns by 8 rows. With `:full t'
;;;; it is the whole dashboard instead, drawn for the window it is in: the size
;;;; is in `*art-width*' and `*art-height*', and `*art-menu*' is the rectangle
;;;; the menu keeps, where nothing is drawn. Something can stand on it.
;;;;
;;;; Colour goes with the character, which is all most pictures need. Two figures
;;;; that must differ and be drawn with the same strokes take an ink each: name
;;;; the faces in `:inks', and bind `*art-ink*' to one's number to draw in it.
;;;;
;;;; A picture can also be a game. `:play 33' says that a frame of it stays up 33
;;;; milliseconds, and `art-frames' takes the function that plays it: see there.
;;;; `i' on the dashboard starts it, Escape leaves, and the loop goes on. This is
;;;; the one thing here that runs while it is on screen, so it has a frame's time
;;;; to do it in and not a slice's worth of slices.
;;;;
;;;; Plain ASCII only. Block and braille characters come out as the wrong glyph
;;;; in a font that is missing some of them, which is the reason the dashboard
;;;; gave up its old lettering.
;;;;
;;;; Functions, not macros, apart from `theme-art' itself: the frames are drawn
;;;; by the bytecode interpreter, and a closure over a canvas is as fast as
;;;; anything cleverer.

(in-package :zemacs)

(defparameter *art-width* 56
  "Columns in a theme's picture; the dashboard's, while a `:full' one is drawn.")
(defparameter *art-height* 8
  "Rows in a theme's picture. Eight, because the menu under it is what the
dashboard is for and a taller picture pushes that off a small window. The whole
dashboard's rows, while a `:full' one is drawn.")

(defparameter *art-menu* nil
  "While a `:full' picture is drawn, the cells it cannot have: (X Y WIDTH HEIGHT).
The menu is in there, with a clear margin round it.")

(defvar *theme-art* nil
  "What the theme being loaded said about its picture: (MS COLORS THUNK FULL INKS PLAY).")

(defvar *art-ink* 0
  "Which of the theme's `:inks' to draw in, counted from 1, whatever the
character. 0 leaves the colour to the character.")

(defmacro theme-art ((&key (ms 110) colors full inks play) &body frames)
  "Give the theme being loaded its animation.
MS is how long each frame stays up. COLORS is a list of (CHARACTERS FACE);
a character in none of them is drawn in the `comment' face. INKS is a list of
faces for `*art-ink*' to choose from. FULL makes it the
whole dashboard rather than a picture above the menu. PLAY is for a picture that
is also a game: how long a frame of that stays up. FRAMES ends in the
`art-frames' that draws it, and is run again for a window of another size."
  `(setf *theme-art* (list ,ms ',colors (lambda () ,@frames) ,full ',inks ,play)))

;;; ---------------------------------------------------------------------------
;;; The canvas

;;; A canvas is the finished string, line breaks and all, so there is nothing to
;;; assemble at the end: writing 40 frames out a character at a time was most of
;;; a 150 ms theme.
(defun art-frames (n draw &key play)
  "A picture of N frames. DRAW gets a blank canvas and a frame's number, and puts
that frame on it. It is not called here but by `%draw-theme-art', a few frames
at a time, so anything worth doing once belongs outside of it. Frames are drawn
once each and in order, so DRAW may remember where the last one left off.

PLAY is the game in the picture, for a theme that said `:play'. It is called for
each frame with a blank canvas, whether this is a new game, the keys pressed since
the last frame and the keys held down now, both lists of names as `define-key'
spells them. It draws the frame and answers true, or NIL when the game is over.
A window that changes size gets a new PLAY in the middle of a game, so what has
to last belongs in a variable of the theme's and not in the closure."
  (list n draw play))

(defun %art-blank ()
  ;; An inked character does not fit in a base one, and a string of those is a
  ;; quarter of the size to copy.
  (let ((blank (make-string (1- (* *art-height* (1+ *art-width*)))
                            :initial-element #\Space
                            :element-type (if (fifth *theme-art*) 'character 'base-char))))
    (loop for i from *art-width* below (length blank) by (1+ *art-width*)
          do (setf (char blank i) #\Newline))
    blank))

(defun art-stills (n draw)
  "A list of N canvases drawn once each, by DRAW as `art-frames' would call it."
  (loop for f below n collect (let ((c (%art-blank))) (funcall draw c f) c)))

(defun art-still (draw)
  "One canvas drawn once: the part of a picture that does not move. Each frame
begins with `(replace c still)', which costs next to nothing beside drawing it
again."
  (first (art-stills 1 draw)))

(defvar *art-reel* nil
  "The picture being drawn: (STAGE COUNT DRAW BLANK NEXT), or NIL before the
editor has asked for any of it. STAGE is the size it is being drawn for.")

(defparameter *art-slice* 8
  "Milliseconds of drawing to do before letting the image get on with something
else. A key you press waits for the slice it lands in, and no longer.")

(defun %draw-theme-art (&optional (width 56) (height 8) menu)
  "Draw some more of the theme's picture and hand it to the editor.

The editor calls this, and calls it again when the frames have landed until it
has them all. A different size than last time starts the picture over; asking
once it is finished does nothing. A picture that errors costs the theme its
picture and nothing else, with the reason in the message log."
  ;; A picture is asked for by its kind, and a question can be overtaken by a
  ;; `load-theme'. A `:full' picture drawn without a menu would be an error, and
  ;; the theme would lose it for a question about the one before.
  (when (and *theme-art* (eq (null menu) (null (fourth *theme-art*))))
    (handler-case
        (let ((*art-width* width) (*art-height* height) (*art-menu* menu)
              (stage (list width height menu)))
          (unless (equal stage (first *art-reel*))
            (destructuring-bind (n draw &optional play) (funcall (third *theme-art*))
              (declare (ignore play))
              (setf *art-reel* (list stage n draw (%art-blank) 0))))
          (destructuring-bind (n draw blank from) (rest *art-reel*)
            (when (< from n)
              (let ((stop (+ (get-internal-real-time)
                             (floor (* *art-slice* internal-time-units-per-second) 1000)))
                    (f from))
                (%do "theme-frames"
                     (with-output-to-string (s)
                       (loop (let ((c (copy-seq blank)))
                               (funcall draw c f)
                               (write-char #\Page s)
                               (write-string c s))
                             (incf f)
                             (when (or (>= f n) (>= (get-internal-real-time) stop))
                               (return))))
                     from n)
                (setf (fifth *art-reel*) f)))))
      (error (e)
        (message (format nil "theme-art: ~a" e))
        (setf *theme-art* nil)
        (%do "theme-frames" "" 0 0))))
  ;; What this answers, `eval-string' says in the status line.
  nil)

(defvar *art-live* nil
  "The game being played: (STAGE . PLAY), PLAY as `art-frames' was given it.")

(defun %play-theme-art (new pressed held &optional (width 56) (height 8) menu)
  "One frame of the game in the theme's picture, handed to the editor.

The editor calls this when a frame is due and the last has arrived. Every call
answers with exactly one `theme-play', which is what it waits for. A game that
errors is over, with the reason in the message log."
  (let ((frame nil))
    (when (and (sixth *theme-art*) (eq (null menu) (null (fourth *theme-art*))))
      (handler-case
          (let ((*art-width* width) (*art-height* height) (*art-menu* menu)
                (stage (list width height menu)))
            ;; Closures of its own, not the loop's: both remember the frame before.
            (unless (equal stage (first *art-live*))
              (setf *art-live* (cons stage (third (funcall (third *theme-art*))))))
            (let ((c (%art-blank)))
              (when (funcall (rest *art-live*) c new pressed held)
                (setf frame c))))
        (error (e) (message (format nil "theme-art: ~a" e)))))
    (%do "theme-play" (or frame "") (if frame 1 0) 0))
  nil)

(defun art-inked (char ink)
  "CHAR as a canvas holds it in INK. For a theme that writes to one itself."
  (if (or (eql ink 0) (char= char #\Space)) char (code-char (+ (char-code char) (* 128 ink)))))

(defun art-put (c x y char)
  "CHAR at column X, row Y, in `*art-ink*'; off the canvas is off the canvas."
  (let ((x (floor x)) (y (floor y)))
    (when (and (< -1 x *art-width*) (< -1 y *art-height*))
      (setf (char c (+ x (* y (1+ *art-width*)))) (art-inked char *art-ink*)))))

(defun art-text (c x y string)
  "STRING from column X. Its spaces are transparent."
  (loop for ch across string for i from (floor x)
        unless (char= ch #\Space) do (art-put c i y ch)))

(defun art-sprite (c x y lines)
  "LINES, top first, with their top left corner at X, Y.
The spaces *before* a line's first character are transparent and the ones inside
it are not, so a figure hides the rain behind it without a box around it."
  (loop for line in lines for row from (floor y)
        do (let ((from (or (position #\Space line :test-not #'char=) (length line))))
             (loop for i from from below (length line)
                   do (art-put c (+ (floor x) i) row (char line i))))))

;;; ---------------------------------------------------------------------------
;;; Time and chance

(defun art-rand (i &optional (seed 0))
  "A number in [0, 1) that is always the same for I and SEED. Not `random': the
same star has to be in the same place in every frame."
  (let ((h (logand (+ (* (+ i 1) 374761393) (* (+ seed 1) 668265263)) #xffffffff)))
    (setf h (logand (* (logxor h (ash h -13)) 1274126177) #xffffffff))
    (/ (logand (logxor h (ash h -16)) #xffff) 65536.0)))

;;; ECL's `pi' is a long float, and one of those in an expression makes all of it
;;; long arithmetic. Named once here, in the width a column number needs.
(defparameter +art-turn+ (coerce (* 2 pi) 'single-float) "One lap, in radians.")

(defun art-wave (f n &key (laps 1) (offset 0))
  "A sine that comes back to where it started after N frames, from -1 to 1.
OFFSET is in laps, so 1/4 is a quarter turn ahead."
  (sin (* +art-turn+ (+ offset (/ (* laps f) (float n))))))

(defun art-step (f n items)
  "The one of ITEMS (a list or a string) to show at frame F: each gets an equal
share of the N frames. Repeat an item to hold it longer."
  (elt items (floor (* (length items) (mod f n)) n)))

;;; ---------------------------------------------------------------------------
;;; Weather, and other things there are many of

(defun art-fall (c f n count chars &key (speed 1) (sway 0) (slant 0) (seed 0)
                                        (top 0) (bottom *art-height*))
  "COUNT particles falling: rain, snow, petals, embers (SPEED below zero rises).
Each crosses the rows from TOP to BOTTOM SPEED times in N frames, some of them
a lap faster. SWAY is how many columns it swings, SLANT how many it is blown
per row."
  (let ((h (- bottom top)))
    (dotimes (i count)
      (let* ((lap (if (< (art-rand i (+ seed 3)) 0.3) (+ speed (signum speed)) speed))
             (y (mod (+ (* h (art-rand i (+ seed 1))) (/ (* f h lap) (float n))) h))
             (x (+ (* *art-width* (art-rand i (+ seed 2)))
                   (* slant y)
                   (* sway (art-wave f n :offset (art-rand i (+ seed 4)))))))
        (art-put c (mod (floor x) *art-width*) (+ top (floor y))
                 (char chars (floor (* (length chars) (art-rand i (+ seed 5))))))))))

(defun art-stars (c f n count chars &key (seed 0) (top 0) (bottom *art-height*))
  "COUNT fixed points that twinkle through CHARS, each on its own beat.
A space in CHARS is a beat spent dark."
  (dotimes (i count)
    (let ((ch (char chars (mod (floor (+ (* (length chars) (art-rand i (+ seed 3)))
                                         (/ (* f (length chars)) (float n))))
                               (length chars)))))
      (unless (char= ch #\Space)
        (art-put c (* *art-width* (art-rand i (+ seed 1)))
                 (+ top (* (- bottom top) (art-rand i (+ seed 2)))) ch)))))

(defun art-drift (c f n y string &key (laps 1) (from 0))
  "STRING sliding along row Y and round again, LAPS times in N frames (below
zero goes left). STRING may be a list of lines, which move together. The path is
wider than the canvas by the string, so it leaves before it comes back."
  (let* ((lines (if (listp string) string (list string)))
         (wide (reduce #'max (mapcar #'length lines)))
         (path (+ *art-width* wide)))
    (art-sprite c (- (mod (floor (+ from wide (/ (* f laps path) n))) path) wide) y lines)))

(defun art-sea (c f n y chars &key (swell 1.0) (length 16) (laps 1) (fill nil))
  "A wave crossing the canvas around row Y, SWELL rows high and LENGTH columns
from crest to crest. CHARS is written along the crest; FILL, a character, floods
what is under it. Whole crests only fit when LENGTH divides the canvas's width,
which nothing here needs: the loop closes in time, not in space."
  (dotimes (x *art-width*)
    (let ((top (+ y (* swell (sin (* +art-turn+ (- (/ x (float length)) (/ (* laps f) (float n)))))))))
      (art-put c x (round top) (char chars (mod x (length chars))))
      (when fill
        (loop for row from (1+ (round top)) below *art-height*
              do (art-put c x row fill))))))

(defun art-field (c chars fn &key (top 0) (bottom *art-height*))
  "Paint every cell from a function: FN of a column and a row answers 0 to 1,
which picks from CHARS, faintest first. Fire, fog, plasma, a sunset. The one
costly thing here, at one call a cell a frame: keep FN short and N small."
  (loop with last = (1- (length chars))
        for y from top below bottom
        do (dotimes (x *art-width*)
             (let ((ch (char chars (max 0 (min last (floor (* (length chars) (funcall fn x y))))))))
               (unless (char= ch #\Space) (art-put c x y ch))))))
