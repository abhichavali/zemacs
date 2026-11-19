;;;; night-owl — Sarah Drasner's Night Owl
;;;;
;;;; Built for reading late: a deep navy ground with the contrast kept high and the
;;;; blue light kept down. Italic purple keywords, blue functions, sand strings and
;;;; a coral for numbers.
;;;;
;;;; Load it from your init.lisp, or pick it with `M-x theme' / `SPC t t':
;;;;
;;;;   (load-theme "night-owl")
;;;;
;;;; Every face zemacs has is set below, so nothing survives from whatever was
;;;; loaded before. The modeline pair is chosen for a *flat* bar — one surface
;;;; step off the ground for the focused window, and a quieter one for the rest —
;;;; rather than for the bevelled strip the older ports were tuned against.
;;;;
;;;; Not upstream's: `match' is Night Owl's translucent find-match composited onto
;;;; the ground, and `current-line' is a step lighter than the ground where upstream
;;;; goes darker — zemacs draws the selection over it, and a darker band under a
;;;; lighter selection reads as a hole.

(in-package :zemacs)

(let (
      (bg      '(0.004 0.086 0.153))  ; #011627
      (deep    '(0.004 0.055 0.102))  ; #010e1a
      (line    '(0.027 0.118 0.192))  ; #071e31
      (bar     '(0.043 0.161 0.259))  ; #0b2942
      (border  '(0.114 0.231 0.325))  ; #1d3b53
      (fg      '(0.839 0.871 0.922))  ; #d6deeb
      (gutter  '(0.294 0.392 0.475))  ; #4b6479
      (bright  '(0.773 0.894 0.992))  ; #c5e4fd
      (comment '(0.388 0.467 0.467))  ; #637777
      (purple  '(0.780 0.573 0.918))  ; #c792ea
      (blue    '(0.510 0.667 1.000))  ; #82aaff
      (sand    '(0.925 0.769 0.553))  ; #ecc48d
      (peach   '(1.000 0.796 0.545))  ; #ffcb8b
      (coral   '(0.969 0.549 0.424))  ; #f78c6c
      (teal    '(0.498 0.859 0.792))  ; #7fdbca
      (lime    '(0.773 0.894 0.471))  ; #c5e478
      (red     '(0.937 0.325 0.314))  ; #ef5350
      (caret   '(0.502 0.643 0.761))  ; #80a4c2
      (violet  '(0.494 0.341 0.761))  ; #7e57c2
      (found   '(0.176 0.278 0.361))  ; #2d475c
      )

  (apply #'set-background bg)
  (apply #'set-foreground fg)

  ;; All 22 text faces. Anything skipped keeps the last theme's colour and weight.
  (set-face "default"              fg)                    ; #d6deeb
  (set-face "keyword"              purple :italic t)      ; #c792ea
  (set-face "function"             blue)                  ; #82aaff
  (set-face "type"                 peach)                 ; #ffcb8b
  (set-face "string"               sand)                  ; #ecc48d
  (set-face "number"               coral)                 ; #f78c6c
  (set-face "comment"              comment :italic t)     ; #637777
  (set-face "constant"             teal)                  ; #7fdbca
  (set-face "variable"             fg)                    ; #d6deeb
  (set-face "operator"             purple)                ; #c792ea
  (set-face "punctuation"          fg)                    ; #d6deeb
  (set-face "heading-1"            blue :bold t)          ; #82aaff
  (set-face "heading-2"            purple :bold t)        ; #c792ea
  (set-face "heading-3"            lime :bold t)          ; #c5e478
  (set-face "bold"                 fg :bold t)            ; #d6deeb
  (set-face "italic"               fg :italic t)          ; #d6deeb
  (set-face "link"                 teal)                  ; #7fdbca
  (set-face "code"                 lime)                  ; #c5e478
  (set-face "markup"               comment)               ; #637777
  (set-face "modeline"             bar)                   ; #0b2942
  (set-face "modeline-inactive"    deep)                  ; #010e1a
  (set-face "modeline-text"        fg)                    ; #d6deeb

  ;; The UI 12, which a theme may leave out and this one does not.
  (set-face "region"               border)                ; #1d3b53
  (set-face "cursor"               caret)                 ; #80a4c2
  (set-face "current-line"         line)                  ; #071e31
  (set-face "line-number"          gutter)                ; #4b6479
  (set-face "line-number-current"  bright)                ; #c5e4fd
  (set-face "divider"              border)                ; #1d3b53
  (set-face "error"                red)                   ; #ef5350
  (set-face "warning"              peach)                 ; #ffcb8b
  (set-face "match"                found)                 ; #2d475c
  (set-face "popup"                deep)                  ; #010e1a
  (set-face "popup-border"         border)                ; #1d3b53
  (set-face "accent"               violet)                ; #7e57c2
  )
