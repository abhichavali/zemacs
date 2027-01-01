;;;; arcade — winner stays on, loser buys the chips
;;;;
;;;; An original theme: a one-on-one cabinet in the back of a chip shop. The ground is
;;;; the glass with the lights off, and the accents are its two players and its neon.
;;;; Orange and red are Ox, cyan and ice are Wren, and pink, violet, yellow and green
;;;; are the sign over the road, the city, the sparks and a full health bar.
;;;;
;;;;   (load-theme "arcade")

(in-package :zemacs)

(let (;; The glass
      (glass  '(0.043 0.035 0.075))  ; #0b0913
      (bezel  '(0.024 0.020 0.035))  ; #060509
      (scan   '(0.090 0.075 0.149))  ; #171326
      (panel  '(0.149 0.125 0.251))  ; #262040
      (glare  '(0.227 0.192 0.388))  ; #3a3163
      ;; Lights off
      (city   '(0.357 0.310 0.525))  ; #5b4f86
      (haze   '(0.545 0.498 0.710))  ; #8b7fb5
      (token  '(0.925 0.902 1.000))  ; #ece6ff
      ;; Ox
      (orange '(1.000 0.604 0.290))  ; #ff9a4a
      (red    '(1.000 0.329 0.408))  ; #ff5468
      ;; Wren
      (cyan   '(0.310 0.890 0.961))  ; #4fe3f5
      (ice    '(0.663 0.769 1.000))  ; #a9c4ff
      ;; Neon
      (pink   '(1.000 0.435 0.812))  ; #ff6fcf
      (yellow '(1.000 0.894 0.361))  ; #ffe45c
      (green  '(0.424 0.941 0.541))  ; #6cf08a
      )
  (apply #'set-background glass)
  (apply #'set-foreground token)

  ;; The 22 every theme sets.
  (set-face "default"             token)
  (set-face "keyword"             pink :bold t)
  (set-face "function"            cyan)
  (set-face "type"                ice)
  (set-face "string"              green)
  (set-face "number"              orange)
  (set-face "comment"             haze :italic t)
  (set-face "constant"            yellow)
  (set-face "variable"            token)
  (set-face "operator"            pink)
  (set-face "punctuation"         haze)
  (set-face "heading-1"           yellow :bold t)
  (set-face "heading-2"           pink :bold t)
  (set-face "heading-3"           cyan :bold t)
  (set-face "bold"                token :bold t)
  (set-face "italic"              ice :italic t)
  (set-face "link"                cyan)
  (set-face "code"                orange)
  (set-face "markup"              haze)
  (set-face "modeline"            panel)
  (set-face "modeline-inactive"   bezel)
  (set-face "modeline-text"       token :bold t)

  ;; The twelve a theme may leave out.
  (set-face "region"              panel)
  (set-face "cursor"              yellow)
  (set-face "current-line"        scan)
  (set-face "line-number"         city)
  (set-face "line-number-current" yellow)
  (set-face "divider"             panel)
  (set-face "error"               red :bold t)
  (set-face "warning"             yellow :bold t)
  (set-face "match"               glare)
  (set-face "popup"               scan)
  (set-face "popup-border"        city)
  (set-face "accent"              pink))

;;; A fight, and then the loser wants another go.
;;;
;;; The two are drawn by hand, a pose at a time, in the same strokes and an ink
;;; each: at ten rows a person is an outline or nothing. A window tall enough
;;; gets skeletons instead, eleven angles a pose, moved from one pose to the
;;; next and filled in two pixels to a cell. Both follow one script.
;;;
;;; Put a coin in and there is no script. `arcade-fight.lisp' has the rules and
;;; the other fighter's mind, and `live', near the end, draws what it says with
;;; the same figures.
(theme-art (:ms 80 :full t :play 33
            :inks ("number" "constant" "function" "keyword" "comment" "error" "type" "default")
            :colors (("@*+0123456789" "constant") ("x" "error") ("{}()`,O" "comment") ("=" "string")
                     ("|_-.:[]/\\'" "line-number")))
  (let* ((w *art-width*) (h *art-height*) (line (1+ w)) (tall (* 2 h))
         (mx (first *art-menu*)) (my (second *art-menu*)) (mw (third *art-menu*))
         (style (cond ((> my 17) :limbs) ((> my 7) :drawn) (t :small)))
         ;; One unit: a fighter is about twenty of them, and has to fit over the menu.
         (u (ecase style (:limbs (/ (- (* 2 my) 5) 21.0)) (:drawn 0.8) (:small 0.45)))
         (px (make-string (* w tall) :initial-element #\Space :element-type 'base-char)))
    (labels
        ((disc (x y r ink)
           (if (< r 0.62)
               (let ((i (floor x)) (j (floor y)))
                 (when (and (< -1 i w) (< -1 j tall)) (setf (char px (+ i (* w j))) ink)))
               (loop for j from (max 0 (ceiling (- y r 0.5))) to (min (1- tall) (floor (- (+ y r) 0.5)))
                     for d = (- (+ j 0.5) y)
                     for half = (sqrt (max 0.0 (- (* r r) (* d d))))
                     for from = (max 0 (round (- x half))) for to = (min w (round (+ x half)))
                     when (< from to) do (fill px ink :start (+ from (* w j)) :end (+ to (* w j))))))
         (limb (a b r r2 ink)           ; between two joints, from one thickness to another
           (destructuring-bind ((x . y) (x2 . y2)) (list a b)
             (let ((n (max 1 (ceiling (max (abs (- x2 x)) (abs (- y2 y))) (max 0.8 (* 0.6 (min r r2)))))))
               (dotimes (i (1+ n))
                 (let ((k (/ i (float n))))
                   (disc (+ x (* k (- x2 x))) (+ y (* k (- y2 y))) (+ r (* k (- r2 r))) ink))))))
         ; the joint LENGTH away; an angle is degrees forward of straight down
         (reach (from angle length face)
           (let ((a (* angle 0.0174533)))
             (cons (+ (car from) (* face length (sin a))) (+ (cdr from) (* length (cos a))))))
         (bones (build pose x y face)   ; where every joint is, with the lowest of them standing at Y
           (destructuring-bind (trunk chest waist thigh shin leg upper-arm fore arm glove skull) build
             (destructuring-bind (lean nod sf ef sb eb hf kf hb kb turn) pose
               (declare (ignorable chest waist arm))
               (let* ((hip (cons x 0.0))
                      (neck (reach hip (- 180 (- lean turn)) trunk face))
                      (head (reach neck (- 180 (- nod turn)) (* 1.0 (+ skull 0.9)) face))
                      (sh (reach neck (+ turn (- lean) ) (* 0.16 trunk) face))
                      (elbow-f (reach sh (+ sf turn) upper-arm
                                      face)) (fist-f (reach elbow-f (+ ef turn) fore face))
                      (elbow-b (reach sh (+ sb turn) upper-arm
                                      face)) (fist-b (reach elbow-b (+ eb turn) fore face))
                      (knee-f (reach hip (+ hf turn) thigh
                                     face)) (foot-f (reach knee-f (+ kf turn) shin face))
                      (knee-b (reach hip (+ hb turn) thigh
                                     face)) (foot-b (reach knee-b (+ kb turn) shin face))
                      (toe-f (reach foot-f (+ kf turn 80)
                                    (* 1.9 leg) face)) (toe-b (reach foot-b (+ kb turn 80)
                                                                     (* 1.9 leg) face))
                      (all (list hip neck head sh elbow-f fist-f elbow-b fist-b knee-f foot-f knee-b foot-b
                                 toe-f toe-b))
                      (floor-y (+ (* 0.9 leg) (max (reduce #'max (mapcar #'cdr (nthcdr 8 all)))
                                      (+ (reduce #'max (mapcar #'cdr (list fist-f fist-b))) (- glove leg))
                                      (+ (cdr hip) (- waist leg)) (+ (cdr neck)
                                                                     (- chest leg)) (+ (cdr head)
                                                                                       (- skull leg))))))
                 (dolist (j all all) (incf (cdr j) (- y floor-y)))))))
         (draw (who build pose x y face)
           (destructuring-bind (hip neck head sh elbow-f fist-f elbow-b fist-b knee-f foot-f knee-b foot-b
                                    toe-f toe-b)
               (bones build pose x y face)
             (destructuring-bind (trunk chest waist thigh shin leg upper-arm fore arm glove skull) build
               (declare (ignore trunk thigh shin upper-arm fore))
               (let ((edge (min 0.9 (* 0.6 u))))   ; a gap of dark round whatever is in front
               (flet ((both (a b r r2 ink) (limb a b (+ r edge) (+ r2 edge) #\~) (limb a b r r2 ink))
                      (off (from angle length) (reach from angle length face)))
                 (let ((up (- 180 (- (second pose) (car (last pose))))) (thin (* 0.35 u)))
                   (if (eq who :ox)
                       (progn           ; the far side first, and darker
                         (both sh elbow-b arm arm
                               #\5) (both elbow-b fist-b arm arm #\5) (both fist-b fist-b glove glove #\5)
                         (both hip knee-b leg leg #\5) (both knee-b foot-b leg (* 0.9 leg)
                                                             #\5) (both foot-b toe-b (* 0.9 leg) (* 0.7 leg)
                                                                        #\5)
                         (both hip neck waist chest #\6)
                         (both hip knee-f (* 1.25 leg) leg #\1) (both knee-f foot-f leg (* 0.9 leg)
                                                                      #\1) (limb foot-f toe-f (* 0.9 leg)
                                                                                 (* 0.7 leg) #\2)
                         (both head (off head (- up 100) (* 1.2 skull)) skull (* 0.75 skull) #\1)
                         (dolist (side '(-1 1)) ; horns, out and then up
                           (let* ((root (off head (+ up (* side 55)) (* 0.9 skull)))
                                  (bend (off root (+ up (* side 80)) (* 0.8 skull))))
                             (limb root bend thin thin
                                   #\2) (limb bend (off bend (- up (* side 15))
                                                        (* 1.3 skull)) thin thin #\2)))
                         (limb sh elbow-f (* 1.15 arm) arm
                               #\1) (limb elbow-f fist-f arm arm #\1) (both fist-f fist-f glove glove #\2))
                       (progn
                         (both sh elbow-b arm arm
                               #\5) (both elbow-b fist-b arm arm #\5) (both fist-b fist-b glove glove #\5)
                         (both hip knee-b leg leg #\5) (both knee-b foot-b leg (* 0.9 leg)
                                                             #\5) (limb foot-b toe-b (* 0.8 leg) (* 0.6 leg)
                                                                        #\5)
                         (both hip neck waist chest #\3)
                         (both hip knee-f (* 1.2 leg) leg #\3) (both knee-f foot-f leg (* 0.8 leg)
                                                                     #\3) (limb foot-f toe-f (* 0.9 leg)
                                                                                (* 0.6 leg) #\8)
                         (both head head skull skull #\7)
                         (limb head (off head (- up 95) (* 1.9 skull)) (* 0.35 skull) (* 0.2 skull) #\2)
                         (loop for a in '(25 60 95) do
                           (limb (off head (+ up a) (* 0.8 skull))
                                 (off head (+ up a 10) (* 2.2 skull)) thin thin #\4))
                         (both sh elbow-f arm arm
                               #\3) (both elbow-f fist-f arm arm
                                          #\3) (both fist-f fist-f glove glove #\8))))))
               (list head fist-f fist-b foot-f foot-b neck hip))))
         (ink (c)                       ; pixels to characters: a digit is the ink it is in
           (loop for row below h for a = (* 2 w row) for b = (+ a w) for o = (* line row)
                 do (loop for x from (- (or (position #\Space px :start a :end b :test-not #'char=) b) a)
                          below w
                          for p = (char px (+ a x)) for q = (char px (+ b x))
                          for no-p = (or (char= p #\Space) (char= p #\~))
                          for no-q = (or (char= q #\Space) (char= q #\~))
                          do (cond ((and no-p no-q)
                                    (when (and (char= p #\~) (char= q #\~))
                                      (setf (char c (+ o x)) #\Space)))
                                   (t (setf (char c (+ o x))
                                            (art-inked (cond (no-p #\_) (no-q #\") (t #\#))
                                                       (digit-char-p (if no-p q p))))))))
           (fill px #\Space)))
      (flet ((v0 (drawn limbs) (ecase style (:limbs (* limbs u)) (:drawn drawn) (:small (* 0.6 drawn)))))
      (let* ((mid (+ mx (/ mw 2.0))) (roof (* 2 my)) (folk (cond ((< h 24) 1) ((< h 45) 2) (t 3)))
             (ground (* 2 (- h folk)))
             ;; The cabinet is as wide as the menu, or as wide as they need.
             (half (max (/ mw 2.0) (* 17 u))) (left (floor (- mid half))) (right (ceiling (+ mid half)))
             (back (- (/ half u) 6.4)) (back0 (- back))
             (far-left (- left (min (/ left 2.0)
                                    (* 16 u)))) (far-right (+ right (min (/ (- w right) 2.0) (* 16 u))))
             ;; How high a jump can go, and where the feet are of somebody hanging off the roof.
             (lift (ecase style (:limbs u) (:drawn (max 0.3 (min 1.0 (* 0.25 (- my 9))))) (:small 0.2)))
             (hang (+ roof (ecase style (:limbs (* 18 u)) (:drawn 16) (:small 4))))
             (ox-build (mapcar (lambda (v) (* v u)) '(6.4 3.5 2.6 3.9 4.0 1.45 3.6 3.5 1.25 1.8 1.9)))
             (wren-build (mapcar (lambda (v) (* v u)) '(5.4 1.7 1.25 4.6 4.8 1.0 3.3 3.3 0.8 1.1 1.55)))
             ;; What a small figure makes of a pose it has no drawing for.
             (much-as '((:punch :swing :hurl :load :jab :cross) (:kick :kick :low :fly-kick :chamber)
                        (:low :paw :scrape :run :stride :ram :over :fold :duck :tuck :gather :sit :climb)
                        (:up :flex :roar :rise :hang) (:back :hurt :snap :fly) (:down :down) (:bow :bow)))
             (cuts nil)
             (ox-drawn
              '((:guard 7
                 "      \\_/"
                 "     ( ._)  __"
                 "   .-'  '-./  )"
                 "  /  _    /  /"
                 " (  ( \\  |\\_/"
                 "  \\__)_\\_|"
                 "   /   _  \\"
                 "  /  /  \\  \\"
                 " (__/    \\__)")
                (:dip 7
                 "      \\_/"
                 "     ( ._)  __"
                 "   .-'  '-./  )"
                 "  /  _    /  /"
                 " (  ( \\__|\\_/"
                 "  \\__)_  _\\"
                 "   /  /  \\ \\"
                 " (___/   (__)")
                (:block 7
                 "      \\_/  _"
                 "     ( ._)/ )"
                 "   .-'  '/ /_"
                 "  /  _  / /  )"
                 " (  ( \\/_/ _/"
                 "  \\__)__/_/"
                 "   /   _  \\"
                 "  /  /  \\  \\"
                 " (__/    \\__)")
                (:snap 7
                 "    \\_/"
                 "   (_. )"
                 "   .-'  '-."
                 "  /  _     \\"
                 " (  ( \\   | )"
                 "  \\__)_\\__|/"
                 "   /   _  \\"
                 "  /  /  \\  \\"
                 " (__/    \\__)")
                (:load 9
                 "         \\_/"
                 "  ___   ( ._)"
                 " (   )-'   '-."
                 "  '-.__      _)__"
                 "       |    |  __)"
                 "       |____|-'"
                 "      /   _  \\"
                 "     /  /  \\  \\"
                 "    (__/    \\__)")
                (:swing 7
                 "      \\_/"
                 "     ( ._)"
                 "   .'    '--------.__"
                 "  /  .    .-------.__)"
                 " (  /|   |"
                 "  \\_)|___|__"
                 "   /  __    \\"
                 "  /  /  '--. \\"
                 " (__/      (__)")
                (:over 6
                 "          \\_/"
                 "    .---.( ._)"
                 "   /      '-."
                 "  |  .  \\    \\"
                 "  |__|\\  '._  '.__"
                 "  /  _ \\    '-.__ )"
                 " /  /  \\  \\"
                 "(__/    \\__)")
                (:hurt 7
                 " \\_/"
                 "(_. )_"
                 "  \\   '-.    __"
                 "  |    . '--'  )"
                 "   \\   |'-----'"
                 "   _\\  |__"
                 "  / _     \\"
                 " / /  '-.  \\"
                 "(_/     (__)")
                (:fold 7
                 "    .----."
                 "   /      '.\\_/"
                 "  /  /  _  ( ._)"
                 " |  ( _( )__)-'"
                 " |    '-'\\"
                 " /   _  \\ \\"
                 "(___/ (____)")
                (:paw 6
                 "    .---."
                 "   /     '--._\\_/"
                 "  |   _       (._)"
                 "  |  ( \\___.--'"
                 "  |   \\__) |"
                 "  /   _   \\"
                 " /  /  \\   \\"
                 "(__/    \\___)")
                (:scrape 8
                 "      .---."
                 "     /     '--._\\_/"
                 "    |   _       (._)"
                 "    |  ( \\___.--'"
                 "    |   \\__) |"
                 "   /  .---.  \\"
                 " _/  /     \\  \\"
                 "(___/       \\__)")
                (:run 7
                 "    .------.__\\_/"
                 "   /  _       (._)"
                 "  |  ( )___.--'"
                 "  /  _'-'\\"
                 " /  /   \\ \\___"
                 "(__/     \\____)")
                (:stride 7
                 "    .------.__\\_/"
                 "   /  _       (._)"
                 "  |  ( )___.--'"
                 " .-\\  '-'  \\"
                 "(   \\ \\  |  |"
                 " '--'\\_) |___)")
                (:ram 7
                 "   .-------.___\\_/"
                 "  /  _         (._)"
                 " |  ( \\____.--'"
                 " /  _\\__)   \\"
                 "/  /    '-.  \\__"
                 "'-'        '-.__)")
                (:toss 7
                 "        \\_/_"
                 "     .-(  '_)"
                 "   .'   '-."
                 "  /  _     \\__"
                 " (  ( \\   | _ )"
                 "  \\__)_\\__|'-'"
                 "   /   _  \\"
                 "  /  /  \\  \\"
                 " (__/    \\__)")
                (:flex 8
                 "  __   \\_/   __"
                 " (  ) ( ._) (  )"
                 "  \\ \\.-' '-./ /"
                 "   \\_       _/"
                 "     |     |"
                 "     |_____|"
                 "    /   _  \\"
                 "   /  /  \\  \\"
                 "  (__/    \\__)")
                (:roar 8
                 "        \\_/"
                 "  __   ( .O)  __"
                 " (  )-'    '-(  )"
                 "  '-._      _.-'"
                 "      |    |"
                 "      |____|"
                 "     /  _  \\"
                 "    /  / \\  \\"
                 "   (__/   \\__)")
                (:lift 8
                 "        \\_/"
                 "       ( ._)"
                 "     .-'  '-."
                 "   _/  .     )"
                 "  (  _/( )__/"
                 "   '-(_(_)_|"
                 "    /   _  \\"
                 "   /  /  \\  \\"
                 "  (__/    \\__)")
                (:hurl 6
                 "        \\_/"
                 "       ( ._)"
                 "    .-'   '------.__"
                 "   /  .   .------.__)"
                 "  /  /|   '------'_)"
                 "  \\_) |___|"
                 "   /   _  \\"
                 "  /  /  \\  \\"
                 " (__/    \\__)")
                (:fly 8
                 " \\_/"
                 "(_. )__      __.-|"
                 " / _   '---''  __|"
                 "( (_)._____.--'"
                 " \\_)       '-.__|")
                (:down 10
                 "  \\     ___"
                 "   (.) /   '--.___.-|"
                 "  /(__)_(__)_______.|")
                (:sit 6
                 "     \\_/"
                 "    ( ._)"
                 "   .'   '.    .-."
                 "  /  |    '--'   \\"
                 "  \\  |___.----.\\  \\"
                 "   \\_(_)-'    (_)__)")
                (:hang 7
                 "    __   __"
                 "    | | | |"
                 "    | \\_/ |"
                 "    |(   )|"
                 "    |'   '|"
                 "     \\    |"
                 "      |___|"
                 "      | | |"
                 "      |_|_|")
                (:climb 7
                 "        \\_/"
                 "      .( ._)"
                 "     /    '-."
                 "    |  .    _)__"
                 "    |  |\\__(____)"
                 "    /  /__ \\"
                 "   (__/ (___)")
                (:duck 7
                 "       \\_/"
                 "      ( ._)"
                 "    .-'  '-.__"
                 "   /  _      _)"
                 "  (  ( \\__.-'"
                 "   \\__)_  _\\"
                 "    / __/ \\ \\"
                 "   (__/  (__/")))
             (ox-small
              '((:stand 2
                 " \\_/"
                 "(|_|)"
                 " / \\")
                (:punch 2
                 " \\_/"
                 "(|_|--()"
                 " / \\")
                (:low 3
                 " ___\\_/"
                 "(__.-'"
                 "/ /")
                (:up 3
                 "()\\_/()"
                 "  |_|"
                 "  / \\")
                (:back 3
                 "\\_/"
                 " '\\_|)"
                 "  / \\")
                (:down 4
                 "\\__.___|")))
             (wren-drawn
              '((:stance 6
                 "      _"
                 "   ~-( )"
                 "      |    ."
                 "     /|\\  /"
                 "    ( | \\/"
                 "     \\|-'"
                 "     / \\"
                 "    /   \\"
                 "  _/     \\_")
                (:sway 6
                 "      _"
                 "   ~-( )"
                 "      |   ."
                 "     /|\\_/"
                 "     \\|-'"
                 "     / \\"
                 "    /  /"
                 "  _/   \\_")
                (:cock 6
                 "      _"
                 "   ~-( )"
                 "      |"
                 "   __/|\\_"
                 "  (__ | _)"
                 "      |"
                 "     / \\"
                 "    /   \\"
                 "  _/     \\_")
                (:jab 6
                 "      _"
                 "   ~-( )"
                 "      |_____()"
                 "     /|"
                 "    ( |"
                 "     \\|-'"
                 "     / \\"
                 "    /   \\"
                 "  _/     \\_")
                (:cross 5
                 "        _"
                 "     ~-( )_____()"
                 "       /|"
                 "      / |"
                 "     ( /'"
                 "      / \\_"
                 "    .'    \\"
                 "  _/      |_")
                (:duck 6
                 "       _"
                 "    ~-( )_"
                 "     /( | )"
                 "   .-'/ \\'-."
                 " _/   '-   \\_")
                (:chamber 5
                 "     _"
                 "  ~-( )"
                 "     |    ."
                 "    /|\\__/"
                 "    \\|___"
                 "     |   )"
                 "     |  /_"
                 "     |"
                 "    _|")
                (:kick 5
                 "  _"
                 "~( )_          _|"
                 "   \\\\_) ____.-'"
                 "    \\_.-'"
                 "     |"
                 "     |"
                 "     |"
                 "    _|")
                (:low 5
                 "    _"
                 " ~-( )"
                 "    \\\\__."
                 "     \\"
                 "     |\\"
                 "     | '-._"
                 "     |     '-._/"
                 "    _|")
                (:hurt 7
                 "  _"
                 "-( )__ ."
                 "    \\ \\_)"
                 "     )"
                 "    /"
                 "   / \\"
                 "  /   '--."
                 "_/       |_")
                (:block 6
                 "      _"
                 "   ~-( ) ."
                 "      | |"
                 "     /|_|)"
                 "    ( | |"
                 "     \\|_|"
                 "     / \\"
                 "    /   \\"
                 "  _/     \\_")
                (:fly 6
                 "          __/"
                 "   _   .-'"
                 "-~( )_/ .---/"
                 "   \\_  '"
                 "     '--")
                (:down 9
                 "   _"
                 "-~( )__.---.____|"
                 "     '--'       '")
                (:sit 5
                 "     _"
                 "  ~-( )"
                 "     |\\"
                 "    /| \\_ .-."
                 "  _/ |___/   \\_")
                (:tuck 5
                 "    .--."
                 "  ~( _/ )"
                 "   ( \\_ )"
                 "    '--'")
                (:fly-kick 5
                 "   _"
                 "-~( )   ."
                 "   \\\\__/     _/"
                 "    \\_____.-'"
                 "   / /"
                 "  '-.\\"
                 "     '")
                (:gather 7
                 "      _"
                 "   ~-( )"
                 "    _/|\\"
                 "  =(__|_)"
                 "      |"
                 "    .' '-."
                 "  _/     |_")
                (:rise 5
                 "      ()"
                 "    _ |"
                 " ~-( )|"
                 "    |_/"
                 "   /|"
                 "  ( |_"
                 "    | )"
                 "   / /"
                 "  '  '")
                (:bow 4
                 "       ___"
                 "     .'   \\ _"
                 "     | '--.( )"
                 "     |      ~"
                 "     |"
                 "     |"
                 "    _|_")))
             (wren-small
              '((:stand 1
                 " O"
                 "/|\\_"
                 "/ \\")
                (:punch 1
                 " O"
                 "/|---"
                 "/ \\")
                (:kick 1
                 " O  _/"
                 " |-'"
                 " |")
                (:low 1
                 " O_"
                 "(\\")
                (:up 1
                 " O/"
                 " |"
                 "/")
                (:back 2
                 "O"
                 " \\_/"
                 " / \\")
                (:down 3
                 "O__.__|")
                (:bow 1
                 " _"
                 "| O"
                 "|")))
             ;; Degrees forward of straight up (the trunk, the head) or straight
             ;; down (near arm, far arm, near leg, far leg: the whole of each, then
             ;; its lower half), and how far the whole body has gone over backwards.
             (poses '(:guard   (14  4  48 128  10 125  38  -4 -30 -42 0)
                      :dip     (20  6  54 132  14 130  50 -16 -36 -58 0)
                      :stance  ( 4  0  40 108  15 135  42   2 -34 -48 0)
                      :sway    ( 9  2  46 116  20 138  54 -10 -40 -62 0)
                      :block   (10 -4  75 165  60 160  34  -6 -34 -46 0)
                      :cock    (-4  2  10 130  20 140  34  -2 -30 -40 0)
                      :jab     (20  6  92  92  -5 110  46   8 -40 -48 0)
                      :cross   (32 12  10 100  95  92  52   8 -48 -62 0)
                      :swing   (32 12  10 100  95  92  52   8 -48 -62 0)
                      :load   (-12  2  60 120 -95 -10  26   2 -40 -30 0)
                      :over    (46 20   0  80  80  55  56  10 -50 -72 0)
                      :chamber ( 0  4  50 120 -10  90  95 -10 -12 -14 0)
                      :kick  (-32 -10  30  80 -50 -10 102  98  -4  -2 0)
                      :low   (-20  -6  40 100 -40  10  80  78  -6  -4 0)
                      :duck    (38 20  70 140  20 140  80 -30 -20 -95 0)
                      :snap  (-14 -34  30 100   0  80  32   0 -30 -36 0)
                      :hurt  (-28 -36  30  60 -20  30  30  10 -22 -30 0)
                      :fold    (40 40  30  50  10  40  40 -20 -20 -60 0)
                      :paw     (48 70  20  60 -10  30  40   0 -10 -60 0)
                      :scrape  (52 72  24  60 -14  30  44  -4 -55 -98 0)
                      :run     (56 72  60 130 -50  40  75 -20 -40 -84 0)
                      :stride  (56 72 -30  60  70 120 -35 -85  70  10 0)
                      :ram     (62 78 -40 -10 -60 -30  46  10 -58 -62 0)
                      :toss     (4 -40  40  90 -30  20  34   0 -34 -40 0)
                      :fly   (-22 -20  60  90  40  70  40  16  14 -10 48)
                      :bounce (-4 -14  50  70  20  60  34  0  10 -24 82)
                      :down   (-2 -4 -12 -20 -4 -6  -2   0  34 -46 88)
                      :sit   (-10 24 -46 -40 -40 -30  86  30  66 -4 0)
                      :flex    (4 -10 100 185 -100 -185 24  4 -24  -6 0)
                      :roar  (-12 -24 80 150 -80 -150  30   0 -30 -12 0)
                      :lift  (-20 4 40 105 25 95 34 2 -36 -34 0)
                      :hurl    (38 16 100  80  90  75  52   8 -46 -60 0)
                      :tuck    (40 40  60 100  40 100 110 -10  90 -30 0)
                      :fly-kick (-20 10 60 110 -60 -20 100  98  60 -40 0)
                      :gather  (12 -6 -30  60 -40  50  50 -20 -40 -70 0)
                      :rise   (-8 -25 165 175 -25  30  70 -10 -10 -20 0)
                      :bow     (70 80  10   0 -10  -5   3   2  -4  -6 0)
                      :hang    (0 -20 175 180 170 178  10   0  -8 -20 0)
                      :climb   (50 20  40  20  30  10 100 -30 -10 -40 0))))
        (flet ((v (drawn limbs) (+ mid (v0 drawn limbs))) (e (drawn limbs) (+ right (v0 drawn limbs))))
        (let* (
             ;; Where each of them is, and doing what, by frame: FRAME POSE X Y, and
             ;; how high the way there goes over the straight line, if it is a jump. A
             ;; place is given twice, in columns for a drawn figure and units for limbs.
             (ox `((0 :guard ,(v -16 back0) ,roof) (4 :dip ,(v -16 back0) ,roof)
                   (8 :guard ,(v -16 back0) ,roof)
                   (12 :dip ,(v -16 back0) ,roof) (15 :guard ,(v -11 -10) ,roof) (17 :dip ,(v -8 -8) ,roof)
                   (20 :block ,(v -7 -6) ,roof) (22 :block ,(v -8 -6.6) ,roof) (24 :guard ,(v -7 -6) ,roof)
                   (25 :snap ,(v -7 -6.5) ,roof) (28 :guard ,(v -9 -7) ,roof) (30 :load ,(v -10 -8) ,roof)
                   (34 :load ,(v -10 -8.4) ,roof) (36 :swing ,(v -7 -4.5)
                                                      ,roof) (38 :over ,(v -7 -3.6) ,roof)
                   (41 :hurt ,(v -6 -4.5) ,roof) (44 :hurt ,(v -8 -5.5) ,roof) (47 :guard ,(v -12 -9) ,roof)
                   (50 :paw ,(v -13 -9) ,roof) (52 :scrape ,(v -13 -9.4)
                                                   ,roof) (54 :paw ,(v -13 -9.4) ,roof)
                   (56 :scrape ,(v -13 -10) ,roof) (58 :run ,(v -11 -8) ,roof) (60 :stride ,(v -7 -5) ,roof)
                   (62 :ram ,(v -2 -2) ,roof) (65 :ram ,(v 0 -1.6)
                                                  ,roof) (68 :toss ,(v 1 1)
                                                             ,roof) (72 :guard ,(v 1 2) ,roof)
                   (75 :flex ,(v 1 2) ,roof) (78 :roar ,(v 1 2)
                                                 ,roof) (81 :flex ,(v 1 2) ,roof) (84 :guard ,(v 3 4) ,roof)
                   (87 :lift ,(e -13 -7) ,roof) (91 :lift ,(e -13 -7.5) ,roof) (93 :hurl ,(e -12 -5) ,roof)
                   (98 :hurl ,(e -12 -5) ,roof) (100 :guard ,(e -14 -6) ,roof) (102 :hurt ,(e -13 -7) ,roof)
                   (105 :hurt ,(e -15 -7.6) ,roof) (109 :fold ,(v -4 -3) ,roof) (113 :dip ,(v -7 -4) ,roof)
                   (115 :hurt ,(v -6 -4.4) ,roof) (116 :snap ,(v -8 -4.7)
                                                       ,roof) (117 :fold ,(v -9 -5) ,roof)
                   (118 :snap ,(v -9 -5.3) ,roof) (119 :hurt ,(v -8 -5.6)
                                                       ,roof) (120 :snap ,(v -9 -6) ,roof)
                   (122 :fold ,(v -10 -6) ,roof) (124 :hurt ,(v -9 -6.2)
                                                      ,roof) (127 :hurt ,(v -10 -6.4) ,roof)
                   (137 :fly ,far-left ,ground ,(* 9 u)) (141 :down ,(- far-left (* 2 u)) ,ground ,(* 4 u))
                   (146 :down ,(- far-left (* 2 u))
                        ,ground) (148 :sit ,far-left ,ground) (151 :duck ,(- left (* 6 u)) ,ground)
                   (153 :hang ,(- left (* 3.8 u)) ,hang) (155 :hang ,(- left (* 3.8 u)) ,hang)
                   (157 :climb ,(+ left (v0 6 2)) ,roof ,(* 2 u)) (160 :guard ,(v -16 back0) ,roof)))
             (wren `((0 :stance ,(v 16 back) ,roof) (3 :sway ,(v 16 back) ,roof)
                     (6 :stance ,(v 16 back) ,roof)
                     (9 :sway ,(v 16 back) ,roof) (12 :stance ,(v 13 back) ,roof) (15 :sway ,(v 9 9) ,roof)
                     (18 :cock ,(v 7 8) ,roof) (21 :jab ,(v 6 6.6)
                                                   ,roof) (22 :jab ,(v 6 6.6)
                                                              ,roof) (23 :cock ,(v 5 7) ,roof)
                     (25 :cross ,(v 5 6) ,roof) (27 :cross ,(v 5 6)
                                                    ,roof) (29 :stance ,(v 6 7)
                                                               ,roof) (32 :sway ,(v 6 7) ,roof)
                     (35 :duck ,(v 9 6.5) ,roof) (39 :chamber ,(v 11 8)
                                                     ,roof) (41 :kick ,(v 8 8)
                                                                ,roof) (44 :kick ,(v 7 8) ,roof)
                     (45 :chamber ,(v 7 8.5)
                         ,roof) (48 :stance ,(v 8 8)
                                    ,roof) (51 :sway ,(v 8 8) ,roof) (54 :stance ,(v 8 8) ,roof)
                     (57 :sway ,(v 8 8) ,roof) (59 :block ,(v 9 8.4)
                                                   ,roof) (62 :hurt ,(v 11 8.6)
                                                              ,roof) (65 :hurt ,(v 15 9) ,roof)
                     (75 :fly ,far-right ,ground ,(* 8 u)) (79 :down ,(+ far-right (* 2 u))
                                                               ,ground ,(* 4 u))
                     (84 :down ,(+ far-right (* 2 u)) ,ground) (86 :sit ,(+ far-right (* 2 u)) ,ground)
                     (90 :stance ,(+ far-right u)
                         ,ground) (93 :duck ,far-right ,ground) (95 :duck ,far-right ,ground)
                     (98 :tuck ,(/ (+ far-right right (* 7 u)) 2.0) ,(- (/ (+ roof ground) 2.0) (* 7 u))
                         ,(* 2 u))
                     (102 :fly-kick ,(e -2 6) ,(- roof (* 3 lift))
                          ,(* 2 lift)) (105 :fly-kick ,(e -3 5.4) ,(- roof (* 3 lift)))
                     (107 :duck ,(e -5 -3.5)
                          ,roof ,lift) (109 :gather ,(e -6 -4) ,roof) (112 :gather ,(e -6 -4) ,roof)
                     (114 :chamber ,(v 9 9)
                          ,roof) (115 :kick ,(v 8 8.5) ,roof) (116 :chamber ,(v 8 8.2) ,roof)
                     (117 :low ,(v 6 8) ,roof) (118 :chamber ,(v 7 7.8) ,roof) (119 :kick ,(v 6 7.5) ,roof)
                     (120 :chamber ,(v 5 7)
                          ,roof) (121 :duck ,(v 3 3.5) ,roof) (124 :rise ,(v 2 1) ,(- roof lift))
                     (127 :rise ,(v 2 1) ,(- roof (* 2 lift))) (130 :rise ,(v 3 3)
                                                                    ,(- roof (* 5 lift))) (133
                                                                                            :duck ,(v 6 6) ,roof)
                     (138 :stance ,(v 6 6) ,roof) (141 :bow ,(v 6 6)
                                                       ,roof) (147 :bow ,(v 6 6)
                                                                   ,roof) (150 :stance ,(v 8 7) ,roof)
                     (153 :sway ,(v 12 12) ,roof) (156 :stance ,(v 15 back)
                                                       ,roof) (158 :sway ,(v 16 back) ,roof)
                     (160 :stance ,(v 16 back) ,roof)))
             ;; A hit: its frame, whose it is, what it costs, how loud it is.
             (hits '((21 :wren 0 1) (25 :wren 9 2) (41 :wren 15 3) (62 :ox 58 4) (102 :wren 20 3)
                     (115 :wren 7 2) (117 :wren 7 2) (119 :wren 7 2) (124 :wren 35 5)))
             (before nil) (sparks nil)
             (limber nil) (was nil)     ; how each of them stood a turn ago, in a fight
             (across (if (eq style :limbs) 4 1)) (down (ceiling across 2)) ; a letter's pixel
                 (font '(#\R "1111010001111101001010001" #\O "0111010001100011000101110" #\U
                         "1000110001100011000101110"
                         #\N "1000111001101011001110001" #\D "1111010001100011000111110" #\1 "0010001100001000010001110"
                         #\F "1111110000111101000010000" #\I "0111000100001000010001110" #\G "0111110000101111000101111"
                         #\H "1000110001111111000110001" #\T "1111100100001000010000100" #\K "1000110010111001001010001"
                         #\. "0000000000000000110001100" #\2 "1111000001011101000011111"
                         #\3 "1111000001011100000111110" #\Y "1000101010001000010000100"
                         #\W "1000110001101011101110001" #\L "1000010000100001000011111"
                         #\S "0111110000011100000111110" #\E "1111110000111101000011111"
                         #\M "1000111011101011000110001" #\A "0111010001111111000110001"))
                 (sky (art-still
                       (lambda (c f) (declare (ignore f))
                         (dotimes (i (floor (* w my) 60))
                           (art-put c (* w (art-rand i 1)) (+ 2 (* my (art-rand i 2))) #\.))
                         ;; The street: roofs, walls, and somebody up late.
                         (loop with x = -3 for i from 0 while (< x w)
                               do (let* ((wide (+ 8 (floor (* 8 (art-rand i 5)))))
                                         (top (floor (+ (* my 0.4) (* my 0.9 (art-rand i 6))))))
                                    (unless (< (- left wide 1) x (+ right 1))
                                      (loop for k from 1 below wide do (art-put c (+ x k) top #\_))
                                      (loop for y from (1+ top) below (- h folk)
                                            do (art-put c x y #\|) (art-put c (+ x wide) y #\|)
                                               (when (oddp (- y top))
                                                 (loop for k from 2 below (1- wide) by 3
                                                       when (< (art-rand (+ k (* 31 y)) i)
                                                               0.4) do (art-put c (+ x k) y #\:)))))
                                    (incf x (1+ wide))))
                         (when (> left 14)
                           (art-sprite c (- left 13) (+ my 2) '(".---------." "|         |" "'---------'"))
                           (let ((*art-ink* 4)) (art-text c (- left 10) (+ my 3) "CHIPS")))
                         ;; What they are standing on is the top of the cabinet.
                         (loop for x from left below right do (art-put c x (1- my) #\_))
                         (loop for y from my below (- h folk)
                               do (art-put c (1- left) y #\|) (art-put c right y #\|)
                                  (when (< y (+ my (fourth *art-menu*))) (art-put c (1- mx) y #\|)
                                    (art-put c (+ mx mw) y #\|)))
                         (let ((under (+ my (fourth *art-menu*))))
                           (when (> (- h folk under) 6)
                             (loop for x from left below right do (art-put c x under #\_)
                                   (art-put c x (+ under 5) #\_))
                             (art-sprite c (+ mx 5) (+ under 1)
                                         '("  _" " (_)     .-.  .-.  .-." "  |      '-'  '-'  '-'" "[___]"))
                             (art-sprite c (+ mx mw -16) (+ under 2) '("[        ]" "[   ||   ]"))
                             (let ((*art-ink* 2)) (art-text c (+ mx mw -14) (+ under 2) "1 COIN"))))
                         (loop for x from 0 below w
                               do (unless (<= (1- left) x right)
                                    (when (char= #\Space (char c (+ x (* line (- h folk 1)))))
                                      (art-put c x (- h folk 1) #\_))))))))
            (labels
                ((health (who f)
                   (max 0 (min 100 (- (+ 100 (* 11 (max 0 (- f 148))))
                                      (loop for (at by cost) in hits when (and (>= f at) (not (eq by who)))
                                            sum cost)))))
                 (at (f track)               ; the pose, x and y at frame F
                   (loop for (now next) on track
                         when (<= (first now) f (1- (first next)))
                           do (destructuring-bind (f0 p0 x0 y0 &rest r0) now
                                (declare (ignore r0))
                                (destructuring-bind (f1 p1 x1 y1 &optional over) next
                                  (let* ((k (/ (- f f0) (float (- f1 f0)))) (s (* k k (- 3 (* 2 k))))
                                         (go (if over k s)))
                                    ; in the air the pose comes first
                                    (when over (setf s (min 1.0 (* 2.2 k))))
                                    (return (list (cond ((not (eq style :limbs))
                                                         (if (and over (> k 0.15)) p1 p0))
                                                        (t (mapcar (lambda (a b) (+ a (* s (- b a))))
                                                                   (getf poses p0) (getf poses p1))))
                                                  (+ x0 (* go (- x1 x0)))
                                                  (- (+ y0 (* go (- y1 y0)))
                                                     (if over (* 4 over k (- 1 k)) 0)))))))))
                 ; a drawing, turned round if she is in it: (LEFT LINES HEAD STRIKE)
                 (cut (who pose)
                   (let* ((small (eq style :small))
                          (pose (if small (or (first (find pose much-as :key #'rest :test #'member)) :stand)
                                    pose))
                          (key (cons who pose)))
                     (or (cdr (assoc key cuts :test #'equal))
                         (destructuring-bind (name anchor &rest lines)
                           (assoc pose (if (eq who :ox) (if small ox-small ox-drawn)
                                           (if small wren-small wren-drawn)))
                           (declare (ignore name))
                           (when (eq who :wren)
                             (let ((wide (reduce #'max (mapcar #'length lines))))
                               (setf anchor (- wide 1 anchor)
                                     lines (loop for l in lines
                                                 collect (map 'string (lambda (ch)
                                                                        (case ch (#\/ #\\) (#\\ #\/)
                                                                          (#\( #\)) (#\) #\() (t ch)))
                                                              (reverse (concatenate
                                                                         'string l (make-string
                                                                                     (- wide (length l)) :initial-element #\Space))))))))
                           (let ((head nil) (strike nil) (high (length lines)))
                             (loop for l in lines for row downfrom high
                                   do (let ((at (some (lambda (s) (search s l)) '("\\_/" "( )" "(.)" "O")))
                                            (tip (if (eq who :ox) (length l)
                                                     (position #\Space l :test-not #'char=))))
                                        (when (and at (not head))
                                          (setf head (cons (- (1+ at) anchor) (- 1 (* 2 row)))))
                                        (when (and tip (or (not strike)
                                                           (if (eq pose :rise) nil
                                                               (if (eq who :ox) (> (- tip anchor)
                                                                                   (car strike)) (< (- tip
                                                                                                       anchor) (car strike))))))
                                          (setf strike (cons (- tip anchor) (- 1 (* 2 row)))))))
                             (let ((made (list (- anchor) lines (or head (cons 0 (* -2 high))) strike)))
                               (push (cons key made) cuts)
                               made))))))
                 (stroke (c who pose x y &optional dim)   ; one of them, by hand
                   (destructuring-bind (dx lines head strike) (cut who pose)
                     (let ((x (floor x)) (y (floor y 2)) (high (length lines))
                           (mine (cond (dim 5) ((eq who :ox) 1) (t 3))))
                       (loop for l in lines for row from (- y high)
                             do (let* ((from (position #\Space l :test-not #'char=))
                                       (horns (and (eq who :ox) (< (- row (- y high)) 2) (search "\\_/" l)))
                                       (boots (and (eq who :ox) (> high 6) (= row (1- y)))))
                                  (loop for i from from below (length l)
                                        do (let* ((ch (char l i))
                                                  (*art-ink* (cond (dim 5) (boots 2)
                                                                   ((and horns (<= horns i (+ horns 2))) 2)
                                                                   ((or (char= ch #\~) (and (char= ch #\-)
                                                                                            (search "~-~" (concatenate 'string "~" (subseq l (max 0 (1- i)) (min (length l) (+ i 2)))))) ) 4)
                                                                   (t mine))))
                                             (art-put c (+ x dx i) row ch)))))
                       (flet ((point (p) (cons (+ x (car p)) (+ (* 2 y) (cdr p)))))
                         (list (point head) (point strike) (point strike) (point strike) (point strike)
                               (cons x (- (* 2 y) high)) (cons x (- (* 2 y) (floor high 2))))))))
                 (person (c who pose x y)
                   (cond ((not (eq style :limbs)) (stroke c who pose x y))
                         ((eq who :ox) (draw :ox ox-build pose x y 1))
                         (t (draw :wren wren-build pose x y -1))))
                 (ball (c x y size)
                   (if (eq style :limbs)
                       (progn (disc x y (* u size) #\1) (disc x y (* 0.6 u size) #\2))
                       (let ((*art-ink* 2))
                         (cond ((or (eq style :small) (< size 0.9))
                                (art-sprite c (- x 1) (* 0.5 y) '("()")))
                               ((< size 1.5) (art-sprite c (- x 1) (* 0.5 y) '("( )")))
                               (t (art-sprite c (- x 2) (1- (* 0.5 y)) '(" .-." "( * )" " '-'")))))))
                 (words (c text left)         ; big letters, behind everybody
                   (loop for ch across text for left from (floor left) by (* 6 across)
                         do (loop for bit across (or (getf font ch) "") for i from 0
                                  when (char= bit #\1)
                                    do (loop for y from (+ 3 (* down (floor i 5))) repeat down
                                             do (loop for x from (+ left (* across (mod i 5))) repeat across
                                                      do (art-put c x y (if (eq style :limbs) #\: #\#)))))))
                 (burst (c x y age size)
                   (if (eq style :limbs) (blaze c x y age size)
                       ; a small one: it is not what there is to see
                       (let ((x (floor x)) (y (floor y 2)))
                         (case age
                           (0 (art-put c x y #\*))
                           (1 (loop for (dx dy ch) in '((-2 0 #\-) (2 0 #\-) (-1 -1 #\\) (1 -1 #\/)
                                                        (-1 1 #\/) (1 1 #\\))
                                    do (let ((*art-ink* 2)) (art-put c (+ x dx) (+ y dy) ch))))
                           ((2 3) (loop for (dx dy) in (if (> size 2)
                                                           '((-4 -1) (4 -1) (-3 1) (4 1) (0 -2)
                                                             (1 2)) '((-3 -1) (3 -1)))
                                        do (let ((*art-ink* 2))
                                             (art-put c (+ x (if (= age 3) (* 1.5 dx) dx)) (+ y dy)
                                                      (if (= age 2) #\' #\.)))))))))
                 (blaze (c x y age size)
                   (let ((r (* u size (+ 0.9 (* 0.8 age)))) (n (+ 5 (* 2 size))))
                     (dotimes (i n)
                       (let ((a (+ (* +art-turn+ (/ i (float n))) (* 0.7 size))))
                         (art-put c (+ x (* r (cos a))) (* 0.5 (+ y (* r (sin a)))) (char "**+++" age))
                         (when (> size 2) (art-put c (+ x (* 0.55 r (cos a)))
                                                   (* 0.5 (+ y (* 0.55 r (sin a)))) (char "@@*+'" age)))))))
                 (dust (c x y age)
                   (dotimes (i 5)
                     (dolist (side '(-1 1))
                       (art-put c (+ x (* side u (+ 3 (* i 1.2) (* age (+ 0.6 (* 0.5 i))))))
                                (- (* 0.5 y) 1 (* age (art-rand i 9) 0.5)) (char ",`" (mod i 2))))))
                 (bar (c from step health before) ; full by the clock, empty by the wall
                   (let* ((long (- (floor w 2) 6)) (now (ceiling (* long health) 100))
                          (lately (ceiling (* long before) 100)))
                     (loop for i from 1 to long for x from from by step
                           do (loop for y below down do
                                    (art-put c x y (cond ((<= i now) #\=) ((<= i lately) #\x) (t #\-)))))))
                 (backdrop (c shake)          ; the street, a column over when something shakes it
                   (if (= shake 0)
                       (replace c sky)
                       (dotimes (y h)
                         (replace c sky :start1 (* line y) :end1 (+ w -1 (* line y)) :start2
                                  (+ (* line y) (if (= shake 1) 1 0))))))
                 (crowd (c beat loud)         ; the people at the front
                   (loop for i from 0 for x from 1 below w by (if (= folk 3) 7 5)
                         do (let* ((x (+ x (floor (* 2 (art-rand i 3)))))
                                   (up (< (* 5 (art-rand (+ i (* 97 beat)) 4)) (+ 0.25 loud))))
                              (art-sprite c x (- h folk (if (and up (> folk 1)) 1 0))
                                          (case folk
                                            (1 (if up '("\\{}/") '(" {}")))
                                            (2 (if up '("\\{}/" " ()" " ||") '(" {}" "(  )")))
                                            (t (if up '("\\ __ /" " \\{}/" "  ()" "  ||")
                                                   '("  __" " {  }" "(    )"))))))))
                 (call-out (c call)           ; what the machine shouts, in front of the sky
                   (if (and (eq style :limbs) (<= (* 6 across (length call)) w))
                       (let ((*art-ink* 4))
                         (words c call (- mid (* 0.5 across (1- (* 6 (length call)))))))
                       (let ((x (floor (- mid (/ (length call) 2)))) (y (floor my 2)))
                         (unless (eq style :small)
                           (let ((bar (make-string (+ 4 (length call)) :initial-element #\-)))
                             (art-text c (- x 2) (1- y) bar) (art-text c (- x 2) (1+ y) bar)))
                         (let ((*art-ink* 4)) (art-text c x y call)))))
                 (dizzy (c head f)            ; seeing stars
                   (dotimes (i 3)
                     (let ((at (* +art-turn+ (+ (/ i 3.0) (/ f 8.0)))))
                       (art-put c (+ (car head) (* 3.4 u (cos at)))
                                (+ (* 0.5 (- (cdr head) (* 4 u))) (* 0.6 (sin at))) #\*))))
                 ;; --- a fight nobody has written down -----------------------------
                 (place (x) (+ mid (* x (ecase style (:limbs (* u (min 1.0 (/ back 16.0))))
                                          (:drawn 1.0) (:small 0.6)))))
                 (up (y) (- roof (* y (ecase style (:limbs (* 8 u)) (:drawn 8.0)
                                        (:small (max 2.0 (min 6.0 (* 2.0 (- my 4)))))))))
                 (high (part) (* part (ecase style (:limbs (* 18 u)) (:drawn 17) (:small 5))))
                 (settle (who pose quick)   ; limbs are on their way to a pose, not in it
                   (if (not (eq style :limbs)) pose
                       (let ((goal (getf poses pose)) (now (getf limber who)))
                         (setf (getf limber who)
                               (if now (mapcar (lambda (a b) (+ a (* quick (- b a)))) now goal) goal)))))
                 (falls (who from turn)     ; off the roof, into the street: pose, x and y
                   (let* ((far (if (eq who :ox) far-left far-right)) (k (min 1.0 (/ turn 24.0)))
                          (again (max 0.0 (min 1.0 (/ (- turn 24) 10.0)))))
                     (list (cond ((< turn 28) :fly) ((< turn 80) :down) (t :sit))
                           (+ (place from) (* k (- far (place from))))
                           (- (+ roof (* k (- ground roof)))
                              (* 4 (ecase style (:limbs (* 9 u)) (:drawn 7) (:small 3)) k (- 1 k))
                              (* 4 (ecase style (:limbs (* 3 u)) (:drawn 2) (:small 1)) again (- 1 again))))))
                 (fighter (c f shaken)      ; one of the two where it is; answers with its joints
                   (let ((who (%f-who f)) (doing (%f-doing f)))
                     (if (eq doing :out)
                         (destructuring-bind (pose x y) (falls who (%f-x f) (%f-turn f))
                           (person c who (settle who pose 0.4) x y))
                         (person c who
                                 (settle who (%fight-pose f)
                                         (cond ((member doing '(:move :hurt :fall)) 0.7) ((eq doing :air) 0.5) (t 0.35)))
                                 (+ (place (%f-x f)) shaken) (up (%f-y f))))))
                 (streak (f joints was)     ; a blow, from where the hand was to where it is
                   (let ((pose (%fight-pose f)))
                     (when (and was joints (member pose '(:jab :hurl :swing :cross :kick :low :rise :fly-kick)))
                       (let ((part (case pose ((:jab :rise) #'second) ((:hurl :swing :cross) #'third) (t #'fourth))))
                         (limb (funcall part was) (funcall part joints) (* 0.4 u) (if (eq pose :swing) (* 1.6 u) u)
                               (if (eq (%f-who f) :ox) #\5 #\8))))))
                 (corner (c f you)          ; a name, whose it is, and what it has won
                   (let* ((ox (eq (%f-who f) :ox)) (name (if ox "OX" "WREN")) (won (min 2 (%f-wins f)))
                          (stars (concatenate 'string (make-string won :initial-element #\*)
                                              (make-string (- 2 won) :initial-element #\-)))
                          (x (if ox 2 (- w 2 (length name)))))
                     (let ((*art-ink* (if ox 1 3))) (art-text c x down name))
                     (art-text c (if ox (+ x 4) (- x 4)) down stars)
                     (when you
                       (let ((*art-ink* 4)) (art-text c (if ox (+ x 8) (- x 9)) down "YOU")))))
                 (controls (c)              ; what the keys are, while there is time to read it
                   (let* ((key (lambda (what) (or (second (assoc what *arcade-keys*)) "")))
                          (lines (append
                                  (list (format nil "move    ~a ~a" (funcall key :left) (funcall key :right)))
                                  (loop for (what name) in '((:up "jump") (:down "duck") (:punch "punch")
                                                             (:kick "kick") (:special "special") (:block "block"))
                                        collect (format nil "~7a ~a" name (funcall key what)))))
                          (x (if (eq style :small) 1 (floor (- mid 5))))
                          (y (if (eq style :small) 3 (max 2 (- (floor my 2) 3)))))
                     (loop for l in lines for row from y
                           do (unless (eq style :limbs) (art-sprite c x row (list (format nil "~12a" l))))
                              (let ((*art-ink* 7)) (art-text c x row (subseq l 0 8)))
                              (let ((*art-ink* 2)) (art-text c (+ x 8) row (subseq l 8))))))
                 (live (c new pressed held)
                   (unless (fboundp '%fight-play)
                     (load (runtime-file "arcade-fight.lisp") :verbose nil :print nil))
                   (when new
                     (message "h l pick a side, a starts, Escape leaves"))
                   (let* ((g (%fight-play new pressed held)) (phase (%g-phase g)) (turn (%g-turn g))
                          (ox (%g-ox g)) (wren (%g-wren g)) (you (%g-you g)) (winner (%g-winner g))
                          (stopped (plusp (%g-freeze g)))
                          (call (case phase
                                  (:ready (format nil "ROUND ~a" (%g-round g)))
                                  (:fight (when (< turn 18) "FIGHT"))
                                  (:ko (subseq "K.O." 0 (min 4 (1+ (floor turn 4)))))
                                  (:time (when (< turn 50) "TIME"))
                                  (:done (if (and winner (eq (%f-who winner) you)) "YOU WIN" "YOU LOSE")))))
                     (backdrop c (cond ((zerop (%g-shake g)) 0) ((evenp (%g-shake g)) 1) (t 2)))
                     (cond ((null call))
                           ((and (eq style :drawn) (member phase '(:ko :done)))
                            ;; Beside whoever is left standing, and not behind them.
                            (let* ((*art-ink* (if (eq phase :ko) 6 4)) (word (if (eq phase :ko) call (subseq call 4)))
                                   (wide (* 6 (if (eq phase :ko) 4 (length word))))
                                   (x (if winner (place (%f-x winner)) mid)))
                              (words c word (cond ((null winner) (- x (/ wide 2)))
                                                  ((>= x mid) (max 1 (- x 9 wide)))
                                                  (t (min (- w wide 1) (+ x 10)))))))
                           (t (call-out c call)))
                     ;; Whoever is hitting is in front.
                     (let* ((shake (if (and stopped (eq style :limbs)) (if (evenp (%g-shake g)) (* 0.4 u) (* -0.4 u)) 0))
                            (last (if (eq (%f-doing ox) :move) ox wren))
                            (first (if (eq last ox) wren ox)))
                       (flet ((show (f)
                                (let* ((who (%f-who f))
                                       (joints (fighter c f (if (member (%f-doing f) '(:hurt :fall)) shake 0))))
                                  (when (eq style :limbs) (streak f joints (getf was who)))
                                  (setf (getf was who) joints))))
                         (show first) (show last))
                       (let ((ball (%g-ball g)))
                         (cond (ball (ball c (place (first ball)) (- roof (* 2.4 (if (eq style :limbs) u 1)))
                                           (if (eq style :limbs) 2.0 1.6)))
                               ;; Between his hands, and growing.
                               ((and (eq (first (%f-move ox)) :special) (< 2 (%f-turn ox) 14))
                                (destructuring-bind (head fist-f fist-b &rest more) (getf was :ox)
                                  (declare (ignore head more))
                                  (ball c (+ (max (car fist-f) (car fist-b)) (* 1.5 u))
                                        (/ (+ (cdr fist-f) (cdr fist-b)) 2) (* 0.15 (%f-turn ox)))))))
                       (when (eq style :limbs) (ink c))
                       (loop for (age kind x y size) in (%g-marks g)
                             do (if (eq kind :dust)
                                    (when (< age 11) (dust c (place x) roof (floor age 2)))
                                    (when (< age (if (> size 2) 9 6))
                                      (burst c (place x) (- (up 0) (high y)) (floor age 2) size))))
                       (dolist (f (list ox wren))
                         (when (eq (%f-doing f) :out)
                           (let ((far (if (eq (%f-who f) :ox) far-left far-right)) (turn (%f-turn f)))
                             (when (<= 24 turn 34) (dust c far ground (floor (- turn 24) 2)))
                             (when (> turn 84) (dizzy c (first (getf was (%f-who f))) (floor turn 2)))))
                         ;; Which one is yours, for as long as you might still be asking.
                         (when (and (eq (%f-who f) you)
                                    (or (eq phase :choose) (eq phase :ready) (and (eq phase :fight) (< turn 30))))
                           (let ((head (first (getf was you))) (*art-ink* 4))
                             (art-text c (- (car head) 1)
                                       (max (1+ down) (- (floor (cdr head) 2)
                                                         (if (eq style :limbs) (ceiling (* 2.6 u)) 2)))
                                       "YOU")))))
                     (crowd c (floor (+ turn (* 7 (%g-clock g))) 7) (%g-loud g))
                     (bar c (- (floor w 2) 4) -1 (%f-health ox) (%f-lately ox))
                     (bar c (+ (floor w 2) 3) 1 (%f-health wren) (%f-lately wren))
                     (art-text c (- (floor w 2) 2) 0 (format nil "~2,'0d" (max 0 (%g-clock g))))
                     (corner c ox (eq you :ox))
                     (corner c wren (eq you :wren))
                     (let ((*art-ink* 2)
                           (line (case phase
                                   (:choose (when (< (mod turn 40) 28) "PICK A SIDE")) (:done (when (< (mod turn 40) 28) "AGAIN?")))))
                       (when line (art-text c (- mid (floor (length line) 2)) down line)))
                     (when (eq phase :choose) (controls c)))
                   t))
          (art-frames 160
            (lambda (c f)
              (let* ((hit (find-if (lambda (h) (<= 0 (- f (first h)) 14)) hits :from-end t))
                     (since (if hit (- f (first hit)) 99))
                     (loud (max (if hit (* (fourth hit) (- 1 (/ since 15.0))) 0) (if (<= 127 f 145) 3.5 0)
                                (if (<= 74 f 82) 2 0)))
                     (shake (if (and hit (>= (fourth hit) 4) (< since 4)) (if (evenp since) 1 2) 0)))
                (backdrop c shake)
                ;; The machine's own line, on and off as they all are.
                (when (< (mod f 20) 14)
                  (let ((*art-ink* 2)) (art-text c (- mid 7) down "PRESS i TO PLAY")))
                (when (and (> left 14) (member f '(30 31 34 90 91)))
                  (art-sprite c (- left 11) (+ my 3) '(".      .")))
                (let ((call (cond ((<= 1 f 8) "ROUND 1") ((<= 10 f 15) "FIGHT")
                                  ((<= 128 f 146) (subseq "K.O." 0 (min 4 (1+ (floor (- f 128) 2))))))))
                  (cond ((null call))
                        ((and (> f 20) (not (eq style :small)))      ; where she isn't
                         (let ((*art-ink* 6)) (words c call
                                                     (- mid (* (if (eq style :limbs) 23 25) across)))))
                        (t (call-out c call))))
                (when (and (eq style :drawn) (<= 115 f 121)) ; more feet than she has
                  (destructuring-bind (pose x y) (at (1- f) wren) (stroke c :wren pose x y t)))
                (let ((a (destructuring-bind (pose x y) (at f ox) (person c :ox pose x y)))
                      (b (destructuring-bind (pose x y) (at f wren) (person c :wren pose x y))))
                  (when (eq style :limbs)
                    (when (<= 114 f 121)
                      (dotimes (i 3)
                        (let ((hip (cons (+ mid (* 7.5 u)) (- roof (* 9.5 u)))))
                          (limb hip (reach hip (+ 55 (* 70 (art-rand (+ i (* 3 f)) 2)))
                                           (* 10 u) -1) u (* 0.7 u) #\5))))
                    ;; A blow is a streak from where the fist was to where it is.
                    (when before
                      (case f
                        ((21 124) (limb (second (second before)) (second b) (* 0.4 u) u #\8))
                        (25 (limb (third (second before)) (third b) (* 0.4 u) u #\8))
                        ((41 115 117 119) (limb (fourth (second before)) (fourth b) (* 0.4 u) u #\8))
                        ((35 36) (limb (third (first before)) (third a) (* 0.5 u) (* 1.6 u) #\5))))
                    (setf before (list a b)))
                  ;; The ball: gathered between his fists, thrown at the floor, and she is
                  ;; not there any more when it lands.
                  (cond ((<= 86 f 92)
                         (ball c (+ (max (car (second a)) (car (third a))) (* 2 u))
                               (/ (+ (cdr (second a)) (cdr (third a))) 2) (* 0.32 (- f 85))))
                        ((<= 93 f 99)
                         (let ((x0 (+ right (v0 1 0))) (y0 (- roof (* 9 u))) (x1 (- far-right (* 2 u)))
                               (y1 (- ground (* 2 u))))
                           (loop for (back size) in '((0.3 0.8) (0.15 1.4) (0 2.3))
                                 do (let ((k (max 0.0 (- (/ (- f 93) 6.0) back))))
                                      (ball c (+ x0 (* k (- x1 x0))) (+ y0 (* k (- y1 y0))) size))))))
                  (when (eq style :limbs) (ink c))
                  (when (and hit (= since 0))
                    (push (list f (fourth hit)
                                (ecase f (21 (second b)) ((25 124) (third b))
                                       ((41 102 115 117 119) (fourth b)) (62 (first a)))) sparks))
                  (when (= f 99) (push (list f 4 (cons (- far-right (* 2 u)) (- ground (* 2 u)))) sparks))
                  (loop for (at size (x . y)) in sparks when (<= 0 (- f at) 4) do
                        (burst c x y (- f at) size))
                  (loop for (at x y) in `((75 ,far-right ,ground) (79 ,far-right ,ground)
                                          (99 ,far-right ,ground) (107 ,(e -5 -3.5) ,roof)
                                          (133 ,(v 6 6) ,roof) (137
                                                                 ,far-left ,ground) (141 ,far-left ,ground))
                        do (when (<= 0 (- f at) 5) (dust c x y (- f at))))
                  (when (<= 107 f 113)        ; breath drawn in
                    (dotimes (i 12)
                      (let ((r (* u (+ 5 (* 1.6 (mod (+ i (- 113 f)) 7)))))
                            (at (* +art-turn+ (+ (/ i 12.0) (* 0.02 f)))))
                        (art-put c (+ (car (seventh b)) (* r (cos at)))
                                 (* 0.5 (+ (cdr (sixth b)) (* r (sin at)))) (if (evenp i) #\+ #\*)))))
                  (when (<= 142 f 149) (dizzy c (first a) f))
                  (when (<= 80 f 88) (dizzy c (first b) f)))
                (crowd c (floor f 3) loud)
                ;; The glass: bars, names, the clock.
                (bar c (- (floor w 2) 4) -1 (health :ox f) (health :ox (- f 7)))
                (bar c (+ (floor w 2) 3) 1 (health :wren f) (health :wren (- f 7)))
                (art-text c (- (floor w 2) 2) 0
                          (format nil "~2,'0d" (cond ((< f 16) 60)
                                                     ((< f 150) (- 60 (floor
                                                                        (- (min f 124) 16) 3))) (t
                                                                                                  (min 60 (+ 24 (* 4 (- f 150))))))))
                (when (> my 9)
                  (let ((*art-ink* 1)) (art-text c 2 down "OX"))
                  (let ((*art-ink* 3)) (art-text c (- w 6) down "WREN")))))
            :play #'live)))))))))

;;; The cabinet itself is the dashboard. Round it a clean, square editor in the
;;; colours of the sign, and panels that land with a bounce.
(theme-look :motion "springy")
