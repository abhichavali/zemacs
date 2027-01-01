;;;; iceberg-dark — you are looking at the small part
;;;;
;;;; cocopon's Iceberg, the dark half of `cocopon/iceberg.vim': one cold blue
;;;; for everything that does something, a paler one for everything you quoted,
;;;; and very little else. Values and assignments are both read off that file.
;;;;
;;;; Statements, functions and types really are the same blue upstream; the
;;;; theme draws no line between them and neither does this. This port's own:
;;;; `variable' stays in the body colour, `Identifier' being the string colour;
;;;; two heading levels are added under the orange `Title'; the bars are flat
;;;; steps from the same file, since its status line is grey text in reverse;
;;;; found text takes the menu's selected grey, upstream's bright orange being
;;;; made for the dark text it is paired with.
;;;;
;;;;   (load-theme "iceberg-dark")

(in-package :zemacs)

(let (;; Grounds
      (bg        '(0.086 0.094 0.129))  ; #161821
      (sunk      '(0.059 0.067 0.090))  ; #0f1117  `StatusLineNC'
      (line      '(0.118 0.129 0.196))  ; #1e2132  `CursorLine'
      (selection '(0.153 0.173 0.259))  ; #272c42  `Visual'
      (bar       '(0.165 0.192 0.345))  ; #2a3158  `CursorLineNr'
      (menu      '(0.239 0.259 0.357))  ; #3d425b  `Pmenu'
      (menu-on   '(0.357 0.388 0.537))  ; #5b6389  `PmenuSel'

      ;; Foregrounds
      (fg        '(0.776 0.784 0.820))  ; #c6c8d1
      (bright    '(0.804 0.820 0.902))  ; #cdd1e6
      (grey      '(0.420 0.439 0.537))  ; #6b7089
      (gutter    '(0.267 0.294 0.443))  ; #444b71

      ;; Ice, and what is frozen in it
      (blue      '(0.518 0.627 0.776))  ; #84a0c6
      (pale      '(0.537 0.722 0.761))  ; #89b8c2
      (violet    '(0.627 0.576 0.780))  ; #a093c7
      (green     '(0.706 0.745 0.510))  ; #b4be82
      (orange    '(0.886 0.643 0.471))  ; #e2a478
      (red       '(0.886 0.471 0.471))  ; #e27878
      )

  (apply #'set-background bg)
  (apply #'set-foreground fg)

  ;; All 22 text faces. Anything skipped keeps the last theme's colour and weight.
  (set-face "default"            fg)              ; #c6c8d1  `Normal'
  (set-face "keyword"            blue)            ; #84a0c6  `Statement'
  (set-face "function"           blue)            ; #84a0c6  `Function'
  (set-face "type"               blue)            ; #84a0c6  `Type'
  (set-face "string"             pale)            ; #89b8c2  `String'
  (set-face "number"             violet)          ; #a093c7  `Constant'
  (set-face "comment"            grey)            ; #6b7089  `Comment'
  (set-face "constant"           violet)          ; #a093c7  `Constant'
  (set-face "variable"           fg)              ; #c6c8d1  see the header
  (set-face "operator"           blue)            ; #84a0c6  `Operator'
  (set-face "punctuation"        fg)              ; #c6c8d1  `Delimiter'
  (set-face "heading-1"          orange :bold t)  ; #e2a478  `Title', bolded
  (set-face "heading-2"          green :bold t)   ; #b4be82
  (set-face "heading-3"          violet :bold t)  ; #a093c7
  (set-face "bold"               green :bold t)   ; #b4be82  `markdownBold', bolded
  (set-face "italic"             fg :italic t)    ; #c6c8d1
  (set-face "link"               blue)            ; #84a0c6  `Underlined'
  (set-face "code"               pale)            ; #89b8c2  `markdownCode'
  (set-face "markup"             grey)            ; #6b7089  `markdownHeadingDelimiter'
  (set-face "modeline"           bar)             ; #2a3158
  (set-face "modeline-inactive"  sunk)            ; #0f1117
  (set-face "modeline-text"      fg)              ; #c6c8d1

  ;; The UI 12, which a theme may leave out and this one does not.
  (set-face "region"               selection)     ; #272c42
  (set-face "cursor"               fg)            ; #c6c8d1  `Cursor'
  (set-face "current-line"         line)          ; #1e2132
  (set-face "line-number"          gutter)        ; #444b71  `LineNr'
  (set-face "line-number-current"  bright)        ; #cdd1e6  `CursorLineNr'
  (set-face "divider"              sunk)          ; #0f1117  `VertSplit'
  (set-face "error"                red)           ; #e27878  `ErrorMsg'
  (set-face "warning"              orange)        ; #e2a478  `DiagnosticWarn'
  (set-face "match"                menu-on)       ; #5b6389
  (set-face "popup"                menu)          ; #3d425b
  (set-face "popup-border"         menu-on)       ; #5b6389
  (set-face "accent"               blue)          ; #84a0c6
  )

;;; A ship comes up on the small part, thinks about the rest, and backs away.
(theme-art (:ms 120 :colors (("^/\\_" "default") (":" "line-number") ("~" "keyword")
                             ("*!" "heading-1") ("[]=" "string") ("o" "code")
                             ("." "comment") ("+" "number")))
  (art-frames 80
    (lambda (c f)
      (art-stars c f 80 14 " .. +" :bottom 2)
      ;; Water, and the part of it you can see through.
      (dotimes (x 56)
        (art-put c x 3 (if (< (mod (+ x (floor f 4)) 10) 7) #\~ #\.)))
      (art-sprite c 22 0
        '("                 /\\"
          "              __/ \\\\_"
          "            _/  /    \\__"
          "~~~~~~~~~~~/___/________\\~~~"
          "    ___.:::/:::/:::::::\\:::.___"
          "   /:::::::/::/:::::::::\\::::::\\"
          "  (::::::::\\::\\::::::::/:::::::/"
          "   \\___:::::\\::\\__::::/::::___/"))
      (let* ((u (cond ((< f 30) (/ f 30.0)) ((< f 46) 1) (t (- 1 (/ (- f 46) 34.0)))))
             (x (- (* 25 (- 1 (expt (- 1 u) 2))) 12)))
        (art-sprite c x 1 '("     ][" "  __[]_[]_" "  \\_o_o_o/*"))
        (when (< 31 f 44) (art-text c (+ x 12) 0 "!")))
      ;; Something small lives down there and is not worried.
      (art-drift c f 80 6 (if (evenp (floor f 4)) "=o" "-o") :from 4))))

;;; The small part: almost no chrome, and the rest of it going down out of sight.
(theme-look :page-margin 20 :tab-bar "auto" :cursor-animation 110 :backdrop "gradient"
            :backdrop-strength 25 :font "Geist Mono")
