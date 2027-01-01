;;;; campfire — the marshmallow is supposed to be black
;;;;
;;;; An original theme. A dark brown night with a fire in it: reds, oranges and golds
;;;; for the words that do the work, pine green for strings, and the blue of the cold
;;;; side of the clearing for types.
;;;;
;;;;   (load-theme "campfire")

(in-package :zemacs)

(let (;; Outside the circle
      (night '(0.102 0.067 0.043))  ; #1a110b
      (earth '(0.075 0.047 0.027))  ; #130c07
      (log   '(0.165 0.110 0.071))  ; #2a1c12
      (bark  '(0.271 0.188 0.122))  ; #45301f
      (coal  '(0.369 0.231 0.133))  ; #5e3b22
      ;; Smoke
      (ash   '(0.427 0.337 0.259))  ; #6d5642
      (smoke '(0.592 0.502 0.416))  ; #97806a
      (cream '(0.941 0.875 0.776))  ; #f0dfc6
      ;; Fire
      (ember '(1.000 0.420 0.271))  ; #ff6b45
      (flame '(1.000 0.624 0.263))  ; #ff9f43
      (gold  '(1.000 0.831 0.404))  ; #ffd467
      ;; The cold side
      (pine  '(0.643 0.753 0.439))  ; #a4c070
      (sky   '(0.576 0.737 0.847))  ; #93bcd8
      (rose  '(0.878 0.627 0.592))  ; #e0a097
      )
  (apply #'set-background night)
  (apply #'set-foreground cream)

  ;; The 22 every theme sets.
  (set-face "default"             cream)
  (set-face "keyword"             flame :bold t)
  (set-face "function"            gold)
  (set-face "type"                sky)
  (set-face "string"              pine)
  (set-face "number"              ember)
  (set-face "comment"             smoke :italic t)
  (set-face "constant"            rose)
  (set-face "variable"            cream)
  (set-face "operator"            flame)
  (set-face "punctuation"         smoke)
  (set-face "heading-1"           ember :bold t)
  (set-face "heading-2"           gold :bold t)
  (set-face "heading-3"           pine :bold t)
  (set-face "bold"                gold :bold t)
  (set-face "italic"              rose :italic t)
  (set-face "link"                sky)
  (set-face "code"                rose)
  (set-face "markup"              smoke)
  (set-face "modeline"            bark)
  (set-face "modeline-inactive"   earth)
  (set-face "modeline-text"       cream :bold t)

  ;; The twelve a theme may leave out.
  (set-face "region"              bark)
  (set-face "cursor"              gold)
  (set-face "current-line"        log)
  (set-face "line-number"         ash)
  (set-face "line-number-current" gold)
  (set-face "divider"             bark)
  (set-face "error"               ember :bold t)
  (set-face "warning"             gold :bold t)
  (set-face "match"               coal)
  (set-face "popup"               log)
  (set-face "popup-border"        ash)
  (set-face "accent"              flame))

;;; Somebody toasts a marshmallow. It catches. They look at it, decide that was
;;; the plan, and eat it anyway.
(theme-art (:ms 120 :colors (("()^" "keyword") ("*'" "function") ("#," "number") ("[]:o0-_~" "default") ("/\\" "string")
                             ("{}|=" "type") ("%O@." "comment") ("umn!" "italic")))
  (let* ((fire '(("     (" "   ) ()" "  ( (*) )" " ( )*#*( )" "  (*###*)")
                 ("      )" "   ( ()" "  ) )*( (" " ( (*#*) )" "  (*###*)")
                 ("    )" "   () (" "  ( (*) )" " ) (*#*) (" "  (*###*)")
                 ("     )" "    (( " "  ) (*) )" " ( )*#*) )" "  (*###*)")))
         (set (art-still (lambda (c f) (declare (ignore f))
                (art-stars c 0 9 14 "." :bottom 4 :seed 2)
                (art-sprite c 2 3 '("     /\\" "    /  \\" "   / /\\ \\" "  / /  \\ \\" " /_/____\\_\\"))
                (art-text c 22 7 "O%%%%%%%%%O")))))
    (art-frames 96
      (lambda (c f)
        (replace c set)
        (art-sprite c 22 2 (nth (mod (floor f 2) 4) fire))
        (dotimes (i 9)                  ; sparks, leaning on the wind as they go up
          (let ((k (mod (+ f (floor (* 24 (art-rand i)))) 24)))
            (art-put c (+ 27 (* (- (art-rand i 7) 0.5) (+ k 6) 0.7)) (- 2 (/ k 8.0)) (if (< k 14) #\' #\,))))
        ;; The camper: hood, face, and an arm that follows the stick.
        (art-sprite c 44 3 (list "  .n."
                                 (cond ((< f 40) " {o_o}") ((< f 58) (if (< (mod f 6) 3) " {0_0}" " {0o0}"))
                                       ((< f 68) " {-_-}") ((< f 80) (if (evenp (floor f 2)) " {^u^}" " {^m^}")) (t " {o_o}"))
                                 " {|=|}" " {|=|}" " {_|_}"))
        (let ((up (cond ((< f 8) (- 1 (/ f 8.0))) ((< f 60) 0.0) ((< f 68) (/ (- f 60) 8.0)) (t 1.0)))
              (state (cond ((< f 24) "[ ]") ((< f 38) "[:]") ((< f 68) "@@@") ((< f 88) nil) (t "[ ]"))))
          (let ((tip (+ 33 (* 5 up))) (y (- 2.9 (* 1.2 up))))
            (loop for x from (floor tip) to 44
                  do (multiple-value-bind (row third) (floor (+ y (* (- 5.3 y) (/ (- x tip) (- 44 tip)))))
                       (art-put c x row (char "~-_" (min 2 (floor (* 3 third)))))))
            (when state
              (art-text c (- tip 1) (floor y) "   ")
              (art-sprite c (- tip 2) (floor y) (list state))
              (when (< 38 f 58)
                (art-text c (- tip 2) (1- (floor y)) (if (evenp (floor f 2)) "(* " " *)"))
                (art-text c (- tip 1) (- (floor y) 2) (if (evenp (floor f 2)) "'" "^"))))
            (when (<= 58 f 66) (art-put c (- tip (if (evenp f) 1 0)) (- (floor y) 1 (floor (- f 58) 5)) #\.))))
        (when (< 42 f 54) (art-put c 51 3 #\!))))))

;;; Sat in the ring of light: dark at the edges, soft handmade letters, and a cursor
;;; that breathes like an ember.
(theme-look :density "roomy" :cursor-animation 100 :cursor-blink "fade"
            :current-line-style "edge" :indent-guides "dots" :backdrop "vignette"
            :backdrop-strength 45 :font "Fantasque Sans Mono"
            :prose-font "/System/Library/Fonts/Supplemental/Iowan Old Style.ttc")
