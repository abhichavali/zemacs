;;;; lisp-machine — (it balances (all the way (down)))
;;;;
;;;; An original theme, for the bitmapped Lisp workstations of the early eighties:
;;;; black dots on a paper-white tube. Those screens had two colours, so this has
;;;; black, a few greys and one accent, the blue that marks what you would click on.
;;;; Mode lines are inverse video. Keywords are bold, types and comments slant.
;;;;
;;;;   (load-theme "lisp-machine")

(in-package :zemacs)

(let (;; Paper-white
      (paper '(0.973 0.973 0.957))  ; #f8f8f4
      (shade '(0.922 0.922 0.898))  ; #ebebe5
      (panel '(0.945 0.945 0.925))  ; #f1f1ec
      (mark  '(0.839 0.859 0.910))  ; #d6dbe8
      ;; Ink
      (black '(0.063 0.063 0.063))  ; #101010
      (soft  '(0.239 0.239 0.251))  ; #3d3d40
      (grey  '(0.400 0.400 0.420))  ; #66666b
      (light '(0.549 0.549 0.565))  ; #8c8c90
      (rule  '(0.706 0.706 0.698))  ; #b4b4b2
      ;; The one accent
      (mouse '(0.122 0.310 0.722))  ; #1f4fb8
      )
  (apply #'set-background paper)
  (apply #'set-foreground black)

  ;; The 22 every theme sets.
  (set-face "default"             black)
  (set-face "keyword"             black :bold t)
  (set-face "function"            mouse :bold t)
  (set-face "type"                soft :italic t)
  (set-face "string"              grey)
  (set-face "number"              mouse)
  (set-face "comment"             light :italic t)
  (set-face "constant"            soft :bold t)
  (set-face "variable"            black)
  (set-face "operator"            soft)
  (set-face "punctuation"         grey)
  (set-face "heading-1"           black :bold t)
  (set-face "heading-2"           mouse :bold t)
  (set-face "heading-3"           grey :bold t)
  (set-face "bold"                black :bold t)
  (set-face "italic"              black :italic t)
  (set-face "link"                mouse :italic t)
  (set-face "code"                soft)
  (set-face "markup"              light)
  (set-face "modeline"            black)
  (set-face "modeline-inactive"   soft)
  (set-face "modeline-text"       paper :bold t)

  ;; The twelve a theme may leave out.
  (set-face "region"              mark)
  (set-face "cursor"              black)
  (set-face "current-line"        shade)
  (set-face "line-number"         light)
  (set-face "line-number-current" black)
  (set-face "divider"             rule)
  (set-face "error"               mouse :bold t)
  (set-face "warning"             soft :bold t)
  (set-face "match"               mark)
  (set-face "popup"               panel)
  (set-face "popup-border"        black)
  (set-face "accent"              mouse))

;;; Parentheses that balance themselves, on an actual balance. One closing
;;; paren too many turns up; the machine drops it and gets on with the job.
(theme-art (:ms 110 :colors (("()" "function") ("T=>;" "function") ("^" "accent") ("abcdefghijklmnopqrstuvwxyz" "string")
                             ("|_-'/\\[]" "default")))
  (let* ((n 96)
         ;; (frame side) of everything that lands on a pan
         (drops '((6 -1) (15 1) (25 -1) (34 1) (44 -1) (53 1) (63 1)))
         (tilts (let ((at 0.0) (v 0.0))   ; a spring towards whatever the pans say
                  (loop for f below n
                        for want = (- (loop for (d s) in drops when (>= f d) sum s) (if (>= f 74) 1 0))
                        do (setf v (* 0.62 (+ v (* 0.42 (- want at)))) at (+ at v))
                        collect at)))
         (set (art-still (lambda (c f) (declare (ignore f))
                (loop for y from 3 to 6 do (art-put c 28 y #\|))
                (art-text c 22 7 "_____/_\\_____")))))
    (art-frames n
      (lambda (c f)
        (replace c set)
        (let* ((tilt (nth f tilts))
               (count (lambda (side) (loop for (d s) in (butlast drops) count (and (= s side) (>= f d)))))
               (left (funcall count -1)) (right (funcall count 1)))
          (loop for dx from -17 to 17     ; the beam, to a third of a row
                do (multiple-value-bind (row third) (floor (+ 2.5 (* tilt 1.1 (/ dx 17.0))))
                     (art-put c (+ 28 dx) row (char "'-_" (min 2 (floor (* 3 third)))))))
          (art-text c 28 2 "^")
          (loop for side in '(-1 1) for held in (list left right)
                do (let ((x (+ 28 (* side 17))) (y (floor (+ 2.5 (* side tilt 1.1)))))
                     (art-sprite c (- x 4) (1+ y) '("   / \\" "  /   \\" " '-----'"))
                     (unless (> f 88)
                       (art-text c (- x (floor held 2)) (+ y 2)
                                 (make-string held :initial-element (if (= side 1) #\) #\())))))
          (loop for (d s) in drops        ; what is still in the air
                do (when (< (- d 5) f d) (art-put c (+ 28 (* s 17)) (- f (- d 4)) (if (= s 1) #\) #\())))
          (when (<= 63 f 73)              ; the one nobody opened
            (art-text c 45 (+ 1 (floor (+ 2.5 (* tilt 1.1)))) ")"))
          (when (<= 74 f 80) (art-put c (+ 47 (- f 74)) (+ 4 (floor (- f 74) 2)) #\)))
          (when (<= 66 f 84) (art-text c 18 0 "; one too many"))
          (when (<= 85 f 94) (art-text c 25 0 "=> T")))))))

;;; A bitmapped workstation: windows with two-point frames and solid shadows, raised
;;; mode lines, a scroll bar that is always there.
(theme-look :border-width 2 :border-style "bevel" :backdrop "dither" :backdrop-strength 40
            :shadow-strength 100 :shadow-style "hard" :density "compact"
            :pane-gap 4 :tab-style "folder" :modeline-style "bevel" :cursor-animation 0
            :cursor-blink "blink" :motion "none" :current-line-style "outline"
            :scroll-bar "always" :ui-size 100 :font "Departure Mono"
            :dashboard-style "card")
