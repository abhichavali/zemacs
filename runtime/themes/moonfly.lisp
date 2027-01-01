;;;; moonfly — one small step, six small legs
;;;;
;;;; A dark charcoal theme by bluz71, from `bluz71/vim-moonfly-colors': violet
;;;; statements, sky-blue functions, emerald types and khaki strings on
;;;; something very close to black. Names, values and assignments are its
;;;; `lua/moonfly/init.lua'.
;;;;
;;;; The three heading levels are the three colours the plugin gives Vim's
;;;; `markdownH1' to `markdownH3'; only the bold is added. This port's own:
;;;; `constant' takes the treesitter turquoise, so that it differs from the
;;;; orange of numbers, and the unfocused bar is the cursor-line grey.
;;;;
;;;;   (load-theme "moonfly")

(in-package :zemacs)

(let (;; Greys
      (black     '(0.031 0.031 0.031))  ; #080808
      (white     '(0.776 0.776 0.776))  ; #c6c6c6
      (grey0     '(0.196 0.204 0.216))  ; #323437
      (grey1     '(0.216 0.235 0.302))  ; #373c4d
      (grey62    '(0.620 0.620 0.620))  ; #9e9e9e
      (grey58    '(0.580 0.580 0.580))  ; #949494
      (grey50    '(0.502 0.502 0.502))  ; #808080
      (grey39    '(0.384 0.384 0.384))  ; #626262
      (grey27    '(0.267 0.267 0.267))  ; #444444
      (grey16    '(0.161 0.161 0.161))  ; #292929
      (grey13    '(0.129 0.129 0.129))  ; #212121
      (grey11    '(0.110 0.110 0.110))  ; #1c1c1c

      ;; Colours
      (red       '(1.000 0.365 0.365))  ; #ff5d5d
      (cranberry '(0.902 0.369 0.447))  ; #e65e72
      (orchid    '(0.882 0.588 0.635))  ; #e196a2
      (orange    '(0.871 0.576 0.373))  ; #de935f
      (yellow    '(0.890 0.780 0.541))  ; #e3c78a
      (khaki     '(0.776 0.776 0.518))  ; #c6c684
      (emerald   '(0.212 0.776 0.573))  ; #36c692
      (turquoise '(0.475 0.855 0.784))  ; #79dac8
      (sky       '(0.455 0.698 1.000))  ; #74b2ff
      (blue      '(0.502 0.627 1.000))  ; #80a0ff
      (violet    '(0.812 0.529 0.910))  ; #cf87e8
      (purple    '(0.682 0.506 1.000))  ; #ae81ff
      )

  (apply #'set-background black)
  (apply #'set-foreground white)

  ;; All 22 text faces. Anything skipped keeps the last theme's colour and weight.
  (set-face "default"            white)              ; #c6c6c6  `Normal'
  (set-face "keyword"            violet)             ; #cf87e8  `Statement'
  (set-face "function"           sky)                ; #74b2ff  `Function'
  (set-face "type"               emerald)            ; #36c692  `Type'
  (set-face "string"             khaki)              ; #c6c684  `String'
  (set-face "number"             orange)             ; #de935f  `Constant'
  (set-face "comment"            grey58 :italic t)   ; #949494  `Comment'
  (set-face "constant"           turquoise)          ; #79dac8  `@constant'
  (set-face "variable"           white)              ; #c6c6c6  `@variable'
  (set-face "operator"           cranberry)          ; #e65e72  `Operator'
  (set-face "punctuation"        white)              ; #c6c6c6  `Delimiter'
  (set-face "heading-1"          emerald :bold t)    ; #36c692  `markdownH1'
  (set-face "heading-2"          blue :bold t)       ; #80a0ff  `markdownH2'
  (set-face "heading-3"          turquoise :bold t)  ; #79dac8  `markdownH3'
  (set-face "bold"               yellow :bold t)     ; #e3c78a  `markdownBold'
  (set-face "italic"             orchid :italic t)   ; #e196a2  `markdownItalic'
  (set-face "link"               purple)             ; #ae81ff  `markdownUrl'
  (set-face "code"               khaki)              ; #c6c684  `markdownCode'
  (set-face "markup"             grey50)             ; #808080
  (set-face "modeline"           grey16)             ; #292929  `StatusLine'
  (set-face "modeline-inactive"  grey11)             ; #1c1c1c
  (set-face "modeline-text"      white)              ; #c6c6c6  `StatusLine'

  ;; The UI 12, which a theme may leave out and this one does not.
  (set-face "region"               grey0)            ; #323437  `Visual'
  (set-face "cursor"               grey62)           ; #9e9e9e  `Cursor'
  (set-face "current-line"         grey11)           ; #1c1c1c  `CursorLine'
  (set-face "line-number"          grey39)           ; #626262  `LineNr'
  (set-face "line-number-current"  blue)             ; #80a0ff  `CursorLineNr'
  (set-face "divider"              grey16)           ; #292929  `VertSplit'
  (set-face "error"                red)              ; #ff5d5d  `ErrorMsg'
  (set-face "warning"              yellow)           ; #e3c78a  `DiagnosticWarn'
  (set-face "match"                grey1)            ; #373c4d  `Search'
  (set-face "popup"                grey13)           ; #212121  `NormalFloat'
  (set-face "popup-border"         grey27)           ; #444444  `FloatBorder'
  (set-face "accent"               blue)             ; #80a0ff
  )

;;; A fly lands on the moon, plants a flag, and blows it over on the way out.
(theme-art (:ms 100 :colors (("(){}" "function") ("O" "keyword") ("/\\_" "type")
                             ("[]=" "string") ("#P" "error") ("|" "number")
                             (".-~`," "comment") ("*" "default") ("@" "heading-2")
                             ("%" "code") ("'" "warning")))
  (art-frames 88
    (lambda (c f)
      (let* ((up (cond ((< f 28) (expt (- 1 (/ f 28.0)) 2)) ((< f 58) 0)
                       (t (expt (/ (- f 58) 30.0) 2))))
             (y (- 1 (* 8 up))) (flying (plusp up)))
        (art-stars c f 88 24 " ... *" :bottom 5)
        (art-sprite c 44 0 '("  .@@%." " @%@@@@" " '@@@%'"))
        ;; Regolith.
        (art-text c 0 6 "---.___.-----------------._____.------------.__.--------")
        (art-text c 0 7 "    `-'       ,-~-.          `---'     ,~-.          `~ ")
        ;; The flag, upright until the exhaust gets to it.
        (cond ((<= 36 f 66)
               (art-sprite c 38 3 (if (evenp (floor f 3)) '("|##=" "|#==" "|") '("|#=#" "|=#=" "|"))))
              ((<= 67 f 69) (art-sprite c 38 4 '("  /#=" " /")))
              ((<= 70 f 76) (art-text c 38 5 "___#=")))
        (art-sprite c 20 y
          (list (cond ((not flying) "   ____     ____") ((evenp f) "  \\____     ____/")
                      (t "   ____-   -____"))
                "  (____\\(O)/____)"
                "      /[===]\\"
                "    _/ /| |\\ \\_"
                "   /  / | |  \\ \\"))
        (when flying
          (art-text c 26 (+ y 5) (if (evenp f) "' ' '" " ' '")))))))

;;; The plaque on the lander: plain capitals, one point of edge, black all round.
(theme-look :cursor-animation 130 :indent-guides "dots" :backdrop "vignette"
            :backdrop-strength 25 :font "Geist Mono")
