;;;; one-dark — Atom's One Dark
;;;;
;;;; The palette every editor since has shipped a port of: purple keywords, blue
;;;; functions, yellow types, green strings and orange constants on #282c34.
;;;;
;;;; Load it from your init.lisp, or pick it with `M-x theme' / `SPC t t':
;;;;
;;;;   (load-theme "one-dark")
;;;;
;;;; Every face zemacs has is set below, so nothing survives from whatever was
;;;; loaded before. The modeline pair is chosen for a *flat* bar — one surface
;;;; step off the ground for the focused window, and a quieter one for the rest —
;;;; rather than for the bevelled strip the older ports were tuned against.
;;;;
;;;; One mapping is not Atom's: `variable' is the body colour, where upstream paints
;;;; variables red. zemacs also spends that face on every plain identifier, and a
;;;; page that is mostly red has no red left for the things that are wrong.

(in-package :zemacs)

(let (
      (bg      '(0.157 0.173 0.204))  ; #282c34
      (dark    '(0.129 0.145 0.169))  ; #21252b
      (raised  '(0.173 0.192 0.227))  ; #2c313a
      (sel     '(0.243 0.267 0.318))  ; #3e4451
      (gutter  '(0.294 0.322 0.388))  ; #4b5263
      (comment '(0.361 0.388 0.439))  ; #5c6370
      (fg      '(0.671 0.698 0.749))  ; #abb2bf
      (purple  '(0.776 0.471 0.867))  ; #c678dd
      (blue    '(0.380 0.686 0.937))  ; #61afef
      (yellow  '(0.898 0.753 0.482))  ; #e5c07b
      (green   '(0.596 0.765 0.475))  ; #98c379
      (orange  '(0.820 0.604 0.400))  ; #d19a66
      (red     '(0.878 0.424 0.459))  ; #e06c75
      (cyan    '(0.337 0.714 0.761))  ; #56b6c2
      (caret   '(0.322 0.545 1.000))  ; #528bff
      (found   '(0.192 0.263 0.396))  ; #314365
      )

  (apply #'set-background bg)
  (apply #'set-foreground fg)

  ;; All 22 text faces. Anything skipped keeps the last theme's colour and weight.
  (set-face "default"              fg)                    ; #abb2bf
  (set-face "keyword"              purple)                ; #c678dd
  (set-face "function"             blue)                  ; #61afef
  (set-face "type"                 yellow)                ; #e5c07b
  (set-face "string"               green)                 ; #98c379
  (set-face "number"               orange)                ; #d19a66
  (set-face "comment"              comment :italic t)     ; #5c6370
  (set-face "constant"             orange)                ; #d19a66
  (set-face "variable"             fg)                    ; #abb2bf
  (set-face "operator"             cyan)                  ; #56b6c2
  (set-face "punctuation"          fg)                    ; #abb2bf
  (set-face "heading-1"            red :bold t)           ; #e06c75
  (set-face "heading-2"            orange :bold t)        ; #d19a66
  (set-face "heading-3"            yellow :bold t)        ; #e5c07b
  (set-face "bold"                 fg :bold t)            ; #abb2bf
  (set-face "italic"               fg :italic t)          ; #abb2bf
  (set-face "link"                 blue)                  ; #61afef
  (set-face "code"                 green)                 ; #98c379
  (set-face "markup"               comment)               ; #5c6370
  (set-face "modeline"             raised)                ; #2c313a
  (set-face "modeline-inactive"    dark)                  ; #21252b
  (set-face "modeline-text"        fg)                    ; #abb2bf

  ;; The UI 12, which a theme may leave out and this one does not.
  (set-face "region"               sel)                   ; #3e4451
  (set-face "cursor"               caret)                 ; #528bff
  (set-face "current-line"         raised)                ; #2c313a
  (set-face "line-number"          gutter)                ; #4b5263
  (set-face "line-number-current"  fg)                    ; #abb2bf
  (set-face "divider"              sel)                   ; #3e4451
  (set-face "error"                red)                   ; #e06c75
  (set-face "warning"              yellow)                ; #e5c07b
  (set-face "match"                found)                 ; #314365
  (set-face "popup"                dark)                  ; #21252b
  (set-face "popup-border"         sel)                   ; #3e4451
  (set-face "accent"               blue)                  ; #61afef
  )
