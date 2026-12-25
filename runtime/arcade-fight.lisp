;;;; arcade-fight.lisp — the rules of the fight on the arcade theme's dashboard
;;;;
;;;; Ox against Wren with somebody at the controls: who can do what to whom, how
;;;; a round is won, and what the machine does with the fighter you left it.
;;;; Nothing here draws. `themes/arcade.lisp' does that, from the fight each turn
;;;; leaves behind, and loads this file when the first coin goes in.
;;;;
;;;; A turn is a thirtieth of a second. A distance is a column of the hand-drawn
;;;; figures, counted from the middle of the roof, which reaches sixteen either
;;;; way. Ox is always on the left: neither gets past the other, so nobody has to
;;;; turn round. A height is a share of the highest jump.
;;;;
;;;; What beats what is the old arrangement, because everybody's hands know it. A
;;;; high blow goes over somebody ducking, a low one under somebody jumping, and a
;;;; block stops either if it is held at the right height: ducking for a low one,
;;;; standing for one that comes out of the air.

(in-package :zemacs)

(defvar *arcade-skill* 0.5
  "How well the machine plays the fighter you did not pick on the `arcade'
dashboard, from 0 to 1. It sees what you do this much sooner, and is wrong about
it this much less often. It never sees a key: only what is on the screen.")

(defvar *arcade-keys*
  '((:left "h" "<left>") (:right "l" "<right>") (:up "k" "<up>") (:down "j" "<down>")
    (:punch "a") (:kick "s") (:special "d") (:block "f" "SPC"))
  "What the keys do in the `arcade' dashboard's game: (WHAT KEY ...), a key spelled
as `define-key' spells it. The first of each is the one shown on the screen.")

(defparameter *arcade-moves*
  ;; The poses and how many turns each is held. FROM and TO are the turns it can
  ;; land in, REACH how far apart the two may be, COST what it takes off a hundred,
  ;; AT where it goes, STUN how many turns the other can do nothing for and PUSH
  ;; how far back that sends them. A blow that leaves more STUN than it has turns
  ;; left is the start of a combination, and PUSH is what ends one.
  '((:ox
     (:punch   :poses ((:dip 3) (:hurl 4) (:dip 4)) :from 3 :to 5 :reach 15 :cost 7
               :at :mid :stun 9 :push 3.0)
     (:kick    :poses ((:load 8) (:swing 4) (:over 8)) :from 8 :to 10 :reach 17 :cost 16
               :at :high :stun 14 :push 6.0 :step 0.3)
     (:low     :poses ((:run 5) (:ram 6) (:paw 8)) :from 5 :to 10 :reach 14 :cost 10
               :at :low :stun 11 :push 4.5 :step 0.8)
     (:special :poses ((:lift 13) (:hurl 11)) :ball 13)
     (:air     :poses ((:ram 1)) :from 2 :to 99 :reach 14 :cost 10 :at :over :stun 13 :push 3.0))
    (:wren
     (:punch   :poses ((:cock 2) (:jab 3) (:cock 3)) :from 2 :to 3 :reach 14 :cost 3
               :at :high :stun 8 :push 1.5 :then :cross)
     (:cross   :poses ((:cock 2) (:cross 4) (:cock 4)) :from 2 :to 4 :reach 16 :cost 5
               :at :high :stun 10 :push 4.0)
     (:kick    :poses ((:chamber 5) (:kick 4) (:chamber 5)) :from 5 :to 7 :reach 16 :cost 6
               :at :mid :stun 11 :push 4.5)
     (:low     :poses ((:chamber 4) (:low 4) (:chamber 5)) :from 4 :to 6 :reach 16 :cost 5
               :at :low :stun 10 :push 3.0)
     (:special :poses ((:gather 5) (:rise 15) (:duck 8)) :from 5 :to 12 :reach 13 :cost 13
               :at :mid :stun 14 :push 5.0 :fells t :step 0.4 :leap (5 20) :safe (2 9))
     (:air     :poses ((:fly-kick 1)) :from 2 :to 99 :reach 13 :cost 6 :at :over :stun 10 :push 3.5)))
  "What each of the two can do. `:ball' is the turn Ox lets go of one.")

