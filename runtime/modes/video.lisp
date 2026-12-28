;;;; video.lisp — playing a film.
;;;;
;;;; `.mp4', `.mov' and `.m4v' open in `video-mode' from anywhere a file opens,
;;;; and a film can stand among the text of a document (`video-inline.lisp'). What
;;;; is here is what the keys do to either. The film is a field on the buffer, or
;;;; on an overlay in it, that this file writes with one verb, `(%do "video" ...)',
;;;; and reads with `video-state'; the player behind it is the application's,
;;;; which looks at that field once a turn, and no picture ever comes through this
;;;; image. So a command here is over at once, whatever the decoder is doing.
;;;;
;;;; How loud it is, whether it is muted and when the time is drawn over it are
;;;; settings of the editor (`set-video-volume' and its neighbours), so they are
;;;; the same for every film, and a config can say them.
;;;;
;;;; ponytail: no subtitles, no choice of sound track, no frame at a time, no
;;;; loop. AVPlayer has all four, each a word more in `VideoEdit' when missed.

(in-package :zemacs)

(defparameter *video-autoplay* t
  "Whether a film starts by itself when its file is opened.")

(defparameter *video-step* 5
  "How many seconds `h' and `l' move.")

(defparameter *video-long-step* 60
  "How many seconds `H' and `L' move.")

(defparameter *video-volume-step* 10
  "How much louder or quieter `k' and `j' make it, in percent.")

(defparameter *video-speed-step* 25
  "How much faster or slower `>' and `<' make it, in percent.")

(defvar *video-full-window* nil
  "The window `f' gave the whole frame to, so `q' takes back that and no more.")

(defvar *video-at* nil
  "The overlay of the film whose lines point is in, or NIL.")

(defvar *video-last* nil
  "The overlay of the last film among text that a key or a click was for.")

(defvar *video-handed* nil
  "The film `video-full-frame' is opening in a window of its own, until that is
there: (PATH OVERLAY POSITION SPEED PLAYING).")

(defvar *video-from* nil
  "(PATH . OVERLAY): the film among some text that the one of PATH came out of.")

(defun %video-meant ()
  "Which film a command is for, as `%do' and `%query' have it: 0 for the live
buffer's own. In a document it is the overlay of the one point is at, or else of
the last one used that is still in this buffer."
  ;; Point may have been moved by a key that came just before this one.
  (when (fboundp '%video-follow) (%video-follow))
  (cond ((%query "video-state" 0 0) 0)
        ((and *video-at* (%query "video-state" *video-at* 0)) *video-at*)
        ((and *video-last* (%query "video-state" *video-last* 0)) *video-last*)
        (t 0)))

(defun video-state ()
  "What the film a key here would be for is doing, or NIL when there is none: a
plist of `:playing', `:position' and `:duration' in milliseconds, `:size' as
`(W H)', `:speed' in percent and `:ended'."
  (%query "video-state" (%video-meant) 0))

(defun %video-tell (on what &optional (how-much 0))
  (when (plusp on) (setf *video-last* on))
  (%do "video" what (round how-much) on)
  nil)

(defun %video (what &optional (how-much 0))
  (%video-tell (%video-meant) what how-much))

(define-derived-mode video-mode nil
  (%do "video" "open" (if *video-autoplay* 1 0) 0)
  (%video-take-up))

(dolist (ext '(".mp4" ".mov" ".m4v"))
  (add-auto-mode ext 'video-mode))

(defun video-toggle-play ()
  "Play the film, or stop it where it is. At its end, play it again."
  (%video "play" -1))

(defun video-forward ()
  "Go on a few seconds: `*video-step*'."
  (%video "seek-by" (* 1000 *video-step*)))

(defun video-back ()
  "Go back a few seconds: `*video-step*'."
  (%video "seek-by" (* -1000 *video-step*)))

(defun video-forward-long ()
  "Go on a minute: `*video-long-step*'."
  (%video "seek-by" (* 1000 *video-long-step*)))

(defun video-back-long ()
  "Go back a minute: `*video-long-step*'."
  (%video "seek-by" (* -1000 *video-long-step*)))

(defun video-restart ()
  "Go back to the beginning."
  (%video "seek" 0))

(defun %video-louder (by)
  (set-video-volume (+ (video-volume) by))
  (%video "show"))

(defun video-volume-up ()
  "Make every video louder."
  (%video-louder *video-volume-step*))

(defun video-volume-down ()
  "Make every video quieter."
  (%video-louder (- *video-volume-step*)))

(defun video-toggle-mute ()
  "Turn the sound of videos off, or on again."
  (set-video-muted (not (video-muted-p)))
  (%video "show"))

(defun %video-faster (by)
  (let ((speed (getf (video-state) :speed)))
    (when speed
      (%video "speed" (+ speed by))))
  nil)

(defun video-faster ()
  "Play it faster."
  (%video-faster *video-speed-step*))

(defun video-slower ()
  "Play it slower."
  (%video-faster (- *video-speed-step*)))

(defun video-normal-speed ()
  "Play it at its own speed."
  (%video "speed" 100))

(defun video-show-time ()
  "Show the time and how far through it is for a moment."
  (%video "show"))

(defun %video-hand-over (on)
  "Open the film on overlay ON in this window, to go on from where it is."
  (let ((path (first (overlay-get on :video)))
        (state (%query "video-state" on 0)))
    (when (and path state)
      (when (getf state :playing) (%video-tell on "play" 0))
      ;; Under the one name it has however a document gets to it, so that it is
      ;; not open twice. A name that is a pattern to a pathname stays as it is.
      (let ((file (or (ignore-errors (namestring (truename path))) path)))
        (setf *video-handed* (list file on (getf state :position) (getf state :speed)
                                   (getf state :playing)))
        (find-file file))))
  nil)

(defun %video-take-up ()
  "Go on from where the film handed over was, once its own buffer is here."
  (when (and *video-handed* (%query "video-state" 0 0))
    (destructuring-bind (path on position speed playing) (shiftf *video-handed* nil)
      (when (equal path (buffer-file-name))
        (setf *video-from* (cons (buffer-file-name) on))
        (%do "video" "seek" position 0)
        (%do "video" "speed" speed 0)
        (%do "video" "play" (if playing 1 0) 0))))
  nil)

(add-hook '*buffer-switch-functions* '%video-take-up)

(defun video-full-frame ()
  "Give the film the whole frame, and again to put the windows back: `C-w m'. One
among the text of a document has this window first."
  (let ((on (%video-meant)))
    (cond ((plusp on) (%video-hand-over on))
          ((%query "video-state" 0 0)
           (window-maximize)
           (setf *video-full-window* (and (window-full-p) (window-id))))
          (t (message "no video here"))))
  nil)

(defun video-reload ()
  "Read the file again, and play it from the beginning."
  (%do "video" "reopen" 1 0)
  nil)

(defun video-quit ()
  "Stop the film and close its buffer, putting back the windows `f' hid. One that
came out of a document is left at this place in it."
  (when (and (window-full-p) (eql *video-full-window* (window-id)))
    (window-maximize))
  (setf *video-full-window* nil)
  (when (and *video-from* (equal (car *video-from*) (buffer-file-name)))
    (%do "video" "seek" (or (getf (%query "video-state" 0 0) :position) 0)
         (cdr (shiftf *video-from* nil))))
  (kill-buffer))

(defun video-help ()
  "How to play videos."
  (help "Videos"))

(defun %video-click (at on)
  "A press on a film: AT is T on the picture, or a moment in milliseconds on the
bar, and ON is its overlay, or 0. The application calls it."
  (if (eq at t) (%video-tell on "play" -1) (%video-tell on "seek" at)))

;;; ---------------------------------------------------------------------------
;;; Keys. The letters are vim's directions, across for time and up for sound.
;;; `SPC' is the leader here as everywhere, so it cannot be play.

(loop for (keys command) on
      '("p" "video-toggle-play"        "<ret>" "video-toggle-play"
        "h" "video-back"               "l" "video-forward"
        "<left>" "video-back"          "<right>" "video-forward"
        "H" "video-back-long"          "L" "video-forward-long"
        "j" "video-volume-down"        "k" "video-volume-up"
        "<down>" "video-volume-down"   "<up>" "video-volume-up"
        "m" "video-toggle-mute"
        "<" "video-slower"             ">" "video-faster"
        "=" "video-normal-speed"
        "0" "video-restart"            "g g" "video-restart"
        "f" "video-full-frame"         "o" "video-show-time"
        "g r" "video-reload"           "q" "video-quit"
        "SPC m ?" "video-help")
      by #'cddr
      do (define-mode-key 'video-mode keys command))

;;; In a document the letters are the text's, so there the same ones are under
;;; `SPC v'. Everywhere, since the film can be one that point has left.
(loop for (key command label) on
      '("p" "video-toggle-play" "Play or stop"
        "h" "video-back" "Back a little"       "l" "video-forward" "On a little"
        "H" "video-back-long" "Back a minute"  "L" "video-forward-long" "On a minute"
        "0" "video-restart" "From the start"
        "j" "video-volume-down" "Quieter"      "k" "video-volume-up" "Louder"
        "m" "video-toggle-mute" "Mute"
        "<" "video-slower" "Slower"            ">" "video-faster" "Faster"
        "=" "video-normal-speed" "At its own speed"
        "f" "video-full-frame" "Larger: the window, then the frame"
        "o" "video-show-time" "Show the time"
        "?" "video-help" "Help")
      by #'cdddr
      do (define-leader (concatenate 'string "SPC v " key) command)
         (when (fboundp 'which-key-describe) (which-key-describe command label)))

;;; A reader, not a command.
(when (boundp '*hidden-commands*)
  (pushnew "video-state" *hidden-commands* :test #'string=))
