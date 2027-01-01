;;;; pocket — hold it closer to the lamp
;;;;
;;;; An original light theme, after the screens of early handheld consoles: four
;;;; greens and no backlight. The first group below is the four. The second is what
;;;; those screens did when four were not enough, which was to dither two of them,
;;;; with the proportions beside each. Weight and slant do the rest.
;;;;
;;;;   (load-theme "pocket")

(in-package :zemacs)

(let (;; The four
      (bare      '(0.812 0.863 0.612))  ; #cfdc9c
      (pale      '(0.639 0.722 0.416))  ; #a3b86a
      (dark      '(0.290 0.427 0.200))  ; #4a6d33
      (ink       '(0.090 0.188 0.102))  ; #17301a
      ;; Dithered
      (bare-pale '(0.769 0.827 0.565))  ; #c4d390  3 to 1
      (pale-bare '(0.725 0.792 0.514))  ; #b9ca83  1 to 1
      (dark-pale '(0.376 0.502 0.255))  ; #608041  3 to 1
      (dark-ink  '(0.192 0.310 0.153))  ; #314f27  1 to 1
      (ink-dark  '(0.141 0.247 0.125))  ; #243f20  3 to 1
      )
  (apply #'set-background bare)
  (apply #'set-foreground ink)

  ;; The 22 every theme sets.
  (set-face "default"             ink)
  (set-face "keyword"             ink :bold t)
  (set-face "function"            dark :bold t)
  (set-face "type"                dark-ink :italic t)
  (set-face "string"              dark)
  (set-face "number"              ink :italic t)
  (set-face "comment"             dark-pale :italic t)
  (set-face "constant"            dark :bold t :italic t)
  (set-face "variable"            ink)
  (set-face "operator"            dark-ink)
  (set-face "punctuation"         dark)
  (set-face "heading-1"           ink :bold t)
  (set-face "heading-2"           dark :bold t)
  (set-face "heading-3"           dark-ink :bold t :italic t)
  (set-face "bold"                ink :bold t)
  (set-face "italic"              ink :italic t)
  (set-face "link"                dark :italic t)
  (set-face "code"                dark-ink)
  (set-face "markup"              dark-pale)
  (set-face "modeline"            ink-dark)
  (set-face "modeline-inactive"   ink)
  (set-face "modeline-text"       bare :bold t)

  ;; The twelve a theme may leave out.
  (set-face "region"              pale)
  (set-face "cursor"              ink)
  (set-face "current-line"        bare-pale)
  (set-face "line-number"         dark-pale)
  (set-face "line-number-current" ink)
  (set-face "divider"             pale)
  (set-face "error"               ink :bold t)
  (set-face "warning"             dark :bold t)
  (set-face "match"               pale)
  (set-face "popup"               pale-bare)
  (set-face "popup-border"        dark)
  (set-face "accent"              ink))

;;; A turnip with places to be. The battery runs down as it goes, and the ground
;;; fades with it.
(theme-art (:ms 100 :colors (("#[]" "function") ("=" "comment") ("ox$" "keyword") ("~" "comment") ("^" "constant")
                             ("()\\|/db.-" "default") ("0123456789" "string")))
  (let* (;; One lap of the level, a column a frame, from row 2 down. The turnip
         ;; stays at column 11 and the level goes past it.
         (level (mapcar (lambda (row) (concatenate 'string row row))
                        '("                $ $ $            $ $ $                     $ $ $                    $ $ $       "
                          "                                                                                                "
                          "                                         $ $                                       [][][]       "
                          "              []                                                                                "
                          "              []                                          ^^                                    "
                          "################################      ##########################################################")))
         (coins '(2 4 6 19 21 23 27 29 45 47 49 70 72 74)))
    (flet ((hop (f at long)             ; how high, F frames into the level
             (let ((k (/ (mod (- f at) 96) (float long))))
               (if (< k 1) (round (* 12 k (- 1 k))) 0))))
      (art-frames 96
        (lambda (c f)
          (dolist (x '(2 28))           ; clouds, at half the pace
            (dolist (lap '(0 48)) (art-text c (- (+ x lap) (floor f 2)) 1 ".~~~.")))
          (loop for row in level for y from 2
                do (replace c (if (and (= y 7) (> f 83)) (substitute #\= #\# row) row)
                            :start1 (* 57 y) :end1 (+ 56 (* 57 y)) :start2 f))
          (dotimes (x 15)               ; coins it has already had
            (dolist (y '(2 4))
              (when (char= #\$ (char c (+ x (* 57 y)))) (setf (char c (+ x (* 57 y))) #\Space))))
          (let* ((up (cond ((<= 57 f 66) (min 3 (ceiling (- f 57) 3))) ((<= 66 f 78) 3) ((<= 78 f 81) (- 81 f))
                           (t (max (hop f 93 12) (hop f 12 14) (hop f 27 14) (hop f 42 13)))))
                 (y (- 4 up)))
            (art-sprite c 11 y '("\\|/" "(oo)"))
            (art-text c 11 (+ y 2) (cond ((and (> up 0) (not (< 65 f 79))) " db") ((< (mod f 6) 3) "d  b") (t " bd "))))
          (art-text c 1 0 (format nil "$ ~2,'0d" (count-if (lambda (at) (>= f at)) coins)))
          (when (or (< f 80) (evenp (floor f 2)))
            (art-sprite c 47 0 (list (elt '("[||||]=" "[||| ]=" "[||  ]=" "[|   ]=" "[    ]=") (floor f 20))))))))))

;;; A handheld: a small screen in a thick shell, a dot matrix you can see, a hard
;;; shadow because there was no other kind, and nothing between two frames.
(theme-look :border-width 3 :shadow-strength 45 :shadow-style "hard" :density "compact"
            :page-margin 12 :pane-gap 12 :tab-style "box" :cursor-animation 0
            :cursor-blink "blink" :motion "none" :indent-guides "dots"
            :scroll-bar "never" :backdrop "dots" :backdrop-strength 30 :ui-size 100
            :font "Departure Mono")
