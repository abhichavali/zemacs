;;;; catppuccin-macchiato — your cup was like that when i got here
;;;;
;;;; The second-darkest Catppuccin flavour.
;;;;
;;;; Mocha's assignments on Macchiato's palette: the style guide is the same for all
;;;; four flavours, so `catppuccin-mocha.lisp' is where the reasoning for each
;;;; mapping is written down and this file only changes the numbers. Macchiato's
;;;; ground is a shade lighter and bluer, which is the whole reason to pick it.
;;;;
;;;; Load it from your init.lisp, or pick it with `M-x theme' / `SPC t t':
;;;;
;;;;   (load-theme "catppuccin-macchiato")
;;;;
;;;; Every face zemacs has is set below, so nothing survives from whatever was
;;;; loaded before. The modeline pair is chosen for a *flat* bar — one surface
;;;; step off the ground for the focused window, and a quieter one for the rest —
;;;; rather than for the bevelled strip the older ports were tuned against.
;;;;
;;;; Where it differs from the Mocha port: the modeline takes Surface 0 and Mantle
;;;; instead of Surface 1 and Surface 0, one step closer to the ground each, and
;;;; `modeline-text' is regular weight, since a flat bar already reads as chrome.
;;;; The values are `catppuccin/palette' (palette.json), Macchiato.

(in-package :zemacs)

