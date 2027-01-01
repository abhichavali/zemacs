;;;; kanagawa-wave — the mountain has seen bigger waves
;;;;
;;;; Hokusai's wave, and the warm dark the theme is known for.
;;;;
;;;; Kanagawa is named for `The Great Wave off Kanagawa', and it is a painting
;;;; palette rather than a terminal one: the colours are named for ink, sumi,
;;;; for the seasons, for the fish and the flowers in the print, and none of
;;;; them is at full saturation except the two that mean something has gone
;;;; wrong. The values below are the published ones from `rebelot/kanagawa.nvim'
;;;; — the single `palette' table in `lua/kanagawa/colors.lua' — and the
;;;; assignments are the `wave' theme table in `lua/kanagawa/themes.lua', which
;;;; is what upstream loads when you do not ask for a variant.
;;;;
;;;; Load it from your init.lisp — these are ordinary top-level forms, so
;;;; loading the file *is* applying the theme:
;;;;
;;;;   (load-theme "kanagawa-wave")
;;;;
;;;; Upstream's own mapping is followed wherever zemacs has somewhere to put it:
;;;; strings springGreen, numbers sakuraPink, constants surimiOrange, functions
;;;; crystalBlue, types waveAqua2, keywords oniViolet, operators boatYellow2,
;;;; delimiters springViolet2, comments fujiGray. The grounds are the sumi ink
;;;; ramp, sumiInk3 for the buffer with sumiInk0 beneath it and sumiInk4,
;;;; sumiInk5 above.
;;;;
;;;; Every face zemacs has is set below, so nothing survives from whatever was
;;;; loaded before. A face left out here is a face the previous theme still
;;;; owns — its colour *and* its weight, which is the worse half of the bug —
;;;; and that is the whole reason the list is exhaustive and boring.
;;;;
;;;; Dired and the git status buffer have no faces of their own; they reuse
;;;; these. A directory is `type', an executable `function', a symlink `link',
;;;; a staged file `string' and an unstaged one `keyword'. So the same lines
;;;; that colour a source buffer colour those too.
;;;;
;;;; On weight and slant: upstream's defaults are `commentStyle = { italic }',
;;;; `keywordStyle = { italic }', `statementStyle = { bold }', and nothing at
;;;; all on functions or types. The two italics are ported exactly — they are
;;;; most of what the theme looks like in the wild. The bold on Statement is
;;;; not: zemacs folds statement and keyword captures onto one `keyword', and a
;;;; face cannot be selectively both, so the italic keeps it. Bold goes where
;;;; upstream also puts it, on headings — its `Title' is `syn.fun' bold — and
;;;; on the modeline for the reason below.
;;;;
;;;; Six mappings are this port's own:
;;;;
;;;; * `heading-2' and `heading-3' — upstream has one heading colour, not three:
;;;;   `@markup.heading' links to `Function' at every level. Three identical
;;;;   levels name nothing, so level 1 keeps crystalBlue and the ramp continues
;;;;   into carpYellow and waveAqua2. carpYellow is otherwise unspent here; it
;;;;   is upstream's `syn.identifier', which zemacs has no separate face for.
;;;; * `modeline' and `modeline-inactive' — upstream draws both statuslines on
;;;;   the same dark ground and tells them apart by foreground, `fg_dim' against
;;;;   `nontext'. zemacs writes both bars with one `modeline-text', so the
;;;;   difference has to live in the bar itself: the focused one rises to
;;;;   sumiInk5 and the rest sink to sumiInk0.
;;;; * `modeline-text' — bold. Emacs bolds the parts of the mode line that carry
;;;;   information and leaves the rest plain; with a single face for the whole
;;;;   bar the choice is all or nothing. The colour is upstream's `fg_dim',
;;;;   oldWhite, which is the statusline foreground there too.
;;;; * `current-line' — upstream's `CursorLine' is `bg_p2', sumiInk5, which in
;;;;   Neovim sits under a narrow window and here would be a full-width band
;;;;   exactly as bright as the modeline. It steps down one to `bg_p1',
;;;;   sumiInk4 — still upstream's own ink, and the ground kanagawa gives
;;;;   `ColorColumn' and folded text.
;;;; * `markup' — the `*' and `=' delimiters. Upstream has no face for them, and
;;;;   inheriting the comment colour would make the asterisks exactly as loud as
;;;;   the word between them. They take sumiInk6, upstream's `nontext', which is
;;;;   what that colour is for: the furniture, not the text.
;;;; * `link' — kanagawa underlines URLs and zemacs does not underline, so the
;;;;   face has to carry a hue. It takes springBlue, upstream's `special1'.
;;;;
;;;; `variable' is fujiWhite, and that is upstream's own: `syn.variable' in the
;;;; wave table is explicitly nothing, so a plain identifier stays in the body
;;;; colour and only the ones that are something in particular get painted. The
;;;; theme is warm because of what it marks, not because it marks everything.
;;;;
;;;; One value is worth flagging as surprising rather than wrong:
;;;; `line-number-current' is roninYellow, because upstream's `CursorLineNr' is
;;;; `diag.warning' bold. It looks like a mistake in a palette listing and is
;;;; not — it is how you find your line in a screen of muted paint.

(in-package :zemacs)

;;; The palette, named as kanagawa names it.
(let (;; The sumi ink ramp — the grounds
      (sumi-ink0      '(0.086 0.086 0.114))  ; #16161d
      (sumi-ink3      '(0.122 0.122 0.157))  ; #1f1f28
      (sumi-ink4      '(0.165 0.165 0.216))  ; #2a2a37
      (sumi-ink5      '(0.212 0.212 0.275))  ; #363646
      (sumi-ink6      '(0.329 0.329 0.427))  ; #54546d

      ;; The wave blues — the bands drawn behind text
      (wave-blue1     '(0.133 0.196 0.286))  ; #223249
      (wave-blue2     '(0.176 0.310 0.404))  ; #2d4f67

      ;; Fuji — the foregrounds
      (fuji-white     '(0.863 0.843 0.729))  ; #dcd7ba
      (old-white      '(0.784 0.753 0.576))  ; #c8c093
      (fuji-gray      '(0.447 0.443 0.412))  ; #727169

      ;; Spring and crystal — the cool accents
      (oni-violet     '(0.584 0.498 0.722))  ; #957fb8
      (crystal-blue   '(0.494 0.612 0.847))  ; #7e9cd8
      (spring-violet2 '(0.612 0.671 0.792))  ; #9cabca
      (spring-blue    '(0.498 0.706 0.792))  ; #7fb4ca
      (wave-aqua2     '(0.478 0.659 0.624))  ; #7aa89f
      (spring-green   '(0.596 0.733 0.424))  ; #98bb6c

      ;; Sakura, surimi, boat and carp — the warm ones
      (sakura-pink    '(0.824 0.494 0.600))  ; #d27e99
      (surimi-orange  '(1.000 0.627 0.400))  ; #ffa066
      (boat-yellow2   '(0.753 0.639 0.431))  ; #c0a36e
      (carp-yellow    '(0.902 0.765 0.518))  ; #e6c384

      ;; The two that mean something is wrong
      (samurai-red    '(0.910 0.141 0.141))  ; #e82424
      (ronin-yellow   '(1.000 0.620 0.231))  ; #ff9e3b
      )

  (apply #'set-background sumi-ink3)
  (apply #'set-foreground fuji-white)

  ;; The 22 core faces. Anything skipped keeps the last theme's colour and
  ;; weight. The trailing name is the `themes.lua' field the mapping came from.
  (set-face "default"             fuji-white)                    ; #dcd7ba  ui.fg
  (set-face "keyword"             oni-violet     :italic t)      ; #957fb8  syn.keyword
  (set-face "function"            crystal-blue)                  ; #7e9cd8  syn.fun
  (set-face "type"                wave-aqua2)                    ; #7aa89f  syn.type
  (set-face "string"              spring-green)                  ; #98bb6c  syn.string
  (set-face "number"              sakura-pink)                   ; #d27e99  syn.number
  (set-face "comment"             fuji-gray      :italic t)      ; #727169  syn.comment
  (set-face "constant"            surimi-orange)                 ; #ffa066  syn.constant
  (set-face "variable"            fuji-white)                    ; #dcd7ba  syn.variable is none
  (set-face "operator"            boat-yellow2)                  ; #c0a36e  syn.operator
  (set-face "punctuation"         spring-violet2)                ; #9cabca  syn.punct
  (set-face "heading-1"           crystal-blue   :bold t)        ; #7e9cd8  Title
  (set-face "heading-2"           carp-yellow    :bold t)        ; #e6c384  see the header
  (set-face "heading-3"           wave-aqua2     :bold t)        ; #7aa89f  see the header
  (set-face "bold"                fuji-white     :bold t)        ; #dcd7ba  weight only
  (set-face "italic"              fuji-white     :italic t)      ; #dcd7ba  slant only
  (set-face "link"                spring-blue)                   ; #7fb4ca  syn.special1
  (set-face "code"                spring-green)                  ; #98bb6c  markup.raw is String
  (set-face "markup"              sumi-ink6)                     ; #54546d  see the header
  (set-face "modeline"            sumi-ink5)                     ; #363646  bar, current window
  (set-face "modeline-inactive"   sumi-ink0)                     ; #16161d  bar, other windows
  (set-face "modeline-text"       old-white      :bold t)        ; #c8c093  ui.fg_dim

  ;; The UI faces. Optional in general — each falls back to a mix of the ground
  ;; and the body colour — but this theme names them.
  (set-face "region"              wave-blue1)                    ; #223249  ui.bg_visual
  (set-face "cursor"              fuji-white)                    ; #dcd7ba  Cursor, reversed
  (set-face "current-line"        sumi-ink4)                     ; #2a2a37  ui.bg_p1
  (set-face "line-number"         sumi-ink6)                     ; #54546d  ui.nontext
  (set-face "line-number-current" ronin-yellow)                  ; #ff9e3b  CursorLineNr
  (set-face "divider"             sumi-ink0)                     ; #16161d  WinSeparator
  (set-face "error"               samurai-red)                   ; #e82424  diag.error
  (set-face "warning"             ronin-yellow)                  ; #ff9e3b  diag.warning
  (set-face "match"               wave-blue2)                    ; #2d4f67  ui.bg_search
  (set-face "popup"               sumi-ink0)                     ; #16161d  ui.float.bg
  (set-face "popup-border"        sumi-ink6)                     ; #54546d  ui.float.fg_border
  (set-face "accent"              crystal-blue)                  ; #7e9cd8  syn.fun
  )