(defparameter *arcade-ball* '(:reach 4 :cost 9 :at :ball :stun 13 :push 4.0)
  "What the ball does to whoever is still in front of it.")

(defstruct (%fighter (:conc-name %f-) (:constructor %make-fighter) (:copier nil) (:predicate nil))
  who (face 1) (x 0.0) (y 0.0) (health 100) (lately 100.0) (wins 0)
  ;; What it is doing, for how many turns now, and how many it is stuck with it.
  (doing :stand) (turn 0) (stun 0)
  move (hit nil) (low nil)              ; the row of `*arcade-moves*' it is in
  (serial 0)                            ; counts the things a mind could answer
  (speed 0.0) (fall 0.0) (slide 0.0)    ; along in a jump, down in a fall, still to be pushed
  (safe 0) want (patience 0) (beat 0)
  mind)

(defstruct (%mind (:conc-name %m-) (:constructor %make-mind) (:copier nil) (:predicate nil))
  (skill 0.5) plan (until 0) past (rolled -1) answer (answer-until 0) (chained -1)
  (guarding nil) habit (run 0))         ; the last thing done to it, and how often in a row

(defstruct (%fight (:conc-name %g-) (:constructor %make-fight) (:copier nil) (:predicate nil))
  ox wren (you :ox) (phase :choose) (turn 0) (round 1) (clock 60)
  (freeze 0) (shake 0) (loud 0.0) ball marks winner
  (dice (make-random-state t)))

;;; ---------------------------------------------------------------------------
;;; What somebody can do

(defun %fight-chance (g p) (< (random 1.0 (%g-dice g)) p))

(defun %fight-other (g f) (if (eq f (%g-ox g)) (%g-wren g) (%g-ox g)))

(defun %fight-gap (g) (- (%f-x (%g-wren g)) (%f-x (%g-ox g))))

(defun %fight-mark (g kind x y &optional (size 1))
  "Something for the picture to show at X, Y: a `:spark' or some `:dust'."
  (push (list 0 kind x y size) (%g-marks g)))

(defun %fight-go (f doing &optional (stun 0))
  (setf (%f-doing f) doing (%f-turn f) 0 (%f-stun f) stun (%f-move f) nil))

(defun %fight-row (f name)
  (assoc name (rest (assoc (%f-who f) *arcade-moves*))))

(defun %fight-says (f key) (getf (rest (%f-move f)) key))

(defun %fight-begin (f name &optional (doing :move))
  (%fight-go f doing)
  (incf (%f-serial f))
  (setf (%f-move f) (%fight-row f name) (%f-hit f) nil (%f-want f) nil))

(defun %fight-length (row) (loop for (nil turns) in (getf (rest row) :poses) sum turns))

