;;;; aura — breathe in, breathe out, force push
;;;;
;;;; Dalton Menezes's Aura, from the VS Code theme in
;;;; `daltonmenezes/aura-theme': purple keywords, a green that covers every
;;;; constant and string alike, orange functions, blue types. Few colours, each
;;;; doing one job, is upstream's own arrangement.
;;;;
;;;; The gutter is its translucent violet laid on the ground, and is that faint
;;;; there. This port's own: the selection is upstream's #3d375e at full
;;;; strength, since at the half strength it is published with it could not be
;;;; told from the current line, which takes that weaker mix; headings run
;;;; purple, orange, blue; the current line number is the caret's purple.
;;;;
;;;;   (load-theme "aura")

(in-package :zemacs)

(let (;; Grounds
      (bg        '(0.082 0.078 0.106))  ; #15141b
      (sunk      '(0.071 0.063 0.086))  ; #121016  statusBar.background
      (raised    '(0.180 0.169 0.220))  ; #2e2b38  list.activeSelectionBackground
      (edge      '(0.176 0.176 0.176))  ; #2d2d2d  editorWidget.border
      (selection '(0.239 0.216 0.369))  ; #3d375e  editor.selectionBackground
      (line      '(0.161 0.145 0.235))  ; #29253c  #3d375e at 50%  the same, as published
      (found     '(0.302 0.302 0.302))  ; #4d4d4d  editorSuggestWidget.selectedBackground
      (gutter    '(0.192 0.180 0.275))  ; #312e46  #a394f0 at 20%  editorLineNumber.foreground

      ;; Foregrounds
      (fg        '(0.929 0.925 0.933))  ; #edecee
      (grey      '(0.427 0.427 0.427))  ; #6d6d6d

      ;; Accents
      (purple    '(0.635 0.467 1.000))  ; #a277ff
      (green     '(0.380 1.000 0.792))  ; #61ffca
      (orange    '(1.000 0.792 0.522))  ; #ffca85
      (red       '(1.000 0.404 0.404))  ; #ff6767
      (blue      '(0.510 0.886 1.000))  ; #82e2ff
      (pink      '(0.965 0.580 1.000))  ; #f694ff
      )

  (apply #'set-background bg)
  (apply #'set-foreground fg)

  ;; All 22 text faces. Anything skipped keeps the last theme's colour and weight.
  (set-face "default"            fg)              ; #edecee
  (set-face "keyword"            purple)          ; #a277ff  keyword, storage
  (set-face "function"           orange)          ; #ffca85  entity.name.function
  (set-face "type"               blue)            ; #82e2ff  entity.name.type
  (set-face "string"             green)           ; #61ffca  string
  (set-face "number"             green)           ; #61ffca  constant
  (set-face "comment"            grey)            ; #6d6d6d  comment
  (set-face "constant"           green)           ; #61ffca  constant
  (set-face "variable"           fg)              ; #edecee  variable
  (set-face "operator"           purple)          ; #a277ff  keyword.operator
  (set-face "punctuation"        fg)              ; #edecee  punctuation.definition.tag
  (set-face "heading-1"          purple :bold t)  ; #a277ff  markup.heading
  (set-face "heading-2"          orange :bold t)  ; #ffca85  entity.name.section
  (set-face "heading-3"          blue :bold t)    ; #82e2ff
  (set-face "bold"               fg :bold t)      ; #edecee  markup.bold
  (set-face "italic"             fg :italic t)    ; #edecee  markup.italic
  (set-face "link"               pink)            ; #f694ff
  (set-face "code"               green)           ; #61ffca  markup.raw
  (set-face "markup"             grey)            ; #6d6d6d
  (set-face "modeline"           raised)          ; #2e2b38
  (set-face "modeline-inactive"  sunk)            ; #121016
  (set-face "modeline-text"      fg)              ; #edecee

  ;; The UI 12, which a theme may leave out and this one does not.
  (set-face "region"               selection)     ; #3d375e
  (set-face "cursor"               purple)        ; #a277ff  editorCursor.foreground
  (set-face "current-line"         line)          ; #29253c
  (set-face "line-number"          gutter)        ; #312e46
  (set-face "line-number-current"  purple)        ; #a277ff
  (set-face "divider"              edge)          ; #2d2d2d
  (set-face "error"                red)           ; #ff6767  editorError.foreground
  (set-face "warning"              orange)        ; #ffca85  editorWarning.foreground
  (set-face "match"                found)         ; #4d4d4d
  (set-face "popup"                sunk)          ; #121016  editorWidget.background
  (set-face "popup-border"         edge)          ; #2d2d2d
  (set-face "accent"               purple)        ; #a277ff
  )

;;; Somebody has found inner peace. The cat had it already.
(theme-art (:ms 120 :colors (("o" "keyword") ("*" "string") ("+" "type") ("." "comment")
                             ("()_-/\\|=" "default") ("^u" "link") ("~" "accent")))
  (art-frames 64
    (lambda (c f)
      ;; Three rings, a third of a breath apart.
      (dotimes (k 3)
        (let* ((p (mod (+ (/ f 64.0) (/ k 3.0)) 1)) (rx (+ 8 (* 21 p))) (ry (+ 2.2 (* 4.2 p))))
          (dotimes (i 40)
            (let ((a (* +art-turn+ (/ i 40.0))))
              (when (or (< p 0.6) (evenp i))
                (art-put c (+ 28 (* rx (cos a))) (+ 3.8 (* ry (sin a)))
                         (if (> p 0.85) #\. (char "o*+" k))))))))
      (let ((y (+ 1.5 (* 0.6 (art-wave f 64 :laps 2)))))
        (art-sprite c 21 y
          '("      ___"
            "     (-_-)"
            "    __) (__"
            "  _/  | |  \\_"
            " (_(=\\___/=)_)")))
      (art-text c 24 7 (if (plusp (art-wave f 64 :laps 2)) "~~~~~~~~" " ~~~~~~"))
      (art-sprite c 43 (+ 4.5 (* 0.6 (art-wave f 64 :laps 2 :offset 0.3)))
                  '(" /\\_/\\" "( -.- )" " (u_u)~")))))

;;; Breathe in, breathe out: the cursor does, slowly, and a little light comes up
;;; from below.
(theme-look :cursor-animation 130 :cursor-blink "fade" :backdrop "glow"
            :backdrop-strength 25 :font "Maple Mono")
