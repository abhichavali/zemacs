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

;;; The rover finds a rock, examines the rock, and moves on. The rock waits until
;;; it has gone before it looks round.
(theme-art (:ms 110 :colors (("[]=|" "default") ("ox+" "function") ("#" "type") ("*-" "number") ("?!" "type")
                             ("._^" "keyword") ("/\\'" "comment") (":,`" "comment") ("()" "constant") ("@0" "string")))
  (let ((set (art-still (lambda (c f) (declare (ignore f))
               (art-text c 0 4 "      ,/\\                                      ,/\\,")
               (art-text c 0 5 ",.,,,/   \\,,.,,                           ,/     \\,.,,.,")
               (art-text c 0 7 "_____.___^______.____________^_________.______^_____.___")))))
    (art-frames 96
      (lambda (c f)
        (replace c set)
        (art-put c (- 54 (* f 0.6)) (+ 0.4 (* 0.00045 (expt (- f 46) 2))) #\0)      ; Phobos, in a hurry
        (art-fall c f 96 7 ":,`" :speed 1 :slant 5 :top 1 :bottom 7 :seed 8)
        (let* ((x (cond ((< f 32) (- f 14)) ((< f 60) 18) (t (+ 18 (* 1.5 (- f 60))))))
               (go (or (< f 32) (> f 60))) (spin (if (and go (evenp f)) "x" "o")))
          ;; the rock, under suspicion
          (art-sprite c 38 5 (list "  .__." (cond ((<= 82 f 85) " ( o o)") ((<= 86 f 89) " (o o )") ((= f 90) " ( - -)") ((<= 48 f 56) " (  *  )") (t " (     )"))))
          (art-sprite c x 2
                      (list (if (< 34 f 40) "        [ o]" (if (< f 58) "        [ o]" "        [o ]"))
                            "         ||"
                            "  \\##\\   ||"
                            " [==========]"
                            (format nil "  ~a=~a  ~a=~a  ~a" spin spin spin spin spin)))
          (when (<= 36 f 44) (art-put c 32 1 #\?))
          (when (<= 46 f 56)
            (loop for i from 0 below 9 do (when (evenp (+ i f)) (art-put c (+ 31 i) (+ 2.5 (* i 0.35)) #\-))))
          (when (<= 57 f 62) (art-put c 32 1 #\!)))))))
