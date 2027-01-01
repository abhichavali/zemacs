;;;; xref.lisp — a list of places, on a page you can walk.
;;;;
;;;; References, a search of the project, what the language servers complain of, the
;;;; tasks in your org files: each is some lines out of some files, and each is shown
;;;; here. The lines are under the name of their file, in the colours they have in it,
;;;; with what was looked for marked, and a number in the margin as in the file itself.
;;;;
;;;;   (xref-show "3 references" ROWS)   anything with a list of places
;;;;   lsp-find-references              `g r', over textDocument/references
;;;;   lsp-list-diagnostics             `SPC l E', what every server has found
;;;;   project-grep                     `SPC p g', ripgrep
;;;;   org-todo-list                    `SPC m g', and `org-agenda-tags'
;;;;   xref-replace                     `r' on the page: replace across the places
;;;;
;;;; A list is a *snapshot* of an answer and not a view of live state: drawing it
;;;; again would mean asking again. So what is kept is the answer, `*xref-places*',
;;;; and the page is drawn from it, each row with the number of its place for a key.
;;;;
;;;; A row may be given as `PATH:LINE:TEXT', which is what ripgrep prints and what
;;;; `find-file-at' parses. That was all there was of a place until the page had
;;;; colours, and is still the easiest to write in a config.

(in-package :zemacs)

