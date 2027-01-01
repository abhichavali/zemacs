;;;; jellybeans — nobody owns up to the liquorice ones
;;;;
;;;; Jellybeans, a colourful dark theme for Vim from `nanotech/jellybeans.vim':
;;;; blue statements, yellow functions, apricot types, green strings and
;;;; brick-red constants on near black. Upstream names no palette, only groups
;;;; with a hex beside each, so the names below are the sweets and the group is
;;;; given on each line.
;;;;
;;;; This port's own: `variable' keeps upstream's lilac `Identifier', which is
;;;; most of the flavour; two heading levels are added under the green `Title';
;;;; the bars are the dark pair of its inactive status line and cursor line, its
;;;; focused one being black on pale grey; popups take the cursor line too, and
;;;; errors the constant red, since upstream writes them in white on a dark red
;;;; that cannot be read as text.
;;;;
;;;;   (load-theme "jellybeans")

(in-package :zemacs)

(let (;; The jar
      (black     '(0.082 0.082 0.082))  ; #151515
      (liquorice '(0.110 0.110 0.110))  ; #1c1c1c  `CursorLine'
      (slate     '(0.251 0.235 0.255))  ; #403c41  `StatusLineNC'
      (smoke     '(0.251 0.251 0.251))  ; #404040  `Visual'
      (plum      '(0.188 0.125 0.157))  ; #302028  `Search'
      (grey      '(0.376 0.376 0.376))  ; #606060  `NonText'
      (gutter    '(0.376 0.349 0.345))  ; #605958  `LineNr'
      (gutter-on '(0.800 0.773 0.769))  ; #ccc5c4  `CursorLineNr'

      ;; The beans
      (cream     '(0.910 0.910 0.827))  ; #e8e8d3  `Normal'
      (ash       '(0.533 0.533 0.533))  ; #888888  `Comment'
      (blueberry '(0.506 0.592 0.749))  ; #8197bf  `Statement'
      (banana    '(0.980 0.816 0.478))  ; #fad07a  `Function'
      (apricot   '(1.000 0.725 0.392))  ; #ffb964  `Type'
      (lime      '(0.600 0.678 0.416))  ; #99ad6a  `String'
      (brick     '(0.812 0.416 0.298))  ; #cf6a4c  `Constant'
      (lilac     '(0.776 0.714 0.933))  ; #c6b6ee  `Identifier'
      (ice       '(0.561 0.749 0.863))  ; #8fbfdc  `Structure'
      (spearmint '(0.400 0.529 0.600))  ; #668799  `Delimiter'
      (apple     '(0.439 0.725 0.314))  ; #70b950  `Title'
      (sky       '(0.690 0.816 0.941))  ; #b0d0f0  `Cursor'
      )

  (apply #'set-background black)
  (apply #'set-foreground cream)

  ;; All 22 text faces. Anything skipped keeps the last theme's colour and weight.
  (set-face "default"            cream)            ; #e8e8d3  `Normal'
  (set-face "keyword"            blueberry)        ; #8197bf  `Statement'
  (set-face "function"           banana)           ; #fad07a  `Function'
  (set-face "type"               apricot)          ; #ffb964  `Type'
  (set-face "string"             lime)             ; #99ad6a  `String'
  (set-face "number"             brick)            ; #cf6a4c  `Constant'
  (set-face "comment"            ash :italic t)    ; #888888  `Comment'
  (set-face "constant"           brick)            ; #cf6a4c  `Constant'
  (set-face "variable"           lilac)            ; #c6b6ee  `Identifier'
  (set-face "operator"           ice)              ; #8fbfdc  `Operator' is `Structure'
  (set-face "punctuation"        spearmint)        ; #668799  `Delimiter'
  (set-face "heading-1"          apple :bold t)    ; #70b950  `Title'
  (set-face "heading-2"          apricot :bold t)  ; #ffb964
  (set-face "heading-3"          ice :bold t)      ; #8fbfdc
  (set-face "bold"               cream :bold t)    ; #e8e8d3
  (set-face "italic"             cream :italic t)  ; #e8e8d3
  (set-face "link"               sky)              ; #b0d0f0
  (set-face "code"               lime)             ; #99ad6a
  (set-face "markup"             spearmint)        ; #668799
  (set-face "modeline"           slate)            ; #403c41
  (set-face "modeline-inactive"  liquorice)        ; #1c1c1c
  (set-face "modeline-text"      cream)            ; #e8e8d3

  ;; The UI 12, which a theme may leave out and this one does not.
  (set-face "region"               smoke)          ; #404040  `Visual'
  (set-face "cursor"               sky)            ; #b0d0f0  `Cursor'
  (set-face "current-line"         liquorice)      ; #1c1c1c  `CursorLine'
  (set-face "line-number"          gutter)         ; #605958  `LineNr'
  (set-face "line-number-current"  gutter-on)      ; #ccc5c4  `CursorLineNr'
  (set-face "divider"              slate)          ; #403c41  `VertSplit'
  (set-face "error"                brick)          ; #cf6a4c  see the header
  (set-face "warning"              apricot)        ; #ffb964
  (set-face "match"                plum)           ; #302028  `Search'
  (set-face "popup"                liquorice)      ; #1c1c1c
  (set-face "popup-border"         grey)           ; #606060
  (set-face "accent"               banana)         ; #fad07a
  )

;;; Somebody fills the jar. Somebody else has found the hole in the back.
(theme-art (:ms 100 :colors (("0" "constant") ("8" "string") ("%" "function")
                             ("@" "variable") ("&" "type") ("Q" "heading-1")
                             ("$" "operator") ("|_/\\(){}'`o" "default")
                             ("=~." "comment") ("\"" "error")))
  (let ((heap (loop for row from 0 to 3 for in in '(11 11 12 13)
                    append (loop for x from in to (- 43 in)
                                 collect (list x (- 5 row)
                                               (char "08%@&Q$" (floor (* 7 (art-rand x row))))
                                               (/ (+ row (* 0.9 (art-rand x (+ 9 row)))) 4))))))
    (art-frames 88
      (lambda (c f)
        (let ((level (cond ((< f 46) (/ f 46.0)) ((< f 54) 1) (t (- 1 (/ (- f 54) 34.0))))))
          (art-text c 0 7 "_________________________________")
          (art-sprite c 10 1 '(" .=======.    .=======."
                               "  )                  ("
                               " /                    \\"
                               "|                      |"
                               "|                      |"
                               " \\____________________/"))
          (loop for (x y bean at) in heap when (< at level) do (art-put c x y bean))
          (when (< f 48)
            (art-text c 24 0 "\\____")
            (dotimes (i 4)
              (let ((y (mod (+ f (* 1.7 i)) 6)))
                (when (< y (- 6 (* 4 level)))
                  (art-put c (+ 20 (mod (* 5 i) 4)) y (char "08%@&Q$" (mod (+ i (floor f 6)) 7)))))))
          ;; Leaking, one at a time, towards a mouse with room in its cheeks.
          (when (< 54 f 86)
            (dotimes (i 3)
              (art-put c (+ 33 (mod (+ (* 1.2 f) (* 4.6 i)) 13)) 7
                       (char "08%@&Q$" (mod (+ i (floor f 11)) 7)))))
          (let ((chew (evenp (floor f 2))))
            (art-sprite c 46 5
              (cond ((< f 58) (list " ()_()" (if (< (mod f 20) 2) " (-\"-)" " (o\"o)") "~(   )"))
                    ((< f 74) (list " ()_()" (if chew "( o\"o )" " (o\"o )") "~(   )"))
                    (t (list " ()_()" (if chew "(  o\"o  )" "( o\"o  )") "~(    )"))))))))))

;;; A jar of them: the roundest corners there are, soft odd letters, and they
;;; bounce.
(theme-look :corner-radius 10 :density "roomy" :pane-gap 6 :tab-style "box"
            :cursor-animation 90 :motion "springy" :indent-guides "dots"
            :font "Fantasque Sans Mono")
