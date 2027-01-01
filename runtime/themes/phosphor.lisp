;;;; phosphor — the cursor has been awake since 1978
;;;;
;;;; An original theme. One phosphor, one colour: every value is the same green at a
;;;; different beam current, as on a P1 tube. With no hues to spend, tokens are told
;;;; apart by brightness and then by slant, so a keyword is bright, a type is italic
;;;; and a string is simply dimmer. An error is the hottest thing on the glass. Code
;;;; has no bold: to such a terminal bold meant more beam, and a second strike fills
;;;; the one-dot gaps in its letters.
;;;;
;;;;   (load-theme "phosphor")

(in-package :zemacs)

(let (;; The tube
      (glass  '(0.024 0.063 0.039))  ; #06100a
      (raised '(0.047 0.114 0.071))  ; #0c1d12
      (hit    '(0.106 0.290 0.169))  ; #1b4a2b
      ;; The beam, from idle to full
      (ember  '(0.169 0.420 0.239))  ; #2b6b3d
      (dim    '(0.220 0.573 0.329))  ; #389254
      (low    '(0.271 0.706 0.408))  ; #45b468
      (body   '(0.400 0.863 0.533))  ; #66dc88
      (bright '(0.588 0.969 0.690))  ; #96f7b0
      (hot    '(0.863 1.000 0.894))  ; #dcffe4
      )
  (apply #'set-background glass)
  (apply #'set-foreground body)

  ;; The 22 every theme sets.
  (set-face "default"             body)
  (set-face "keyword"             bright)
  (set-face "function"            hot)
  (set-face "type"                body :italic t)
  (set-face "string"              low)
  (set-face "number"              hot :italic t)
  (set-face "comment"             dim :italic t)
  (set-face "constant"            bright)
  (set-face "variable"            body)
  (set-face "operator"            low)
  (set-face "punctuation"         dim)
  (set-face "heading-1"           hot :bold t)
  (set-face "heading-2"           bright :bold t)
  (set-face "heading-3"           body :bold t)
  (set-face "bold"                hot :bold t)
  (set-face "italic"              bright :italic t)
  (set-face "link"                bright :italic t)
  (set-face "code"                low)
  (set-face "markup"              dim)
  (set-face "modeline"            hit)
  (set-face "modeline-inactive"   raised)
  (set-face "modeline-text"       bright :bold t)

  ;; The twelve a theme may leave out.
  (set-face "region"              hit)
  (set-face "cursor"              bright)
  (set-face "current-line"        raised)
  (set-face "line-number"         ember)
  (set-face "line-number-current" bright)
  (set-face "divider"             ember)
  (set-face "error"               hot :bold t)
  (set-face "warning"             bright :italic t)
  (set-face "match"               hit)
  (set-face "popup"               raised)
  (set-face "popup-border"        dim)
  (set-face "accent"              bright))

;;; A terminal at three in the morning. It answers back, so it gets switched
;;; off: the picture falls to a line, then a dot, and the dot comes on again.
(theme-art (:ms 110 :colors (("ABCDEFGHIJKLMNOPQRSTUVWXYZ=*" "function") ("abcdefghijklmnopqrstuvwxyz>?" "string")
                             ("#" "cursor") ("@" "error") ("|'`,_-/\\[]:" "comment")))
  (let ((set (art-still (lambda (c f) (declare (ignore f))
                (art-sprite c 6 0 '(",------------------------------------------."
                                    "|                                          |"
                                    "|                                          |"
                                    "|                                          |"
                                    "|                                          |"
                                    "|                                          |"
                                    "`-----------------.____.-----------[ ]-----'"
                                    "           _______/____\\_______"))
                (art-put c 49 0 #\,)
                (art-put c 24 6 #\,) (art-put c 29 6 #\,))))
        ;; row, first frame, whether it is typed or answered, words
        (talk '((1 8 nil "READY") (2 14 t "> are you awake") (3 34 nil "ALWAYS")
                (4 42 t "> then go to sleep") (5 68 nil "YOU FIRST"))))
    (art-frames 96
      (lambda (c f)
        (replace c set)
        (cond ((< f 8)                  ; warming up, a dot into a line
               (let ((w (elt '(0 1 1 3 9 21 33 40) f)))
                 (art-text c (- 28 (floor w 2)) 3 (make-string w :initial-element (if (< w 4) #\* #\=)))))
              ((< f 82)
               (let ((x 9) (y 1))
                 (loop for (row at typed words) in talk
                       when (>= f at)
                         do (let ((n (if typed (min (length words) (- f at)) (length words))))
                              (art-text c 9 row (subseq words 0 n))
                              (setf x (+ 9 n) y row)
                              (when (and (= n (length words)) (< row 5)) (setf x 9 y (1+ row)))))
                 (when (< (mod f 8) 5) (art-put c x y #\#))))
              ((< f 90)
               (let ((w (elt '(40 40 28 14 5 1 1 1) (- f 82))))
                 (art-text c (- 28 (floor w 2)) 3 (make-string w :initial-element (if (< w 6) #\* #\=))))))
        (when (< f 82) (art-put c 42 6 #\@))))))

;;; A video terminal of 1978: one size of dot-matrix type for everything, seen on a
;;; tube, and nothing that moves but a blinking block. The glass is flat: a curved one
;;; has to draw every letter between two pixels, and code is read all day.
(theme-look :density "compact" :tab-bar "auto" :cursor-animation 0 :cursor-blink "blink"
            :motion "none" :current-line-style "edge" :scroll-bar "never"
            :screen-scanlines 30 :screen-glow 45 :screen-vignette 35 :ui-size 100 :font "VT323"
            :bold-code nil)
