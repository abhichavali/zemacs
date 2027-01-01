;;;; espresso — the third one was a mistake
;;;;
;;;; An original theme: lifted coffee browns with milk for the text. Crema, cinnamon
;;;; and hazelnut carry the warm half of the code, and the cool half is what else is
;;;; on the bar: sage, slate blue, a blackcurrant.
;;;;
;;;;   (load-theme "espresso")

(in-package :zemacs)

(let (;; The roast
      (roast    '(0.149 0.110 0.090))  ; #261c17
      (grounds  '(0.110 0.078 0.063))  ; #1c1410
      (bean     '(0.208 0.157 0.122))  ; #35281f
      (husk     '(0.302 0.227 0.176))  ; #4d3a2d
      (tamped   '(0.388 0.290 0.216))  ; #634a37
      ;; Milk
      (saucer   '(0.490 0.404 0.333))  ; #7d6755
      (oat      '(0.627 0.541 0.463))  ; #a08a76
      (milk     '(0.945 0.898 0.835))  ; #f1e5d5
      ;; The menu
      (crema    '(0.910 0.706 0.424))  ; #e8b46c
      (cinnamon '(0.910 0.541 0.369))  ; #e88a5e
      (hazel    '(0.812 0.682 0.549))  ; #cfae8c
      (sage     '(0.663 0.753 0.541))  ; #a9c08a
      (slate    '(0.588 0.737 0.796))  ; #96bccb
      (currant  '(0.878 0.549 0.620))  ; #e08c9e
      )
  (apply #'set-background roast)
  (apply #'set-foreground milk)

  ;; The 22 every theme sets.
  (set-face "default"             milk)
  (set-face "keyword"             cinnamon :bold t)
  (set-face "function"            crema)
  (set-face "type"                slate)
  (set-face "string"              sage)
  (set-face "number"              currant)
  (set-face "comment"             oat :italic t)
  (set-face "constant"            hazel :bold t)
  (set-face "variable"            milk)
  (set-face "operator"            cinnamon)
  (set-face "punctuation"         oat)
  (set-face "heading-1"           crema :bold t)
  (set-face "heading-2"           cinnamon :bold t)
  (set-face "heading-3"           slate :bold t)
  (set-face "bold"                milk :bold t)
  (set-face "italic"              hazel :italic t)
  (set-face "link"                slate)
  (set-face "code"                currant)
  (set-face "markup"              oat)
  (set-face "modeline"            husk)
  (set-face "modeline-inactive"   grounds)
  (set-face "modeline-text"       milk :bold t)

  ;; The twelve a theme may leave out.
  (set-face "region"              husk)
  (set-face "cursor"              crema)
  (set-face "current-line"        bean)
  (set-face "line-number"         saucer)
  (set-face "line-number-current" crema)
  (set-face "divider"             husk)
  (set-face "error"               currant :bold t)
  (set-face "warning"             crema :bold t)
  (set-face "match"               tamped)
  (set-face "popup"               bean)
  (set-face "popup-border"        saucer)
  (set-face "accent"              crema))

;;; Three cups. Watch the machine during the third.
(theme-art (:ms 100 :colors (("#" "keyword") ("~" "function") ("|\\/_)" "default") ("=.'" "constant") ("!" "keyword")
                             ("*" "number") ("(" "operator") ("s" "comment") ("+-" "type") ("CUPS123I" "string")))
  (let ((cup '("|       |_" "|       | )" " \\_____/-'"))
        (set (art-still (lambda (c f) (declare (ignore f))
               (art-text c 49 1 "CUPS")
               (art-text c 0 7 "========================================================")))))
    (art-frames 96
      (lambda (c f)
        (replace c set)
        (let* ((n (floor f 32)) (k (mod f 32))
               (jolt (if (and (= n 2) (< 9 k 26)) (- (mod f 2) (if (< (mod f 5) 2) 1 0)) 0))
               (x (cond ((< k 7) (- (* 4 k) 6)) ((< k 26) 22) (t (+ 22 (* (- k 25) 6)))))
               (level (max 0 (min 6 (floor (- k 8) 2)))))
          (art-sprite c (+ 12 jolt) 0
                      (list ".================================."
                            (format nil "'  (~a)    (~a)      +  +  ~a     '"
                                    (cond ((= jolt 0) (if (< 8 k 25) "/" "|")) ((evenp f) "\\") (t "/"))
                                    (cond ((= jolt 0) "|") ((evenp f) "/") (t "-"))
                                    (if (and (< 8 k 25) (evenp (floor f (if (= n 2) 1 3)))) "*" "+"))
                            "'==========.___.================='"))
          (art-sprite c (+ 22 jolt) 3 '(" \\_U_/=====  "))
          (art-sprite c x 4 cup)
          (when (> k 8)                 ; two rows of cup, the top one by thirds
            (loop for i from 0 below (ceiling level 3) for y from 5 downto 4
                  do (art-text c (1+ x) y (elt '("_______" "~~~~~~~" "=======" "#######") (min 3 (- level (* 3 i) 1)))))
            (when (< k 25)              ; and the stream down to it
              (loop for y from 4 below (- 6 (ceiling level 3)) do (art-put c (+ 26 jolt) y #\!))))
          (when (< 24 k) (art-text c (+ x 2 (mod f 2)) 3 "s s") )
          (art-text c 50 2 (make-string (if (> k 27) (1+ n) (if (and (= n 0) (< k 4)) 3 n)) :initial-element #\I)))))))

;;; A café: folder tabs like order cards, the bill typed, and the pages in an old
;;; book face.
(theme-look :tab-style "folder" :cursor-animation 70 :indent-guides "dots"
            :backdrop "paper" :backdrop-strength 20 :font "Courier Prime"
            :prose-font "/System/Library/Fonts/Supplemental/Baskerville.ttc")
