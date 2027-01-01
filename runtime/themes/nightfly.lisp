;;;; nightfly — red-eye flight, window seat, no wifi
;;;;
;;;; The midnight-blue sibling of `moonfly', by the same bluz71, from
;;;; `bluz71/vim-nightfly-colors': violet statements, blue functions, emerald
;;;; types and tan strings on #011627. Names, values and assignments are its
;;;; `lua/nightfly/init.lua'.
;;;;
;;;; It follows `moonfly' line for line, which is how upstream writes the pair.
;;;; The three heading levels are the plugin's `markdownH1' to `markdownH3',
;;;; with the bold added; `constant' takes the treesitter turquoise, and the
;;;; unfocused bar is the darkest of its blues.
;;;;
;;;;   (load-theme "nightfly")

(in-package :zemacs)

(let (;; Blues
      (black         '(0.004 0.086 0.153))  ; #011627
      (white         '(0.765 0.800 0.863))  ; #c3ccdc
      (black-blue    '(0.031 0.118 0.184))  ; #081e2f
      (dark-blue     '(0.035 0.133 0.212))  ; #092236
      (ink-blue      '(0.035 0.141 0.227))  ; #09243a
      (stone-blue    '(0.145 0.173 0.247))  ; #252c3f
      (regal-blue    '(0.114 0.231 0.325))  ; #1d3b53
      (pickle-blue   '(0.220 0.314 0.478))  ; #38507a
      (carbon-blue   '(0.200 0.306 0.396))  ; #334e65
      (steel-blue    '(0.294 0.392 0.475))  ; #4b6479
      (grey-blue     '(0.486 0.561 0.561))  ; #7c8f8f
      (graphite-blue '(0.463 0.529 0.600))  ; #768799
      (cadet-blue    '(0.631 0.667 0.722))  ; #a1aab8

      ;; Colours
      (red           '(0.988 0.318 0.306))  ; #fc514e
      (watermelon    '(1.000 0.345 0.455))  ; #ff5874
      (orchid        '(0.890 0.604 0.651))  ; #e39aa6
      (orange        '(0.969 0.549 0.424))  ; #f78c6c
      (peach         '(1.000 0.796 0.545))  ; #ffcb8b
      (tan           '(0.925 0.769 0.553))  ; #ecc48d
      (yellow        '(0.890 0.820 0.541))  ; #e3d18a
      (emerald       '(0.129 0.780 0.659))  ; #21c7a8
      (turquoise     '(0.498 0.859 0.792))  ; #7fdbca
      (blue          '(0.510 0.667 1.000))  ; #82aaff
      (violet        '(0.780 0.573 0.918))  ; #c792ea
      (purple        '(0.682 0.506 1.000))  ; #ae81ff
      )

  (apply #'set-background black)
  (apply #'set-foreground white)

  ;; All 22 text faces. Anything skipped keeps the last theme's colour and weight.
  (set-face "default"            white)                ; #c3ccdc  `Normal'
  (set-face "keyword"            violet)               ; #c792ea  `Statement'
  (set-face "function"           blue)                 ; #82aaff  `Function'
  (set-face "type"               emerald)              ; #21c7a8  `Type'
  (set-face "string"             tan)                  ; #ecc48d  `String'
  (set-face "number"             orange)               ; #f78c6c  `Constant'
  (set-face "comment"            grey-blue :italic t)  ; #7c8f8f  `Comment'
  (set-face "constant"           turquoise)            ; #7fdbca  `@constant'
  (set-face "variable"           white)                ; #c3ccdc  `@variable'
  (set-face "operator"           watermelon)           ; #ff5874  `Operator'
  (set-face "punctuation"        white)                ; #c3ccdc  `Delimiter'
  (set-face "heading-1"          emerald :bold t)      ; #21c7a8  `markdownH1'
  (set-face "heading-2"          blue :bold t)         ; #82aaff  `markdownH2'
  (set-face "heading-3"          turquoise :bold t)    ; #7fdbca  `markdownH3'
  (set-face "bold"               peach :bold t)        ; #ffcb8b  `markdownBold'
  (set-face "italic"             orchid :italic t)     ; #e39aa6  `markdownItalic'
  (set-face "link"               purple)               ; #ae81ff  `markdownUrl'
  (set-face "code"               tan)                  ; #ecc48d  `markdownCode'
  (set-face "markup"             graphite-blue)        ; #768799
  (set-face "modeline"           stone-blue)           ; #252c3f  `StatusLine'
  (set-face "modeline-inactive"  black-blue)           ; #081e2f
  (set-face "modeline-text"      white)                ; #c3ccdc  `StatusLine'

  ;; The UI 12, which a theme may leave out and this one does not.
  (set-face "region"               regal-blue)         ; #1d3b53  `Visual'
  (set-face "cursor"               cadet-blue)         ; #a1aab8  `Cursor'
  (set-face "current-line"         dark-blue)          ; #092236  `CursorLine'
  (set-face "line-number"          steel-blue)         ; #4b6479  `LineNr'
  (set-face "line-number-current"  blue)               ; #82aaff  `CursorLineNr'
  (set-face "divider"              stone-blue)         ; #252c3f  `VertSplit'
  (set-face "error"                red)                ; #fc514e  `ErrorMsg'
  (set-face "warning"              yellow)             ; #e3d18a  `DiagnosticWarn'
  (set-face "match"                pickle-blue)        ; #38507a  `Search'
  (set-face "popup"                ink-blue)           ; #09243a  `NormalFloat'
  (set-face "popup-border"         carbon-blue)        ; #334e65  `FloatBorder'
  (set-face "accent"               blue)               ; #82aaff
  )

;;; Everybody on board is asleep apart from one reading lamp.
(theme-art (:ms 110 :colors (("_-'\\/|<>`" "default") ("o" "line-number") ("O" "string")
                             ("*" "error") ("+" "function") ("()" "operator")
                             ("~." "comment") ("@" "warning") (":" "type")))
  (art-frames 72
    (lambda (c f)
      ;; Stars hardly move, cloud does.
      (dotimes (i 20)
        (art-put c (mod (- (* 56 (art-rand i 1)) (/ (* 56 f) 72.0)) 56) (* 5 (art-rand i 2))
                 (if (zerop (mod i 5)) #\: #\.)))
      (art-sprite c 48 0 '(" @@" "@@" " @@"))
      (art-drift c f 72 5 '("     ~~~~" "  ~~~  ~~~~~" " ~~~~~~~  ~~~~") :laps -2 :from 10)
      (art-drift c f 72 6 '("   ~~~~~ ~~" " ~~~  ~~~~~~~~") :laps -3 :from 44)
      (let ((y (+ 1.5 (* 0.9 (art-wave f 72 :laps 2)))) (blink (< (mod f 12) 2)))
        (art-sprite c 6 y
          (list "  |\\"
                "  | \\___________________________"
                " <|__   o o o o o o o o o o    \\__"
                "     `-._________  ____________.-'"
                "                / /"
                "               /_/"))
        ;; Seat 4A.
        (art-put c 28 (+ 2 (floor y)) (if (< 10 f 64) #\O #\o))
        (art-put c 7 (+ 2 (floor y)) (if blink #\* #\<))
        (when blink (art-put c 21 (+ 5 (floor y)) #\+)))
      ;; Something much smaller, making better time.
      (art-drift c f 72 (+ 1 (art-wave f 72 :laps 4)) (if (evenp f) "~ ~ (:" "~ ~ ):") :laps 2))))

;;; A window seat with the lamp on: the corners of the window, and a dark cabin.
(theme-look :corner-radius 6 :tab-style "underline" :cursor-animation 130
            :indent-guides "dots" :backdrop "vignette" :backdrop-strength 35
            :font "Geist Mono")
