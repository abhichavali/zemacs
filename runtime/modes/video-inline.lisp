;;;; video-inline.lisp — films among the text of an org file or a notebook.
;;;;
;;;; What a page in a browser would show as a film is drawn as one, in place of
;;;; the lines that ask for it:
;;;;
;;;;     #+begin_export html
;;;;     <video controls width="720" src="../videos/clip.mp4"></video>
;;;;     #+end_export
;;;;
;;;; and so is the tag by itself in a notebook's markdown, and an org link to a
;;;; film alone on its line. Finding them is Rust's (`(%query "video-tags" ...)',
;;;; `crates/core/src/video_tags.rs'), and so are the player and the picture, the
;;;; same as in a window of its own. What is here is when to look, whose path it
;;;; is, and showing the source while point is in it.
;;;;
;;;; One overlay per film, over all of its lines, for as long as they stay as they
;;;; are: `(%do "video-inline" ...)' puts the film on it, and "source" says
;;;; whether the lines are shown over the film or the film is instead of them. So
;;;; walking through a playing film does not stop it. `:video' on the overlay is
;;;; (PATH WIDTH), what it was made for. One that cannot be played is taken off by
;;;; the application, which says why; the overlay stays, so that nobody asks again
;;;; until the lines say something else.
;;;;
;;;; A document is somebody else's text as often as not. Its paths are only ever
;;;; strings here, put together and handed on: never read as Lisp, given to a
;;;; shell, or parsed as pathnames, where a `*' would mean something. And nothing
;;;; is fetched: a `src' with a scheme stays the text it is.
;;;;
;;;; ponytail: not on the page `org-frozen.lisp' draws, which is a scene and shows
;;;; no export block at all; it would want a film in a scene. And not in a cell's
;;;; output, where `IPython.display.Video' puts one.

(in-package :zemacs)

(defparameter *video-inline* t
  "Whether an org file or a notebook that asks for a film shows it.")

(defvar *video-any-inline* nil
  "Whether there has been one: until then, moving point costs a test of this.")

(defvar *video-edited-line* nil
  "The line typed on since the document was last looked through, or NIL.")

(defun %video-path (name document)
  "NAME as a path from DOCUMENT's directory, or NIL when there is none."
  (let ((slash (and document (position #\/ document :from-end t))))
    (cond ((char= (char name 0) #\/) name)
          ((and (> (length name) 2) (string= "~/" name :end2 2))
           (concatenate 'string (namestring (user-homedir-pathname)) (subseq name 2)))
          (slash (concatenate 'string (subseq document 0 (1+ slash)) name)))))

(defun %video-wanted ()
  "(BEG END PATH WIDTH) for each film the live document asks for. In org HTML has
to be in an export block; in a host's prose, which is markdown, it need not."
  (let ((document (buffer-file-name))
        (host (%org-host)))
    ;; The directory of one opened over ssh is not one of this machine's.
    (unless (%remote-p document)
      (loop for (from . to) in (if host
                                   (funcall (cdr host))
                                   (list (cons (point-min) (point-max))))
            nconc (loop for (beg end name width bare) in (%query "video-tags" from to)
                        for path = (and (or host (not bare)) (%video-path name document))
                        when path collect (list beg end path width))))))

(defun %video-overlays (beg end)
  "(ID BEG END) of each film's overlay between BEG and END."
  (remove-if-not (lambda (o) (overlay-get (first o) :video)) (overlays-in beg end)))

(defun video-inline-new ()
  "Draw the films the document asks for and has not got, and take away those it
no longer asks for. The rest are left alone, playing or not."
  (setf *video-edited-line* nil)
  (when (%org-here-p)
    (let ((wanted (and *video-inline* (%video-wanted))))
      (loop for (id beg end) in (%video-overlays (point-min) (point-max))
            for same = (find (list* beg end (overlay-get id :video)) wanted :test #'equal)
            do (if same
                   (setf wanted (remove same wanted :test #'eq))
                   (delete-overlay id)))
      (loop for (beg end path width) in wanted
            for id = (make-overlay beg end)
            do (when id
                 (setf *video-any-inline* t)
                 (overlay-put id :video (list path width))
                 (%do "video-inline" path id width))))
    (%video-follow))
  nil)

(defun video-inline-refresh ()
  "Look for this document's films again, and at their files: for one that was not
there before, or has been made anew."
  (mapc (lambda (o) (delete-overlay (first o))) (%video-overlays (point-min) (point-max)))
  (video-inline-new)
  (message (format nil "~d video~:p" (length (%video-overlays (point-min) (point-max))))))

(defun %video-follow ()
  "Show the lines of the film point is at, and put away those of the one it left.
On `point-moved-hook', so in a document with none it is a test of a variable."
  (when *video-any-inline*
    ;; Either edge counts, as for an equation: that is where one types.
    (let ((now (and (%org-here-p)
                    (first (first (%video-overlays (max 0 (1- (point))) (1+ (point))))))))
      (unless (eql now *video-at*)
        (when *video-at* (%do "video" "source" 0 *video-at*))
        (when now (%do "video" "source" 1 now))
        (setf *video-at* now))))
  nil)

(defun %video-moved ()
  "Look through the document once the line that was typed on is left."
  (if (and *video-edited-line* (/= *video-edited-line* (line-number)))
      (video-inline-new)
      (%video-follow)))

(defun %video-changed ()
  (when (%org-here-p) (setf *video-edited-line* (line-number))))

(defun %video-here-p ()
  "Whether point is at a film that can play."
  (%video-follow)
  (and *video-at* (%query "video-state" *video-at* 0) t))

(add-hook '*after-change-functions* '%video-changed)
(add-hook '*point-moved-functions* '%video-moved)
(add-hook '*buffer-switch-functions* 'video-inline-new)
(add-hook '*org-mode-functions* 'video-inline-new)

(define-leader "SPC v r" "video-inline-refresh")
(when (fboundp 'which-key-describe)
  (which-key-describe "video-inline-refresh" "Look for them again"))

;;; What the hooks call.
(pushnew "video-inline-new" *hidden-commands* :test #'string=)
