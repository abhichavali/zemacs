;;;; transient.lisp — commands that are menus of their own arguments.
;;;;
;;;; Emacs' `transient', as data. `P' in magit opens a panel with the switches a
;;;; push can take and the places it can go: `-f' turns one on and the panel
;;;; stays, `p' runs with whatever is on by then. A transient is a command like
;;;; any other: its name goes in a binding, and `M-x' offers it.
;;;;
;;;; What is *here* is what one contains, what an option asks for, and which
;;;; arguments are kept. The keys are answered in Rust
;;;; (`crates/core/src/transient.rs', which says why): `P - f p' typed at speed
;;;; must not become a race between this image and the buffer underneath.
;;;;
;;;;   (define-transient my-push "Push"
;;;;     ("Arguments"
;;;;      ("- f" "Force with lease" "--force-with-lease")       ; a switch
;;;;      ("= r" "Receiver" "--receive-pack="))                 ; an option
;;;;     ("Push to"
;;;;      ("p" "origin" my-push-origin)))                       ; a command
;;;;
;;;;   (defun my-push-origin ()
;;;;     (magit-run (list "push" (transient-args 'my-push) "origin")))
;;;;
;;;; Adding to a shipped one is a line in a config:
;;;;
;;;;   (transient-append-suffix 'magit-commit "Create" '("x" "Commit as WIP" my-wip))
;;;;
;;;; and so is an ordinary binding under its key, `(define-key "magit" "c x"
;;;; "my-wip")', which the panel lists with the rest.

(in-package :zemacs)

(defvar *transients* (make-hash-table :test #'equal)
  "Name -> (TITLE OPTIONS GROUP...), as `define-transient' was given them.")

(defvar *transient-fired* nil
  "While a command runs that a transient ran: the transient's name and the
arguments that were on, as strings. NIL for a command run any other way.")

(defvar *transient-values* (make-hash-table :test #'equal)
  "Name -> the arguments kept with C-x s or C-x C-s.")

(defvar *transient-saved* nil
  "The ones kept with C-x C-s, as `*transient-file*' holds them: (NAME ARG...).")

(defparameter *transient-file* "~/.zemacs.d/transients.lisp"
  "Where C-x C-s in a transient keeps its arguments.")

;;; ---------------------------------------------------------------------------
;;; Definitions, and the string each is sent to Rust as

(defconstant +field+ (code-char 31))
(defconstant +record+ (code-char 30))
(defconstant +choice+ (code-char 29))

(defun %join (strings char)
  (with-output-to-string (s)
    (loop for (one . more) on strings
          do (write-string one s)
             (when more (write-char char s)))))

(defun %transient-name (x)
  (string-downcase (string x)))

(defun %transient-row (row)
  "One row of a group as a record. A string in third place is an argument for
git: a switch, or an option when it takes a value, which is when it ends in `='
or says who reads one. A symbol is a command."
  (destructuring-bind (key label what &key ((:when on)) reader choices stay) row
    (%join
     (cond ((not (stringp what))
            (list "c" key label (or on "") (%transient-name what) (if stay "stay" "")))
           ((or reader choices (char= (char what (1- (length what))) #\=))
            (list "o" key label (or on "") what
                  (if reader (%transient-name reader) "")
                  (%join choices +choice+)))
           (t (list "s" key label (or on "") what)))
     +field+)))

(defun %transient-group (group)
  (destructuring-bind (title . rows) group
    (let ((on (when (eq (first rows) :when) (pop rows) (pop rows))))
      (cons (%join (list "g" title (or on "")) +field+)
            (mapcar #'%transient-row rows)))))

(defun %transient-send (name)
  "Hand Rust the definition of NAME as it is now."
  (destructuring-bind (title options . groups) (gethash name *transients*)
    (%do "transient-define"
         (%join (cons (%join (list "t" name title
                                   (let ((f (getf options :on-open))) (if f (%transient-name f) ""))
                                   (%join (getf options :value) +choice+)
                                   (if (getf options :value-from-page) "page" ""))
                             +field+)
                      (mapcan #'%transient-group (copy-list groups)))
                +record+)
         0 0))
  (when (and (boundp '*extra-commands*) (not (member name *extra-commands* :test #'string=)))
    (push name *extra-commands*))
  name)

(defmacro define-transient (name title &body body)
  "Define the command NAME as a panel called TITLE.

BODY may begin with options: `(:value \"--arg\"...)', the arguments that are on
to start with; `(:value-from-page t)', which starts from those of the magit page
it is opened on; `(:on-open FUNCTION)', called as the panel opens. The rest are
groups, each `(TITLE ROW...)' or `(TITLE :when WORDS ROW...)', and a row is
`(KEY LABEL WHAT)':

  a string for WHAT is an argument, on or off. One ending in `=', or with
  `:choices (...)' or `:reader FUNCTION', takes a value, which is asked for.
  a symbol is a command. `:stay t' keeps the panel up after it.

KEY is spelled as `define-key' spells one: \"- f\". `:when \"rebase\"' shows a
row or a group only while that is going on, `:when \"!rebase\"' only while it is
not. A row with an empty label works and is not shown."
  (let ((options (loop while (keywordp (caar body))
                       for (key . rest) = (pop body)
                       append (list key (if (eq key :value) rest (first rest))))))
    `(progn
       (setf (gethash ,(%transient-name name) *transients*) (copy-tree '(,title ,options ,@body)))
       (%transient-send ,(%transient-name name)))))

(defun %transient-place (groups loc)
  "The group of GROUPS that LOC names, by its title or by the key of a row."
  (or (assoc loc groups :test #'string=)
      (find-if (lambda (g) (assoc loc (remove-if-not #'consp g) :test #'equal)) groups)))

(defun transient-append-suffix (name loc row)
  "Add ROW, written as in `define-transient', to the transient NAME: at the end of
the group titled LOC, or after the row whose key is LOC. A row already on that
key is replaced."
  (let* ((name (%transient-name name))
         (def (or (gethash name *transients*) (error "no transient called ~a" name))))
    (transient-remove-suffix name (first row))
    (let ((group (or (%transient-place (cddr def) loc)
                     (error "~a has no ~s to add after" name loc))))
      (if (string= (first group) loc)
          (nconc group (list row))
          (push row (cdr (member loc group :key (lambda (r) (if (consp r) (first r) r))
                                           :test #'equal)))))
    (%transient-send name)))

(defun transient-remove-suffix (name key)
  "Take the row on KEY out of the transient NAME."
  (let* ((name (%transient-name name))
         (def (gethash name *transients*)))
    (when def
      (setf (cddr def)
            (mapcar (lambda (g) (remove-if (lambda (r) (and (consp r) (equal (first r) key))) g))
                    (copy-tree (cddr def))))
      (%transient-send name))))

;;; ---------------------------------------------------------------------------
;;; What is on

(defun transient-args (name)
  "The arguments of the transient NAME for the command that is running: what was
on in its panel when the key was pressed, or what is kept for it when the command
was run some other way, with M-x for one.

Ask before a prompt and not in its callback: by then the command has returned."
  (let ((name (%transient-name name)))
    (cond ((equal name (first *transient-fired*)) (rest *transient-fired*))
          (t (multiple-value-bind (kept there) (gethash name *transient-values*)
               (if there kept (getf (second (gethash name *transients*)) :value)))))))

(defun transient-value (args option)
  "The value OPTION, \"--author=\" for one, has in ARGS, or NIL."
  (let ((n (length option)))
    (dolist (a args)
      (when (and (> (length a) n) (string= option a :end2 n))
        (return (subseq a n))))))

(defun %transient-read (arg label reader choices)
  "Ask for the value of the option ARG and switch it on. Called by the panel."
  (flet ((take (value)
           (when (and value (plusp (length value)))
             (%do "transient-set" (concatenate 'string arg value) 0 0)))
         (prompt () (concatenate 'string label ": ")))
    (cond (choices (completing-read (prompt) choices #'take))
          ((string= reader "") (read-string (prompt) #'take))
          (t (funcall (intern (string-upcase reader) :zemacs) (prompt) #'take))))
  nil)

(defun transient-label (key label)
  "Say LABEL on the row of the open panel that is on KEY. An empty one hides it."
  (%do "transient-label" (format nil "~a~c~a" key +field+ label) 0 0))

;;; ---------------------------------------------------------------------------
;;; Keeping them

(defun %transient-keep (saved foreverp)
  "Keep SAVED, a transient's name and arguments, for the session, and in
`*transient-file*' too when FOREVERP. Called by C-x s and C-x C-s."
  (setf (gethash (first saved) *transient-values*) (rest saved))
  (when foreverp
    (setf *transient-saved*
          (cons saved (remove (first saved) *transient-saved* :key #'first :test #'string=)))
    (with-open-file (out (%expand-home *transient-file*) :direction :output
                         :if-exists :supersede :external-format :utf-8)
      (format out ";;; What C-x C-s in a transient saved: (NAME ARGUMENT...).~%~{~s~%~}"
              *transient-saved*)))
  (message (format nil "~:[kept for this session~;saved~]: ~:[no arguments~;~:*~{~a~^ ~}~]"
                   foreverp (rest saved))))

(defun %transient-load ()
  "Read back what C-x C-s wrote. A file that will not read is said and left."
  (let ((path (probe-file (%expand-home *transient-file*))))
    (setf *transient-saved* nil)
    (when path
      (handler-case
          (with-open-file (in path :external-format :utf-8)
            (let ((*read-eval* nil))
              (loop for one = (read in nil)
                    while one
                    do (push one *transient-saved*)
                       (setf (gethash (first one) *transient-values*) (rest one))
                       (%do "transient-keep" (%join one +field+) 0 0))))
        (error (e) (message (format nil "~a: ~a" *transient-file* e)))))))
(%transient-load)

(dolist (name '("%transient-read" "%transient-keep"))
  (pushnew name *hidden-commands* :test #'string=))
