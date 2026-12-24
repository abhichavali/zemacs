;;;; ide-read.lisp — what an editor shows you while you read code
;;;;
;;;;   the other uses of the name the cursor is on, marked where they are
;;;;   `SPC l i'   the types the code does not say, after the end of their line
;;;;   `SPC l h'   who calls this function
;;;;
;;;; All of it is the language server's knowledge, so everything here asks and is
;;;; answered later, and drops an answer about a text or a place that has gone. There
;;;; is no timer in this editor. What stands in for one is that a question waits for
;;;; the answer to the one before: holding `j' down asks as often as the server
;;;; answers, and not once a line.

(in-package :zemacs)

;;; ---------------------------------------------------------------------------
;;; The other uses of a name
;;;
;;; On every cursor movement, so the common cases come first: still on the same name,
;;; and on no name with nothing marked, are a comparison each and write nothing.

(defparameter *ide-mark-uses* t
  "Whether resting on a name marks its other uses in the file.")

(defparameter *ide-uses-limit* 300
  "Most uses marked. A name with more is `self', and marking them says nothing.")

(defvar *ide-uses* nil
  "(PATH START END . OVERLAYS): the name the marks are about and where it is.")

(defvar *ide-uses-asked* 0
  "When the question that has no answer yet went out, in internal time; 0 for none.")

(defun %ide-name-at-point ()
  "(START . END) of the name point is on, or NIL."
  (let* ((bol (line-start)) (text (line-string)) (n (length text)) (at (- (point) bol)))
    (when (and (< -1 at n) (%lsp-word-char-p (char text at)))
      (let ((start at) (end at))
        (loop while (and (plusp start) (%lsp-word-char-p (char text (1- start)))) do (decf start))
        (loop while (and (< end n) (%lsp-word-char-p (char text end))) do (incf end))
        (unless (digit-char-p (char text start))
          (cons (+ bol start) (+ bol end)))))))

