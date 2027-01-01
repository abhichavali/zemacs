;;;; nord — quiet snow, and nobody else awake
;;;;
;;;; Arctic Ice Studio's Nord, ported from `nord-theme.el'. Nord is not a
;;;; sixteen-colour dark theme that happens to be blue; it is four named groups
;;;; — Polar Night (nord0–nord3, the grounds), Snow Storm (nord4–nord6, the
;;;; foregrounds), Frost (nord7–nord10, the cool accents) and Aurora
;;;; (nord11–nord15, the warm ones) — and the port keeps the numbering so every
;;;; line below can be checked against the published spec without translation.
;;;;
;;;;   (load-theme "nord")
;;;;
;;;; This one is deliberately not vibrant. Nord's whole argument is a narrow
;;;; hue range and low saturation, and upstream uses weight about as sparingly:
;;;; `nord-theme.el' bolds exactly one font-lock face (the preprocessor, which
;;;; zemacs has no equivalent for), leaves comments upright, and reserves its
;;;; emphasis for org headings. That restraint is ported rather than corrected.
;;;; If you want a screen that shouts, one of the other themes in this directory
;;;; is the one you want; this is the one for a long afternoon.
;;;;
;;;; Every face zemacs has is set below, so nothing survives from whatever was
;;;; loaded before. A face left out here is a face the previous theme still
;;;; owns — its colour *and now its weight*, which is the worse half — and that
;;;; is the whole reason the list is exhaustive and boring. It also matters more
;;;; for this theme than for any other: load Nord after a loud theme, miss a
;;;; face, and the one thing left bold is the thing Nord was never going to
;;;; emphasise.
;;;;
;;;; Dired and the git status buffer have no faces of their own; they reuse
;;;; these. A directory is `type', an executable `function', a symlink `link',
;;;; a staged file `string' and an unstaged one `keyword'. So the same lines
;;;; that colour a source buffer colour those too.
;;;;
;;;; Repeated colours below are upstream's doing, not an oversight: `keyword',
;;;; `constant' and `operator' are all nord9, and `default', `variable' and
;;;; `punctuation' are all nord4, because `nord-keyword', `nord-operator' and
;;;; `nord-punctuation' resolve that way in `nord-theme.el'.
;;;;
;;;; Four mappings are not upstream's own:
;;;;
;;;; * `comment' — the numbered palette has no comment colour. Upstream once
;;;;   computed one by brightening nord3 and, since 0.4.0, simply ships the
;;;;   brightened value: #616e88. It is bound below as `nord-comment' next to
;;;;   the numbers so the deviation is visible rather than smuggled in. Plain
;;;;   nord3 on nord0 is under 2:1 and is not a colour to read prose in.
;;;; * `markup' — upstream paints org's metadata keywords in nord3, which has
;;;;   the same problem for the same reason. zemacs draws markup on the buffer
;;;;   ground, so it takes the brightened comment colour instead — the answer
;;;;   Nord itself reached for when it hit this.
;;;; * `heading-1/2/3' — upstream grades them extra-bold, bold, semi-bold.
;;;;   zemacs has one bold, so all three take it and the level is carried by
;;;;   hue, which is what upstream is doing anyway: nord7, nord8, nord9 walking
;;;;   down Frost.
;;;; * `link' — Nord's `link' face is underline with no colour at all, and
;;;;   zemacs does not underline. It takes nord8, which is the colour Nord uses
;;;;   for `button', `org-date' and `org-footnote', i.e. for the things that are
;;;;   somewhere you can go.
;;;;
;;;; The twelve UI faces are `nord-theme.el' where it has one: nord2 `region'
;;;; and `divider', nord4 `cursor', nord1 `hl-line', nord3 `linum', nord11 and
;;;; nord13 the diagnostics, upright where upstream bolds them. Three are the
;;;; port's: `line-number-current', which upstream never separates, takes
;;;; nord4; `match' takes nord3, a rung past the selection, isearch being nord0
;;;; on nord8, a pairing and not a band; and one `popup' stands for several
;;;; tooltip groups, so it drops off their nord2, already `region', to nord1,
;;;; `popup-border' nord3. One `accent' covers a per-element one: nord8.

