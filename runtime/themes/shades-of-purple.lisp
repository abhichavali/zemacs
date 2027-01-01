;;;; shades-of-purple — wears them indoors, after dark
;;;;
;;;; Ahmad Awais's Shades of Purple, from `ahmadawais/shades-of-purple-vscode':
;;;; hot orange keywords, a yellow you can see from the street, mint strings,
;;;; pink constants, and purple comments that are meant to be read rather than
;;;; to recede.
;;;;
;;;; Values are the theme's JSON, assignments its token rules, `type' being the
;;;; TypeScript one. Selection and found text are its translucent fills laid on
;;;; the ground. This port's own: `code' is upstream's pale cyan and `link' its
;;;; lavender; the focused bar is the violet it draws documentation brackets in,
;;;; so that the bar and the ground part company; two heading levels are added
;;;; under the yellow one.
;;;;
;;;;   (load-theme "shades-of-purple")

(in-package :zemacs)

(let (;; Grounds
      (bg        '(0.176 0.169 0.333))  ; #2d2b55  editor.background
      (sunk      '(0.118 0.118 0.247))  ; #1e1e3f  statusBar.background
      (line      '(0.122 0.122 0.255))  ; #1f1f41  editor.lineHighlightBackground
      (edge      '(0.133 0.133 0.267))  ; #222244  editorGroup.border
      (bar       '(0.286 0.275 0.522))  ; #494685  punctuation.definition.bracket.curly
      (selection '(0.455 0.282 0.690))  ; #7448b0  #b362ff at 53%  editor.selectionBackground
      (found     '(0.349 0.345 0.267))  ; #595844  #ffff03 at 21%  editor.findMatchHighlightBackground

      ;; Foregrounds
      (white     '(1.000 1.000 1.000))  ; #ffffff
      (pale      '(0.882 0.937 1.000))  ; #e1efff  variable, punctuation
      (lavender  '(0.647 0.600 0.914))  ; #a599e9  editorLineNumber.foreground
      (purple    '(0.702 0.384 1.000))  ; #b362ff

      ;; Accents
      (yellow    '(0.980 0.816 0.000))  ; #fad000
      (orange    '(1.000 0.616 0.000))  ; #ff9d00
      (mint      '(0.647 1.000 0.565))  ; #a5ff90
      (green     '(0.502 1.000 0.733))  ; #80ffbb
      (cyan      '(0.620 1.000 1.000))  ; #9effff
      (pink      '(1.000 0.384 0.549))  ; #ff628c
      (magenta   '(0.984 0.580 1.000))  ; #fb94ff
      (red       '(0.925 0.227 0.216))  ; #ec3a37  written with an alpha of F5 upstream
      )

  (apply #'set-background bg)
  (apply #'set-foreground white)

  ;; All 22 text faces. Anything skipped keeps the last theme's colour and weight.
  (set-face "default"            white)             ; #ffffff
  (set-face "keyword"            orange)            ; #ff9d00  keyword
  (set-face "function"           yellow)            ; #fad000  support.function, entity.name.function
  (set-face "type"               green)             ; #80ffbb  entity.name.type
  (set-face "string"             mint)              ; #a5ff90  string
  (set-face "number"             pink)              ; #ff628c  constant
  (set-face "comment"            purple :italic t)  ; #b362ff  comment
  (set-face "constant"           pink)              ; #ff628c  constant
  (set-face "variable"           pale)              ; #e1efff  variable
  (set-face "operator"           orange)            ; #ff9d00  keyword.operator
  (set-face "punctuation"        pale)              ; #e1efff  punctuation
  (set-face "heading-1"          yellow :bold t)    ; #fad000  entity.name.section
  (set-face "heading-2"          magenta :bold t)   ; #fb94ff
  (set-face "heading-3"          cyan :bold t)      ; #9effff
  (set-face "bold"               white :bold t)     ; #ffffff  markup.bold
  (set-face "italic"             white :italic t)   ; #ffffff  markup.italic
  (set-face "link"               lavender)          ; #a599e9  markup.underline.link
  (set-face "code"               cyan)              ; #9effff  markup.inline.raw
  (set-face "markup"             lavender)          ; #a599e9
  (set-face "modeline"           bar)               ; #494685
  (set-face "modeline-inactive"  sunk)              ; #1e1e3f
  (set-face "modeline-text"      white)             ; #ffffff

  ;; The UI 12, which a theme may leave out and this one does not.
  (set-face "region"               selection)       ; #7448b0
  (set-face "cursor"               yellow)          ; #fad000  editorCursor.foreground
  (set-face "current-line"         line)            ; #1f1f41
  (set-face "line-number"          lavender)        ; #a599e9
  (set-face "line-number-current"  yellow)          ; #fad000
  (set-face "divider"              edge)            ; #222244
  (set-face "error"                red)             ; #ec3a37  editorError.foreground
  (set-face "warning"              yellow)          ; #fad000  editorWarning.foreground
  (set-face "match"                found)           ; #595844
  (set-face "popup"                line)            ; #1f1f41  editorSuggestWidget.background
  (set-face "popup-border"         bar)             ; #494685
  (set-face "accent"               yellow)          ; #fad000
  )

;;; A pair of shades, the room reflected in them, and who is behind them.
(theme-art (:ms 100 :colors (("_-'.,|/\\#" "comment") ("%()" "default") ("o" "keyword")
                             ("*" "string") ("+" "number") ("=" "code") ("O" "accent")
                             ("~" "function")))
  (art-frames 72
    (lambda (c f)
      (let* ((slip (cond ((< f 44) 0) ((< f 47) 1) ((< f 63) 2) ((< f 66) 1) (t 0)))
             (top (+ 1 slip)))
        (when (plusp slip)
          ;; Checking whether anybody noticed.
          (let ((look (art-step (max 0 (- f 47)) 16 '(0 -2 -2 0 2 2 0 0))))
            (dolist (x '(15 40))
              (art-text c (- x 3) 0 "~~~~~~~")
              (art-sprite c (- x 3) 1 '("(     )" "(     )"))
              (art-text c (+ x look) (if (< 53 f 56) 2 1) "O"))))
        (art-sprite c 4 top
          '(" _____________________    _____________________"
            "/#####################\\__/#####################\\"
            "|#####################|__|#####################|"
            " \\###################/    \\###################/"
            "  '-._____________.-'      '-._____________.-'"))
        (flet ((glass (x y char)
                 ;; Only on a lens: the frame and the nose keep their own characters.
                 (let ((edge (if (= y 3) 6 5)))
                   (when (or (<= edge x (- 30 edge 0)) (<= (+ edge 25) x (- 55 edge 0)))
                     (art-put c x (+ top y) char)))))
          ;; A party going past, then one long gleam.
          (dotimes (i 12)
            (let ((x (mod (- (floor (* 25 (art-rand i 3))) (floor (* 25 f) 72)) 25))
                  (y (+ 1 (mod i 3))))
              (dolist (lens '(5 30))
                (glass (+ lens x) y (char "o*+=" (mod i 4))))))
          (loop for y from 1 to 3
                do (dotimes (i 4) (glass (+ i (- (floor (* 2.4 f)) 20 (* 2 y))) y #\%))))))))

;;; Sunglasses indoors: big square stickers with a hard shadow, and a strut in the
;;; step.
(theme-look :border-width 2 :shadow-strength 70 :shadow-style "hard" :tab-style "box"
            :cursor-animation 80 :motion "springy" :indent-guides "dots"
            :font "Maple Mono" :dashboard-style "card")
