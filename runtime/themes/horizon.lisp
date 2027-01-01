;;;; horizon — five more minutes of golden hour
;;;;
;;;; Horizon, a warm dark theme for VS Code from
;;;; `jolaleye/horizon-theme-vscode': coral variables, violet keywords, apricot
;;;; strings, sea-green functions. Upstream writes its syntax colours at ninety
;;;; percent over the ground, so what is below is each one laid on #1c1e26, with
;;;; the published value beside it.
;;;;
;;;; Comments at thirty percent and the gutter at ten are as faint as upstream
;;;; has them. Its warnings are green. This port's own: `line-number-current' is
;;;; upstream's half-lit digit and `markup' borrows it, the comment being too
;;;; dim for something you have to aim at; the focused bar is the theme's raised
;;;; surface, upstream drawing both bars on the ground; two heading levels are
;;;; added under the coral one.
;;;;
;;;;   (load-theme "horizon")

(in-package :zemacs)

(let (;; Grounds
      (bg        '(0.110 0.118 0.149))  ; #1c1e26  editor.background
      (sunk      '(0.102 0.110 0.137))  ; #1a1c23  editorGroup.border
      (raised    '(0.180 0.188 0.243))  ; #2e303e  button.background
      (float     '(0.137 0.145 0.188))  ; #232530  editorWidget.background
      (line      '(0.129 0.137 0.176))  ; #21232d  #2e303e at 30%  editor.lineHighlightBackground
      (selection '(0.161 0.169 0.216))  ; #292b37  #2e303e at 70%  editor.selectionBackground
      (found     '(0.267 0.278 0.365))  ; #44475d  #6c6f93 at 50%  editor.findMatchBackground

      ;; Foregrounds
      (fg        '(0.835 0.847 0.855))  ; #d5d8da
      (grey      '(0.733 0.733 0.733))  ; #bbbbbb  keyword.operator
      (ash       '(0.298 0.302 0.325))  ; #4c4d53  #bbbbbb at 30%  comment
      (gutter    '(0.184 0.192 0.220))  ; #2f3138  #d5d8da at 10%  editorLineNumber.foreground
      (gutter-on '(0.475 0.482 0.502))  ; #797b80  #d5d8da at 50%  editorLineNumber.activeForeground

      ;; The sky
      (rose      '(0.835 0.318 0.439))  ; #d55170  #e95678 at 90%
      (violet    '(0.663 0.431 0.788))  ; #a96ec9  #b877db at 90%
      (apricot   '(0.894 0.659 0.541))  ; #e4a88a  #fab795 at 90%
      (sand      '(0.894 0.698 0.561))  ; #e4b28f  #fac29a at 90%
      (amber     '(0.859 0.533 0.478))  ; #db887a  #f09483 at 90%
      (teal      '(0.141 0.635 0.678))  ; #24a2ad  #25b0bc at 90%
      (caret     '(0.914 0.325 0.471))  ; #e95378  editorCursor.foreground
      (red       '(0.957 0.243 0.361))  ; #f43e5c  editorError.foreground
      (mint      '(0.141 0.627 0.459))  ; #24a075  #27d797 at 70%  editorWarning.foreground
      )

  (apply #'set-background bg)
  (apply #'set-foreground fg)

  ;; All 22 text faces. Anything skipped keeps the last theme's colour and weight.
  (set-face "default"            fg)              ; #d5d8da
  (set-face "keyword"            violet)          ; #a96ec9  keyword, storage
  (set-face "function"           teal)            ; #24a2ad  entity.name.function
  (set-face "type"               sand)            ; #e4b28f  entity.name.type
  (set-face "string"             apricot)         ; #e4a88a  string.quoted
  (set-face "number"             amber)           ; #db887a  constant
  (set-face "comment"            ash :italic t)   ; #4c4d53  comment
  (set-face "constant"           amber)           ; #db887a  constant
  (set-face "variable"           rose)            ; #d55170  variable
  (set-face "operator"           grey)            ; #bbbbbb  keyword.operator
  (set-face "punctuation"        grey)            ; #bbbbbb  punctuation.separator
  (set-face "heading-1"          rose :bold t)    ; #d55170  markup.heading
  (set-face "heading-2"          sand :bold t)    ; #e4b28f
  (set-face "heading-3"          teal :bold t)    ; #24a2ad
  (set-face "bold"               violet :bold t)  ; #a96ec9  markup.bold
  (set-face "italic"             teal :italic t)  ; #24a2ad  markup.italic
  (set-face "link"               apricot)         ; #e4a88a  markup.underline.link
  (set-face "code"               amber)           ; #db887a  markup.inline.raw
  (set-face "markup"             gutter-on)       ; #797b80
  (set-face "modeline"           raised)          ; #2e303e
  (set-face "modeline-inactive"  sunk)            ; #1a1c23
  (set-face "modeline-text"      fg)              ; #d5d8da

  ;; The UI 12, which a theme may leave out and this one does not.
  (set-face "region"               selection)     ; #292b37
  (set-face "cursor"               caret)         ; #e95378
  (set-face "current-line"         line)          ; #21232d
  (set-face "line-number"          gutter)        ; #2f3138
  (set-face "line-number-current"  gutter-on)     ; #797b80
  (set-face "divider"              sunk)          ; #1a1c23
  (set-face "error"                red)           ; #f43e5c
  (set-face "warning"              mint)          ; #24a075
  (set-face "match"                found)         ; #44475d
  (set-face "popup"                float)         ; #232530
  (set-face "popup-border"         raised)        ; #2e303e
  (set-face "accent"               caret)         ; #e95378
  )

;;; The sun keeps nearly setting, a boat goes home, and something surfaces to look.
(theme-art (:ms 120 :colors (("@" "string") ("%" "number") ("=" "variable")
                             ("~" "function") ("|\\/_" "operator") ("()-.'" "keyword")
                             (":" "type") ("v^" "markup")))
  (art-frames 96
    (lambda (c f)
      (let ((low (+ 3.1 (* 1.3 (art-wave f 96)))))
        ;; The sun, cut off by the sea at row 5.
        (dotimes (y 5)
          (let ((half (floor (* 6.4 (sqrt (max 0 (- 1 (expt (/ (- y low) 2.7) 2))))))))
            (loop for x from (- 38 half) to (+ 38 half)
                  when (> half 3) do (art-put c x y (if (< y 3) #\@ #\%))))))
      ;; Its path on the water, and the swell crossing it.
      (loop for y from 5 to 7 for reach = (- 20 (* 2 y))
            do (dotimes (x 56)
                 (when (< (mod (+ x (* 5 y) (floor f 4)) 12) 5)
                   (art-put c x y (if (< (abs (- x 38)) reach) #\= #\~)))))
      (art-text c 6 1 (if (evenp (floor f 6)) "v" "^"))
      (art-text c 11 0 (if (evenp (floor (+ f 3) 6)) "v" "^"))
      (art-drift c f 96 (if (< (mod f 24) 12) 2 3)
                 '("   |\\" "   |_\\" " \\_____/") :from 20)
      ;; The whale has the middle third of the loop.
      (cond ((<= 34 f 37) (art-text c 9 6 ".--."))
            ((<= 38 f 58) (art-sprite c 6 4 (if (evenp (floor f 3))
                                                '("     ':'" "   .-----.  __/" "  (_'______--'")
                                                '("    ' : '" "   .-----.  \\_" "  (_'______--'"))))
            ((<= 59 f 62) (art-sprite c 13 5 '("\\__/" " ||")))
            ((<= 63 f 66) (art-text c 13 6 "\\__/"))))))

;;; The last of the sun along the bottom of the page, and a boat going home under
;;; it.
(theme-look :tab-style "underline" :cursor-animation 120 :backdrop "glow"
            :backdrop-strength 35 :font "Geist Mono")
