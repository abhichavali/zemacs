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

;;; A small fish finds a light in the dark. The light belongs to somebody.
;;; It works out who just in time.
(theme-art (:ms 110 :colors (("*oO@+" "constant") ("><=" "function") ("?!" "string") ("vVA^" "default") (".," "comment")
                             ("0" "number") ("|\\/_-'`(){}" "type")))
  (art-frames 88
    (lambda (c f)
      (art-fall c f 88 14 ".,." :sway 2 :seed 5)
      (let* ((shut (<= 58 f 66)) (bob (if (< 20 (mod f 44)) 1 0)) (x 24)
             (lx (- x 1)) (ly (+ 3 bob)))
        (loop for line in
                    (if shut
                        '("      __..----.._"
                          "  .--'           '-._    /|"
                          " /      (-)          '--' /"
                          "(  __                    ("
                          "  (VAVAVAVA.         .--. \\"
                          "   '-.___..'     _.-'    \\|"
                          "         `'----''")
                        '("      __..----.._"
                          "  .--'           '-._    /|"
                          " /      (0)          '--' /"
                          "(  _                     ("
                          "   VvVvV`.           .--. \\"
                          "  {^A^A^A'       _.-'    \\|"
                          "   '--..___..--''"))
              for from = (position #\Space line :test-not #'char=) for row from bob
              do (replace c line :start1 (+ x from (* 57 row)) :start2 from))
        (unless (<= 58 f 70)            ; the lure, breathing
          (art-put c lx ly (art-step f 22 "oOO@OOo"))
          (when (< 6 (mod f 22) 16) (art-text c (- lx 2) ly "+") (art-put c (+ lx 2) ly #\+))))
      (cond ((< f 34)                   ; in from the left, not a care
             (art-text c (- (floor (* f 0.62)) 4) (+ 4 (round (art-wave f 34))) "><>"))
            ((< f 56)
             (art-text c 17 4 "><>")
             (when (< 38 f 50) (art-put c 21 2 #\?))
             (when (>= f 52) (art-put c 21 2 #\!)))
            ((< f 72)                   ; and out again, a good deal faster
             (let ((x (- 17 (* 2 (- f 55)))))
               (art-text c x 4 "<><") (art-text c (+ x 5) 4 "= =")))))))
