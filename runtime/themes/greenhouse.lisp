;;;; greenhouse — we only watered it once
;;;;
;;;; An original theme: deep green, terracotta, and the bright leaves in between. The
;;;; colder accents are the glass, and the pinks and violets are whatever is in
;;;; flower this week.
;;;;
;;;;   (load-theme "greenhouse")

(in-package :zemacs)

(let (;; Under the benches
      (moss   '(0.063 0.129 0.102))  ; #10211a
      (soil   '(0.043 0.090 0.071))  ; #0b1712
      (bench  '(0.102 0.192 0.153))  ; #1a3127
      (frond  '(0.153 0.282 0.227))  ; #27483a
      (fern   '(0.204 0.373 0.290))  ; #345f4a
      ;; Damp
      (lichen '(0.337 0.502 0.416))  ; #56806a
      (dew    '(0.522 0.659 0.580))  ; #85a894
      (light  '(0.878 0.933 0.859))  ; #e0eedb
      ;; Growing
      (leaf   '(0.608 0.878 0.439))  ; #9be070
      (clay   '(0.941 0.580 0.416))  ; #f0946a
      (glass  '(0.573 0.835 0.878))  ; #92d5e0
      (sun    '(0.961 0.843 0.416))  ; #f5d76a
      (bloom  '(1.000 0.608 0.741))  ; #ff9bbd
      (orchid '(0.796 0.651 0.969))  ; #cba6f7
      )
  (apply #'set-background moss)
  (apply #'set-foreground light)

  ;; The 22 every theme sets.
  (set-face "default"             light)
  (set-face "keyword"             clay)
  (set-face "function"            leaf :bold t)
  (set-face "type"                glass)
  (set-face "string"              sun)
  (set-face "number"              bloom)
  (set-face "comment"             dew :italic t)
  (set-face "constant"            orchid)
  (set-face "variable"            light)
  (set-face "operator"            clay)
  (set-face "punctuation"         dew)
  (set-face "heading-1"           leaf :bold t)
  (set-face "heading-2"           clay :bold t)
  (set-face "heading-3"           sun :bold t)
  (set-face "bold"                light :bold t)
  (set-face "italic"              glass :italic t)
  (set-face "link"                glass)
  (set-face "code"                bloom)
  (set-face "markup"              dew)
  (set-face "modeline"            frond)
  (set-face "modeline-inactive"   soil)
  (set-face "modeline-text"       light :bold t)

  ;; The twelve a theme may leave out.
  (set-face "region"              frond)
  (set-face "cursor"              leaf)
  (set-face "current-line"        bench)
  (set-face "line-number"         lichen)
  (set-face "line-number-current" leaf)
  (set-face "divider"             frond)
  (set-face "error"               bloom :bold t)
  (set-face "warning"             sun :bold t)
  (set-face "match"               fern)
  (set-face "popup"               bench)
  (set-face "popup-border"        lichen)
  (set-face "accent"              leaf))

;;; One can of water, and then the plant has the whole roof. The shears settle
;;; it, which leaves a sprout, and here comes somebody with a can.
(theme-art (:ms 110 :colors (("[]_=" "keyword") ("|/\\{}<>vY,%\"" "function") ("@" "number") ("*" "constant") ("-+" "comment")
                             ("'" "type") ("#()8o" "type") ("^:" "string")))
  (let* ((set (art-still (lambda (c f) (declare (ignore f))
                (art-text c 0 0 "+-------------+-------------+-------------+------------+")
                (art-sprite c 3 5 '("[____]" " [__]")) (art-sprite c 24 5 '("[______]" " [____]")) (art-sprite c 46 5 '("[____]" " [__]"))
                (art-sprite c 3 2 '("  {}^" " {}{}" "  {}")) (art-sprite c 45 3 '(" \\\\|//" "  \\|/"))
                (art-text c 0 7 "========================================================"))))
         ;; Where it goes, in the order it goes there: up, then both ways along
         ;; the glass, letting down a runner every few columns.
         (path (append '((27 4 #\Y) (27 3 #\|) (28 3 #\/) (27 2 #\|) (26 2 #\\) (25 2 #\<) (27 1 #\Y))
                       (loop for i from 1 to 26
                             append (loop for side in '(1 -1)
                                          for x = (+ 27 (* side i))
                                          collect (list x 1 (if (oddp (floor i 2)) #\" #\v))
                                          when (= (mod i 6) 4) collect (list x 2 #\{)
                                          when (and (= (mod i 6) 4) (< i 16)) collect (list x 3 #\})
                                          when (= (mod i 6) 1) collect (list x 2 (if (evenp (+ i side (floor i 6))) #\@ #\*)))))))
    (art-frames 96
      (lambda (c f)
        (replace c set)
        (art-put c 27 4 #\v)
        (let ((grown (cond ((< f 18) 0) ((< f 32) (floor (- f 18) 2)) (t (+ 7 (* 2 (- f 32))))))
              (fall (- f 81)))
          (loop for (x y ch) in path for i below grown
                do (let ((down (if (> fall 0) (floor (* fall (+ 0.4 (art-rand i)))) 0)))
                     (when (< (+ y down) 7) (art-put c x (+ y down) ch))))
          (cond ((< f 20)               ; the can, tipping
                 (let ((x (cond ((< f 6) (- 50 (* 3 f))) ((< f 14) 32) (t (+ 32 (* 4 (- f 14)))))))
                   (art-sprite c x 1 '("     __" "\\\\__(##)" "    (##)"))
                   (when (< 6 f 14) (art-put c 30 (+ 2 (mod f 3)) #\') (art-put c 28 (+ 3 (mod f 2)) #\'))))
                ((< 72 f 90)            ; the shears
                 (let ((x (cond ((< f 78) (- 46 (* 3 (- f 73)))) ((< f 83) 29) (t (+ 29 (* 4 (- f 82)))))))
                   (art-sprite c x 3 (list (if (evenp (floor f 2)) ">8o" "-8o")))))))))))

;;; Things that grow: light from the glass above, folder tabs like seed packets, and
;;; panels that spring up.
(theme-look :corner-radius 4 :tab-style "folder" :cursor-animation 90 :motion "springy"
            :indent-guides "line" :backdrop "gradient" :backdrop-strength 30
            :font "Maple Mono")
