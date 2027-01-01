;;;; monokai — six bright things, all in the air
;;;;
;;;; Wimer Hazenberg drew Monokai for TextMate in 2006, and every editor since
;;;; has carried a copy. This is that one, not Monokai Pro. The colours are read
;;;; from two open ports, Microsoft's `theme-monokai' for VS Code, whose notes
;;;; list the original grounds, and `oneKelvinSmith/monokai-emacs', which agree
;;;; on every accent: pink keywords and operators, green functions, blue italic
;;;; types, yellow strings, violet constants.
;;;;
;;;; Comments are the original #75715e, as in the Emacs port; VS Code has since
;;;; brightened its own. `variable' is the body colour, as in both. Selection
;;;; and found text are VS Code's translucent fills laid on the ground, a face
;;;; here being opaque. Two heading levels are this port's, below upstream's
;;;; green one.
;;;;
;;;;   (load-theme "monokai")

(in-package :zemacs)

(let (;; Grounds
      (bg        '(0.153 0.157 0.133))  ; #272822  editor.background
      (sunk      '(0.118 0.122 0.110))  ; #1e1f1c  the tab well
      (raised    '(0.255 0.263 0.224))  ; #414339  statusBar.background
      (line      '(0.243 0.239 0.196))  ; #3e3d32  editor.lineHighlightBackground
      (edge      '(0.204 0.208 0.184))  ; #34352f  editorGroup.border
      (selection '(0.341 0.353 0.353))  ; #575a5a  #878b91 at 50%  editor.selectionBackground
      (found     '(0.286 0.286 0.361))  ; #49495c  #6a6a96 at 50%  editor.wordHighlightStrongBackground

      ;; Foregrounds
      (fg        '(0.973 0.973 0.949))  ; #f8f8f2
      (caret     '(0.973 0.973 0.941))  ; #f8f8f0  editorCursor.foreground
      (gutter    '(0.565 0.565 0.541))  ; #90908a  editorLineNumber.foreground
      (gutter-on '(0.761 0.761 0.749))  ; #c2c2bf  editorLineNumber.activeForeground
      (grey      '(0.459 0.443 0.369))  ; #75715e

      ;; Accents
      (pink      '(0.976 0.149 0.447))  ; #f92672
      (green     '(0.651 0.886 0.180))  ; #a6e22e
      (blue      '(0.400 0.851 0.937))  ; #66d9ef
      (yellow    '(0.902 0.859 0.455))  ; #e6db74
      (orange    '(0.992 0.592 0.122))  ; #fd971f
      (violet    '(0.682 0.506 1.000))  ; #ae81ff
      (red       '(0.957 0.278 0.278))  ; #f44747  invalid
      (amber     '(0.804 0.592 0.192))  ; #cd9731  token.warn-token
      )

  (apply #'set-background bg)
  (apply #'set-foreground fg)

  ;; All 22 text faces. Anything skipped keeps the last theme's colour and weight.
  (set-face "default"            fg)              ; #f8f8f2
  (set-face "keyword"            pink)            ; #f92672  keyword, storage
  (set-face "function"           green)           ; #a6e22e  entity.name.function
  (set-face "type"               blue :italic t)  ; #66d9ef  storage.type, support.type
  (set-face "string"             yellow)          ; #e6db74  string
  (set-face "number"             violet)          ; #ae81ff  constant.numeric
  (set-face "comment"            grey)            ; #75715e  comment
  (set-face "constant"           violet)          ; #ae81ff  constant.language
  (set-face "variable"           fg)              ; #f8f8f2  variable
  (set-face "operator"           pink)            ; #f92672  keyword.operator
  (set-face "punctuation"        fg)              ; #f8f8f2
  (set-face "heading-1"          green :bold t)   ; #a6e22e  markup.heading
  (set-face "heading-2"          orange :bold t)  ; #fd971f
  (set-face "heading-3"          blue :bold t)    ; #66d9ef
  (set-face "bold"               blue :bold t)    ; #66d9ef  markup.bold
  (set-face "italic"             blue :italic t)  ; #66d9ef  markup.italic
  (set-face "link"               yellow)          ; #e6db74  markup.underline.link
  (set-face "code"               orange)          ; #fd971f  markup.inline.raw
  (set-face "markup"             grey)            ; #75715e
  (set-face "modeline"           raised)          ; #414339
  (set-face "modeline-inactive"  sunk)            ; #1e1f1c
  (set-face "modeline-text"      fg)              ; #f8f8f2

  ;; The UI 12, which a theme may leave out and this one does not.
  (set-face "region"               selection)     ; #575a5a
  (set-face "cursor"               caret)         ; #f8f8f0
  (set-face "current-line"         line)          ; #3e3d32
  (set-face "line-number"          gutter)        ; #90908a
  (set-face "line-number-current"  gutter-on)     ; #c2c2bf
  (set-face "divider"              edge)          ; #34352f
  (set-face "error"                red)           ; #f44747
  (set-face "warning"              amber)         ; #cd9731
  (set-face "match"                found)         ; #49495c
  (set-face "popup"                sunk)          ; #1e1f1c  editorWidget.background
  (set-face "popup-border"         grey)          ; #75715e  editorSuggestWidget.border
  (set-face "accent"               pink)          ; #f92672
  )

;;; A monkey (mono, in Spanish) keeps all six accents in the air.
(theme-art (:ms 90 :colors (("O" "keyword") ("0" "function") ("@" "string")
                            ("8" "number") ("%" "code") ("&" "type") ("^=" "default")
                            ("()_/\\.-" "warning")))
  (art-frames 48
    (lambda (c f)
      (art-sprite c 15 2
        (if (evenp (floor f 4))
            '("          .-----."
              "        _/ _   _ \\_"
              "       (_ ( ^ ^ ) _)"
              "(_       \\ (_=_) /"
              "  \\_______)-----(______"
              "          )     (      \\_)")
            '("          .-----."
              "        _/ _   _ \\_"
              "       (_ ( ^ ^ ) _)"
              "         \\ (_=_) /       _)"
              "    ______)-----(_______/"
              " (_/      )     (")))
      ;; A shower: up from one hand, over the head, and back across low.
      (dotimes (i 6)
        (let* ((p (mod (+ (/ f 48.0) (/ i 6.0)) 1))
               (up (/ p 0.8))
               (x (if (< p 0.8) (+ 13 (* 29 up)) (- 42 (* 145 (- p 0.8)))))
               (y (if (< p 0.8) (- 5.5 (* 22 up (- 1 up))) 7))
               (ch (char "O0@8%&" i)))
          (art-put c x y ch)
          (art-put c (1+ x) y ch))))))

;;; TextMate and Sublime, 2006: folder tabs, dotted guides, a bar along the bottom.
(theme-look :tab-style "folder" :cursor-animation 0 :motion "quick"
            :indent-guides "dots" :scroll-bar "always")
