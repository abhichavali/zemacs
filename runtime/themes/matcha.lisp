;;;; matcha — whisked, not stirred
;;;;
;;;; An original light theme. The paper is the pale green-cream of foam, and the
;;;; accents are what is on the tray: tea, bamboo, a clay bowl, an indigo cloth, a
;;;; plum sweet.
;;;;
;;;;   (load-theme "matcha")

(in-package :zemacs)

(let (;; Foam
      (foam   '(0.953 0.961 0.890))  ; #f3f5e3
      (rim    '(0.906 0.922 0.812))  ; #e7ebcf
      (powder '(0.827 0.875 0.682))  ; #d3dfae
      (leafy  '(0.761 0.831 0.557))  ; #c2d48e
      (tray   '(0.867 0.894 0.749))  ; #dde4bf
      ;; Ink
      (ink    '(0.169 0.208 0.133))  ; #2b3522
      (stem   '(0.357 0.408 0.314))  ; #5b6850
      (dust   '(0.486 0.533 0.408))  ; #7c8868
      (mist   '(0.627 0.667 0.533))  ; #a0aa88
      ;; The tray
      (tea    '(0.278 0.471 0.047))  ; #47780c
      (pine   '(0.043 0.463 0.376))  ; #0b7660
      (bamboo '(0.541 0.416 0.000))  ; #8a6a00
      (clay   '(0.690 0.282 0.122))  ; #b0481f
      (indigo '(0.208 0.341 0.608))  ; #35579b
      (plum   '(0.604 0.208 0.412))  ; #9a3569
      )
  (apply #'set-background foam)
  (apply #'set-foreground ink)

  ;; The 22 every theme sets.
  (set-face "default"             ink)
  (set-face "keyword"             tea :bold t)
  (set-face "function"            indigo)
  (set-face "type"                bamboo)
  (set-face "string"              clay)
  (set-face "number"              plum)
  (set-face "comment"             dust :italic t)
  (set-face "constant"            pine)
  (set-face "variable"            ink)
  (set-face "operator"            tea)
  (set-face "punctuation"         stem)
  (set-face "heading-1"           tea :bold t)
  (set-face "heading-2"           clay :bold t)
  (set-face "heading-3"           indigo :bold t)
  (set-face "bold"                ink :bold t)
  (set-face "italic"              pine :italic t)
  (set-face "link"                indigo)
  (set-face "code"                plum)
  (set-face "markup"              dust)
  (set-face "modeline"            powder)
  (set-face "modeline-inactive"   tray)
  (set-face "modeline-text"       ink :bold t)

  ;; The twelve a theme may leave out.
  (set-face "region"              powder)
  (set-face "cursor"              tea)
  (set-face "current-line"        rim)
  (set-face "line-number"         mist)
  (set-face "line-number-current" tea)
  (set-face "divider"             leafy)
  (set-face "error"               clay :bold t)
  (set-face "warning"             bamboo :bold t)
  (set-face "match"               leafy)
  (set-face "popup"               rim)
  (set-face "popup-border"        mist)
  (set-face "accent"              tea))

;;; One bowl, start to finish: powder, water, the whisk, the steam, and gone.
;;; So is the sweet.
(theme-art (:ms 110 :colors (("%~" "keyword") (":" "operator") ("o" "constant") ("|\\/_'`-." "string") ("@{}" "number") ("#=)(" "type")
                             ("!" "function")  ("ah" "number")))
  (let ((set (art-still (lambda (c f) (declare (ignore f))
               (art-sprite c 16 3 '("|                      |"
                                    "|                      |"
                                    "\\                      /"
                                    " '-.                .-'"))
               (art-text c 0 7 "___________________`------------------`__________________")))))
    (art-frames 96
      (lambda (c f)
        (replace c set)
        (when (< f 86) (art-text c 6 6 "{@@}"))
        (let* ((level (cond ((< f 14) 0) ((< f 30) (/ (- f 14) 5.0)) ((< f 84) 3.0) (t (max 0.0 (- 3 (/ (- f 84) 3.0))))))
               (rows (ceiling level)))
          (loop for i below rows for y from 6 by -1
                do (let ((x0 (elt '(20 17 17) i)) (w (elt '(16 22 22) i)) (top (= i (1- rows))))
                     (dotimes (x w)
                       (art-put c (+ x0 x) y
                                (cond ((not top) #\:)
                                      ((and (> f 38) (< (art-rand x (floor f 5)) (min 0.9 (/ (- f 38) 24.0)))) #\o)
                                      (t (if (evenp (floor (+ x (floor f 2)) 2)) #\~ #\%)))))))
          (cond ((< f 14)               ; the scoop, and a little heap
                 (art-sprite c (+ 30 (min f 3)) 0 '("       __==" "(====='"))
                 (when (> f 3) (dotimes (i 5) (art-put c (+ 28 (* 4 (art-rand i f))) (+ 2 (mod (+ i f) 5)) #\%)))
                 (art-text c (- 28 (min 4 (floor f 3))) 6 (make-string (1+ (* 2 (min 4 (floor f 3)))) :initial-element #\%)))
                ((< f 30)               ; the ladle
                 (art-sprite c 12 0 '("======.____." "      \\____/"))
                 (loop for y from 1 to (- 6 rows) do (art-put c 24 y (if (evenp (+ y f)) #\! #\:))))
                ((< f 62)               ; the whisk, quick from the wrist
                 (let ((x (+ 25 (if (< 33 f 58) (round (* 6 (sin (* f 1.6)))) 0))) (y (cond ((< f 33) (- f 32)) ((< f 58) 1) (t (- 57 f)))))
                   (art-sprite c x (1- y) '(" |#|" " |#|" " )=(" "/|||\\" "\\|||/")))))
          (when (< 60 f 88)
            (dotimes (i 3)              ; steam, in threes
              (dotimes (k 3)
                (let ((y (- 3 k)))
                  (when (< k (/ (- f 60) 3.0))
                    (art-put c (+ 21 (* 6 i) (* 1.4 (sin (+ (* 0.45 f) (* 1.5 k) i)))) y (if (evenp (+ k (floor f 3))) #\( #\))))))))
          (when (<= 88 f 94) (art-text c 43 4 "aahh")))))))

;;; A tea bowl: thrown by hand, on a tray with room to spare. Slightly wobbly
;;; letters, and a corner worn off everything.
(theme-look :corner-radius 8 :density "roomy" :page-margin 20 :pane-gap 12
            :cursor-animation 120 :backdrop "paper" :backdrop-strength 30
            :font "Fantasque Sans Mono")
