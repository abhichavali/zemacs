;;;; dracula — sleeps all day, compiles all night
;;;;
;;;; Zeno Rocha's Dracula: eleven colours that turn up identically in a few
;;;; hundred editors, which is most of the point of it. The values below are the
;;;; published specification ones — Background #282a36, Foreground #f8f8f2 and
;;;; the nine accents — and the *assignments* are lifted from `dracula-theme.el'
;;;; rather than chosen by eye, so a buffer here looks like a buffer there.
;;;;
;;;; Dracula is the loud one. Where Modus spends its budget on contrast, Dracula
;;;; spends it on weight: `dracula-bolder-keywords' ships on and bolds keywords
;;;; and function names, `font-lock-type-face' inherits the italic builtin face,
;;;; and org's first two heading levels inherit `bold'. zemacs could not say any
;;;; of that until faces grew a weight, so this port says all of it.
;;;;
;;;;   (load-theme "dracula")
;;;;
;;;; Every face zemacs has is set below, so nothing survives from whatever was
;;;; loaded before. A face left out here is a face the previous theme still
;;;; owns — its colour *and now its weight*, which is the worse half — and that
;;;; is the whole reason the list is exhaustive and boring.
;;;;
;;;; Dired and the git status buffer have no faces of their own; they reuse
;;;; these. A directory is `type', an executable `function', a symlink `link',
;;;; a staged file `string' and an unstaged one `keyword'. So the same lines
;;;; that colour a source buffer colour those too.
;;;;
;;;; Six mappings are not upstream's own:
;;;;
;;;; * `variable' — upstream bolds `font-lock-variable-name-face' alongside
;;;;   keywords and function names. The colour is ported and the weight is not.
;;;;   Identifiers are the commonest token on a screen, and bolding them spends
;;;;   exactly the emphasis that bolding keywords was buying.
;;;; * `heading-3' — `org-level-3' is normal weight upstream and carries the
;;;;   level with `:height' instead. zemacs opens one font at one size, so the
;;;;   third level takes bold like the first two and hue does the ranking.
;;;; * `bold' and `italic' — `dracula-theme.el' leaves org's `*bold*' and
;;;;   `/italic/' to Emacs' own `bold' and `italic' faces, which carry weight
;;;;   and no colour at all. The specification does name them, so they take its
;;;;   answer: MarkupBold is orange-bold and MarkupItalic is yellow-italic.
;;;; * `punctuation' — Dracula has no font-lock face for it and Emacs draws it
;;;;   in the default foreground. So does this.
;;;; * `link' — upstream is cyan *and* underlined. zemacs does not underline,
;;;;   so the cyan carries the whole signal on its own.
;;;; * `modeline-inactive' — upstream's inactive mode line is the background
;;;;   colour itself, told apart from the buffer only by a `:box'. zemacs draws
;;;;   no box, so a bar painted that way would simply stop being a bar. It
;;;;   takes `dracula-current' (#353747) instead, the port's own darker
;;;;   current-line value, and stays visible.
;;;;
;;;; The twelve UI faces are that same file read down: `region', `hl-line' for
;;;; the cursor line, `vertical-border', `error', `warning', `tooltip' for the
;;;; panels, `line-number' with its italic slant kept. Five are the port's. The
;;;; caret takes #f8f8f0, what vim, VS Code and Sublime agree on, not upstream's
;;;; dimmer fg3; `line-number-current' upstream never defines, so the bright
;;;; foreground fills it; a search hit takes `lazy-highlight's grey, not `match's
;;;; solid yellow, which would swallow every string on it; and upstream having no
;;;; tooltip border and no one accent, those two take the comment blue and purple.
;;;;
;;;; Comments are not italic, which surprises people who expect Dracula to
;;;; italicise everything. `font-lock-comment-face' inherits `shadow', which
;;;; sets a colour and nothing else, and the specification asks for no slant
;;;; there either. The italics Dracula does ask for are on types and on markup
;;;; emphasis, and both of those are here.

(in-package :zemacs)

