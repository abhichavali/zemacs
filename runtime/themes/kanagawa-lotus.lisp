;;;; kanagawa-lotus — old pond, frog jumps in, tests pass
;;;;
;;;; The light variant of `rebelot/kanagawa.nvim', and the only one named for
;;;; something growing: washed ink on yellowed paper, plum keywords, slate-blue
;;;; functions, moss strings, a persimmon for constants. Values are the plugin's
;;;; `colors.lua', assignments the `lotus' table in its `themes.lua'.
;;;;
;;;; Names and mappings follow `kanagawa-wave', including its choices: three
;;;; heading levels where upstream has one colour, bars told apart by their
;;;; ground, and a current line one step lighter than upstream's. Two differ,
;;;; because the sibling's slot is under the floor on paper: `markup' is
;;;; lotusViolet2, upstream's `special', and not its `nontext'; and `link' is
;;;; lotusTeal3, the diagnostics' informative blue-grey, and not `special1'.
;;;;
;;;;   (load-theme "kanagawa-lotus")

(in-package :zemacs)

(let (;; Paper
      (lotus-white0  '(0.835 0.808 0.639))  ; #d5cea3
      (lotus-white3  '(0.949 0.925 0.737))  ; #f2ecbc  the ground
      (lotus-white4  '(0.906 0.859 0.627))  ; #e7dba0
      (lotus-white5  '(0.894 0.843 0.580))  ; #e4d794
      (lotus-violet3 '(0.788 0.796 0.820))  ; #c9cbd1
      (lotus-blue2   '(0.710 0.796 0.824))  ; #b5cbd2

      ;; Ink
      (lotus-ink1    '(0.329 0.329 0.392))  ; #545464  the body
      (lotus-ink2    '(0.263 0.263 0.424))  ; #43436c
      (lotus-gray2   '(0.443 0.431 0.380))  ; #716e61
      (lotus-gray3   '(0.541 0.537 0.502))  ; #8a8980
      (lotus-violet1 '(0.627 0.612 0.675))  ; #a09cac
      (lotus-violet2 '(0.463 0.420 0.565))  ; #766b90

      ;; Colour
      (lotus-violet4 '(0.384 0.298 0.514))  ; #624c83
      (lotus-blue4   '(0.302 0.412 0.608))  ; #4d699b
      (lotus-green   '(0.435 0.537 0.306))  ; #6f894e
      (lotus-pink    '(0.702 0.357 0.475))  ; #b35b79
      (lotus-orange  '(0.800 0.427 0.000))  ; #cc6d00
      (lotus-orange2 '(0.914 0.541 0.000))  ; #e98a00
      (lotus-yellow  '(0.467 0.443 0.247))  ; #77713f
      (lotus-yellow2 '(0.514 0.435 0.290))  ; #836f4a
      (lotus-red3    '(0.910 0.141 0.141))  ; #e82424
      (lotus-aqua    '(0.349 0.482 0.459))  ; #597b75
      (lotus-teal1   '(0.306 0.549 0.635))  ; #4e8ca2
      (lotus-teal3   '(0.353 0.467 0.522))  ; #5a7785
      )

  (apply #'set-background lotus-white3)
  (apply #'set-foreground lotus-ink1)

  ;; All 22 text faces. Anything skipped keeps the last theme's colour and weight.
  (set-face "default"            lotus-ink1)               ; #545464  ui.fg
  (set-face "keyword"            lotus-violet4 :italic t)  ; #624c83  syn.keyword
  (set-face "function"           lotus-blue4)              ; #4d699b  syn.fun
  (set-face "type"               lotus-aqua)               ; #597b75  syn.type
  (set-face "string"             lotus-green)              ; #6f894e  syn.string
  (set-face "number"             lotus-pink)               ; #b35b79  syn.number
  (set-face "comment"            lotus-gray3 :italic t)    ; #8a8980  syn.comment
  (set-face "constant"           lotus-orange)             ; #cc6d00  syn.constant
  (set-face "variable"           lotus-ink1)               ; #545464  syn.variable is none
  (set-face "operator"           lotus-yellow2)            ; #836f4a  syn.operator
  (set-face "punctuation"        lotus-teal1)              ; #4e8ca2  syn.punct
  (set-face "heading-1"          lotus-blue4 :bold t)      ; #4d699b  Title
  (set-face "heading-2"          lotus-yellow :bold t)     ; #77713f  syn.identifier
  (set-face "heading-3"          lotus-aqua :bold t)       ; #597b75
  (set-face "bold"               lotus-ink1 :bold t)       ; #545464
  (set-face "italic"             lotus-ink1 :italic t)     ; #545464
  (set-face "link"               lotus-teal3)              ; #5a7785  see the header
  (set-face "code"               lotus-green)              ; #6f894e  markup.raw is String
  (set-face "markup"             lotus-violet2)            ; #766b90  see the header
  (set-face "modeline"           lotus-white5)             ; #e4d794  ui.bg_p2
  (set-face "modeline-inactive"  lotus-white0)             ; #d5cea3  ui.bg_m3
  (set-face "modeline-text"      lotus-ink2 :bold t)       ; #43436c  ui.fg_dim

  ;; The UI 12, which a theme may leave out and this one does not.
  (set-face "region"               lotus-violet3)          ; #c9cbd1  ui.bg_visual
  (set-face "cursor"               lotus-ink1)             ; #545464  Cursor, reversed
  (set-face "current-line"         lotus-white4)           ; #e7dba0  ui.bg_p1
  (set-face "line-number"          lotus-violet1)          ; #a09cac  ui.nontext
  (set-face "line-number-current"  lotus-orange2)          ; #e98a00  diag.warning
  (set-face "divider"              lotus-white0)           ; #d5cea3  WinSeparator
  (set-face "error"                lotus-red3)             ; #e82424  diag.error
  (set-face "warning"              lotus-orange2)          ; #e98a00  diag.warning
  (set-face "match"                lotus-blue2)            ; #b5cbd2  ui.bg_search
  (set-face "popup"                lotus-white0)           ; #d5cea3  ui.float.bg
  (set-face "popup-border"         lotus-gray2)            ; #716e61  ui.float.fg_border
  (set-face "accent"               lotus-blue4)            ; #4d699b  syn.fun
  )

;;; Three pads, one frog, and a flower that opens to see what the noise was.
(theme-art (:ms 110 :colors (("(_)=vV" "string") ("@" "warning") ("~-" "comment")
                             ("/\\|`'," "number") ("." "markup") ("o" "function")
                             ("*" "constant")))
  (art-frames 96
    (lambda (c f)
      (dotimes (x 56)
        (when (< (mod (+ x (floor f 4)) 12) 4) (art-put c x 7 #\~))
        (when (< (mod (+ x 5 (floor f 8)) 12) 2) (art-put c x 6 #\~)))
      (loop for x in '(2 17 32) do (art-text c x 6 "(_______=)"))
      ;; The flower opens slowly and shuts when it has seen enough.
      (let ((open (cond ((< f 50) 0) ((< f 56) 1) ((< f 84) 2) ((< f 90) 1) (t 0))))
        (art-sprite c 41 (if (= open 2) 2 3)
          (case open
            (0 '("     /\\" "    /  \\" "    \\  /" "  ---||---"))
            (1 '("    ,/\\," "   / || \\" "   \\ \\/ /" "  ---||---"))
            (t '("     /\\" " .-./**\\.-." "( `.\\**/.' )" " `-.\\||/.-'" "   ---||---")))))
      ;; Pad, pad, pad, plop, and after a while back to the first.
      (let* ((leg (floor f 16)) (t1 (/ (mod f 16) 7.0)) (hop (and (<= 1 leg 3) (< t1 1)))
             (from (nth (min leg 5) '(4 4 19 34 34 34))) (to (nth (min leg 5) '(4 19 34 44 44 44))))
        (cond ((and (= leg 3) (not hop))
               (let ((r (- (mod f 16) 7)))
                 (art-text c 38 (if (< r 3) 5 7) (if (< r 3) ". ' ." "     "))
                 (art-put c (- 40 (* 2 r)) 7 #\() (art-put c (+ 40 (* 2 r)) 7 #\))
                 (art-put c (- 40 r) 7 #\() (art-put c (+ 40 r) 7 #\))))
              ((= leg 4) (when (> (mod f 16) 6) (art-text c 38 7 "@__@")))
              ((and (= leg 5) (< (mod f 16) 8)) (art-text c (- 38 (* 4 (mod f 16))) 7 "@__@"))
              (hop (art-sprite c (+ from (* t1 (- to from)))
                               (- (+ 4 (if (= leg 3) (* 2 t1) 0)) (* 12 t1 (- 1 t1)))
                               '(" @__@" "/(__)\\_" "      \\")))
              (t (art-sprite c from 4
                              ;; Throat out, throat in.
                              (if (< (mod f 8) 4) '(" @__@" "v(__)v") '(" @__@" "v(--)v")))))))))

;;; The same print on its yellowed paper, with room for the pond.
(theme-look :density "roomy" :page-margin 20 :tab-style "underline" :cursor-animation 90
            :backdrop "paper" :backdrop-strength 35 :font "Maple Mono"
            :prose-font "/System/Library/Fonts/Supplemental/Iowan Old Style.ttc")
