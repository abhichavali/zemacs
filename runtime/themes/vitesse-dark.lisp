;;;; vitesse-dark — Anthony Fu's Vitesse, dark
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
;;;; Not upstream's: `region', `match' and `line-number' are Vitesse's translucent
;;;; fills composited onto the ground, since a face here is opaque.

(in-package :zemacs)

(let (
      (bg      '(0.071 0.071 0.071))  ; #121212
      (bg2     '(0.094 0.094 0.094))  ; #181818
      (bg3     '(0.118 0.118 0.118))  ; #1e1e1e
      (border  '(0.184 0.184 0.184))  ; #2f2f2f
      (sel     '(0.153 0.153 0.153))  ; #272727
      (fg      '(0.859 0.843 0.792))  ; #dbd7ca
      (faint   '(0.318 0.314 0.314))  ; #515050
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
      (blue    '(0.365 0.600 0.663))  ; #5d99a9
      (found   '(0.141 0.227 0.192))  ; #243a31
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
  (set-face "link"                 blue)                  ; #5d99a9
  (set-face "code"                 rust)                  ; #c98a7d
  (set-face "markup"               punct)                 ; #666666
  (set-face "modeline"             bg3)                   ; #1e1e1e
  (set-face "modeline-inactive"    bg2)                   ; #181818
  (set-face "modeline-text"        active)                ; #bfbaaa

  ;; The UI 12, which a theme may leave out and this one does not.
  (set-face "region"               sel)                   ; #272727
  (set-face "cursor"               fg)                    ; #dbd7ca
  (set-face "current-line"         bg2)                   ; #181818
  (set-face "line-number"          faint)                 ; #515050
  (set-face "line-number-current"  active)                ; #bfbaaa
  (set-face "divider"              border)                ; #2f2f2f
  (set-face "error"                red)                   ; #cb7676
  (set-face "warning"              orange)                ; #d4976c
  (set-face "match"                found)                 ; #243a31
  (set-face "popup"                bg2)                   ; #181818
  (set-face "popup-border"         border)                ; #2f2f2f
  (set-face "accent"               green)                 ; #4d9375
  )
