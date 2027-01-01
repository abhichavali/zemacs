;;;; ayu-light — sunny side up, flipped once
;;;;
;;;; The bright variant of ayu, by the same Ike Ku as `ayu-dark', and like it
;;;; from `ayu-theme/ayu-colors' at v8.0.1, checked against the opaque literals
;;;; in `Shatur/neovim-ayu', which is where the comment, the gutter and the two
;;;; bands come from: the palette writes those as translucent.
;;;;
;;;; Most of ayu light's accents are under the contrast floors the other themes
;;;; keep, and they are as published. Names and assignments follow `ayu-dark'
;;;; where upstream decides them. Where `ayu-dark' chose for itself, this file
;;;; chooses something darker: brackets, bold, italic and the third heading in
;;;; the body colour, the second heading and `code' in the violet of constants.
;;;;
;;;;   (load-theme "ayu-light")

(in-package :zemacs)

(let (;; Grounds
      (bg          '(0.973 0.976 0.980))  ; #f8f9fa  ui.bg
      (panel       '(0.953 0.957 0.961))  ; #f3f4f5  ui.panel.bg
      (line        '(0.906 0.918 0.929))  ; #e7eaed  editor.line
      (selection   '(0.827 0.882 0.961))  ; #d3e1f5  editor.selection.active
      (gutter      '(0.800 0.812 0.827))  ; #cccfd3  editor.gutter.normal
      (gutter-on   '(0.627 0.651 0.675))  ; #a0a6ac  editor.gutter.active
      (find-match  '(0.914 0.855 0.984))  ; #e9dafb  #9f40ff at 17%  editor.findMatch.active

      ;; Foregrounds
      (fg          '(0.361 0.380 0.400))  ; #5c6166  editor.fg
      (ui          '(0.541 0.569 0.600))  ; #8a9199  ui.fg
      (comment     '(0.671 0.678 0.694))  ; #abadb1

      ;; Accents
      (accent      '(1.000 0.667 0.200))  ; #ffaa33  common.accent
      (tag         '(0.333 0.706 0.831))  ; #55b4d4
      (func        '(0.949 0.682 0.286))  ; #f2ae49
      (entity      '(0.224 0.620 0.902))  ; #399ee6
      (ayu-string  '(0.525 0.702 0.000))  ; #86b300
      (ayu-keyword '(0.980 0.553 0.243))  ; #fa8d3e
      (constant    '(0.639 0.478 0.800))  ; #a37acc
      (operator    '(0.929 0.576 0.400))  ; #ed9366
      (ayu-error   '(0.902 0.314 0.314))  ; #e65050  common.error
      )

  (apply #'set-background bg)
  (apply #'set-foreground fg)

  ;; All 22 text faces. Anything skipped keeps the last theme's colour and weight.
  (set-face "default"            fg)                  ; #5c6166  Normal
  (set-face "keyword"            ayu-keyword)         ; #fa8d3e  Statement, keyword
  (set-face "function"           func)                ; #f2ae49  entity.name.function
  (set-face "type"               entity)              ; #399ee6  Type, Identifier
  (set-face "string"             ayu-string)          ; #86b300  String
  (set-face "number"             constant)            ; #a37acc  constant.numeric
  (set-face "comment"            comment :italic t)   ; #abadb1  Comment
  (set-face "constant"           constant)            ; #a37acc  Constant
  (set-face "variable"           fg)                  ; #5c6166  @variable
  (set-face "operator"           operator)            ; #ed9366  keyword.operator
  (set-face "punctuation"        fg)                  ; #5c6166  see the header
  (set-face "heading-1"          ayu-string :bold t)  ; #86b300  markup.heading
  (set-face "heading-2"          constant :bold t)    ; #a37acc
  (set-face "heading-3"          fg :bold t)          ; #5c6166
  (set-face "bold"               fg :bold t)          ; #5c6166
  (set-face "italic"             fg :italic t)        ; #5c6166
  (set-face "link"               tag)                 ; #55b4d4  markup.underline.link
  (set-face "code"               constant)            ; #a37acc
  (set-face "markup"             ui)                  ; #8a9199
  (set-face "modeline"           line)                ; #e7eaed
  (set-face "modeline-inactive"  panel)               ; #f3f4f5
  (set-face "modeline-text"      fg :bold t)          ; #5c6166

  ;; The UI 12, which a theme may leave out and this one does not.
  (set-face "region"               selection)         ; #d3e1f5
  (set-face "cursor"               accent)            ; #ffaa33  editorCursor.foreground
  (set-face "current-line"         panel)             ; #f3f4f5
  (set-face "line-number"          gutter)            ; #cccfd3
  (set-face "line-number-current"  gutter-on)         ; #a0a6ac
  (set-face "divider"              line)              ; #e7eaed
  (set-face "error"                ayu-error)         ; #e65050  DiagnosticError
  (set-face "warning"              ayu-keyword)       ; #fa8d3e  DiagnosticWarn
  (set-face "match"                find-match)        ; #e9dafb  editor.findMatch.active
  (set-face "popup"                panel)             ; #f3f4f5
  (set-face "popup-border"         gutter)            ; #cccfd3
  (set-face "accent"               accent)            ; #ffaa33
  )

;;; Breakfast. The egg goes up, turns over, and comes down the right way.
(theme-art (:ms 90 :colors (("@" "accent") ("(~)-_'\\/|=" "default") ("^" "error")
                            ("#," "keyword") ("%" "function") ("[]" "type")
                            ("." "comment") (":" "constant")))
  (art-frames 64
    (lambda (c f)
      (let* ((air (/ (- f 20) 24.0)) (up (< 0 air 1))
             (pan (+ 4 (cond ((or (< 15 f 20) (< 43 f 47)) 1) ((< 19 f 24) -1) (t 0))))
             (pop (if (< 40 f 58) (- 3 (floor (abs (- f 48)) 5)) 0)))
        ;; Toaster, on a timer of its own.
        (when (plusp pop) (art-sprite c 5 (- 5 pop) '("[%%%]" "[%%%]")))
        (art-sprite c 2 5 (list " __=====__" (if (plusp pop) "|         |-" "|         |_")
                                "|__:::::__|"))
        ;; Gas under it, then the pan, then whatever is in the pan.
        (art-text c 23 7 (if (evenp (floor f 2)) "^,^^,^^,^^" ",^^,^^,^^,"))
        (art-sprite c 20 (1+ pan) '("\\                /=========" " \\______________/"))
        (if up
            (art-sprite c 23 (- pan (* 15 air (- 1 air)))
                        (art-step (- f 20) 24
                                  '(("   .--." " .( @@ )." "  `-..-'")
                                    ("    .-." "  .'  @@" "  `--'")
                                    (" ___@@___")
                                    ("   .--." " .(    )." "  `-..-'")
                                    (" --------" "    @@")
                                    ("   .-." "  @@  '." "    `--'")
                                    ("   .--." " .( @@ )." "  `-..-'"))))
            (progn
              (art-text c 23 (1+ pan) "~~~(@@)~~~")
              ;; Fat spits only when there is something to spit at.
              (dotimes (i 3)
                (art-put c (+ 23 (* 10 (art-rand (+ i (* 7 (floor f 2))))))
                         (- pan (mod (+ f i) 3)) #\.))))))))

;;; The same on a white plate.
(theme-look :tab-style "underline" :cursor-style "soft" :cursor-animation 40
            :motion "quick" :font "Geist Mono")
