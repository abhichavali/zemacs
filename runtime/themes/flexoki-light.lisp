;;;; flexoki-light — practise your loops, then blot
;;;;
;;;; Steph Ango's Flexoki: an inky palette built to feel like print, with accents
;;;; that keep their relationships across the light and dark variants. The syntax
;;;; assignments are the ones stephango.com/flexoki gives — green keywords, orange
;;;; functions, cyan strings, purple numbers, yellow constants — and, where it is
;;;; silent, the ones in kepano's own VS Code port (`kepano/flexoki', vscode/):
;;;; types yellow, links blue, inline code cyan, comments upright.
;;;;
;;;; Load it from your init.lisp, or pick it with `M-x theme' / `SPC t t':
;;;;
;;;;   (load-theme "flexoki-light")
;;;;
;;;; Every face zemacs has is set below, so nothing survives from whatever was
;;;; loaded before. The modeline pair is chosen for a *flat* bar — one surface
;;;; step off the ground for the focused window, and a quieter one for the rest —
;;;; rather than for the bevelled strip the older ports were tuned against.
;;;;
;;;; Two mappings are not the guide's, and both are the VS Code port's.
;;;; `comment' is tx-2 rather than tx-3: the guide puts comments at its faintest
;;;; text step, which is a contrast ratio under 3 and this codebase is half
;;;; comments. `variable' is the body colour rather than blue, for the reason
;;;; `one-dark.lisp' gives.

(in-package :zemacs)

(let (
      (bg      '(1.000 0.988 0.941))  ; #fffcf0
      (bg2     '(0.949 0.941 0.898))  ; #f2f0e5
      (ui      '(0.902 0.894 0.851))  ; #e6e4d9
      (ui2     '(0.855 0.847 0.808))  ; #dad8ce
      (ui3     '(0.808 0.804 0.765))  ; #cecdc3
      (tx3     '(0.718 0.710 0.675))  ; #b7b5ac
      (tx2     '(0.435 0.431 0.412))  ; #6f6e69
      (tx      '(0.063 0.059 0.059))  ; #100f0f
      (red     '(0.686 0.188 0.161))  ; #af3029
      (orange  '(0.737 0.322 0.082))  ; #bc5215
      (yellow  '(0.678 0.514 0.004))  ; #ad8301
      (green   '(0.400 0.502 0.043))  ; #66800b
      (cyan    '(0.141 0.514 0.482))  ; #24837b
      (blue    '(0.125 0.369 0.651))  ; #205ea6
      (purple  '(0.369 0.251 0.616))  ; #5e409d
      )

  (apply #'set-background bg)
  (apply #'set-foreground tx)

  ;; All 22 text faces. Anything skipped keeps the last theme's colour and weight.
  (set-face "default"              tx)                    ; #100f0f
  (set-face "keyword"              green)                 ; #66800b
  (set-face "function"             orange)                ; #bc5215
  (set-face "type"                 yellow)                ; #ad8301
  (set-face "string"               cyan)                  ; #24837b
  (set-face "number"               purple)                ; #5e409d
  (set-face "comment"              tx2)                   ; #6f6e69
  (set-face "constant"             yellow)                ; #ad8301
  (set-face "variable"             tx)                    ; #100f0f
  (set-face "operator"             tx2)                   ; #6f6e69
  (set-face "punctuation"          tx2)                   ; #6f6e69
  (set-face "heading-1"            orange :bold t)        ; #bc5215
  (set-face "heading-2"            yellow :bold t)        ; #ad8301
  (set-face "heading-3"            green :bold t)         ; #66800b
  (set-face "bold"                 tx :bold t)            ; #100f0f
  (set-face "italic"               tx :italic t)          ; #100f0f
  (set-face "link"                 blue)                  ; #205ea6
  (set-face "code"                 cyan)                  ; #24837b
  (set-face "markup"               tx3)                   ; #b7b5ac
  (set-face "modeline"             ui)                    ; #e6e4d9
  (set-face "modeline-inactive"    bg2)                   ; #f2f0e5
  (set-face "modeline-text"        tx)                    ; #100f0f

  ;; The UI 12, which a theme may leave out and this one does not.
  (set-face "region"               ui2)                   ; #dad8ce
  (set-face "cursor"               tx)                    ; #100f0f
  (set-face "current-line"         bg2)                   ; #f2f0e5
  (set-face "line-number"          tx3)                   ; #b7b5ac
  (set-face "line-number-current"  tx)                    ; #100f0f
  (set-face "divider"              ui2)                   ; #dad8ce
  (set-face "error"                red)                   ; #af3029
  (set-face "warning"              orange)                ; #bc5215
  (set-face "match"                ui3)                   ; #cecdc3
  (set-face "popup"                bg2)                   ; #f2f0e5
  (set-face "popup-border"         ui3)                   ; #cecdc3
  (set-face "accent"               cyan)                  ; #24837b
  )

;;; A pen doing its handwriting drills. It writes a line, the page moves up
;;; one, and it writes the same line again, blot included.
(theme-art (:ms 100 :colors (("()X" "link") ("/\\_@" "default") ("-" "number") ("." "markup") ("#" "function") ("V" "keyword") ("|" "error")))
  (let ((ink '("   _           " "  ( )          " "   X    _   _  " "--/ \\--/ \\-/ \\-")))
    (flet ((line (c y upto)
             (loop for row in ink for r from y
                   do (dotimes (x upto)
                        (let ((ch (char row (mod x 15))))
                          (unless (char= ch #\Space) (art-put c (+ 7 x) r ch)))))
             (when (= upto 45) (art-put c 53 (+ y 3) #\@))))
      (let ((page (art-stills 5 (lambda (c up)  ; the page on its way up, a row at a time
                                  (dotimes (y 8) (art-put c 4 y #\|))
                                  (line c (- up) 45) (line c (- 4 up) 45)))))
        (art-frames 96
          (lambda (c f)
            (replace c (elt page (min 4 (floor f 2))))
            (when (> f 8)
              (let ((pen (min 45 (floor (* (- f 9) 45) 80))))
                (loop for x from (+ 8 pen) below 52 by 2 do (art-put c x 7 #\.))
                (line c 4 pen)
                ;; The nib is wherever the ink of this column is highest.
                (let ((tip (or (position-if (lambda (row) (char/= #\Space (char row (mod pen 15)))) ink) 3)))
                  (art-sprite c (+ 7 pen) (+ 1 tip) '("   ##" "  ##" " ##" "V")))))))))))

;;; The same sheet and a pen: the cursor is its nib, and it moves like handwriting.
(theme-look :density "roomy" :page-margin 24 :tab-style "underline" :cursor-style "bar"
            :cursor-animation 110 :backdrop "paper" :backdrop-strength 30
            :font "IBM Plex Mono" :prose-font "/System/Library/Fonts/Palatino.ttc")
