;;;; snazzy — top hat, tap shoes, trailing commas
;;;;
;;;; Sindre Sorhus's Snazzy, eight bright colours on a soft slate that began as
;;;; `sindresorhus/hyper-snazzy', a terminal theme. A terminal theme says
;;;; nothing about syntax, so the assignments are Connor Holyday's
;;;; `connorholyday/vim-snazzy': magenta keywords, blue functions and cyan
;;;; types, all three bold, yellow strings and numbers, green constants. The
;;;; greys past Sindre's own are that port's too.
;;;;
;;;; This port's own: `variable' is the body colour, as `Identifier' cyan is
;;;; already the types'; `punctuation' is a grey rather than `Delimiter' yellow,
;;;; which would make every bracket a string; `code' is the green nothing else
;;;; in prose uses; the selection is Hyper's translucent grey laid on the
;;;; ground, and `current-line' sinks to Hyper's window border, since the port's
;;;; own value could not be told from it.
;;;;
;;;;   (load-theme "snazzy")

(in-package :zemacs)

(let (;; Sindre's eight
      (bg        '(0.157 0.165 0.212))  ; #282a36
      (fg        '(0.937 0.941 0.922))  ; #eff0eb
      (red       '(1.000 0.361 0.341))  ; #ff5c57
      (green     '(0.353 0.969 0.557))  ; #5af78e
      (yellow    '(0.953 0.976 0.616))  ; #f3f99d
      (blue      '(0.341 0.780 1.000))  ; #57c7ff
      (magenta   '(1.000 0.416 0.757))  ; #ff6ac1
      (cyan      '(0.604 0.929 0.996))  ; #9aedfe

      ;; Furniture, from Hyper
      (sunk      '(0.133 0.141 0.188))  ; #222430  borderColor
      (caret     '(0.592 0.592 0.608))  ; #97979b  cursorColor
      (selection '(0.243 0.251 0.290))  ; #3e404a  #97979b at 20%  selectionColor

      ;; Greys, from the Vim port
      (ui-3      '(0.886 0.894 0.898))  ; #e2e4e5
      (ui-5      '(0.518 0.525 0.533))  ; #848688
      (ui-8      '(0.376 0.396 0.502))  ; #606580
      (ui-9      '(0.227 0.239 0.302))  ; #3a3d4d
      (found     '(0.325 0.412 0.569))  ; #536991  its `ui_7'
      )

  (apply #'set-background bg)
  (apply #'set-foreground fg)

  ;; All 22 text faces. Anything skipped keeps the last theme's colour and weight.
  (set-face "default"            fg)               ; #eff0eb
  (set-face "keyword"            magenta :bold t)  ; #ff6ac1  `Keyword'
  (set-face "function"           blue :bold t)     ; #57c7ff  `Function'
  (set-face "type"               cyan :bold t)     ; #9aedfe  `Type'
  (set-face "string"             yellow)           ; #f3f99d  `String'
  (set-face "number"             yellow)           ; #f3f99d  `Number'
  (set-face "comment"            ui-8 :italic t)   ; #606580  `Comment'
  (set-face "constant"           green)            ; #5af78e  `Constant'
  (set-face "variable"           fg)               ; #eff0eb  see the header
  (set-face "operator"           magenta)          ; #ff6ac1  `Operator', unbolded
  (set-face "punctuation"        ui-3)             ; #e2e4e5  see the header
  (set-face "heading-1"          yellow :bold t)   ; #f3f99d  `Title'
  (set-face "heading-2"          magenta :bold t)  ; #ff6ac1
  (set-face "heading-3"          blue :bold t)     ; #57c7ff
  (set-face "bold"               fg :bold t)       ; #eff0eb
  (set-face "italic"             fg :italic t)     ; #eff0eb
  (set-face "link"               cyan)             ; #9aedfe  `markdownLinkText'
  (set-face "code"               green)            ; #5af78e
  (set-face "markup"             ui-5)             ; #848688
  (set-face "modeline"           ui-9)             ; #3a3d4d  `StatusLine'
  (set-face "modeline-inactive"  sunk)             ; #222430
  (set-face "modeline-text"      fg)               ; #eff0eb  `StatusLine'

  ;; The UI 12, which a theme may leave out and this one does not.
  (set-face "region"               selection)      ; #3e404a
  (set-face "cursor"               caret)          ; #97979b
  (set-face "current-line"         sunk)           ; #222430
  (set-face "line-number"          ui-8)           ; #606580  `LineNr'
  (set-face "line-number-current"  yellow)         ; #f3f99d  `CursorLineNr'
  (set-face "divider"              ui-9)           ; #3a3d4d
  (set-face "error"                red)            ; #ff5c57  `ErrorMsg'
  (set-face "warning"              yellow)         ; #f3f99d
  (set-face "match"                found)          ; #536991
  (set-face "popup"                sunk)           ; #222430
  (set-face "popup-border"         ui-8)           ; #606580
  (set-face "accent"               magenta)        ; #ff6ac1
  )

;;; A chorus line, in step apart from the one in the middle.
(theme-art (:ms 100 :colors (("H_=" "keyword") ("()" "type") (";" "default")
                             ("|/\\" "function") ("*" "string") ("o" "constant")
                             ("{}" "error")))
  (art-frames 64
    (lambda (c f)
      (dotimes (y 7)
        (art-text c (if (oddp (+ y (floor f 16))) 0 1) y "}}}")
        (art-text c (if (oddp (+ y (floor f 16))) 53 52) y "{{{"))
      (loop for x in '(9 24 39) for late in '(0 2 0)
            for beat = (mod (floor (- f late) 4) 16)
            do (art-sprite c x 0
                 (cond
                   ;; Kick left, kick right, six times, and then the hats go up.
                   ((>= beat 13)
                    '("    _H_" "   \\   /" "    \\(;)/" "      |" "      |" "     / \\" "    /   \\"))
                   ((= beat 12)
                    '("" "    _H_" "   \\(;)/" "    \\|/" "      |" "     / \\" "    /   \\"))
                   ((evenp beat)
                    '("" "    _H_" "    (;)  /" "   \\_|__/" "     |" " ___/ \\" "       \\"))
                   (t '("" "    _H_" " \\  (;)" "  \\__|_/" "     |" "    / \\___" "   /")))))
      (dotimes (x 56)
        (art-put c x 7 (cond ((/= (mod x 4) 1) #\=)
                             ((evenp (+ (floor x 4) (floor f 4))) #\*)
                             (t #\o)))))))

;;; A good terminal application: one bright underline, no furniture.
(theme-look :page-margin 14 :tab-bar "auto" :tab-style "underline" :cursor-animation 0
            :motion "springy" :scroll-bar "never" :font "Geist Mono")
