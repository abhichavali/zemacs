;;;; tokyo-night — neon rain on the last train home
;;;;
;;;; Tokyo Night began as a VS Code theme and reached everybody else through
;;;; `folke/tokyonight.nvim', which is where the palette below comes from: the
;;;; `night' variant is the shared `storm' palette with the ground dropped to
;;;; #1a1b26. The values are the published ones, not approximations, and the
;;;; assignments follow folke's own highlight groups and bbatsov's Emacs port
;;;; `tokyo-night-emacs', which agree almost everywhere — keywords Magenta,
;;;; functions Blue, types Cyan, strings Green, constants and numbers Orange,
;;;; operators the pale cyan folke calls `blue5'.
;;;;
;;;; folke's names use underscores; they are spelled with hyphens here and are
;;;; otherwise his.
;;;;
;;;; Load it from your init.lisp — these are ordinary top-level forms, so
;;;; loading the file *is* applying the theme:
;;;;
;;;;   (load-theme "tokyo-night")
;;;;
;;;; Every face zemacs has is set below, so nothing survives from whatever was
;;;; loaded before. A face left out here is a face the previous theme still
;;;; owns — and since faces carry weight now as well as colour, it is a face
;;;; that keeps the previous theme's *bold* too, which is the worse half of the
;;;; bug. That is the whole reason the list is exhaustive and boring.
;;;;
;;;; Dired and the git status buffer have no faces of their own; they reuse
;;;; these. A directory is `type', an executable `function', a symlink `link',
;;;; a staged file `string' and an unstaged one `keyword'. So the same 22 lines
;;;; that colour a source buffer colour those too.
;;;;
;;;; On weight: five faces are bold and three are italic. Tokyo Night is the
;;;; more opinionated of the two themes shipped here about slant — both
;;;; `tokyonight.nvim' and the Emacs port italicise comments *and* keywords by
;;;; default (`styles.keywords', `tokyo-night-italic-keywords'), and that is
;;;; kept, because it is most of what the theme looks like in the wild. Neither
;;;; upstream bolds anything in font-lock, so keyword, type and function are
;;;; carried by hue here as they are there. The bold goes to structure: folke
;;;; sets every markdown heading `bold = true' and bbatsov every `outline-N'
;;;; `:weight bold', and the modeline joins them for the reason below.
;;;;
;;;; Four mappings are not Tokyo Night's own:
;;;;
;;;; * `heading-1' through `heading-3' — folke has two answers and they disagree.
;;;;   His markdown headings walk a rainbow whose first three entries are Blue,
;;;;   Yellow and Green; bbatsov's `outline-1..3' walk a blue ramp, #89ddff to
;;;;   #61bdf2 to #7aa2f7, of which the middle value is the port's own and is
;;;;   not in folke's palette at all. zemacs has exactly three heading faces
;;;;   rather than eight, and three near-identical blues in a row would name
;;;;   nothing, so the rainbow wins and the ramp is dropped.
;;;; * `modeline' and `modeline-inactive' — folke draws both statuslines on
;;;;   `bg_dark' and tells them apart by foreground, `fg_dark' against
;;;;   `fg_gutter'. zemacs writes both bars with one `modeline-text', so the
;;;;   difference has to live in the bar: `bg_highlight' raises the focused one
;;;;   off the buffer and `bg_dark' sinks the rest into it, which is the same
;;;;   thing `set-modeline-relief' is drawing in bevel.
;;;; * `modeline-text' — bold, and folke's `fg' rather than the dimmer
;;;;   `fg_sidebar' he uses for the bar. Emacs bolds the parts of the mode line
;;;;   that carry the information (`mode-line-buffer-id', `mode-line-emphasis')
;;;;   and leaves the rest plain; with a single face for the whole bar the
;;;;   choice is all or nothing.
;;;; * `code' and `link' — upstream splits `=verbatim=' from `~code~' and zemacs
;;;;   does not: bbatsov gives `org-verbatim' Green and `org-code' the bright
;;;;   teal his port calls `teal' and folke calls `green1'. The one face takes
;;;;   `green1', because Green is already `string' and, more to the point,
;;;;   because `link' has to keep folke's `teal' (#1abc9c, his `@markup.link')
;;;;   and the two would have collided the other way round.
;;;;
;;;; `variable' is `fg', which is not a deviation but is worth saying out loud:
;;;; both upstreams leave a plain identifier in the body colour and paint only
;;;; the ones that are something in particular — a property, a parameter, a
;;;; builtin. The theme is vivid because of what it marks, not because it marks
;;;; everything.
;;;;
;;;; The twelve UI faces a theme may leave out are set below too, nearly all
;;;; straight off a folke group — Visual, CursorLine, LineNr, Cursor, Search,
;;;; ErrorMsg, WarningMsg. `popup' is `bg_popup', sunk below the buffer rather
;;;; than raised off it, one face for the several floats and menus folke draws
;;;; on `bg_dark', as `accent' is one Blue where he spends an accent per element.
;;;; Three are the port's own: `divider' and `popup-border' share `fg_gutter',
;;;; his `border' #15161e being lost as a rule and his `border_highlight' too
;;;; loud a cyan on every panel; and the gutter digit under point drops his bold.

