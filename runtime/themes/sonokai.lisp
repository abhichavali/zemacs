;;;; sonokai — stay for the big one at the end
;;;;
;;;; Sonokai, `sainnhe/sonokai' in its default style: a high-contrast descendant
;;;; of the Monokai family, red keywords, green functions, yellow strings,
;;;; violet numbers, and italic blue types, all a little cooler than the
;;;; original on a slate ground.
;;;;
;;;; Values are the palette in `autoload/sonokai.vim' and assignments the groups
;;;; in `colors/sonokai.vim', the treesitter ones where the two differ. This
;;;; port's own: found text sits on the dark yellow the plugin uses behind a
;;;; warning, since its `Search' is a bright green meant for dark text;
;;;; `variable' is the plugin's treesitter answer, plain, and not the orange of
;;;; `Identifier'.
;;;;
;;;;   (load-theme "sonokai")

(in-package :zemacs)

(let (;; Grounds
      (black       '(0.094 0.094 0.098))  ; #181819
      (bg0         '(0.173 0.180 0.204))  ; #2c2e34
      (bg1         '(0.200 0.208 0.247))  ; #33353f
      (bg2         '(0.212 0.224 0.267))  ; #363944
      (bg3         '(0.231 0.243 0.282))  ; #3b3e48
      (bg4         '(0.255 0.271 0.314))  ; #414550
      (bg-yellow   '(0.306 0.263 0.184))  ; #4e432f

      ;; Foregrounds
      (fg          '(0.886 0.886 0.890))  ; #e2e2e3
      (grey        '(0.498 0.518 0.565))  ; #7f8490
      (grey-dim    '(0.349 0.373 0.435))  ; #595f6f

      ;; Accents
      (red         '(0.988 0.365 0.486))  ; #fc5d7c
      (orange      '(0.953 0.588 0.376))  ; #f39660
      (yellow      '(0.906 0.776 0.392))  ; #e7c664
      (green       '(0.620 0.816 0.447))  ; #9ed072
      (blue        '(0.463 0.800 0.878))  ; #76cce0
      (purple      '(0.702 0.616 0.953))  ; #b39df3
      (filled-blue '(0.522 0.827 0.949))  ; #85d3f2
      )

  (apply #'set-background bg0)
  (apply #'set-foreground fg)

  ;; All 22 text faces. Anything skipped keeps the last theme's colour and weight.
  (set-face "default"            fg)                ; #e2e2e3  `Normal'
  (set-face "keyword"            red)               ; #fc5d7c  `Keyword'
  (set-face "function"           green)             ; #9ed072  `Function'
  (set-face "type"               blue :italic t)    ; #76cce0  `Type'
  (set-face "string"             yellow)            ; #e7c664  `String'
  (set-face "number"             purple)            ; #b39df3  `Number'
  (set-face "comment"            grey :italic t)    ; #7f8490  `Comment'
  (set-face "constant"           orange :italic t)  ; #f39660  `Constant'
  (set-face "variable"           fg)                ; #e2e2e3  `TSVariable'
  (set-face "operator"           red)               ; #fc5d7c  `Operator'
  (set-face "punctuation"        grey)              ; #7f8490  `TSPunctBracket'
  (set-face "heading-1"          red :bold t)       ; #fc5d7c  `markdownH1'
  (set-face "heading-2"          orange :bold t)    ; #f39660  `markdownH2'
  (set-face "heading-3"          yellow :bold t)    ; #e7c664  `markdownH3'
  (set-face "bold"               fg :bold t)        ; #e2e2e3  `markdownBold'
  (set-face "italic"             fg :italic t)      ; #e2e2e3  `markdownItalic'
  (set-face "link"               blue)              ; #76cce0
  (set-face "code"               green)             ; #9ed072  `markdownCode'
  (set-face "markup"             grey)              ; #7f8490  `markdownHeadingDelimiter'
  (set-face "modeline"           bg3)               ; #3b3e48  `StatusLine'
  (set-face "modeline-inactive"  bg1)               ; #33353f  `StatusLineNC'
  (set-face "modeline-text"      fg)                ; #e2e2e3  `StatusLine'

  ;; The UI 12, which a theme may leave out and this one does not.
  (set-face "region"               bg4)             ; #414550  `Visual'
  (set-face "cursor"               fg)              ; #e2e2e3  `Cursor'
  (set-face "current-line"         bg1)             ; #33353f  `CursorLine'
  (set-face "line-number"          grey-dim)        ; #595f6f  `LineNr'
  (set-face "line-number-current"  fg)              ; #e2e2e3  `CursorLineNr'
  (set-face "divider"              black)           ; #181819  `VertSplit'
  (set-face "error"                red)             ; #fc5d7c  `ErrorMsg'
  (set-face "warning"              yellow)          ; #e7c664  `WarningMsg'
  (set-face "match"                bg-yellow)       ; #4e432f
  (set-face "popup"                bg2)             ; #363944  `Pmenu'
  (set-face "popup-border"         grey)            ; #7f8490  `FloatBorder'
  (set-face "accent"               filled-blue)     ; #85d3f2  `PmenuSel'
  )

;;; The whole show. Rockets go up from both banks, no two shells break alike, the
;;; river has them all again upside down; and then the big one, which comes down
;;; on the roof of the menu and frightens the cat.
(theme-art (:ms 90 :full t
            :colors (("*\"" "keyword") ("+;" "function") ("o:" "string") ("x~" "type") ("%^" "number")
                     ("&!" "constant") ("n()/\\|_[]YOAHhu#=" "default") (".',-" "comment")))
  (destructuring-bind (mx my mw mh) *art-menu*
    (let* ((w *art-width*) (h *art-height*) (n 150) (big (> h 45))
           (tall (if big 5 3)) (shore (- h tall)) (water (- shore (if big 7 3)))
           (rows (max 3.0 (* 0.46 (max my 5))))                ; how far an ordinary shell reaches
           ;; When it goes up, where it breaks, what it is, how big, what in, and from which bank.
           (shells
             (loop for (start x y kind size ink left) in
                     `((0 0.21 0.46 ring 1.0 "x~" t) (13 0.80 0.44 ball 1.1 "+;" nil)
                       (27 0.40 0.40 heart 0.85 "*\"" t) (39 0.64 0.52 cross 1.0 "&!" nil)
                       (52 0.15 0.62 wheel 1.0 "%^" t) (60 0.86 0.55 palm 1.15 "o:" nil)
                       (84 0.30 0.42 ball 1.0 "*\"" t) (87 0.72 0.40 ring 1.0 "+;" nil)
                       (90 0.10 0.75 ball 0.9 "x~" t) (93 0.91 0.72 ball 0.9 "%^" nil)
                       (92 0.50 0.36 big 2.5 "o:" t)
                       ;; A tall window has room lower down, either side of the menu.
                       ,@(when big '((6 0.88 1.30 heart 0.6 "&!" nil) (22 0.10 1.40 ball 0.7 "%^" t)
                                     (35 0.27 1.25 ring 0.7 "o:" t) (47 0.74 1.35 ball 0.8 "x~" nil)
                                     (68 0.26 1.45 palm 0.8 "+;" t) (76 0.90 1.45 ring 0.7 "*\"" nil)
                                     (97 0.27 1.40 cross 0.7 "+;" t) (99 0.73 1.45 wheel 0.8 "&!" nil))))
                   collect
                   (let* ((reach (* size rows)) (count (floor (* (case kind (ball (if big 8 11)) (big 11) (ring 7) (heart 7) (cross 1) (palm 1) (t 6)) reach)))
                          (count (case kind (cross 8) (palm 11) (wheel 5) (big (min 200 count)) (t (max 14 count)))))
                     (list start (* x w) (* y my) kind reach ink (if left (* 0.45 mx) (- w (* 0.45 mx)))
                           (loop for i below count
                                 for a = (* +art-turn+ (/ i (float count)))
                                 collect
                                 (case kind
                                   ((ball big)
                                    (let ((r (sqrt (+ 0.06 (* 0.94 (art-rand i start))))) (a (* +art-turn+ (art-rand i 7))))
                                      (list (* r (cos a)) (* r (sin a)) (art-rand i 5))))
                                   (ring (if (zerop (mod i 4))
                                             (list (* 1.25 (cos a)) (+ (* 0.22 (sin a)) (* 0.2 (cos a))) 0.8)
                                             (list (* 0.75 (cos a)) (* 0.75 (sin a)) (art-rand i 5))))
                                   (heart (list (expt (sin a) 3)
                                                (/ (- (+ (cos (* 4 a)) (* 2 (cos (* 3 a))) (* 5 (cos (* 2 a)))) (* 13 (cos a))) 15.0)
                                                (art-rand i 5)))
                                   (palm (list (cos (* a 0.5)) (- (* 0.95 (sin (* a 0.5)))) (art-rand i 5)))
                                   (wheel (list 0 0 a))
                                   (t (list (cos a) (sin a) (art-rand i 5))))))))))
      (labels ((bar (c y x0 x1 ch)
                 (when (and (< -1 y h) (< (max 0 x0) (min w x1)))
                   (fill c ch :start (+ (max 0 x0) (* y (1+ w))) :end (+ (min w x1) (* y (1+ w))))))
               (spark (c x y ch)
                 ;; What reaches the roof stays on it, and what reaches the river is gone.
                 (cond ((and (<= mx x (+ mx mw)) (>= y (1- my))) (when (< y (+ my 3)) (art-put c x (1- my) ch)))
                       ((< y water) (art-put c x y ch))))
               (shell (c f x y kind reach ink vectors)
                 (let* ((u (/ f (if (eq kind 'big) 46.0 34.0))) (hot (char ink 0)) (warm (char ink 1))
                        (heavy (* 2 reach (case kind (big 0.62) (palm 0.6) (ball 0.25) (t 0.12)))))
                   (when (< f 2)
                     (art-text c (- x 2) y (if (= f 0) "  #" "--#--"))
                     (when (= f 1) (art-put c x (1- y) #\|) (art-put c x (1+ y) #\|)))
                   ;; Out fast, then slower, then down, with where it has just been behind it.
                   ;; Everything that is the same for the whole shell is worked out per step
                   ;; of the tail, not per spark: there are two hundred of those in the big one.
                   (loop for back from (case kind (big 4) (palm 5) (cross 3) (wheel 0) (t (if big 1 2))) downto 0
                         for g = (- u (* 0.045 back))
                         when (> g 0)
                           do (let* ((e (if (eq kind 'cross) (min g 0.36) g))
                                     (r (* reach (- 1 (expt (- 1 e) 4)))) (rx (* 2.15 r)) (y (+ y (* heavy g g)))
                                     (split (if (> g e) (* 0.5 reach (- 1 (expt (- 1 (- g e)) 4))) 0)))
                                (loop for (vx vy mine) in vectors for i from 0
                                      for ch = (cond ((> u (+ 0.72 (* 0.28 mine))) (if (and (= back 0) (< (mod (+ f i) 3) 2)) #\.))
                                                     ((> u (+ 0.45 (* 0.24 mine))) (if (> back 1) #\' warm))
                                                     ((= back 0) hot) (t warm))
                                      when ch
                                        do (cond ((eq kind 'wheel)
                                                  ;; Arms that lag further the further out they are.
                                                  (loop with a = (+ mine (* 4 u)) for part from 0.15 to 1.0 by 0.085
                                                        for b = (- a (* 2.2 part))
                                                        do (art-put c (+ x (* rx part (cos b))) (+ y (* r part (sin b)))
                                                                    (if (> part 0.6) ch warm))))
                                                 ((eql split 0) (spark c (+ x (* rx vx)) (+ y (* r vy)) ch))
                                                 ;; Each arm of this one breaks into four.
                                                 (t (let ((px (+ x (* rx vx))) (py (+ y (* r vy))))
                                                      (spark c (+ px (* 2 split)) py ch) (spark c (- px (* 2 split)) py ch)
                                                      (spark c px (+ py split) ch) (spark c px (- py split) ch)))))))))
               (person (c x y up i)
                 ;; From behind: a head, and arms that go up when the sky does.
                 (cond (big (art-sprite c x (- y 4 (if (= up 2) 1 0))
                                        (case up (0 '("   __" "  (__)" "  /  \\" " ||  ||" "  |  |"))
                                          (t '("   __" " \\(__)/" "  \\  /" "   ||" "  |  |")))))
                       (t (art-sprite c x (- y 2 (if (= up 2) 1 0))
                                      (case up (0 '(" ()" "/||\\" " ||")) (t '("\\()/" " ||" " ||"))))))
                 (when (zerop (mod i 5))
                   ;; Every fifth one has somebody on his shoulders.
                   (art-sprite c (+ x (if big 2 0)) (- y (if big 6 4) (if (= up 2) 1 0)) (if (= up 0) '(" n" " H") '("\\n/" " H"))))))
        (let ((still (art-still (lambda (c f) (declare (ignore f))
                                  ;; Hills on the far side, and the river.
                                  (dotimes (x w)
                                    (let ((top (- water 1 (* (/ h 20.0) (+ (sin (* x 0.09)) (sin (* x 0.041)) 1)))))
                                      (when (or (< x mx) (>= x (+ mx mw)) (>= water (+ my mh)))
                                        (art-put c x top (if (< (mod top 1) 0.5) #\. #\,)))))
                                  (loop for y from water below shore
                                        do (dotimes (i (floor w 7)) (bar c y (floor (* w (art-rand i y))) (+ 2 (floor (* w (art-rand i y)))) #\-)))))))
          (art-frames n
            (lambda (c f)
              (replace c still)
              (art-stars c f n (floor (* w my) 60) " .  '" :bottom (max 1 (- my 1)))
              (dolist (it shells)
                (destructuring-bind (start x y kind reach ink from vectors) it
                  (let ((age (- f start)) (up 13))
                    (cond ((< -1 age up)
                           (loop for back from 5 downto 0 for g = (/ (- age (* 0.7 back)) (float up))
                                 when (>= g 0)
                                   do (art-put c (+ from (* g (- 2 g) (- x from))) (+ y (* (- shore y 1) (- 1 g) (- 1 g)))
                                               (char "#:!'.." back))))
                          ((<= up age (+ up (if (eq kind 'big) 46 34)))
                           (let ((age (- age up)))
                             (shell c age x y kind reach ink vectors)
                             ;; And again in the water, broken up by it.
                             (when (< age 26)
                               (loop for row from water below shore
                                     do (dotimes (i (floor (* 1.1 reach)))
                                          (let ((px (+ x (* 3.4 reach (- (art-rand (+ i (* 31 row)) (floor f 3)) 0.5)))))
                                            (art-put c px row (char ink (if (and (< age 14) (evenp i)) 0 1)))))))))))))
              ;; The bank. They cheer the ones worth cheering.
              (bar c (1- h) 0 w #\_)
              (let* ((loud (cond ((< 105 f 140) 2) ((some (lambda (it) (and (member (fourth it) '(ring heart cross)) (< 15 (- f (first it)) 27))) shells) 1) (t 0))) (gap (if big 11 7)))
                (loop for x from (if big 3 1) below w by gap for i from 1
                      for at = (if (< mx 12) x (+ x (floor (* 3 (art-rand i 3)))))
                      when (or (>= (- h tall 2) (+ my mh)) (<= (+ at 5) mx) (> at (+ mx mw)))
                        do (person c at (1- h) (cond ((and (= loud 2) (evenp (+ i (floor f 3)))) 2) ((= loud 2) 1)
                                                     ((and (= loud 1) (< (art-rand i 9) 0.5)) 1) (t 0))
                                   i))
                ;; Two of them had a better idea, and brought the cat.
                (when (> my 6)
                  (let ((x (+ mx (floor mw 5))) (y (- my 2)))
                    (art-sprite c x (1- y) (if (= loud 0) '(" ()()" "/||||\\" "_||||_") '("\\()()/" " ||||" "_||||_"))))
                  (let ((x (+ mx (floor (* 3 mw) 4))))
                    (if (< 103 f 146)
                        (art-text c (+ x 1 (if (< f 112) (mod f 2) 0)) (1- my) "/\\_/\\")
                        (art-sprite c x (- my 3) (list " /\\_/\\" (if (= 0 loud) " (   )" " ( ! )") (if (< (mod f 16) 8) " (___)_" " (___)/"))))))
                (when (> mx 12)
                  (cond ((< 22 f 32) (art-text c (+ 2 (floor mx 3)) (- shore 3) "OOH"))
                        ((< 48 f 58) (art-text c (+ mx mw (floor mx 3)) (- shore 3) "AAH"))
                        ((< 110 f 128) (art-text c (+ 2 (floor mx 3)) (- shore 4) "OOOOH") (art-text c (+ mx mw (floor mx 3)) (- shore 4) "AAAAH")))))
              (loop for y from (max 0 my) below (min h (+ my mh)) do (bar c y mx (+ mx mw) #\Space)))))))))

;;; Monokai with fireworks: panels go off with light round them, and overshoot.
(theme-look :shadow-strength 60 :shadow-style "glow" :tab-style "box"
            :cursor-animation 70 :motion "springy" :indent-guides "dots"
            :backdrop "glow" :backdrop-strength 20)
