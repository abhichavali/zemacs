;;;; amber — payroll runs at midnight, do not touch
;;;;
;;;; An original theme, and the other half of `phosphor': the same idea on the amber
;;;; tube of an office machine. One orange at several strengths. Brightness and slant
;;;; do what hue cannot, and here it is the *function* that is lit, because a machine
;;;; room cares which routine is running.
;;;;
;;;;   (load-theme "amber")

(in-package :zemacs)

(let (;; The cabinet
      (soot    '(0.082 0.047 0.016))  ; #150c04
      (raised  '(0.141 0.082 0.024))  ; #241506
      (lit     '(0.227 0.133 0.035))  ; #3a2209
      (hit     '(0.333 0.200 0.051))  ; #55330d
      ;; The filament, from standby to full
      (standby '(0.478 0.290 0.071))  ; #7a4a12
      (dim     '(0.659 0.416 0.110))  ; #a86a1c
      (low     '(0.812 0.541 0.165))  ; #cf8a2a
      (body    '(1.000 0.710 0.290))  ; #ffb54a
      (bright  '(1.000 0.816 0.514))  ; #ffd083
      (hot     '(1.000 0.941 0.824))  ; #fff0d2
      )
  (apply #'set-background soot)
  (apply #'set-foreground body)

  ;; The 22 every theme sets.
  (set-face "default"             body)
  (set-face "keyword"             hot)
  (set-face "function"            bright)
  (set-face "type"                low :italic t)
  (set-face "string"              bright :italic t)
  (set-face "number"              hot)
  (set-face "comment"             dim)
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
  (set-face "region"              lit)
  (set-face "cursor"              hot)
  (set-face "current-line"        raised)
  (set-face "line-number"         standby)
  (set-face "line-number-current" bright)
  (set-face "divider"             standby)
  (set-face "error"               hot :bold t)
  (set-face "warning"             bright :bold t)
  (set-face "match"               hit)
  (set-face "popup"               raised)
  (set-face "popup-border"        dim)
  (set-face "accent"              bright))

;;; Two reels and a tape. The job counts itself through from left to right,
;;; says it is done, and winds itself back for tomorrow.
(theme-art (:ms 120 :colors (("#=" "string") ("o" "comment") ("%" "operator") ("0123456789" "number")
                             ("ABCDEFGHIJKLMNOPQRSTUVWXYZ" "function") ("*" "cursor")))
  (let* ((rim '("     .-----.     "
                "  .-'       '-.  "
                " /             \\ "
                "|               |"
                " \\             / "
                "  '-.       .-'  "
                "     '-----'     "))
         ;; the tape left on a reel, from none to all of it
         (disc '(("" "" "      ###" "      ###" "      ###")
                 ("" "" "    #######" "    #######" "    #######")
                 ("" "      #####" "   #########" "   #########" "   #########" "      #####")
                 ("" "     #######" "  ###########" " #############" "  ###########" "     #######")))
         (set (art-still (lambda (c f) (declare (ignore f))
                (art-sprite c 0 0 rim) (art-sprite c 39 0 rim)
                (art-sprite c 20 0 '(".--------------."
                                     "|              |"
                                     "|              |"
                                     "|              |"
                                     "'--------------'"
                                     "     .----."
                                     "     |    |"))
                (art-text c 0 7 "________________________________________________________")))))
    (flet ((reel (c x amount turn)
             (art-sprite c x 0 (nth (max 0 (min 3 (floor (* 4 amount)))) disc))
             (art-put c (+ x 8) 3 #\o)
             (dotimes (i 3)             ; three windows in the hub, going round
               (let ((a (* +art-turn+ (+ turn (/ i 3.0)))))
                 (art-put c (+ x 8.5 (* 3.2 (cos a))) (+ 3.5 (* 1.4 (sin a))) #\o)))))
      (art-frames 80
        (lambda (c f)
          (replace c set)
          (let ((p (cond ((< f 48) (/ f 48.0)) ((< f 58) 1.0) ((< f 76) (- 1 (/ (- f 58) 18.0))) (t 0.0))))
            (reel c 0 (- 1 p) (* 3 p))
            (reel c 39 p (* 3 p))
            (dotimes (i 32)             ; the tape itself, with its marks running by
              (let ((x (+ 12 i)))
                (unless (< 24 x 31) (art-put c x 6 (if (< (mod (- i (floor (* 96 p))) 4) 2) #\% #\=)))))
            (art-text c 26 6 (if (< 0 p 1) "<==>" "<  >"))
            (art-text c 22 1 (cond ((< f 48) "PAYROLL") ((< f 58) "ALL PAID") ((< f 76) "REWIND") (t "PAYROLL")))
            (art-text c 30 2 (format nil "~4,'0d" (floor (* 4096 p))))
            (dotimes (i 6)
              (when (> (art-rand (+ i (* 7 (if (< 0 p 1) (floor f 3) 0)))) 0.5)
                (art-put c (+ 22 (* 2 i)) 3 #\*)))))))))

;;; The office machine down the hall from it: ruled fields, an underline for a
;;; cursor, a form to be filled in before midnight.
(theme-look :density "compact" :page-margin 16 :tab-style "box"
            :cursor-style "underline" :cursor-animation 0 :cursor-blink "blink"
            :motion "none" :current-line-style "underline" :indent-guides "dots"
            :scroll-bar "never" :screen-scanlines 25 :screen-glow 40 :screen-vignette 30
            :ui-size 100
            :font "VT323" :bold-code nil)
