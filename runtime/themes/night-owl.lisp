;;;; night-owl — the owl has seen your commit times
;;;;
;;;; Sarah Drasner's Night Owl.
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
;;;; Values are `sdras/night-owl-vscode-theme' (themes/Night Owl-color-theme.json).
;;;; `current-line' and `match' are its translucent line highlight and find match
;;;; composited onto the ground, since a face here is opaque.
;;;;
;;;; Not upstream's: `variable' is the body colour. Upstream's catch-all
;;;; `variable' scope is lime, but the identifiers it was tuned on (JavaScript's
;;;; `variable.other.readwrite') are near-white, and lime is already `code'.
;;;; `function' is upright: upstream italicises a definition's name and not a
;;;; call, and zemacs has one face for both, of which calls are the commoner.
;;;; The modeline pair is this port's (see above).

(in-package :zemacs)

(let (
      (bg      '(0.004 0.086 0.153))  ; #011627
      (deep    '(0.004 0.055 0.102))  ; #010e1a
      (line    '(0.027 0.141 0.208))  ; #072435  #28707d at 16%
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
      (pink    '(1.000 0.525 0.604))  ; #ff869a
      (heading '(0.510 0.694 1.000))  ; #82b1ff
      (amber   '(0.702 0.584 0.329))  ; #b39554
      (widget  '(0.008 0.075 0.125))  ; #021320
      (slate   '(0.373 0.494 0.592))  ; #5f7e97
      (caret   '(0.502 0.643 0.761))  ; #80a4c2
      (violet  '(0.494 0.341 0.761))  ; #7e57c2
      (found   '(0.180 0.278 0.361))  ; #2e475c  #5f7e97 at 47%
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
  (set-face "heading-1"            heading :bold t)       ; #82b1ff
  (set-face "heading-2"            purple :bold t)        ; #c792ea
  (set-face "heading-3"            lime :bold t)          ; #c5e478
  (set-face "bold"                 fg :bold t)            ; #d6deeb
  (set-face "italic"               fg :italic t)          ; #d6deeb
  (set-face "link"                 pink)                  ; #ff869a
  (set-face "code"                 lime)                  ; #c5e478
  (set-face "markup"               comment)               ; #637777
  (set-face "modeline"             bar)                   ; #0b2942
  (set-face "modeline-inactive"    deep)                  ; #010e1a
  (set-face "modeline-text"        fg)                    ; #d6deeb

  ;; The UI 12, which a theme may leave out and this one does not.
  (set-face "region"               border)                ; #1d3b53
  (set-face "cursor"               caret)                 ; #80a4c2
  (set-face "current-line"         line)                  ; #072435
  (set-face "line-number"          gutter)                ; #4b6479
  (set-face "line-number-current"  bright)                ; #c5e4fd
  (set-face "divider"              border)                ; #1d3b53
  (set-face "error"                red)                   ; #ef5350
  (set-face "warning"              amber)                 ; #b39554
  (set-face "match"                found)                 ; #2e475c
  (set-face "popup"                widget)                ; #021320
  (set-face "popup-border"         slate)                 ; #5f7e97
  (set-face "accent"               violet)                ; #7e57c2
  )

;;; An owl reading the log. It blinks, it looks all the way round, and it says
;;; nothing about the timestamps.
(theme-art (:ms 130 :colors (("/\\|_" "function") ("O" "heading-3") ("-" "heading-3") ("()" "type") ("V" "number") ("u" "string")
                             ("=" "comment") ("*.+" "comment") ("0123456789:" "constant") ("abcdefghijklmnopqrstvwxyz" "default")))
  (let ((log '("02:58 fix" "03:07 fix the fix" "03:12 wip" "03:31 revert fix" "03:33 it was a typo" "04:10 last one" "04:26 last one")))
    (art-frames 84
      (lambda (c f)
        (art-stars c f 84 16 ". .+*" :seed 3 :bottom 6)
        ;; The log, a line every twelve frames.
        (dotimes (i 6)
          (art-sprite c 34 i (list (nth (mod (+ i (floor f 12)) 7) log))))
        ;; The head goes round once: the face slides off one side and on at the other.
        (let* ((turn (cond ((< f 40) 0) ((< f 60) (- f 40)) (t 0)))
               (off (cond ((< turn 5) (- turn)) ((< turn 14) nil) ((< turn 19) (- 19 turn)) (t 0)))
               (off (if (<= 20 f 32) 2 off))
               (lid (member f '(8 9 26 27 66 67 70 71)))
               (face (make-string 11 :initial-element #\Space)) (beak (make-string 11 :initial-element #\Space)))
          (when off
            (loop for ch across (if lid "(-) (-)" "(O) (O)") for i from (+ 2 off) do (when (< -1 i 11) (setf (char face i) ch)))
            (when (< -1 (+ 5 off) 11) (setf (char beak (+ 5 off)) #\V)))
          (art-sprite c 10 0 (list "  /\\_______/\\" " /           \\" (format nil "|~a|" face) (format nil " |~a|" beak)))
          (art-sprite c 10 2 (list (format nil " |~a|" face) (format nil " |~a|" beak) " |\\ u u u u /|" " | u u u u u |" "  \\_u_u_u_u_/"))
          (art-text c 4 7 "===========||=||=====================")
          (art-put c 10 2 #\Space))))))
