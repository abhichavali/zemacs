;;;; cobalt2 — mined by goblins, polished by hand
;;;;
;;;; Wes Bos's Cobalt2, from `wesbos/cobalt2-vscode': orange keywords, mint
;;;; strings, pink constants and that loud yellow on deep blue, with comments in
;;;; a blue you cannot miss. Cobalt is named for the kobold, the goblin that
;;;; German miners blamed for the ore, and he is in the animation.
;;;;
;;;; The values are the theme's JSON and the assignments its token rules. It has
;;;; no rule for a function's name, so `function' takes the yellow of `storage',
;;;; the colour the theme is known by. `type' is its TypeScript type name. Found
;;;; text is a translucent fill laid on the ground. This port's own: the pair of
;;;; bars, since upstream has one; the current line number in the yellow of the
;;;; caret; `error' as the `invalid' red, the editor's own #a22929 being too
;;;; dark to read here; two heading levels under the yellow one.
;;;;
;;;;   (load-theme "cobalt2")

(in-package :zemacs)

(let (;; Grounds
      (bg        '(0.098 0.208 0.286))  ; #193549  editor.background
      (sunk      '(0.082 0.137 0.176))  ; #15232d  statusBar.background
      (raised    '(0.137 0.306 0.427))  ; #234e6d  editor.lineHighlightBorder
      (line      '(0.122 0.275 0.384))  ; #1f4662  editor.lineHighlightBackground
      (edge      '(0.071 0.153 0.220))  ; #122738  editorGroup.border
      (rim       '(0.051 0.227 0.345))  ; #0d3a58  editorWidget.border
      (selection '(0.000 0.314 0.643))  ; #0050a4  editor.selectionBackground
      (found     '(0.376 0.459 0.196))  ; #607532  #cad40f at 40%  editor.findMatchHighlightBackground

      ;; Foregrounds
      (white     '(1.000 1.000 1.000))  ; #ffffff
      (pale      '(0.882 0.937 1.000))  ; #e1efff
      (grey      '(0.667 0.667 0.667))  ; #aaaaaa

      ;; Accents
      (yellow    '(1.000 0.776 0.000))  ; #ffc600
      (orange    '(1.000 0.616 0.000))  ; #ff9d00
      (mint      '(0.647 1.000 0.565))  ; #a5ff90
      (green     '(0.502 1.000 0.733))  ; #80ffbb
      (ice       '(0.620 1.000 1.000))  ; #9effff
      (pink      '(1.000 0.384 0.549))  ; #ff628c
      (blue      '(0.000 0.533 1.000))  ; #0088ff
      (red       '(0.957 0.271 0.259))  ; #f44542
      )

  (apply #'set-background bg)
  (apply #'set-foreground white)

  ;; All 22 text faces. Anything skipped keeps the last theme's colour and weight.
  (set-face "default"            white)           ; #ffffff
  (set-face "keyword"            orange)          ; #ff9d00  keyword
  (set-face "function"           yellow)          ; #ffc600  storage; see the header
  (set-face "type"               green)           ; #80ffbb  entity.name.type
  (set-face "string"             mint)            ; #a5ff90  string
  (set-face "number"             pink)            ; #ff628c  constant
  (set-face "comment"            blue :italic t)  ; #0088ff  comment
  (set-face "constant"           pink)            ; #ff628c  constant
  (set-face "variable"           pale)            ; #e1efff  variable
  (set-face "operator"           orange)          ; #ff9d00  keyword.operator
  (set-face "punctuation"        pale)            ; #e1efff  punctuation
  (set-face "heading-1"          yellow :bold t)  ; #ffc600  entity.name.section
  (set-face "heading-2"          ice :bold t)     ; #9effff
  (set-face "heading-3"          mint :bold t)    ; #a5ff90
  (set-face "bold"               ice :bold t)     ; #9effff  markup.bold
  (set-face "italic"             ice :italic t)   ; #9effff  markup.italic
  (set-face "link"               ice)             ; #9effff  markup.underline.link
  (set-face "code"               ice)             ; #9effff  markup.inline.raw
  (set-face "markup"             grey)            ; #aaaaaa
  (set-face "modeline"           raised)          ; #234e6d
  (set-face "modeline-inactive"  sunk)            ; #15232d
  (set-face "modeline-text"      white)           ; #ffffff

  ;; The UI 12, which a theme may leave out and this one does not.
  (set-face "region"               selection)     ; #0050a4
  (set-face "cursor"               yellow)        ; #ffc600  editorCursor.foreground
  (set-face "current-line"         line)          ; #1f4662
  (set-face "line-number"          grey)          ; #aaaaaa  editorLineNumber.foreground
  (set-face "line-number-current"  yellow)        ; #ffc600
  (set-face "divider"              edge)          ; #122738
  (set-face "error"                red)           ; #f44542  invalid
  (set-face "warning"              yellow)        ; #ffc600  editorWarning.foreground
  (set-face "match"                found)         ; #607532
  (set-face "popup"                sunk)          ; #15232d  editorWidget.background
  (set-face "popup-border"         rim)           ; #0d3a58
  (set-face "accent"               yellow)        ; #ffc600
  )

;;; A kobold at the coal face, except that it is not coal.
(theme-art (:ms 100 :colors (("#" "comment") ("<>" "code") ("*" "accent")
                             ("(){}^" "string") ("o" "constant") ("nMm" "function")
                             ("/-|\\.'" "keyword") ("[]_" "punctuation")
                             ("@=" "line-number")))
  (art-frames 48
    (lambda (c f)
      (let* ((swing (mod f 12)) (hit (< 5 swing 9)))
        ;; The seam.
        (dotimes (y 7)
          (loop for x from (+ 40 (floor (* 5 (art-rand y 2)))) below 56
                do (art-put c x y #\#)))
        (loop for (x y) in '((44 1) (49 3) (46 5) (52 1) (52 6)) do (art-text c x y "<>"))
        (loop for x below 40 when (< (art-rand x 4) 0.6) do (art-put c x 0 #\#))
        (art-text c 0 7 (make-string 56 :initial-element #\=))
        ;; Three swings fill the cart, and the fourth is when it leaves.
        (let ((cart (if (< f 38) (min 4 (+ -14 (* 2 f))) (- 4 (* 2 (- f 37))))))
          (loop for i below (min 3 (floor (+ f 1) 12))
                do (art-text c (+ cart 2 (* 3 i)) 4 "<>"))
          (art-sprite c cart 5 '("[_________]" "  @     @")))
        ;; What he knocked out last time goes over his shoulder.
        (when (and (< f 38) (>= (mod (- f 6) 12) 0) (< (mod (- f 6) 12) 6) (>= f 6))
          (let ((u (/ (mod (- f 6) 12) 6.0)))
            (art-text c (- 38 (* 28 u)) (- 4 (* 14 u (- 1 u))) "<>")))
        (art-sprite c 24 2 (if hit
                               '("     nMn" "   ^( oo)^" "     (__){}" "    /{  }" "     m  m")
                               '("    nMn" "  ^( oo)^" "    (__)" "    {  }{}" "    m  m")))
        (if hit
            (progn (art-sprite c 35 3 '("  .-" "--|" "  '-"))
                   (when (= swing 6) (art-text c 38 2 "*") (art-text c 39 5 "*"))
                   (when (= swing 7) (art-text c 37 1 "*") (art-text c 38 6 "*") (art-text c 41 2 "*")))
            (art-sprite c 33 1 '(" .-'-." "  /" " /")))))))

;;; Loud and square-shouldered: thick yellow edges, hard shadows, a cursive italic.
(theme-look :border-width 2 :shadow-strength 50 :shadow-style "hard"
            :tab-style "underline" :cursor-animation 40 :motion "quick"
            :font "Maple Mono")
