;;;; nightfox — routine henhouse inspection, 3 am
;;;;
;;;; The first of James Simpson's `EdenEast/nightfox.nvim': a navy night, violet
;;;; keywords, blue functions, gold types, sage strings. Names follow the
;;;; plugin's palette file. A colour ending in `bright' is one it computes, the
;;;; base moved fifteen percent of the way to white (thirty for magenta, ten for
;;;; green), and is worked out here by its own formula.
;;;;
;;;; Assignments are the plugin's syntax and treesitter groups. This port's own:
;;;; `bold' keeps the body colour, upstream's dimmed red being hard to read on
;;;; navy; the focused bar is `bg4', both being `bg0' upstream; two heading
;;;; levels are added under `Title'; and `current-line' is `bg2', its own `bg3'
;;;; being two units off the selection.
;;;;
;;;;   (load-theme "nightfox")

(in-package :zemacs)

(let (;; Grounds
      (bg0           '(0.075 0.102 0.141))  ; #131a24
      (bg1           '(0.098 0.137 0.188))  ; #192330
      (bg2           '(0.129 0.180 0.247))  ; #212e3f
      (bg4           '(0.224 0.314 0.427))  ; #39506d
      (sel0          '(0.169 0.231 0.318))  ; #2b3b51
      (sel1          '(0.235 0.325 0.447))  ; #3c5372

      ;; Foregrounds
      (fg1           '(0.804 0.808 0.812))  ; #cdcecf
      (fg2           '(0.682 0.686 0.690))  ; #aeafb0
      (fg3           '(0.443 0.514 0.608))  ; #71839b
      (comment       '(0.451 0.502 0.569))  ; #738091

      ;; The coat
      (red           '(0.788 0.310 0.427))  ; #c94f6d
      (green         '(0.506 0.698 0.604))  ; #81b29a
      (yellow        '(0.859 0.753 0.455))  ; #dbc074
      (blue          '(0.443 0.612 0.839))  ; #719cd6
      (blue-bright   '(0.525 0.671 0.863))  ; #86abdc
      (magenta       '(0.616 0.475 0.839))  ; #9d79d6
      (cyan          '(0.388 0.804 0.812))  ; #63cdcf
      (white         '(0.875 0.875 0.878))  ; #dfdfe0
      (orange        '(0.957 0.635 0.380))  ; #f4a261
      (orange-bright '(0.965 0.690 0.475))  ; #f6b079
      )

  (apply #'set-background bg1)
  (apply #'set-foreground fg1)

  ;; All 22 text faces. Anything skipped keeps the last theme's colour and weight.
  (set-face "default"            fg1)                      ; #cdcecf  `Normal'
  (set-face "keyword"            magenta)                  ; #9d79d6  syn.keyword
  (set-face "function"           blue-bright)              ; #86abdc  syn.func
  (set-face "type"               yellow)                   ; #dbc074  syn.type
  (set-face "string"             green)                    ; #81b29a  syn.string
  (set-face "number"             orange)                   ; #f4a261  syn.number
  (set-face "comment"            comment)                  ; #738091  syn.comment
  (set-face "constant"           orange-bright)            ; #f6b079  syn.const
  (set-face "variable"           white)                    ; #dfdfe0  syn.variable
  (set-face "operator"           fg2)                      ; #aeafb0  syn.operator
  (set-face "punctuation"        fg2)                      ; #aeafb0  syn.bracket
  (set-face "heading-1"          blue-bright :bold t)      ; #86abdc  `Title'
  (set-face "heading-2"          orange :bold t)           ; #f4a261
  (set-face "heading-3"          green :bold t)            ; #81b29a
  (set-face "bold"               fg1 :bold t)              ; #cdcecf  see the header
  (set-face "italic"             fg1 :italic t)            ; #cdcecf  `Italic'
  (set-face "link"               orange-bright :italic t)  ; #f6b079  @markup.link.url
  (set-face "code"               cyan :italic t)           ; #63cdcf  @markup.raw
  (set-face "markup"             fg3)                      ; #71839b
  (set-face "modeline"           bg4)                      ; #39506d
  (set-face "modeline-inactive"  bg0)                      ; #131a24  `StatusLine'
  (set-face "modeline-text"      fg1)                      ; #cdcecf

  ;; The UI 12, which a theme may leave out and this one does not.
  (set-face "region"               sel0)                   ; #2b3b51  `Visual'
  (set-face "cursor"               fg1)                    ; #cdcecf  `Cursor'
  (set-face "current-line"         bg2)                    ; #212e3f
  (set-face "line-number"          fg3)                    ; #71839b  `LineNr'
  (set-face "line-number-current"  yellow)                 ; #dbc074  `CursorLineNr', unbolded
  (set-face "divider"              bg0)                    ; #131a24  `WinSeparator'
  (set-face "error"                red)                    ; #c94f6d  `ErrorMsg'
  (set-face "warning"              yellow)                 ; #dbc074  `WarningMsg'
  (set-face "match"                sel1)                   ; #3c5372  `Search'
  (set-face "popup"                bg0)                    ; #131a24  `NormalFloat'
  (set-face "popup-border"         bg4)                    ; #39506d
  (set-face "accent"               blue)                   ; #719cd6
  )

;;; He only wants to look. The hens would like that in writing.
(theme-art (:ms 100 :colors (("_-(){}'`,/\\|<" "number") ("^" "heading-2")
                             ("o" "string") ("*w" "default") ("." "comment")
                             ("#=H" "keyword") ("@OV" "warning") ("~" "line-number")
                             (">" "error") ("?" "accent")))
  (art-frames 96
    (lambda (c f)
      (let* ((near (< 32 f 72)) (still (< 35 f 60))
             (x (cond ((< f 36) (- (* 1.12 f) 28)) (still 12) (t (+ 12 (* 1.25 (- f 60)))))))
        (art-stars c f 96 14 " ... *" :bottom 3)
        (art-sprite c 3 0 '("  .@@" " @@" " @@" "  '@@"))
        ;; The henhouse, and who is awake in it.
        (art-sprite c 38 0 '("       #" "    #######" "  ###########" "  H         H" "  H         H"
                             "  H=========H" "    H     H"))
        (art-text c 43 3 (if (and near (/= (mod f 12) 0)) "OO OO" "-- --"))
        (when near (art-text c 45 4 "V V"))
        (when (< 40 f 58) (art-text c 27 1 "?"))
        (art-text c 0 7 (make-string 56 :initial-element #\~))
        (art-sprite c x 2
          (list (if (and still (< (mod f 8) 2)) "                 _/\\" "                /\\/\\")
                "  __              /  o \\__"
                " /  `-._____.----'      __>"
                "(w_.-'             ____/"
                "      \\  _____    |"
                (cond (still "       ||     ||||")
                      ((evenp (floor f 3)) "       |\\     |\\ \\")
                      (t "       /|     /|/"))))))))

;;; A quiet navy night with a fox in it: the plain editor, with quick feet.
(theme-look :cursor-animation 30 :motion "quick" :indent-guides "dots")