(let (
      (base      '(0.141 0.153 0.227))  ; #24273a
      (mantle    '(0.118 0.125 0.188))  ; #1e2030
      (surface2  '(0.357 0.376 0.471))  ; #5b6078
      (surface1  '(0.286 0.302 0.392))  ; #494d64
      (surface0  '(0.212 0.227 0.310))  ; #363a4f
      (text      '(0.792 0.827 0.961))  ; #cad3f5
      (overlay2  '(0.576 0.604 0.718))  ; #939ab7
      (overlay1  '(0.502 0.529 0.635))  ; #8087a2
      (overlay0  '(0.431 0.451 0.553))  ; #6e738d
      (rosewater '(0.957 0.859 0.839))  ; #f4dbd6
      (mauve     '(0.776 0.627 0.965))  ; #c6a0f6
      (red       '(0.929 0.529 0.588))  ; #ed8796
      (peach     '(0.961 0.663 0.498))  ; #f5a97f
      (yellow    '(0.933 0.831 0.624))  ; #eed49f
      (green     '(0.651 0.855 0.584))  ; #a6da95
      (sky       '(0.569 0.843 0.890))  ; #91d7e3
      (blue      '(0.541 0.678 0.957))  ; #8aadf4
      (lavender  '(0.718 0.741 0.973))  ; #b7bdf8
      )

  (apply #'set-background base)
  (apply #'set-foreground text)

  ;; All 22 text faces. Anything skipped keeps the last theme's colour and weight.
  (set-face "default"              text)                  ; #cad3f5
  (set-face "keyword"              mauve)                 ; #c6a0f6
  (set-face "function"             blue)                  ; #8aadf4
  (set-face "type"                 yellow)                ; #eed49f
  (set-face "string"               green)                 ; #a6da95
  (set-face "number"               peach)                 ; #f5a97f
  (set-face "comment"              overlay2 :italic t)    ; #939ab7
  (set-face "constant"             peach)                 ; #f5a97f
  (set-face "variable"             text)                  ; #cad3f5
  (set-face "operator"             sky)                   ; #91d7e3
  (set-face "punctuation"          overlay2)              ; #939ab7
  (set-face "heading-1"            red :bold t)           ; #ed8796
  (set-face "heading-2"            peach :bold t)         ; #f5a97f
  (set-face "heading-3"            yellow :bold t)        ; #eed49f
  (set-face "bold"                 text :bold t)          ; #cad3f5
  (set-face "italic"               text :italic t)        ; #cad3f5
  (set-face "link"                 lavender)              ; #b7bdf8
  (set-face "code"                 green)                 ; #a6da95
  (set-face "markup"               overlay1)              ; #8087a2
  (set-face "modeline"             surface0)              ; #363a4f
  (set-face "modeline-inactive"    mantle)                ; #1e2030
  (set-face "modeline-text"        text)                  ; #cad3f5

  ;; The UI 12, which a theme may leave out and this one does not.
  (set-face "region"               surface1)              ; #494d64
  (set-face "cursor"               rosewater)             ; #f4dbd6
  (set-face "current-line"         surface0)              ; #363a4f
  (set-face "line-number"          overlay1)              ; #8087a2
  (set-face "line-number-current"  lavender)              ; #b7bdf8
  (set-face "divider"              overlay0)              ; #6e738d
  (set-face "error"                red)                   ; #ed8796
  (set-face "warning"              yellow)                ; #eed49f
  (set-face "match"                surface2)              ; #5b6078
  (set-face "popup"                mantle)                ; #1e2030
  (set-face "popup-border"         overlay0)              ; #6e738d
  (set-face "accent"               mauve)                 ; #c6a0f6
  )

;;; The cat from the latte file, a coffee, and the edge of a table. A new cup
;;; comes down from above each time, because hope does.
(theme-art (:ms 110 :colors (("()/\\_|<>" "default") ("[]#" "keyword") ("=" "number") ("o^-O" "function")
                             ("w" "heading-1") ("~" "operator") ("*'," "type") (":" "markup")))
  (art-frames 64
    (lambda (c f)
      (let* ((edge 34)
             ;; Where the cup is: on the table, three taps to the right, gone.
             (tap (cond ((< f 14) 0) ((< f 20) 1) ((< f 26) 2) ((< f 32) 3) (t 4)))
             (paw (or (<= 12 f 15) (<= 18 f 21) (<= 24 f 27) (<= 30 f 33)))
             (x (+ 22 (* 3 tap)))
             (eyes (cond ((<= 14 f 17) "o o") ((< f 34) (if (evenp (floor f 6)) "o o" "O O"))
                         ((< f 40) "O O") ((< f 54) "^ ^") (t "- -"))))
        (art-stars c f 64 14 ".  ' " :seed 4 :top 0 :bottom 3)
        (art-sprite c 6 1 (list "  /\\_/\\" (format nil " ( ~a )" eyes) "  > w <" "  /   \\" " (     )" " (_(_)_)"))
        (art-sprite c 2 5 (art-step f 64 '(("(~" " \\_") (" _)" "(__") ("(~" " \\_") ("__" " \\_"))))
        (when paw (art-text c 12 4 (format nil "\\~v,,,'_@a" (- x 13) "O")))
        (cond ((< f 34)
               (let ((drop (min 0 (- (* 2 f) 5))))
                 (when (< f 3) (art-put c (+ x 3) (+ 3 drop -1) #\:))
                 (art-sprite c x (+ 4 drop) '("=====" "[###])" "[___]"))
                 (when (< 4 f 30) (art-put c (+ x 1 (mod (floor f 3) 3)) 3 #\~))))
              ((< f 40)                 ; over it goes
               (art-sprite c (+ 36 (floor (- f 34) 2)) (+ 2 (- f 34)) (art-step (- f 34) 6 '(("/==/" "[##/") ("_____" "=###=" "-----") ("\\==\\" " \\##]")))))
              ((< f 52)
               (let ((r (floor (- f 39) 2)))
                 (art-text c (- 40 r) (- 7 (min 1 r)) "*") (art-text c (+ 41 r) (- 6 (mod r 2)) "'")
                 (art-text c 38 7 (if (< f 46) "~[_,~]~" "~~_,~~~")))))
        (dotimes (i edge) (art-put c i 7 #\=))))))

;;; The same table, with the cup moved: windows are saucers with a gap between.
(theme-look :corner-radius 6 :pane-gap 8 :cursor-animation 80)
