;;;; github-dark — something keeps eating my streak
;;;;
;;;; GitHub's dark default, from the Primer palette.
;;;;
;;;; The colours github.com paints code with: red keywords, purple functions, blue
;;;; constants, pale-blue strings and orange types on the #0d1117 canvas. Comments
;;;; are upright, as upstream has them.
;;;;
;;;; Load it from your init.lisp, or pick it with `M-x theme' / `SPC t t':
;;;;
;;;;   (load-theme "github-dark")
;;;;
;;;; Every face zemacs has is set below, so nothing survives from whatever was
;;;; loaded before. The modeline pair is chosen for a *flat* bar — one surface
;;;; step off the ground for the focused window, and a quieter one for the rest —
;;;; rather than for the bevelled strip the older ports were tuned against.
;;;;
;;;; Values are `primer/github-vscode-theme' (src/theme.js) over the
;;;; `@primer/primitives' 7.10 dark scale it pins, with that theme's own
;;;; overrides: body text #e6edf3 and accent #2f81f7. `match' and `region' are
;;;; translucent fills composited onto the canvas, since a face here is opaque:
;;;; `match' is the theme's find highlight (yellow-1 at 50%), `region' is
;;;; Primer's `codemirror.selectionBg' (blue-4 at 40%), the selection github.com's
;;;; own editor draws, chosen over the VS Code theme's fainter accent at 20%.
;;;; Not upstream's: one heading colour (blue-2) becomes three, the extra two
;;;; from the same scale, and the modeline pair (see above).

(in-package :zemacs)

