;;;; aurora — a fox swept the snow and lit the sky
;;;;
;;;; An original theme: polar night, with the green and violet of the lights and the
;;;; orange of one animal. The Finnish word for them is `revontulet', fox fires, from
;;;; the story that a fox running over the fells brushes sparks into the sky.
;;;;
;;;;   (load-theme "aurora")

(in-package :zemacs)

(let (;; Polar night
      (midnight '(0.035 0.047 0.090))  ; #090c17
      (night    '(0.051 0.067 0.125))  ; #0d1120
      (dusk     '(0.090 0.114 0.200))  ; #171d33
      (drift    '(0.157 0.188 0.310))  ; #28304f
      (cloud    '(0.212 0.251 0.416))  ; #36406a
      ;; Snow light
      (shade    '(0.337 0.380 0.541))  ; #56618a
      (frost    '(0.498 0.545 0.690))  ; #7f8bb0
      (snow     '(0.859 0.886 0.945))  ; #dbe2f1
      ;; The lights
      (green    '(0.447 0.902 0.604))  ; #72e69a
      (teal     '(0.345 0.812 0.824))  ; #58cfd2
      (violet   '(0.694 0.592 0.988))  ; #b197fc
      (rose     '(0.941 0.561 0.784))  ; #f08fc8
      (ice      '(0.639 0.784 1.000))  ; #a3c8ff
      ;; The fox, and a window
      (fox      '(0.969 0.608 0.369))  ; #f79b5e
      (lamp     '(0.953 0.824 0.518))  ; #f3d284
      )
  (apply #'set-background night)
  (apply #'set-foreground snow)

  ;; The 22 every theme sets.
  (set-face "default"             snow)
  (set-face "keyword"             violet)
  (set-face "function"            green)
  (set-face "type"                ice)
  (set-face "string"              fox)
  (set-face "number"              rose)
  (set-face "comment"             frost :italic t)
  (set-face "constant"            lamp)
  (set-face "variable"            snow)
  (set-face "operator"            teal)
  (set-face "punctuation"         frost)
  (set-face "heading-1"           green :bold t)
  (set-face "heading-2"           violet :bold t)
  (set-face "heading-3"           teal :bold t)
  (set-face "bold"                snow :bold t)
  (set-face "italic"              ice :italic t)
  (set-face "link"                teal)
  (set-face "code"                lamp)
  (set-face "markup"              frost)
  (set-face "modeline"            drift)
  (set-face "modeline-inactive"   midnight)
  (set-face "modeline-text"       snow :bold t)

  ;; The twelve a theme may leave out.
  (set-face "region"              drift)
  (set-face "cursor"              green)
  (set-face "current-line"        dusk)
  (set-face "line-number"         shade)
  (set-face "line-number-current" green)
  (set-face "divider"             drift)
  (set-face "error"               rose :bold t)
  (set-face "warning"             lamp)
  (set-face "match"               cloud)
  (set-face "popup"               dusk)
  (set-face "popup-border"        shade)
  (set-face "accent"              green))

;;; The fox runs over the fells, its tail sweeps up sparks, and wherever it has
;;; been the curtains come up behind it.
(theme-art (:ms 130 :colors (("|" "function") (":" "operator") ("'" "keyword") ("/\\_()o>-" "string") ("*+" "constant")
                             ("." "comment") ("~" "default")))
  (let ((set (art-still (lambda (c f) (declare (ignore f))
               (art-text c 0 7 "~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~"))))
        (rays (loop for x below 56 collect (+ 2.6 (* 2 (art-rand x))))))   ; how tall each column can get
    (art-frames 60
      (lambda (c f)
        (replace c set)
        (art-stars c f 60 12 ". . ." :bottom 5 :seed 3)
        (let ((fox (- (floor (* f 1.5)) 14)) (turn (* +art-turn+ (/ f 60.0))))
          (loop for x from 0 for ray in rays
                do (let* ((age (mod (- f (/ (+ x 14) 1.5)) 60))   ; frames since the fox went by
                          (glow (min (/ age 8.0) (- 1.1 (/ age 50.0)))))
                     (when (> glow 0.1)
                       (let ((foot (floor (+ 3.4 (* 1.4 (sin (+ (* x 0.17) turn))))))
                             (tall (* glow (+ ray (* 1.3 (sin (- (* x 0.31) turn turn)))))))
                         (loop for i from 0 below tall for y from foot downto 0
                               do (setf (char c (+ x (* 57 y)))
                                        (cond ((< i (* 0.6 tall)) #\|) ((< i (* 0.85 tall)) #\:) (t #\'))))))))
          (art-sprite c fox 4
                      (if (< (mod f 6) 3)
                          '(" _        /\\_" "( `-.____/ o'>" " `--.      _)" "    //~~~\\\\")
                          '(" _        /\\_" "( `-.____/ o'>" " `--.      _)" "    \\\\~~~//")))
          (dotimes (i 5)
            (let ((k (mod (+ f (* 3 i)) 12)))
              (art-put c (- fox k (* 2 (art-rand i))) (- 6 (floor k 3)) (if (evenp i) #\* #\+)))))))))
