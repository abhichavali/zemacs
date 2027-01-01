;;;; lighthouse — still here, still here, still here
;;;;
;;;; An original theme: storm slate, with the lamp's yellow and the tower's red kept
;;;; bright against it. The rest is weather seen from the gallery: foam blue, sea
;;;; glass, rope, and a violet at the edge of the cloud.
;;;;
;;;;   (load-theme "lighthouse")

(in-package :zemacs)

(let (;; Weather
      (slate    '(0.125 0.161 0.192))  ; #202931
      (deep     '(0.094 0.125 0.149))  ; #182026
      (squall   '(0.165 0.208 0.247))  ; #2a353f
      (cloud    '(0.231 0.290 0.341))  ; #3b4a57
      (swell    '(0.290 0.361 0.420))  ; #4a5c6b
      ;; Spray
      (rain     '(0.408 0.478 0.533))  ; #687a88
      (mist     '(0.545 0.612 0.663))  ; #8b9ca9
      (foam     '(0.867 0.902 0.922))  ; #dde6eb
      ;; What shows through it
      (lamp     '(1.000 0.878 0.541))  ; #ffe08a
      (red      '(1.000 0.522 0.467))  ; #ff8577
      (seaglass '(0.514 0.827 0.714))  ; #83d3b6
      (blue     '(0.561 0.765 0.941))  ; #8fc3f0
      (violet   '(0.749 0.671 0.918))  ; #bfabea
      (rope     '(0.863 0.690 0.514))  ; #dcb083
      )
  (apply #'set-background slate)
  (apply #'set-foreground foam)

  ;; The 22 every theme sets.
  (set-face "default"             foam)
  (set-face "keyword"             blue :bold t)
  (set-face "function"            lamp)
  (set-face "type"                seaglass)
  (set-face "string"              rope)
  (set-face "number"              red)
  (set-face "comment"             mist :italic t)
  (set-face "constant"            violet)
  (set-face "variable"            foam)
  (set-face "operator"            blue)
  (set-face "punctuation"         mist)
  (set-face "heading-1"           lamp :bold t)
  (set-face "heading-2"           red :bold t)
  (set-face "heading-3"           blue :bold t)
  (set-face "bold"                foam :bold t)
  (set-face "italic"              seaglass :italic t)
  (set-face "link"                blue)
  (set-face "code"                rope)
  (set-face "markup"              mist)
  (set-face "modeline"            cloud)
  (set-face "modeline-inactive"   deep)
  (set-face "modeline-text"       foam :bold t)

  ;; The twelve a theme may leave out.
  (set-face "region"              cloud)
  (set-face "cursor"              lamp)
  (set-face "current-line"        squall)
  (set-face "line-number"         rain)
  (set-face "line-number-current" lamp)
  (set-face "divider"             cloud)
  (set-face "error"               red :bold t)
  (set-face "warning"             lamp :bold t)
  (set-face "match"               swell)
  (set-face "popup"               squall)
  (set-face "popup-border"        rain)
  (set-face "accent"              lamp))

;;; The beam comes round four times. A boat with one small light on it is heading
;;; for the rocks, sees them, and thinks better of it.
(theme-art (:ms 110 :colors (("-=<>*:" "function") ("#" "number") ("~^" "keyword") ("|/\\_[]" "default") ("'." "comment")
                             ("()" "constant") ("o!" "warning")))
  (let* ((tower '("    _/^\\_"
                  "    [   ]"
                  "   _|___|_"
                  "    |###|"
                  "    |   |"
                  "   /#####\\"
                  " _/       \\_"))
         ;; One turn of the lamp, rain and sea and all, drawn once and used four times.
         (turn (art-stills 24
                 (lambda (c f)
                   (let* ((a (* +art-turn+ (/ f 24.0))) (reach (cos a)) (near (sin a)) (way (if (> reach 0) 1 -1)))
                     (art-fall c f 24 9 "'." :slant -1 :seed 2 :bottom 6)
                     ;; the beam, wider and thinner the further it goes
                     (loop for d from 4 to (floor (* 46 (abs reach)))
                           do (let* ((x (+ 16 (* way d))) (far (/ d 40.0)) (mid (+ 1.5 (* d 0.06 near))) (half (* 1.6 far)))
                                (art-put c x mid (if (< far 0.55) #\= #\-))
                                (when (and (evenp x) (> half 0.7))
                                  (art-put c x (- mid half) #\-) (art-put c x (+ mid half) #\-))))
                     (art-sprite c 10 0 tower)
                     (art-text c 14 1 (cond ((> near 0.8) "[***]") ((< near -0.8) "[(.)]") (t "[(*)]")))
                     (when (> near 0.8) (art-text c 11 1 "<") (art-text c 21 1 ">") (art-text c 12 1 "-") (art-text c 20 1 "-"))
                     (art-sea c f 24 6.4 "~~^~~~~^~" :swell 0.7 :length 14)
                     (art-sea c f 24 7 "~^~~~~" :swell 0.3 :length 9 :laps -1))))))
    (art-frames 96
      (lambda (c f)
        (replace c (nth (mod f 24) turn))
        (let* ((x (floor (cond ((< f 52) (- 58 (* 0.36 f))) ((< f 60) 39) (t (+ 39 (* 0.5 (- f 60)))))))
               (y (if (< (mod f 16) 8) 3 4)))
          ;; A light in the dark, and a whole boat when the beam is on it.
          (if (or (< (mod f 24) 5) (> (mod f 24) 19))
              (art-sprite c x y (if (>= f 60) '("  /|" " /_|" "\\__o__/") '("   |\\" "   |_\\" "\\__o__/")))
              (art-put c (+ x 3) (+ y 2) #\o))
          (when (<= 48 f 57) (art-put c (+ x 3) (- y 1) #\!)))))))

;;; Painted signs on a sea wall: heavy edges, slab letters, and a lamp for a cursor
;;; that comes round, and comes round.
(theme-look :border-width 2 :tab-style "underline" :cursor-animation 70
            :cursor-blink "fade" :current-line-style "edge" :backdrop "vignette"
            :backdrop-strength 35 :ui-size 88 :font "IBM Plex Mono")
