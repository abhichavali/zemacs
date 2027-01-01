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

;;; The drive, on tape. The grid comes at you, the palms go by, the car changes
;;; lanes behind the menu; and when the sun has nearly set somebody holds down
;;; REW until it is up again, which is also how the picture loops.
(theme-art (:ms 90 :full t
            :colors (("#" "keyword") ("%" "string") ("&" "number") ("$/\\|_-.'`" "accent")
                     ("[]()=" "function") ("Vv^\"" "code") ("H" "link") ("@" "error") ("*" "comment")
                     ("+:<>0123456789PLAYREW" "default")))
  (destructuring-bind (mx my mw mh) *art-menu*
    (let* ((w *art-width*) (h *art-height*) (n 150) (cx (floor w 2))
           (hy (max 3 (- my 2)))                         ; the horizon
           (deep (- h hy)) (r (/ hy 1.12)) (gx (/ w 7.0 deep))
           (big (> h 45)) (side (> mx 26))
           (car (cond (big '("             ==================="
                             "           =[[                 ]]="
                             "         =[[                     ]]="
                             "        =[[=======================]]="
                             "     [=================================]"
                             "  [[ (@@@@@@@) =============== (@@@@@@@) ]]"
                             "  [[ (@@@@@@@) [  PLAY 1984  ] (@@@@@@@) ]]"
                             "  [[ (@@@@@@@) =============== (@@@@@@@) ]]"
                             " [[=======================================]]"
                             "[=====()=============================()=====]"
                             "    (00000)                       (00000)"
                             "    (00000)                       (00000)"))
                      (side '("       =========="
                              "     =[          ]="
                              "   [================]"
                              " [[@@@@ [1984] @@@@]]"
                              " [[================]]"
                              "  (000)        (000)"))
                      (t '("  =====" "[@@===@@]" " (0) (0)"))))
           (car-w (reduce #'max (mapcar #'length car))))
      (labels ((bar (c y x0 x1 ch)
                 (let ((x0 (max 0 (floor x0))) (x1 (min w (floor x1))))
                   (when (and (< -1 y h) (< x0 x1))
                     (fill c ch :start (+ x0 (* y (1+ w))) :end (+ x1 (* y (1+ w)))))))
               (peak (c x top)
                 ;; Steep on its left, longer on its right, with one fold down it.
                 (loop for y from top below hy for k from 0
                       do (bar c y (- x k) (+ x (* 2 k) 2) #\Space)
                          (art-put c (- x k) y #\/)
                          (art-text c (+ x 1 (* 2 k)) y "`.")
                          (when (> k 1) (art-put c (+ x (floor k 3) (mod k 2)) y (if (evenp k) #\\ #\/)))))
               (palm (c x y tall)
                 (let ((lean (if (< x cx) 0.12 -0.12)) (top (- y tall)) (reach (* 1.15 tall)))
                   (loop for row from (floor top) to (floor y) for k from 0
                         for at = (+ x (* lean k (/ k (max 1.0 tall)) 2))
                         do (art-put c at row #\H) (when (> tall 9) (art-put c (1+ at) row #\H)))
                   (let ((x (+ x (* lean tall 0.1))))
                     (loop for (out up down) in '((1.0 0.9 1.3) (0.8 1.7 1.5) (0.55 0.1 1.1))
                           for steps = (max 1 (floor (* out reach)))
                           do (loop for i from 0 to steps
                                    for u = (/ i (float steps))
                                    for dy = (* 0.42 tall (- (* down u u) (* up u)))
                                    do (dolist (dx (list i (- i)))
                                         (art-put c (+ x dx) (+ top dy) (if (evenp i) #\V #\v))
                                         ;; What hangs off a frond, longest half way out.
                                         (when (and (> tall 9) (< 0.25 u) (evenp i))
                                           (art-put c (+ x dx) (+ top dy 1) #\")))))))))
        (let* ((sky (art-still (lambda (c f) (declare (ignore f))
                                 (let ((m (if (< hy 8) 1 (floor hy 2.2))))
                                   (loop for (at . top) in '((0.02 . 0.2) (0.17 . 0) (0.30 . 0.45) (0.9 . 0.25) (0.74 . 0.1) (0.66 . 0.5))
                                         do (peak c (floor (* at w)) (floor (- hy (* m (- 1 top))))))))))
               (grid (art-still
                      (lambda (c f) (declare (ignore f))
                        (loop for k from -8 to 8 for dx = (* k gx)
                              do (loop for d from (ceiling 6 gx) below deep
                                       for x = (+ cx (* dx d)) for y = (+ hy d)
                                       do (cond ((< (abs dx) 0.5) (art-put c x y #\|))
                                                ((< (abs dx) 1.7) (art-put c x y (if (plusp k) #\\ #\/)))
                                                (t (let ((run (ceiling (abs dx))))
                                                     (dotimes (i run)
                                                       (art-put c (if (plusp k) (+ x i) (- x i)) y
                                                                (char (if (plusp k) "`-." "'-.") (floor (* 3 i) run))))))))))))
               ;; The same with a line of the grid across every row, low in it and high in it.
               (ruled (mapcar (lambda (ch)
                                (let ((c (copy-seq grid)))
                                  (loop for i from (* hy (1+ w)) below (length c)
                                        when (char= (char c i) #\Space) do (setf (char c i) ch))
                                  c))
                              '(#\_ #\-))))
          (art-frames n
            (lambda (c f)
              (let* ((rew (< 118 f)) 
                     (tape (cond ((< f 112) f) ((< f 119) 112)
                                 (t (let ((u (/ (- f 118) 32.0))) (* 112 (- 1 (* u u (- 3 (* 2 u)))))))))
                     (late (/ tape 112.0)) (cy (+ hy (* r (- (* 0.55 late) 0.12)))))
                (replace c grid)
                (art-stars c tape 112 (floor (* w hy) 45) "+ *.*" :bottom (max 2 (floor hy 1.8)))
                ;; The sun: solid above, then slats that slip down it as it goes.
                (loop for y from (max 0 (floor (- cy r))) below hy
                      for d = (/ (- (+ y 0.5) cy) r)
                      when (< -1 d 1)
                        do (let ((half (* 2.15 r (sqrt (- 1 (* d d))))) (slat (mod (- y (floor tape 8)) 3)))
                             (unless (or (and (> d -0.45) (= slat 0)) (and (> d 0.4) (= slat 1)))
                               (bar c y (- cx half) (+ cx half)
                                    (let ((d (+ d (* 0.45 late))))
                                      (cond ((< d -0.6) #\#) ((< d -0.3) #\%) ((< d 0.05) #\&) (t #\$)))))))
                ;; Mountains in front of it.
                (loop for i from 0 below (* hy (1+ w))
                      do (setf i (or (position #\Space sky :start i :end (* hy (1+ w)) :test-not #'char=) (length c)))
                         (when (< i (length c)) (unless (char= (char sky i) #\Newline) (setf (char c i) (char sky i)))))
                (bar c hy 0 w #\_)
                ;; Lines across the grid, a row's half at a time.
                (loop for i from 0 below 40
                      for z = (+ 1 (* 0.7 (- i (mod (* 0.07 tape) 1)))) for y = (+ hy (/ deep (max 0.1 z)))
                      while (> y (+ hy 2))
                      do (multiple-value-bind (row part) (floor y)
                           (when (< row h)
                             (replace c (if (< part 0.5) (second ruled) (first ruled))
                                      :start1 (* row (1+ w)) :start2 (* row (1+ w)) :end1 (+ w (* row (1+ w)))))))
                ;; Palms, far ones first.
                (loop with gap = 1.6 with phase = (/ (* 0.049 tape) gap)
                      for i from (if (< hy 8) 0 1) downto 0
                      for z = (+ 0.75 (* gap (- (1+ i) (mod phase 1))))
                      for y = (+ hy (/ deep z)) for out = (/ (* 0.8 w) z)
                      ;; One comes up out of the ground a long way off rather than all at once.
                      for tall = (* (/ (* 1.5 deep) z) (min 1 (* 1.6 (- 3.95 z))))
                      when (> tall 1)
                        do (palm c (- cx out) y tall) (palm c (+ cx out) y tall))
                ;; One lane, then the other, then back again backwards.
                (let* ((u (max 0 (min 1 (/ (- tape 38) 34.0)))) (u (* u u (- 3 (* 2 u))))
                       (room (if side mx w)) (x0 (if side (floor (- room car-w) 2) 6))
                       (x (+ x0 (* u (- w car-w (* 2 x0))) (* 1.4 (art-wave tape 112 :laps 4))))
                       (y (if side (- h (length car) 1) (- my 3))))
                  (art-sprite c x y car))
                ;; What the machine says, and what it does to the picture.
                (bar c 1 1 10 #\Space) (bar c 1 (- w 8) (- w 1) #\Space)
                (art-text c 2 1 (cond (rew (if (< (mod f 6) 4) "<< REW" "")) ((> f 111) "PLAY :") (t "PLAY >")))
                (art-text c (- w 7) 1 (format nil "~2,'0d:~2,'0d" (floor tape 60) (floor (mod tape 60))))
                (when (< 112 f)
                  (dotimes (i 2)
                    (let ((row (mod (- (* 13 i) (* 2 f)) h)))
                      (dotimes (k (floor w 9))
                        (let ((x (floor (* w (art-rand k (+ f (* 200 i)))))))
                          (bar c row x (+ x 3 (floor (* 9 (art-rand k f)))) (if (evenp k) #\: #\Space)))))))
                (loop for y from (max 0 my) below (min h (+ my mh)) do (bar c y mx (+ mx mw) #\Space))))))))))

;;; Neon at dusk: panels glow in the accent, the sun is under the bottom of the
;;; page, and the cursor is a slow light.
(theme-look :shadow-strength 95 :shadow-style "glow" :tab-style "underline"
            :cursor-animation 100 :cursor-blink "fade" :current-line-style "outline"
            :backdrop "glow" :backdrop-strength 45 :screen-glow 50 :screen-vignette 25)
