;;;; gruber-darker — one bulb, one desk, no plugins
;;;;
;;;; `rexim/gruber-darker-theme': Jason Blevins's darker variant, for Emacs, of
;;;; the Gruber Dark that John Gruber made for BBEdit, extended since by Alexey
;;;; Kutepov. Bold yellow keywords, green strings, brown comments and a great
;;;; deal of plain text, which is the point. Names are the theme's own, with a
;;;; plus sign or a minus sign spelled out.
;;;;
;;;; Upstream sets no org or outline faces, so the three heading levels are what
;;;; Emacs falls back to: function, variable, keyword. This port's own: numbers
;;;; take the unused wisteria, there being no upstream face for them; `code' is
;;;; the grey-green of constants; the focused bar is a step up from the one
;;;; shade upstream gives both.
;;;;
;;;;   (load-theme "gruber-darker")

(in-package :zemacs)

(let (;; Greys
      (fg         '(0.894 0.894 0.937))  ; #e4e4ef
      (fg-plus-1  '(0.957 0.957 1.000))  ; #f4f4ff
      (white      '(1.000 1.000 1.000))  ; #ffffff
      (bg         '(0.094 0.094 0.094))  ; #181818
      (bg-plus-1  '(0.157 0.157 0.157))  ; #282828
      (bg-plus-2  '(0.271 0.239 0.255))  ; #453d41
      (bg-plus-3  '(0.282 0.282 0.282))  ; #484848
      (bg-plus-4  '(0.322 0.286 0.306))  ; #52494e

      ;; Everything else
      (red-plus-1 '(1.000 0.310 0.345))  ; #ff4f58
      (green      '(0.451 0.788 0.212))  ; #73c936
      (yellow     '(1.000 0.867 0.200))  ; #ffdd33
      (brown      '(0.800 0.549 0.235))  ; #cc8c3c
      (quartz     '(0.584 0.663 0.624))  ; #95a99f
      (niagara    '(0.588 0.651 0.784))  ; #96a6c8
      (wisteria   '(0.620 0.584 0.780))  ; #9e95c7
      )

  (apply #'set-background bg)
  (apply #'set-foreground fg)

  ;; All 22 text faces. Anything skipped keeps the last theme's colour and weight.
  (set-face "default"            fg)                 ; #e4e4ef
  (set-face "keyword"            yellow :bold t)     ; #ffdd33  font-lock-keyword
  (set-face "function"           niagara)            ; #96a6c8  font-lock-function-name
  (set-face "type"               quartz)             ; #95a99f  font-lock-type
  (set-face "string"             green)              ; #73c936  font-lock-string
  (set-face "number"             wisteria)           ; #9e95c7  see the header
  (set-face "comment"            brown)              ; #cc8c3c  font-lock-comment
  (set-face "constant"           quartz)             ; #95a99f  font-lock-constant
  (set-face "variable"           fg-plus-1)          ; #f4f4ff  font-lock-variable-name
  (set-face "operator"           fg)                 ; #e4e4ef
  (set-face "punctuation"        fg)                 ; #e4e4ef
  (set-face "heading-1"          niagara :bold t)    ; #96a6c8  outline-1
  (set-face "heading-2"          fg-plus-1 :bold t)  ; #f4f4ff  outline-2
  (set-face "heading-3"          yellow :bold t)     ; #ffdd33  outline-3
  (set-face "bold"               fg :bold t)         ; #e4e4ef
  (set-face "italic"             fg :italic t)       ; #e4e4ef
  (set-face "link"               niagara)            ; #96a6c8  link
  (set-face "code"               quartz)             ; #95a99f
  (set-face "markup"             brown)              ; #cc8c3c  org-meta-line, a comment
  (set-face "modeline"           bg-plus-2)          ; #453d41
  (set-face "modeline-inactive"  bg-plus-1)          ; #282828  mode-line-inactive
  (set-face "modeline-text"      white)              ; #ffffff  mode-line

  ;; The UI 12, which a theme may leave out and this one does not.
  (set-face "region"               bg-plus-3)        ; #484848  region
  (set-face "cursor"               yellow)           ; #ffdd33  cursor
  (set-face "current-line"         bg-plus-1)        ; #282828
  (set-face "line-number"          bg-plus-4)        ; #52494e  line-number
  (set-face "line-number-current"  yellow)           ; #ffdd33  line-number-current-line
  (set-face "divider"              bg-plus-2)        ; #453d41  vertical-border
  (set-face "error"                red-plus-1)       ; #ff4f58  compilation-error
  (set-face "warning"              yellow)           ; #ffdd33  flymake-warnline
  (set-face "match"                bg-plus-4)        ; #52494e  match
  (set-face "popup"                bg-plus-1)        ; #282828  company-tooltip
  (set-face "popup-border"         bg-plus-4)        ; #52494e
  (set-face "accent"               yellow)           ; #ffdd33
  )

;;; A bulb on a wire. Everything on the desk exists only while it is lit.
(theme-art (:ms 100 :colors (("|~" "comment") ("()@" "keyword") ("." "line-number")
                             ("_" "type") ("[]=" "function") ("{}#" "string")
                             ("\\/" "number") ("o" "accent") ("^-w" "default")))
  (art-frames 56
    (lambda (c f)
      (let* ((swing (art-wave f 56)) (bx (+ 27.5 (* 17 swing))) (lean (* 3.4 swing)))
        ;; The wire, from the middle of the ceiling.
        (art-put c (+ 27.5 (* 6 swing)) 0 (cond ((< swing -0.3) #\/) ((> swing 0.3) #\\) (t #\|)))
        (loop for line in
              '("                                                        "
                "       ________                              /\\_/\\      "
                "      | ###    |         ~ ~      {}        ( -.- )     "
                "      | ## ### |        [====]=  {}{}       (  w  )~    "
                "      |_#####__|  [===] [====]=  _[]_   ____(_/_\\_)__   "
                "  ______/__\\______[===]_[====]___[__]__|_____________|_ ")
              for y from 2
              for at = (+ bx (* lean (- y 1.5) 0.45)) for half = (* 2.9 (- y 0.8))
              do (loop for ch across line for x from 0
                       when (< (abs (- x at)) half)
                         do (cond ((char/= ch #\Space) (art-put c x y ch))
                                  ((zerop (mod (+ x (* 2 y)) 4)) (art-put c x y #\.)))))
        (art-text c (- bx 1) 1 "(@)")
        ;; Except the cat, who is always awake when nobody can see.
        (when (< swing 0.1) (art-text c 46 4 (if (< 30 f 33) "- -" "o o")))))))

;;; One bulb, one desk, no plugins: no tabs, no motion. Text.
(theme-look :density "compact" :page-margin 4 :tab-bar "never" :cursor-animation 0
            :motion "none" :scroll-bar "never")
