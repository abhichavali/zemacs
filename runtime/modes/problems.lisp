;;;; problems.lisp — going to what is wrong
;;;;
;;;; Two lists of places, and a pair of keys for each:
;;;;
;;;;   `] d' `[ d'   the next and previous problem a language server has marked in
;;;;                 this file
;;;;   `] e' `[ e'   the next and previous place the last build, run or test
;;;;                 complained about, in whichever file that is
;;;;
;;;; and `RET', `g x' and a click with ⌘ on such a place in the output itself.
;;;; What counts as one is decided in Rust (`places' in `crates/core/src/links.rs'),
;;;; because the renderer underlines them on every frame; where to open one is here.

(in-package :zemacs)

;;; ---------------------------------------------------------------------------
;;; What the servers marked

(defun %problems-here ()
  "(OFFSET . DIAGNOSTIC) for each one in this buffer worth stopping at, down it.
Code that is only unused is faint and not in the way."
  (let ((lines (line-count)))
    (loop for d in (lsp-diagnostics)
          when (and (<= (first d) lines) (not (and (eighth d) (> (third d) 2))))
            collect (cons (min (+ (line-start (first d)) (second d)) (line-end (first d))) d))))

(defun %problem-go (step)
  (let* ((at (point)) (all (%problems-here))
         (next (if (plusp step)
                   (or (find-if (lambda (p) (> (car p) at)) all) (first all))
                   (or (find-if (lambda (p) (< (car p) at)) (reverse all)) (first (last all))))))
    (cond ((null next) (message "no problems in this file"))
          (t (goto-char (car next))
             ;; Not in the log: it is on the screen, in the listing and one key away.
             (status-message (substitute #\Space #\Newline (%lsp-diagnostic-text (cdr next)))))))
  nil)

(defun next-problem ()
  "Go to the next error or warning in this file, and say what it is."
  (%problem-go 1))

(defun previous-problem ()
  "Go to the previous error or warning in this file, and say what it is."
  (%problem-go -1))

;;; ---------------------------------------------------------------------------
;;; Opening a place

(defun %place-parts (place)
  "(PATH . REST) of `/a/b.py:12:5', REST being `:12:5'."
  (let ((end (length place)))
    ;; At most twice: a file may have a number after a colon in its own name.
    (dotimes (i 2)
      (let ((colon (position #\: place :end end :from-end t)))
        (if (and colon (< (1+ colon) end)
                 (every #'digit-char-p (subseq place (1+ colon) end)))
            (setf end colon)
            (return))))
    (cons (subseq place 0 end) (subseq place end))))

(defun %output-window-p (window)
  "Whether WINDOW, of `window-list', shows what a command printed or a list."
  (member (second (%query "buffer-place" (third window) 0))
          '("terminal-output-mode" "terminal-mode" "xref-mode") :test #'equal))

(defun %to-reading-window (path)
  "From a window of output, go to the one PATH is in, or else to one with a file in
it. Alone on the screen, output gives up its window."
  (let ((all (window-list)) (here (window-id)))
    (when (%output-window-p (find here all :key #'first))
      (let ((other (or (find path all :test #'equal
                                      :key (lambda (w) (first (%query "buffer-place" (third w) 0))))
                       (find-if-not (lambda (w)
                                      (or (%output-window-p w)
                                          (%query "window-floating-p" (first w) 0)))
                                    all))))
        (when other (select-window (first other)))))))

(defun open-place (place)
  "Go to PLACE, `/path/of/file:LINE' or `/path/of/file:LINE:COLUMN'."
  (let ((path (car (%place-parts place))))
    (cond ((and (not (%lsp-remote-p path)) (not (probe-file path)))
           (message (format nil "no such file: ~a" path)))
          (t (%to-reading-window path)
             (find-file-at place))))
  nil)

(defun %lsp-remote-p (path)
  (and (> (length path) 5) (string= "/ssh:" path :end2 5)))

(defun follow-link (link)
  "Open LINK: a place in a file, or anything else with `browse-url'."
  (if (and (plusp (length link)) (char= (char link 0) #\/))
      (open-place link)
      (browse-url link)))

;;; ---------------------------------------------------------------------------
;;; What the last command complained about

(defvar *output-name* nil
  "The buffer of the output `] e' goes through: the last command to finish.")

(defvar *output-line* 0
  "The line of that buffer `] e' last went to; 0 before the first.")

(defun %output-id ()
  "The number of the buffer to go through: the last command's, or one that is on
the screen when that is not."
  (let* ((last (fifth (find *output-name* (buffer-info) :key #'first :test #'equal)))
         (windows (window-list))
         (shown (and (not (find last windows :key #'third))
                     (find-if (lambda (w)
                                (equal (second (%query "buffer-place" (third w) 0))
                                       "terminal-output-mode"))
                              windows))))
    (cond (shown (setf *output-name* (second shown) *output-line* 0)
                 (third shown))
          (t last))))

(defun %output-places (id)
  "The places in buffer ID's text worth going to, (LINE PLACE TEXT) each: those
there is a file for, and in somebody else's code only when there is nothing else. Of
a traceback the last, which is where it went wrong; the rest are how it got there."
  (let* ((there (make-hash-table :test #'equal))
         (all (remove-if-not (lambda (p)
                               (let ((path (car (%place-parts (second p)))))
                                 (multiple-value-bind (known had) (gethash path there)
                                   (if had
                                       known
                                       (setf (gethash path there)
                                             (or (%lsp-remote-p path) (and (probe-file path) t)))))))
                             (%query "output-places" id 0)))
         (ours (or (remove-if (lambda (p)
                                (some (lambda (s) (search s (second p)))
                                      '("/site-packages/" "/lib/python" "/node_modules/"
                                        "/.cargo/registry/" "/.rustup/")))
                              all)
                   all)))
    (flet ((frame-p (p)
             (let ((at (position #\Space (third p) :test-not #'char=)))
               (and at (eql (search "File \"" (third p)) at)))))
      (loop for (p next) on ours
            unless (and next (or (equal (second p) (second next))
                                 ;; The next frame is the line of code and, in a
                                 ;; new Python, the marks under it further on.
                                 (and (frame-p p) (frame-p next)
                                      (<= (- (first next) (first p)) 3))))
              collect p))))

(defun %output-show (id line)
  "Put the cursor of the window output ID is in on LINE, and stay where you are."
  (let ((window (first (find id (window-list) :key #'third))) (here (window-id)))
    (when window
      (select-window window)
      (goto-line line)
      (select-window here))))

(defun %output-go (step)
  (let* ((id (%output-id)) (places (and id (%output-places id)))
         ;; From the line point is on, when it is in the output.
         (from (if (eql id (third (find (window-id) (window-list) :key #'first)))
                   (if (zerop *output-line*) 0 (line-number))
                   *output-line*))
         (next (if (plusp step)
                   (find-if (lambda (p) (> (first p) from)) places)
                   (find-if (lambda (p) (< (first p) from)) (reverse places)))))
    (cond ((null id) (message "nothing has been built or run yet"))
          ((null places) (message (format nil "~a names no place in a file" *output-name*)))
          ((null next) (message (if (plusp step) "that was the last one" "that was the first one")))
          (t
           (setf *output-line* (first next))
           (%output-show id (first next))
           (open-place (second next)))))
  nil)

(defun next-error ()
  "Go to the next place the last build, run or test complained about."
  (%output-go 1))

(defun previous-error ()
  "Go to the previous place the last build, run or test complained about."
  (%output-go -1))

(defun output-open ()
  "Go to the place this line of output names, beside the output."
  (let* ((line (line-number)) (at (point))
         (here (remove line (%query "output-places" 0 0) :key #'car :test-not #'eql)))
    (if (null here)
        (message "no place in a file on this line")
        (progn (setf *output-line* line)
               (open-place (or (%query "link-at" at 0) (second (first here)))))))
  nil)

(defun %output-finished (name status)
  "A build that failed shows what it failed on, and says how to go there."
  (setf *output-name* name *output-line* 0)
  (let* ((id (%output-id))
         (places (and id (not (eql status 0)) (%output-places id))))
    (when places
      (%output-show id (first (first places)))
      ;; How many failed is said by the tests themselves.
      (unless (equal name "*tests*")
        (message (format nil "~a: ~a place~:p to look at, `] e' goes to the first"
                         (string-trim "*" name) (length places)))))))

(add-hook '*terminal-exit-functions* '%output-finished)

(define-leader "] d" "next-problem")
(define-leader "[ d" "previous-problem")
(define-leader "] e" "next-error")
(define-leader "[ e" "previous-error")
(define-mode-key "terminal-output-mode" "<ret>" "output-open")
(define-mode-key "terminal-output-mode" "q" "delete-window")

(when (fboundp 'which-key-describe)
  (loop for (command label) on
        '("next-problem" "Next problem" "previous-problem" "Previous problem"
          "next-error" "Next error in the output" "previous-error" "Previous error in the output"
          "output-open" "Go to this place")
        by #'cddr
        do (which-key-describe command label)))
