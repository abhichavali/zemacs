;;;; noir — the rain knew more than it let on
;;;;
;;;; An original theme: greyscale, and one red. The greys carry the grammar, so
;;;; keywords are white and bold, types slant and strings are half in shadow. The red
;;;; goes to constants, which are the facts of the case, and to the caret and errors.
;;;;
;;;;   (load-theme "noir")

(in-package :zemacs)

(let (;; Night
      (alley  '(0.067 0.067 0.075))  ; #111113
      (gutter '(0.039 0.039 0.043))  ; #0a0a0b
      (brick  '(0.114 0.114 0.125))  ; #1d1d20
      (coat   '(0.188 0.188 0.208))  ; #303035
      (wet    '(0.263 0.263 0.290))  ; #43434a
      ;; Smoke
      (soot   '(0.333 0.333 0.361))  ; #55555c
      (smoke  '(0.490 0.490 0.522))  ; #7d7d85
      (fog    '(0.635 0.635 0.667))  ; #a2a2aa
      (light  '(0.812 0.812 0.831))  ; #cfcfd4
      (lamp   '(0.925 0.925 0.941))  ; #ececf0
      (white  '(1.000 1.000 1.000))  ; #ffffff
      ;; The one red
      (red    '(1.000 0.302 0.310))  ; #ff4d4f
      )
  (apply #'set-background alley)
  (apply #'set-foreground light)

  ;; The 22 every theme sets.
  (set-face "default"             light)
  (set-face "keyword"             white :bold t)
  (set-face "function"            lamp)
  (set-face "type"                light :italic t)
  (set-face "string"              fog)
  (set-face "number"              white :italic t)
  (set-face "comment"             smoke :italic t)
  (set-face "constant"            red)
  (set-face "variable"            light)
  (set-face "operator"            fog)
  (set-face "punctuation"         smoke)
  (set-face "heading-1"           red :bold t)
  (set-face "heading-2"           white :bold t)
  (set-face "heading-3"           fog :bold t)
  (set-face "bold"                white :bold t)
  (set-face "italic"              lamp :italic t)
  (set-face "link"                fog :italic t)
  (set-face "code"                fog)
  (set-face "markup"              smoke)
  (set-face "modeline"            coat)
  (set-face "modeline-inactive"   gutter)
  (set-face "modeline-text"       lamp :bold t)

  ;; The twelve a theme may leave out.
  (set-face "region"              coat)
  (set-face "cursor"              red)
  (set-face "current-line"        brick)
  (set-face "line-number"         soot)
  (set-face "line-number-current" lamp)
  (set-face "divider"             coat)
  (set-face "error"               red :bold t)
  (set-face "warning"             lamp :bold t)
  (set-face "match"               wet)
  (set-face "popup"               brick)
  (set-face "popup-border"        soot)
  (set-face "accent"              red))

;;; A street, a lamp, a hat. He stops for a light and then goes where the sign
;;; is. The rain only shows where the lamp is on it.
(theme-art (:ms 110 :colors (("*BAR" "cursor") ("/" "keyword") ("'" "line-number") ("#" "string") ("_|=[]()" "comment")
                             ("." "type") ("s~" "comment") ("oO" "function")))
  (let ((set (art-still (lambda (c f) (declare (ignore f))
               (art-sprite c 34 0 '("  .-------." "[___]     |" "          |" "          |" "          |" "          |" "         _|_"))
               (art-sprite c 2 2 '("___________" "|         |" "|  _____  |" "|  |   |  |" "|  |   |  |"))
               (art-text c 0 7 "________________________________________________________"))))
        (drops (loop for i below 44 collect (list (* 56 (art-rand i 1)) (* 7 (art-rand i 2)) (if (< (art-rand i 3) 0.4) 8 7)))))
    (art-frames 88
      (lambda (c f)
        (replace c set)
        (loop for (x y laps) in drops
              do (let* ((row (floor (mod (+ y (/ (* f laps 7) 88.0)) 7))) (col (floor (mod (- x (* 0.5 row)) 56))))
                   (when (char= #\Space (char c (+ col (* 57 row))))
                     (if (and (> row 1) (<= (abs (- col 36)) (* 1.7 (- row 1))))
                         (art-put c col row #\/)
                         (art-put c col row #\')))))
        (unless (member f '(3 4 30 31 34)) (art-text c 5 3 "B A R"))
        (let ((x (cond ((< f 30) (- 58 f)) ((< f 62) 29) (t (- 29 (* 0.9 (- f 62)))))))
          (cond ((> x 6)
                 (art-sprite c x 2
                             (list "  .##." " ######"
                                   "  (##)"
                                   " /####\\"
                                   (cond ((< 30 f 62) "  #  #") ((< (mod f 6) 3) "  #\\ #") (t "  /# #")))))
                (t (art-sprite c 5 5 '("|###|" "|###|"))))
          (when (<= 34 f 38) (art-put c x 4 (if (evenp f) #\* #\O)))   ; the match
          (when (and (> f 38) (> x 7))
            (art-put c x 4 (if (< (mod f 12) 9) #\* #\.))
            (dotimes (i 3)
              (let ((k (+ (mod (floor f 2) 3) (* 2 i))))
                (when (< (* 2 k) (- f 38)) (art-put c (- x 1 (mod k 2)) (- 3 (floor k 2)) #\~))))))))))

;;; A typed statement under one lamp: a typewriter, a carriage that jumps, and dark
;;; round the edges.
(theme-look :page-margin 20 :cursor-style "underline" :cursor-animation 0
            :motion "quick" :current-line-style "edge" :scroll-bar "never"
            :backdrop "vignette" :backdrop-strength 45 :font "Courier Prime"
            :prose-font "/System/Library/Fonts/Supplemental/AmericanTypewriter.ttc")