(defun %ide-uses-clear ()
  ;; In another buffer the handles are not this one's to delete; they are when it is
  ;; next on screen, which is when they would be seen.
  (when (and *ide-uses* (equal (first *ide-uses*) (buffer-file-name)))
    (mapc #'delete-overlay (cdddr *ide-uses*))
    (setf *ide-uses* nil)))

(defun ide-uses-follow ()
  "Mark the other uses of the name at point. On `*point-moved-functions*'."
  (when (and *ide-mark-uses* (derived-mode-p 'prog-mode))
    (let ((name (and (string= (evil-state) "normal") (%ide-name-at-point))))
      (cond
        ((and name *ide-uses*
              (eql (car name) (second *ide-uses*)) (eql (cdr name) (third *ide-uses*))
              (equal (first *ide-uses*) (buffer-file-name))))
        (t
         (%ide-uses-clear)
         (when (and name (null *ide-uses*)) (%ide-uses-ask name))))))
  nil)

(defun %ide-uses-ask (name)
  (let ((key (lsp-session-for-buffer)) (path (buffer-file-name)) (now (get-internal-real-time)))
    (when (and key (%lsp-get key :uses)
               ;; One that is never answered is given up on.
               (or (zerop *ide-uses-asked*)
                   (> (- now *ide-uses-asked*) (* 3 internal-time-units-per-second))))
      (setf *ide-uses-asked* now)
      (rpc-request
       (%lsp-get key :conn) "textDocument/documentHighlight"
       (jobj "textDocument" (jobj "uri" (lsp-path-uri path)) "position" (%lsp-point-position))
       (lambda (result error)
         (setf *ide-uses-asked* 0)
         (cond ((and (null error) (equal path (buffer-file-name))
                     (string= (evil-state) "normal")
                     (equal name (%ide-name-at-point)))
                (%ide-uses-draw path name result))
               ;; You have moved on: ask about where you are now.
               (t (ide-uses-follow))))))))

(defun %ide-uses-draw (path name uses)
  (%ide-uses-clear)
  (setf *ide-uses*
        (list* path (car name) (cdr name)
               (unless (> (length uses) *ide-uses-limit*)
                 (loop for use in uses
                       for start = (%lsp-offset-at (jget use "range" "start"))
                       for end = (%lsp-offset-at (jget use "range" "end"))
                       when (and start end (< start end) (/= start (car name)))
                         collect (let ((ov (make-overlay start end)))
                                   (overlay-put ov 'background "region")
                                   ov))))))

(add-hook '*point-moved-functions* 'ide-uses-follow)

;;; ---------------------------------------------------------------------------
;;; Types after the end of their line
;;;
;;; A server gives a place in the middle of the line for each, which is where VS Code
;;; puts them and is why its text jumps about as you type. After the line, with the
;;; name each is about, nothing moves.

(defvar *ide-hints* (make-hash-table :test #'equal)
  "Path -> (VERSION ROWS . OVERLAYS): the text they are about, and (LINE . TEXT) each.")

(defun %ide-hint-text (hint line)
  "`x: int' of the hint after x in the text of its LINE, `-> str' of a result."
  (let* ((label (jget hint "label"))
         (label (string-trim " " (if (stringp label)
                                     label
                                     (format nil "~{~a~}" (mapcar (lambda (p) (or (jget p "value") "")) label)))))
         (at (min (length line) (or (jget hint "position" "character") 0)))
         (start (loop with i = at
                      while (and (plusp i) (%lsp-word-char-p (char line (1- i)))) do (decf i)
                      finally (return i))))
    (if (and (plusp (length label)) (char= (char label 0) #\:))
        (format nil "~a~a" (subseq line start at) label)
        label)))

(defun %ide-hint-rows (hints)
  "(LINE . TEXT) for each line with types to say, down the file."
  (let ((rows nil) (lines (make-hash-table)))
    (dolist (hint hints)
      ;; 1 is a type and 2 the name of a parameter, which is about the call.
      (when (eql (or (jget hint "kind") 1) 1)
        (push hint (gethash (1+ (or (jget hint "position" "line") 0)) lines))))
    (maphash (lambda (line hints)
               (when (<= line (line-count))
                 (let ((text (line-string line)))
                   (push (cons line (format nil "~{~a~^   ~}"
                                            (mapcar (lambda (h) (%ide-hint-text h text))
                                                    (sort hints #'< :key (lambda (h) (or (jget h "position" "character") 0))))))
                         rows))))
             lines)
    (sort rows #'< :key #'car)))

(defun %ide-hints-draw (path version rows)
  (destructuring-bind (&optional was old &rest overlays) (gethash path *ide-hints*)
    (declare (ignore was))
    (cond ((equal rows old) (setf (gethash path *ide-hints*) (list* version old overlays)))
          (t (mapc #'delete-overlay overlays)
             (setf (gethash path *ide-hints*)
                   (list* version rows
                          (loop for (line . text) in rows
                                for end = (line-end line)
                                when (< end (point-max))
                                  collect (let ((ov (make-overlay end (1+ end))))
                                            (overlay-put ov 'after text)
                                            ov))))))))

(defun ide-hints-follow (&optional again)
  "Show the types of the buffer on screen, asked for once for each state of its text."
  (let ((path (buffer-file-name)))
    (if (not (inlay-hints-p))
        (when (gethash path *ide-hints*)
          (%ide-hints-draw path nil nil)
          (remhash path *ide-hints*))
        (let ((version (second (%query "buffer-text-info" 0 0))) (key (lsp-session-for-buffer)))
          (when (and path key (%lsp-get key :hints) (string= (evil-state) "normal")
                     (or again (not (eql version (first (gethash path *ide-hints*))))))
            ;; Written down before the answer, so that the next movement does not ask
            ;; again; the rows stay those on the screen.
            (setf (gethash path *ide-hints*) (cons version (rest (gethash path *ide-hints*))))
            (%ide-ask "textDocument/inlayHint"
                      (jobj "range" (jobj "start" (jobj "line" 0 "character" 0)
                                          "end" (jobj "line" (line-count) "character" 0)))
                      (lambda (hints)
                        (when (eql version (second (%query "buffer-text-info" 0 0)))
                          (%ide-hints-draw path version (%ide-hint-rows hints))))
                      :key key :quiet t)))))
  nil)

(defun %ide-hints-checked (path)
  "A server that has just said what is wrong with PATH has read it, and may have had
nothing to say about its types before."
  (when (and (inlay-hints-p) (equal path (buffer-file-name))) (ide-hints-follow t)))

(add-hook '*point-moved-functions* 'ide-hints-follow)
(add-hook '*buffer-switch-functions* 'ide-hints-follow)
(add-hook '*lsp-diagnostics-functions* '%ide-hints-checked)

(defun ide-toggle-hints ()
  "Show, or stop showing, the types this code does not say, after the end of each line."
  (let ((on (not (inlay-hints-p))) (key (lsp-session-for-buffer)))
    (set-inlay-hints on)
    (ide-hints-follow t)
    (message (cond ((not on) "types off")
                   ((and key (%lsp-get key :hints)) "types on, after the end of each line")
                   (t "types on, but no server here has them"))))
  nil)

;;; ---------------------------------------------------------------------------
;;; Who calls this

(defun lsp-callers ()
  "List every call of the function the cursor is on, with the function it is in."
  (let ((key (lsp-session-for-buffer)))
    (if (and key (not (%lsp-get key :callers)))
        (message "this language server does not know who calls what")
        (%ide-ask "textDocument/prepareCallHierarchy" (jobj "position" (%lsp-point-position))
                  (lambda (items)
                    (if (null items)
                        (message "no function here")
                        (%lsp-callers-of key (first items))))
                  :key key)))
  nil)

(defun %lsp-callers-of (key item)
  (let ((name (jget item "name")))
    (rpc-request
     (%lsp-get key :conn) "callHierarchy/incomingCalls"
     ;; What was sent, less what an empty list or a `false' in it came to.
     (jobj "item" (remove nil item :key #'cdr))
     (lambda (calls error)
       (cond
         (error (message (format nil "lsp: ~a" (jget error "message"))))
         ((null calls) (message (format nil "nothing calls ~a" name)))
         (t (xref-show
             (format nil "~a call~:p of ~a"
                     (reduce #'+ calls :key (lambda (c) (length (jget c "fromRanges")))) name)
             (loop for call in calls
                   ;; Two on one line are one place to go to.
                   append (loop for line in (remove-duplicates
                                             (mapcar (lambda (r) (1+ (or (jget r "start" "line") 0)))
                                                     (jget call "fromRanges")))
                                collect (format nil "~a:~a:in ~a"
                                                (lsp-uri-path (jget call "from" "uri"))
                                                line (jget call "from" "name")))))))))))

(define-leader "SPC l i" "ide-toggle-hints")
(define-leader "SPC l h" "lsp-callers")

(dolist (hidden '("ide-uses-follow" "ide-hints-follow"))
  (pushnew hidden *hidden-commands* :test #'string=))
(when (fboundp 'which-key-describe)
  (which-key-describe "ide-toggle-hints" "Types after each line")
  (which-key-describe "lsp-callers" "Who calls this"))