(in-package :zemacs)

;;; The palette, numbered as the Nord spec numbers it.
(let (;; Polar Night — the grounds
      (nord0        '(0.180 0.204 0.251))  ; #2e3440
      (nord1        '(0.231 0.259 0.322))  ; #3b4252
      (nord2        '(0.263 0.298 0.369))  ; #434c5e
      (nord3        '(0.298 0.337 0.416))  ; #4c566a

      ;; Snow Storm — the foregrounds
      (nord4        '(0.847 0.871 0.914))  ; #d8dee9
      (nord5        '(0.898 0.914 0.941))  ; #e5e9f0
      (nord6        '(0.925 0.937 0.957))  ; #eceff4

      ;; Frost — the cool accents
      (nord7        '(0.561 0.737 0.733))  ; #8fbcbb
      (nord8        '(0.533 0.753 0.816))  ; #88c0d0
      (nord9        '(0.506 0.631 0.757))  ; #81a1c1
      (nord10       '(0.369 0.506 0.675))  ; #5e81ac

      ;; Aurora — the warm ones
      (nord11       '(0.749 0.380 0.416))  ; #bf616a
      (nord12       '(0.816 0.529 0.439))  ; #d08770
      (nord13       '(0.922 0.796 0.545))  ; #ebcb8b
      (nord14       '(0.639 0.745 0.549))  ; #a3be8c
      (nord15       '(0.706 0.557 0.678))  ; #b48ead

      ;; Not a numbered colour: `nord-theme.el' brightens nord3 by ten percent
      ;; for comments, because nord3 on nord0 is not legible enough to read.
      (nord-comment '(0.380 0.431 0.533))  ; #616e88
      )
  ;; Nord numbers sixteen colours and zemacs spends twelve of them. The rest are
  ;; bound anyway so the palette above can be read straight down against the
  ;; spec; a list with gaps in it is a list nobody can check. Unspent are nord5
  ;; and nord6, the two brighter snows, which have nothing to be brighter than
  ;; nord4 for here; nord10, the dark end of Frost, which upstream keeps for the
  ;; preprocessor; and nord12, which it keeps for escapes and deprecation.
  (declare (ignorable nord5 nord6 nord10 nord12))

  (apply #'set-background nord0)
  (apply #'set-foreground nord4)

  ;; All 22 of them. Anything skipped keeps the last theme's colour and weight.
  ;; The trailing name is the `nord-theme.el' face the mapping came from, with
  ;; the `font-lock-' prefix and the `-face' suffix left off.
  (set-face "default"           nord4)             ; #d8dee9  default
  (set-face "keyword"           nord9)             ; #81a1c1  keyword
  (set-face "function"          nord8)             ; #88c0d0  function-name
  (set-face "type"              nord7)             ; #8fbcbb  type
  (set-face "string"            nord14)            ; #a3be8c  string
  (set-face "number"            nord15)            ; #b48ead  nord-numeric
  (set-face "comment"           nord-comment)      ; #616e88  comment, upright
  (set-face "constant"          nord9)             ; #81a1c1  constant
  (set-face "variable"          nord4)             ; #d8dee9  variable-name
  (set-face "operator"          nord9)             ; #81a1c1  nord-operator
  (set-face "punctuation"       nord4)             ; #d8dee9  nord-punctuation
  (set-face "heading-1"         nord7 :bold t)     ; #8fbcbb  org-level-1
  (set-face "heading-2"         nord8 :bold t)     ; #88c0d0  org-level-2
  (set-face "heading-3"         nord9 :bold t)     ; #81a1c1  org-level-3
  (set-face "bold"              nord4 :bold t)     ; #d8dee9  bold, weight only
  (set-face "italic"            nord4 :italic t)   ; #d8dee9  italic, slant only
  (set-face "link"              nord8)             ; #88c0d0  see the header
  (set-face "code"              nord7)             ; #8fbcbb  org-code
  (set-face "markup"            nord-comment)      ; #616e88  see the header
  (set-face "modeline"          nord3)             ; #4c566a  mode-line background
  (set-face "modeline-inactive" nord1)             ; #3b4252  mode-line-inactive bg
  (set-face "modeline-text"     nord8)             ; #88c0d0  mode-line foreground

  ;; The UI 12, which a theme may leave out. This one cannot afford to.
  (set-face "region"              nord2)           ; #434c5e  region, default
  (set-face "cursor"              nord4)           ; #d8dee9  cursor
  (set-face "current-line"        nord1)           ; #3b4252  hl-line
  (set-face "line-number"         nord3)           ; #4c566a  linum
  (set-face "line-number-current" nord4)           ; #d8dee9  see the header
  (set-face "divider"             nord2)           ; #434c5e  vertical-border
  (set-face "error"               nord11)          ; #bf616a  error, upright
  (set-face "warning"             nord13)          ; #ebcb8b  warning, upright
  (set-face "match"               nord3)           ; #4c566a  see the header
  (set-face "popup"               nord1)           ; #3b4252  see the header
  (set-face "popup-border"        nord3)           ; #4c566a  see the header
  (set-face "accent"              nord8)           ; #88c0d0  see the header
  )

;;; Heavy snow, a forest either side, and one chimney. A small person comes up
;;; it with a lantern and a broom, does the whole roof, tips the lot off the end,
;;; and has a look at the sky, which has not stopped. Then he goes back down, and
;;; by the time the picture starts again there is nothing to show he was here.
(theme-art (:ms 120 :full t
            :inks ("error" "default" "keyword" "warning" "type" "string" "line-number" "comment")
            :colors (("*" "default") ("+" "type") (".'" "comment")))
  (let* ((w *art-width*) (h *art-height*) (n 152))
    (destructuring-bind (mx my mw mh) *art-menu*
      (let* ((right (+ mx mw)) (size (if (< my 8) :small :usual))
             (deep (max 1.2 (min 3.4 (* 0.22 my)))) ; how much a night brings
             ;; Two steps of him and one of him looking up: the middle column, the rows
             ;; that are hat, where his coat starts and stops, and then the drawings.
             (him (ecase size
                    (:small '(3 2 1 6 (("  /\\" " /__\\" "('o')__" " u u   \\;")
                                       ("  |\\" " /__\\" "('o')___"
                                          " uu     \\;") ("  _" " (__\\" "('o')__" " u u   \\;"))))
                    (:usual '(9 4 5 14
                              (("         ," "        / \\" "       /   \\" "      /_____\\"
                                  "     ( '.o.' )" "  .--/'.._..'\\__" " [*] |_______|  \\" "      (_) (_)    \\;;")
                               ("        ," "        |\\" "       /  '." "      /_____\\" "     ( '.o.' )"
                                  "  .--/'.._..'\\___" " [*] |_______|   \\" "     (_)  (_)     \\;;")
                               ("" "    ,_" "     \\'-._" "      \\___'-." "     ( .o. ')"
                                   "  .--/'.._..'\\__" " [*] |_______|  \\" "      (_) (_)    \\;;"))))))
             (chimney (ecase size
                        (:small '("_______" "|_____|"))
                        (:usual '("_______________" "|_____________|" " |___|_____|_|" " |_|____|____|"))))
             (flue (+ mx (if (eq size :small) 1 2))) (pot (- my (length chimney)))
             (flue-mid (+ flue (floor (length (second chimney)) 2)))
             (from (+ flue (length (second chimney))
                      (if (eq size :small) 3 7))) (to (- right (if (eq size :small) 10 18)))
             (ground (- h (max 2 (floor h 12))))
             (owl (and (> (- w right) 24)
                       (list (+ right (floor (- w right) 7)) (+ my (floor (- ground my) 4)))))
             (still nil))
        (labels
            ((pen (c x y level)         ; a surface somewhere in the cell at Y, by quarters
               (art-put c x (- (floor y) (floor level)) (char "_.-'" (floor (* 4 (mod level 1.0))))))
             (roll (x seed) (* 0.5 (+ 1 (* 0.6 (sin (+ (* x 0.09) seed)))
                                      (* 0.4 (sin (+ (* x 0.23) (* 2 seed)))))))
             (pine (c x foot size ink)
               (let ((tier (max 3 (min 6 (floor size 4)))))
                 (dotimes (k size)
                   (multiple-value-bind (tiers down) (floor k tier)
                     (let ((half (if (= k 0) 0 (+ down (floor (* tiers tier 0.42)))))
                           (y (+ (- foot size) k)) (last (or (= down (1- tier)) (= k (1- size)))))
                       (when (< -1 y h)
                         (let ((l (* y (1+ w))) (a (max 0 (- x half))) (b (min w (+ x half 1)))
                               (hit (+ x (floor (* 2 half (- (art-rand (+ k (* 31 x)) 5) 0.5))))))
                           ;; What the branches are holding, or the dark inside them.
                           (when (< a b) (fill c (if last (art-inked #\_ (if (= ink 6) 2 ink))
                                                     #\Space) :start (+ l a) :end (+ l b)))
                           (let ((*art-ink* ink))
                             (when (> half 1) (art-put c hit y (if last #\_ #\')))
                             (art-put c (- x half) y (if (= k 0)
                                                         #\^ #\/)) (when (> k 0)
                                                                     (art-put c (+ x half) y #\\))))))))
                 (let ((*art-ink* 8)) (art-text c (if (> size 14)
                                                      (1- x) x) foot (if (> size 14) "|_|" "|")))))
             (swept (x) (+ 36 (* 56.0 (/ (- x from) (- to from)))))
             (cover (x f)               ; how deep it is on the roof
               (let ((at (cond ((< x (- from 3)) nil) ((> x to) 95) (t (max 34 (swept x))))))
                 (* deep (+ 0.72 (* 0.28 (roll (* 3 x) 1)))
                    (if at (min 1.0 (/ (mod (- f at) n) (* 0.62 n))) 1.0))))
             ; BACK to go the other way, COAT for only the middle of him
             (person (c x foot frame &key back (below 999) coat)
               (destructuring-bind (middle hat left right drawings) him
                 (let ((lines (nth frame drawings)))
                   (loop with rows = (length lines) for l in lines for row from 0 for y =
                         (+ (- foot rows -1) row)
                         do (loop for i from (or (position #\Space l :test-not #'char=) 99) below (length l)
                                  do (let* ((ch (char l i))
                                            (*art-ink* (cond ((< row hat) (if (char= ch #\o) 2 1))
                                                             ((and (< i left) (find ch "[]*#"))
                                                              4) ((>= i right) 5)
                                                             ((and (<= left i) (find ch "'.o-()")
                                                                   (< row (- rows 1))) 2) (t 3))))
                                       (when (and (< y below) (or (not coat) (< (1- left) i right)))
                                         (art-put c (if back (- x (- i middle)) (+ x (- i middle))) y
                                                  (if back (case ch (#\/ #\\) (#\\ #\/) (#\( #\)) (#\) #\()
                                                             (#\[ #\]) (#\] #\[) (t ch)) ch))))))))))
          (setf still
                (art-still
                 (lambda (c f) (declare (ignore f))
                   ;; Hills a long way off, and the edge of the forest on them.
                   (let ((*art-ink* 7))
                     (dotimes (x w)
                       (let ((level (* my 0.55 (roll (* 0.8 x) 3))))
                         (pen c x (- my 2) level)
                         (when (< (art-rand x 6) 0.16) (art-put c x (- my 3 (floor level)) #\^)))))
                   ;; The trees, the far ones first.
                   (dolist (row '(0 1 2))
                     (dolist (side (list (list 0 mx) (list right w)))
                       (let* ((wide (- (second side) (first side)))
                              (count (max 1 (floor wide (nth row '(7 11 15))))))
                         (dotimes (i count)
                           (let* ((x (+ (first side)
                                        (floor (* wide (/ (+ i 0.2
                                                             (* 0.6 (art-rand (+ i (* 7 row)
                                                                                 (first side)) 7))) count)))))
                                  (foot (- ground (nth row (list (floor (- h my) 4) (floor (- h my) 9) 0))))
                                  (high (floor (* (- foot (* my (nth row '(0.8 0.7 0.3))))
                                                  (+ 0.55 (* 0.45 (art-rand (+ i (* 7 row)
                                                                               (first side)) 8))))))
                                  )
                             (when (and (> high 4) (not (and owl (= row 2) (< (abs (- x (first owl))) 9))))
                               (pine c x foot high (nth row '(7 8 6)))))))))
                   (dotimes (x w)
                     (let* ((*art-ink* 2) (level (* (floor h 14) (roll x 2))))
                       (loop for y from (- ground (floor level)) below h do
                             (art-put c x y (if (< (art-rand (+ x (* y w)) 9) 0.06) #\. #\Space)))
                       (pen c x ground level)))
                   (when owl            ; a dead trunk, for sitting on
                     (let ((*art-ink* 8))
                       (loop for y from (+ (second owl) 1) to ground do
                             (art-text c (1- (first owl)) y (if (< (art-rand y 10) 0.3) "|:|" "| |")))
                       (art-text c (- (first owl) 2) (+ (second owl) 1) "_| |_"))))))
          (art-frames n
            (lambda (c f)
              (replace c still)
              (art-fall c f n (floor (* w h) 32) "." :speed (if (> h 45) 2 3) :sway 1 :seed 9)
              ;; What is on the roof.
              (let ((*art-ink* 2))
                (loop for x from mx below right
                      do (let ((d (cover x f)))
                           (loop for i below (floor d) do (art-put c x (- my 1 i)
                                                                   (if (< (art-rand (+ x (* 50 i)) 11) 0.12)
                                                                       #\. #\Space)))
                           (pen c x (1- my) d))))
              ;; Smoke, except while the chimney is in use.
              (dotimes (i 9)
                (let* ((k (mod (+ (/ i 9.0) (/ (* 4 f) (float n))) 1.0)) (born (- f (* k (/ n 4.0)))))
                  (unless (or (< 16 born 40) (< 130 born 146) (< -22 born -6))
                    (let ((*art-ink* 7))
                      (art-put c (+ flue-mid (* 12 k k) (* 2 (sin (+ (* 7 k) i)))) (- pot 1 (* k pot))
                               (char "~~'" (floor (* k 2.99))))))))
              (let* ((roof (1- my)) (step (mod (floor f 3) 2)) (rows (length (first (fifth him))))
                     (inside (+ pot rows -1)))
                (flet ((in-flue (up)    ; UP of him out of the top of it
                         (person c flue-mid (- inside
                                               (round (* up (min rows pot (+ 1 (second him)
                                                                             (if (eq size :small) 0
                                                                                 2)))))) (if (< up 0.95) 0
                                                                                             1) :below pot :coat t))
                       (heap (x much)   ; what he is pushing
                         (let* ((*art-ink* 2) (long (max 2 (round (* deep (+ 1.2 (* 2.6 much))))))
                                (high (* deep (+ 0.5 (* 0.9 much)))))
                           (dotimes (i long)
                             (let ((d (* high (sin (* 3.1416 (/ (+ i 0.5) long)))) ))
                               (when (< (+ x i) right)
                                 (loop for j below (floor d) do
                                       (art-put c (+ x i) (- roof j)
                                                (if (< (art-rand (+ i (* 9 j) (* 5 f)) 12) 0.4)
                                                    #\: #\Space)))
                                 (pen c (+ x i) roof d)))))))
                  (cond ((< 16 f 24) (in-flue (/ (- f 16) 8.0)))
                        ((<= 24 f 30) (in-flue 1.0))
                        ((< 30 f 36)    ; over the edge and down
                         (let ((k (/ (- f 30) 6.0)))
                           (person c (+ flue-mid (* k (- from flue-mid)))
                                   (- roof (* (length chimney) (- 1 (* k k)))) 0)))
                        ((<= 36 f 92)
                         (let ((x (floor (+ from (* (- to from) (/ (- f 36) 56.0)))))
                               (tip (- (length (first (last (first (fifth him))))) (first him))))
                           (heap (+ x tip) (/ (- f 36) 56.0))
                           (person c x roof step)
                           (dotimes (i (if (eq size :small) 2 6)) ; and some gets away
                             (art-put c (+ x tip (* deep 5 (art-rand (+ i (* 7 f)) 13)))
                                      (- roof (* deep (+ 1 (* 2 (art-rand (+ i (* 7 f)) 14))))) #\*))))
                        ((<= 93 f 112) (person c to roof (if (< 99 f 110) 2 0)))
                        ((<= 113 f 134)
                         (person c (+ to (* (- from to) (/ (- f 112) 22.0))) roof step :back t))
                        ((< 134 f 140)
                         (let ((k (/ (- 140 f) 6.0)))
                           (person c (+ flue-mid (* k (- from flue-mid)))
                                   (- roof (* (length chimney) (- 1 (* k k)))) 0 :back t)))
                        ((<= 140 f 147) (in-flue (/ (- 147 f) 7.0)))))
                (let ((*art-ink* 3)) (art-sprite c flue pot chimney))
                (let ((*art-ink* 2)) (art-text c flue pot (substitute #\- #\_ (first chimney) :count 0))
                  (loop for i below (length (first chimney)) do
                        (art-put c (+ flue i) pot (char "_..-_.--" (mod i 8)))))
                ;; Off the end with it, all at once.
                (when (<= 93 f 108)
                  (let ((*art-ink* 2) (land (- ground 1)))
                    (dotimes (i (floor (* deep 16)))
                      (let* ((late (* 4 (art-rand i 15))) (k (- f 92 late))
                             (y (+ (- my (* deep (art-rand i 16))) (* (- h my) 0.011 k k))))
                        (when (and (> k 0) (< y land))
                          (art-put c (+ right (* deep 0.4 k (art-rand i 17))) y (if (< i 9) #\: #\*)))))))
                (when (>= f 101)        ; where it all went
                  (let* ((*art-ink* 2) (k (max 0.0 (- 1 (/ (- f 101) 50.0)))) (long (round (* deep 6))))
                    (dotimes (i long)
                      (let ((d (* k deep 0.9 (sin (* 3.1416 (/ (+ i 0.5) long))))))
                        (when (and (> d 0.4) (< (+ right i) w)) (pen c (+ right i) (- ground 1) d)))))))
              (when owl
                (let ((*art-ink* 2) (x (- (first owl) 2)) (y (- (second owl) 2)))
                  (art-sprite c x y (list "^___^" (cond ((or (< f 18) (> f 149)) "(- -)") ((< f 24) "(o -)")
                                                        ((< f 40) "(oo )") ((< f 92)
                                                                            (if (= 0 (mod f 19)) "(- -)"
                                                                                "(o o)"))
                                                       ((< f 108) "(O O)") ((< f 114) "( oo)") ((< f 140)
                                                                                                (if (= 0 (mod f 17)) "(- -)" "(oo )")) (t "(o -)"))
                                          "(_v_)"))))
              (art-fall c f n (floor (* w h) 75) "+" :speed (if (> h 45) 4 5) :sway 2 :seed 4)
              (art-fall c f n (floor (* w h) 120) "*" :speed (if (> h 45) 7 8) :sway 3 :seed 2)
              (loop for y from my below (min h (+ my mh))
                    do (fill c #\Space :start (+ mx (* y (1+ w))) :end (+ right (* y (1+ w))))))))))))

;;; Snow at night: air round everything, and everything a little slower. The quiet
;;; one.
(theme-look :density "roomy" :page-margin 16 :pane-gap 8 :cursor-animation 110
            :font "Geist Mono")
