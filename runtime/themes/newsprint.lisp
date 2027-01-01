;;;; newsprint — extra, extra: man exits editor
;;;;
;;;; An original light theme: black ink, off-white stock, and the one spot of red the
;;;; second plate could afford. Functions get the red, because they are the headline
;;;; of any file. The rest is weight, slant and how much ink there was.
;;;;
;;;;   (load-theme "newsprint")

(in-package :zemacs)

(let (;; Stock
      (stock  '(0.961 0.945 0.902))  ; #f5f1e6
      (margin '(0.925 0.902 0.839))  ; #ece6d6
      (fold   '(0.875 0.847 0.769))  ; #dfd8c4
      (column '(0.827 0.792 0.698))  ; #d3cab2
      ;; Ink, from a full roller to a dry one
      (ink    '(0.082 0.082 0.082))  ; #151515
      (second '(0.231 0.227 0.216))  ; #3b3a37
      (worn   '(0.373 0.361 0.333))  ; #5f5c55
      (dry    '(0.514 0.494 0.451))  ; #837e73
      (faint  '(0.659 0.635 0.580))  ; #a8a294
      ;; The spot colour
      (red    '(0.761 0.094 0.114))  ; #c2181d
      )
  (apply #'set-background stock)
  (apply #'set-foreground ink)

  ;; The 22 every theme sets.
  (set-face "default"             ink)
  (set-face "keyword"             ink :bold t)
  (set-face "function"            red :bold t)
  (set-face "type"                second :italic t)
  (set-face "string"              worn)
  (set-face "number"              red)
  (set-face "comment"             dry :italic t)
  (set-face "constant"            second :bold t)
  (set-face "variable"            ink)
  (set-face "operator"            second)
  (set-face "punctuation"         worn)
  (set-face "heading-1"           ink :bold t)
  (set-face "heading-2"           red :bold t)
  (set-face "heading-3"           worn :bold t)
  (set-face "bold"                ink :bold t)
  (set-face "italic"              ink :italic t)
  (set-face "link"                red :italic t)
  (set-face "code"                second)
  (set-face "markup"              dry)
  (set-face "modeline"            ink)
  (set-face "modeline-inactive"   second)
  (set-face "modeline-text"       stock :bold t)

  ;; The twelve a theme may leave out.
  (set-face "region"              fold)
  (set-face "cursor"              red)
  (set-face "current-line"        margin)
  (set-face "line-number"         faint)
  (set-face "line-number-current" ink)
  (set-face "divider"             column)
  (set-face "error"               red :bold t)
  (set-face "warning"             second :bold t)
  (set-face "match"               column)
  (set-face "popup"               margin)
  (set-face "popup-border"        dry)
  (set-face "accent"              red))

;;; One roller, two editions. It prints the first on the way over and the
;;; correction on the way back.
(theme-art (:ms 110 :colors (("#*!" "function") ("ABCDEFGHIJKLMNOPQRSTUVWXYZ" "keyword") ("abcdefghijklmnopqrstuvwxyz:,'" "string")
                             ("%" "default") ("|=-_" "comment") ("." "comment")))
  (flet ((edition (headline deck picture)
           (art-still (lambda (c f) (declare (ignore f))
             (art-text c 1 0 "THE  DAILY  BUFFER   -   LATE  EDITION   -   ONE KEY")
             (art-text c 0 1 "========================================================")
             (art-text c 1 2 headline)
             (art-text c 1 3 deck)
             (loop for line in picture for y from 4 do (art-text c 38 y line))
             (dotimes (y 4)
               (loop for x in '(1 19) for from in (list (* 5 y) (* 5 (mod (+ y 2) 5)))
                     do (art-text c x (+ y 4) (subseq "== === ===== = ==== == === ======= == === = ====" from (+ from 16)))))))))
    (let* ((first-one (edition "* * *   M A N   E X I T S   E D I T O R   * * *"
                               " asked how, he said only ':wq', and wept"
                               '("..:%%%%%%:..  " ".:%% %% %%:.  " ".:%%%  %%%:.  " "..:%%%%%%:..  ")))
           (second-one (edition "* * *   S E M I C O L O N   F O U N D   * * *"
                                " it had been on line 41 the whole time"
                                '("..::: %% :::.. " "..::::::::::.. " "..::: %% :::.. " "..:::: % :::.. ")))
           (roller '(".---." "|###|" "|###|" "|###|" "|###|" "'---'")))
      (art-frames 96
        (lambda (c f)
          (let* ((x (cond ((< f 24) (- (floor (* f 2.7)) 6)) ((< f 48) 60) ((< f 72) (- 58 (floor (* (- f 48) 2.7)))) (t -8)))
                 (cut (max 0 (min 56 (+ x 2)))))
            (replace c second-one)
            (dotimes (y 8)              ; the first edition is whatever is left of the roller
              (replace c first-one :start1 (* 57 y) :start2 (* 57 y) :end2 (+ (* 57 y) cut)))
            (art-sprite c x 2 roller)
            (when (< -6 x 56)           ; the ink goes round
              (art-put c (+ x 1 (mod f 3)) (+ 3 (mod f 4)) #\%))))))))

;;; A broadsheet: headlines in Times, columns with wide margins, hairline rules, and
;;; stock with a grain to it.
(theme-look :density "roomy" :page-margin 24 :tab-style "underline" :cursor-style "bar"
            :cursor-animation 0 :motion "quick" :current-line-style "underline"
            :scroll-bar "never" :backdrop "paper" :backdrop-strength 40
            :font "IBM Plex Mono" :prose-font "/System/Library/Fonts/Times.ttc")
