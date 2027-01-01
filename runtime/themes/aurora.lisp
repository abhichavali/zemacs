;;;; aurora — a fox swept the snow and lit the sky
;;;;
;;;; An original theme: polar night, with the green and violet of the lights and the
;;;; orange of one animal. The Finnish word for them is `revontulet', fox fires, from
;;;; the story that a fox running over the fells brushes sparks into the sky.
;;;;
;;;;   (load-theme "aurora")

(in-package :zemacs)

(let (;; Polar night
      (midnight '(0.035 0.047 0.090))  ; #090c17
      (night    '(0.051 0.067 0.125))  ; #0d1120
      (dusk     '(0.090 0.114 0.200))  ; #171d33
      (drift    '(0.157 0.188 0.310))  ; #28304f
      (cloud    '(0.212 0.251 0.416))  ; #36406a
      ;; Snow light
      (shade    '(0.337 0.380 0.541))  ; #56618a
      (frost    '(0.498 0.545 0.690))  ; #7f8bb0
      (snow     '(0.859 0.886 0.945))  ; #dbe2f1
      ;; The lights
      (green    '(0.447 0.902 0.604))  ; #72e69a
      (teal     '(0.345 0.812 0.824))  ; #58cfd2
      (violet   '(0.694 0.592 0.988))  ; #b197fc
      (rose     '(0.941 0.561 0.784))  ; #f08fc8
      (ice      '(0.639 0.784 1.000))  ; #a3c8ff
      ;; The fox, and a window
      (fox      '(0.969 0.608 0.369))  ; #f79b5e
      (lamp     '(0.953 0.824 0.518))  ; #f3d284
      )
  (apply #'set-background night)
  (apply #'set-foreground snow)

  ;; The 22 every theme sets.
  (set-face "default"             snow)
  (set-face "keyword"             violet)
  (set-face "function"            green)
  (set-face "type"                ice)
  (set-face "string"              fox)
  (set-face "number"              rose)
  (set-face "comment"             frost :italic t)
  (set-face "constant"            lamp)
  (set-face "variable"            snow)
  (set-face "operator"            teal)
  (set-face "punctuation"         frost)
  (set-face "heading-1"           green :bold t)
  (set-face "heading-2"           violet :bold t)
  (set-face "heading-3"           teal :bold t)
  (set-face "bold"                snow :bold t)
  (set-face "italic"              ice :italic t)
  (set-face "link"                teal)
  (set-face "code"                lamp)
  (set-face "markup"              frost)
  (set-face "modeline"            drift)
  (set-face "modeline-inactive"   midnight)
  (set-face "modeline-text"       snow :bold t)

  ;; The twelve a theme may leave out.
  (set-face "region"              drift)
  (set-face "cursor"              green)
  (set-face "current-line"        dusk)
  (set-face "line-number"         shade)
  (set-face "line-number-current" green)
  (set-face "divider"             drift)
  (set-face "error"               rose :bold t)
  (set-face "warning"             lamp)
  (set-face "match"               cloud)
  (set-face "popup"               dusk)
  (set-face "popup-border"        shade)
  (set-face "accent"              green))

;;; The fox comes over the fells and along the roof of the menu, and wherever
;;; its tail has been the curtains go up behind it. In the middle it sits down
;;; to look, gives the snow one more sweep, and the other half of the sky goes
;;; up too. Then it has somewhere to be, and the lights go out after it.
(theme-art (:ms 110 :full t :inks ("string" "default" "comment")
            :colors (("|!," "function") (":" "operator") ("'" "keyword") ("*+O" "constant")
                     ("W~" "default") ("._" "comment") ("AH/\\=-" "line-number")))
  (let* ((w *art-width*) (h *art-height*) (line (1+ w)) (n 144))
    (destructuring-bind (mx my mw mh) *art-menu*
      (let* ((right (+ mx mw)) (mid (+ mx (/ mw 2.0))) (big (> h 45))
             (u (max 0.5 (/ my 13.0)))  ; the fox is about fourteen of these to the shoulder and back
             ;; The top of the snow, by column: level over the menu, and away downhill either side.
             (fell (let ((v (make-array w)))
                     (dotimes (x w v)
                       (let* ((out (max 0 (- mx x) (- x right -1)))
                              (k (min 1.0 (/ out (float (max 8 mx))))))
                         (setf (aref v x) (+ my (* (- h my) 0.34 k k (- 3 (* 2 k)))
                                             (if (> out 3) (* 0.7 (sin (* x 0.23))) 0)))))))
             (grain (let ((v (make-array w))) (dotimes (x w v) (setf (aref v x) (art-rand x 1)))))
             (tall (* 2 h)) (px (make-string (* w tall) :initial-element #\Space :element-type 'base-char))
             ;; The fox in outline, for a window with no room for a filled one.
             (drawn '((:long 14
                 "                    /\\_/|"
                 " _.--..__________.-'  o  '-."
                 "(__.--'            \\     _.-*"
                 "      )   ______.   '--''"
                 "   __/ .-'       '. \\__"
                 " _/_.-'            '-._\\_")
                (:land 14
                 "                  /\\_/|"
                 "  .--.._________.' o  '-."
                 " (    ' )         \\   _.-*"
                 "  '-..-'  ____.  \\ '-'"
                 "      \\ \\'     \\ \\ \\"
                 "       \\_\\_     \\_\\_\\")
                (:tuck 13
                 "                /\\_/|"
                 "  __.--.______-'  o  '-."
                 " (__..-'         \\    _.-*"
                 "      (   ____    )-''"
                 "       \\ \\ __\\ \\_/"
                 "        '-.__'--._\\")
                (:push 14
                 "                   /\\_/|"
                 "     .-.________.-'  o  '-."
                 " .--'  /          \\    _.-*"
                 "(__.--(    ____.   '-''"
                 "       \\ \\'     './ /"
                 "      _/_/     _/_.'")
                (:sit 8
                 "        /\\_/|_"
                 "       /  o   '-."
                 "       |    __.-*"
                 "      /    /"
                 "     /    |"
                 " .--/ .   |\\"
                 "(__'-(_/|_|_)")
                (:up 8
                 "           __.*"
                 "       |\\.'  /"
                 "      /  o .'"
                 "      |   /"
                 "     /    |"
                 " .--/ .   |\\"
                 "(__'-(_/|_|_)")
                (:swish 8
                 "        /\\_/|_"
                 " _     /  o   '-."
                 "( \\    |    __.-*"
                 " \\ \\  /    /"
                 "  \\ '/    |"
                 "   '/ .   |\\"
                 "    '(_/|_|_)")
                (:swash 10
                 "          /\\_/|_"
                 "         /  o   '-."
                 "         |    __.-*"
                 "        /    /"
                 "       /    |"
                 " _.---/ .   |\\"
                 "(_.---'(_/|_|_)")
                ;; And for one with four rows.
                (:leap 8
                 "          /\\_/|"
                 " _.-.____.' o '*"
                 "(__.  ___  .-'"
                 "  /_.'   '._\\ ")
                (:trot 8
                 "          /\\_/|"
                 " _.-.____.' o '*"
                 "(__.  ___  .-'"
                 "   \\_\\_ /_/ ")
                (:rest 5
                 "    /\\_/|"
                 "    | o '*"
                 " _ /  /"
                 "(_'(_/|_)")))
             (glints nil)               ; snow that catches the light
             (land (art-still
                    (lambda (c f) (declare (ignore f))
                      (dotimes (i (floor (* w h) 55))
                        (let ((x (floor (* w (art-rand i 2)))) (y (* h (art-rand i 3))))
                          (when (< y (- (aref fell x) 1)) (art-put c x y #\.))))
                      (dotimes (x w)
                        (let ((top (floor (aref fell x))))
                          (art-put c x (if (< mx x right) (1- top) top)
                                   (if (< (aref grain x) 0.75) #\_ #\~))
                          (loop for y from (+ top 2) below h
                                do (let ((r (art-rand (+ x (* y w)) 4)))
                                     (cond ((< r 0.05) (art-put c x y #\~)) ((< r 0.09) (art-put c x y #\.))
                                           ((< r 0.17) (push (cons x y) glints)))))))
                      ;; Spruces, nearer ones taller, and one house with a fire in.
                      (flet ((spruce (x foot size)
                               (loop for k below size for y from (- foot size)
                                     for half = (+ (floor k 3) (mod k 3))
                                     do (loop for i from (- x half) to (+ x half)
                                              do (art-put c i y (cond ((= half 0) #\A)
                                                                      ((= i (- x half)) #\/)
                                                                      ((= i (+ x half)) #\\) (t #\-)))))
                               (art-put c x foot #\H)))
                        (dotimes (i (floor w 10))
                          (let* ((x (floor (* w (art-rand i 6))))
                                 (size (+ 3 (* 3 (floor (* (- h my) (+ 0.03 (* 0.1 (art-rand i 7)))))))))
                            (unless (or (< (- mx (* 0.4 size) 2) x (+ right (* 0.4 size) 1))
                                        (and (> mx 20) (< -4 (- x right (* 0.36 (- w right)))
                                                          (if big 30 17))))
                              (spruce x (min (- h 2)
                                             (+ (floor (aref fell x)) 1
                                                (floor (* (- h (aref fell x)) (art-rand i 8))))) size)))))
                      (when (> mx 20)
                        ; twice the house on a big window
                        (let ((x (+ right (floor (* 0.36 (- w right))))) (k (if big 2 1)))
                          (loop for row in '("    WWWW" "  WWWWWWWW" " WWWWWWWWWW" "  H  __  H" "  H HOOH H"
                                             "  H______H") for j from 0
                                do (loop for ch across row for i from 0
                                         do (dotimes (a k)
                                              (dotimes (b k)
                                                (art-put c (+ x (* k i) a)
                                                         (+ (- h (* 6 k)) (* k j) b) ch)))))))
                      (setf glints (remove #\Space glints :test-not #'char= :key
                                           (lambda (g) (char c (+ (car g) (* line (cdr g))))))))))
             ;; When each column of sky goes up, and when it goes out again.
             (lit (let ((v (make-array w)))
                    (dotimes (x w v)
                      (setf (aref v x) (if (< x mid) (* 46.0 (/ (+ x 6) (+ mid 6)))
                                           (+ 60 (* 16.0 (/ (- x mid) (- w mid))))))))))
        (labels
            ((ground (x) (* 2 (aref fell (max 0 (min (1- w) (floor x))))))
             (disc (x y r ink)
               (loop for j from (max 0 (ceiling (- y r 0.5))) to (min (1- tall) (floor (- (+ y r) 0.5)))
                     for d = (- (+ j 0.5) y)
                     for half = (max 0.5 (sqrt (max 0.0 (- (* r r) (* d d)))))
                     for from = (max 0 (round (- x half))) for to = (min w (round (+ x half)))
                     when (< from to) do (fill px ink :start (+ from (* w j)) :end (+ to (* w j)))))
             (limb (a b r r2 ink)       ; between two joints, from one thickness to another
               (destructuring-bind ((x . y) (x2 . y2)) (list a b)
                 (let ((n (max 1 (ceiling (max (abs (- x2 x)) (abs (- y2 y)))
                                          (max 0.8 (* 0.6 (min r r2)))))))
                   (dotimes (i (1+ n))
                     (let ((k (/ i (float n))))
                       (disc (+ x (* k (- x2 x))) (+ y (* k (- y2 y)))
                             (max 0.55 (+ r (* k (- r2 r)))) ink))))))
             (ink (c)                   ; two pixels to a character
               (loop for row below h for a = (* 2 w row) for b = (+ a w) for o = (* line row)
                     for from = (position #\Space px :start a :end (+ b w) :test-not #'char=)
                     when from
                       do (dotimes (x w)
                            (let ((p (char px (+ a x))) (q (char px (+ b x))))
                              (unless (char= p q #\Space)
                                (setf (char c (+ o x))
                                      (art-inked (cond ((char= p #\Space) #\_) ((char= q #\Space) #\")
                                                       (t #\#))
                                                 (digit-char-p (if (char= p #\Space) q p))))))))
               (fill px #\Space))
             ;; Its joints: hip, shoulder, head, nose, then knee and foot of the near
             ;; fore and hind leg and the far ones, then three along the tail. In
             ;; units, from a point on the ground under its middle.
             (running (p)
               (flet ((leg (x y p fore)
                        (let* ((a (* 0.75 (sin p))) (fold (* 1.1 (max 0.0 (cos p))))
                               (kx (+ x (* 3.6 (sin a)))) (ky
                                                            (+ y (* 3.6 (cos a)))) (b (if fore (- a fold)
                                                                                          (- a (* 0.4 fold) 0.25))))
                          (list (list kx ky) (list (+ kx (* 3.9 (sin b)))
                                                   (min -0.3 (+ ky (* 3.9 (cos b)))))))))
                 (let* ((rise (* 0.7 (sin p))) (rock (* 0.5 (cos p))) (hip (- -7.0 rise rock))
                        (top (+ -7.2 (- rise) rock)))
                   (append `((-5 ,hip) (4.5 ,top) (8 ,(- top 3.6 rock)) (11.4 ,(- top 2.4 rock)))
                           (leg 4.5 top p t) (leg -5 hip (+ p 2.6)
                                                  nil) (leg 4.2 top (+ p 0.9)
                                                            t) (leg -4.8 hip (+ p 3.4) nil)
                           `((-9 ,(+ hip -0.6 (* 0.8 (sin (- p 1)))))
                             (-13 ,(+ hip 0.2 (* 1.4
                                                 (sin (- p 1.8))))) (-16.4
                                                                      ,(+ hip 0.4 (* 2 (sin
                                                                                         (- p 2.6))))))))))
             (sitting (sweep up)
               `((-3.2 -2.3) (1.4 -7.6) (,(+ 3.4 (* -0.8 up)) ,(- -11 (* 0.6 up)))
                 (,(+ 6.4 (* -1.6 up)) ,(- -10.4 (* 2.6 up)))
                 (1.9 -4) (2.2 -0.4) (0.6 -3.4) (0.4 -0.4) (2.8 -4) (3.4 -0.4) (0.2 -3) (1.2 -0.4)
                 (-6.4 ,(- -1.4 (* 1.0 (abs sweep)))) (,(- -9.4 (* 0.8 sweep))
                                                        ,(- -1.4 (* 3.4 (abs sweep))))
                 (,(- -11.6 (* 1.6 sweep)) ,(- -1.6 (* 6 (abs sweep))))))
             (fox (x joints)
               (destructuring-bind (hip top head nose k1 f1 k2 f2 k3 f3 k4 f4 t1 t2 t3)
                   (mapcar (lambda (j) (let ((x (+ x (* u (first j)))))
                                         (cons x (+ (ground x) (* u (second j)))))) joints)
                 (flet ((part (a b r r2 ink) (limb a b (* u r) (* u r2) ink)))
                   (part top k3 1.0 0.8 #\3) (part k3 f3 0.75 0.6
                                                   #\3) (part hip k4 1.3 0.9 #\3) (part k4 f4 0.75 0.6 #\3)
                   (part hip t1 0.9 1.5 #\1) (part t1 t2 1.5 1.9 #\1) (part t2 t3 1.8 0.5 #\2)
                   (part hip top 1.5 1.8 #\1) (part top head 1.6 1.3 #\1)
                   (let ((side (cons (car head) (+ (cdr head) (* 0.7 u))))) (part side nose 1.0 0.4 #\2))
                   (part head nose 1.5 0.5 #\1)
                   (dolist (ear '(-1.2 0.3))
                     (part (cons (+ (car head) (* u ear)) (- (cdr head) u))
                           (cons (+ (car head) (* u (- ear 0.5))) (- (cdr head) (* 3.1 u))) 0.7 0.3 #\1))
                   (part hip k2 1.5 0.9 #\1) (part k2 f2 0.8 0.65
                                                   #\3) (part top k1 1.2 0.9 #\1) (part k1 f1 0.8 0.65 #\3))
                 t3))
             (sketch (c x f)            ; the same fox by hand; answers where its tail is
               (let* ((pose (cond ((< my 8)
                                   (if (<= 47 f 95) :rest (nth (mod (floor (place f) (* 6 u)) 2)
                                                               '(:leap :trot))))
                                  ((not (<= 47 f 95)) (nth (mod (floor (place f) (* 3.6 u)) 4)
                                                           '(:long :land :tuck :push)))
                                  ((<= 56 f 70) (nth (mod (floor f 2) 4)
                                                     '(:sit :swish :sit :swash))) ((<= 73 f 91)
                                                                                   :up) (t :sit)))
                      (low (if (member pose '(:long :land :tuck :push)) 2 (if (< my 8) 1 0))) (i (floor x))
                      (foot (- (floor (ground x) 2) (if (< mx x right) 1 0))))
                 (destructuring-bind (anchor &rest lines) (rest (assoc pose drawn))
                   (loop with rows = (length lines) for l in lines for row from 0
                         ; and a margin of dark
                         do (loop for k from (- (position #\Space l :test-not #'char=) 2) below
                                  (+ (length l) 2)
                                  do (let* ((ch (if (< -1 k (length l)) (char l k) #\Space))
                                          (*art-ink* (cond ((or (char= ch #\*)
                                                                (and (< k 4) (< (if (= low 0)
                                                                                    (- rows row 1) row) (if
                                                                                                          (eq pose :swish) 7 3)))) 2)
                                                            ((>= row (- rows low)) 3) (t 1))))
                                       (art-put c (+ i (- k anchor)) (+ foot row 1 (- rows)) ch)))))
                 (cons (- x (if (= low 2) 14 8)) (- (ground x) (if (= low 2) 7 3)))))
             (place (f)                 ; along the fells
               (let ((in (* -20 u)) (stop mid) (out (+ w (* 22 u))))
                 (cond ((< f 46) (+ in (* (- stop in) (- 1 (expt (- 1 (/ f 46.0)) 1.5)))))
                       ((< f 94) stop)
                       (t (min out (+ stop (* (- out stop) (expt (/ (- f 94) 42.0) 1.5))))))))
             (pose (f)
               (let* ((run (running (/ (place f) (* 2.3 u)))) (up (max 0.0 (min 1.0 (/ (- f 70) 8.0))))
                      (sit (max 0.0 (min 1.0 (/ (- f 44) 7.0) (/ (- 97 f) 7.0)))))
                 (if (= sit 0) run
                     (mapcar (lambda (a b) (mapcar (lambda (a b) (+ a (* sit (- b a)))) a b)) run
                             (sitting (if (< 56 f 70) (sin (* (- f 56) 0.9))
                                          (* 0.12 (sin (* f 0.3)))) up)))))
             (curtain (c f foot-of tall-of glow-of slow seed)
               (let ((turn (* +art-turn+ (/ f (float n)))))
                 (dotimes (x w)
                   (let ((glow (funcall glow-of x)))
                     (when (> glow 0.05)
                       (let* ((fold (+ (sin (+ (* x 0.11) seed (* slow turn)))
                                       (sin (- (* x 0.047) seed (* 2 turn)))))
                              (ray (+ (aref grain (mod (+ x seed) w))
                                      (* 0.35 (sin (+ (* x 0.6) (* 3 slow turn) fold)))))
                              (foot (floor (funcall foot-of x fold))) (tall (* glow (funcall tall-of x)
                                                                               (+ 0.45 (* 0.55 ray)))))
                         (when (> (+ ray (* 0.5 glow)) 0.52)
                           (loop for y from foot downto (max 0 (- foot (floor tall))) for i from 0
                                 for o = (+ x (* y line))
                                 do (when (< y h)
                                      (setf (char c o) (cond ((< i (* 0.45 tall)) (if (> ray 0.9) #\! #\|))
                                                             ((< i (* 0.75 tall)) #\:) (t #\'))))))))))))
             (glow (x f) (max 0.0 (min 1.0 (/ (- f (aref lit x)) 9.0)
                                       (/ (- (+ 118 (* 24.0 (/ x w))) f) 16.0)))))
          (art-frames n
            (lambda (c f)
              (replace c land)
              (art-stars c f n (floor (* w my) 90) ". . ." :bottom (floor (* 0.8 my)) :seed 3)
              (curtain c f (lambda (x fold) (+ (* 0.3 (aref fell x)) (* 0.07 my fold)))
                       (lambda (x) (* 0.42 (aref fell x)))
                       (lambda (x) (+ 0.3 (* 0.5 (glow x f)))) 1 5)
              (curtain c f (lambda (x fold) (- (* 0.72 (aref fell x)) (* 0.09 my (- 1 fold))))
                       (lambda (x) (* 0.62 (aref fell x)))
                       (lambda (x) (glow x f)) -1 0)
              (loop for (x . y) in glints when (> (glow x f) 0.6) do (art-put c x y #\,))
              (loop for y from my below (min h (+ my mh))
                    do (fill c #\Space :start (+ mx (* y line)) :end (+ right (* y line))))
              (when (> mx 20)           ; the chimney
                (dotimes (i 7)
                  (let ((k (mod (+ (/ i 7.0) (/ (* 3 f) (float n))) 1.0)))
                    (art-put c (+ right (floor (* 0.36 (- w right))) (if big 14 7) (* 3 k) (sin (* 5 k)))
                             (- h (if big 13 7) (* k (if big 9 5))) #\~))))
              (let ((x (place f)))
                (when (< f 140)
                  (let ((tip (if (< my 18) (sketch c x f) (fox x (pose f)))))
                    (ink c)
                    ;; What the tail kicks up.
                    (dotimes (j 14)
                      (let* ((then (- f j)) (sit (< 50 then 92)))
                        (when (and (>= then 0) (or (not sit) (< 56 then 72)))
                          (dotimes (i (if big 4 2))
                            (let* ((key (+ (* 7 then) i)) (x2 (if sit (car tip) (- (place then) (* 14 u)))))
                              (art-put c (+ x2 (* u 8 (- (art-rand key 11) 0.5)))
                                       (- (/ (ground x2) 2) (* u (+ (* 3 (art-rand key 12))
                                                                    (* j (+ 0.15 (* 0.4 (art-rand
                                                                                          key 13)))))))
                                       (if (< j 5) #\* #\+)))))))))))))))))

;;; Lights over snow: a glow along the horizon, windows with space round them, a
;;; cursor that takes its time.
(theme-look :shadow-strength 40 :shadow-style "glow" :density "roomy" :pane-gap 8
            :tab-style "underline" :cursor-animation 130 :cursor-blink "fade"
            :current-line-style "edge" :backdrop "glow" :backdrop-strength 35
            :font "Geist Mono")
