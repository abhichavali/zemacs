;;;; solarized-dark — do not look directly at the compiler
;;;;
;;;; Ethan Schoonover's Solarized: sixteen colours chosen in L*a*b*, so that
;;;; eight greys keep the same lightness steps whether the ground is dark or
;;;; light, and the same eight accents sit on both. The values are the table in
;;;; `altercation/solarized' and the assignments are its `solarized.vim':
;;;; statements green, functions blue, types yellow, every kind of constant
;;;; cyan, `Title' orange.
;;;;
;;;; The body text is under 7:1 and meant to be; low contrast at equal steps is
;;;; the whole argument of the palette.
;;;;
;;;; What `solarized.vim' does in reverse video this port takes from Microsoft's
;;;; VS Code copy of the theme instead, since a face here is one colour: the
;;;; selection, the sunken bar and the pane edge are its values. This port's
;;;; own: Vim italicises comments only, and that is kept; `variable' stays in
;;;; the body colour rather than `Identifier' blue, which functions already
;;;; have; two heading levels are added under the orange one; `markup' is the
;;;; comment grey.
;;;;
;;;;   (load-theme "solarized-dark")

(in-package :zemacs)

(let (;; Schoonover's greys, darkest first
      (base03    '(0.000 0.169 0.212))  ; #002b36  the ground
      (base02    '(0.027 0.212 0.259))  ; #073642
      (base01    '(0.345 0.431 0.459))  ; #586e75
      (base0     '(0.514 0.580 0.588))  ; #839496  the body
      (base1     '(0.576 0.631 0.631))  ; #93a1a1  emphasised body

      ;; The accents, the same eight on either ground
      (yellow    '(0.710 0.537 0.000))  ; #b58900
      (orange    '(0.796 0.294 0.086))  ; #cb4b16
      (red       '(0.863 0.196 0.184))  ; #dc322f
      (magenta   '(0.827 0.212 0.510))  ; #d33682
      (violet    '(0.424 0.443 0.769))  ; #6c71c4
      (blue      '(0.149 0.545 0.824))  ; #268bd2
      (cyan      '(0.165 0.631 0.596))  ; #2aa198
      (green     '(0.522 0.600 0.000))  ; #859900

      ;; From the VS Code port
      (sunk      '(0.000 0.129 0.169))  ; #00212b  statusBar.background
      (selection '(0.153 0.275 0.259))  ; #274642  editor.selectionBackground
      (found     '(0.000 0.353 0.435))  ; #005a6f  list.activeSelectionBackground
      )

  (apply #'set-background base03)
  (apply #'set-foreground base0)

  ;; All 22 text faces. Anything skipped keeps the last theme's colour and weight.
  (set-face "default"            base0)             ; #839496  `Normal'
  (set-face "keyword"            green)             ; #859900  `Statement'
  (set-face "function"           blue)              ; #268bd2  `Function'
  (set-face "type"               yellow)            ; #b58900  `Type'
  (set-face "string"             cyan)              ; #2aa198  `Constant'
  (set-face "number"             cyan)              ; #2aa198  `Constant'
  (set-face "comment"            base01 :italic t)  ; #586e75  `Comment'
  (set-face "constant"           cyan)              ; #2aa198  `Constant'
  (set-face "variable"           base0)             ; #839496  see the header
  (set-face "operator"           green)             ; #859900  `Statement'
  (set-face "punctuation"        base0)             ; #839496  `Normal'; `Delimiter' is red
  (set-face "heading-1"          orange :bold t)    ; #cb4b16  `Title'
  (set-face "heading-2"          yellow :bold t)    ; #b58900
  (set-face "heading-3"          blue :bold t)      ; #268bd2
  (set-face "bold"               base1 :bold t)     ; #93a1a1  emphasised content
  (set-face "italic"             base1 :italic t)   ; #93a1a1
  (set-face "link"               violet)            ; #6c71c4  `Underlined'
  (set-face "code"               cyan)              ; #2aa198
  (set-face "markup"             base01)            ; #586e75
  (set-face "modeline"           base02)            ; #073642  `StatusLine'
  (set-face "modeline-inactive"  sunk)              ; #00212b
  (set-face "modeline-text"      base1)             ; #93a1a1  `StatusLine'

  ;; The UI 12, which a theme may leave out and this one does not.
  (set-face "region"               selection)       ; #274642
  (set-face "cursor"               base0)           ; #839496  `Cursor'
  (set-face "current-line"         base02)          ; #073642  `CursorLine'
  (set-face "line-number"          base01)          ; #586e75  `LineNr'
  (set-face "line-number-current"  base1)           ; #93a1a1
  (set-face "divider"              sunk)            ; #00212b  editorGroup.border
  (set-face "error"                red)             ; #dc322f  `Error'
  (set-face "warning"              orange)          ; #cb4b16
  (set-face "match"                found)           ; #005a6f
  (set-face "popup"                base02)          ; #073642  `Pmenu'
  (set-face "popup-border"         base01)          ; #586e75
  (set-face "accent"               magenta)         ; #d33682  `Todo'
  )

;;; The moon crosses the sun, and at totality the crowd throws its arms up.
(theme-art (:ms 110 :colors (("#" "type") (":" "comment") ("*'" "heading-1")
                             ("+" "modeline-text") ("o" "accent") ("/\\|" "function")
                             ("_" "line-number")))
  (art-frames 64
    (lambda (c f)
      (let* ((turn (- (/ f 32.0) 1))
             (moon (* 21 (+ (* 0.25 turn) (* 0.75 turn turn turn))))
             (total (< (abs moon) 2.6)))
        (when total (art-stars c f 64 14 "+" :bottom 5))
        (loop for y from 0 to 5
              for up = (/ (- y 2.5) 2.9)
              do (loop for x from 14 to 42
                       for out = (+ (* up up) (expt (/ (- x 28) 6.6) 2))
                       for in = (+ (* up up) (expt (/ (- x 28 moon) 7.2) 2))
                       do (cond ((<= out 1) (art-put c x y (if (<= in 1) #\: #\#)))
                                ;; The corona, which only shows once the disc is gone.
                                ((and total (< out (+ 1.9 (* 0.5 (art-wave f 16 :offset (/ x 9.0))))))
                                 (art-put c x y (if (evenp (+ x y)) #\* #\'))))))
        (art-text c 0 7 (make-string 56 :initial-element #\_))
        (loop for x in '(2 8 13 19 25 31 36 42 47 53) for i from 0
              for up = (< (abs (- moon (- (* 4 (art-rand i)) 2))) 2.4)
              do (art-text c (1- x) 6 (if up "\\o/" " o "))
                 (art-text c (1- x) 7 (if up " | " "/|\\")))))))

;;; An instrument that was measured, not styled: even steps, plain edges, and
;;; letters that cannot be mistaken at low contrast.
(theme-look :cursor-animation 40 :motion "quick" :indent-guides "dots"
            :font "Atkinson Hyperlegible Mono")
