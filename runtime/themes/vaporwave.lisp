;;;; vaporwave — the mall is closed, the music isn't
;;;;
;;;; An original theme, and the calm sort of vaporwave: pastels on a deep violet, all
;;;; of them about as light as each other, so nothing on the screen is louder than
;;;; the rest. Pink and teal lead, as they should.
;;;;
;;;;   (load-theme "vaporwave")

(in-package :zemacs)

(let (;; After closing
      (violet   '(0.141 0.102 0.251))  ; #241a40
      (basement '(0.102 0.071 0.184))  ; #1a122f
      (carpet   '(0.192 0.141 0.333))  ; #312455
      (tile     '(0.275 0.208 0.478))  ; #46357a
      (neon     '(0.353 0.275 0.569))  ; #5a4691
      ;; The escalator
      (dusk     '(0.459 0.396 0.624))  ; #75659f
      (haze     '(0.592 0.533 0.761))  ; #9788c2
      (pearl    '(0.925 0.894 0.980))  ; #ece4fa
      ;; Pastels
      (pink     '(1.000 0.624 0.824))  ; #ff9fd2
      (teal     '(0.490 0.890 0.855))  ; #7de3da
      (lavender '(0.722 0.643 1.000))  ; #b8a4ff
      (peach    '(1.000 0.769 0.608))  ; #ffc49b
      (sky      '(0.573 0.784 1.000))  ; #92c8ff
      (mint     '(0.698 0.933 0.706))  ; #b2eeb4
      (rose     '(1.000 0.541 0.624))  ; #ff8a9f
      )
  (apply #'set-background violet)
  (apply #'set-foreground pearl)

  ;; The 22 every theme sets.
  (set-face "default"             pearl)
  (set-face "keyword"             pink)
  (set-face "function"            teal)
  (set-face "type"                lavender)
  (set-face "string"              peach)
  (set-face "number"              mint)
  (set-face "comment"             haze :italic t)
  (set-face "constant"            sky)
  (set-face "variable"            pearl)
  (set-face "operator"            pink)
  (set-face "punctuation"         haze)
  (set-face "heading-1"           pink :bold t)
  (set-face "heading-2"           teal :bold t)
  (set-face "heading-3"           lavender :bold t)
  (set-face "bold"                pearl :bold t)
  (set-face "italic"              lavender :italic t)
  (set-face "link"                sky)
  (set-face "code"                mint)
  (set-face "markup"              haze)
  (set-face "modeline"            tile)
  (set-face "modeline-inactive"   basement)
  (set-face "modeline-text"       pearl :bold t)

  ;; The twelve a theme may leave out.
  (set-face "region"              tile)
  (set-face "cursor"              pink)
  (set-face "current-line"        carpet)
  (set-face "line-number"         dusk)
  (set-face "line-number-current" pink)
  (set-face "divider"             tile)
  (set-face "error"               rose :bold t)
  (set-face "warning"             peach :bold t)
  (set-face "match"               neon)
  (set-face "popup"               carpet)
  (set-face "popup-border"        dusk)
  (set-face "accent"              teal))

;;; A bust, a palm, a sun going down in slices. Somebody lends the bust their
;;; sunglasses for a while, and it cheers up.
(theme-art (:ms 130 :colors (("@(){}.:>" "default") ("#=" "string") ("_/\\|" "keyword") ("%\"" "number") ("!;" "constant")
                             ("W[]-*" "type") ("~ou" "function") ("+" "string")))
  (let* ((sun '("    ########    " "  ############  " " ############## " " ############## " "################"))
         (palm '("  .%%%.  .%%%." " %%\" \"%%%%\" \"%%" " %\"  %%!!%%  \"%" "    %\" !! \"%"))
         (bust '("     .@@@@@." "    @@@@@@@@@" "    @(     )@" "    @( o o )@" "     (  >  )" "      ( ~ )" "    .:{   }:." "  .{         }."))
         ;; The room without the sun or the palm, once for each place the grid's
         ;; moving line can be.
         (room (loop for near from 6 to 7
                     collect (art-still (lambda (c f) (declare (ignore f))
                       (art-text c 0 5 "________________________________________________________")
                       (loop for x from 0 below 56 by 2 do (art-put c x near #\_))
                       (loop for y from 6 to 7 for spread in '(8 15)
                             do (loop for k from -4 to 4
                                      do (art-put c (+ 28 (* k spread)) y (cond ((< k 0) #\/) ((= k 0) #\|) (t #\\)))))
                       (loop for y from 4 to 7 do (art-text c 48 y (if (oddp y) "!;" ";!")))
                       (art-sprite c 0 0 bust))))))
    (art-frames 88
      (lambda (c f)
        (replace c (nth (floor (mod f 22) 11) room))
        ;; Slices rise through the sun, a row at a time.
        (loop for line in sun for y from 0
              do (replace c (if (zerop (mod (+ y (floor f 11)) 4)) (substitute #\= #\# line) line) :start1 (+ 20 (* 57 y))))
        (loop for (x y) in '((16 1) (38 0) (18 3) (39 2)) for i from 0
              do (when (art-step (+ f (* 22 i)) 88 '(nil t t nil)) (art-put c x y #\+)))
        (art-sprite c (+ 41 (round (* 0.9 (art-wave f 88)))) 0 palm)
        (let ((y (cond ((< f 14) -1) ((< f 30) (floor (- f 14) 4)) ((< f 72) 3) (t (- 3 (floor (- f 69) 4))))))
          (when (>= y 0) (art-text c 4 y "[WW]-[WW]"))
          (when (< 32 f 74) (art-put c 8 5 #\u))
          (when (<= 36 f 41) (art-put c (elt '(5 6 7 9 10 11) (- f 36)) 3 #\*)))))))

;;; A desktop of 1995 in an empty mall: bevels, folder tabs and hard shadows, all of
;;; it in pastel.
(theme-look :border-width 2 :shadow-strength 60 :shadow-style "hard" :density "compact"
            :pane-gap 6 :tab-style "folder" :modeline-style "bevel"
            :cursor-style "outline" :cursor-animation 100 :cursor-blink "blink"
            :indent-guides "dots" :backdrop "gradient" :backdrop-strength 40
            :font "Space Mono" :dashboard-style "card")
