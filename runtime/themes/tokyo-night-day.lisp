;;;; tokyo-night-day — first train in, everyone asleep on it
;;;;
;;;; The light variant of `folke/tokyonight.nvim'. The plugin does not write a
;;;; day palette by hand; it inverts the night one and exports what it gets, and
;;;; the values here are that export, `extras/lua/tokyonight_day.lua'.
;;;;
;;;; Names and assignments follow `tokyo-night-storm', which reads folke's
;;;; highlight groups. The body blue and the gutter are paler than the floors
;;;; the other themes keep, and are as published. Three things are this port's
;;;; own. The bars are written in his `blue6', because every pairing upstream
;;;; uses for a status line is under 4.5:1 on this ground. Found text sits on
;;;; `blue7', a step lighter than his `bg_search', for the same reason. And
;;;; `markup' keeps the orange he gives markdown's marks, as the storm file
;;;; does.
;;;;
;;;;   (load-theme "tokyo-night-day")

(in-package :zemacs)

(let (;; Grounds, inverted from night
      (bg           '(0.882 0.886 0.906))  ; #e1e2e7
      (bg-dark      '(0.816 0.835 0.890))  ; #d0d5e3  also `bg_statusline'
      (bg-highlight '(0.769 0.784 0.855))  ; #c4c8da
      (bg-visual    '(0.718 0.757 0.890))  ; #b7c1e3
      (border       '(0.706 0.710 0.725))  ; #b4b5b9
      (border-hl    '(0.251 0.580 0.639))  ; #4094a3  `border_highlight'

      ;; Foregrounds
      (fg           '(0.216 0.376 0.749))  ; #3760bf
      (fg-dark      '(0.380 0.447 0.690))  ; #6172b0
      (fg-gutter    '(0.659 0.682 0.796))  ; #a8aecb
      (comment      '(0.518 0.549 0.710))  ; #848cb5

      ;; Accents
      (blue         '(0.180 0.490 0.914))  ; #2e7de9
      (blue1        '(0.094 0.502 0.573))  ; #188092
      (blue5        '(0.000 0.416 0.514))  ; #006a83
      (blue6        '(0.180 0.345 0.341))  ; #2e5857
      (blue7        '(0.573 0.651 0.835))  ; #92a6d5
      (green        '(0.345 0.459 0.224))  ; #587539
      (magenta      '(0.596 0.329 0.945))  ; #9854f1
      (orange       '(0.694 0.361 0.000))  ; #b15c00
      (purple       '(0.471 0.278 0.741))  ; #7847bd
      (red1         '(0.776 0.263 0.263))  ; #c64343
      (teal         '(0.067 0.549 0.455))  ; #118c74
      (yellow       '(0.549 0.424 0.243))  ; #8c6c3e
      )

  (apply #'set-background bg)
  (apply #'set-foreground fg)

  ;; All 22 text faces. Anything skipped keeps the last theme's colour and weight.
  (set-face "default"            fg)                 ; #3760bf  `Normal'
  (set-face "keyword"            purple :italic t)   ; #7847bd  `@keyword'
  (set-face "function"           blue)               ; #2e7de9  `Function'
  (set-face "type"               blue1)              ; #188092  `Type'
  (set-face "string"             green)              ; #587539  `String'
  (set-face "number"             orange)             ; #b15c00  `Number'
  (set-face "comment"            comment :italic t)  ; #848cb5  `Comment'
  (set-face "constant"           orange)             ; #b15c00  `Constant'
  (set-face "variable"           magenta)            ; #9854f1  `Identifier'
  (set-face "operator"           blue5)              ; #006a83  `Operator'
  (set-face "punctuation"        fg-dark)            ; #6172b0  `@punctuation.bracket'
  (set-face "heading-1"          blue :bold t)       ; #2e7de9  `rainbow' 1
  (set-face "heading-2"          yellow :bold t)     ; #8c6c3e  `rainbow' 2
  (set-face "heading-3"          green :bold t)      ; #587539  `rainbow' 3
  (set-face "bold"               fg :bold t)         ; #3760bf  `Bold'
  (set-face "italic"             fg :italic t)       ; #3760bf  `Italic'
  (set-face "link"               teal)               ; #118c74  `@markup.link'
  (set-face "code"               green)              ; #587539  `@markup.raw'
  (set-face "markup"             orange)             ; #b15c00  markdown's marks
  (set-face "modeline"           bg-highlight)       ; #c4c8da
  (set-face "modeline-inactive"  bg-dark)            ; #d0d5e3  `StatusLine'
  (set-face "modeline-text"      blue6)              ; #2e5857  see the header

  ;; The UI 12, which a theme may leave out and this one does not.
  (set-face "region"               bg-visual)        ; #b7c1e3  `Visual'
  (set-face "cursor"               fg)               ; #3760bf  `Cursor'
  (set-face "current-line"         bg-highlight)     ; #c4c8da  `CursorLine'
  (set-face "line-number"          fg-gutter)        ; #a8aecb  `LineNr'
  (set-face "line-number-current"  orange)           ; #b15c00  `CursorLineNr', unbolded
  (set-face "divider"              border)           ; #b4b5b9  `WinSeparator'
  (set-face "error"                red1)             ; #c64343  folke's `error'
  (set-face "warning"              yellow)           ; #8c6c3e  folke's `warning'
  (set-face "match"                blue7)            ; #92a6d5  see the header
  (set-face "popup"                bg-dark)          ; #d0d5e3  `bg_popup'
  (set-face "popup-border"         border-hl)        ; #4094a3  `FloatBorder'
  (set-face "accent"               blue)             ; #2e7de9
  )

;;; The 6:04, the mountain, and somebody who set the alarm for 6:05.
(theme-art (:ms 90 :colors (("@" "warning") ("*" "default") ("^=." "comment")
                            ("/\\" "function") ("[]_<|" "keyword") ("zZ" "error")
                            ("o" "string") ("'!" "constant") ("()" "accent")))
  (art-frames 80
    (lambda (c f)
      (art-sprite c 40 0 '("  .@@@@." " @@@@@@@@" "  '@@@@'"))
      (art-sprite c 10 0
        '("           ______"
          "         /**'**'*\\"
          "       /**'  *'  '*\\"
          "     /'            '\\"
          "   /                  \\"))
      (art-text c 0 7 "========================================================")
      (dotimes (i 4)
        (art-text c (mod (- (* 16 i) (* 2 f)) 64) 7 "."))
      ;; Two cars, right to left, fast enough to miss.
      (let ((x (- 58 (* 1.9 f))) (snore (evenp (floor f 5))))
        (art-sprite c x 4
          (list "      __________________________   __________________________"
                (if snore
                    "   _/ [z] [ ] [Z] [z] [ ] [z]   |_|  [Z] [z] [ ] [z] [Z]  |"
                    "   _/ [Z] [ ] [z] [Z] [ ] [Z]   |_|  [z] [Z] [ ] [Z] [z]  |")
                "  <_____________________________|=|_______________________|"))
        ;; Still running.
        (when (> f 20)
          (let ((x (+ x 62 (* 0.12 (- f 20)))))
            (art-text c x 5 (if (evenp (floor f 2)) "\\o" " o/"))
            (art-text c x 6 (if (evenp (floor f 2)) " />" " <\\"))))))))

;;; The same line at six in the morning: flat and pale.
(theme-look :tab-style "underline" :indent-guides "dots")
