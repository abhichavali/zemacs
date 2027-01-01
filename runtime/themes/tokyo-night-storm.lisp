;;;; tokyo-night-storm — the umbrella gave up at Shibuya
;;;;
;;;; folke's Tokyo Night ships three grounds and one accent set. `night' is
;;;; nearly black, `day' is white, and `storm' — this one — sits on #24283b, a
;;;; desaturated indigo the colour of the city under cloud. The accents are
;;;; character for character the same as plain Tokyo Night; the whole difference
;;;; between the variants is the ground and the greys mixed from it, so those
;;;; are the values worth getting exactly right. Every hex below is the
;;;; published one from `lua/tokyonight/colors/storm.lua'.
;;;;
;;;; Load it from your init.lisp — these are ordinary top-level forms, so
;;;; loading the file *is* applying the theme:
;;;;
;;;;   (load-theme "tokyo-night-storm")
;;;;
;;;; Every face zemacs has is set below, so nothing survives from whatever was
;;;; loaded before. A face left out here is a face the previous theme still owns
;;;; — its colour *and*, now that faces carry weight, its bold and its slant.
;;;; That is the whole reason the list is exhaustive and boring.
;;;;
;;;; Dired and the git status buffer have no faces of their own; they reuse
;;;; these. A directory is `type', an executable `function', a symlink `link',
;;;; a staged file `string' and an unstaged one `keyword'. So the same 22 lines
;;;; that colour a source buffer colour those too.
;;;;
;;;; On weight: Tokyo Night carries emphasis in hue, not in weight, and its own
;;;; face list says so. Upstream bolds two things — `Title', which is every
;;;; heading, and `@markup.strong' — and italicises two, comments and keywords.
;;;; This port bolds and italicises exactly those and nothing else, which is why
;;;; its bold list is shorter than either gruvbox file's. A screen where
;;;; everything is heavy has no emphasis on it at all.
;;;;
;;;; Five mappings are not folke's own:
;;;;
;;;; * `keyword' — Tokyo Night gives two answers. The classic vim `Keyword'
;;;;   group is `cyan'; the treesitter `@keyword' is `purple'. Everything a
;;;;   modern highlighter calls a keyword arrives through `@keyword', so this
;;;;   takes purple, which is also the colour the theme is recognised by.
;;;; * `variable' — `@variable' is plain `fg' upstream, on the theory that a
;;;;   grammar picks out the interesting variables (parameters, fields) one at a
;;;;   time and leaves the rest as text. zemacs has one `variable' face and no
;;;;   such grammar, so it takes the classic `Identifier' group, `magenta'.
;;;; * `punctuation' — `@punctuation.bracket' is `fg_dark' and
;;;;   `@punctuation.delimiter' is `blue5'. In a Lisp buffer this face is almost
;;;;   entirely parentheses, so it follows the bracket, not the delimiter.
;;;; * `markup' — the emphasis marks, bullets and `#+keyword' lines. Upstream
;;;;   paints markdown's structural marks `orange'
;;;;   (`@punctuation.special.markdown'), and this takes that; it drops the
;;;;   bold upstream gives the list bullet alone, because zemacs has no face
;;;;   that narrow and `#+begin_src' does not want to be shouted.
;;;; * `modeline-inactive' — upstream draws both status lines on one background
;;;;   and separates them by foreground. zemacs writes `modeline-text' on both
;;;;   bars, so the separation has to move into the background: the active bar
;;;;   takes `fg_gutter' and the inactive one `bg_statusline', which is the
;;;;   two-tier arrangement the shipped lualine theme uses.
;;;;
;;;; The twelve UI faces are folke's own groups; three of the values are mixes
;;;; he computes rather than publishes — the selection band is `blue0' at forty
;;;; percent on the ground, the window edge the ground at eighty on black, the
;;;; float stroke `blue1' at eighty on the ground. Two are this port's: the
;;;; gutter digit under point keeps his orange but drops its bold, and `accent'
;;;; is `blue', which he spends one element at a time on `Title', `Directory'
;;;; and `todo'. zemacs has one popup face where he has a float group and a
;;;; menu group, and it sinks below the buffer, `bg_popup' being `bg_dark'.

(in-package :zemacs)

;;; The palette, named as folke names it.
(let (;; The ground and the greys mixed from it — the storm variant proper.
      (bg           '(0.141 0.157 0.231))  ; #24283b
      (bg-dark      '(0.122 0.137 0.208))  ; #1f2335  also `bg_statusline'
      (bg-highlight '(0.161 0.180 0.259))  ; #292e42
      (fg-gutter    '(0.231 0.259 0.380))  ; #3b4261
      (fg           '(0.753 0.792 0.961))  ; #c0caf5
      (fg-dark      '(0.663 0.694 0.839))  ; #a9b1d6
      (comment      '(0.337 0.373 0.537))  ; #565f89

      ;; The accents. Shared with `night' and `moon' unchanged: they are chosen
      ;; against `fg', and moving the ground does not move them.
      (blue         '(0.478 0.635 0.969))  ; #7aa2f7
      (blue0        '(0.239 0.349 0.631))  ; #3d59a1
      (blue1        '(0.165 0.765 0.871))  ; #2ac3de
      (blue5        '(0.537 0.867 1.000))  ; #89ddff
      (green        '(0.620 0.808 0.416))  ; #9ece6a
      (magenta      '(0.733 0.604 0.969))  ; #bb9af7
      (orange       '(1.000 0.620 0.392))  ; #ff9e64
      (purple       '(0.616 0.486 0.847))  ; #9d7cd8
      (red1         '(0.859 0.294 0.294))  ; #db4b4b
      (teal         '(0.102 0.737 0.612))  ; #1abc9c
      (yellow       '(0.878 0.686 0.408))  ; #e0af68

      ;; Three folke mixes rather than publishes, and so this ground's alone.
      (bg-visual    '(0.180 0.235 0.392))  ; #2e3c64  `blue0' at 40% on `bg'
      (border       '(0.114 0.125 0.184))  ; #1d202f  `bg' at 80% on black
      (border-hl    '(0.161 0.643 0.741))  ; #29a4bd  `blue1' at 80% on `bg'
      )

  (apply #'set-background bg)
  (apply #'set-foreground fg)

  ;; All 22 of them. Anything skipped keeps the last theme's colour and weight.
  (set-face "default"           fg)                     ; #c0caf5  `Normal'
  (set-face "keyword"           purple :italic t)       ; #9d7cd8  `@keyword'
  (set-face "function"          blue)                   ; #7aa2f7  `Function'
  (set-face "type"              blue1)                  ; #2ac3de  `Type'
  (set-face "string"            green)                  ; #9ece6a  `String'
  (set-face "number"            orange)                 ; #ff9e64  `Number'
  (set-face "comment"           comment :italic t)      ; #565f89  `Comment'
  (set-face "constant"          orange)                 ; #ff9e64  `Constant'
  (set-face "variable"          magenta)                ; #bb9af7  `Identifier'
  (set-face "operator"          blue5)                  ; #89ddff  `Operator'
  (set-face "punctuation"       fg-dark)                ; #a9b1d6  `@punctuation.bracket'
  (set-face "heading-1"         blue :bold t)           ; #7aa2f7  `rainbow' 1
  (set-face "heading-2"         yellow :bold t)         ; #e0af68  `rainbow' 2
  (set-face "heading-3"         green :bold t)          ; #9ece6a  `rainbow' 3
  (set-face "bold"              fg :bold t)             ; #c0caf5  `Bold'
  (set-face "italic"            fg :italic t)           ; #c0caf5  `Italic'
  (set-face "link"              teal)                   ; #1abc9c  `@markup.link'
  (set-face "code"              green)                  ; #9ece6a  `@markup.raw'
  (set-face "markup"            orange)                 ; #ff9e64  markdown's marks
  (set-face "modeline"          fg-gutter)              ; #3b4261  lualine's raised segment
  (set-face "modeline-inactive" bg-dark)                ; #1f2335  `bg_statusline'
  (set-face "modeline-text"     fg-dark)                ; #a9b1d6  `StatusLine' fg

  ;; The UI 12, which a theme may leave out and this one does not.
  (set-face "region"              bg-visual)            ; #2e3c64  `Visual'
  (set-face "cursor"              fg)                   ; #c0caf5  `Cursor', the block
  (set-face "current-line"        bg-highlight)         ; #292e42  `CursorLine'
  (set-face "line-number"         fg-gutter)            ; #3b4261  `LineNr'
  (set-face "line-number-current" orange)               ; #ff9e64  `CursorLineNr', unbolded
  (set-face "divider"             border)               ; #1d202f  `WinSeparator'
  (set-face "error"               red1)                 ; #db4b4b  folke's `error'
  (set-face "warning"             yellow)               ; #e0af68  folke's `warning'
  (set-face "match"               blue0)                ; #3d59a1  `Search' ground
  (set-face "popup"               bg-dark)              ; #1f2335  `bg_popup', see the header
  (set-face "popup-border"        border-hl)            ; #29a4bd  `FloatBorder'
  (set-face "accent"              blue)                 ; #7aa2f7  see the header
  )

;;; The same city as `tokyo-night' an hour later, down at the crossing. The
;;; wind takes the umbrella, thinks about it, and brings it back.
(theme-art (:ms 90 :colors (("/" "function") ("|:" "comment") ("#" "keyword") ("=" "punctuation") ("o" "default") ("{}" "string")
                            ("^" "default") ("%" "number") ("*" "string") ("Zz" "warning") ("+" "type") ("()_-.'`<>!" "variable") ("\\" "default")))
  (let ((street (art-still (lambda (c f)
                                       (art-sprite c 0 f '("|::::::|" "|:    :|" "|:    :|" "|::::::|" "|: :: :|" "|: :: :|" "|: :: :|"))
                                       (art-sprite c 46 f '("  |::::::|" "  |: :: :|" "  |::::::|" "|:|: :: :|" "|:|::::::|" "|:|: :: :|" "|:|::::::|"))
                                       (loop for x from f below 56 by 8 do (art-text c x 7 "====="))))))
    (art-frames 72
      (lambda (c f)
        (replace c street)
        ;; The big screen has not been told about the weather.
        (loop for y from 1 to 2 do (dotimes (i 4) (art-put c (+ 2 i) y (char "%#*+%#*+" (mod (+ i (* 3 y) (floor f 6)) 8)))))
        ;; Rain on the slant: down a row a frame, somewhere else every time.
        (dotimes (i 26)
          (multiple-value-bind (lap y) (floor (+ f (* 3 i)) 8)
            (when (< y 7) (art-put c (- (mod (+ (* 13 i) (* 17 (mod lap 9)) 60) 58) y) y #\/))))
        ;; Lightning, twice.
        (when (member f '(12 13 15 48 49))
          (art-sprite c (if (< f 20) 37 14) 0 '("   ZZ" "  Z" " ZZZ" "   Z" "  Z")))
        ;; Whoever this is, and the umbrella, which keeps the rain off while it lasts.
        (let ((held (or (< f 22) (> f 66))))
          (when held (art-sprite c 22 3 '(".       ." ".       ." ".       ." ".       .")) (loop for y from 3 below 7 do (art-put c 22 y #\Space) (art-put c 30 y #\Space)))
          (art-sprite c 26 4 (cond (held '("| o" "|-{}" "  ^^")) ((< (mod f 12) 6) '(" \\o" "  {}-" "  ^^")) (t '("  o_" " -{}" "  ^^"))))
          (cond ((or (< f 17) (> f 66)) (art-sprite c 21 1 '("  _.-'-._" " (_______)" "     |")))
                (held (art-sprite c 21 1 '(" (       )" "  `-._.-'" "     |")))
                (t (let ((k (- f 22)))
                     (art-sprite c (- (mod (+ 30 (floor (* k 66) 45)) 66) 9) (cond ((< k 38) (if (< (mod f 8) 4) 0 1)) (t 1))
                                 (if (> k 38)
                                     '("  _.-'-._" " (_______)" "     |")
                                     (art-step (mod k 16) 16 '(("  _.-._" " (_____)" "    |") ("  .-." " (   >---" "  `-'") ("    |" " (-----)" "  `-.-'") ("      .-." " ---<   )" "      `-'")))))))))))))

;;; The same street under cloud: the neon is off.
(theme-look :tab-style "underline" :current-line-style "edge" :indent-guides "dots"
            :backdrop "gradient" :backdrop-strength 20)
