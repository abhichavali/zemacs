;;;; flexoki-dark — hot off the press, mind the ink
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
;;;;   (load-theme "flexoki-dark")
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
      (bg      '(0.063 0.059 0.059))  ; #100f0f
      (bg2     '(0.110 0.106 0.102))  ; #1c1b1a
      (ui      '(0.157 0.153 0.149))  ; #282726
      (ui2     '(0.204 0.200 0.192))  ; #343331
      (ui3     '(0.251 0.243 0.235))  ; #403e3c
      (tx3     '(0.341 0.337 0.325))  ; #575653
      (tx2     '(0.529 0.522 0.502))  ; #878580
      (tx      '(0.808 0.804 0.765))  ; #cecdc3
      (red     '(0.820 0.302 0.255))  ; #d14d41
      (orange  '(0.855 0.439 0.173))  ; #da702c
      (yellow  '(0.816 0.635 0.082))  ; #d0a215
      (green   '(0.529 0.604 0.224))  ; #879a39
      (cyan    '(0.227 0.663 0.624))  ; #3aa99f
      (blue    '(0.263 0.522 0.745))  ; #4385be
      (purple  '(0.545 0.494 0.784))  ; #8b7ec8
      )

  (apply #'set-background bg)
  (apply #'set-foreground tx)

  ;; All 22 text faces. Anything skipped keeps the last theme's colour and weight.
  (set-face "default"              tx)                    ; #cecdc3
  (set-face "keyword"              green)                 ; #879a39
  (set-face "function"             orange)                ; #da702c
  (set-face "type"                 yellow)                ; #d0a215
  (set-face "string"               cyan)                  ; #3aa99f
  (set-face "number"               purple)                ; #8b7ec8
  (set-face "comment"              tx2)                   ; #878580
  (set-face "constant"             yellow)                ; #d0a215
  (set-face "variable"             tx)                    ; #cecdc3
  (set-face "operator"             tx2)                   ; #878580
  (set-face "punctuation"          tx2)                   ; #878580
  (set-face "heading-1"            orange :bold t)        ; #da702c
  (set-face "heading-2"            yellow :bold t)        ; #d0a215
  (set-face "heading-3"            green :bold t)         ; #879a39
  (set-face "bold"                 tx :bold t)            ; #cecdc3
  (set-face "italic"               tx :italic t)          ; #cecdc3
  (set-face "link"                 blue)                  ; #4385be
  (set-face "code"                 cyan)                  ; #3aa99f
  (set-face "markup"               tx3)                   ; #575653
  (set-face "modeline"             ui)                    ; #282726
  (set-face "modeline-inactive"    bg2)                   ; #1c1b1a
  (set-face "modeline-text"        tx)                    ; #cecdc3

  ;; The UI 12, which a theme may leave out and this one does not.
  (set-face "region"               ui2)                   ; #343331
  (set-face "cursor"               tx)                    ; #cecdc3
  (set-face "current-line"         bg2)                   ; #1c1b1a
  (set-face "line-number"          tx3)                   ; #575653
  (set-face "line-number-current"  tx)                    ; #cecdc3
  (set-face "divider"              ui2)                   ; #343331
  (set-face "error"                red)                   ; #d14d41
  (set-face "warning"              orange)                ; #da702c
  (set-face "match"                ui3)                   ; #403e3c
  (set-face "popup"                bg2)                   ; #1c1b1a
  (set-face "popup-border"         ui3)                   ; #403e3c
  (set-face "accent"               cyan)                  ; #3aa99f
  )

;;; A web press. The paper comes in blank off the reel; the first pair of
;;; rollers prints the vowels, the second the consonants, and it reads.
(theme-art (:ms 110 :colors (("aeiou" "function") ("bcdfghjklmnpqrstvwxyz," "string") ("=" "markup") ("()/\\|-'." "comment")
                             ("@" "type") ("[]" "number")))
  (let ((text "stet, said the ink, and the paper let it be.    ")) ; 48 characters, one a frame
    (art-frames 48
      (lambda (c f)
        (flet ((roller (x y k ink)
                 (art-sprite c x y (list " .---." (format nil "( ~a~a~a )" ink (char "|/-\\" (mod k 4)) ink) " '---'"))))
          ;; The reel, unwinding.
          (art-sprite c 1 1 '("  .---." " /     \\" "|       |" "|" " \\     /" "  '---'"))
          (loop for ch across "@---" for quarter from 0
                do (art-put c (+ 5.5 (* 2.3 (art-wave f 24 :offset (/ (1+ quarter) 4)))) (+ 4 (* 1.2 (art-wave f 24 :offset (/ quarter 4)))) ch))
          ;; The paper.
          (loop for x from 9 below 56
                for ch = (char text (mod (- x f 1) 48))
                for vowel = (find ch "aeiou")
                do (art-put c x 4 (if (or (< x 21) (and (< x 38) (not vowel)) (find ch " .")) #\= ch)))
          (roller 17 1 f #\o) (roller 17 5 (- f) #\o) (roller 34 1 f #\n) (roller 34 5 (- f) #\n)
          (art-text c 18 0 "[ooo]") (art-text c 35 0 "[nnn]"))))))

;;; A proof straight off the press: ink, a margin to correct it in, a book face for
;;; the pages.
(theme-look :density "roomy" :page-margin 24 :tab-style "underline" :backdrop "paper"
            :backdrop-strength 15 :font "IBM Plex Mono"
            :prose-font "/System/Library/Fonts/Palatino.ttc")