(let (
      (canvas    '(0.051 0.067 0.090))  ; #0d1117
      (inset     '(0.004 0.016 0.035))  ; #010409
      (subtle    '(0.086 0.106 0.133))  ; #161b22
      (border    '(0.188 0.212 0.239))  ; #30363d
      (fg        '(0.902 0.929 0.953))  ; #e6edf3
      (fg2       '(0.788 0.820 0.851))  ; #c9d1d9
      (muted     '(0.545 0.580 0.620))  ; #8b949e
      (faint     '(0.431 0.463 0.506))  ; #6e7681
      (red       '(1.000 0.482 0.447))  ; #ff7b72
      (purple    '(0.824 0.659 1.000))  ; #d2a8ff
      (orange    '(1.000 0.651 0.341))  ; #ffa657
      (blue      '(0.475 0.753 1.000))  ; #79c0ff
      (pale      '(0.647 0.839 1.000))  ; #a5d6ff
      (green     '(0.494 0.906 0.529))  ; #7ee787
      (accent    '(0.184 0.506 0.969))  ; #2f81f7
      (danger    '(0.973 0.318 0.286))  ; #f85149
      (attention '(0.824 0.600 0.133))  ; #d29922
      (selection '(0.118 0.259 0.451))  ; #1e4273  #388bfd at 40%
      (found     '(0.502 0.431 0.235))  ; #806e3c  #f2cc60 at 50%
      )

  (apply #'set-background canvas)
  (apply #'set-foreground fg)

  ;; All 22 text faces. Anything skipped keeps the last theme's colour and weight.
  (set-face "default"              fg)                    ; #e6edf3
  (set-face "keyword"              red)                   ; #ff7b72
  (set-face "function"             purple)                ; #d2a8ff
  (set-face "type"                 orange)                ; #ffa657
  (set-face "string"               pale)                  ; #a5d6ff
  (set-face "number"               blue)                  ; #79c0ff
  (set-face "comment"              muted)                 ; #8b949e
  (set-face "constant"             blue)                  ; #79c0ff
  (set-face "variable"             fg)                    ; #e6edf3
  (set-face "operator"             red)                   ; #ff7b72
  (set-face "punctuation"          fg)                    ; #e6edf3
  (set-face "heading-1"            blue :bold t)          ; #79c0ff
  (set-face "heading-2"            purple :bold t)        ; #d2a8ff
  (set-face "heading-3"            green :bold t)         ; #7ee787
  (set-face "bold"                 fg :bold t)            ; #e6edf3
  (set-face "italic"               fg :italic t)          ; #e6edf3
  (set-face "link"                 accent)                ; #2f81f7
  (set-face "code"                 blue)                  ; #79c0ff
  (set-face "markup"               faint)                 ; #6e7681
  (set-face "modeline"             subtle)                ; #161b22
  (set-face "modeline-inactive"    inset)                 ; #010409
  (set-face "modeline-text"        fg2)                   ; #c9d1d9

  ;; The UI 12, which a theme may leave out and this one does not.
  (set-face "region"               selection)             ; #1e4273
  (set-face "cursor"               accent)                ; #2f81f7
  (set-face "current-line"         subtle)                ; #161b22
  (set-face "line-number"          faint)                 ; #6e7681
  (set-face "line-number-current"  fg)                    ; #e6edf3
  (set-face "divider"              border)                ; #30363d
  (set-face "error"                danger)                ; #f85149
  (set-face "warning"              attention)             ; #d29922
  (set-face "match"                found)                 ; #806e3c
  (set-face "popup"                subtle)                ; #161b22
  (set-face "popup-border"         border)                ; #30363d
  (set-face "accent"               accent)                ; #2f81f7
  )

;;; The contribution graph, and the reason for the gaps in it. It goes round the
;;; menu after whatever was committed last, a word longer each time, until the
;;; whole of it is squashed and merged. The figures at the top are real: they
;;; count what is left.
(theme-art (:ms 90 :full t
            :colors (("." "markup") ("-" "comment") ("+#" "heading-3") ("@" "keyword") ("&" "type") ("%" "function")
                     ("<>^~" "keyword") (":" "accent")
                     ("0123456789abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ!'" "default")))
  (destructuring-bind (mx my mw mh) *art-menu*
    (let* ((w *art-width*) (h *art-height*) (n 160)
           (cw (if (> h 45) 4 2)) (ch (if (> h 45) 2 1)) (big (= cw 4))
           (gw (floor (- w 5) cw)) (gh (floor (- h 2) ch))
           ;; The last column and row clear of the menu on one side, the first on the other.
           ;; Where there is no room to go round it, it goes behind.
           (ax (max 0 (1- (floor (- mx 5) cw)))) (bx (min (1- gw) (ceiling (- (+ mx mw) 5) cw)))
           (ay (max 0 (1- (floor (- my 2) ch)))) (by (min (1- gh) (ceiling (- (+ my mh) 2) ch)))
           (path (let ((x 1) (y ay) (cells nil) (k 0))
                   (labels ((chance (a b) (+ a (floor (* (max 1 (- (1+ b) a)) (art-rand (incf k) 5)))))
                            (go-x (to) (loop until (= x to) do (push (cons x y) cells) (incf x (signum (- to x)))))
                            (go-y (to) (loop until (= y to) do (push (cons x y) cells) (incf y (signum (- to y))))))
                     ;; Along the top in strokes up and down, down the right in strokes across,
                     ;; back under the menu, and up the left.
                     (loop for up = t then (not up) while (< x (- gw 5))
                           do (go-y (if up (chance 0 (floor ay 3)) (chance (ceiling (* 2 ay) 3) ay))) (go-x (min (- gw 2) (+ x (chance 3 6)))))
                     (go-y (chance 0 (floor ay 3))) (go-x (1- gw)) (go-y (min (+ ay 1) (1- gh)))
                     (loop for in = t then (not in) while (< y (- by 3))
                           do (go-x (if in (chance bx (+ bx (floor (- gw bx) 4))) (chance (- gw 1 (floor (- gw bx) 4)) (1- gw)))) (go-y (min (1- gh) (+ y (chance 2 3)))))
                     (go-y (min (1- gh) (max y by)))
                     (loop for down = t then (not down) while (> x (+ ax 5))
                           do (go-y (if down (- gh 1) (min (1- gh) by))) (go-x (max ax (- x (chance 4 8)))))
                     (go-x ax)
                     (loop for out = t then (not out) while (> y (+ ay 4))
                           do (go-x (if out (chance 0 (floor ax 4)) (chance (- ax (floor ax 4)) ax))) (go-y (max (+ ay 2) (- y (chance 2 3)))))
                     (go-x 1) (go-y ay))
                   (coerce (nreverse cells) 'vector)))
           (long (length path)) (rate (/ long (float n))) (start 9) (meal (max 3 (floor long 38)))
           ;; What it is after, and the frame it gets there.
           (food (loop for word in '("fix" "wip" "typo" "fix fix" "oops" "lgtm" "yolo" "undo" "wip 2")
                       for at from 9 by 14 collect (list word at (floor (* rate at)))))
           (busy (coerce (loop for i below long collect (min 3 (floor (* 4.6 (art-rand i 3))))) 'vector))
           (since (make-array long :initial-element 0)))
      (labels ((bar (c y x0 x1 ch)
                 (let ((x0 (max 0 x0)) (x1 (min w x1)))
                   (when (and (< -1 y h) (< x0 x1)) (fill c ch :start (+ x0 (* y (1+ w))) :end (+ x1 (* y (1+ w)))))))
               (col (cell) (+ 5 (* cw (car cell))))
               (row (cell) (+ 2 (* ch (cdr cell))))
               (square (c cell level) (let ((x (col cell))) (bar c (row cell) x (+ x (1- cw)) (char ".-+#" level))))
               (size (f)
                 ;; A meal takes a few frames to become a length of snake, and at the end
                 ;; it all goes at once.
                 (let ((most (+ start (* meal (loop for (nil at) in food sum (max 0 (min 1 (/ (- f at) 6.0))))))))
                   (if (< f 142) most (max start (- most (* (/ (- f 141) 14.0) (- most start)))))))
               (tail (f) (floor (- (* f rate) (size (mod f n))))))
        ;; When the tail leaves each square. Those it leaves in the last act are merged.
        (loop for f from n below (* 2 n)
              do (loop for k from (tail f) below (tail (1+ f))
                       do (setf (aref since (mod k long)) (- (1+ f) n))
                          (when (>= (- f n) 141) (setf (aref busy (mod k long)) 3))))
        (let ((year (art-still
                     (lambda (c f) (declare (ignore f))
                       (dotimes (x gw)
                         (dotimes (y gh)
                           (unless (and (< ax x bx) (< ay y by))
                             (square c (cons x y) (min 3 (floor (* 4.6 (art-rand x y))))))))
                       (loop for y from 0 below gh
                             do (case (mod y 7) (1 (art-text c 1 (row (cons 0 y)) "Mon")) (3 (art-text c 1 (row (cons 0 y)) "Wed"))
                                  (5 (art-text c 1 (row (cons 0 y)) "Fri"))))))))
          (art-frames n
            (lambda (c f)
              (replace c year)
              (let* ((head (floor (* f rate))) (body (floor (size f))) (total 0)
                     (cell (aref path (mod head long))) (neck (aref path (mod (1- head) long)))
                     (dx (- (car cell) (car neck))) (dy (- (cdr cell) (cdr neck)))
                     (hungry (find-if (lambda (it) (<= 0 (- (third it) head) 4)) food)))
                ;; Squares it has been over come back a shade at a time.
                (dotimes (k long)
                  (let ((level (if (>= (aref since k) 142) 3 (min (aref busy k) (floor (mod (- f (aref since k)) n) 14)))))
                    (when (>= (mod (- head k) long) body) (incf total level))
                    (square c (aref path k) level)))
                (dolist (it food)
                  (destructuring-bind (word at k) it
                    (when (> (mod (- f at) n) 48)
                      (let* ((cell (aref path k)) (x (- (+ (col cell) (floor cw 2)) (floor (length word) 2)))
                             (x (cond ((not (< (1- my) (row cell) (+ my mh))) x) ((> (col cell) mx) (max x (+ mx mw))) (t (min x (- mx (length word))))))
                             (x (min x (- w (length word)))))
                        (bar c (row cell) (1- x) (+ x (length word) 1) #\Space)
                        (art-text c x (row cell) word)))))
                ;; The snake, tail first, scales and all, with what it has eaten on its way down.
                (loop for i from body downto 1
                      for cell = (aref path (mod (- head i) long)) for x = (col cell) for y = (row cell)
                      for ink = (cond ((some (lambda (it) (<= 0 (- i (* 3 (- f (second it)))) 2)) food) #\@)
                                      ((< (mod i 7) 4) #\&) (t #\%))
                      do (dotimes (r (if (> i (- body 2)) 1 ch))
                           (bar c (+ y r) x (+ x (if (> i (- body 2)) (1- cw) cw)) ink)))
                (let ((x (col cell)) (y (row cell)) (tongue (and (not hungry) (< (mod f 9) 4))))
                  (flet ((face (x y lines) (art-sprite c x y lines)))
                    (cond ((= dx 1)
                           (face x y (cond (big (if hungry '("@@@0@<" "@@@0@<") '("@@@0@>" "@@@0@>"))) (hungry '("@0<")) (t '("@0>"))))
                           (when tongue (art-text c (+ x (if big 6 3)) y (if big "~~<" "~<"))))
                          ((= dx -1)
                           (face (- x (if big 2 1)) y (cond (big (if hungry '(">@0@@@" ">@0@@@") '("<@0@@@" "<@0@@@"))) (hungry '(">0@")) (t '("<0@"))))
                           (when tongue (art-text c (- x (if big 5 3)) y (if big ">~~" ">~"))))
                          ((= dy 1)
                           (face x y (if big (list "@@@@" "@@@@" "@00@" (if hungry "^  ^" " vv ")) (list "@@" "00" (if hungry "^^" "vv"))))
                           (when tongue (art-put c (+ x (floor cw 2)) (+ y (if big 4 3)) #\~)))
                          (t
                           (face x (- y 2) (if big (list (if hungry "v  v" " ^^ ") "@00@" "@@@@" "@@@@") (list (if hungry "vv" "^^") "00" "@@")))
                           (when tongue (art-put c (+ x (floor cw 2)) (- y 3) #\~))))))
                (bar c 0 0 w #\Space)
                (art-text c 5 0 (format nil "~:d contributions in the last year" (+ 1204 total)))
                (let* ((last (loop for (nil at) in food minimize (mod (- f at) n)))
                       (note (if (< 141 f 158) (if (< w 70) "squashed" "squashed and merged") (format nil "streak: ~d day~:p" (floor last 2)))))
                  (when (> w 58) (art-text c (- w (length note) 1) 0 note)))
                (loop for y from (max 0 my) below (min h (+ my mh)) do (bar c y mx (+ mx mw) #\Space))))))))))

;;; The same site after hours.
(theme-look :corner-radius 4 :page-margin 12 :tab-style "underline" :cursor-animation 40
            :motion "quick" :current-line-style "edge" :indent-guides "line"
            :dashboard-style "card")
