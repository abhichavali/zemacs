;;;; iceberg-light — queue for the water starts here
;;;;
;;;; The light half of cocopon's Iceberg, `cocopon/iceberg.vim' under a light
;;;; background: ink-blue statements, sea-blue strings and a grey-white ground
;;;; that is not quite paper. Values and assignments are both read off that
;;;; file, and follow `iceberg-dark' line for line.
;;;;
;;;; Upstream's orange `Title' and its gutter sit just under the floors the
;;;; other themes keep, and stay where it put them. This port's own: `variable'
;;;; stays in the body colour, `Identifier' being the string colour; two heading
;;;; levels are added under `Title'; the bars are flat steps from the same file.
;;;; Found text can be upstream's own peach here, the body being dark enough to
;;;; read on it.
;;;;
;;;;   (load-theme "iceberg-light")

(in-package :zemacs)

(let (;; Grounds
      (bg        '(0.910 0.914 0.925))  ; #e8e9ec
      (line      '(0.863 0.875 0.906))  ; #dcdfe7  `CursorLine'
      (selection '(0.788 0.804 0.843))  ; #c9cdd7  `Visual'
      (bar       '(0.792 0.816 0.871))  ; #cad0de  `TabLine'
      (menu-on   '(0.655 0.698 0.804))  ; #a7b2cd  `PmenuSel'
      (found     '(0.918 0.776 0.678))  ; #eac6ad  `Search'

      ;; Foregrounds
      (fg        '(0.200 0.216 0.298))  ; #33374c
      (grey      '(0.514 0.537 0.639))  ; #8389a3
      (gutter    '(0.624 0.655 0.741))  ; #9fa7bd
      (slate     '(0.341 0.416 0.620))  ; #576a9e  `CursorLineNr'

      ;; Ice, and what is frozen in it
      (blue      '(0.176 0.325 0.620))  ; #2d539e
      (pale      '(0.247 0.514 0.651))  ; #3f83a6
      (violet    '(0.467 0.349 0.706))  ; #7759b4
      (green     '(0.400 0.557 0.239))  ; #668e3d
      (orange    '(0.773 0.451 0.224))  ; #c57339
      (red       '(0.800 0.318 0.478))  ; #cc517a
      )

  (apply #'set-background bg)
  (apply #'set-foreground fg)

  ;; All 22 text faces. Anything skipped keeps the last theme's colour and weight.
  (set-face "default"            fg)              ; #33374c  `Normal'
  (set-face "keyword"            blue)            ; #2d539e  `Statement'
  (set-face "function"           blue)            ; #2d539e  `Function'
  (set-face "type"               blue)            ; #2d539e  `Type'
  (set-face "string"             pale)            ; #3f83a6  `String'
  (set-face "number"             violet)          ; #7759b4  `Constant'
  (set-face "comment"            grey)            ; #8389a3  `Comment'
  (set-face "constant"           violet)          ; #7759b4  `Constant'
  (set-face "variable"           fg)              ; #33374c  see the header
  (set-face "operator"           blue)            ; #2d539e  `Operator'
  (set-face "punctuation"        fg)              ; #33374c  `Delimiter'
  (set-face "heading-1"          orange :bold t)  ; #c57339  `Title', bolded
  (set-face "heading-2"          green :bold t)   ; #668e3d
  (set-face "heading-3"          violet :bold t)  ; #7759b4
  (set-face "bold"               green :bold t)   ; #668e3d  `markdownBold', bolded
  (set-face "italic"             fg :italic t)    ; #33374c
  (set-face "link"               blue)            ; #2d539e  `Underlined'
  (set-face "code"               pale)            ; #3f83a6  `markdownCode'
  (set-face "markup"             grey)            ; #8389a3  `markdownHeadingDelimiter'
  (set-face "modeline"           bar)             ; #cad0de
  (set-face "modeline-inactive"  line)            ; #dcdfe7
  (set-face "modeline-text"      fg)              ; #33374c

  ;; The UI 12, which a theme may leave out and this one does not.
  (set-face "region"               selection)     ; #c9cdd7
  (set-face "cursor"               fg)            ; #33374c  `Cursor'
  (set-face "current-line"         line)          ; #dcdfe7
  (set-face "line-number"          gutter)        ; #9fa7bd  `LineNr'
  (set-face "line-number-current"  slate)         ; #576a9e  `CursorLineNr'
  (set-face "divider"              bar)           ; #cad0de  `VertSplit'
  (set-face "error"                red)           ; #cc517a  `ErrorMsg'
  (set-face "warning"              orange)        ; #c57339  `DiagnosticWarn'
  (set-face "match"                found)         ; #eac6ad
  (set-face "popup"                bar)           ; #cad0de  `Pmenu'
  (set-face "popup-border"         menu-on)       ; #a7b2cd
  (set-face "accent"               blue)          ; #2d539e
  )

;;; Penguins, one at a time, no pushing.
(theme-art (:ms 100 :colors (("()o" "default") ("<>\"" "heading-1") ("_/\\|" "link")
                             (":" "line-number") ("~" "string") ("*'" "accent")
                             ("^" "comment")))
  (art-frames 32
    (lambda (c f)
      ;; The far shore, then the near one with the queue on it.
      (art-sprite c 1 3 '("     ^" "   ^^ ^^" " ^^     ^^"))
      (art-sprite c 17 5
        '("   ___________________________________"
          "  /  ::    \\   :::    /   ::    \\   :::"
          " /  ::   :: \\    ::  /  ::   ::  \\    :"))
      (dotimes (x 56)
        (loop for y from 6 to 7
              when (and (< x (- 25 y))
                        (> (sin (+ (* x 0.8) (* 2 y) (* +art-turn+ (/ (* 2 f) 32.0)))) -0.1))
                do (art-put c x y #\~)))
      (let ((walk (max 0 (- f 18))))
        (loop for i from 0 to 6
              for x = (- (+ 28 (* 8 i)) (* 8 (/ walk 14.0)))
              do (art-sprite c x 2
                   (list (if (and (= f (+ 4 i i)) (< i 5)) " (o>" " <o)")
                         (if (and (plusp walk) (oddp (+ i (floor f 2)))) " (_)\\" "/(_)")
                         (if (plusp walk) (if (oddp (floor f 2)) " \" " "  \"") " \"\"")))))
      ;; The one at the front has gone.
      (when (< f 14)
        (let ((u (/ f 13.0)))
          (if (< f 11)
              (art-sprite c (- 20 (* 11 u)) (- 3.4 (* 9 u (- 0.75 u)))
                          (if (< f 5) '("<o)" " (_)\"") '("  _\"" " (_)" "<o)")))
              (art-sprite c 7 5 (if (= f 11) '("\\*|*/") '("*  '  *" " '   '"))))))
      (when (< 13 f 30) (art-text c (- 9 (floor (- f 13) 3)) 6 "<o)")))))

;;; The same ice by day: flat, bright and very quiet.
(theme-look :page-margin 20 :tab-bar "auto" :font "Geist Mono")
