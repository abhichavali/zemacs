;;;; solarized-light — shade is slow, and so is the snail
;;;;
;;;; The other half of Ethan Schoonover's Solarized: the eight accents of
;;;; `solarized-dark' untouched, and the greys read from the opposite end.
;;;; Values are the table in `altercation/solarized', assignments its
;;;; `solarized.vim': statements green, functions blue, types yellow, constants
;;;; cyan, `Title' orange.
;;;;
;;;; Four accents and the comment grey sit just under 3:1 on this ground. That
;;;; is Solarized as published, and it is kept.
;;;;
;;;; The pane edge is `editorGroup.border' in Microsoft's VS Code copy, and so
;;;; is the found-text band, its list selection. This port's own: `variable'
;;;; stays in the body colour rather than `Identifier' blue, two heading levels
;;;; are added under the orange one, `markup' takes the magenta that upstream
;;;; gives a list marker, and both bars are written in base02, which on the dark
;;;; side is a ground.
;;;;
;;;;   (load-theme "solarized-light")

(in-package :zemacs)

(let (;; Schoonover's greys, lightest first
      (base3   '(0.992 0.965 0.890))  ; #fdf6e3  the ground
      (base2   '(0.933 0.910 0.835))  ; #eee8d5
      (base1   '(0.576 0.631 0.631))  ; #93a1a1
      (base00  '(0.396 0.482 0.514))  ; #657b83  the body
      (base01  '(0.345 0.431 0.459))  ; #586e75  emphasised body
      (base02  '(0.027 0.212 0.259))  ; #073642

      ;; The accents, the same eight on either ground
      (yellow  '(0.710 0.537 0.000))  ; #b58900
      (orange  '(0.796 0.294 0.086))  ; #cb4b16
      (red     '(0.863 0.196 0.184))  ; #dc322f
      (magenta '(0.827 0.212 0.510))  ; #d33682
      (violet  '(0.424 0.443 0.769))  ; #6c71c4
      (blue    '(0.149 0.545 0.824))  ; #268bd2
      (cyan    '(0.165 0.631 0.596))  ; #2aa198
      (green   '(0.522 0.600 0.000))  ; #859900

      ;; From the VS Code port
      (edge    '(0.867 0.839 0.757))  ; #ddd6c1  editorGroup.border
      (found   '(0.875 0.792 0.533))  ; #dfca88  list.activeSelectionBackground
      )

  (apply #'set-background base3)
  (apply #'set-foreground base00)

  ;; All 22 text faces. Anything skipped keeps the last theme's colour and weight.
  (set-face "default"            base00)            ; #657b83  `Normal'
  (set-face "keyword"            green)             ; #859900  `Statement'
  (set-face "function"           blue)              ; #268bd2  `Function'
  (set-face "type"               yellow)            ; #b58900  `Type'
  (set-face "string"             cyan)              ; #2aa198  `Constant'
  (set-face "number"             cyan)              ; #2aa198  `Constant'
  (set-face "comment"            base1 :italic t)   ; #93a1a1  `Comment'
  (set-face "constant"           cyan)              ; #2aa198  `Constant'
  (set-face "variable"           base00)            ; #657b83  see the header
  (set-face "operator"           green)             ; #859900  `Statement'
  (set-face "punctuation"        base00)            ; #657b83  `Normal'; `Delimiter' is red
  (set-face "heading-1"          orange :bold t)    ; #cb4b16  `Title'
  (set-face "heading-2"          magenta :bold t)   ; #d33682
  (set-face "heading-3"          blue :bold t)      ; #268bd2
  (set-face "bold"               base01 :bold t)    ; #586e75  emphasised content
  (set-face "italic"             base01 :italic t)  ; #586e75
  (set-face "link"               violet)            ; #6c71c4  `Underlined'
  (set-face "code"               base01)            ; #586e75
  (set-face "markup"             magenta)           ; #d33682  `pandocListMarker'
  (set-face "modeline"           edge)              ; #ddd6c1
  (set-face "modeline-inactive"  base2)             ; #eee8d5  `StatusLine'
  (set-face "modeline-text"      base02)            ; #073642

  ;; The UI 12, which a theme may leave out and this one does not.
  (set-face "region"               edge)            ; #ddd6c1
  (set-face "cursor"               base00)          ; #657b83  `Cursor'
  (set-face "current-line"         base2)           ; #eee8d5  `CursorLine'
  (set-face "line-number"          base1)           ; #93a1a1  `LineNr'
  (set-face "line-number-current"  base01)          ; #586e75
  (set-face "divider"              edge)            ; #ddd6c1  editorGroup.border
  (set-face "error"                red)             ; #dc322f  `Error'
  (set-face "warning"              orange)          ; #cb4b16
  (set-face "match"                found)           ; #dfca88
  (set-face "popup"                base2)           ; #eee8d5  `Pmenu'
  (set-face "popup-border"         base1)           ; #93a1a1
  (set-face "accent"               blue)            ; #268bd2
  )

;;; An afternoon: the shade swings round the tree and a snail keeps up with it.
(theme-art (:ms 110 :colors (("*" "type") ("|/\\-'" "heading-1") ("8&%" "keyword")
                             ("H" "constant") ("#" "default") ("(@)_v" "accent")
                             ("." "comment")))
  (art-frames 88
    (lambda (c f)
      (let* ((day (/ f 88.0))
             (sun (+ -8 (* 72 day)))
             (sky (sin (* pi day)))
             (tip (round (+ 28 (* 0.93 (- 28 sun)))))
             (snail (- 59 (* 66 day))))
        ;; The sun, behind the tree at noon.
        (art-sprite c (- sun 3) (- 3.4 (* 3.4 sky))
                    (if (evenp (floor f 4))
                        '(" \\ | /" "- *** -" "- *** -" " / | \\")
                        '("  '|'" " \\***/" " /***\\" "  '|'")))
        (art-sprite c 19 1
          '("     .88%8." "   88%888&888" "  8&88%8888%88" "   888&8%88&8" "     '88H8'" "       HH"))
        ;; Shade fades in at dawn and out at dusk, or the loop would show.
        (dotimes (x 56)
          (let ((shade (and (<= (min tip 27) x (max tip 28)) (< (art-rand x 5) (* 5 sky)))))
            (art-put c x 7 (if shade #\# #\.))))
        (art-text c 26 6 "HH")
        (art-sprite c snail 5 (if (evenp (floor f 3))
                                  '("v   _" " \\_(@)_")
                                  '(" v  _" "  \\(@)")))))))

;;; The same instrument in the shade of a tree, on paper.
(theme-look :cursor-animation 40 :motion "quick" :indent-guides "dots" :backdrop "paper"
            :backdrop-strength 20 :font "Atkinson Hyperlegible Mono")
