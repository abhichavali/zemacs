;;;; video.lisp — playing a film in a window.
;;;;
;;;; `.mp4', `.mov' and `.m4v' open in `video-mode' from anywhere a file opens.
;;;; What is here is what the keys do. The film is a field on the buffer that
;;;; this file writes with one verb, `(%do "video" ...)', and reads with
;;;; `video-state'; the player behind it is the application's, which looks at
;;;; that field once a turn, and no picture ever comes through this image. So a
;;;; command here is over at once, whatever the decoder is doing.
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

(defun video-state ()
  "What the live buffer's film is doing, or NIL when it shows none: a plist of
`:playing', `:position' and `:duration' in milliseconds, `:size' as `(W H)',
`:speed' in percent and `:ended'."
  (%query "video-state" 0 0))

(defun %video (what &optional (how-much 0))
  (%do "video" what (round how-much) 0)
  nil)

(define-derived-mode video-mode nil
  (%do "video" "open" (if *video-autoplay* 1 0) 0))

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

(defun video-full-frame ()
  "Give the film the whole frame, and again to put the windows back: `C-w m'."
  (window-maximize)
  (setf *video-full-window* (and (window-full-p) (window-id)))
  nil)

(defun video-reload ()
  "Read the file again, and play it from the beginning."
  (%do "video" "open" 1 1)
  nil)

(defun video-quit ()
  "Stop the film and close its buffer, putting back the windows `f' hid."
  (when (and (window-full-p) (eql *video-full-window* (window-id)))
    (window-maximize))
  (setf *video-full-window* nil)
  (kill-buffer))

(defun video-help ()
  "How to play videos."
  (help "Videos"))

(defun %video-click (at)
  "A press on the film: AT is T on the picture, or a moment in milliseconds on
the bar. The application calls it."
  (if (eq at t) (video-toggle-play) (%video "seek" at)))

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

;;; The leader's list says what a key is for in words, where the function can.
(when (fboundp 'which-key-describe)
  (which-key-describe "video-help" "Help"))

;;; A reader, not a command.
(when (boundp '*hidden-commands*)
  (pushnew "video-state" *hidden-commands* :test #'string=))
