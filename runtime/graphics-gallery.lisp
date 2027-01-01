;;;; What `M-x graphics-gallery' shows. Every example begins with a line of `;;;',
;;;; its title and a note, and is one form, exactly as it would be typed. It is read
;;;; from here each time (`g r' on the page), so change one and look.

;;; Bevels -- lit from above on the left, and pressed in
(block :dir :row :gap (points 10) :width (points 320)
  (block :background "control" :bevel :raised :pad (points 8)
         :tag (lambda () (message "pressed"))
    (text (run "Released" :family :mono)))
  (block :background "control" :bevel :sunken :pad (points 8)
    (text (run "Pressed" :family :mono)))
  (block :background "accent" :bevel :raised :pad (points 8)
    (text (run "Accept" :family :mono :face "on-accent"))))

;;; Dithering -- two colours and nothing between, in squares or in dots
(canvas :width (points 320) :units '(320 104)
  '(rect 4 4 152 40 :fill (linear 90 accent page :dither 2))
  '(rect 4 52 152 48 :fill (linear keyword accent page :dither 4))
  '(circle 212 52 48 :fill (radial text ("text 20%" 100)
                                   :at (34 30) :dither 2))
  '(rect 268 4 48 96 :fill (linear accent page :halftone 6)))

;;; Phosphor -- a light round words and blocks, and the rows of a tube
(canvas :width (points 320) :units '(320 104)
  '(rect 0 0 320 104 :fill "#04120a")
  (loop for words in '("READY." "LOAD \"ZEMACS\",8,1") for y in '(30 56)
        collect `(text ,words 16 ,y :family mono :size 17
                       :fill "#5dff9b" :glow (9 "#2bff7a / 75%")))
  '(rect 16 66 10 19 :fill "#5dff9b" :glow (12 "#2bff7a / 80%")
         :opacity (animate 0 (at 49 0) (at 50 1) 1 :ms 1100 :repeat t))
  (loop for y from 2 below 104 by 3
        collect `(rect 0 ,y 320 1 :fill "#000 / 40%"))
  '(rect 0 0 320 104
         :fill (radial ("#000 / 0%" 45) ("#000 / 55%" 100))))

;;; Shapes -- a box has a radius for every corner
(canvas :width (points 320) :units '(320 96)
  '(rect 4 8 80 80 :radius 16 :fill accent)
  '(rect 100 8 80 80 :radius (40 0 40 0) :fill string)
  '(circle 236 48 36 :fill keyword)
  '(ellipse 296 48 16 40 :fill number))

;;; Lines -- round and mitred joins, dashes, curves
(canvas :width (points 320) :units '(320 110)
  '(polyline (8 90) (40 20) (72 90) (104 20)
             :stroke accent :stroke-width 8 :join round :cap round)
  '(polyline (128 90) (150 20) (172 90) :stroke keyword :stroke-width 8)
  '(line 196 24 312 24 :stroke-width 3 :dash (10 6))
  '(line 196 44 312 44 :stroke-width 4 :dash (0 8) :cap round)
  '(polyline (196 84) (220 62) (246 88) (270 60) (296 78) :smooth t
             :stroke string :stroke-width 3))

;;; Paths -- what SVG calls path data, filled or drawn along
(canvas :width (points 320) :units '(320 100)
  '(path "M50 88 C10 60 6 34 26 24 C40 17 50 30 50 36
          C50 30 60 17 74 24 C94 34 90 60 50 88 Z"
         :fill (linear keyword accent))
  '(path "M124 82 L160 14 L196 82 Z M146 70 L174 70 L160 42 Z"
         :fill accent)
  '(path "M216 74 Q240 4 264 50 T312 26" :stroke string
         :stroke-width 4 :cap round :trim (0 80)))

;;; Gradients -- along a line, out from a point, round one, repeated
(canvas :width (points 320) :units '(320 84)
  '(rect 4 4 72 72 :radius 12 :fill (linear 135 accent keyword))
  '(rect 84 4 72 72 :radius 12
         :fill (radial "#fff" (accent 45) (keyword 100) :at (30 30)))
  '(circle 200 40 36 :fill (conic accent string number keyword accent))
  '(rect 244 4 72 72 :radius 12
         :fill (linear 45 (accent 0) (accent 6) ("accent 30%" 6)
                          ("accent 30%" 12) :spread repeat)))

;;; Shadows -- as many as you like, outside, inside, and hard
(canvas :width (points 320) :units '(320 104)
  '(rect 16 16 72 64 :radius 12 :fill control
         :shadow (0 10 24 "shade / 60%"))
  '(rect 120 16 72 64 :radius 12 :fill accent
         :shadow ((0 1 2 "shade / 50%")
                  (0 14 28 -6 "accent / 70%")
                  (0 1 0 "#fff / 45%" :inset t)))
  '(rect 224 16 72 64 :radius 4 :fill string :shadow (6 6 0 text)))

;;; Glow -- light round a shape, of any shape
(canvas :width (points 320) :units '(320 96)
  '(circle 52 48 18 :fill accent :glow (28 accent))
  '(path "M170 14 l-24 38 h18 l-8 30 l28 -42 h-18 z"
         :fill number :glow (18 number))
  '(rect 222 30 84 36 :radius 18 :fill "page / 0%"
         :stroke keyword :stroke-width 2 :glow (16 "keyword / 80%")))

;;; Glass -- what is behind it, blurred
(canvas :width (points 320) :units '(320 110)
  '(circle 70 40 34 :fill accent)
  '(circle 230 74 30 :fill keyword)
  '(rect 130 14 40 40 :radius 8 :fill string :rotate 20)
  '(rect 46 26 228 60 :radius 16 :fill "card / 45%"
         :backdrop ((blur 12) (saturate 1.6))
         :stroke "text / 18%" :side inside :shadow (0 8 24 "shade / 45%"))
  '(text "Frosted" 160 56 :size 18 :bold t :anchor middle :sits middle))

;;; Words -- in the editor's faces, filled, outlined, spaced and turned
(canvas :width (points 320) :units '(320 110)
  '(text "Gradient" 4 40 :size 38 :bold t
         :fill (linear 90 accent keyword number))
  '(text "Outline" 6 86 :size 34 :bold t :stroke accent
         :stroke-width 1.2 :fill "accent / 12%")
  '(text "SPACED" 178 30 :size 13 :spacing 6 :fill secondary)
  '(text "mono" 178 58 :size 18 :family mono :fill string)
  '(text "serif" 236 58 :size 20 :family prose :italic t :fill keyword)
  '(text "neon" 250 90 :size 26 :bold t :fill "#fff"
         :glow (14 accent) :rotate -8))

;;; Transforms -- moved, turned, stretched, skewed about any point
(canvas :width (points 320) :units '(320 100)
  (loop for i from 0 below 9
        collect `(rect 24 72 44 10 :radius 5 :fill "accent / 45%"
                       :rotate ,(* i 22.5) :origin (110 50)))
  '(rect 150 30 40 40 :radius 6 :fill keyword :scale (1.3 0.8))
  '(rect 216 30 40 40 :radius 6 :fill string :skew (-20 0))
  '(rect 272 30 34 34 :radius 6 :fill number :rotate 45))