(in-package :zemacs)

;;; The palette, named as folke names it.
(let (;; Grounds
      (bg           '(0.102 0.106 0.149))  ; #1a1b26
      (bg-dark      '(0.086 0.086 0.118))  ; #16161e
      (bg-highlight '(0.161 0.180 0.259))  ; #292e42
      (bg-visual    '(0.157 0.204 0.341))  ; #283457  blue0 at 40% on the ground

      ;; Foregrounds
      (fg           '(0.753 0.792 0.961))  ; #c0caf5
      (fg-dark      '(0.663 0.694 0.839))  ; #a9b1d6
      (comment      '(0.337 0.373 0.537))  ; #565f89
      (fg-gutter    '(0.231 0.259 0.380))  ; #3b4261

      ;; Accents
      (blue         '(0.478 0.635 0.969))  ; #7aa2f7
      (blue0        '(0.239 0.349 0.631))  ; #3d59a1
      (blue5        '(0.537 0.867 1.000))  ; #89ddff
      (cyan         '(0.490 0.812 1.000))  ; #7dcfff
      (magenta      '(0.733 0.604 0.969))  ; #bb9af7
      (orange       '(1.000 0.620 0.392))  ; #ff9e64
      (yellow       '(0.878 0.686 0.408))  ; #e0af68
      (green        '(0.620 0.808 0.416))  ; #9ece6a
      (green1       '(0.451 0.855 0.792))  ; #73daca  (bbatsov's port calls this `teal')
      (teal         '(0.102 0.737 0.612))  ; #1abc9c
      (red1         '(0.859 0.294 0.294))  ; #db4b4b
      )

  (apply #'set-background bg)
  (apply #'set-foreground fg)

  ;; All 22 of them. Anything skipped keeps the last theme's colour and weight.
  (set-face "default"           fg)                    ; #c0caf5  `default'
  (set-face "keyword"           magenta  :italic t)    ; #bb9af7  `font-lock-keyword-face'
  (set-face "function"          blue)                  ; #7aa2f7  `font-lock-function-name-face'
  (set-face "type"              cyan)                  ; #7dcfff  `font-lock-type-face'
  (set-face "string"            green)                 ; #9ece6a  `String'
  (set-face "number"            orange)                ; #ff9e64  `Number'
  (set-face "comment"           comment  :italic t)    ; #565f89  `Comment'
  (set-face "constant"          orange)                ; #ff9e64  `Constant'
  (set-face "variable"          fg)                    ; #c0caf5  `@variable'
  (set-face "operator"          blue5)                 ; #89ddff  `@operator'
  (set-face "punctuation"       fg-dark)               ; #a9b1d6  `font-lock-delimiter-face'
  (set-face "heading-1"         blue     :bold t)      ; #7aa2f7  `@markup.heading.1'
  (set-face "heading-2"         yellow   :bold t)      ; #e0af68  `@markup.heading.2'
  (set-face "heading-3"         green    :bold t)      ; #9ece6a  `@markup.heading.3'
  (set-face "bold"              fg       :bold t)      ; #c0caf5  folke's `Bold'
  (set-face "italic"            fg       :italic t)    ; #c0caf5  folke's `Italic'
  (set-face "link"              teal)                  ; #1abc9c  `@markup.link'
  (set-face "code"              green1)                ; #73daca  `org-code'
  (set-face "markup"            comment)               ; #565f89  `org-meta-line'
  (set-face "modeline"          bg-highlight)          ; #292e42  bar, current window
  (set-face "modeline-inactive" bg-dark)               ; #16161e  bar, other windows
  (set-face "modeline-text"     fg       :bold t)      ; #c0caf5  what is written on it

  ;; The other twelve, which a theme may leave out and this one does not.
  (set-face "region"              bg-visual)           ; #283457  `Visual'
  (set-face "cursor"              fg)                  ; #c0caf5  `Cursor', the block
  (set-face "current-line"        bg-highlight)        ; #292e42  `CursorLine'
  (set-face "line-number"         fg-gutter)           ; #3b4261  `LineNr'
  (set-face "line-number-current" orange)              ; #ff9e64  `CursorLineNr', unbolded
  (set-face "divider"             fg-gutter)           ; #3b4261  see the header
  (set-face "error"               red1)                ; #db4b4b  `ErrorMsg', `DiagnosticError'
  (set-face "warning"             yellow)              ; #e0af68  `WarningMsg', `DiagnosticWarn'
  (set-face "match"               blue0)               ; #3d59a1  `Search', folke's `bg_search'
  (set-face "popup"               bg-dark)             ; #16161e  `Pmenu', `NormalFloat'
  (set-face "popup-border"        fg-gutter)           ; #3b4261  see the header
  (set-face "accent"              blue)                ; #7aa2f7  selection bars, kind chips, the rule
  )

;;; The last train, in the rain. One passenger has waited for it on the roof of
;;; the menu, and boards; another runs the whole length of the line for it, and
;;; the doors shut in his face. He puts his umbrella up and waits, and so is the
;;; one who is waiting when the picture comes round.
(theme-art (:ms 90 :full t
            ;; A sign each, and the last for a tube that is out.
            :inks ("error" "string" "keyword" "link" "constant" "line-number")
            :colors (("|" "function") ("'.:" "comment") ("#" "line-number") ("~" "operator") (",\"" "type")
                     ("ABCDEFGHIJKLMNOPQRSTUVWXYZ" "keyword") ("abcdefghijklmnopqrstuvwxyz" "string")
                     ("0123456789" "link") ("%-" "heading-2") ("&" "constant") ("=[]" "type") ("*" "error")
                     ("@()/\\_^!" "default")))
  (destructuring-bind (mx my mw mh) *art-menu*
    (let* ((w *art-width*) (h *art-height*) (n 160) (right (+ mx mw)) (px (+ mx (floor mw 2)))
           (scale (cond ((< my 10) 0) ((< h 45) 1) (t 2))) (deck (1- my)) (street (- h 2))
           (long (aref #(20 28 40) scale)) (tall (aref #(4 6 8) scale)) (cars (if (= scale 2) 4 3))
           (stop (- px (* long 3/2))) (left (floor (* mx 0.42))) (edge (- w left))
           (train (loop for gap from 0 to 3
                        collect
                        ;; The rows of the whole train, its doors GAP cells open: one car,
                        ;; copied, and then somebody in some of the windows.
                        (loop for r below tall
                              for glass = (< 0 r (- tall (if (= scale 0) 2 3)))
                              collect
                              (let ((line (make-string (* cars long) :initial-element #\Space))
                                    (mid (floor long 2)) (end (1- long)) (leaf (+ scale 2)))
                                (cond ((= r 0) (fill line #\_ :start 2 :end (- end 1)))
                                      ((= r (1- tall))
                                       (dolist (wheel (list 3 7 (- end 9) (- end 5))) (replace line "(@)" :start1 wheel)))
                                      (t (if glass
                                             (loop for k from 1 below end by 5 do (fill line #\% :start k :end (min end (+ k 4))))
                                             (fill line #\= :start 1 :end end))
                                         (setf (char line 0) #\[ (char line end) #\])
                                         (fill line #\Space :start (- mid leaf gap 1) :end (+ mid leaf gap 1))
                                         (setf (char line (- mid leaf 1)) #\[ (char line (+ mid leaf)) #\]
                                               (char line (- mid gap 1)) #\] (char line (+ mid gap)) #\[)))
                                (loop for car from 1 below cars do (replace line line :start1 (* car long) :end2 long))
                                (when (= r 1)
                                  (loop for k from 3 below (* cars long) by 5
                                        when (and (char= (char line k) #\%) (< (art-rand k 2) 0.3)) do (setf (char line k) #\@)))
                                line))))
           (drops (loop for i below (floor (* w (if (= scale 2) 2.6 2.2)))
                        for near = (< (mod i 5) (if (= scale 2) 3 2))
                        collect (list near (floor (* w (art-rand i 1))) (art-rand i 2)
                                      (floor (* n (+ (if near 1.7 0.9) (* 0.5 (art-rand i 3)))) (+ h 6)))))
           (signs (loop for (word side at top) in '(("RAMEN" 0 0.8 0.12) ("hotel" 0 0.25 0.5) ("KARAOKE" 1 0.2 0.2) ("open 24" 1 0.72 0.55) ("SAKE" 0 0.62 0.74))
                        for x = (+ (if (= side 0) 2 (+ edge 2)) (* 4 (floor (* left at) 4))) for y = (floor (* h top))
                        when (> left 8) collect (list word x (if (<= (- y 2) deck (+ y (length word) 1)) (+ deck 3) y)))))
      (labels ((bar (c y x0 x1 ch)
                 (let ((x0 (max 0 x0)) (x1 (min w x1)))
                   (when (and (< -1 y h) (< x0 x1)) (fill c ch :start (+ x0 (* y (1+ w))) :end (+ x1 (* y (1+ w)))))))
               (copy (c y x line)
                 (let ((from (max 0 (- x))) (to (min (length line) (- w x))))
                   (when (and (< -1 y h) (< from to))
                     (replace c line :start1 (+ x from (* y (1+ w))) :start2 from :end2 to))))
               (tower (c x0 x1 top seed near)
                 (loop for y from (max 0 top) below street
                       do (bar c y x0 x1 #\Space)
                          (if (= y top)
                              (bar c y x0 x1 #\#)
                              (progn
                                (unless near (art-put c (1- x1) y #\:))
                                (when near (art-put c x0 y #\#) (art-put c (1- x1) y #\#))
                                (when (oddp (- y top))
                                  (loop for x from (+ x0 2) below (- x1 2) by (if near 4 3)
                                        for luck = (if (and (< mx x right) (< my y (+ my mh))) 1 (art-rand (+ seed x) y))
                                        do (if near
                                               (art-text c x y (if (< luck 0.3) "%%" "::"))
                                               (when (< luck 0.55) (art-put c x y (if (< luck 0.07) #\- #\.))))))))))
               (where (f)
                 (floor (cond ((< f 50) (+ stop (* (- w stop -12) (expt (/ (- 50 (max f 14)) 36.0) 2))))
                              ((< f 86) stop)
                              (t (- stop (* (+ stop (* cars long) 6) (expt (/ (min 34 (- f 86)) 34.0) 2)))))))
               (figure (c x lines)
                 ;; Cut out of whatever is behind, a cell all round.
                 (loop with x0 = (- x (floor (length (first lines)) 2)) for line in lines for y from (- deck (length lines))
                       for a = (position #\Space line :test-not #'char=) for b = (position #\Space line :test-not #'char= :from-end t)
                       do (when a (bar c y (+ x0 a -1) (+ x0 b 2) #\Space) (art-text c (+ x0 a) y (subseq line a (1+ b))))))
               (waiting (c x f)
                 (let ((tap (< (mod f 20) 3)))
                   (figure c x (case scale
                                 (0 '(" _/^\\_ " "(__|__)" "  @|   " " /&\\   "))
                                 (1 (list "  _/^\\_  " " (__|__) " "   @|    " "  /&\\    " (if tap "  / _    " "  / \\    ")))
                                 (t (list "     __^__     " "  __/  |  \\__  " " (_____|_____) " "     @@|       " "     @@|       " "    /&&/       "
                                          "    &&&&       " "     ||        " (if tap "    _/ _       " "    _/\\_       ")))))))
               (walking (c x f back)
                 (let ((step (mod (floor f 2) 2)))
                   (figure c x (case scale
                                 (0 (if (= step 0) '("  @ /" "/&&/ " "/ \\_ ") '("  @ /" " &&/ " " )>  ")))
                                 (1 (if (= step 0) '("  @  /" " /&\\/ " "/ &   " "_/ \\_ ") '("  @  /" "  &\\/ " "  &   " "  )\\  ")))
                                 (t (if (= step 0)
                                        '("     @@  /" "     @@ / " "  __&&&/  " " /  &&    " "   &&&    " "  _/ \\__  " " /     \\_ ")
                                        '("     @@  /" "     @@ / " "    &&&/  " "   \\&&    " "   &&&    " "    \\\\    " "  __/ )   ")))))
                   back))
               (standing (c x arms)
                 ;; Arms up at a train that is going, then down.
                 (figure c x (case scale
                               (0 (if arms '("\\@/" " & " "/ \\") '(" @ " "/&\\" "/ \\")))
                               (1 (if arms '(" \\@/ " "  &  " "  &  " " / \\ ") '("  _  " " (@  " " /&\\ " " / \\ ")))
                               (t (if arms
                                      '(" \\ @@ / " "  \\@@/  " "   &&   " "   &&   " "   &&   " "   ||   " "  _/\\_  ")
                                      '("        " "   __   " "  (@@   " "  /&&\\  " " / && \\ " "   ||   " "  _/\\_  ")))))))
        (let* ((city (lambda (c f) (declare (ignore f))
                       ;; Far away, all windows; then the line, on its legs; then the
                       ;; two towers at the edges, which the train goes behind.
                       (loop for x = -3 then (+ x wide 1) for k from 0 while (< x w)
                             for wide = (+ 8 (floor (* (if (= scale 2) 14 8) (art-rand k 9))))
                             do (tower c x (+ x wide) (floor (* h (+ 0.1 (* 0.32 (art-rand k 8))))) k nil))
                       (loop for x from (- mx 8) downto left by 16 do (loop for y from my below street do (art-text c x y "##")))
                       (loop for x from (+ right 6) below edge by 16 do (loop for y from my below street do (art-text c x y "##")))
                       (when (>= deck 0) (bar c deck 0 w #\=) (when (> mx 9) (bar c my 0 w #\#)))
                       (when (> left 4)
                         (tower c 0 left (floor h 12) 40 t)
                         (tower c edge w (floor h 6) 41 t))))
               (still (art-still city)))
          (art-frames n
            (lambda (c f)
              (replace c still)
              (let* ((x (where f)) (gap (cond ((< f 53) 0) ((< f 56) (- f 52)) ((< f 78) 3) ((< f 81) (- 80 f)) (t 0)))
                     (roof (- deck tall)) (here (< 14 f 122)))
                (when here
                  (loop for line in (nth gap train) for y from roof do (copy c y x line))
                  ;; Its lamp, a good way ahead of it.
                  (when (< f 50)
                    (loop for k from 2 below (if (= scale 0) 14 26) by 2 do (art-put c (- x k) (- deck 2) #\-)))
                  (when (> left 4)
                    (loop for y from (max 0 roof) below deck
                          do (replace c still :start1 (* y (1+ w)) :end1 (+ left (* y (1+ w))) :start2 (* y (1+ w)))
                             (replace c still :start1 (+ edge (* y (1+ w))) :end1 (+ w (* y (1+ w))) :start2 (+ edge (* y (1+ w)))))))
                ;; Rain. It stops at whatever is under it, and jumps.
                (loop for (near dx phase laps) in drops
                      do (let* ((dry (and (< (abs (- dx px)) (if (= scale 2) 7 4)) (or (< f 57) (> f 125))))
                             (y (- (floor (* (+ h 6) (mod (+ phase (/ (* f laps) (float n))) 1.0))) 3))
                                (floor (cond (dry (- deck (aref #(4 5 9) scale)))
                                          ((and here (< x dx (+ x (* cars long))) (< left dx edge)) roof)
                                             ((< (- mx 2) dx (1+ right)) deck)
                                             (t (1- h)))))
                           (cond ((< y floor)
                                  (if near (dotimes (r (if (= scale 2) 3 2)) (when (< (+ y r) floor) (art-put c dx (+ y r) #\|)))
                                      (art-put c dx y #\')))
                                 ((and near (< y (+ floor 3))) (art-text c (1- dx) (1- floor) (if (= y floor) "\",\"" ", ,")))
                                 ((and near (< y (+ floor 5))) (art-text c (- dx 2) (1- floor) ".   .")))))
                ;; The board, which has the last word.
                (when (> roof 1)
                  (let ((text (cond ((< f 88) " LAST TRAIN 23:58 ") ((< f 92) " ##### ##### ##### ") ((< f 150) " NEXT TRAIN 05:02 ") (t " LAST TRAIN 23:58 "))))
                    (when (or (< f 146) (> f 149) (oddp f))
                      (art-text c (- px 9) (floor roof 3) text))))
                ;; The one who gets on,
                (cond ((< f 57) (waiting c px f))
                      ((< f 66) (standing c px nil))
                      ((< f 72) (figure c px (aref #(("@" "&" " ") ("@" "&" "&" " ") ("@@" "&&" "&&" "||" "  ")) scale))))
                (when (<= 72 f 121) (art-text c (- (+ x (floor (* long 3/2))) scale 4) (1+ roof) (if (< (mod f 6) 3) "@/" "@_")))
                ;; and the one who does not.
                (when (> f 48)
                  (let ((at (min px (floor (- px (* (+ px 6) (/ (- 88 f) 38.0)))))))
                    (cond ((< f 88) (walking c at f nil))
                          ((< f 108) (standing c px (< (mod f 8) 5)))
                          ((< f 126) (standing c px nil))
                          (t (waiting c px f)))))
                ;; Signs, one with a letter that is going and one that is nearly gone.
                (loop for (word sx sy) in signs for k from 0
                      do (loop for ch across word for y from sy
                               for i from 0
                               for out = (or (and (= k 0) (= i 3) (< (art-rand (floor f 3) 5) 0.5))
                                             (and (= k 2) (< (art-rand (floor f 2) 6) 0.12)))
                               do (bar c y (1- sx) (+ sx 2) #\Space)
                                  (let ((*art-ink* (if out 6 (1+ k)))) (art-text c (1- sx) y (format nil "[~a]" ch)))))
                ;; People with umbrellas, down in the street, minding their own business.
                (dotimes (i (max 3 (floor w 24)))
                  (let* ((way (if (evenp i) 1 -1)) (span (+ w 12))
                         (at (- (mod (floor (+ (* span (art-rand i 7)) (* way span (1+ (mod i 2)) (/ f (float n) 1.0)))) span) 6)))
                    (art-sprite c at (- street 3) (if (< (mod f 6) 3) '(" _^_ " "(___)" "  &  " " / \\ ") '(" _^_ " "(___)" "  &  " "  |  ")))))
                ;; And off the ends of the roof.
                (loop for y from my below (min street (+ my mh))
                      do (when (< (mod (- (* 2 f) y) 5) 2)
                           (art-put c (1- mx) y #\|) (art-put c right (max my (1- y)) #\|)))
                (bar c (1- h) 0 w #\Space)
                (loop for k from 0 below w by 9
                      do (bar c (1- h) (+ k (floor (* 3 (art-wave (+ (/ f (float n)) (art-rand k 1)) 1 :laps 4)))) (+ k 5) #\~))
                ;; The signs again, in the wet.
                (loop for (nil sx) in signs for k from 1
                      do (let ((*art-ink* k)) (art-text c (+ sx -2 (round (art-wave (+ f (* 9 k)) n :laps 6))) (1- h) "~~~~~")))
                (loop for y from (max 0 my) below (min h (+ my mh)) do (bar c y mx right #\Space))))))))))

;;; Neon on a wet street: panels lit in the accent, a line under the tab like a line
;;; map.
(theme-look :shadow-strength 45 :shadow-style "glow" :tab-style "underline"
            :current-line-style "edge" :indent-guides "dots")
