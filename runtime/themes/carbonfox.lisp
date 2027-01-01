;;;; carbonfox — a fox in four strokes and an eraser
;;;;
;;;; The black fox of James Simpson's `EdenEast/nightfox.nvim': the same groups
;;;; as `nightfox', on the palette of IBM's Carbon design system, neutral greys
;;;; under neon. Names follow the plugin's palette file, which is why `yellow'
;;;; here is a teal and `orange' a mint; Carbon has neither, and the names are
;;;; slots.
;;;;
;;;; The greys and the `bright' colours are ones the plugin computes from
;;;; #161616, #f2f4f8 and the bases, worked out here by its own formulas. This
;;;; port's own: `bold' keeps the body colour, as in `nightfox'; the focused bar
;;;; is `bg4'; two heading levels are added under `Title'.
;;;;
;;;;   (load-theme "carbonfox")

(in-package :zemacs)

(let (;; Grounds
      (bg0           '(0.047 0.047 0.047))  ; #0c0c0c
      (bg1           '(0.086 0.086 0.086))  ; #161616
      (bg2           '(0.145 0.145 0.145))  ; #252525
      (bg4           '(0.325 0.325 0.325))  ; #535353
      (sel0          '(0.165 0.165 0.165))  ; #2a2a2a
      (sel1          '(0.322 0.322 0.325))  ; #525253

      ;; Foregrounds
      (fg1           '(0.949 0.957 0.973))  ; #f2f4f8
      (fg2           '(0.714 0.722 0.733))  ; #b6b8bb
      (fg3           '(0.482 0.486 0.494))  ; #7b7c7e
      (comment       '(0.431 0.435 0.439))  ; #6e6f70

      ;; The coat
      (red           '(0.933 0.325 0.588))  ; #ee5396
      (green         '(0.145 0.745 0.416))  ; #25be6a
      (yellow        '(0.031 0.741 0.729))  ; #08bdba
      (blue          '(0.471 0.663 1.000))  ; #78a9ff
      (blue-bright   '(0.549 0.714 1.000))  ; #8cb6ff
      (magenta       '(0.745 0.584 1.000))  ; #be95ff
      (cyan          '(0.200 0.694 1.000))  ; #33b1ff
      (white         '(0.875 0.875 0.878))  ; #dfdfe0
      (orange        '(0.239 0.859 0.851))  ; #3ddbd9
      (orange-bright '(0.353 0.878 0.875))  ; #5ae0df
      (pink          '(1.000 0.494 0.714))  ; #ff7eb6
      )

  (apply #'set-background bg1)
  (apply #'set-foreground fg1)

  ;; All 22 text faces. Anything skipped keeps the last theme's colour and weight.
  (set-face "default"            fg1)                      ; #f2f4f8  `Normal'
  (set-face "keyword"            magenta)                  ; #be95ff  syn.keyword
  (set-face "function"           blue-bright)              ; #8cb6ff  syn.func
  (set-face "type"               yellow)                   ; #08bdba  syn.type
  (set-face "string"             green)                    ; #25be6a  syn.string
  (set-face "number"             orange)                   ; #3ddbd9  syn.number
  (set-face "comment"            comment)                  ; #6e6f70  syn.comment
  (set-face "constant"           orange-bright)            ; #5ae0df  syn.const
  (set-face "variable"           white)                    ; #dfdfe0  syn.variable
  (set-face "operator"           fg2)                      ; #b6b8bb  syn.operator
  (set-face "punctuation"        fg2)                      ; #b6b8bb  syn.bracket
  (set-face "heading-1"          blue-bright :bold t)      ; #8cb6ff  `Title'
  (set-face "heading-2"          pink :bold t)             ; #ff7eb6
  (set-face "heading-3"          orange :bold t)           ; #3ddbd9
  (set-face "bold"               fg1 :bold t)              ; #f2f4f8  see the header
  (set-face "italic"             fg1 :italic t)            ; #f2f4f8  `Italic'
  (set-face "link"               orange-bright :italic t)  ; #5ae0df  @markup.link.url
  (set-face "code"               cyan :italic t)           ; #33b1ff  @markup.raw
  (set-face "markup"             fg3)                      ; #7b7c7e
  (set-face "modeline"           bg4)                      ; #535353
  (set-face "modeline-inactive"  bg0)                      ; #0c0c0c  `StatusLine'
  (set-face "modeline-text"      fg1)                      ; #f2f4f8

  ;; The UI 12, which a theme may leave out and this one does not.
  (set-face "region"               sel0)                   ; #2a2a2a  `Visual'
  (set-face "cursor"               fg1)                    ; #f2f4f8  `Cursor'
  (set-face "current-line"         bg2)                    ; #252525
  (set-face "line-number"          fg3)                    ; #7b7c7e  `LineNr'
  (set-face "line-number-current"  magenta)                ; #be95ff  `CursorLineNr', unbolded
  (set-face "divider"              bg0)                    ; #0c0c0c  `WinSeparator'
  (set-face "error"                red)                    ; #ee5396  `ErrorMsg'
  (set-face "warning"              magenta)                ; #be95ff  `WarningMsg'
  (set-face "match"                sel1)                   ; #525253  `Search'
  (set-face "popup"                bg0)                    ; #0c0c0c  `NormalFloat'
  (set-face "popup-border"         bg4)                    ; #535353
  (set-face "accent"               blue)                   ; #78a9ff
  )

;;; A pencil draws a fox, the fox winks, and the eraser comes round.
(theme-art (:ms 90 :colors (("/\\_" "default") ("-.'" "punctuation") ("()" "type")
                            ("o" "function") ("@" "error") ("=" "keyword")
                            ("#" "accent") ("[]" "heading-2") ("Y|" "number")
                            ("," "comment")))
  (art-frames 90
    (lambda (c f)
      (let* ((face (list "  /\\                     /\\"
                         " /  \\                   /  \\"
                         "/ /\\ \\_________________/ /\\ \\"
                         "\\                           /"
                         (if (< 46 f 54)
                             " \\   ===    \\   /    (o)  /"
                             " \\   (o)    \\   /    (o)  /")
                         "  '-._       \\ /       _.-'"
                         "      '-._    @    _.-'"
                         "          '-._|_.-'"))
             (left 13) (wide 29)
             (drawn (* wide (/ f 36.0)))
             (gone (if (< f 62) -1 (* wide (/ (- f 62) 26.0)))))
        (loop for line in face for y from 0
              do (loop for ch across line for x from 0
                       when (and (< gone x drawn) (char/= ch #\Space))
                         do (art-put c (+ left x) y ch)))
        (cond ((< f 38)
               ;; It works down the page and up again as it crosses.
               (art-sprite c (+ left drawn) (+ 0.5 (* 3.4 (art-wave f 38 :laps 5)))
                           '("    //]" "   //" "  //" " =")))
              ((> f 61)
               (let ((x (+ left (max 0 gone))) (y (+ 3 (* 3 (art-wave f 9)))))
                 (art-sprite c (1- x) y '("[##]" "[##]"))
                 (dotimes (i 7)
                   (art-put c (- x (* 5 (art-rand i f))) (* 8 (art-rand i (+ 50 f))) #\,)))))))))

;;; IBM Carbon: square to the pixel, close together, type by IBM.
(theme-look :density "compact" :tab-style "underline" :cursor-animation 30
            :motion "quick" :current-line-style "edge" :font "IBM Plex Mono")
