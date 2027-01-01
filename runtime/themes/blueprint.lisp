;;;; blueprint — measure twice, launch once
;;;;
;;;; An original theme. The ground is drafting blue, and almost everything on it is a
;;;; white or pale blue line. The two pencils on the desk are kept for the things a
;;;; drawing marks up: yellow for strings, red for numbers and for whatever is wrong.
;;;;
;;;;   (load-theme "blueprint")

(in-package :zemacs)

(let (;; The sheet
      (sheet  '(0.071 0.208 0.376))  ; #123560
      (margin '(0.059 0.173 0.314))  ; #0f2c50
      (fold   '(0.106 0.267 0.471))  ; #1b4478
      (wash   '(0.157 0.349 0.561))  ; #28598f
      (stamp  '(0.208 0.380 0.561))  ; #35618f
      ;; Ink
      (ruled  '(0.427 0.608 0.796))  ; #6d9bcb
      (faded  '(0.561 0.706 0.863))  ; #8fb4dc
      (line   '(0.918 0.953 1.000))  ; #eaf3ff
      (white  '(1.000 1.000 1.000))  ; #ffffff
      (sky    '(0.620 0.796 1.000))  ; #9ecbff
      (cyan   '(0.435 0.890 0.949))  ; #6fe3f2
      ;; Pencils
      (yellow '(0.965 0.878 0.553))  ; #f6e08d
      (orange '(1.000 0.757 0.514))  ; #ffc183
      (red    '(1.000 0.655 0.612))  ; #ffa79c
      )
  (apply #'set-background sheet)
  (apply #'set-foreground line)

  ;; The 22 every theme sets.
  (set-face "default"             line)
  (set-face "keyword"             sky :bold t)
  (set-face "function"            white :bold t)
  (set-face "type"                cyan :italic t)
  (set-face "string"              yellow)
  (set-face "number"              red)
  (set-face "comment"             faded :italic t)
  (set-face "constant"            orange)
  (set-face "variable"            line)
  (set-face "operator"            cyan)
  (set-face "punctuation"         faded)
  (set-face "heading-1"           white :bold t)
  (set-face "heading-2"           cyan :bold t)
  (set-face "heading-3"           sky :bold t)
  (set-face "bold"                white :bold t)
  (set-face "italic"              sky :italic t)
  (set-face "link"                cyan)
  (set-face "code"                yellow)
  (set-face "markup"              faded)
  (set-face "modeline"            stamp)
  (set-face "modeline-inactive"   margin)
  (set-face "modeline-text"       white :bold t)

  ;; The twelve a theme may leave out.
  (set-face "region"              wash)
  (set-face "cursor"              yellow)
  (set-face "current-line"        fold)
  (set-face "line-number"         ruled)
  (set-face "line-number-current" yellow)
  (set-face "divider"             ruled)
  (set-face "error"               red :bold t)
  (set-face "warning"             orange)
  (set-face "match"               stamp)
  (set-face "popup"               margin)
  (set-face "popup-border"        ruled)
  (set-face "accent"              cyan))

;;; A pencil draws a rocket, round the outline and then the details, and puts
;;; the measurement under it. The rocket leaves, and the measurement is corrected.
(theme-art (:ms 100 :colors (("|\\/_`'.-" "function") ("()" "type") (":" "comment") ("@v" "warning") ("<>~=" "error")
                             ("*%" "string") ("0123456789mFIGT+GO!gone" "type")))
  (let* ((ship '("  |\\"
                 " _| \\______________________________"
                 "|_   :      :       :       ( )    `-._"
                 "|_  _:______:_______:_______( )____.--'"
                 "  | /"
                 "  |/"))
         (corner "+   +   +   +   +   +   +   +   +   +   +   +   +   +")
         (block '(".--------." "| FIG  1 |"))
         (strokes nil) (ink nil))
    ;; The order a hand would draw it: top edge out, bottom edge back, details.
    (flet ((stroke (pred rows from to)
             (loop with step = (if (< from to) 1 -1)
                   for x = from then (+ x step) until (= x to)
                   do (dolist (y rows)
                        (let ((ch (and (< x (length (nth y ship))) (char (nth y ship) x))))
                          (when (and ch (char/= ch #\Space) (funcall pred ch))
                            (push (list (+ x 6) (1+ y) ch) strokes)))))))
      (stroke (lambda (ch) (not (find ch ":()"))) '(0 1 2) 0 39)
      (stroke (lambda (ch) (not (find ch ":()"))) '(3 4 5) 38 -1)
      (stroke (lambda (ch) (find ch ":()")) '(2 3) 0 39)
      (loop for ch across "|------------- 42 m --------------|" for x from 8
            do (push (list x 7 ch) strokes)))
    (setf strokes (nreverse strokes))
    (setf ink (art-still (lambda (c f) (declare (ignore f)) (art-text c 1 0 corner) (art-sprite c 46 6 block))))
    (let ((n (length strokes)) (done 0) (sheet (copy-seq ink)) (x 0) (y 0))
      (art-frames 96
        (lambda (c f)
          (cond ((< f 56)               ; drawing
                 (loop while (< done (floor (* n (+ f 1)) 56))
                       do (destructuring-bind (px py ch) (nth done strokes)
                            (setf x px y py)
                            (art-put ink px py ch))
                          (incf done))
                 (replace c ink)
                 (art-sprite c x (- y 2) '("  @@" " @@" "v")))
                (t
                 (replace c sheet)
                 (let* ((k (- f 66)) (go (if (< k 0) 0 (floor (* k k) 9))))
                   (when (< f 93)
                     (art-text c 8 7 (if (< f 84) "|------------- 42 m --------------|"
                                         "|------------- gone --------------|")))
                   (art-sprite c (+ 6 go) 1 ship)
                   (art-sprite c 48 7 (list (cond ((< f 59) "T-3   ") ((< f 62) "T-2   ") ((< f 65) "T-1   ") ((< f 90) "GO!   ") (t "FIG  1"))))
                   (when (> f 62)
                     (let ((flame (if (evenp f) '("<~=*" "~<=~") '("~<~=" "<=~*"))))
                       (art-sprite c (+ 2 go) 3 flame)))
                   (when (> k 0)
                     (dotimes (i 14)
                       (let ((px (* 3.4 i)))
                         (when (and (< px go) (< (art-rand i) (- 1.5 (/ k 18.0))))
                           (art-put c (+ 2 px) (+ 3 (* 2 (art-rand i 4))) (if (< (art-rand i 2) 0.5) #\% #\*))))))))))))))

;;; A sheet on the drawing board: squared paper, thin outlines round everything,
;;; wide lettering, nothing filled in.
(theme-look :density "compact" :page-margin 16 :tab-style "box" :cursor-style "outline"
            :cursor-animation 40 :motion "quick" :current-line-style "outline"
            :backdrop "grid" :backdrop-strength 35 :font "Space Mono")
