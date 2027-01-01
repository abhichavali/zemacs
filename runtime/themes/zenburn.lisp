;;;; zenburn — alien fruit salad, served with incense
;;;;
;;;; Jani Nurminen's Zenburn, whose Vim file promises "just some alien fruit
;;;; salad to keep you in the zone". The values and the assignments are Bozhidar
;;;; Batsov's Emacs port, `bbatsov/zenburn-emacs', and so are the names, with a
;;;; plus sign or a minus sign spelled out: soft yellow keywords in bold, pink
;;;; strings, orange variables, green comments, on a grey no darker than it has
;;;; to be.
;;;;
;;;; Numbers are the port's `highlight-numbers' blue. This port's own: headings
;;;; are bold where upstream makes them larger; `code' takes the documentation
;;;; green, there being no upstream face for it; and `divider' is the port's
;;;; `window-divider' grey rather than its `vertical-border', which is the body
;;;; colour and too bright a line for something you look past.
;;;;
;;;;   (load-theme "zenburn")

(in-package :zemacs)

(let (;; Greys
      (fg             '(0.863 0.863 0.800))  ; #dcdccc
      (fg-plus-1      '(1.000 1.000 0.937))  ; #ffffef
      (bg-minus-1     '(0.169 0.169 0.169))  ; #2b2b2b
      (bg-minus-05    '(0.220 0.220 0.220))  ; #383838
      (bg             '(0.247 0.247 0.247))  ; #3f3f3f
      (bg-plus-1      '(0.310 0.310 0.310))  ; #4f4f4f
      (bg-plus-2      '(0.373 0.373 0.373))  ; #5f5f5f
      (bg-plus-3      '(0.435 0.435 0.435))  ; #6f6f6f

      ;; The fruit
      (red            '(0.800 0.576 0.576))  ; #cc9393
      (orange         '(0.875 0.686 0.561))  ; #dfaf8f
      (yellow-minus-2 '(0.816 0.749 0.561))  ; #d0bf8f
      (yellow         '(0.941 0.875 0.686))  ; #f0dfaf
      (green          '(0.498 0.624 0.498))  ; #7f9f7f
      (green-plus-1   '(0.561 0.698 0.561))  ; #8fb28f
      (green-plus-2   '(0.624 0.773 0.624))  ; #9fc59f
      (green-plus-4   '(0.749 0.922 0.749))  ; #bfebbf
      (cyan           '(0.576 0.878 0.890))  ; #93e0e3
      (blue           '(0.549 0.816 0.827))  ; #8cd0d3
      (blue-minus-1   '(0.486 0.722 0.733))  ; #7cb8bb
      )

  (apply #'set-background bg)
  (apply #'set-foreground fg)

  ;; All 22 text faces. Anything skipped keeps the last theme's colour and weight.
  (set-face "default"            fg)                    ; #dcdccc
  (set-face "keyword"            yellow :bold t)        ; #f0dfaf  font-lock-keyword
  (set-face "function"           cyan)                  ; #93e0e3  font-lock-function-name
  (set-face "type"               blue-minus-1)          ; #7cb8bb  font-lock-type
  (set-face "string"             red)                   ; #cc9393  font-lock-string
  (set-face "number"             blue)                  ; #8cd0d3  highlight-numbers-number
  (set-face "comment"            green)                 ; #7f9f7f  font-lock-comment
  (set-face "constant"           green-plus-4)          ; #bfebbf  font-lock-constant
  (set-face "variable"           orange)                ; #dfaf8f  font-lock-variable-name
  (set-face "operator"           fg)                    ; #dcdccc  font-lock-operator
  (set-face "punctuation"        fg)                    ; #dcdccc  font-lock-delimiter
  (set-face "heading-1"          orange :bold t)        ; #dfaf8f  org-level-1
  (set-face "heading-2"          green-plus-4 :bold t)  ; #bfebbf  org-level-2
  (set-face "heading-3"          blue-minus-1 :bold t)  ; #7cb8bb  org-level-3
  (set-face "bold"               fg :bold t)            ; #dcdccc
  (set-face "italic"             fg :italic t)          ; #dcdccc
  (set-face "link"               yellow :bold t)        ; #f0dfaf  link
  (set-face "code"               green-plus-2)          ; #9fc59f  font-lock-doc
  (set-face "markup"             green)                 ; #7f9f7f  org-meta-line, a comment
  (set-face "modeline"           bg-minus-1)            ; #2b2b2b  mode-line
  (set-face "modeline-inactive"  bg-minus-05)           ; #383838  mode-line-inactive
  (set-face "modeline-text"      green-plus-1)          ; #8fb28f  mode-line

  ;; The UI 12, which a theme may leave out and this one does not.
  (set-face "region"               bg-minus-1)          ; #2b2b2b  region
  (set-face "cursor"               fg-plus-1)           ; #ffffef  cursor
  (set-face "current-line"         bg-minus-05)         ; #383838  hl-line
  (set-face "line-number"          bg-plus-3)           ; #6f6f6f  line-number
  (set-face "line-number-current"  yellow-minus-2)      ; #d0bf8f  line-number-current-line
  (set-face "divider"              bg-plus-3)           ; #6f6f6f  window-divider
  (set-face "error"                red)                 ; #cc9393  error
  (set-face "warning"              orange)              ; #dfaf8f  warning
  (set-face "match"                bg-plus-2)           ; #5f5f5f  isearch
  (set-face "popup"                bg-plus-1)           ; #4f4f4f  tooltip
  (set-face "popup-border"         bg-plus-3)           ; #6f6f6f
  (set-face "accent"               yellow)              ; #f0dfaf
  )

;;; Incense, a bowl of fruit nobody can name, and a monk with a rake.
(theme-art (:ms 120 :colors (("()~" "comment") ("!" "keyword") ("*@&" "string")
                             ("o" "heading-1") ("/|\\," "type") ("-" "line-number")
                             ("%" "function") ("8" "code") ("[]=" "variable")))
  (art-frames 80
    (lambda (c f)
      (let* ((back (>= f 40)) (g (mod f 40)) (step (evenp (floor f 2)))
             (x (if back (- 58 (* 1.65 g)) (+ -8 (* 1.65 g))))
             (rake (if back x (+ x 6))))
        ;; He rakes it on the way out and smooths it on the way home.
        (dotimes (i 56)
          (dolist (y '(6 7))
            (art-put c i y (if (and (< i rake) (oddp (+ y (floor i 2)))) #\~ #\-))))
        (art-sprite c x 3
          (if back
              (if step '("    o" " ,_/|" " | / \\") '("    o" " ,_/|" " |  |\\"))
              (if step '("  o" "  |\\_," " / \\ |") '("  o" "  |\\_," " /|  |"))))
        (art-sprite c 5 4 '("  .@%8." " [&@%@8]" "  [===]"))
        ;; Two strands of smoke that wander further the higher they get.
        (dotimes (y 4)
          (dolist (strand '(0 0.5))
            (let* ((up (- 4 y)) (at (- strand (/ up 7.0))))
              (art-put c (+ 42.5 (* 0.65 up (art-wave f 40 :offset at))) y
                       (if (> (art-wave f 40 :offset (+ at 0.25)) 0) #\( #\))))))
        (art-put c 42 4 #\*)
        (art-sprite c 39 5 '("   !" " [===]"))))))

;;; The old alien fruit salad: the raised bar it had in Emacs, folder tabs, soft odd
;;; letters, and calm.
(theme-look :density "roomy" :tab-bar "auto" :tab-style "folder" :modeline-style "bevel"
            :cursor-animation 50 :font "Fantasque Sans Mono")