;;; The palette, named as `dracula-theme.el' names it.
(let (;; The official eleven
      (dracula-bg      '(0.157 0.165 0.212))  ; #282a36  spec Background
      (dracula-fg      '(0.973 0.973 0.949))  ; #f8f8f2  spec Foreground
      (dracula-comment '(0.384 0.447 0.643))  ; #6272a4  spec Comment
      (dracula-cyan    '(0.545 0.914 0.992))  ; #8be9fd
      (dracula-green   '(0.314 0.980 0.482))  ; #50fa7b
      (dracula-orange  '(1.000 0.722 0.424))  ; #ffb86c
      (dracula-pink    '(1.000 0.475 0.776))  ; #ff79c6
      (dracula-purple  '(0.741 0.576 0.976))  ; #bd93f9
      (dracula-red     '(1.000 0.333 0.333))  ; #ff5555
      (dracula-yellow  '(0.945 0.980 0.549))  ; #f1fa8c

      ;; Ground furniture. The specification gives Current Line and Selection
      ;; the same value and the port calls it `dracula-region'; `dracula-current'
      ;; is the port's own darker current-line fallback, which is the only thing
      ;; in the palette dark enough to be an inactive mode line and still a bar.
      (dracula-region  '(0.267 0.278 0.353))  ; #44475a
      (dracula-current '(0.208 0.216 0.278))  ; #353747

      ;; Two greys the official eleven do not carry. `alt-bg' is
      ;; `dracula-theme.el's own name for the one it writes gutter digits and
      ;; lazy highlights in; the caret colour has no name upstream anywhere,
      ;; only literals.
      (alt-bg          '(0.337 0.341 0.380))  ; #565761  dracula-theme.el's alt-bg
      (dracula-cursor  '(0.973 0.973 0.941))  ; #f8f8f0  the caret, every port
      )

  (apply #'set-background dracula-bg)
  (apply #'set-foreground dracula-fg)

  ;; All 22 of them. Anything skipped keeps the last theme's colour and weight.
  ;; The trailing name is the `dracula-theme.el' face the mapping came from,
  ;; with the `font-lock-' prefix and the `-face' suffix left off.
  (set-face "default"           dracula-fg)                ; #f8f8f2  default
  (set-face "keyword"           dracula-pink :bold t)      ; #ff79c6  keyword
  (set-face "function"          dracula-green :bold t)     ; #50fa7b  function-name
  (set-face "type"              dracula-cyan :italic t)    ; #8be9fd  type -> builtin
  (set-face "string"            dracula-yellow)            ; #f1fa8c  string
  (set-face "number"            dracula-purple)            ; #bd93f9  number
  (set-face "comment"           dracula-comment)           ; #6272a4  comment -> shadow
  (set-face "constant"          dracula-purple)            ; #bd93f9  constant
  (set-face "variable"          dracula-fg)                ; #f8f8f2  variable-name, unbolded
  (set-face "operator"          dracula-pink)              ; #ff79c6  operator
  (set-face "punctuation"       dracula-fg)                ; #f8f8f2  no upstream face
  (set-face "heading-1"         dracula-pink :bold t)      ; #ff79c6  org-level-1
  (set-face "heading-2"         dracula-purple :bold t)    ; #bd93f9  org-level-2
  (set-face "heading-3"         dracula-green :bold t)     ; #50fa7b  org-level-3, bolded
  (set-face "bold"              dracula-orange :bold t)    ; #ffb86c  spec MarkupBold
  (set-face "italic"            dracula-yellow :italic t)  ; #f1fa8c  spec MarkupItalic
  (set-face "link"              dracula-cyan)              ; #8be9fd  link
  (set-face "code"              dracula-green)             ; #50fa7b  org-code
  (set-face "markup"            dracula-comment)           ; #6272a4  org-document-info-keyword
  (set-face "modeline"          dracula-region)            ; #44475a  mode-line background
  (set-face "modeline-inactive" dracula-current)           ; #353747  see the header
  (set-face "modeline-text"     dracula-fg)                ; #f8f8f2  mode-line foreground

  ;; The UI 12, which a theme may leave out and this one does not. Their column
  ;; sits two past the block above: the longest name here is longer than any
  ;; name upstream needed a face for.
  (set-face "region"              dracula-region)          ; #44475a  region
  (set-face "cursor"              dracula-cursor)          ; #f8f8f0  see the header
  (set-face "current-line"        dracula-current)         ; #353747  hl-line
  (set-face "line-number"         alt-bg :italic t)        ; #565761  line-number
  (set-face "line-number-current" dracula-fg)              ; #f8f8f2  see the header
  (set-face "divider"             dracula-current)         ; #353747  vertical-border
  (set-face "error"               dracula-red)             ; #ff5555  error
  (set-face "warning"             dracula-orange)          ; #ffb86c  warning
  (set-face "match"               alt-bg)                  ; #565761  lazy-highlight
  (set-face "popup"               dracula-region)          ; #44475a  tooltip, company-tooltip
  (set-face "popup-border"        dracula-comment)         ; #6272a4  see the header
  (set-face "accent"              dracula-purple)          ; #bd93f9  see the header
  )

;;; The castle is built round the menu. A light comes on in the high window and
;;; somebody spreads a cape in it, and everything that hangs in the belfry comes
;;; out at once, across the moon and over the whole sky. He goes to see how the
;;; build is doing in the other tower. Bats and Count are home before it is light.
(theme-art (:ms 100 :full t
            :inks ("string" "comment" "line-number" "number" "keyword" "default" "error" "function")
            :colors ((".+'" "comment")))
  (let* ((w *art-width*) (h *art-height*) (line (1+ w)) (n 156))
    (destructuring-bind (mx my mw mh) *art-menu*
      (let* ((right (+ mx mw)) (half (max 3 (min 13 (floor mx 3.4)))) (small (< half 7)) (big (> mx 40))
             (lx (floor (* mx 0.45))) (rx (+ right (floor (* (- w right) 0.55))))
             (l-roof (floor (* my 0.12))) (r-roof (floor (* my 0.5)))
             (belfry (+ l-roof half 3)) (window
                                          (+ belfry (if small 1
                                                        (if big 5 3)))) (desk (+ r-roof half (if big 6 4)))
             (moon-x (+ mx (* mw 0.6))) (moon-y (* my 0.47)) (moon (* my 0.42))
             ;; Where the flock goes, as fractions of the sky: out, over, down the
             ;; far side, back along the top, and in again.
             (way (let* ((posts (append (list (list lx belfry))
                                        (list (list (+ mx (* mw 0.2)) (* my 0.45)) (list moon-x moon-y)
                                              (list (* w 0.88) (* my 0.3))
                                                                      (list (* w 0.93) (* h
                                                                                          0.55)) (list (* w 0.78) (* my 0.75)) (list moon-x (* my 0.5)) (list (* w 0.3) (* my 0.3))
                                                                      (list (* w 0.05) (* h 0.4)))
                                        (list (list lx belfry))))
                         (legs (1- (length posts))) (v (make-array 121)))
                    (dotimes (i 121 v)
                      (multiple-value-bind (leg k) (floor (* legs (/ i 120.001)))
                        (flet ((axis (get)
                                 (let ((a (funcall get (nth (max 0 (1- leg)) posts)))
                                       (b (funcall get (nth leg posts)))
                                       (c (funcall get (nth (1+ leg)
                                                            posts))) (d (funcall get
                                                                                 (nth (min legs (+ leg 2))
                                                                                      posts))))
                                   (* 0.5 (+ (* 2 b) (* k (- c a))
                                             (* k k (+ (* 2 a) (* -5 b) (* 4 c)
                                                       (- d))) (* k k k (+ (- a) (* 3 b) (* -3 c) d)))))))
                          (setf (aref v i) (cons (axis #'first) (axis #'second))))))))
             (bats (let ((all nil))
                     (dotimes (i (min 200 (floor (* w h) 38)) all)
                       ; when, and for how long
                       (push (list (+ 28 (* 36 (expt (art-rand i 1) 1.3))) (+ 62 (* 14 (art-rand i 2)))
                                   (* w 0.3 (- (art-rand i 3) 0.5)) (* my 0.9 (- (art-rand i 4) 0.5)) i)
                             all))))
             (slits nil) (still nil))
        (labels
            ((part (c ink x y lines) (let ((*art-ink* ink)) (art-sprite c x y lines)))
             (wall (c from to top)      ; battlements, and stones under them
               (let ((*art-ink* 2))
                 (loop for x from from below to
                       do (let ((k (mod x 6)))
                            (art-put c x top (if (< k 3)
                                                 #\_ #\Space)) (art-put c x (1+ top)
                                                                        (case k ((0 1 2) #\Space) (3 #\|)
                                                                          (4 #\_) (t #\|)))
                            (when (< k 3) (art-put c x (1+ top) #\Space))))))
             (stones (c x0 x1 y0 y1 seed)
               (let ((*art-ink* 3))
                 (dotimes (i (floor (* (max 0 (- x1 x0 3)) (max 0 (- y1 y0))) 14))
                   (art-text c (+ x0 1 (* (- x1 x0 4) (art-rand i seed)))
                             (+ y0 (* (- y1 y0) (art-rand
                                                  i (1+ seed)))) (if (< (art-rand i 7) 0.5) "_|" "|_")))))
             (blank (c x0 x1 y0 y1)
               (loop for y from (max 0 y0) below (min h y1) do
                     (fill c #\Space :start (+ (* y line)
                                               (max 0 x0)) :end (+ (* y line) (min w (max 0 x1))))))
             (tower (c cx half apex)
               (let ((eaves (+ apex half 1)) (*art-ink* 2))
                 (dotimes (k (1+ half))
                   (blank c (- cx k) (+ cx k 1) (+ apex k) (+ apex k 1))
                   (art-put c (- cx k) (+ apex k)
                            (if (= k 0) #\^ #\/)) (when (> k 0) (art-put c (+ cx k) (+ apex k) #\\))
                   (when (> k 2) (let ((*art-ink* 3))
                                   (art-text c (+ (- cx k) 1 (* (- (* 2 k) 3) (art-rand (+ k cx) 5)))
                                             (+ apex k) "/\\"))))
                 (blank c (- cx half) (+ cx half 1) eaves h)
                 (art-text c (- cx half) eaves
                           (concatenate 'string "\\" (make-string (1- (* 2 half)) :initial-element #\_)
                                        "/"))
                 (loop for y from (1+ eaves) below h do (art-put c (- cx half -1) y #\|)
                       (art-put c (+ cx half -1) y #\|))
                 (stones c (- cx half -1) (+ cx half -1) (1+ eaves) h cx)))
             (bat (c x y up near)
               (let ((x (floor x)) (y (floor y)))
                 ; a gap, to be seen against it
                 (when (and (< (- (abs (- x moon-x)) 3) (* 2 moon)) (< (abs (- y moon-y)) moon))
                   (blank c (- x (if near 3 2)) (+ x (if near 4 3)) y (1+ y)))
                 (let ((*art-ink* (if near 5 4)))
                   (art-text c (- x (if near 2 1)) y (if near (if up "/^v^\\" "\\_v_/")
                                                         (if up "^v^" "\\v/"))))))
             (great-bat (c x y up)
               (part c 5 (- x 8) (- y 1)
                     (if up '("|\\_    ^ ^    _/|" " \\ '--(o o)--' /" "  '-.  \\v/  .-'" "     '-' '-'")
                                             '("      _^ ^_" "  .--'(o o)'--." " /  .  \\v/  .  \\"
                                               "/_.' '-' '-' '._\\")))))
          (setf still
                (art-still
                 (lambda (c f) (declare (ignore f))
                   (loop for y from 0 below h  ; the moon, two pixels to a character
                         do (flet ((reach (y) (let ((d (- (* moon moon) (expt (- y moon-y) 2))))
                                                (if (> d 0) (* 2 (sqrt d)) 0))))
                              (let ((a (reach (- y 0.25))) (b (reach (+ y 0.25))))
                                (loop for x from (floor (- moon-x (max a b))) to
                                      (ceiling (+ moon-x (max a b)))
                                      do (let ((p (< (abs (- x moon-x)) a)) (q (< (abs (- x moon-x)) b))
                                               (*art-ink* 1))
                                           (when (or p q) (art-put
                                                            c x y (cond ((not p) #\_) ((not q) #\")
                                                                        (t #\#)))))))))
                   (dolist (sea '((-0.35 -0.3 0.28) (0.3 0.1 0.34) (-0.2 0.45 0.2) (0.45 -0.45 0.14)))
                     (destructuring-bind (dx dy r) sea
                       (loop for y from (floor (+ moon-y (* moon (- dy r)))) to (+ moon-y (* moon (+ dy r)))
                             do (let ((d (- (expt (* moon r) 2) (expt (- y (+ moon-y (* moon dy))) 2))))
                                  (when (> d 0)
                                    (loop for x from (floor (- (+ moon-x (* 2 moon dx)) (* 2 (sqrt d)))) to
                                          (+ moon-x (* 2 moon dx) (* 2 (sqrt d)))
                                          do (let ((*art-ink* 1)) (art-put c x y #\:))))))))
                   (when big
                     (tower c (floor (* w 0.05)) 7
                            (floor (* my 0.85))) (tower c (floor (* mx 0.85)) 6 (floor (* my 0.45)))
                     (tower c (+ right (floor (* (- w right) 0.16))) 6
                            (floor (* my 0.6))) (tower c (floor (* w 0.96)) 7 (floor (* my 1.0))))
                   ; the walls outside, and the ones up against the menu
                   (dolist (out (list (list 0 lx) (list rx w)))
                     (blank c (first out) (second out)
                            (+ 2 (floor (* h 0.66))) h) (wall c (first out) (second out) (floor (* h 0.66)))
                     (stones c (first out) (second out) (+ 3 (floor (* h 0.66))) h 20))
                   (dolist (in (list (list lx mx) (list right rx)))
                     (blank c (first in) (second in) my h) (stones c (first in) (second in) (1+ my) h 30))
                   (wall c lx rx (- my 2))
                   (tower c lx half l-roof) (tower c rx half r-roof)
                   (part c 2 (- lx 2) (1- belfry) '(" .-." "/   \\" "|   |"))
                   (dotimes (i (floor w 14))
                     (let ((x (floor (* w (art-rand i 8))))
                           (y (floor (+ (* h 0.7) (* h 0.26 (art-rand i 9))))))
                       (unless (or (< (- mx 4) x (+ right 2)) (and (< (abs (- x rx)) 8) (< y (+ desk 7)))
                                   (and (< (abs (- x lx)) 7) (< y (+ window 8))))
                         (push (list x y (* n (art-rand i 10))) slits)
                         (part c 2 x y '("[]"))))))))
          (art-frames n
            (lambda (c f)
              (replace c still)
              (art-stars c f n (floor (* w my) 60) " .. +." :bottom (- my 2) :seed 5)
              ;; Stars do not shine through a moon or a roof.
              (loop for y from 0 below (- my 2) for d = (- (* moon moon) (expt (- y moon-y) 2))
                    do (let* ((o (* y line)) (roof (- y l-roof)))
                         (when (> d 0) (let ((a (floor (- moon-x (* 2 (sqrt d)))))
                                             (b (floor (+ moon-x (* 2 (sqrt d)))))) (replace
                                                                                      c still :start1 (+ o a) :end1 (+ o b 1) :start2 (+ o a))))
                         (when (>= roof 0) (let ((a (max 0 (- lx (min half roof))))
                                                 (b (+ lx (min half roof)
                                                       1))) (replace c still :start1 (+ o a) :end1 (+ o b)
                                                                     :start2 (+ o a))))))
              (loop for (x y at) in slits when (< (mod (- f at) n) 60) do (part c 1 x y '("[]")))
              ;; A shred of cloud, all the way across.
              (let ((x (- (* (+ w 50) (/ f (float n))) 45)) (y (floor (* my 0.55))))
                (part c 2 x y '("     _.--~~--._      __.--." " _.-'          '~~~~'     '-._")))
              ;; The high window.
              (let ((lit (< 8 f 146)))
                (if small
                    (when lit (part c 1 (1- lx) (+ window 1)
                                    (list (if (or (< 14 f 60) (< 122 f 142)) "|\"|" "|_|"))))
                    (let* ((x (- lx 5)) (up (cond ((< f 14) 0) ((< f 20) (- f 14)) ((< f 66) 5)
                                                  ((< f 72) (- 72 f)) ((< f 118) 0) ((< f 124)
                                                                                     (- f 118)) ((< f 138)
                                                                                                 5) (t (max 0 (- 143 f))))))
                      (part c (if lit 1 2) x (1+ window)
                            '("  .-----." ".'       '." "|         |" "|         |" "|         |"
                              "|         |" "'---------'"))
                      (when (> up 0)
                        (let ((wide (or (< 25 f 46) (< 128 f 134)))
                              (look (cond ((< 46 f 56) "(  o o)") ((< 56 f 64) "(o o  )")
                                          ((= 0 (mod f 23)) "( - - )") (t "( o o )"))))
                          (loop for (ink dx text) in `((6 2 ".-^-.") (6 1 ,look)
                                                       ,@(if wide '((7 0 "\\'\\ v /'/") (7 0 " \\ \\:/ /")
                                                                    (7 0 "  '-:-'")) '((7 1 "/\\ v /\\")
                                                                                       (7 0 "|  \\:/  |") (7
                                                                                                            0 "|   :   |"))))
                                for row from 0 below up
                                do (part c ink (+ x 1 dx) (+ window 7 (- up) row) (list text))))))))
              ;; The other one, where the work is.
              (let* ((k (max 0.0 (min 1.0 (/ (- f 40) 86.0)))) (on (< 34 f 140)))
                (if small
                    (when on (part c 8 (1- rx) desk
                                   (list (if (= k 1.0) "|*|" (if (evenp (floor f 3)) "|=|" "|-|")))))
                    (let ((x (- rx 6)))
                      (part c (if on 1 2) x desk
                            '(".----------." "|          |" "|          |" "|          |" "|          |"
                              "'----------'"))
                      (when on
                        (part c 8 (+ x 2) (+ desk 1)
                              (list (if (= k 1.0) "0 errors" (subseq "> make" 0 (max 0 (min 6 (- f 35)))))))
                        (when (> k 0) (part c 8 (+ x 1) (+ desk 2)
                                            (list (concatenate 'string "["
                                                               (make-string (floor (* 8 k)) :initial-element
                                                                            #\#) (make-string (- 8
                                                                                                 (floor (* 8 k))) :initial-element #\-) "]"))))
                        (when (< 76 f 116) ; the back of a head, and two hands
                          (part c 6 (+ x 4) (+ desk 3)
                                '(".-.")) (part c 7 (+ x 2) (+ desk 4)
                                                (list (if (evenp f) "_/\\_/\\-" "-/\\_/\\_"))))))))
              ;; The colony.
              (loop for (at long dx dy i) in bats for k = (/ (- f at) long)
                    when (< 0 k 1)
                      do (let* ((post (aref way (floor (* 120 k))))
                                (apart (sin (* 3.1416
                                               (min 1.0 (* 1.0 k))))) (swing
                                                                        (* 0.12 my (sin (+ i (* 0.4 f))))))
                           (bat c (+ (car post) (* apart dx)) (+ (cdr post) (* apart (+ dy swing)))
                                (evenp (floor (+ f i) 2)) (< (mod i 7) 2))))
              (unless small
                (let ((k (/ (- f 52) 22.0)) (j (/ (- f 88) 20.0)))
                  (when (<= 0 k 1) (great-bat c (+ -12 (* k (+ w 24)))
                                              (+ (* my 0.62) (* my -0.35
                                                                (sin (* 3.1416 k)))) (evenp (floor f 3))))
                  (when (<= 0 j 1) (great-bat c (- (+ w 12) (* j (+ w 24)))
                                              (+ (* my 0.2) (* my 0.3
                                                               (sin (* 3.1416 j)))) (evenp (floor f 3))))))
              (loop for y from my below (min h (+ my mh))
                    do (fill c #\Space :start (+ mx (* y line)) :end (+ right (* y line)))))))))))

;;; A castle: dark in the corners, tabs like tombstones, a cursor that comes and
;;; goes.
(theme-look :border-width 2 :tab-style "folder" :cursor-animation 90
            :cursor-blink "fade" :backdrop "vignette" :backdrop-strength 30
            :prose-font "/System/Library/Fonts/Supplemental/Baskerville.ttc")
