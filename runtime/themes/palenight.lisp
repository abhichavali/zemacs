;;;; palenight — one of these bedsheets is a ghost
;;;;
;;;; The Palenight flavour of the Material family, as Drew Tempelmeyer's
;;;; `drewtempelmeyer/palenight.vim' has it: lavender statements, powder-blue
;;;; functions, sherbet types and strings on a faded indigo. Values are its
;;;; `autoload/palenight.vim', assignments its highlight groups.
;;;;
;;;; The gutter is as dim as upstream draws it. This port's own: `keyword' is
;;;; upstream's `Statement', which is where nearly every keyword lands, and not
;;;; the red of its `Keyword'; `variable' is the body colour, for the reason
;;;; `one-dark.lisp' gives; found text and the current line are the palette's
;;;; white masks, its `Search' being solid yellow and its `CursorLine' three
;;;; units off the ground.
;;;;
;;;;   (load-theme "palenight")

(in-package :zemacs)

(let (;; Grounds
      (black          '(0.161 0.176 0.243))  ; #292d3e  the ground
      (vertsplit      '(0.094 0.102 0.122))  ; #181a1f
      (cursor-grey    '(0.173 0.196 0.235))  ; #2c323c
      (white-mask-1   '(0.200 0.216 0.278))  ; #333747
      (white-mask-3   '(0.278 0.294 0.349))  ; #474b59
      (visual-grey    '(0.243 0.267 0.322))  ; #3e4452

      ;; Foregrounds
      (white          '(0.749 0.780 0.835))  ; #bfc7d5  the body
      (comment-grey   '(0.412 0.439 0.596))  ; #697098
      (gutter-fg-grey '(0.294 0.322 0.388))  ; #4b5263

      ;; Accents
      (red            '(1.000 0.325 0.439))  ; #ff5370
      (green          '(0.765 0.910 0.553))  ; #c3e88d
      (yellow         '(1.000 0.796 0.420))  ; #ffcb6b
      (dark-yellow    '(0.969 0.549 0.424))  ; #f78c6c
      (blue           '(0.510 0.694 1.000))  ; #82b1ff
      (purple         '(0.780 0.573 0.918))  ; #c792ea
      (cyan           '(0.537 0.867 1.000))  ; #89ddff
      )

  (apply #'set-background black)
  (apply #'set-foreground white)

  ;; All 22 text faces. Anything skipped keeps the last theme's colour and weight.
  (set-face "default"            white)                   ; #bfc7d5  `Normal'
  (set-face "keyword"            purple)                  ; #c792ea  `Statement'
  (set-face "function"           blue)                    ; #82b1ff  `Function'
  (set-face "type"               yellow)                  ; #ffcb6b  `Type'
  (set-face "string"             green)                   ; #c3e88d  `String'
  (set-face "number"             dark-yellow)             ; #f78c6c  `Number'
  (set-face "comment"            comment-grey :italic t)  ; #697098  `Comment'
  (set-face "constant"           cyan)                    ; #89ddff  `Constant'
  (set-face "variable"           white)                   ; #bfc7d5  see the header
  (set-face "operator"           cyan)                    ; #89ddff  `Operator'
  (set-face "punctuation"        white)                   ; #bfc7d5  `Delimiter'
  (set-face "heading-1"          blue :bold t)            ; #82b1ff  `htmlH1', bolded
  (set-face "heading-2"          green :bold t)           ; #c3e88d  `Title', bolded
  (set-face "heading-3"          yellow :bold t)          ; #ffcb6b
  (set-face "bold"               white :bold t)           ; #bfc7d5
  (set-face "italic"             purple :italic t)        ; #c792ea  `markdownItalic'
  (set-face "link"               purple)                  ; #c792ea  `htmlLink'
  (set-face "code"               green)                   ; #c3e88d  `markdownCode'
  (set-face "markup"             comment-grey)            ; #697098  `markdownRule'
  (set-face "modeline"           visual-grey)             ; #3e4452
  (set-face "modeline-inactive"  cursor-grey)             ; #2c323c  `StatusLine'
  (set-face "modeline-text"      white)                   ; #bfc7d5  `StatusLine'

  ;; The UI 12, which a theme may leave out and this one does not.
  (set-face "region"               visual-grey)           ; #3e4452  `Visual'
  (set-face "cursor"               blue)                  ; #82b1ff  `Cursor'
  (set-face "current-line"         white-mask-1)          ; #333747
  (set-face "line-number"          gutter-fg-grey)        ; #4b5263  `LineNr'
  (set-face "line-number-current"  white)                 ; #bfc7d5  `CursorLineNr'
  (set-face "divider"              vertsplit)             ; #181a1f  `VertSplit'
  (set-face "error"                red)                   ; #ff5370  `ErrorMsg'
  (set-face "warning"              yellow)                ; #ffcb6b  `WarningMsg'
  (set-face "match"                white-mask-3)          ; #474b59
  (set-face "popup"                white-mask-1)          ; #333747
  (set-face "popup-border"         gutter-fg-grey)        ; #4b5263
  (set-face "accent"               purple)                ; #c792ea
  )

;;; Washing left out overnight. Not all of it is washing.
(theme-art (:ms 110 :colors (("-" "line-number") ("|H." "comment") ("oO" "accent")
                             ("()~=" "constant") ("#" "type") ("T/\\_" "function")
                             ("L" "number") (":" "string") ("*" "default")
                             ("!" "warning")))
  (art-frames 96
    (lambda (c f)
      (art-stars c f 96 16 " ... *" :bottom 6)
      (art-sprite c 47 0 '(" .##" "##" " '##"))
      (loop for y from 1 to 6 do (art-put c 2 y #\H) (art-put c 53 y #\H))
      (art-text c 2 1 "----------------------------------------------------")
      (art-text c 0 7 (make-string 56 :initial-element #\_))
      (let ((breeze (evenp (floor f 6))))
        (art-sprite c 6 1 (list "!------!" ":      :" ":      :" ":      :"
                                (if breeze ":_/\\__/\\" "/\\_/\\__:")))
        (art-sprite c 34 1 (if breeze
                               '(" !---!" "/_   _\\" "  |  |" "  |__|")
                               '(" !---!" "/_   _\\" "   | |" "  /__|")))
        (art-sprite c 44 1 (if breeze '("!  !" "L  L" "L_ L_") '("!  !" "L  L" "_L _L"))))
      ;; The third one along waits until it thinks you have gone.
      (let* ((out (max 0 (min 1 (/ (- f 34) 46.0)))) (free (< 0 out 1))
             (eyes (cond ((< f 20) "       ") ((< f 24) "  -  - ") ((< f 28) " o  o  ")
                         ((< f 32) "   o  o") ((< f 84) "  o  o ") ((< f 88) "  -  - ") (t "       "))))
        (art-sprite c (+ 20 (* 15 (sin (* pi out)))) (+ 1 (* 1.6 (sin (* 2 pi out))))
          (list (if free " (=====)" "!-------!")
                (format nil "(~a)" eyes)
                (if (and free (evenp (floor f 5))) "(   O   )" "(       )")
                "(       )"
                (if (evenp (floor f (if free 3 6))) "(_~~_~~_)" "(~_~~_~~)")))))))

;;; Sheets on a line at night: a drift in everything, a hand for the italics.
(theme-look :cursor-animation 150 :backdrop "gradient" :backdrop-strength 20
            :font "Maple Mono")
