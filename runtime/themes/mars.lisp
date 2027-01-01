;;;; mars — sol 4012: found another rock
;;;;
;;;; An original theme: rust, dust and butterscotch sky. The blue used for functions
;;;; belongs here too: a Martian sunset is blue around the sun. Olive is olivine,
;;;; which the rocks really are full of.
;;;;
;;;;   (load-theme "mars")

(in-package :zemacs)

(let (;; Ground
      (rust    '(0.165 0.078 0.063))  ; #2a1410
      (shadow  '(0.118 0.051 0.039))  ; #1e0d0a
      (dune    '(0.227 0.122 0.094))  ; #3a1f18
      (ridge   '(0.345 0.188 0.141))  ; #583024
      (crater  '(0.435 0.235 0.173))  ; #6f3c2c
      ;; Dust
      (haze    '(0.541 0.353 0.290))  ; #8a5a4a
      (dust    '(0.690 0.522 0.451))  ; #b08573
      (sand    '(0.961 0.875 0.812))  ; #f5dfcf
      ;; What there is to look at
      (iron    '(1.000 0.498 0.341))  ; #ff7f57
      (butter  '(0.949 0.702 0.486))  ; #f2b37c
      (gold    '(0.925 0.816 0.424))  ; #ecd06c
      (sunset  '(0.549 0.769 0.925))  ; #8cc4ec
      (olivine '(0.725 0.769 0.447))  ; #b9c472
      (pink    '(0.941 0.616 0.710))  ; #f09db5
      )
  (apply #'set-background rust)
  (apply #'set-foreground sand)

  ;; The 22 every theme sets.
  (set-face "default"             sand)
  (set-face "keyword"             iron :bold t)
  (set-face "function"            sunset)
  (set-face "type"                gold)
  (set-face "string"              olivine)
  (set-face "number"              pink)
  (set-face "comment"             dust :italic t)
  (set-face "constant"            butter)
  (set-face "variable"            sand)
  (set-face "operator"            iron)
  (set-face "punctuation"         dust)
  (set-face "heading-1"           iron :bold t)
  (set-face "heading-2"           sunset :bold t)
  (set-face "heading-3"           gold :bold t)
  (set-face "bold"                sand :bold t)
  (set-face "italic"              butter :italic t)
  (set-face "link"                sunset)
  (set-face "code"                butter)
  (set-face "markup"              dust)
  (set-face "modeline"            ridge)
  (set-face "modeline-inactive"   shadow)
  (set-face "modeline-text"       sand :bold t)

  ;; The twelve a theme may leave out.
  (set-face "region"              ridge)
  (set-face "cursor"              butter)
  (set-face "current-line"        dune)
  (set-face "line-number"         haze)
  (set-face "line-number-current" gold)
  (set-face "divider"             ridge)
  (set-face "error"               pink :bold t)
  (set-face "warning"             gold :bold t)
  (set-face "match"               crater)
  (set-face "popup"               dune)
  (set-face "popup-border"        haze)
  (set-face "accent"              iron))

;;; The rover comes up over the menu, finds a rock, looks at the rock, shoots
;;; the rock with a laser, looks at a moon instead and moves on. The rock waits
;;; until it has gone before it looks round, which is how it sees the weather.
(theme-art (:ms 110 :full t :inks ("default" "comment" "type" "function" "constant" "keyword")
            :colors ((":`" "comment") ("Nu'" "function") ("*()" "constant") ("_~" "keyword")
                     (".,;/\\-" "line-number")
                     ("|" "divider") ("=+" "number") ("?!" "string")))
  (let* ((w *art-width*) (h *art-height*) (line (1+ w)) (n 152))
    (destructuring-bind (mx my mw mh) *art-menu*
      (let* ((right (+ mx mw)) (mid (+ mx (/ mw 2.0))) (big (> h 45))
             (u (max 0.45 (/ my 11.5))) ; the rover stands twenty of these high
             ;; The ground, by column: up to the menu's roof, over, and down.
             (land (let ((v (make-array w)))
                     (dotimes (x w v)
                       (let* ((out (max 0 (- mx x) (- x right -1)))
                              (k (min 1.0 (/ out (float (max 8 mx))))))
                         (setf (aref v x) (+ my (* (- h my) (if (< my 18) 0.2 0.36) k k (- 3 (* 2 k)))
                                             (if (> out 3) (* 0.6 (sin (* x 0.31))) 0)))))))
             (skyline (floor (* my 0.8)))
             (by-hand (< my 18)) (mini (< my 8))
             (stop (- mid (cond (mini 9) (by-hand 13)
                                (t (* 9 u))))) (rock (+ mid (cond (mini 9) (by-hand 11) (t (* 9 u)))))
             (tall (* 2 h)) (px (make-string (* w tall) :initial-element #\Space :element-type 'base-char))
             (tile 80) (storm (make-array h :initial-element nil))
             (still
              (art-still
               (lambda (c f) (declare (ignore f))
                 (dotimes (i (floor (* w my) 70))
                   (art-put c (* w (art-rand i 1)) (* 0.6 my (art-rand i 2)) #\`))
                 ;; Sundown, which is blue here.
                 (let ((sx (floor (* w 0.86))) (sy (- skyline (if big 3 2))) (r (* 0.55 my)))
                   (dotimes (i (floor (* 5 r r)))
                     (let ((a (* +art-turn+ (art-rand i 3))) (d (* r (expt (art-rand i 4) 0.7))))
                       (when (< (+ sy (* d (sin a))) skyline)
                         (art-put c (+ sx (* 2.2 d (cos a))) (+ sy (* d (sin a))) #\'))))
                   (let ((*art-ink* 4)) (art-sprite c (- sx 2) (- sy 1)
                                                    (if big '(" _##_" "######" " \"##\"")
                                                        '(" __" "####")))))
                 ;; Mesas along the horizon, in their own shadow.
                 (loop with x = -4 for i from 0 while (< x w)
                       ; not in front of the sun
                       do (let* ((wide (floor (* (if big 26 15) (+ 0.5 (art-rand i 5)))))
                                 (high (if (< (abs (- (+ x (/ wide 2)) (* w 0.86)))
                                              (+ (/ wide 2) (if big 12 4))) 0
                                        (floor (* my (+ 0.1 (* 0.34 (art-rand i 6))))))))
                            (loop for k below wide
                                  do (let* ((side (min k (- wide k 1))) (top (- skyline (min high side))))
                                       (cond ((>= side high) (art-put c (+ x k) top #\-))
                                             (t (art-put c (+ x k) top (if (< k (floor wide 2)) #\/ #\\))))
                                       (loop for y from (1+ top) to skyline
                                             when (and (oddp (+ x k))
                                                       (< (art-rand (+ x k (* 7 y)) 7)
                                                          0.7)) do (art-put c (+ x k) y #\|))))
                            (loop for k below 9 do (art-put c (+ x wide k) skyline #\-))
                            (incf x (+ wide (floor (* 9 (art-rand i 8)))))))
                 (dotimes (x w)
                   (let ((top (floor (aref land x))))
                     (art-put c x (if (< (1- mx) x right) (1- top) top)
                              (if (< (art-rand x 9) 0.8) #\_ #\~))))
                 (dotimes (i (floor (* w h) 13)) ; there is not much on it
                   (let ((x (floor (* w (art-rand i 10)))) (y (floor (* h (art-rand i 22)))))
                     (when (> y (1+ (aref land x))) (art-put c x y (char ".,.,.,~." (mod i 8))))))
                 (dotimes (i (floor w 14))
                   (let* ((x (floor (* w (art-rand i 11)))) (deep (- h (aref land (min x (1- w))) 5))
                          (wide (+ 4 (floor (* (if big 14 6) (art-rand i 12)))))
                          (y (floor (+ (aref land (min x (1- w))) 3 (* deep (art-rand i 13))))))
                     (unless (or (< deep 1) (< (- mx wide 3) x (+ right 2)))
                       (art-text c (1+ x) (1- y) (make-string wide :initial-element #\-))
                       (art-put c x y #\\) (art-put c (+ x wide 1) y #\/)
                       (art-text c (1+ x) y (make-string wide :initial-element #\_)))))))))
        (labels
            ((ground (x) (* 2 (aref land (max 0 (min (1- w) (floor x))))))
             (at (f keys)               ; a number that eases from one key frame to the next
               (loop for ((a b) (a2 b2)) on keys
                     when (or (null a2) (< f a2))
                       return (if a2 (let ((k (/ (- f a) (float (- a2 a)))))
                                       (+ b (* (- b2 b) k k (- 3 (* 2 k))))) b)))
             (disc (x y r ink)
               (loop for j from (max 0 (ceiling (- y r 0.5))) to (min (1- tall) (floor (- (+ y r) 0.5)))
                     for d = (- (+ j 0.5) y)
                     for half = (max 0.5 (sqrt (max 0.0 (- (* r r) (* d d)))))
                     for from = (max 0 (round (- x half))) for to = (min w (round (+ x half)))
                     when (< from to) do (fill px ink :start (+ from (* w j)) :end (+ to (* w j)))))
             (limb (x y x2 y2 r ink)
               (let ((n (max 1 (ceiling (max (abs (- x2 x)) (abs (- y2 y))) (max 0.8 (* 0.6 r))))))
                 (dotimes (i (1+ n))
                   (let ((k (/ i (float n))))
                     (disc (+ x (* k (- x2 x))) (+ y (* k (- y2 y))) (max 0.55 r) ink)))))
             (box (x y x2 y2 ink)
               (loop for j from (max 0 (round y)) below (min tall (round y2))
                     for from = (max 0 (round x)) for to = (min w (round x2))
                     when (< from to) do (fill px ink :start (+ from (* w j)) :end (+ to (* w j)))))
             (ink (c)                   ; two pixels to a character; a ~ is a hole
               (loop for row below h for a = (* 2 w row) for b = (+ a w) for o = (* line row)
                     for from = (position #\Space px :start a :end (+ b w) :test-not #'char=)
                     when from
                       do (dotimes (x w)
                            (let ((p (char px (+ a x))) (q (char px (+ b x))))
                              (unless (char= p q #\Space)
                                (let ((a (digit-char-p p)) (b (digit-char-p q)))
                                  (setf (char c (+ o x))
                                        (if (or a b) (art-inked (cond ((not a) #\_) ((not b) #\") (t #\#))
                                                                (or a b)) #\Space)))))))
               (fill px #\Space))
             ;; X is its middle. Each wheel is on the ground it is over, and the
             ;; body rides on the average. Returns where the lens is.
             (rover (x look reach)
               (let* ((wheels (mapcar (lambda (dx)
                                        (let ((wx (+ x (* dx u))))
                                          (cons wx (- (ground wx) (* 2.2 u))))) '(-8 -1 7)))
                      (deck (- (/ (+ (cdr (first wheels)) (cdr (second wheels))
                                     (* 2 (cdr (third wheels)))) 4) (* 5.4 u)))
                      (tilt (/ (- (cdr (third wheels)) (cdr (first wheels)))
                               (* 15.0 u))) (spin (/ x (* 2.2 u))))
                 (flet ((on (dx dy) (values (+ x (* dx u)) (+ deck (* dy u) (* dx u tilt)))))
                   (multiple-value-bind (hx hy) (on -7.5 -1)      ; the reactor, off the back
                     (limb hx hy (- hx (* 3.4 u)) (- hy (* 2.6 u)) (* 1.1 u) #\3))
                   (multiple-value-bind (ax ay) (on -3 -1)        ; the dish
                     (limb ax ay ax (- ay (* 3 u)) (* 0.3 u)
                           #\2) (limb (- ax (* 1.6 u)) (- ay (* 4 u)) (+ ax (* 1.4 u)) (- ay (* 5.2 u))
                                      (* 0.6 u) #\1))
                   (loop for (wx . wy) in wheels for dx in '(-4 -4 1)
                         do (multiple-value-bind (jx jy) (on dx 1.4) (limb jx jy wx wy (* 0.45 u) #\2)))
                   (loop for i from -8 to 6 do
                         (multiple-value-bind (bx by) (on i 0)
                                              (box bx (- by (* 1.7 u)) (+ bx u 1) (+ by (* 1.5 u))
                                                   (if (< -7 i -2) #\3 #\1))))
                   (loop for (wx . wy) in wheels
                         do (disc wx wy (* 2.2 u) #\2)
                            (when (> u 0.8)
                              (dotimes (i 3)
                                (let ((a (+ spin (* i (/ +art-turn+ 3)))))
                                  (disc (+ wx (* 1.2 u (cos a))) (+ wy (* 1.2 u (sin a))) (* 0.5 u) #\~)))))
                   ;; The arm, tucked under its chin or out at what it is looking at.
                   (multiple-value-bind (sx sy) (on 7 0)
                     (let ((ex (+ sx (* u (+ 1.6 (* 2.6 reach))))) (ey (- sy (* u (- 1.8 (* 0.6 reach))))) )
                       (limb sx sy ex ey (* 0.5 u) #\1)
                       (limb ex ey (+ sx (* u (+ 0.6 (* 5 reach)))) (+ sy (* u (+ 1.4 (* 1.6 reach))))
                             (* 0.5 u) #\1)
                       (disc (+ sx (* u (+ 0.6 (* 5 reach)))) (+ sy (* u (+ 1.4 (* 1.6 reach)))) (* 0.9 u)
                             #\3)))
                   ;; The mast, and the head on it, which is most of the acting.
                   (multiple-value-bind (hx hy) (on 4.5 -1)
                     (let* ((ty (- hy (* 7.6 u))) (dx (cos look)) (dy (sin look)) (r (* 1.5 u)))
                       (limb hx hy hx ty (* 0.5 u) #\1)
                       (limb (- hx (* 1.8 u dx)) (- ty (* 1.8 u dy)) (+ hx (* 1.6 u dx))
                             (+ ty (* 1.6 u dy)) r #\1)
                       (disc (+ hx (* 2.7 u dx)) (+ ty (* 2.7 u dy)) (* 0.9 u) #\4)
                       (cons (+ hx (* 3.6 u dx)) (+ ty (* 3.6 u dy))))))))
             ;; The same rover by hand, each wheel still on its own piece of ground.
             (sketch (c x look)
               (let* ((step (if mini 5 8)) (hubs (list (- x step) x (+ x step)))
                      (rows (mapcar (lambda (x) (- (floor (ground x) 2) (if (< mx x right) 1 0))) hubs))
                      (deck (- (floor (reduce #'+ rows) 3)
                               (if mini 1 2))) (left (- (floor x) (if mini 6 10)))
                      (eye (cond ((< look -0.4) :up) ((> look 0.3) :down)
                                 (t :ahead))) (hub (if (evenp (floor x 2)) "+" "x")))
                 (flet ((part (ink dx row lines)
                              (let ((*art-ink* ink)) (art-sprite c (+ left dx) row lines))))
                   (part 1 0 (- deck (if mini 2 5))
                         (if mini '("(" " \\_______" "|  |     |--")
                             '("  __" " (__)" "   \\" " ___\\______________" "|  |               |--.")))
                   (unless mini (part 1 0 deck '("|__|_______________|  o")))
                   (part 3 1 (if mini deck (1- deck)) (if mini '("::") '("::")))
                   (unless mini (part 2 2 (1+ deck) '("  '--.___.--'  ")))
                   (loop for x in hubs for row in rows for i from 0
                         do (unless mini (part 2 (- (floor x) left 2) (1- row) '(" .-. ")))
                            (loop for y from (1+ deck) below (1- row) do
                                  (part 2 (- (floor x) left) y '("|")))
                            (part 2 (- (floor x) left (if mini 1 2)) row (if mini '("( )") '("(___)")))
                            (part 1 (- (floor x) left) row (list hub)))
                   (let ((hx (if mini 5 13)) (hy (- deck (if mini 3 5))))
                     (part 1 hx hy (if mini '(".--." "|__|") '(".----." "|    |" "'-..-'")))
                     (unless mini (part 1 (+ hx 2) (+ hy 3) '("||")))
                     (destructuring-bind (dx dy)
                       (if mini (ecase eye (:up '(2 0)) (:down '(3 1)) (:ahead '(2 1)))
                           (ecase eye (:up '(3 0)) (:down '(5 2)) (:ahead '(4 1))))
                       (part 4 (+ hx dx) (+ hy dy) '("O"))
                       (cons (+ left hx dx 1) (* 2 (+ hy dy 0.5))))))))
             (weather (y)               ; a row of the storm, long enough to go round
               (let ((row (make-string tile :initial-element #\Space))
                     (much (+ 0.26 (* 0.3 (/ y (float h))))))
                 (dotimes (x tile row)
                   (let ((v (+ (sin (+ (* +art-turn+ (/ x 40.0)) (* 0.7 y)))
                               (sin (- (* +art-turn+ (/ x 16.0))
                                       (* 0.45 y))))) (r (art-rand (+ x (* y tile)) 14)))
                     (when (< r (+ much (* 0.14 v)))
                       (setf (char row x) (cond ((> v 1.0) #\~) ((> v -0.3) #\:) (t #\;))))))))
             (blow (c y from to shift)  ; row Y of it, from column FROM to TO
               (let ((row (aref storm y)) (to (min w (floor to))))
                 (loop with x = (max 0 (floor from)) while (< x to)
                       do (let* ((at (mod (- x shift) tile)) (some (min (- to x) (- tile at))))
                            (replace c row :start1 (+ x (* y line)) :end1 (+ x some (* y line)) :start2 at)
                            (incf x some))))))
          (art-frames n
            (lambda (c f)
              (when (< f h) (setf (aref storm f) (weather f)))
              (when (= f 0) (loop for y from n below h do (setf (aref storm y) (weather y))))
              (replace c still)
              ;; Phobos goes round three times a day and the other one does not hurry.
              (let ((k (/ (- f 27) 100.0)))
                (when (< 0 k 1)
                  (disc (* w (- 1.05 (* 1.1 k))) (* my (+ 0.3 (* 1.4 (expt (- k 0.5) 2)))) (* 1.7 u) #\5)
                  (disc (+ (* w (- 1.05 (* 1.1 k))) (* 0.5 u)) (* my (+ 0.3 (* 1.4 (expt (- k 0.5) 2))))
                        (* 0.4 u) #\~)))
              (disc (+ (* w 0.12) (* w 0.1 (/ f (float n)))) (- (* my 0.5) (* 0.1 f (/ my 29.0))) (* 0.5 u)
                    #\5)
              (art-fall c f n (floor w 6) ".,." :slant 3 :seed 8 :top 1 :bottom (floor (aref land 0)))
              ;; A dust devil, out on the flat.
              (when (< 6 f 96)
                (let ((x (+ (* w 0.05) (* w 0.0022 f)))
                      (size (floor (* 0.45 my (at f '((6 0) (30 1) (70 1) (96 0)))))))
                  (dotimes (k size)
                    (let ((half (* 0.32 (+ k 1))) (swing (* 1.2 (sin (- (* 0.8 k) (* 0.6 f))))))
                      (art-put c (+ x swing (* half (sin (+ (* 1.3 f) k)))) (- (aref land 6) 1 k) #\:)
                      (art-put c (+ x swing (- half)) (- (aref land 6) 1 k)
                               #\() (art-put c (+ x swing half 1) (- (aref land 6) 1 k) #\))))))
              (let ((y (ground rock)))
                (if by-hand
                    (let ((*art-ink* 6)) (art-sprite c (- rock (if mini 4 6)) (- my (if mini 2 4))
                                                     (if mini '("  .---." ".'     '.")
                                                         '("    _.--._" "  .'      '." " /          \\"
                                                           "/_   .   `  _\\"))))
                    (progn
                (disc (- rock u) (- y (* 4.2 u)) (* 2.2 u)
                      #\6) (disc rock (- y (* 2.4 u)) (* 2.8 u)
                                 #\6) (disc (- rock (* 2.6 u)) (- y (* 1.3 u)) (* 2.2 u) #\6)
                (disc (+ rock (* 3 u)) (- y (* 1.5 u)) (* 2.4 u)
                      #\6) (box (- rock (* 4.6 u)) (- y (* 1.6 u)) (+ rock (* 5.2 u)) y #\6))))
              (let* ((in (* -16 u)) (out (+ w (* 18 u)))
                     (x (cond ((< f 40) (- stop (* (- stop in) (expt (- 1 (/ f 40.0)) 1.4))))
                              ((< f 80) stop)
                              (t (+ stop (* (- out stop) (expt (/ (min 30 (- f 80)) 30.0) 1.6))))))
                     (look (at f '((0 0) (18 .1) (22 -.5) (30 0) (38 .5) (64 .5) (68 -1.0) (76 -1.25)
                                   (80 0))))
                     (lens (when (and (< f 114) (not by-hand))
                             (rover x look (at f '((0 0) (40 0) (46 1) (66 1) (72 0)))))))
                ;; What the wheels throw up.
                (when (or (< f 38) (< 81 f 112))
                  (dotimes (i (if big 24 12))
                    (let* ((age (art-rand (+ i (* 31 f)) 17))
                           (px (- x (* u (- (* 16 (art-rand i 18)) 6)) (* age 6 u))))
                      (art-put c px (- (* 0.5 (ground px)) 1 (* age 2 u (art-rand i 19))) #\.))))
                (ink c)
                (when (and by-hand (< f 114)) (setf lens (sketch c x look)))
                (when (and lens (<= 48 f 61) (/= 2 (mod f 4)))
                  (let ((tx (- rock (cond (mini 3) (by-hand 5) (t (* 1.5 u)))))
                        (ty (- (ground rock) (cond (mini 2) (by-hand 4.5) (t (* 4.4 u))))))
                    (loop for x from (floor (car lens)) below (floor tx) for k =
                          (/ (- x (car lens)) (max 1.0 (- tx (car lens))))
                          do (art-put c x (* 0.5 (+ (cdr lens) (* k (- ty (cdr lens))))) #\=))
                    (dotimes (i (if big 9 5))
                      (let ((a (* +art-turn+ (+ 0.5 (* 0.5 (art-rand (+ i (* 9 f)) 15)))))
                            (d (* u (+ 1 (* 3 (art-rand (+ i (* 9 f)) 16))))))
                        (art-put c (+ tx (* d (cos a))) (* 0.5 (+ ty (* d (sin a)))) #\+)))))
                (when lens
                  (flet ((say (mark) (loop for (dx dy) in (if big '((0 0) (1 0) (0 1) (1 1)) '((0 0)))
                                           do (art-put c (+ (car lens) (* 1.2 u) dx)
                                                       (+ (* 0.5 (- (cdr lens) (* 5.2 u))) dy) mark))))
                    (cond ((<= 40 f 46) (say #\?)) ((<= 62 f 67) (say #\!))))))
              ;; It has gone. The rock has a look.
              (when (<= 100 f 124)
                (let ((shut (member f '(100 107 108))) (way (cond ((< f 107) 1) (t 0))))
                  (if by-hand
                      (art-text c (- rock (if mini 1 3)) (- my (if mini 1 3))
                                (if mini (cond (shut "- -") (t (if (= way 1) " o o" "o o")))
                                    (cond (shut "(-)(-)") ((= way 1) "( o)( o)") (t "(o )(o )"))))
                      (loop for x in (list (- (floor rock) 8) (+ (floor rock) 2)) for y = (- my 5)
                            do (let ((*art-ink* 5))
                                 (art-sprite c x y (if shut '("      " "------" "      ")
                                                       '(" ____ " "/    \\" "\\____/"))))
                               (unless shut (let ((*art-ink* 4))
                                              (art-text c (+ x (if (= way 1) 3 1)) (1+ y) "00")))))))
              ;; And here it comes, nose down along the ground.
              (when (>= f 92)
                (let* ((speed (/ (+ w (* 0.9 h) 24) 40.0)) (front (- (* speed (- f 92)) 6))
                       (rear (- (* speed (- f 106)) (* 0.9 h))) (top (floor (* h 0.06))))
                  (loop for y from top below h
                        do (let ((lump 0.0) (lag (* 0.9 (- h y))))
                             (dotimes (i 9)
                               (let* ((r (* h (+ 0.08 (* 0.09 (art-rand i 20)))))
                                      (cy (- h (mod (+ (* h (/ i 9.0)) (* f 0.012 h)) h))) (d (- y cy)))
                                 (when (< (abs d) r) (setf
                                                       lump (max lump (* 1.9
                                                                         (sqrt (- (* r r) (* d d)))))))))
                             (let ((to (+ (- front lag) lump))
                                   (from (+ (- rear lag) (* 1.5 lump) (* 4 (art-rand y 21)))))
                               (blow c y from to (floor (* f (+ speed (* 1.2 (sin (* y 0.4)))))))
                               (when (<= 0 to (+ w 3)) (art-put c (1- to) y #\))
                                 (art-put c (- to 3) y #\))))))))
              (loop for y from my below (min h (+ my mh))
                    do (fill c #\Space :start (+ mx (* y line)) :end (+ right (* y line)))))))))))

;;; Telemetry from a rover: compact readouts in a wide space-age mono, a reticle for
;;; a cursor, dust in the sky.
(theme-look :density "compact" :tab-style "underline" :cursor-style "outline"
            :cursor-animation 120 :motion "quick" :current-line-style "edge"
            :indent-guides "dots" :backdrop "gradient" :backdrop-strength 35 :ui-size 80
            :font "Space Mono")
