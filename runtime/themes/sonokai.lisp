;;;; sonokai — stay for the big one at the end
;;;;
;;;; Sonokai, `sainnhe/sonokai' in its default style: a high-contrast descendant
;;;; of the Monokai family, red keywords, green functions, yellow strings,
;;;; violet numbers, and italic blue types, all a little cooler than the
;;;; original on a slate ground.
;;;;
;;;; Values are the palette in `autoload/sonokai.vim' and assignments the groups
;;;; in `colors/sonokai.vim', the treesitter ones where the two differ. This
;;;; port's own: found text sits on the dark yellow the plugin uses behind a
;;;; warning, since its `Search' is a bright green meant for dark text;
;;;; `variable' is the plugin's treesitter answer, plain, and not the orange of
;;;; `Identifier'.
;;;;
;;;;   (load-theme "sonokai")

(in-package :zemacs)

(let (;; Grounds
      (black       '(0.094 0.094 0.098))  ; #181819
      (bg0         '(0.173 0.180 0.204))  ; #2c2e34
      (bg1         '(0.200 0.208 0.247))  ; #33353f
      (bg2         '(0.212 0.224 0.267))  ; #363944
      (bg3         '(0.231 0.243 0.282))  ; #3b3e48
      (bg4         '(0.255 0.271 0.314))  ; #414550
      (bg-yellow   '(0.306 0.263 0.184))  ; #4e432f

      ;; Foregrounds
      (fg          '(0.886 0.886 0.890))  ; #e2e2e3
      (grey        '(0.498 0.518 0.565))  ; #7f8490
      (grey-dim    '(0.349 0.373 0.435))  ; #595f6f

      ;; Accents
      (red         '(0.988 0.365 0.486))  ; #fc5d7c
      (orange      '(0.953 0.588 0.376))  ; #f39660
      (yellow      '(0.906 0.776 0.392))  ; #e7c664
      (green       '(0.620 0.816 0.447))  ; #9ed072
      (blue        '(0.463 0.800 0.878))  ; #76cce0
      (purple      '(0.702 0.616 0.953))  ; #b39df3
      (filled-blue '(0.522 0.827 0.949))  ; #85d3f2
      )

  (apply #'set-background bg0)
  (apply #'set-foreground fg)

  ;; All 22 text faces. Anything skipped keeps the last theme's colour and weight.
  (set-face "default"            fg)                ; #e2e2e3  `Normal'
  (set-face "keyword"            red)               ; #fc5d7c  `Keyword'
  (set-face "function"           green)             ; #9ed072  `Function'
  (set-face "type"               blue :italic t)    ; #76cce0  `Type'
  (set-face "string"             yellow)            ; #e7c664  `String'
  (set-face "number"             purple)            ; #b39df3  `Number'
  (set-face "comment"            grey :italic t)    ; #7f8490  `Comment'
  (set-face "constant"           orange :italic t)  ; #f39660  `Constant'
  (set-face "variable"           fg)                ; #e2e2e3  `TSVariable'
  (set-face "operator"           red)               ; #fc5d7c  `Operator'
  (set-face "punctuation"        grey)              ; #7f8490  `TSPunctBracket'
  (set-face "heading-1"          red :bold t)       ; #fc5d7c  `markdownH1'
  (set-face "heading-2"          orange :bold t)    ; #f39660  `markdownH2'
  (set-face "heading-3"          yellow :bold t)    ; #e7c664  `markdownH3'
  (set-face "bold"               fg :bold t)        ; #e2e2e3  `markdownBold'
  (set-face "italic"             fg :italic t)      ; #e2e2e3  `markdownItalic'
  (set-face "link"               blue)              ; #76cce0
  (set-face "code"               green)             ; #9ed072  `markdownCode'
  (set-face "markup"             grey)              ; #7f8490  `markdownHeadingDelimiter'
  (set-face "modeline"           bg3)               ; #3b3e48  `StatusLine'
  (set-face "modeline-inactive"  bg1)               ; #33353f  `StatusLineNC'
  (set-face "modeline-text"      fg)                ; #e2e2e3  `StatusLine'

  ;; The UI 12, which a theme may leave out and this one does not.
  (set-face "region"               bg4)             ; #414550  `Visual'
  (set-face "cursor"               fg)              ; #e2e2e3  `Cursor'
  (set-face "current-line"         bg1)             ; #33353f  `CursorLine'
  (set-face "line-number"          grey-dim)        ; #595f6f  `LineNr'
  (set-face "line-number-current"  fg)              ; #e2e2e3  `CursorLineNr'
  (set-face "divider"              black)           ; #181819  `VertSplit'
  (set-face "error"                red)             ; #fc5d7c  `ErrorMsg'
  (set-face "warning"              yellow)          ; #e7c664  `WarningMsg'
  (set-face "match"                bg-yellow)       ; #4e432f
  (set-face "popup"                bg2)             ; #363944  `Pmenu'
  (set-face "popup-border"         grey)            ; #7f8490  `FloatBorder'
  (set-face "accent"               filled-blue)     ; #85d3f2  `PmenuSel'
  )

;;; Four polite fireworks and then the one everybody came for.
(theme-art (:ms 100 :colors (("*" "keyword") ("+" "function") ("o" "string")
                             ("x" "type") ("%" "number") ("|:" "constant")
                             (".'" "comment") ("nM" "default") ("=" "line-number")))
  (art-frames 96
    (lambda (c f)
      (loop for (start x y size ink) in '((0 12 2.4 1 #\*) (14 42 1.8 1 #\+) (28 23 2.6 1 #\x)
                                          (42 47 2.6 1 #\o) (56 27 2.8 2.2 #\%))
            for age = (- f start) for life = (+ 12.0 (* 8 size)) for sparks = (floor (* 18 size))
            do (cond ((<= 0 age 7)
                      (let ((up (- 6 (* (- 6 y) (/ age 7.0)))))
                        (art-put c x up #\|)
                        (art-put c x (1+ up) #\:)))
                     ((< 7 age (+ 7 life))
                      ;; Out fast, then slower, then down; every spark dies on its own time.
                      (let* ((gone (/ (- age 7) life)) (reach (* size 9 (- 1 (expt (- 1 gone) 3)))))
                        (dotimes (i sparks)
                          (let ((a (/ (* +art-turn+ i) sparks))
                                (r (if (oddp i) reach (* 0.55 reach)))
                                (fade (+ gone (* 0.25 (art-rand i start)))))
                            (when (< fade 1.05)
                              (art-put c (+ x (* r (cos a))) (+ y (* 0.42 r (sin a)) (* 2.2 gone gone))
                                       (cond ((< fade 0.65) ink) ((< fade 0.88) #\.) (t #\'))))))))))
      ;; The crowd, one of whom is on somebody's shoulders.
      (art-text c 0 5 "                                  n")
      (art-text c 0 6 " n   n n  n   n  n  n n  n  n    M   n  n n   n  n n  n")
      (art-text c 0 7 (make-string 56 :initial-element #\=)))))
