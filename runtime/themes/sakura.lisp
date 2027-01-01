;;;; sakura — ten days a year, worth the other 355
;;;;
;;;; An original light theme: ink on pale pink paper. The accents are the deep pink of
;;;; an opened bud, new leaf, bark, and three inks, indigo, teal and plum.
;;;;
;;;;   (load-theme "sakura")

(in-package :zemacs)

(let (;; Paper
      (paper  '(0.992 0.949 0.957))  ; #fdf2f4
      (blush  '(0.976 0.894 0.914))  ; #f9e4e9
      (petal  '(0.953 0.804 0.847))  ; #f3cdd8
      (bud    '(0.941 0.714 0.784))  ; #f0b6c8
      (shade  '(0.961 0.859 0.886))  ; #f5dbe2
      ;; Ink
      (ink    '(0.208 0.149 0.184))  ; #35262f
      (faded  '(0.435 0.353 0.400))  ; #6f5a66
      (dust   '(0.580 0.475 0.541))  ; #94798a
      (mist   '(0.710 0.604 0.659))  ; #b59aa8
      ;; Tree, and what the inks are for
      (pink   '(0.753 0.165 0.408))  ; #c02a68
      (leaf   '(0.282 0.478 0.180))  ; #487a2e
      (bark   '(0.643 0.329 0.122))  ; #a4541f
      (indigo '(0.239 0.345 0.659))  ; #3d58a8
      (teal   '(0.059 0.459 0.502))  ; #0f7580
      (plum   '(0.541 0.247 0.639))  ; #8a3fa3
      (red    '(0.784 0.118 0.200))  ; #c81e33
      )
  (apply #'set-background paper)
  (apply #'set-foreground ink)

  ;; The 22 every theme sets.
  (set-face "default"             ink)
  (set-face "keyword"             pink :bold t)
  (set-face "function"            indigo)
  (set-face "type"                teal)
  (set-face "string"              leaf)
  (set-face "number"              bark)
  (set-face "comment"             dust :italic t)
  (set-face "constant"            plum)
  (set-face "variable"            ink)
  (set-face "operator"            pink)
  (set-face "punctuation"         faded)
  (set-face "heading-1"           pink :bold t)
  (set-face "heading-2"           indigo :bold t)
  (set-face "heading-3"           leaf :bold t)
  (set-face "bold"                ink :bold t)
  (set-face "italic"              plum :italic t)
  (set-face "link"                teal)
  (set-face "code"                bark)
  (set-face "markup"              dust)
  (set-face "modeline"            petal)
  (set-face "modeline-inactive"   shade)
  (set-face "modeline-text"       ink :bold t)

  ;; The twelve a theme may leave out.
  (set-face "region"              petal)
  (set-face "cursor"              pink)
  (set-face "current-line"        blush)
  (set-face "line-number"         mist)
  (set-face "line-number-current" pink)
  (set-face "divider"             bud)
  (set-face "error"               red :bold t)
  (set-face "warning"             bark :bold t)
  (set-face "match"               bud)
  (set-face "popup"               blush)
  (set-face "popup-border"        mist)
  (set-face "accent"              pink))

;;; The cat under the tree sleeps through the whole season, apart from one petal.
(theme-art (:ms 120 :colors (("@*,`" "keyword") ("&" "constant") ("%" "string") ("zZ" "comment")
                             ("/\\_()-.ouv^<>=~'" "default")))
  (let ((set (art-still (lambda (c f) (declare (ignore f))
               (art-sprite c 0 0 '("~~==.__      @&@          @@"
                                   " @&  ''~==.__ %__.--@&   @&@"
                                   "@&@%      ''~==.__   % _.-'%"
                                   " @      @&  %   ''~~=='.__  @&"
                                   "       @&@        @&  %   '-@&@"))
               (art-text c 0 7 "________________________________________________________")))))
    (art-frames 96
      (lambda (c f)
        (replace c set)
        (art-fall c f 96 13 "`,*" :speed 1 :sway 3 :slant 1.4 :top 1 :bottom 7 :seed 4)
        (let* ((sneeze (- f 62)) (up (<= 0 sneeze 3)))
          (art-sprite c 33 (if up 4 5)
                      (list "  /\\_/\\"
                            (cond ((< f 48) " ( -.- )-----.") ((< f 54) " ( -.o )-----.") ((< f 58) " ( o.o )-----.")
                                  ((< f 62) " ( >.< )-----.") (up " ( >o< )-----.") ((< f 74) " ( o_o )-----.")
                                  (t " ( -.- )-----."))
                            (if (< (mod f 24) 12) " (_u_u______)_)~" " (_u_u______)_)")))
          (cond ((< 24 f 48)            ; the one petal
                 (let ((k (/ (- f 24) 24.0)))
                   (art-put c (+ 37 (* 6 (- 1 k) (cos (* k 14)))) (* 6.4 k) #\@)))
                ((<= 48 f 61) (art-put c 37 6 #\@))
                ((<= 0 sneeze 8)
                 (art-put c (- 33 (* 2 sneeze)) (- 5 (* 0.4 sneeze)) #\@)
                 (dotimes (i 4) (art-put c (- 31 (* sneeze (+ 1 (art-rand i)))) (+ 4 (* 3 (art-rand i 1))) #\*))))
          (when (or (< f 44) (> f 80))
            (let ((k (mod (floor f 4) 4)))
              (art-text c (+ 42 k) (- 4 k) (elt '("z" "z" "Z" "Z") k)))))))))

;;; Petals: a cursor that drifts, comments in a hand, and a little light from above.
(theme-look :corner-radius 6 :density "roomy" :page-margin 16 :tab-style "underline"
            :cursor-animation 150 :backdrop "gradient" :backdrop-strength 25
            :font "Maple Mono"
            :prose-font "/System/Library/Fonts/Supplemental/Athelas.ttc")
