;;;; stained-glass — sunday light on a tuesday
;;;;
;;;; An original theme. The ground is the inside of a stone building and the greys are
;;;; its lead. Everything else is a pane: ruby, sapphire, emerald, gold, amethyst and
;;;; amber, kept at full strength because they only ever meet across black.
;;;;
;;;;   (load-theme "stained-glass")

(in-package :zemacs)

(let (;; Stone
      (stone    '(0.055 0.047 0.071))  ; #0e0c12
      (crypt    '(0.031 0.027 0.043))  ; #08070b
      (aisle    '(0.106 0.094 0.133))  ; #1b1822
      (pew      '(0.169 0.153 0.216))  ; #2b2737
      (shadow   '(0.227 0.204 0.286))  ; #3a3449
      ;; Lead
      (lead     '(0.349 0.322 0.404))  ; #595267
      (solder   '(0.514 0.482 0.576))  ; #837b93
      (candle   '(0.902 0.875 0.910))  ; #e6dfe8
      ;; Glass
      (ruby     '(1.000 0.329 0.408))  ; #ff5468
      (sapphire '(0.420 0.608 1.000))  ; #6b9bff
      (emerald  '(0.247 0.816 0.549))  ; #3fd08c
      (gold     '(1.000 0.812 0.290))  ; #ffcf4a
      (amethyst '(0.757 0.518 1.000))  ; #c184ff
      (amber    '(1.000 0.604 0.302))  ; #ff9a4d
      )
  (apply #'set-background stone)
  (apply #'set-foreground candle)

  ;; The 22 every theme sets.
  (set-face "default"             candle)
  (set-face "keyword"             ruby)
  (set-face "function"            sapphire :bold t)
  (set-face "type"                emerald)
  (set-face "string"              gold)
  (set-face "number"              amber)
  (set-face "comment"             solder :italic t)
  (set-face "constant"            amethyst)
  (set-face "variable"            candle)
  (set-face "operator"            ruby)
  (set-face "punctuation"         solder)
  (set-face "heading-1"           gold :bold t)
  (set-face "heading-2"           ruby :bold t)
  (set-face "heading-3"           sapphire :bold t)
  (set-face "bold"                candle :bold t)
  (set-face "italic"              amethyst :italic t)
  (set-face "link"                sapphire)
  (set-face "code"                amber)
  (set-face "markup"              solder)
  (set-face "modeline"            pew)
  (set-face "modeline-inactive"   crypt)
  (set-face "modeline-text"       candle :bold t)

  ;; The twelve a theme may leave out.
  (set-face "region"              pew)
  (set-face "cursor"              gold)
  (set-face "current-line"        aisle)
  (set-face "line-number"         lead)
  (set-face "line-number-current" gold)
  (set-face "divider"             pew)
  (set-face "error"               ruby :bold t)
  (set-face "warning"             amber :bold t)
  (set-face "match"               shadow)
  (set-face "popup"               aisle)
  (set-face "popup-border"        lead)
  (set-face "accent"              amethyst))

;;; The sun goes past three windows. The church mouse goes with it, along the
;;; warm patch on the floor.
(theme-art (:ms 130 :colors (("%" "keyword") ("&" "function") ("$" "type") ("*" "string") ("@" "constant") ("#" "number")
                             ("/\\|_+-.'" "comment") ("~()o>^=" "default")))
  (let* ((window '("      _/\\_"
                   "    _/%%&&\\_"
                   "   /*%%/\\&&*\\"
                   "  |**+$$$$+**|"
                   "  |@@|$##$|@@|"
                   "  |@@+&##%+@@|"
                   "  |__|____|__|"))
         ;; Three windows, each with the panes handed round one place further.
         (lit (art-still (lambda (c f) (declare (ignore f))
                (loop for x in '(1 20 39) for turn from 0
                      do (art-sprite c x 0 (mapcar (lambda (row)
                                                     (map 'string (lambda (ch)
                                                                    (let ((i (position ch "%&$*@#")))
                                                                      (if i (char "%&$*@#" (mod (+ i (* 2 turn)) 6)) ch)))
                                                          row))
                                                   window))))))
         (dark (substitute-if #\. (lambda (ch) (find ch "%&$*@#")) lit)))
    (art-frames 80
      (lambda (c f)
        (replace c dark)
        (let ((sun (- (* f 0.95) 14)))
          (flet ((edge (x) (max 0 (min 56 (floor x)))))
            (dotimes (y 7)              ; a slanting band of daylight, as wide as a window
              (let ((row (* 57 y)) (from (edge (+ sun (* 1.5 (- 3 y))))) (to (edge (+ sun 14 (* 1.5 (- 3 y))))))
                (replace c lit :start1 (+ from row) :start2 (+ from row) :end2 (+ to row))))
            ;; What it throws on the floor: the bottom panes, a little to the right.
            (loop for x from (edge sun) below (edge (+ sun 14))
                  for ch = (char lit (+ x (* 57 5)))
                  do (when (find ch "%&$*@#") (art-put c (+ x 2) 7 ch))))
          ;; The mouse sits until the light has nearly left it, then catches up.
          (let* ((hop (floor f 10)) (k (mod f 10))
                 (x (+ -9 (* 9.5 (if (< k 6) hop (+ hop (/ (- k 5) 5.0)))))))
            (art-text c x 7 (cond ((< k 6) "~~(==^>") ((evenp f) "~-(==o>") (t "-~(==o>")))))))))

;;; Panes held in lead: thick dark cames between windows, and light coming up from
;;; the floor.
(theme-look :border-width 4 :pane-gap 6 :tab-style "box" :cursor-animation 90
            :current-line-style "outline" :backdrop "glow" :backdrop-strength 25
            :prose-font "/System/Library/Fonts/Palatino.ttc")
