;;;; github-dark — something keeps eating my streak
;;;;
;;;; GitHub's dark default, from the Primer palette.
;;;;
;;;; The colours github.com paints code with: red keywords, purple functions, blue
;;;; constants, pale-blue strings and orange types on the #0d1117 canvas. Comments
;;;; are upright, as upstream has them.
;;;;
;;;; Load it from your init.lisp, or pick it with `M-x theme' / `SPC t t':
;;;;
;;;;   (load-theme "github-dark")
;;;;
;;;; Every face zemacs has is set below, so nothing survives from whatever was
;;;; loaded before. The modeline pair is chosen for a *flat* bar — one surface
;;;; step off the ground for the focused window, and a quieter one for the rest —
;;;; rather than for the bevelled strip the older ports were tuned against.
;;;;
;;;; Values are `primer/github-vscode-theme' (src/theme.js) over the
;;;; `@primer/primitives' 7.10 dark scale it pins, with that theme's own
;;;; overrides: body text #e6edf3 and accent #2f81f7. `match' and `region' are
;;;; translucent fills composited onto the canvas, since a face here is opaque:
;;;; `match' is the theme's find highlight (yellow-1 at 50%), `region' is
;;;; Primer's `codemirror.selectionBg' (blue-4 at 40%), the selection github.com's
;;;; own editor draws, chosen over the VS Code theme's fainter accent at 20%.
;;;; Not upstream's: one heading colour (blue-2) becomes three, the extra two
;;;; from the same scale, and the modeline pair (see above).

(in-package :zemacs)

(let (
      (canvas    '(0.051 0.067 0.090))  ; #0d1117
      (inset     '(0.004 0.016 0.035))  ; #010409
      (subtle    '(0.086 0.106 0.133))  ; #161b22
      (border    '(0.188 0.212 0.239))  ; #30363d
      (fg        '(0.902 0.929 0.953))  ; #e6edf3
      (fg2       '(0.788 0.820 0.851))  ; #c9d1d9
      (muted     '(0.545 0.580 0.620))  ; #8b949e
      (faint     '(0.431 0.463 0.506))  ; #6e7681
      (red       '(1.000 0.482 0.447))  ; #ff7b72
      (purple    '(0.824 0.659 1.000))  ; #d2a8ff
      (orange    '(1.000 0.651 0.341))  ; #ffa657
      (blue      '(0.475 0.753 1.000))  ; #79c0ff
      (pale      '(0.647 0.839 1.000))  ; #a5d6ff
      (green     '(0.494 0.906 0.529))  ; #7ee787
      (accent    '(0.184 0.506 0.969))  ; #2f81f7
      (danger    '(0.973 0.318 0.286))  ; #f85149
      (attention '(0.824 0.600 0.133))  ; #d29922
      (selection '(0.118 0.259 0.451))  ; #1e4273  #388bfd at 40%
      (found     '(0.502 0.431 0.235))  ; #806e3c  #f2cc60 at 50%
      )

  (apply #'set-background canvas)
  (apply #'set-foreground fg)

  ;; All 22 text faces. Anything skipped keeps the last theme's colour and weight.
  (set-face "default"              fg)                    ; #e6edf3
  (set-face "keyword"              red)                   ; #ff7b72
  (set-face "function"             purple)                ; #d2a8ff
  (set-face "type"                 orange)                ; #ffa657
  (set-face "string"               pale)                  ; #a5d6ff
  (set-face "number"               blue)                  ; #79c0ff
  (set-face "comment"              muted)                 ; #8b949e
  (set-face "constant"             blue)                  ; #79c0ff
  (set-face "variable"             fg)                    ; #e6edf3
  (set-face "operator"             red)                   ; #ff7b72
  (set-face "punctuation"          fg)                    ; #e6edf3
  (set-face "heading-1"            blue :bold t)          ; #79c0ff
  (set-face "heading-2"            purple :bold t)        ; #d2a8ff
  (set-face "heading-3"            green :bold t)         ; #7ee787
  (set-face "bold"                 fg :bold t)            ; #e6edf3
  (set-face "italic"               fg :italic t)          ; #e6edf3
  (set-face "link"                 accent)                ; #2f81f7
  (set-face "code"                 blue)                  ; #79c0ff
  (set-face "markup"               faint)                 ; #6e7681
  (set-face "modeline"             subtle)                ; #161b22
  (set-face "modeline-inactive"    inset)                 ; #010409
  (set-face "modeline-text"        fg2)                   ; #c9d1d9

  ;; The UI 12, which a theme may leave out and this one does not.
  (set-face "region"               selection)             ; #1e4273
  (set-face "cursor"               accent)                ; #2f81f7
  (set-face "current-line"         subtle)                ; #161b22
  (set-face "line-number"          faint)                 ; #6e7681
  (set-face "line-number-current"  fg)                    ; #e6edf3
  (set-face "divider"              border)                ; #30363d
  (set-face "error"                danger)                ; #f85149
  (set-face "warning"              attention)             ; #d29922
  (set-face "match"                found)                 ; #806e3c
  (set-face "popup"                subtle)                ; #161b22
  (set-face "popup-border"         border)                ; #30363d
  (set-face "accent"               accent)                ; #2f81f7
  )

;;; A year of green squares, and the snake that lives in it. What it eats grows
;;; back before it comes round again.
(theme-art (:ms 100 :colors (("." "markup") ("-" "comment") ("+#" "heading-3") ("@" "keyword") ("O" "type") ("o" "function")))
  ;; One lap is 192 steps, two a frame: down a row, back the next, and a rest
  ;; off the edge. A cell is a level busier every 26 steps after being eaten.
  (let ((path (make-array 192 :initial-element nil))
        (year (art-still (lambda (c f)
                                     (loop for (name row) in '(("Mon" 1) ("Wed" 3) ("Fri" 5)) do (art-text c 0 (+ f row) name))
                                     (art-text c 5 7 "quiet . - + # busy")))))
    (flet ((grow (k since)
             (let ((cell (aref path (mod k 192))))
               (when cell
                 (art-put year (first cell) (second cell) (char ".-+#" (min (third cell) (floor since 26))))))))
      (dotimes (k 175)
        (multiple-value-bind (row col) (floor k 25)
          (setf (aref path k) (list (+ 5 (* 2 (if (evenp row) col (- 24 col)))) row
                                    (floor (sqrt (* 15.9 (art-rand k 3)))))))
        (grow k (mod (- k) 192)))
      (art-frames 96
        (lambda (c f)
          (dolist (since '(0 26 52 78))
            (grow (- (* 2 f) since) since) (grow (- (* 2 f) since 1) since))
          (replace c year)
          (loop for i from 11 downto 0
                for at = (aref path (mod (- (* 2 f) i) 192))
                when at do (art-put c (first at) (second at) (cond ((= i 0) #\@) ((< i 8) #\O) (t #\o)))))))))