(defun %fight-free-p (f) (member (%f-doing f) '(:stand :walk :duck :block)))

(defun %fight-act (g f in)
  "F's turn, doing as much of what IN asks for as it is in a position to."
  (flet ((asks (what) (member what in)))
    (incf (%f-beat f))
    (when (plusp (%f-safe f)) (decf (%f-safe f)))
    ;; A blow asked for a moment too early still comes: nobody's fingers count
    ;; thirtieths of a second.
    (let ((blow (find-if #'asks '(:special :kick :punch))))
      (cond (blow (setf (%f-want f) (if (and (asks :down) (not (eq blow :special))) :low blow)
                        (%f-patience f) 6))
            ((plusp (%f-patience f)) (decf (%f-patience f)))
            (t (setf (%f-want f) nil))))
    (when (%fight-free-p f)
      (let ((was (%f-doing f))
            (doing (cond ((and (%f-want f) (or (not (eq (%f-want f) :special)) (eq (%f-who f) :wren)
                                               (null (%g-ball g))))
                          :move)
                         ((asks :block) :block)
                         ((asks :up) :air)
                         ((asks :down) :duck)
                         ((or (asks :forward) (asks :back)) :walk)
                         (t :stand))))
        (setf (%f-low f) (and (asks :down) (member doing '(:duck :block)) t))
        (case doing
          (:move (%fight-begin f (%f-want f)))
          (:air (%fight-go f :air)
                (incf (%f-serial f))
                (setf (%f-speed f) (* (%f-face f)
                                      (cond ((asks :forward) 0.95) ((asks :back) -0.8) (t 0.0)))))
          (t (unless (eq was doing) (%fight-go f doing))
             (when (eq doing :walk)
               (incf (%f-x f) (* (%f-face f)
                                 (if (asks :forward) 1.0 -0.8)
                                 (if (eq (%f-who f) :ox) 0.65 0.7))))))))
    (when (and (eq (%f-doing f) :blocked) (asks :block))
      (setf (%f-low f) (and (asks :down) t)))
    (incf (%f-turn f))
    (let ((turn (%f-turn f)))
      (case (%f-doing f)
        (:move
         (let ((leap (%fight-says f :leap)) (safe (%fight-says f :safe)) (then (%fight-says f :then)))
           (when (and (%fight-says f :step) (< turn (or (%fight-says f :to) 0)))
             (incf (%f-x f) (* (%f-face f) (%fight-says f :step))))
           (when safe (when (= turn (first safe)) (setf (%f-safe f) (- (second safe) (first safe)))))
           (when leap
             (destructuring-bind (from to) leap
               (setf (%f-y f) (if (< from turn to) (sin (* 3.1416 (/ (- turn from) (float (- to from))))) 0.0))
               (when (= turn to) (%fight-mark g :dust (%f-x f) 0.0))))
           (when (eql turn (%fight-says f :ball))
             (setf (%g-ball g) (list (+ (%f-x f) 13.0) 0.95 f)))
           (cond ((and then (> turn (%fight-says f :to)) (eq (%f-want f) :punch)) (%fight-begin f then))
                 ((>= turn (%fight-length (%f-move f))) (setf (%f-y f) 0.0) (%fight-go f :stand)))))
        (:air
         (when (and (null (%f-move f)) (%f-want f) (> turn 3))
           (let ((so-far turn))
             (%fight-begin f :air :air)
             (setf (%f-turn f) so-far)))
         (let ((p (/ turn 19.0)))
           (incf (%f-x f) (%f-speed f))
           (setf (%f-y f) (* 4 p (- 1 p)))
           (when (>= turn 19)
             (setf (%f-y f) 0.0)
             (%fight-mark g :dust (%f-x f) 0.0)
             (%fight-go f :land (if (%f-hit f) 2 4)))))
        ((:hurt :blocked :land) (when (>= turn (%f-stun f)) (%fight-go f :stand)))
        (:fall
         (incf (%f-y f) (%f-fall f))
         (decf (%f-fall f) 0.035)
         (when (<= (%f-y f) 0.0)
           (setf (%f-y f) 0.0)
           (%fight-mark g :dust (%f-x f) 0.0)
           (%fight-go f :down 16)))
        (:down (when (>= turn 16) (%fight-go f :rise 8) (setf (%f-safe f) 14)))
        (:rise (when (>= turn 8) (%fight-go f :stand)))))
    (let ((slid (* 0.35 (%f-slide f))))
      (incf (%f-x f) slid)
      (decf (%f-slide f) slid))))

;;; ---------------------------------------------------------------------------
;;; What comes of it

(defun %fight-lands-p (g a d)
  "Whether what A is in the middle of reaches D this turn."
  (let ((from (%fight-says a :from)) (at (%fight-says a :at)))
    (and from (not (%f-hit a))
         (<= from (%f-turn a) (%fight-says a :to))
         (<= (%fight-gap g) (%fight-says a :reach))
         (%fight-open-p d at)
         (if (eq at :over) (< (%f-y a) 0.85)
             (or (%fight-says a :fells) (< (%f-y d) 0.6))))))

(defun %fight-open-p (d at)
  "Whether a blow that goes AT somewhere finds D there."
  (and (zerop (%f-safe d))
       (not (member (%f-doing d) '(:fall :down :rise :out :won :lost)))
       (case at
         (:high (not (or (eq (%f-doing d) :duck)
                         (and (%f-low d) (member (%f-doing d) '(:block :blocked)))
                         ;; Going in low is under it as well, but not coming up again.
                         (and (eq (first (%f-move d)) :low) (<= (%f-turn d) (%fight-says d :from))))))
         ((:low :ball) (< (%f-y d) 0.25))
         (t t))))

(defun %fight-strike (g a d blow)
  "BLOW, the plist of one, gets to D from A."
  (let* ((at (getf blow :at)) (cost (getf blow :cost)) (away (- (%f-face d)))
         (stopped (and (member (%f-doing d) '(:block :blocked))
                       (case at (:low (%f-low d)) (:over (not (%f-low d))) (t t))))
         (push (* (getf blow :push) (if stopped 1.2 1.0)))
         (height (+ (%f-y d) (case at (:high 0.8) (:over 0.85) (:mid 0.6) (t 0.25)))))
    (when stopped (setf cost (if (> cost 8) 2 0)))
    (setf (%f-health d) (max 0 (- (%f-health d) cost)))
    ;; There is a wall of sorts at the edge of the roof: with nowhere to send
    ;; them, it is the one who hit that is sent back.
    (if (>= (* away (%f-x d)) 15.0)
        (unless (eq at :ball) (decf (%f-slide a) (* away push)))
        (incf (%f-slide d) (* away push)))
    (cond (stopped
           (%fight-go d :blocked (floor (getf blow :stun) 1.4))
           (setf (%g-freeze g) 1)
           (%fight-mark g :spark (+ (%f-x d) (* 5 (%f-face d))) height 0))
          (t
           (let ((big (>= cost 11)))
             (cond ((or (getf blow :fells) (plusp (%f-y d)))
                    (%fight-go d :fall)
                    (setf (%f-fall d) 0.2)
                    (incf (%f-slide d) (* away 4)))
                   (t (%fight-go d :hurt (getf blow :stun))
                      (setf (%f-low d) (and (member at '(:low :mid :ball)) t))))
             (setf (%g-freeze g) (if big 4 2)
                   (%g-shake g) (if big 6 0)
                   (%g-loud g) (max (%g-loud g) (* 0.25 cost)))
             (%fight-mark g :spark (+ (%f-x d) (* 2 (%f-face d))) height (cond (big 4) ((> cost 7) 3) (t 2))))))
    (incf (%f-serial d))))

(defun %fight-apart (g)
  "Keep the two on the roof, and out of each other."
  (let* ((ox (%g-ox g)) (wren (%g-wren g)) (over (- 10.0 (%fight-gap g))))
    (flet ((on-the-roof (f) (setf (%f-x f) (max -16.0 (min 16.0 (%f-x f))))))
      (on-the-roof ox)
      (on-the-roof wren)
      (when (plusp (setf over (- 10.0 (%fight-gap g))))
        (decf (%f-x ox) (/ over 2))
        (incf (%f-x wren) (/ over 2))
        (on-the-roof ox)
        (on-the-roof wren)
        ;; Whichever of them had its back to the edge did not move.
        (when (plusp (setf over (- 10.0 (%fight-gap g))))
          (if (> (%f-x wren) 15.9) (decf (%f-x ox) over) (incf (%f-x wren) over)))))))

(defun %fight-roll-ball (g)
  (when (%g-ball g)
    (destructuring-bind (x speed owner) (%g-ball g)
      (let ((d (%fight-other g owner)))
        (incf x speed)
        (cond ((and (<= (abs (- (%f-x d) x)) (getf *arcade-ball* :reach)) (%fight-open-p d :ball))
               (setf (%g-ball g) nil)
               (%fight-strike g owner d *arcade-ball*))
              ((> x 24.0) (setf (%g-ball g) nil))
              (t (setf (%g-ball g) (list x speed owner))))))))

(defun %fight-clash (g)
  "Both blows are looked at before either counts, so two at once are two hits."
  (let* ((ox (%g-ox g)) (wren (%g-wren g))
         (from-ox (and (%fight-lands-p g ox wren) (rest (%f-move ox))))
         (from-wren (and (%fight-lands-p g wren ox) (rest (%f-move wren)))))
    (when from-ox (setf (%f-hit ox) t))
    (when from-wren (setf (%f-hit wren) t))
    (when from-ox (%fight-strike g ox wren from-ox))
    (when from-wren (%fight-strike g wren ox from-wren))))

;;; ---------------------------------------------------------------------------
;;; The machine
;;;
;;; It is fair in the one way that matters: it goes by what was on the screen a
;;; few turns ago (`lag'), as you do. A quick punch is over before it can have
;;; seen it, and a slow one is not. What it sees it answers rightly some of the
;;; time, decided once for each thing it sees, and more of the time when it is the
;;; same thing again: one trick wins a round and not a match. The rest of the time
;;; it has plans, one after another, drawn by lot for how far away you are.

(defun %fight-threat (g f)
  "What F is up to, as the other would see it: (WHICH . WHAT), or NIL."
  (cond ((and (%g-ball g) (eq (third (%g-ball g)) f)) (cons (- (%f-serial f)) :ball))
        ((eq (%f-doing f) :air) (cons (%f-serial f) :over))
        ((%f-move f)
         (cond ((%fight-says f :ball) (if (< (%f-turn f) (%fight-says f :ball)) (cons (%f-serial f) :lift) nil))
               ((> (%f-turn f) (%fight-says f :to)) (cons (- (%f-serial f)) :spent))
               (t (cons (%f-serial f) (%fight-says f :at)))))
        (t nil)))

(defun %fight-draw-lots (g options)
  "One of OPTIONS, a list of (WEIGHT . THING)."
  (let ((n (random (float (reduce #'+ options :key #'first)) (%g-dice g))))
    (loop for (weight . thing) in options
          do (when (< (decf n weight) 0) (return thing))
          finally (return (rest (first options))))))

(defun %fight-plan (g me)
  "What to try next, and for how many turns: (TURNS WHAT ...)."
  (let* ((gap (%fight-gap g)) (ox (eq (%f-who me) :ox)) (mind (%f-mind me)) (skill (%m-skill mind))
         (slack (* 1.6 (- 1.0 skill)))
         ;; Expecting it again, and ready for that one instead of any of them.
         (wary (if (> (%m-run mind) 1) (* 2.5 skill (min 4 (%m-run mind))) 0.0))
         (guard (case (%m-habit mind)
                  (:low (if (%fight-chance g 0.5) '(:block :down) '(:up :forward)))
                  (t '(:block)))))
    (flet ((turns (least most) (+ least (random (1+ (- most least)) (%g-dice g)))))
      (%fight-draw-lots
       g
       (cond ((> gap 19)
              `((3.5 ,(turns 8 18) :forward) (,slack ,(turns 6 14)) (0.5 ,(turns 6 12) :back)
                (,(if ox 2.0 0.0) 2 :special) (,(if ox 0.3 1.0) 2 :up :forward)))
             ((> gap 14)
              `((2.0 ,(turns 3 8) :forward) (2.2 2 :kick) (1.4 2 :low :down :kick) (0.8 2 :up :forward)
                (0.8 ,(turns 8 16) :block) (,(if (eq (%m-habit mind) :ball) 0.0 wary) ,(turns 8 16) ,@guard) (1.0 ,(turns 5 12) :back) (,slack ,(turns 4 10))
                (,(if ox 0.5 0.1) 2 :special)))
             (t
              `((3.0 2 :punch) (1.4 2 :down :kick) (1.0 2 :kick) (,(if ox 0.1 (* 1.2 skill)) 2 :special)
                (,wary ,(turns 8 16) ,@guard) (1.2 ,(turns 6 14) :block) (0.5 ,(turns 6 12) :block :down) (1.0 ,(turns 6 14) :back)
                (,slack ,(turns 4 10)))))))))

(defun %fight-answer (g me what)
  "The right thing to do about WHAT, and for how many turns."
  (let ((ox (eq (%f-who me) :ox)) (gap (%fight-gap g)))
    (case what
      ;; Under it and at the knees, or behind both arms.
      (:high (if (and (< gap 16) (%fight-chance g 0.4)) '(2 :down :kick) '(10 :block)))
      (:mid '(10 :block))
      (:low '(12 :block :down))
      (:over (cond ((and (not ox) (< gap 16) (%fight-chance g 0.5)) '(2 :special))
                   ((and ox (< gap 18) (%fight-chance g 0.5)) '(2 :punch))
                   (t '(14 :block))))
      (:ball '(40 :ball))
      ;; It takes him half a second to pick it up, with nothing in front of him.
      ;; From too far off to kick him, be in the air when he lets go.
      (:lift (cond ((<= gap 16) '(4 :kick)) ((and (<= gap 27) (%fight-chance g 0.7)) '(3 :up :forward))))
      (:spent (cond ((<= gap 14) '(2 :punch)) ((<= gap 17) '(2 :kick)))))))

(defun %fight-think (g me)
  "What the machine asks ME to do this turn, as a hand on the keys would."
  (let* ((mind (%f-mind me)) (skill (%m-skill mind)) (you (%fight-other g me))
         (lag (round (- 11 (* 9 skill)))) (now (%g-turn g)))
    (push (%fight-threat g you) (%m-past mind))
    (when (nthcdr lag (%m-past mind)) (setf (cdr (nthcdr lag (%m-past mind))) nil))
    (let ((seen (nth lag (%m-past mind))))
      (when (and seen (/= (car seen) (%m-rolled mind)))
        (setf (%m-rolled mind) (car seen))
        (unless (member (cdr seen) '(:spent :lift))
          (setf (%m-run mind) (if (eq (cdr seen) (%m-habit mind)) (1+ (%m-run mind)) 1)
                (%m-habit mind) (cdr seen)))
        (let ((answer (and (%fight-chance g (+ 0.25 (* 0.6 skill) (* 0.2 skill (min 4 (max 0 (1- (%m-run mind)))))))
                           (%fight-answer g me (cdr seen)))))
          (when answer
            (setf (%m-answer mind) (rest answer)
                  (%m-answer-until mind) (+ now (first answer)))))))
    (cond
      ;; A jab that landed is half of something.
      ((and (%fight-says me :then) (%f-hit me) (/= (%f-serial me) (%m-chained mind)))
       (setf (%m-chained mind) (%f-serial me))
       (when (%fight-chance g (+ 0.3 (* 0.6 skill))) '(:punch)))
      ((eq (%f-doing me) :blocked) (setf (%m-guarding mind) t) (%m-answer mind))
      ((eq (%f-doing me) :air)
       (and (null (%f-move me)) (> (%f-turn me) 8) (< (%fight-gap g) 15) '(:kick)))
      ((not (%fight-free-p me)) nil)
      ;; What was stopped has to be paid for, and now is when.
      ((shiftf (%m-guarding mind) nil)
       (setf (%m-answer-until mind) now)
       (cond ((not (%fight-chance g (+ 0.25 (* 0.7 skill)))) nil)
             ((< (%fight-gap g) 14) '(:punch))
             ((< (%fight-gap g) 17) '(:kick))))
      ((< now (%m-answer-until mind))
       (cond ((not (equal (%m-answer mind) '(:ball))) (%m-answer mind))
             ((null (%g-ball g)) (setf (%m-answer-until mind) now) nil)
             ;; Over it if there is time to be, and in its way with both arms up if not.
             ((< (abs (- (first (%g-ball g)) (%f-x me))) 11) '(:up :forward))
             ((> (%fight-gap g) 26) '(:forward))
             (t nil)))
      (t (when (>= now (%m-until mind))
           (destructuring-bind (turns &rest what) (%fight-plan g me)
             (setf (%m-plan mind) what (%m-until mind) (+ now turns))))
         ;; Walking into somebody's fist is not a plan.
         (if (and (equal (%m-plan mind) '(:forward)) (< (%fight-gap g) 12)) nil (%m-plan mind))))))

;;; ---------------------------------------------------------------------------
;;; The match

(defun %fight-hand (f held pressed)
  "What the keys ask F for. Moving goes by what is held and a blow by what is
pressed; a tap is held for the turn it came in."
  (flet ((on (what keys) (some (lambda (k) (member k keys :test #'string=)) (rest (assoc what *arcade-keys*)))))
    (let ((down (append pressed held)) (right (plusp (%f-face f))))
      (nconc (loop for what in '(:up :down :block) when (on what down) collect what)
             (loop for what in '(:punch :kick :special) when (on what pressed) collect what)
             (when (on :right down) (list (if right :forward :back)))
             (when (on :left down) (list (if right :back :forward)))))))

(defun %fight-phase (g phase) (setf (%g-phase g) phase (%g-turn g) 0))

(defun %fight-stand (g apart)
  "Both on their feet, APART from the middle, with everything to play for."
  (setf (%g-ball g) nil (%g-marks g) nil (%g-freeze g) 0 (%g-shake g) 0 (%g-clock g) 60 (%g-winner g) nil)
  (dolist (f (list (%g-ox g) (%g-wren g)))
    (%fight-go f :stand)
    (setf (%f-x f) (* -1.0 apart (%f-face f)) (%f-y f) 0.0 (%f-health f) 100 (%f-slide f) 0.0
          (%f-safe f) 0 (%f-want f) nil (%f-low f) nil)
    (let ((mind (%f-mind f)))
      ;; It remembers you from the last round, if not what it was about to do.
      (when mind
        (setf (%f-mind f) (%make-mind :skill (%m-skill mind) :habit (%m-habit mind) :run (min 2 (%m-run mind))))))))

(defun %fight-new (&key (you :ox) skills)
  "A match. YOU is who the keys are for; the other one has a mind. SKILLS, one for
each, gives both one and leaves the keys to nobody."
  (let ((g (%make-fight :you you
                        :ox (%make-fighter :who :ox :face 1) :wren (%make-fighter :who :wren :face -1))))
    (when skills
      (setf (%f-mind (%g-ox g)) (%make-mind :skill (first skills))
            (%f-mind (%g-wren g)) (%make-mind :skill (second skills))))
    (%fight-stand g 16.0)
    g))

(defun %fight-over (g loser)
  "The round is LOSER's to have lost, or nobody's when that is NIL."
  (let ((winner (and loser (%fight-other g loser))))
    (setf (%g-winner g) winner (%g-loud g) 4.0)
    (when winner (incf (%f-wins winner)))))

(defun %fight-turn (g held pressed)
  "One turn of the match G, with those keys down and those just pressed."
  (let* ((ox (%g-ox g)) (wren (%g-wren g)) (both (list ox wren)) (turn (incf (%g-turn g))))
    (setf (%g-marks g) (loop for (age . rest) in (%g-marks g) when (< age 12) collect (cons (1+ age) rest))
          (%g-loud g) (max 0.0 (- (%g-loud g) 0.06))
          (%g-shake g) (max 0 (1- (%g-shake g))))
    (dolist (f both)
      (setf (%f-lately f) (if (< (%f-lately f) (%f-health f)) (min (%f-health f) (+ (%f-lately f) 4.0))
                              (if (eq (%f-doing f) :hurt) (%f-lately f)
                                  (max (%f-health f) (- (%f-lately f) 1.5))))))
    (flet ((yours-p (f) (and (null (%f-mind f)) (eq (%f-who f) (%g-you g))))
           (idle () (dolist (f both) (%fight-act g f nil)) (%fight-apart g))
           (start-p () (intersection pressed (append '("<ret>" "SPC")
                                                     (loop for what in '(:punch :kick :special :block)
                                                           append (rest (assoc what *arcade-keys*))))
                                     :test #'string=)))
      (ecase (%g-phase g)
        (:choose
         (idle)
         (let ((in (%fight-hand ox held pressed)))
           (when (member :back in) (setf (%g-you g) :ox))
           (when (member :forward in) (setf (%g-you g) :wren)))
         (when (start-p)
           (setf (%g-round g) 1)
           (dolist (f both)
             (setf (%f-wins f) 0
                   (%f-mind f) (unless (eq (%f-who f) (%g-you g))
                                 (%make-mind :skill (max 0.0 (min 1.0 (float *arcade-skill* 1.0)))))))
           (%fight-stand g 13.0)
           (%fight-phase g :ready)))
        (:ready (idle) (when (>= turn 40) (%fight-phase g :fight)))
        (:fight
         (cond
           ((plusp (%g-freeze g))
            (decf (%g-freeze g))
            ;; A key in the moment a blow lands is meant for the moment after.
            (dolist (f both)
              (when (yours-p f)
                (let ((blow (find-if (lambda (w) (member w '(:special :kick :punch))) (%fight-hand f held pressed))))
                  (when blow (setf (%f-want f) blow (%f-patience f) 6))))))
           (t (let ((in (mapcar (lambda (f) (cond ((yours-p f) (%fight-hand f held pressed))
                                                  ((%f-mind f) (%fight-think g f))))
                                both)))
                (mapc (lambda (f i) (%fight-act g f i)) both in))
              (%fight-apart g)
              (%fight-clash g)
              (%fight-roll-ball g)
              (when (zerop (mod turn 24)) (decf (%g-clock g)))
              (let ((out (remove-if #'plusp both :key #'%f-health)))
                (cond (out
                       (%fight-over g (and (null (rest out)) (first out)))
                       (dolist (f out) (setf (%f-doing f) :out (%f-turn f) 0 (%f-move f) nil))
                       (setf (%g-ball g) nil (%g-shake g) 8)
                       (%fight-phase g :ko))
                      ((<= (%g-clock g) 0)
                       (let ((ahead (- (%f-health ox) (%f-health wren))))
                         (%fight-over g (cond ((plusp ahead) wren) ((minusp ahead) ox)))
                         (setf (%g-ball g) nil)
                         (%fight-phase g :time))))))))
        ((:ko :time)
         (dolist (f both)
           (case (%f-doing f)
             ((:out :won :lost) (incf (%f-turn f)))
             (t (%fight-act g f nil)
                (when (and (> turn 40) (%fight-free-p f))
                  (%fight-go f (if (or (eq f (%g-winner g)) (null (%g-winner g))) :won :lost))))))
         (when (>= turn (if (eq (%g-phase g) :ko) 120 95))
           (cond ((find 2 both :key #'%f-wins) (%fight-phase g :done))
                 (t (when (%g-winner g) (incf (%g-round g)))
                    (%fight-stand g 13.0)
                    (%fight-phase g :ready)))))
        (:done
         (dolist (f both) (incf (%f-turn f)))
         (setf (%g-loud g) (max (%g-loud g) 1.0))
         (when (and (> turn 20) (start-p))
           (%fight-stand g 16.0)
           (dolist (f both) (setf (%f-wins f) 0))
           (%fight-phase g :choose)))))
    g))

(defun %fight-pose (f)
  "The pose F is in, by the name `themes/arcade.lisp' draws it under."
  (let ((ox (eq (%f-who f) :ox)) (turn (%f-turn f)) (beat (%f-beat f)))
    (flet ((by-turns (every a b) (if (evenp (floor beat every)) a b)))
      (cond
        ((%f-move f)
         (loop for ((pose turns) . more) on (%fight-says f :poses)
               do (when (or (null more) (< turn turns)) (return pose))
                  (decf turn turns)))
        (t (ecase (%f-doing f)
             (:stand (if ox (by-turns 9 :guard :dip) (by-turns 7 :stance :sway)))
             (:walk (if ox (by-turns 4 :guard :dip) (by-turns 4 :stance :sway)))
             ((:duck :land) :duck)
             ((:block :blocked) (if (%f-low f) :duck :block))
             (:air (if ox :climb :tuck))
             (:hurt (cond ((not ox) :hurt) ((%f-low f) :fold) ((< turn 5) :snap) (t :hurt)))
             ((:fall :out) :fly)
             (:down :down)
             (:rise (if ox :paw :duck))
             (:lost (if ox :fold :duck))
             (:won (if ox (if (evenp (floor turn 14)) :flex :roar) (if (< 8 turn 50) :bow :stance)))))))))

(defvar *arcade-fight* nil
  "The match on the dashboard. A variable and not part of the picture, which is
made again when the window changes size.")

(defun %fight-play (new pressed held)
  "A turn of the match on the dashboard, or of a NEW one, and the match."
  (when (or new (null *arcade-fight*))
    ;; Whoever you were the last time is who you probably want to be.
    (setf *arcade-fight* (%fight-new :you (if *arcade-fight* (%g-you *arcade-fight*) :ox))))
  (%fight-turn *arcade-fight* held pressed))
