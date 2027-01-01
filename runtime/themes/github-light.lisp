;;;; github-light — looks good to me, merged before lunch
;;;;
;;;; GitHub's light default, the page every pull request is read on: red
;;;; keywords, purple functions, brown types, deep navy strings and blue
;;;; constants on plain white.
;;;;
;;;; Names and assignments follow `github-dark'. Values are
;;;; `primer/github-vscode-theme' over the light scale of `@primer/primitives'
;;;; 7.10, as that theme's v6.3 pins it, with its own override for the body
;;;; text. `region' and `match' are translucent fills laid on white: Primer's
;;;; `codemirror.selectionBg', blue-3 at forty percent, and the theme's find
;;;; highlight, yellow-1 at fifty. Not upstream's: one heading colour becomes
;;;; three, the other two from the same scale, and the bars are two of its
;;;; surface greys, upstream's status bar being white like everything else.
;;;;
;;;;   (load-theme "github-light")

(in-package :zemacs)

(let (;; Surfaces
      (canvas    '(1.000 1.000 1.000))  ; #ffffff
      (subtle    '(0.965 0.973 0.980))  ; #f6f8fa
      (raised    '(0.918 0.933 0.949))  ; #eaeef2  scale.gray[1]
      (border    '(0.816 0.843 0.871))  ; #d0d7de

      ;; Text
      (fg        '(0.122 0.137 0.157))  ; #1f2328
      (muted     '(0.431 0.467 0.506))  ; #6e7781
      (faint     '(0.549 0.584 0.624))  ; #8c959f

      ;; Accents
      (red       '(0.812 0.133 0.180))  ; #cf222e
      (purple    '(0.510 0.314 0.875))  ; #8250df
      (orange    '(0.584 0.220 0.000))  ; #953800
      (blue      '(0.020 0.314 0.682))  ; #0550ae
      (navy      '(0.039 0.188 0.412))  ; #0a3069
      (green     '(0.067 0.388 0.161))  ; #116329
      (accent    '(0.035 0.412 0.855))  ; #0969da
      (attention '(0.604 0.404 0.000))  ; #9a6700
      (selection '(0.733 0.875 1.000))  ; #bbdfff  #54aeff at 40%
      (found     '(0.992 0.941 0.745))  ; #fdf0be  #fae17d at 50%
      )

  (apply #'set-background canvas)
  (apply #'set-foreground fg)

  ;; All 22 text faces. Anything skipped keeps the last theme's colour and weight.
  (set-face "default"            fg)              ; #1f2328
  (set-face "keyword"            red)             ; #cf222e
  (set-face "function"           purple)          ; #8250df
  (set-face "type"               orange)          ; #953800
  (set-face "string"             navy)            ; #0a3069
  (set-face "number"             blue)            ; #0550ae
  (set-face "comment"            muted)           ; #6e7781
  (set-face "constant"           blue)            ; #0550ae
  (set-face "variable"           fg)              ; #1f2328
  (set-face "operator"           red)             ; #cf222e
  (set-face "punctuation"        fg)              ; #1f2328
  (set-face "heading-1"          blue :bold t)    ; #0550ae
  (set-face "heading-2"          purple :bold t)  ; #8250df
  (set-face "heading-3"          green :bold t)   ; #116329
  (set-face "bold"               fg :bold t)      ; #1f2328
  (set-face "italic"             fg :italic t)    ; #1f2328
  (set-face "link"               accent)          ; #0969da
  (set-face "code"               blue)            ; #0550ae
  (set-face "markup"             faint)           ; #8c959f
  (set-face "modeline"           raised)          ; #eaeef2
  (set-face "modeline-inactive"  subtle)          ; #f6f8fa
  (set-face "modeline-text"      fg)              ; #1f2328

  ;; The UI 12, which a theme may leave out and this one does not.
  (set-face "region"               selection)     ; #bbdfff
  (set-face "cursor"               accent)        ; #0969da
  (set-face "current-line"         subtle)        ; #f6f8fa
  (set-face "line-number"          faint)         ; #8c959f
  (set-face "line-number-current"  fg)            ; #1f2328
  (set-face "divider"              border)        ; #d0d7de
  (set-face "error"                red)           ; #cf222e
  (set-face "warning"              attention)     ; #9a6700
  (set-face "match"                found)         ; #fdf0be
  (set-face "popup"                subtle)        ; #f6f8fa
  (set-face "popup-border"         border)        ; #d0d7de
  (set-face "accent"               accent)        ; #0969da
  )

;;; History goes by from right to left, and every commit on it gets a review.
(theme-art (:ms 100 :colors (("-" "comment") ("=" "line-number") ("@" "code")
                             ("/\\#" "keyword") ("LGTM" "heading-3") ("nit:" "type")
                             ("[]|_" "default") ("*" "accent") ("o" "constant")
                             ("O" "function")))
  (art-frames 56
    (lambda (c f)
      (let* ((turn (mod f 28)) (lap (floor f 28))
             (press (cond ((<= turn 1) 2) ((or (= turn 27) (= turn 2)) 1) (t 0))))
        ;; The stamp stands at column 28 and a commit reaches it every 28 frames.
        (loop for k from 0 to 3 for base = (- (* 28 k) turn)
              do (art-text c base 4 "O-------------*-------------")
                 (art-text c base 5 "   \\                    /")
                 (art-text c base 6 "    \\--o-----o-----o---/")
                 (when (< k 2)
                   (art-put c base 4 #\@)
                   (art-text c (1- base) 3 (if (evenp (+ k lap)) "nit:" "LGTM"))))
        (art-sprite c 25 (- press 1) '("  | |" "  | |" " _|_|_" "[#####]"))
        ;; Reviewers, celebrating in turn.
        (loop for (x from to) in '((4 0 6) (48 3 9)) for up = (<= from turn to)
              do (art-text c x 1 (if up "\\o/" " o "))
                 (art-text c x 2 (if up " | " "/|\\")))))))

;;; A page of github.com: hairline boxes, the underline that marks a tab, and a card
;;; to start from.
(theme-look :corner-radius 4 :page-margin 12 :tab-style "underline" :cursor-animation 40
            :motion "quick" :dashboard-style "card")