;;; Blending -- two pictures as one
(canvas :width (points 320) :units '(320 104)
  '(rect 0 0 320 104 :radius 10 :fill "#101018")
  (loop for (mode x) in '((screen 0) (difference 110) (color-dodge 220))
        collect `(circle ,(+ x 42) 44 28 :fill "#e0315a")
        collect `(circle ,(+ x 64) 62 28 :fill "#2f9bff" :blend ,mode)))

;;; Clips and masks -- by a shape, or by how solid another drawing is
(canvas :width (points 320) :units '(320 100)
  '(group (rect 0 0 100 100 :fill (linear 135 accent keyword))
          (text "Aa" 50 50 :size 64 :bold t :fill "#fff"
                :anchor middle :sits middle)
          :clip (circle 50 50 44))
  '(rect 116 10 200 80 :fill (linear 90 keyword string)
         :mask (group (rect 116 10 200 80 :fill (linear 90 text "text / 0%"))
                      (circle 290 50 20))))

;;; Filters -- on a whole drawing
(canvas :width (points 320) :units '(320 84)
  (loop for filter in '((blur 0) (blur 4) (grayscale 1) (hue 120))
        for x from 0 by 80
        collect `(group (rect ,(+ x 8) 8 60 60 :radius 12
                              :fill (linear 135 accent keyword))
                        (circle ,(+ x 38) 38 14 :fill number)
                        :filter ,filter)))

;;; Motion -- keyframes, worked out in Rust and never in Lisp
(canvas :width (points 320) :units '(320 90)
  '(circle (animate 24 296 :ms 1800 :repeat t :direction alternate
                           :ease in-out)
           20 12 :fill accent)
  '(rect 12 44 34 34 :radius 8 :fill keyword
         :rotate (animate 0 360 :ms 3000 :repeat t :ease linear))
  '(circle 90 61 (animate 8 17 :ms 700 :repeat t :direction alternate)
           :fill string)
  '(arc 150 61 15 (animate 0 360 :ms 1100 :repeat t :ease linear) 250
        :stroke number :stroke-width 4 :cap round)
  '(rect 190 53 120 16 :radius 8
         :fill (linear 90 control
                          ("text 30%" (animate -20 120 :ms 1500 :repeat t))
                          control)))

;;; Under the pointer -- a way there and back, and a click
(canvas :width (points 320) :units '(320 90)
  '(rect 8 22 88 44 :radius 12 :fill accent
         :transition (260 (spring 260 16))
         :hover (:move (0 -8) :shadow (0 14 20 "accent / 60%")))
  '(rect 114 22 88 44 :radius 12 :fill keyword
         :transition (260 (spring 260 16)) :hover (:scale 1.12 :rotate -3))
  `(rect 220 22 88 44 :radius 12 :fill string :transition 200
         :hover (:glow (24 string) :fill (linear 90 string accent))
         :tag ,(lambda () (message "clicked"))))

;;; Styles -- a block of the page itself, with the words in it
(block :pad (points 18) :gap (points 6) :width (points 320)
  :radius 14 :background '(linear 150 "accent 34%" "keyword 16%")
  :border "text / 14%"
  :shadow '((0 2 4 "shade / 40%") (0 16 32 -8 "accent / 45%"))
  :transition 180 :hover '(:move (0 -3) :border "accent / 80%")
  (text (run "A card" :bold t :family :mono))
  (text (run "Its ground, its line and its shadows are a list, and the
pointer lifts it." :size 88 :family :mono)))

;;; Charts -- a loop that makes shapes
(let ((at (loop for x in '(12 19 15 28 24 37 33 46 41 58) for i from 0
                collect (list (+ 10 (* i 33)) (- 110 (* x 1.5))))))
  (canvas :width (points 320) :units '(320 120)
    (loop for y in '(20 50 80 110) collect `(line 0 ,y 320 ,y :stroke line))
    `(polygon (10 110) ,@at (307 110)
              :fill (linear "accent / 45%" "accent / 0%"))
    `(polyline ,@at :stroke accent :stroke-width 2.5 :join round
               :trim (0 (animate 0 100 :ms 900 :ease out)))
    (loop for (x y) in at
          collect `(circle ,x ,y 3.5 :fill page :stroke accent
                           :stroke-width 2 :hover (:scale 1.7)))))

;;; Shaders -- a program of your own for every pixel, on the graphics card
(canvas :width (points 320) :units '(320 110)
  '(rect 0 0 320 110 :radius 14 :fill (shader :source "
float4 paint(float2 at, thread const Env& e) {
    float2 p = at / 90.0;
    float n = fbm(p + 1.5 * fbm(p + e.time * 0.15));
    float3 c = mix(e.accent.rgb, e.keyword.rgb, smoothstep(0.3, 0.7, n));
    float near = e.pointer.x < 0 ? 0 : exp(-length(at - e.pointer) / 30);
    return float4(mix(e.page.rgb, c, 0.25 + n) + near * 0.4, 1);
}" :else (linear 90 accent keyword)))
  '(text "Shader" 160 55 :size 26 :bold t :anchor middle :sits middle
         :fill "#fff" :shadow (0 2 8 "#000 / 60%")))
