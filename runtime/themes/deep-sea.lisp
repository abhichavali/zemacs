;;;; deep-sea — the little light is not your friend
;;;;
;;;; An original theme. The ground is what is left of blue below a thousand metres.
;;;; The accents are the animals that make their own light: comb-jelly teal, jellyfish
;;;; violet, siphonophore coral, and the yellow of a lure.
;;;;
;;;;   (load-theme "deep-sea")

(in-package :zemacs)

(let (;; The water, downwards
      (trench '(0.020 0.059 0.102))  ; #050f1a
      (abyss  '(0.027 0.086 0.141))  ; #071624
      (slope  '(0.055 0.145 0.224))  ; #0e2539
      (shelf  '(0.102 0.239 0.349))  ; #1a3d59
      (swell  '(0.153 0.322 0.451))  ; #275273
      ;; What drifts in it
      (silt   '(0.255 0.380 0.478))  ; #41617a
      (snow   '(0.420 0.549 0.647))  ; #6b8ca5
      (foam   '(0.812 0.886 0.933))  ; #cfe2ee
      ;; What glows
      (teal   '(0.310 0.878 0.784))  ; #4fe0c8
      (azure  '(0.400 0.702 1.000))  ; #66b3ff
      (violet '(0.765 0.612 0.969))  ; #c39cf7
      (kelp   '(0.647 0.851 0.467))  ; #a5d977
      (coral  '(1.000 0.553 0.486))  ; #ff8d7c
      (lure   '(1.000 0.878 0.478))  ; #ffe07a
      )
  (apply #'set-background abyss)
  (apply #'set-foreground foam)

  ;; The 22 every theme sets.
  (set-face "default"             foam)
  (set-face "keyword"             violet)
  (set-face "function"            teal :bold t)
  (set-face "type"                azure)
  (set-face "string"              kelp)
  (set-face "number"              coral)
  (set-face "comment"             snow :italic t)
  (set-face "constant"            lure)
  (set-face "variable"            foam)
  (set-face "operator"            teal)
  (set-face "punctuation"         snow)
  (set-face "heading-1"           lure :bold t)
  (set-face "heading-2"           teal :bold t)
  (set-face "heading-3"           violet :bold t)
  (set-face "bold"                foam :bold t)
  (set-face "italic"              foam :italic t)
  (set-face "link"                azure)
  (set-face "code"                coral)
  (set-face "markup"              snow)
  (set-face "modeline"            shelf)
  (set-face "modeline-inactive"   trench)
  (set-face "modeline-text"       foam :bold t)

  ;; The twelve a theme may leave out.
  (set-face "region"              shelf)
  (set-face "cursor"              lure)
  (set-face "current-line"        slope)
  (set-face "line-number"         silt)
  (set-face "line-number-current" lure)
  (set-face "divider"             shelf)
  (set-face "error"               coral :bold t)
  (set-face "warning"             lure)
  (set-face "match"               swell)
  (set-face "popup"               slope)
  (set-face "popup-border"        silt)
  (set-face "accent"              teal))

;;; The whole window is the sea, from the last of the daylight to the floor. One
;;; of the shoal stops for a light. The light belongs to somebody, and the
;;; brighter it burns the more of her there is to see. It gets away with a tail's
;;; length to spare. Something far bigger goes by behind the menu and minds its
;;; own business.
(theme-art (:ms 110 :full t
            :colors (("*O@+" "constant") ("><=o" "function") ("(){}" "string") ("VAI0" "default")
                     (":,'`" "comment")
                     ("#/~" "type") ("\"wY?!"
                                      "number") ("nMi;" "keyword") (".&|_-" "line-number") ("%" "match")))
  (let* ((w *art-width*) (h *art-height*) (line (1+ w)))
    (destructuring-bind (mx my mw mh) *art-menu*
      (let* ((n 144) (floor-y (1- h)) (right (+ mx mw)) (big (> h 45))
             ;; Her: HIGH rows by WIDE columns, snout at LEFT-X, and her outline a column at a time.
             (high (float (max 5 (- my 2)))) (wide
                                               (floor (* 3.6 high))) (left-x (- (floor w 2) (floor wide 8)))
             (outline (lambda (points)
                        (let ((v (make-array wide)))
                          (dotimes (i wide v)
                            (setf (aref v i)
                                  (let ((s (/ i (float wide))))
                                    (loop for ((a b) (a2 b2)) on points
                                          when (or (null a2) (< s a2))
                                            return (if a2 (+ b (* (- b2 b) (/ (- s a) (- a2 a)))) b))))))))
             (back (funcall outline '((0 .27) (.05 .17) (.14 .07) (.27 .01) (.4 .0) (.52 .06) (.66 .24)
                                      (.76 .37) (.84 .42)
                                      (.89 .3) (1 .04))))
             (belly (funcall outline '((0 .93) (.06 .98) (.16 1.0) (.3 1.0) (.44 .94) (.58 .8) (.7 .64)
                                       (.78 .55) (.84 .52)
                                       (.89 .64) (1 .96))))
             ;; The one behind the menu: its rows, drawn once and slid along.
             (long (floor (* w 1.05))) (deep (max 6 (floor (* (- h my) 0.62)))) (whale nil)
             (bed (art-still
                   (lambda (c f) (declare (ignore f))
                     (dotimes (x w)
                       (art-put c x floor-y (if (< (art-rand x 1) 0.7) #\_ #\.))
                       (when (< (art-rand x 2) 0.12) (art-put c x (1- floor-y) (if (evenp x) #\. #\&)))))))
             (vents (list (floor (+ right (* 0.45 (- w right)))) (floor (+ right (* 0.78 (- w right))))
                          (floor (* mx 0.86))))
             (weeds (loop for i below (floor w 7)
                          for x = (* w (art-rand i 11))
                          unless (or (< (- mx 2) x right)
                                     (some (lambda (v) (< (abs (- x v)) (if big 6 4))) vents))
                            collect (list x (floor (* (- h my) (+ 0.25 (* 0.5 (art-rand i 12))))) i))))
        (labels
            ((at (f keys)               ; a number that eases from one key frame to the next
               (loop for ((a b) (a2 b2)) on keys
                     when (or (null a2) (< f a2))
                       return (if a2 (let ((k (/ (- f a) (float (- a2 a)))))
                                       (+ b (* (- b2 b) k k (- 3 (* 2 k))))) b)))
             (breathe (f laps offset) (art-wave f n :laps laps :offset offset))
             (draw-whale ()
               (let ((rows (loop repeat deep collect (make-string long :initial-element #\Space))))
                 (dotimes (x long rows)
                   (let* ((s (/ x (float long)))
                          (top (floor (* deep (at s '((0 .5) (.02 .3) (.07 .14) (.2 .02) (.5 .04) (.7 .2)
                                                      (.82 .4) (.88 .42) (.93 .22) (1 .0))))))
                          (low (floor (* (- deep 0.1)
                                         (at s '((0 .6) (.04 .84) (.12 .97) (.4 .97) (.6 .82) (.82 .56)
                                                 (.88 .56) (.93 .74) (1 .97))))))
                          (pleats (if (< 0.03 s 0.42) (+ 0.6 (* 0.25 s)) 2)))
                     (loop for y from top to low for row in (nthcdr top rows)
                           do (setf (char row x)
                                    (cond ((or (= y top) (= y low)) (if (evenp x) #\. #\_))
                                          ; its throat
                                          ((> (/ y (float deep)) pleats) (if (evenp y) #\- #\Space))
                                          ((evenp (+ x y)) #\%)
                                          (t #\Space))))))))
             ; whatever is in ROWS, spaces and all, from its first mark to its last
             (rows (c x y rows)
               (loop for row in rows for y from y below h
                     do (let* ((a (position #\Space row :test-not #'char=))
                               (b (position #\Space row :test-not #'char= :from-end t))
                               (from (and a (max 0 (+ x a)))) (to (and b (min w (+ x b 1)))))
                          (when (and a (< from to) (<= 0 y))
                            (replace c row :start1 (+ from (* y line)) :end1 (+ to (* y line)) :start2
                                     (- from x))))))
             (angler (c x0 y0 gape glow wag lx ly)
               (let* ((r (* glow high)) (near (* 0.3 r r)) (mid (* 1.7 r r)) (far (* 5 r r))
                      (lips (* 0.4 wide)))
                 (dotimes (i wide)
                   (let* ((s (/ i (float wide))) (flick (if (> s 0.7) (* wag (- s 0.7) 3.3) 0.0))
                          (hinge (max 0.0 (- 1 (/ i lips))))
                          (top (round (+ y0 flick
                                         (* high (- (aref back i)
                                                    (if (and (< 0.42 s 0.72)
                                                             (zerop (mod i 3))) 0.09 0.0))))))
                          (low (round (+ y0 flick (* high (- (aref belly i) (* (- 1 gape) 0.32 hinge))))))
                          (upper (+ y0 (* high (- 0.58 (* 0.27 hinge)))))
                          (lower (+ upper (* high 0.52 gape hinge)))
                          (dx (* 0.5 (- (+ x0 i) lx))) (dx2 (* dx dx)))
                     (loop for y from top to low
                           do (unless (and (< i lips) (< upper y lower))
                                (let* ((dy (- y ly)) (d (* (+ dx2 (* dy dy))
                                                           (+ 0.7 (* 0.09 (logand (+ (* i 5)
                                                                                     (* y 11)) 7))))))
                                  (art-put c (+ x0 i) y
                                           (cond ((< d near) #\#) ((< d mid) #\:) ((< d far) #\.)
                                                 ((and (> glow 0.2) (or (= y top) (= y low)))
                                                  #\.) (t #\Space))))))
                     ;; Teeth, which she has more of than she needs.
                     (when (and (< i lips) (> glow 0.2) (< dx2 far))
                       (let ((bite (* high (+ 0.1 (* 0.2 (art-rand i 3) hinge)) (min 1.0 (+ 0.3 gape)))))
                         (case (mod i 3)
                           (1 (loop for y from (ceiling upper) to (min (+ upper bite) lower)
                                    do (art-put c (+ x0 i) y (if (> (1+ y) (+ upper bite)) #\V #\I))))
                           (2 (loop for y from (floor lower) downto (max (- lower bite) upper)
                                    do (art-put c (+ x0 i) y (if (< (1- y) (- lower bite)) #\A #\I)))))))))
                 (let ((ex (floor (+ x0 (* 0.235 wide)))) (ey (floor (+ y0 (* 0.27 high)))))
                   (loop for (dy reach) in (cond (big '((-1 2) (0 4) (1 4) (2 2)))
                                                 ((> my 9) '((-1 1) (0 3) (1 1))) (t '((0 1))))
                         do (loop for x from (- ex reach) to (+ ex reach) do
                                  (art-put c x (+ ey dy) #\Space)))
                   (if big (rows c ex ey '("00" "00")) (art-put c ex ey #\0)))
                 ;; The rod, from between her eyes out over her mouth.
                 (let ((bx (+ x0 (* 0.2 wide))) (by (+ y0 (* 0.06 high))) (cx (+ x0 (* 0.06 wide)))
                       (cy (- y0 (* 0.3 high))))
                   (loop with steps = (* 2 (floor high)) for i from 1 below steps
                         do (let* ((k (/ i (float steps))) (j (- 1 k)))
                              (art-put c (+ (* j j bx) (* 2 j k cx) (* k k lx))
                                       (max 0 (+ (* j j by) (* 2 j k cy) (* k k ly))) #\`))))))
             (lure (c x y glow)
               (when (> glow 0.05)
                 (let ((r (* glow high 0.34)))
                   (dotimes (i (floor (* 14 glow)))
                     (let ((a (* +art-turn+ (art-rand i 6))) (d (* r (+ 0.6 (* 0.7 (art-rand i 7))))))
                       (art-put c (+ x (* 2 d (cos a))) (+ y (* d (sin a))) (if (evenp i) #\+ #\*))))
                   (when (> glow 0.4)
                     (rows c (- (floor x) 1) (floor y) '("O@O"))
                     (when big (rows c (- (floor x) 1) (1- (floor y)) '(" O"))
                       (rows c (- (floor x) 1) (1+ (floor y)) '(" O")))))
                 (art-put c x y (if (> glow 0.25) #\@ #\*))))
             (fish (c x y left)
               (art-text c x y (cond (big (if left "<o==><" "><==o>")) (left "<o><") (t "><o>")))))
          (setf whale (draw-whale))
          (art-frames n
            (lambda (c f)
              (replace c bed)
              ;; Daylight, for as far as it gets.
              (art-sea c f n 0.4 "~~~ ~~" :swell 0.6 :length 23 :laps 2)
              (dotimes (i (floor w 15))
                (let ((x (+ (* w (/ (+ i (art-rand i 8)) (floor w 15))) (* 3 (breathe f 1 (art-rand i 9)))))
                      (thick (+ 2 (floor (* 4 (art-rand i 10))))) (down
                                                                    (* my (+ 0.6 (* 0.7 (art-rand i 13))))))
                  (loop for y from 1 below down
                        do (let ((k (/ y down)))
                             (dotimes (j thick)
                               (when (> (art-rand (+ j (* 7 y)) i) (+ 0.25 (* 0.7 k)))
                                 (art-put c (+ (- x (* 1.2 y)) j) y
                                          (cond ((< k 0.4) #\/) ((< k 0.75) #\') (t #\.)))))))))
              (art-fall c f n (floor (* w h) 90) ",.'," :sway 3 :seed 5 :top 2)
              (rows c (floor (- w (* f (/ (+ w long 4) (float n))))) (+ my (floor (- h my deep) 2)) whale)
              (let ((eye (floor (+ (- w (* f (/ (+ w long 4) (float n)))) (* 0.13 long))))
                    (y (+ my (floor (- h my deep) 2) (floor (* deep 0.45)))))
                (rows c (- eye 2) y (if big '("     " "  0  " "     ") '("  0  "))))
              (loop for y from my below (min h (+ my mh))    ; most of it is behind the menu
                    do (fill c #\Space :start (+ mx (* y line)) :end (+ right (* y line))))
              ;; What grows on the floor, and what comes out of it.
              (loop for (x tall i) in weeds
                    do (dotimes (k tall)
                         (let ((lean (* 0.2 k (sin (- (* +art-turn+ (/ f 72.0)) (* 0.25 k) i)))))
                           (art-put c (+ x lean) (- floor-y 1 k) (if (evenp (+ k i)) #\( #\)))
                           (when (= 1 (mod (+ k i) 3))
                             (art-put c (+ x lean (if (evenp k) 1 -1)) (- floor-y 1 k)
                                      (if (evenp k) #\} #\{))))))
              (loop for v in vents for j from 0
                    do (let ((tall (floor (* (- h my) (+ 0.18 (* 0.07 (mod j 2)))))))
                         (dotimes (k tall)
                           (let ((half (if (< k (floor tall 2)) 2 1)))
                             (loop for x from (- v half) to (+ v half) do (art-put c x (- floor-y k) #\&))))
                         (rows c (1- v) (- floor-y tall) '("www"))
                         (dotimes (i (* 5 tall))
                           (let* ((k (mod (+ (art-rand i 14) (/ (* 4.0 f) n)) 1.0)) (up (* k tall 2.2)))
                             (art-put c (+ v (* (+ 0.6 (* 3.5 k)) (- (* 2 (art-rand i 15)) 1))
                                           (* 2 k (breathe f 3 k)))
                                      (- floor-y tall 1 up) (cond ((< k 0.22) #\") ((< k 0.6) #\:)
                                                                  (t #\.)))))
                         (dolist (x (list (- v 4) (+ v 3) (+ v 5)))
                           (art-put c x (- floor-y 1)
                                    #\|) (art-put c x (- floor-y 2)
                                                  (if (evenp (floor (+ f x) 9)) #\Y #\w)))))
              ;; Jellyfish, up the sides.
              (loop for (x start) in `((,(* 0.3 mx) 0.55) (,(+ right (* 0.68 (- w right))) 0.05)
                                       ,@(when big `((,(* 0.62 mx) 0.9) (,(+ right 7) 0.45))))
                    for i from 0
                    do (let ((y (- h (* (+ h 10) (mod (+ start (/ f (float n))) 1.0))))
                             (x (+ x (* 3 (breathe f 1 start)))))
                         (art-sprite c x y (if (< (mod (+ f (* 5 i)) 16) 6)
                                               '("  nMMn" " MMMMMM" " MMMMMM" "  ;ii;" "  i;;i" "  ; i;"
                                                 "   i;")
                                               '("  nMMMn" " MMMMMMM" "nM ; ; Mn" " ;  i  ;" "  i ; i"
                                                 " ;  ;  i")))))
              ;; The shoals: this one the straggler's, that one nobody's.
              (loop for (start laps y0 tall count left) in
                    `((0.34 1 ,(* my 0.2) ,(* my 0.45) ,(floor w 6) nil)
                      (0.5 1 ,(+ my 2) ,(* 0.35 (- h my)) ,(floor w 7) t))
                    do (let* ((span (* w 0.3)) (go (mod (+ start (/ (* laps f) (float n))) 1.0))
                              (x0 (- (* go (+ w span span)) span span)))
                         (dotimes (i count)
                           (let* ((a (* +art-turn+ (art-rand i 20))) (d (sqrt (art-rand i 21)))
                                  (x (+ x0 (* 0.5 span) (* 0.5 span d (cos a))
                                        (* 1.5 (breathe f 4 (art-rand i 22)))))
                                  (y (+ y0 (* 0.5 tall) (* 0.5 tall d (sin a))
                                        (* 0.8 (breathe f 3 (* 0.01 x))))))
                             (art-text c (if left (- w x) x) y (if left "<><" "><>"))))))
              ;; And her.
              (let* ((gape (at f '((0 .1) (50 .1) (70 1) (77 1) (80 0) (92 0) (112 .1))))
                     (glow (+ (at f '((0 .4) (42 .4) (68 1.25) (79 1.25) (84 0) (104 0) (112 .3) (115 .12)
                                      (126 .4)))
                              (if (< 6 f 78) (* 0.06 (breathe f 9 0)) 0)))
                     (x0 (+ left-x (* wide (at f '((0 0) (70 0) (75 .03) (80 -.15) (86 -.15) (112 0))))))
                     (y0 (+ 2 (* 0.7 (breathe f 2 0.1)))) (stop (- left-x (* 0.13 wide) (if big 9 6)))
                     (lx (+ x0 (* wide -0.09)
                            (* 0.02 wide (breathe f 3 0)))) (ly (+ y0 (* 0.4 high)
                                                                   (* 0.07 high (breathe f 4 0.3)))))
                (angler c (floor x0) y0 gape glow (* high 0.1 (breathe f (if (< 70 f 90) 4 6) 0)) lx ly)
                (lure c lx ly glow)
                (let ((x (at f `((0 -8) (44 ,stop) (58 ,stop) (70 ,(+ stop 2)) (74 ,(+ stop 2.5))
                                 (92 ,(- (* w -0.1) 8)))))
                      (y (+ (* 0.45 my) 1 (* 0.7 (breathe (min f 60) 5 0)))))
                  (when (< f 92)
                    (fish c x y (>= f 74))
                    (when (< 46 f 58) (art-put c (+ x (if big 5 3)) (- y 2) #\?))
                    (when (<= 69 f 75) (art-put c (+ x (if big 5 3)) (- y 2) #\!))
                    (when (> f 76) (art-text c (+ x (if big 8 5)) y "= =  ="))))
                (when (<= 79 f 100)     ; what she got for it
                  (dotimes (i 9)
                    (art-put c (+ (- lx 2) (* (- f 77) 0.3 (- (art-rand i 30) 0.6)) (* 6 (art-rand i 31)))
                             (- (+ ly 2) (* (- f 79) (+ 0.3 (* 0.5 (art-rand i 32))))) #\o)))))))))))

;;; Going down: daylight at the top of the page and none at the bottom, panels lit
;;; by their own light, everything moving through water.
(theme-look :shadow-strength 50 :shadow-style "glow" :page-margin 12 :pane-gap 10
            :cursor-animation 170 :cursor-blink "fade" :indent-guides "dots"
            :backdrop "gradient" :backdrop-strength 45)
