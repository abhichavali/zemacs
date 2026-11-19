;;;; github-dark — GitHub's dark default, from the Primer palette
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
;;;; Not Primer's own: `match' and `region' are Primer's translucent search and
;;;; selection fills composited onto the canvas, since a face here is opaque.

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
      (accent    '(0.345 0.651 1.000))  ; #58a6ff
      (danger    '(0.973 0.318 0.286))  ; #f85149
      (attention '(0.824 0.600 0.133))  ; #d29922
      (selection '(0.118 0.259 0.451))  ; #1e4273
      (found     '(0.412 0.361 0.204))  ; #695c34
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
  (set-face "punctuation"          fg2)                   ; #c9d1d9
  (set-face "heading-1"            blue :bold t)          ; #79c0ff
  (set-face "heading-2"            purple :bold t)        ; #d2a8ff
  (set-face "heading-3"            green :bold t)         ; #7ee787
  (set-face "bold"                 fg :bold t)            ; #e6edf3
  (set-face "italic"               fg :italic t)          ; #e6edf3
  (set-face "link"                 accent)                ; #58a6ff
  (set-face "code"                 pale)                  ; #a5d6ff
  (set-face "markup"               faint)                 ; #6e7681
  (set-face "modeline"             subtle)                ; #161b22
  (set-face "modeline-inactive"    inset)                 ; #010409
  (set-face "modeline-text"        fg2)                   ; #c9d1d9

  ;; The UI 12, which a theme may leave out and this one does not.
  (set-face "region"               selection)             ; #1e4273
  (set-face "cursor"               accent)                ; #58a6ff
  (set-face "current-line"         subtle)                ; #161b22
  (set-face "line-number"          faint)                 ; #6e7681
  (set-face "line-number-current"  fg)                    ; #e6edf3
  (set-face "divider"              border)                ; #30363d
  (set-face "error"                danger)                ; #f85149
  (set-face "warning"              attention)             ; #d29922
  (set-face "match"                found)                 ; #695c34
  (set-face "popup"                subtle)                ; #161b22
  (set-face "popup-border"         border)                ; #30363d
  (set-face "accent"               accent)                ; #58a6ff
  )
