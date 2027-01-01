;;;; vitesse-dark — allez, said the snail on wheels
;;;;
;;;; Anthony Fu's Vitesse, dark.
;;;;
;;;; A low-saturation theme on a neutral #121212: muted green keywords, olive
;;;; functions, terracotta strings and warm tan variables. The tan variables are the
;;;; theme's signature, so unlike the other ports here `variable' keeps its own
;;;; colour rather than falling back to the body text.
;;;;
;;;; Load it from your init.lisp, or pick it with `M-x theme' / `SPC t t':
;;;;
;;;;   (load-theme "vitesse-dark")
;;;;
;;;; Every face zemacs has is set below, so nothing survives from whatever was
;;;; loaded before. The modeline pair is chosen for a *flat* bar — one surface
;;;; step off the ground for the focused window, and a quieter one for the rest —
;;;; rather than for the bevelled strip the older ports were tuned against.
;;;;
;;;; Values are `antfu/vscode-theme-vitesse' (themes/vitesse-dark.json).
;;;; `region', `match' and `line-number' are its translucent fills composited
;;;; onto the ground, since a face here is opaque. Not upstream's: body text and
;;;; comments take the palette's opaque #dbd7ca and #758575 where upstream adds
;;;; a slight alpha (ee, dd), and the modeline pair (see above).

(in-package :zemacs)

(let (
      (bg      '(0.071 0.071 0.071))  ; #121212
      (bg2     '(0.094 0.094 0.094))  ; #181818
      (bg3     '(0.118 0.118 0.118))  ; #1e1e1e
      (border  '(0.098 0.098 0.098))  ; #191919
      (sel     '(0.153 0.153 0.153))  ; #272727  #eeeeee at 9%
      (fg      '(0.859 0.843 0.792))  ; #dbd7ca
      (faint   '(0.322 0.318 0.310))  ; #52514f  #dedcd5 at 31%
      (active  '(0.749 0.729 0.667))  ; #bfbaaa
      (comment '(0.459 0.522 0.459))  ; #758575
      (punct   '(0.400 0.400 0.400))  ; #666666
      (green   '(0.302 0.576 0.459))  ; #4d9375
      (olive   '(0.502 0.651 0.396))  ; #80a665
      (teal    '(0.365 0.663 0.580))  ; #5da994
      (rust    '(0.788 0.541 0.490))  ; #c98a7d
      (number  '(0.298 0.604 0.569))  ; #4c9a91
      (clay    '(0.788 0.565 0.463))  ; #c99076
      (tan     '(0.741 0.592 0.416))  ; #bd976a
      (sand    '(0.722 0.663 0.396))  ; #b8a965
      (red     '(0.796 0.463 0.463))  ; #cb7676
      (orange  '(0.831 0.592 0.424))  ; #d4976c
      (found   '(0.294 0.267 0.176))  ; #4b442d  #e6cc77 at 27%
      )

  (apply #'set-background bg)
  (apply #'set-foreground fg)

  ;; All 22 text faces. Anything skipped keeps the last theme's colour and weight.
  (set-face "default"              fg)                    ; #dbd7ca
  (set-face "keyword"              green)                 ; #4d9375
  (set-face "function"             olive)                 ; #80a665
  (set-face "type"                 teal)                  ; #5da994
  (set-face "string"               rust)                  ; #c98a7d
  (set-face "number"               number)                ; #4c9a91
  (set-face "comment"              comment)               ; #758575
  (set-face "constant"             clay)                  ; #c99076
  (set-face "variable"             tan)                   ; #bd976a
  (set-face "operator"             red)                   ; #cb7676
  (set-face "punctuation"          punct)                 ; #666666
  (set-face "heading-1"            green :bold t)         ; #4d9375
  (set-face "heading-2"            olive :bold t)         ; #80a665
  (set-face "heading-3"            sand :bold t)          ; #b8a965
  (set-face "bold"                 fg :bold t)            ; #dbd7ca
  (set-face "italic"               fg :italic t)          ; #dbd7ca
  (set-face "link"                 green)                 ; #4d9375
  (set-face "code"                 green)                 ; #4d9375
  (set-face "markup"               punct)                 ; #666666
  (set-face "modeline"             bg3)                   ; #1e1e1e
  (set-face "modeline-inactive"    bg2)                   ; #181818
  (set-face "modeline-text"        active)                ; #bfbaaa

  ;; The UI 12, which a theme may leave out and this one does not.
  (set-face "region"               sel)                   ; #272727
  (set-face "cursor"               fg)                    ; #dbd7ca
  (set-face "current-line"         bg2)                   ; #181818
  (set-face "line-number"          faint)                 ; #52514f
  (set-face "line-number-current"  active)                ; #bfbaaa
  (set-face "divider"              border)                ; #191919
  (set-face "error"                red)                   ; #cb7676
  (set-face "warning"              orange)                ; #d4976c
  (set-face "match"                found)                 ; #4b442d
  (set-face "popup"                bg2)                   ; #181818
  (set-face "popup-border"         border)                ; #191919
  (set-face "accent"               green)                 ; #4d9375
  )

;;; Vitesse is French for speed. This is a snail who has found some, on a road
;;; with trees that would like a word.
(theme-art (:ms 80 :colors (("@" "heading-3") ("()" "string") ("_/\\`'." "function") ("o" "default") ("=" "variable") ("0" "constant") ("8" "constant")
                            ("-" "comment") ("%" "keyword") ("|" "line-number-current") ("~" "type") (":" "punctuation") ("*" "warning")))
  (art-frames 64
    (lambda (c f)
      ;; Three distances, three speeds.
      (art-drift c f 64 0 "~~~  ~~~~~~~" :laps -1 :from 10)
      (art-drift c f 64 1 "~~~~~~" :laps -1 :from 45)
      (dolist (from '(0 21 44))
        (art-drift c f 64 2 '("  %%%" " %%%%%" "%%%%%%%" " %%%%%" "   |" "   |") :laps -3 :from from))
      (dotimes (i 9)
        (let ((x (- (mod (- (* 60 (art-rand i 1)) (* f 60/16)) 60) 4)))
          (art-text c x (+ 1 (mod (* i 5) 6)) (if (evenp i) "----" "--"))))
      (dotimes (x 56) (art-put c x 7 (if (< (mod (+ x (* f 2)) 8) 5) #\: #\Space)))
      ;; The bump in the road, and the hop.
      (let* ((stone (- 60 (* 2 (- f 8)))) (y (if (<= 20 f 25) 0 1)))
        (when (< -1 stone 56) (art-text c stone 7 "."))
        (art-sprite c 17 y
                    (list "     .----." "   ./ .--. \\    o  o" "   | ( @@ ) |   | /" "   | `(__)' |__/  `\\" "  _/_______________/"))
        (art-text c 15 (+ y 5) "==========================")
        (dolist (x '(19 34)) (art-text c x (+ y 6) (if (evenp f) "(0)" "(8)")))
        (when (<= 26 f 29) (art-text c 14 7 "*  *"))
        (art-text c 11 (+ y 4) (if (evenp (floor f 2)) "---" " --"))))))

;;; Speed: everything close together, and nothing takes longer than it must.
(theme-look :density "compact" :cursor-animation 20 :motion "quick"
            :indent-guides "dots")
