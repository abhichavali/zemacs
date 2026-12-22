;;;; synthwave-84 — the tape rewinds, the sun never sets
;;;;
;;;; Robb Owen's SynthWave '84, from `robb0wen/synthwave-vscode': yellow
;;;; keywords, cyan functions, orange strings, pink variables and red type names
;;;; on a violet dusk. The glow that made it famous is a stylesheet patched into
;;;; VS Code; here the animation stands in for it.
;;;;
;;;; Every assignment is the theme's own token rule. Selection, found text and
;;;; the gutter are its translucent fills laid on the ground. Its warnings
;;;; really are mint green. This port's own: the focused bar is
;;;; `button.background', since upstream draws both bars in one colour and tells
;;;; nothing apart; two heading levels are added under the pink one; `markup'
;;;; takes the grey-violet of comments.
;;;;
;;;;   (load-theme "synthwave-84")

(in-package :zemacs)

(let (;; Grounds
      (bg        '(0.149 0.137 0.208))  ; #262335  editor.background
      (sunk      '(0.141 0.106 0.184))  ; #241b2f  statusBar.background
      (button    '(0.380 0.302 0.522))  ; #614d85  button.background
      (raised    '(0.204 0.161 0.310))  ; #34294f  statusBarItem.prominentHoverBackground
      (edge      '(0.286 0.329 0.584))  ; #495495  editorGroup.border
      (float     '(0.098 0.090 0.137))  ; #191723  #171520 at 86%  editorWidget.background
      (selection '(0.255 0.247 0.306))  ; #413f4e  #ffffff at 13%  editor.selectionBackground
      (found     '(0.373 0.267 0.169))  ; #5f442b  #d18616 at 33%  editor.findMatchHighlightBackground
      (gutter    '(0.533 0.525 0.565))  ; #888690  #ffffff at 45%  editorLineNumber.foreground
      (gutter-on '(0.831 0.827 0.843))  ; #d4d3d7  #ffffff at 80%  editorLineNumber.activeForeground

      ;; Neon
      (white     '(1.000 1.000 1.000))  ; #ffffff
      (pink      '(1.000 0.494 0.859))  ; #ff7edb
      (yellow    '(0.996 0.871 0.365))  ; #fede5d
      (cyan      '(0.212 0.976 0.965))  ; #36f9f6
      (sky       '(0.180 0.886 0.980))  ; #2ee2fa
      (orange    '(1.000 0.545 0.224))  ; #ff8b39
      (coral     '(0.976 0.494 0.447))  ; #f97e72
      (red       '(0.996 0.267 0.314))  ; #fe4450
      (ember     '(0.867 0.333 0.000))  ; #dd5500  written #D50 upstream
      (mint      '(0.447 0.945 0.722))  ; #72f1b8
      (grey      '(0.714 0.694 0.694))  ; #b6b1b1
      (dusk      '(0.518 0.545 0.741))  ; #848bbd
      )

  (apply #'set-background bg)
  (apply #'set-foreground white)

  ;; All 22 text faces. Anything skipped keeps the last theme's colour and weight.
  (set-face "default"            white)           ; #ffffff
  (set-face "keyword"            yellow)          ; #fede5d  keyword, storage
  (set-face "function"           cyan)            ; #36f9f6  entity.name.function
  (set-face "type"               red)             ; #fe4450  entity.name.type
  (set-face "string"             orange)          ; #ff8b39  string.quoted
  (set-face "number"             coral)           ; #f97e72  constant.numeric
  (set-face "comment"            dusk :italic t)  ; #848bbd  comment
  (set-face "constant"           coral)           ; #f97e72  constant
  (set-face "variable"           pink)            ; #ff7edb  variable
  (set-face "operator"           yellow)          ; #fede5d  keyword.operator
  (set-face "punctuation"        grey)            ; #b6b1b1  punctuation.separator
  (set-face "heading-1"          pink :bold t)    ; #ff7edb  markup.heading
  (set-face "heading-2"          cyan :bold t)    ; #36f9f6
  (set-face "heading-3"          yellow :bold t)  ; #fede5d
  (set-face "bold"               sky :bold t)     ; #2ee2fa  markup.bold
  (set-face "italic"             sky :italic t)   ; #2ee2fa  markup.italic
  (set-face "link"               ember)           ; #dd5500  markup.underline.link
  (set-face "code"               mint)            ; #72f1b8  markup.inline.raw
  (set-face "markup"             dusk)            ; #848bbd
  (set-face "modeline"           button)          ; #614d85
  (set-face "modeline-inactive"  sunk)            ; #241b2f
  (set-face "modeline-text"      white)           ; #ffffff

  ;; The UI 12, which a theme may leave out and this one does not.
  (set-face "region"               selection)     ; #413f4e
  (set-face "cursor"               coral)         ; #f97e72  editorCursor.foreground
  (set-face "current-line"         raised)        ; #34294f
  (set-face "line-number"          gutter)        ; #888690
  (set-face "line-number-current"  gutter-on)     ; #d4d3d7
  (set-face "divider"              edge)          ; #495495
  (set-face "error"                red)           ; #fe4450  editorError.foreground
  (set-face "warning"              mint)          ; #72f1b8  editorWarning.foreground
  (set-face "match"                found)         ; #5f442b
  (set-face "popup"                float)         ; #191723
  (set-face "popup-border"         edge)          ; #495495
  (set-face "accent"               pink)          ; #ff7edb
  )

;;; One car, one road, one enormous sun.
(theme-art (:ms 90 :colors (("#" "keyword") ("=" "number") ("-" "variable")
                            ("/\\|_" "accent") ("[]ow" "function") ("Y*!" "code")
                            ("." "comment") ("+" "default")))
  (art-frames 40
    (lambda (c f)
      (art-stars c f 40 16 " .. +" :bottom 3)
      ;; The sun, going down in slats.
      (loop for half in '(5 9 11 12) for y from 0
            for chars in '("#" "#" "=" "-")
            do (loop for x from (- 28 half) below (+ 28 half) do (art-put c x y (char chars 0))))
      (art-text c 0 3 "________________")
      (art-text c 40 3 "________________")
      ;; The grid: lines across, coming at you, then the ones that converge.
      (dotimes (i 3)
        (let ((p (mod (+ (/ (* 2 f) 40.0) (/ i 3.0)) 1)))
          (art-text c 0 (+ 4 (* 3.9 p p)) (make-string 56 :initial-element #\_))))
      (loop for y from 4 to 7
            do (loop for k from -7 to 7
                     do (art-put c (+ 27.5 (* k (- y 2.4) 2.6)) y
                                 (cond ((< k 0) #\/) ((> k 0) #\\) (t #\|)))))
      ;; Palms, further apart the nearer they are.
      (dotimes (i 2)
        (let* ((p (mod (+ (/ f 40.0) (/ i 2.0)) 1)) (far (* p p)) (y (+ 3 (* 5 far))))
          (dolist (side '(-1 1))
            (let ((x (+ 28 (* side (+ 15 (* 20 far))))))
              (cond ((< p 0.35) (art-text c x y "Y"))
                    ((< p 0.65) (art-sprite c (1- x) (- y 2) '("*Y*" " !")))
                    (t (art-sprite c (- x 2) (- y 4) '(" *Y*" "*YYY*" "* ! *" "  !" "  !"))))))))
      (art-sprite c (+ 23 (* 4 (art-wave f 40))) 5
                  '("   ____" " _/____\\_" "[o]=ww=[o]")))))