;;; The wave. It draws the sea back, rears up over the menu, hangs there, and
;;; breaks along its roof; one crew goes over the top with it and is put down on
;;; the other side. The mountain does not look up.
(theme-art (:ms 100 :full t
            :colors ((")}|" "function") (":;!" "link") ("~=" "type") ("\"^',.*`cj" "default")
                     ("[]_" "operator") ("o" "heading-2") ("\\/" "punctuation") ("-v" "comment") ("#" "error")))
  (destructuring-bind (mx my mw mh) *art-menu*
    (let* ((w *art-width*) (h *art-height*) (n 160) (big (> h 45))
           (sea (- h (max 3 (floor h 6)))) (right (- w mx mw))
           (far (floor (+ my (* 0.55 (- sea my)))))      ; the horizon, which Fuji stands on
           ;; The outline of the water, corner by corner, at the moments that matter:
           ;; up the back of the wave, over the crest, round the lip, down the hollow.
           ;; Across, 0 1 2 3 are the window, the menu's two sides and the window;
           ;; down, 0 1 2 are the top, the roof and the sea.
           (poses '((0 (-.15 1.95) (.1 1.95) (.3 1.97) (.5 2.0) (.6 2.03) (.7 2.05) (.75 2.07) (.8 2.08) (.85 2.1) (.9 2.12) (.95 2.14) (1.05 2.2))
                    (26 (-.15 1.55) (.05 1.45) (.22 1.42) (.38 1.5) (.48 1.62) (.54 1.7) (.57 1.76) (.6 1.82) (.65 1.88) (.7 1.95) (.8 2.05) (1.05 2.2))
                    (46 (-.15 .9) (.1 .68) (.35 .6) (.6 .68) (.75 .82) (.78 .97) (.7 .98) (.62 1.05) (.55 1.2) (.53 1.5) (.65 1.85) (1.02 2.15))
                    (64 (-.15 .4) (.25 .1) (.75 -.02) (1.2 .06) (1.5 .28) (1.58 .56) (1.38 .42) (1.1 .42) (.82 .65) (.68 1.15) (.76 1.75) (1.02 2.1))
                    (77 (-.15 .35) (.3 .08) (.85 -.04) (1.4 .06) (1.72 .34) (1.76 .7) (1.55 .5) (1.2 .42) (.9 .62) (.72 1.1) (.8 1.75) (1.02 2.1))
                    (86 (-.15 .4) (.3 .2) (.9 .12) (1.5 .28) (1.85 .62) (1.86 1.0) (1.68 .9) (1.35 .8) (1.05 .85) (.9 1.1) (.92 1.7) (1.05 2.0))
                    (94 (-.15 .7) (.3 .55) (.9 .55) (1.5 .66) (2.0 .8) (2.08 1.0) (1.9 1.0) (1.5 1.0) (1.15 1.0) (1.0 1.02) (1.0 1.6) (1.1 1.9))
                    (106 (-.15 1.1) (.3 .95) (.8 .9) (1.4 .93) (1.8 .95) (2.02 1.0) (1.8 1.0) (1.4 1.0) (1.1 1.0) (1.0 1.05) (1.0 1.6) (1.1 1.85))
                    (122 (-.15 1.6) (.3 1.55) (.55 1.6) (.8 1.66) (.9 1.72) (.95 1.78) (.97 1.82) (.98 1.85) (1.0 1.9) (1.0 1.92) (1.02 1.95) (1.05 2.0))))
           (levels '((0 (2.15)) (46 (2.3)) (76 (2.35)) (94 (2.0)) (108 (1.55)) (130 (1.9))))
           ;; Where a crew is: on from the left as the sea settles, over, off to the right.
           (crew '((-40 (-.7 2.0)) (0 (.32 1.85)) (30 (.42 1.5)) (48 (.5 .95)) (62 (.72 .28)) (74 (.98 .1)) (84 (1.5 .22)) (92 (1.82 .85))
                   (101 (2.12 .92)) (109 (2.42 1.5)) (118 (2.5 1.8)) (160 (2.5 2.1)) (210 (2.62 2.25)) (262 (3.5 2.0))))
           (period 11) (drops nil) (weave (loop for row below 7
                                    collect (let ((s (make-string (+ w 40) :element-type 'base-char)))
                                              (dotimes (i (length s))
                                                (setf (char s i) (char (nth row '("))}  ::   }" ")))  ::   )" "}))  ::   )" "))}  :     )" "}))  ::   )" "}))  ::    " ")))   :   )"))
                                                                       (mod i period))))
                                              s)))
           (swell (loop for row below 9
                        collect (let ((s (make-string (* 2 w) :initial-element #\Space :element-type 'base-char)))
                                  (dotimes (i (floor w 6) s)
                                    (let ((at (floor (* w (art-rand i row)))) (long (+ 3 (floor (* 6 (art-rand i (+ 40 row)))))))
                                      (dolist (at (list at (+ w at)))
                                        (fill s (if (oddp i) #\~ #\=) :start (min at (* 2 w)) :end (min (+ at long) (* 2 w))))))))))
      (labels ((across (u) (cond ((< u 1) (* u mx)) ((< u 2) (+ mx (* (- u 1) mw))) (t (+ mx mw (* (- u 2) right)))))
               (down (v) (cond ((< v 1) (* v my)) (t (+ my (* (- v 1) (- sea my))))))
               (bar (c y x0 x1 ch)
                 (let ((x0 (max 0 x0)) (x1 (min w x1)))
                   (when (and (< -1 y h) (< x0 x1)) (fill c ch :start (+ x0 (* y (1+ w))) :end (+ x1 (* y (1+ w)))))))
               (lay (c y x0 x1 from start)
                 (let ((a (max 0 x0)) (b (min w x1)))
                   (when (and (< -1 y h) (< a b))
                     (replace c from :start1 (+ a (* y (1+ w))) :end1 (+ b (* y (1+ w))) :start2 (+ start (- a x0))))))
               (moment (keys f lap)
                 ;; The pose at frame F, by a curve through all of them, so that nothing
                 ;; stops dead at one on its way to the next.
                 (let* ((last (length keys)) (i (or (position-if (lambda (k) (> (first k) f)) keys) last)))
                   (flet ((key (i) (if lap
                                       (let ((k (nth (mod i last) keys))) (cons (+ (first k) (* n (floor i last))) (rest k)))
                                       (nth (max 0 (min (1- last) i)) keys))))
                     (destructuring-bind ((ta . a) (tb . b) (tc . c) (td . d)) (list (key (- i 2)) (key (- i 1)) (key i) (key (+ i 1)))
                       (let* ((span (float (max 1 (- tc tb)))) (u (/ (- f tb) span)) (uu (* u u)) (uuu (* uu u))
                              (h1 (+ (- (* 2 uuu) (* 3 uu)) 1)) (h2 (- 1 h1)) (h3 (* span (+ uuu (* -2 uu) u))) (h4 (* span (- uuu uu))))
                         (mapcar (lambda (a b c d)
                                   (mapcar (lambda (a b c d)
                                             (+ (* h1 b) (* h2 c) (* h3 (/ (- c a) (max 1 (- tc ta)))) (* h4 (/ (- d b) (max 1 (- td tb))))))
                                           a b c d))
                                 a b c d))))))
               (smooth (points)
                 ;; Four steps between every two corners.
                 (loop for (p a b q) on (append (list (first points)) points (last points))
                       while q
                       append (loop for u in '(0 0.25 0.5 0.75)
                                    collect (flet ((mix (i)
                                                     (let ((p (nth i p)) (a (nth i a)) (b (nth i b)) (q (nth i q)))
                                                       (* 0.5 (+ (* 2 a) (* u (- b p)) (* u u (+ (* 2 p) (* -5 a) (* 4 b) (- q)))
                                                                 (* u u u (+ (* 3 a) (- p) (* -3 b) q)))))))
                                              (cons (mix 0) (mix 1))))))
               (boat (c x y tilt f)
                 (let* ((long (if big 26 16)) (x (- x (floor long 2))) (crew (if big 7 4)) (scared (> (abs tilt) 0.12)))
                   (flet ((at (i) (floor (+ y (* tilt (- (floor long 2) i))))))
                     (loop for i from 0 below long
                           do (art-put c (+ x i) (at i) (cond ((< i 1) #\[) ((> i (- long 2)) #\]) (t #\_)))
                              (art-put c (+ x i) (1- (at i)) #\Space))
                     (art-put c (+ x long) (1- (at long)) #\])
                     (loop for k below crew for i = (+ 2 (floor (* k (- long 3)) crew))
                           do (art-put c (+ x i) (- (at i) 1) #\o)
                              (if scared
                                  (progn (art-put c (+ x i -1) (- (at i) 1) #\') (art-put c (+ x i 1) (- (at i) 1) #\'))
                                  (art-put c (+ x i (if (< (mod f 14) 7) 1 -1)) (at i) (if (< (mod f 14) 7) #\/ #\\)))))))
               (fuji (c)
                 (art-sprite c (if (< right 28) (- (+ mx mw) 24) (across (if big 2.35 2.12)))
                             (- (if (< right 28) my far) (if big 8 6))
                             (if big
                                 '("                  .-^-^-." "                 /^\"'^'\"\\" "               /'^ \"^' ^\"'\\"
                                   "            .-' ' ^\" '^ \" '`-." "         .-'  '  ^ ' \"  ^ '  `-." "      .-'      '    ^  '       `-."
                                   "  .--'            '    '         `--." "-'                                   `-")
                                 '("          .-^-." "         /^\"'^\\" "       /'^ \"^ '^\\" "    .-' '  ^ ' '  `-." " .-'      '         `-." "'                      `"))))
               (drop (x y vx vy life ink) (push (list x y vx vy life ink) drops)))
        (let ((still (art-still (lambda (c f) (declare (ignore f))
                                  (when (> my 4) (fuji c))
                                  ;; Flat water out to the horizon.
                                  (loop for y from far below h for gap from 0
                                        do (dotimes (i (floor w (+ 6 (* 1.5 gap))))
                                             (let ((x (floor (* w (art-rand i y))))) (bar c y x (+ x 3 (floor (* 5 (art-rand i 2)))) #\-))))
                                  (loop for (u v s) in '((2.75 .12 "-- ------- -") (2.1 .3 "--- -") (2.6 .42 "- ----")) do (art-text c (across u) (* v my) s))
                                  (art-sprite c (- w 8) (max 1 (floor my 6)) (if (> my 8) '("#####" "#~^~#" "#####") '("#~#")))))))
          (art-frames n
            (lambda (c f)
              (replace c still)
              (let* ((level (down (first (first (moment levels f t)))))
                     (points (moment poses f t))
                     (line (mapcar (lambda (p) (cons (across (car p)) (down (cdr p))))
                                   (smooth (append '((-.15 3.4)) points '((1.1 3.4))))))
                     (rough (max 0 (min 1.0 (/ (- (second (fourth points)) 1.7) -0.7))))
                     (cross (make-array h :initial-element nil)))
                ;; The sea, on both sides and under.
                (dotimes (x w)
                  (let ((y (+ level (* 0.9 (sin (- (* x 0.13) (/ (* 4 +art-turn+ f) n)))) (* 0.6 (sin (+ (* x 0.051) (/ (* 2 +art-turn+ f) n)))))))
                    (bar c (floor y) x (1+ x) (if (< (mod y 1) 0.5) #\- #\~))))
                (loop for y from (+ 2 (floor level)) below h
                      do (lay c y 0 w (nth (mod y 9) swell) (mod (floor (* (if (evenp y) 1 -1) w f) n) w)))
                ;; Gulls, who can see it coming.
                (when (> right 28)
                  (let ((flee (exp (- (expt (/ (- f 92) 18.0) 2)))))
                    (dotimes (i (if big 9 5))
                      (let ((a (+ (/ f (float n)) (art-rand i 3))))
                        (art-text c (+ (across (+ 1.7 (* 0.9 (art-rand i 1)) (* 1.6 flee))) (* 0.09 w (art-wave a 1)))
                                  (+ (* my (+ 0.25 (* 0.5 (art-rand i 2)) (* -0.5 flee))) (* 0.12 my (art-wave a 1 :laps 2)))
                                  (if (< (mod (+ f (* 5 i)) 10) 5) "\\v/" "-v-"))))))
                ;; The wave: where its outline crosses each row, and water between.
                (progn
                  (loop for ((xa . ya) (xb . yb)) on (append line (list (first line)))
                        while xb
                        unless (= ya yb)
                          do (let ((x0 xa) (y0 ya) (x1 xb) (y1 yb))
                               (when (> y0 y1) (rotatef x0 x1) (rotatef y0 y1))
                               (loop with slope = (/ (- x1 x0) (- y1 y0))
                                     for y from (max 0 (ceiling (- y0 0.5))) below (min h (ceiling (- y1 0.5)))
                                     do (push (+ x0 (* slope (- (+ y 0.5) y0))) (aref cross y)))))
                  (dotimes (y h)
                    (setf (aref cross y) (sort (aref cross y) #'<))
                    (loop for (a b) on (aref cross y) by #'cddr
                          while b
                          do (let* ((a (floor a)) (b (floor b)) (long (- b a)))
                               ;; Bands that follow the edge in front of them, so that they
                               ;; curl up the hollow as the water does.
                               (lay c y a b (nth (mod y 7) weave) (mod (+ (- long) (floor f 2)) period))
                               (when (> long 3) (art-put c (1- b) y #\:))))))
                ;; Foam along the crest and round the lip, and the fingers it ends in.
                (when (> rough 0.05)
                  (loop for ((xa . ya) (xb . yb)) on (nthcdr 5 line) for k from 0 below 28
                        while xb
                        do (let ((steps (max 1 (ceiling (max (abs (- xb xa)) (* 2 (abs (- yb ya))))))))
                             (dotimes (i steps)
                               (let* ((x (+ xa (* (/ i steps) (- xb xa)))) (y (+ ya (* (/ i steps) (- yb ya)))) (r (art-rand (+ i (* 17 k)) (floor f 3))))
                                 (when (< r (* 1.1 rough))
                                   (art-put c x y (char "\"^'\"*.,'^\"" (floor (* 10 r)))))
                                 (when (and (> k 12) (zerop (mod (+ i (* 3 k)) 3)))
                                   (dotimes (j (floor (* rough (+ 1.5 (* 2.4 (art-rand (+ i (* 5 k)) 8))))))
                                     (art-put c (+ x (* 0.7 j)) (+ y 1 j) (char "cj," (min j 2))))))))))
                ;; Spray: off the crest while it stands, up from the roof when it lands, and
                ;; over the far edge as it drains.
                (when (= f 0) (setf drops nil))
                (flet ((some-of (k) (let ((k (* k (/ (+ w h h) 170.0)))) (+ (floor k) (if (< (art-rand f 77) (mod k 1)) 1 0))))
                       (chance (i k) (art-rand (+ (* 64 f) i) k)))
                  (when (< 44 f 90)
                    (dotimes (i (some-of 3))
                      (let ((p (nth (+ 10 (floor (* 14 (chance i 1)))) line)))
                        (drop (car p) (- (cdr p) 1) (+ 0.5 (* 1.5 (chance i 2))) (- (* 0.3 (chance i 3)) 0.4) 16 #\.))))
                  (when (< 85 f 99)
                    (dotimes (i (some-of 15))
                      (drop (+ (across (+ 1.75 (* 0.35 (chance i 1)))) 0) (- my 1.5) (* (/ w 110.0) (- (* 5 (chance i 2)) 1.9))
                            (* (sqrt (/ my 14.0)) (- -0.35 (* 1.45 (chance i 3)))) 34 (char "*o\"*'" (floor (* 5 (chance i 4)))))))
                  (when (< 93 f 122)
                    (dotimes (i (some-of (* 0.45 (- 122 f))))
                      (drop (+ mx mw (* 3 (chance i 1))) (- my 1) (+ 0.1 (* 0.7 (chance i 2))) 0.25 40 (char "|!:|" (floor (* 4 (chance i 3))))))
                    ;; What is left on the roof.
                    (dotimes (i mw)
                      (when (< (art-rand i (floor f 2)) (/ (- 122 f) 24.0)) (art-put c (+ mx i) (1- my) (char "~\"^~,*" (mod (+ i f) 6)))))))
                (setf drops (loop for (x y vx vy life ink) in drops
                                  for wet = (or (>= y (- level 0.5)) (and (< mx x (+ mx mw)) (>= y (- my 0.6)) (> vy 0)))
                                  do (art-put c x y (cond (wet #\~) ((< life 5) #\') (t ink)))
                                  unless (or wet (< life 1))
                                    collect (list (+ x vx) (+ y vy) (* 0.97 vx) (+ vy (if (char= ink #\.) 0.03 0.1)) (1- life) ink)))
                (loop for y from (max 0 my) below (min h (+ my mh)) do (bar c y mx (+ mx mw) #\Space))
                (flet ((surface (x)
                         (min level (or (position-if (lambda (row) (loop for (a b) on row by #'cddr thereis (<= a x b))) cross) h))))
                  (dolist (life (list f (+ f n) (- f n)))
                    (when (<= -40 life 262)
                      (let* ((here (first (moment crew life nil))) (x (across (first here))) (half (if big 11 7)))
                        ;; Afloat they sit on the water, whatever that is doing; between the
                        ;; crest and the far side they go where they are thrown.
                        (if (< 72 life 114)
                            (let ((next (first (moment crew (+ life 3) nil))))
                              (boat c x (max 2 (down (second here)))
                                    (max -0.45 (min 0.45 (/ (- (down (second here)) (down (second next)))
                                                            (max 3 (- (across (first next)) x)))))
                                    f))
                            (let ((stern (surface (- x half))) (bow (surface (+ x half))))
                              (boat c x (max 2 (- (/ (+ stern bow) 2.0) 0.5)) (max -0.45 (min 0.45 (/ (- stern bow) (* 2.0 half)))) f)))))))))))))))

;;; A woodblock print: hairlines, wide margins, and a brush for the italics. This
;;; one is the wave, so the cursor swells.
(theme-look :page-margin 20 :tab-style "underline" :cursor-animation 150
            :backdrop "gradient" :backdrop-strength 25 :font "Maple Mono"
            :prose-font "/System/Library/Fonts/Supplemental/Iowan Old Style.ttc")
