;;;; night-owl — the owl has seen your commit times
;;;;
;;;; Sarah Drasner's Night Owl.
;;;;
;;;; Built for reading late: a deep navy ground with the contrast kept high and the
;;;; blue light kept down. Italic purple keywords, blue functions, sand strings and
;;;; a coral for numbers.
;;;;
;;;; Load it from your init.lisp, or pick it with `M-x theme' / `SPC t t':
;;;;
;;;;   (load-theme "night-owl")
;;;;
;;;; Every face zemacs has is set below, so nothing survives from whatever was
;;;; loaded before. The modeline pair is chosen for a *flat* bar — one surface
;;;; step off the ground for the focused window, and a quieter one for the rest —
;;;; rather than for the bevelled strip the older ports were tuned against.
;;;;
;;;; Values are `sdras/night-owl-vscode-theme' (themes/Night Owl-color-theme.json).
;;;; `current-line' and `match' are its translucent line highlight and find match
;;;; composited onto the ground, since a face here is opaque.
;;;;
;;;; Not upstream's: `variable' is the body colour. Upstream's catch-all
;;;; `variable' scope is lime, but the identifiers it was tuned on (JavaScript's
;;;; `variable.other.readwrite') are near-white, and lime is already `code'.
;;;; `function' is upright: upstream italicises a definition's name and not a
;;;; call, and zemacs has one face for both, of which calls are the commoner.
;;;; The modeline pair is this port's (see above).

(in-package :zemacs)

(let (
      (bg      '(0.004 0.086 0.153))  ; #011627
      (deep    '(0.004 0.055 0.102))  ; #010e1a
      (line    '(0.027 0.141 0.208))  ; #072435  #28707d at 16%
      (bar     '(0.043 0.161 0.259))  ; #0b2942
      (border  '(0.114 0.231 0.325))  ; #1d3b53
      (fg      '(0.839 0.871 0.922))  ; #d6deeb
      (gutter  '(0.294 0.392 0.475))  ; #4b6479
      (bright  '(0.773 0.894 0.992))  ; #c5e4fd
      (comment '(0.388 0.467 0.467))  ; #637777
      (purple  '(0.780 0.573 0.918))  ; #c792ea
      (blue    '(0.510 0.667 1.000))  ; #82aaff
      (sand    '(0.925 0.769 0.553))  ; #ecc48d
      (peach   '(1.000 0.796 0.545))  ; #ffcb8b
      (coral   '(0.969 0.549 0.424))  ; #f78c6c
      (teal    '(0.498 0.859 0.792))  ; #7fdbca
      (lime    '(0.773 0.894 0.471))  ; #c5e478
      (red     '(0.937 0.325 0.314))  ; #ef5350
      (pink    '(1.000 0.525 0.604))  ; #ff869a
      (heading '(0.510 0.694 1.000))  ; #82b1ff
      (amber   '(0.702 0.584 0.329))  ; #b39554
      (widget  '(0.008 0.075 0.125))  ; #021320
      (slate   '(0.373 0.494 0.592))  ; #5f7e97
      (caret   '(0.502 0.643 0.761))  ; #80a4c2
      (violet  '(0.494 0.341 0.761))  ; #7e57c2
      (found   '(0.180 0.278 0.361))  ; #2e475c  #5f7e97 at 47%
      )

  (apply #'set-background bg)
  (apply #'set-foreground fg)

  ;; All 22 text faces. Anything skipped keeps the last theme's colour and weight.
  (set-face "default"              fg)                    ; #d6deeb
  (set-face "keyword"              purple :italic t)      ; #c792ea
  (set-face "function"             blue)                  ; #82aaff
  (set-face "type"                 peach)                 ; #ffcb8b
  (set-face "string"               sand)                  ; #ecc48d
  (set-face "number"               coral)                 ; #f78c6c
  (set-face "comment"              comment :italic t)     ; #637777
  (set-face "constant"             teal)                  ; #7fdbca
  (set-face "variable"             fg)                    ; #d6deeb
  (set-face "operator"             purple)                ; #c792ea
  (set-face "punctuation"          fg)                    ; #d6deeb
  (set-face "heading-1"            heading :bold t)       ; #82b1ff
  (set-face "heading-2"            purple :bold t)        ; #c792ea
  (set-face "heading-3"            lime :bold t)          ; #c5e478
  (set-face "bold"                 fg :bold t)            ; #d6deeb
  (set-face "italic"               fg :italic t)          ; #d6deeb
  (set-face "link"                 pink)                  ; #ff869a
  (set-face "code"                 lime)                  ; #c5e478
  (set-face "markup"               comment)               ; #637777
  (set-face "modeline"             bar)                   ; #0b2942
  (set-face "modeline-inactive"    deep)                  ; #010e1a
  (set-face "modeline-text"        fg)                    ; #d6deeb

  ;; The UI 12, which a theme may leave out and this one does not.
  (set-face "region"               border)                ; #1d3b53
  (set-face "cursor"               caret)                 ; #80a4c2
  (set-face "current-line"         line)                  ; #072435
  (set-face "line-number"          gutter)                ; #4b6479
  (set-face "line-number-current"  bright)                ; #c5e4fd
  (set-face "divider"              border)                ; #1d3b53
  (set-face "error"                red)                   ; #ef5350
  (set-face "warning"              amber)                 ; #b39554
  (set-face "match"                found)                 ; #2e475c
  (set-face "popup"                widget)                ; #021320
  (set-face "popup-border"         slate)                 ; #5f7e97
  (set-face "accent"               violet)                ; #7e57c2
  )

;;; An owl with the menu under its wings, and a mouse that has work to get in
;;; before morning. Each run along the roof is another commit in the log, and the
;;; owl follows all of them; it is only when the head goes right round, and there
;;; is nobody looking, that the lot is squashed into one respectable line.
(theme-art (:ms 100 :full t
            :colors (("/\\_" "function") ("':`" "comment") ("%" "type") ("@" "heading-3") ("#" "number") ("+*." "constant")
                     ("^v" "accent") ("=" "comment") ("()<>\"~,[]|!?-" "default")
                     ("0123456789" "number") ("abcdefghijklmnopqrstuwxyz" "string")))
  (destructuring-bind (mx my mw mh) *art-menu*
    (let* ((w *art-width*) (h *art-height*) (n 160) (right (+ mx mw)) (big (> h 45))
           (cx (+ mx (/ mw 2.0) -0.5)) (roof (1- my)) (low (+ my mh))
           ;; The face: how high it starts, half an eye each way, how far apart they are.
           (top (if (> my 9) 1 0)) (ry (max 1.6 (* 0.5 (- my top (if (> my 9) 2.4 1.4))))) (rx (max (* 2.1 ry) (* 0.1 w)))
           (cy (+ top ry (if (> my 9) 0.7 0))) (reach (* rx 1.46)) (girth (* 2.0 reach))
           (wing (max 5 (min (floor (* mx 0.4)) 36))) (foot (if (> (- h low) 6) (- h 4) (- h 2)))
           (log (when (>= (- mx wing) 18) (max 1 (- mx wing 28))))
           (lean (asin (/ reach girth))) (half (asin (min 0.95 (/ rx girth (cos lean)))))
           (runs '((8 24 1 "02:58 fix") (30 45 -1 "03:07 fix the fix") (50 64 1 "03:12 wip") (69 112 -1 "03:31 last one")))
           (look 0.0) (drop 0.0))
      (labels ((bar (c y x0 x1 ch)
                 (let ((x0 (max 0 x0)) (x1 (min w x1)))
                   (when (and (< -1 y h) (< x0 x1)) (fill c ch :start (+ x0 (* y (1+ w))) :end (+ x1 (* y (1+ w)))))))
               (cloth (c y x0 x1 line)
                 ;; LINE is as wide as the window: the part of it from X0 to X1.
                 (let ((x0 (max 0 x0)) (x1 (min w x1)))
                   (when (and (< -1 y h) (< x0 x1))
                     (replace c line :start1 (+ x0 (* y (1+ w))) :start2 x0 :end2 x1))))
               (weave (pattern &optional (shift 0))
                 (let ((line (make-string w)) (k (length pattern)))
                   (dotimes (x w line) (setf (char line x) (char pattern (mod (+ x shift) k))))))
               (span (y)
                 ;; Half the width of the head on row Y.
                 (let ((d (/ (- y cy) (* 1.24 ry))))
                   (if (< (abs d) 1) (* girth (expt (- 1 (expt (abs d) 2.6)) 0.38)) 0)))
               (eye (c x y sx sy px py lid hx)
                 (when (> sx 1.2)
                   (loop for row from (ceiling (- y sy)) to (floor (+ y sy))
                         for d = (/ (- row y) sy) for half = (* sx (sqrt (max 0 (- 1 (* d d)))))
                         for edge = (- (span row) 1.5)            ; never past the side of the head
                         for x0 = (round (max (- x half) (- hx edge))) for x1 = (round (min (+ x half) (+ hx edge)))
                         when (< x0 x1) do (bar c row (- x0 1) (+ x1 2) #\Space)
                            (cond ((< (+ d 1) (* 2 lid))
                                   (bar c row x0 (1+ x1) (if (< (+ d 1 (/ 1.0 sy)) (* 2 lid)) #\' #\_)))
                                  (t (bar c row x0 (1+ x1) #\@)
                                     (let ((in (- half (max 1.5 (* 0.12 sx))))) (when (> in 0) (bar c row (max x0 (round (- x in))) (min x1 (1+ (round (+ x in)))) #\%)))
                                     (let* ((e (/ (- row py) (* 0.52 sy))) (p (* 0.52 sx (sqrt (max 0 (- 1 (* e e)))))))
                                       (when (< (abs e) 1)
                                         (bar c row (max x0 (round (- px p))) (min x1 (1+ (round (+ px p)))) #\Space)
                                         (when (and (<= -0.75 e -0.3) (> sx 4))
                                           (bar c row (round (- px (* 0.6 p))) (round (- px (* 0.6 p) (* -0.14 sx))) #\*)))))))))
               (mouse (c x way text f)
                 (let* ((step (evenp f)) (rows (cond (big (if (= way 1)
                                                              (list "   ____() " "~~(      \">" (if step "   \"-  \"-" "  -\"  -\" "))
                                                              (list "   ()____" " <\"      )~~" (if step "   -\"  -\"" "    \"-  \"- "))))
                                                     ((= way 1) (list "    _()" (if step "~~(__\">" "-~(__\">")))
                                                     (t (list " ()_" (if step "<\"__)~~" "<\"__)~-")))))
                        (wide (length (second rows))))
                   (bar c (- roof (if big 2 1)) (+ x 2) (+ x wide -2) #\Space)
                   (loop for row in rows for y from (- roof (length rows) -1)
                         do (when (> y (- roof 2)) (bar c y (1- x) (+ x wide 1) #\Space)) (art-text c x y row))
                   (let ((tx (if (= way 1) (- x 1 (length text)) (+ x wide 1))) (y (if big (1- roof) roof)))
                     (bar c y (1- tx) (+ tx (length text) 1) #\Space) (art-text c tx y text)))))
        (let* ((down (map 'vector #'weave '("  _/ \\_  " " / \\_/ \\ " "\\_/   \\_/" " '     ' ")))
               (barbs (map 'vector #'weave '("  '   ^  " "   ^   ' " " ^   '   " "'     ^  ")))
               (night (art-stills 3
                       (lambda (c f)
                         (dotimes (i (floor (* w h) 60)) (art-put c (floor (* w (art-rand i 1))) (floor (* h (art-rand i 2))) (char "...+" (mod i 4))))
                         (when (> (- w right wing) 16)
                           (art-sprite c (- w (if big 24 13)) (if big 4 2) '("   _.--." " .\"  .\"" "/   /" "|  |" "\\   \\_" " \".  \"." "   \"--\"")))
                         ;; The wings: down over the shoulders, then long feathers.
                         (loop with shoulder = (max 0 (- my 2)) for y from shoulder below foot
                               for u = (/ (- y shoulder) (float (max 1 (- foot shoulder))))
                               for out = (round (* (+ wing (* 0.5 f)) (min 1.0 (+ 0.72 (* 1.6 u))) (- 1 (* 0.5 (expt (max 0 (/ (- u 0.35) 0.65)) 1.7)))))
                               do (flet ((side (x0 x1 edge)
                                           (bar c y x0 x1 #\Space)
                                           (if (< u 0.5) (cloth c y (1+ x0) (1- x1) (aref down (mod y 4)))
                                               (loop for x from (1+ x0) below (1- x1) do (when (= 0 (mod (+ x (if (char= edge #\/) y (- y))) 4)) (art-put c x y (if (char= edge #\/) #\/ #\\)))))
                                           (if (char= edge #\/) (art-put c x0 y edge) (art-put c (1- x1) y edge))))
                                    (side (- mx out) mx #\/) (side right (+ right out) #\\)))
                         (loop for y from low below foot do (cloth c y (- mx 4) (+ right 4) (aref barbs (mod y 4))))
                         (bar c foot 0 w #\=)
                         (when (< low foot)
                           (dolist (side '(-1 1))
                             (let ((x (round (+ cx (* side 12) -3)))) (art-text c x (1- foot) " ##### ") (art-text c x foot "## # ##")))
                           (loop for y from (1+ foot) below h for half downfrom 11 by 2
                                 do (loop for x from (- half) to half by 2 do (art-put c (round (+ cx x)) y (cond ((< x 0) #\\) ((> x 0) #\/) (t #\|))))))))))
          (art-frames n
            (lambda (c f)
              (when (= f 0) (setf look -0.5 drop 0.3))
              (replace c (nth (round (+ 1 (art-wave f n :laps 5))) night))
              (let* ((run (find-if (lambda (r) (<= (first r) f (second r))) runs))
                     (at (when run
                           (destructuring-bind (a b way text) run (declare (ignore text))
                             (let* ((u (if (= b 112) (cond ((< f 80) (* 0.5 (/ (- f a) 11.0))) ((< f 104) 0.5) (t (+ 0.5 (* 0.5 (/ (- f 104) 8.0)))))
                                           (/ (- f a) (float (- b a)))))
                                    (span (+ w 30)))
                               (if (= way 1) (+ -15 (* span u)) (- (+ w 15) (* span u)))))))
                     (turn (let ((u (max 0 (min 1 (/ (- f 118) 34.0))))) (* 2 pi u u (- 3 (* 2 u)))))
                     (stare (if (< 80 f 104) 1.0 0.0))
                     (want (cond (at (max -1.0 (min 1.0 (/ (- at cx) (* 0.4 w))))) ((< f 112) (* 0.6 (signum look))) ((< f 120) 0) (t -0.5))))
                (setf look (+ look (* 0.45 (- want look))) drop (+ drop (* 0.4 (- (if at 0.75 0.2) drop))))
                (let* ((lid (max (cond ((member f '(4 27 48 67 116 156)) 0.5) ((member f '(5 28 49 117 157)) 1.0) ((member f '(6 29 118 158)) 0.4) (t 0.0))
                                 (* 0.38 (if (< 145 f 156) 1.0 stare))))
                       (hx (+ cx (* 0.05 rx look))) (tilt (* stare 0.22 ry)))
                  ;; Ear tufts, the head, and the feathers on it, which go round with it.
                  (let ((shift (round (* girth (sin turn)))))
                    (loop for y from top below my
                          for half = (span y)
                          do (when (> half 0)
                               (let ((x0 (round (- hx half))) (x1 (round (+ hx half))))
                                 (bar c y x0 (1+ x1) #\Space)
                                 (cloth c y x0 x1 (aref barbs (mod (+ y (abs shift)) 4)))
                                 (art-put c x0 y (if (< y cy) #\/ #\\)) (art-put c x1 y (if (< y cy) #\\ #\/)))))
                    (dolist (side '(-1 1))
                      (let ((x (+ hx (* side girth 0.8 (abs (cos turn))))))
                        (art-text c (- x 1) top (if (= side -1) "|\\" "/|")))))
                  ;; Eyes and beak, wherever the head has got to.
                  (dolist (side '(-1 1))
                    (flet ((out (a) (* girth (cond ((> (cos a) 0) (sin a)) (t (signum (sin a)))))))
                      (let* ((a (+ turn (* side lean))) (x0 (out (- a half))) (x1 (out (+ a half))) (sx (/ (- x1 x0) 2.0)))
                        (when (> (cos a) -0.35)
                          (let ((x (+ hx (/ (+ x0 x1) 2.0))) (y (+ cy (* side tilt))))
                            (eye c x y (- sx 0.3) ry (+ x (* look 0.4 sx)) (+ y (* 0.4 ry drop)) lid hx))))))
                  (when (> (cos turn) 0.1)
                    (let ((x (round (+ hx (* girth (sin turn))))) (y (round (+ cy (* 0.35 ry)))))
                      (dotimes (r (max 1 (round (* 0.9 ry))))
                        (let ((half (floor (* 0.16 rx (cos turn) (- 1 (/ r (* 0.9 ry)))))))
                          (bar c (+ y r) (- x half) (+ x half 1) #\#))))))
                ;; The mouse, with the message on a string.
                (when at (mouse c (round at) (third run) (if (and (= stare 1.0) (> f 90)) (if (< f 98) "?" "...") (fourth run)) f))
                (when (< 121 f 146)
                  (mouse c (round (- (+ mx 2) (* (+ mx 16) (max (/ (- 128 f) 6.0) (/ (- f 139) 6.0) 0)))) (if (< f 139) 1 -1)
                         "" f)
                  (when (< 128 f 139) (bar c (- roof (if big 5 3)) (+ mx 3) (+ mx 17) #\Space) (art-text c (+ mx 4) (- roof (if big 5 3)) "git rebase -i")))
                ;; The log.
                (when log
                  (let ((x log) (y (+ my 2)))
                    (loop for (nil end nil text) in (cons '(0 0 1 "09:00 add feature") runs) for k from 0
                          do (when (if (= k 0) (or (< f 138) (> f 141)) (<= end f (- 137 (* 3 k))))
                               (when (> k 0) (art-put c x (+ y (* 2 k) -1) #\|))
                               (bar c (+ y (* 2 k)) (1- x) (+ x (length text) 3) #\Space)
                               (when big (art-put c x (+ y (* 2 k)) #\*))
                               (art-text c (if big (+ x 2) x) (+ y (* 2 k)) text)))))
                (loop for y from (max 0 my) below (min h low) do (bar c y mx right #\Space))))))))))

;;; For reading late: dark round the page, italics in a hand as its author meant.
(theme-look :cursor-animation 80 :backdrop "vignette" :backdrop-strength 25
            :font "Maple Mono")