(defparameter *xref-buffer* "*xref*"
  "The one results buffer. One rather than a ring, for `create-buffer''s reason:
a second search is a new answer to the same question, and a stack of stale
answers is a thing to clean up rather than a thing to use.")

(defparameter *xref-coloured* 400
  "How many lines are shown in the colours they have in their file. Each is parsed by
itself, and a search for `e' finds thousands.")

(defstruct (xref-place (:constructor %xref-place (path line text &key mark face spans)))
  "A line of a file. MARK is a word before it, as `error' or `TODO', in the colour FACE.
SPANS are the colours of TEXT, (START END FACE) for each, when it is not to have those
of a line of the file's language: what a server says about one is not a line of it."
  path line text mark face spans)

(defvar *xref-places* nil
  "What is on the page, in the order it is shown: (KEY . PLACE) for each, the key being
its number in the answer.")
(defvar *xref-out* nil "The ones left out of it, in the same form, the last one first.")
(defvar *xref-title* "" "What the list is of.")
(defvar *xref-root* nil "The directory paths are written from: the project's, when there is one.")
(defvar *xref-sought* nil "The words that were looked for, to mark them, or NIL.")
(defvar *xref-flat* nil
  "Whether the places are in an order of their own, and not file by file: tasks by
their priority.")

;;; ---------------------------------------------------------------------------
;;; A place as text

(defun %xref-location-p (line)
  "True when LINE is a `PATH:LINE:TEXT' row: two colons and a number between them."
  (let* ((first-colon (position #\: line))
         (second (and first-colon (position #\: line :start (1+ first-colon)))))
    (and second
         (> second (1+ first-colon))
         (every #'digit-char-p (subseq line (1+ first-colon) second)))))

(defun %xref-path (line)
  "The path out of a `PATH:LINE:TEXT' row, or NIL."
  (and (%xref-location-p line) (subseq line 0 (position #\: line))))

(defun %xref-line-number (line)
  "The line number out of a `PATH:LINE:TEXT' row, or NIL."
  (when (%xref-location-p line)
    (let* ((a (position #\: line))
           (b (position #\: line :start (1+ a))))
      (parse-integer (subseq line (1+ a) b) :junk-allowed t))))

(defun %xref-read (row)
  "ROW as a place: one already, or its `PATH:LINE:TEXT'. NIL for anything else."
  (cond ((xref-place-p row) row)
        ((%xref-location-p row)
         (let ((path (%xref-path row)))
           (%xref-place path (%xref-line-number row)
                        (subseq row (1+ (position #\: row :start (1+ (length path))))))))))

;;; ---------------------------------------------------------------------------
;;; The page

(defun %xref-sought-in (text)
  "Where `*xref-sought*' is in TEXT, as (START . END), from left to right. Letters of
either case, unless it was asked for with a capital in it, as ripgrep takes it."
  (let ((sought *xref-sought*))
    (when (and sought (string/= sought ""))
      (let ((test (if (some #'upper-case-p sought) #'char= #'char-equal)))
        (loop for at = (search sought text :test test)
                then (search sought text :test test :start2 (+ at (length sought)))
              while at collect (cons at (+ at (length sought))))))))

(defun %xref-code (text spans)
  "TEXT in the colours of SPANS, as the cells of a row, and what was looked for on a
ground of its own."
  (let* ((n (length text)) (looks (make-array n :initial-element nil)))
    (dolist (span spans)
      (destructuring-bind (a b face) span (fill looks (list :face face) :start (min a n) :end (min b n))))
    (loop for (a . b) in (%xref-sought-in text)
          do (loop for i from a below b do (setf (aref looks i) (list* :background "match" (aref looks i)))))
    (loop for from = 0 then to
          while (< from n)
          for to = (or (position (aref looks from) looks :start from :test-not #'equal) n)
          collect (list* (subseq text from to) (aref looks from)))))

(defun %xref-groups ()
  "The places as ((PATH (KEY . PLACE)...)...): those of one file that are together."
  (let ((groups '()))
    (dolist (entry *xref-places* (nreverse (mapcar (lambda (g) (cons (first g) (reverse (rest g)))) groups)))
      (let ((path (xref-place-path (cdr entry))))
        (if (equal path (first (first groups)))
            (push entry (rest (first groups)))
            (push (list path entry) groups))))))

(defun %xref-where (path)
  "PATH as the page has it: its directories, and as the second value its name."
  (let* ((root *xref-root*) (home (namestring (user-homedir-pathname)))
         (shown (cond ((and root (%xref-under-p root path)) (subseq path (length root)))
                      ((%xref-under-p home path) (format nil "~~/~a" (subseq path (length home))))
                      (t path)))
         (slash (position #\/ shown :from-end t)))
    (values (subseq shown 0 (if slash (1+ slash) 0)) (subseq shown (if slash (1+ slash) 0)))))

(defun %xref-project (place)
  "The root of the project PLACE is in, with its slash, or NIL. A remote one has none
here: its rows name files by what opens them."
  (let* ((path (and place (xref-place-path place)))
         (found (and path (fboundp '%project-at)
                     (funcall '%project-at (subseq path 0 (1+ (or (position #\/ path :from-end t) -1)))))))
    (and (consp found) (pathnamep (first found)) (namestring (first found)))))

(defun %xref-under-p (directory path)
  (let ((n (length directory))) (and (> (length path) n) (string= directory path :end2 n))))

(defun %xref-item (entry coloured digits)
  "The row of ENTRY, (KEY . PLACE). Its line is numbered in a margin of DIGITS columns;
NIL is for a list that is not by file, which has the file and the number at the far end."
  (destructuring-bind (key . place) entry
    (let* ((path (xref-place-path place)) (line (xref-place-line place)) (mark (xref-place-mark place))
           (spans (xref-place-spans place))
           ;; A line of code without its indentation, which says nothing out of its file.
           (text (if spans (xref-place-text place)
                     (string-trim '(#\Space #\Tab #\Return) (xref-place-text place))))
           (language (and coloured (not mark) (pathname-type path))))
      `((,key :as "item" ,@(when digits `(:new ,line :digits ,digits)))
        ("" :point t)
        ,@(when mark `((,mark :as "mark" :face ,(xref-place-face place) :wide 8) " "))
        ,@(%xref-code text (if language (highlight language text) spans))
        ,@(unless digits
            `(" " (,(format nil "~a:~a" (nth-value 1 (%xref-where path)) line) :as "quiet" :right 1)))))))

(defun %xref-page ()
  "The rows of the whole page, as `%draw-page' takes them."
  (let ((left *xref-coloured*) (groups (%xref-groups))
        (digits (length (princ-to-string
                         (loop for (nil . place) in *xref-places* maximize (xref-place-line place))))))
    (cons
     `((0 :as "title" :skip t)
       (,*xref-title* :as "title")
       ,@(when (and (rest groups) (not *xref-flat*))
           `("  " (,(format nil "in ~a files" (length groups)) :as "quiet")))
       ,@(when *xref-out* `("  " (,(format nil "~a left out, u brings back" (length *xref-out*)) :as "quiet"))))
     (if *xref-flat*
         (loop for entry in *xref-places* collect (%xref-item entry t nil))
         (loop for (path . entries) in groups
               append (multiple-value-bind (directory name) (%xref-where path)
                        `(((0 :as "heading" :skip t)
                           (,name :as "heading") " " (,directory :as "quiet" :cut "front") " "
                           (,(format nil "(~a)" (length entries)) :as "count"))))
               append (loop for entry in entries collect (%xref-item entry (plusp (decf left)) digits)))))))

(defvar *xref-page* nil "The buffer the page is in, by its number.")

(defun %xref-draw (at)
  "Draw the page, with the cursor on the place whose key is AT."
  (when *xref-page* (%draw-page *xref-page* (%xref-page) at)))

(define-derived-mode xref-mode nil
  "A list of places. `RET' opens one, `x' leaves one out, `r' replaces in them, `q'
puts the list away."
  (set-buffer-read-only t))

(define-mode-key "xref-mode" "<ret>" "xref-open")
(define-mode-key "xref-mode" "x" "xref-leave-out")
(define-mode-key "xref-mode" "u" "xref-bring-back")
(define-mode-key "xref-mode" "r" "xref-replace")
(define-mode-key "xref-mode" "q" "xref-quit")
(define-mode-key "xref-mode" "SPC m ?" "xref-help")

(defun xref-help ()
  "How to use a list of places: references, a search, problems, tasks."
  (help "Lists of places"))

(defun xref-show (title rows &key sought flat)
  "Show ROWS under TITLE, and switch to them.

Each of ROWS is a string, `PATH:LINE:TEXT', or a `%xref-place'. They are shown under the
name of their file, or in the order they are in, with the file after them, when FLAT.
SOUGHT is what was looked for, which is marked in every line."
  (setf *xref-places* (loop for row in rows for key from 1
                            for place = (%xref-read row) when place collect (cons key place))
        *xref-out* nil *xref-title* title *xref-sought* sought *xref-flat* flat
        *xref-root* (%xref-project (cdr (first *xref-places*))))
  (create-buffer *xref-buffer*)
  ;; Which buffer is asked for while it can be written in, that reader answering for no
  ;; other, and it is not writable from the last time it was used.
  (set-buffer-read-only nil)
  (setf *xref-page* (first (%query "buffer-text-info" 0 0)))
  (xref-mode)
  (%xref-draw t)
  (message "")
  nil)

(defun %xref-here ()
  "The place the cursor is on, as (KEY . PLACE), or NIL."
  (assoc (%query "row-key" 0 0) *xref-places*))

(defun xref-open ()
  "Open the place on this line. Bound to `RET' in the listing."
  (let ((place (cdr (%xref-here))))
    (if place
        (find-file-at (format nil "~a:~a:" (xref-place-path place) (xref-place-line place)))
        (message "not a place")))
  nil)

(defun xref-leave-out ()
  "Leave the place on this line out of the list, and so out of a replace. Bound to `x'."
  (let* ((here (%xref-here)) (rest (rest (member here *xref-places*))))
    (if (null here)
        (message "not a place")
        (let ((next (or (car (first rest)) (car (first (last (remove here *xref-places*)))))))
          (push here *xref-out*)
          (setf *xref-places* (remove here *xref-places*))
          (%xref-draw (or next t)))))
  nil)

(defun xref-bring-back ()
  "Put back the place that was left out last. Bound to `u'."
  (let ((back (pop *xref-out*)))
    (if (null back)
        (message "nothing has been left out")
        (progn
          (setf *xref-places* (merge 'list (list back) (copy-list *xref-places*) #'< :key #'car))
          (%xref-draw (car back)))))
  nil)

(defun xref-quit ()
  "Put the listing away. Bound to `q'."
  (kill-buffer *xref-buffer*)
  nil)

;;; ---------------------------------------------------------------------------
;;; Project-wide replace
;;;
;;; The listing is the work list, which is the whole reason this lives here and
;;; not beside the grep picker: a picker offers you *one* of its candidates and
;;; throws the rest away, and a replace is an operation on all of them. `x' on a
;;; row before pressing `r' is how you exclude a hit, and what is replaced is what
;;; is in the lines on the page and nowhere else in their files.
;;;
;;; Each file is read, rewritten and written back once, whatever number of hits
;;; it has: the alternative is a buffer per file and an edit per hit, which is
;;; N undo steps in N buffers and a great deal of round-tripping through the
;;; editor for text nobody is looking at.
;;;
;;; ponytail: the replacement is literal and so is the search — the row's own
;;; text is not consulted, so a hit whose line has changed on disk since the
;;; search is replaced anyway if the pattern is still there, and skipped
;;; silently if it is not. Ceiling: a file edited between the search and the
;;; replace. The upgrade is to compare the row's TEXT against the line first and
;;; report the ones that moved.

(defun %xref-files ()
  "The files on the page, each once, in the order they first appear."
  (remove-duplicates (loop for (nil . place) in *xref-places* collect (xref-place-path place))
                     :test #'string= :from-end t))

(defun %xref-lines-in (path)
  "The numbers of the lines of PATH that are on the page."
  (loop for (nil . place) in *xref-places*
        when (string= path (xref-place-path place)) collect (xref-place-line place)))

(defun %xref-replace-in-file (path from to &optional (lines t))
  "Replace FROM with TO in PATH, on the LINES whose numbers these are, or everywhere.
Answers how many, or NIL if unreadable."
  (let ((text (ignore-errors
                (with-open-file (in path :direction :input
                                         :external-format :utf-8)
                  (let ((s (make-string (file-length in))))
                    ;; `read-sequence' answers how much it actually read, which
                    ;; is *not* `file-length' the moment the file has any
                    ;; multi-byte character in it — that counts bytes and this
                    ;; counts characters.
                    (subseq s 0 (read-sequence s in)))))))
    (when text
      (let ((out (make-string-output-stream))
            (n 0)
            (at 0)
            (line 1)
            (width (length from)))
        (loop for hit = (search from text :start2 at)
              while hit
              do (incf line (count #\Newline text :start at :end hit))
                 (write-string text out :start at :end hit)
                 (cond ((or (eq lines t) (member line lines)) (write-string to out) (incf n))
                       (t (write-string from out)))
                 (incf line (count #\Newline from))
                 (setf at (+ hit width)))
        (write-string text out :start at)
        ;; `%write-file-safely' — `lsp.lisp', which loads first — rather than a
        ;; `:supersede' of somebody's source file: a numbered backup into
        ;; `~/.zemacs.d/backup/' first, then a temp file beside the target renamed
        ;; over it. A replace across a project is the write with the most to lose
        ;; and it used to be the one with the least protection.
        ;;
        ;; Zero when the write was refused, which is true rather than convenient:
        ;; the file was not changed. `%xref-replace-across' therefore counts it
        ;; untouched and says nothing further — the refusal already named the file.
        (if (and (plusp n) (not (%write-file-safely path (get-output-stream-string out))))
            0
            n)))))

(defun %xref-replace-across (files from to)
  "Do the work, and report it. The half of `xref-replace' that is not a prompt."
  (let ((hits 0) (touched 0))
    (dolist (path files)
      (let ((n (%xref-replace-in-file path from to (%xref-lines-in path))))
        (cond ((null n) (message (format nil "xref: cannot read ~a" path)))
              ((plusp n) (incf hits n) (incf touched)))))
    ;; Every open buffer whose file moved is now stale, and the auto-revert
    ;; sweep notices within its own interval — so this reports and lets that
    ;; happen rather than reaching into buffers it does not own.
    (message (format nil "replaced ~a in ~a file~:p" hits touched))))

(defun xref-replace ()
  "Replace a string in every line on the page. Bound to `r'.

Two questions and then the work, which is `read-string' twice — the second
asked inside the first's callback, because a prompt is a continuation and there
is no other way to have two of them (`docs/threading.org'). The work itself is
`%xref-replace-across', so what is left here is the asking."
  (let ((files (%xref-files)))
    (if (null files)
        (message "nothing to replace in")
        (read-string
         "Replace: "
         (lambda (from)
           (when (and from (plusp (length from)))
             (read-string
              (format nil "Replace ~a with: " from)
              (lambda (to)
                (when to (%xref-replace-across files from to)))))))))
  nil)
