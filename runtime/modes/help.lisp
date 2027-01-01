;;;; Help: the user guide, the Lisp reference, every setting and the recipes, in the editor.
;;;;
;;;; What is shown is docs/*.org themselves and not a copy of them, so the help somebody
;;;; reads is the documentation the code is held to. Every top-level heading is a topic, and
;;;; a topic is a page: its contents beside it where there is room, the topics before and
;;;; after it at its foot, the links between them working. `/' looks for words in all of it.
;;;;
;;;; There is one help buffer, which is called after the topic in it, so that reading ten
;;;; topics does not leave ten buffers. Its text is the topic's org, which `SPC m z' shows.
;;;;
;;;; The state is a topic and the way here (`*help-back*'); a page is drawn from that and
;;;; nothing is kept in it. The topics of a group in the contents stand where the group
;;;; first does: `# Group:' lines in the files say which are together.

(in-package :zemacs)

;;; ---------------------------------------------------------------------------
;;; The topics

(defparameter *help-files*
  '(("guide.org") ("reference.org") ("config.org" "in a config") ("recipes.org" "as a recipe"))
  "The files of docs/ whose headings are topics of help, and what is added to a heading
of one that an earlier file has too. The guide is first: it is the user's.")

(defvar *help-topics* nil
  "What `%help-topics' read, after when each file was written.")
(defvar *help-blocks* nil "The topics that have been drawn, as (NAME . BLOCKS).")
(defvar *help-table* nil "The number of the table that the search looks in.")
(defvar *help-indexed* nil "The topics `*help-table*' has everything of.")

(defun %help-read (path after known)
  "The topics in the file at PATH, each (NAME GROUP FILE . TEXT). AFTER is added to a name
that KNOWN, a list of them, has already."
  (let ((file (file-namestring path)) (group "Help") (topics nil) (lines nil) (name nil))
    (flet ((done ()
             (when name
               (push (list* name group file (format nil "~{~a~%~}" (reverse lines))) topics))))
      (with-open-file (in path :external-format :utf-8)
        ;; What a file says before its first heading is about the file.
        (let ((next nil))
          (loop for line = (read-line in nil) while line
                do (cond ((and (> (length line) 2) (string= "* " line :end2 2))
                          (done)
                          (setf group (or next group)
                                name (subseq line 2)
                                lines (list line))
                          (when (and after (member name known :test #'string-equal))
                            (setf name (format nil "~a ~a" name after))))
                         ((eql 0 (search "# Group: " line)) (setf next (subseq line 9)))
                         (name (push line lines))))))
      (done))
    (nreverse topics)))

(defun %help-topics ()
  "Every topic of help, in the order the files have them; NIL when there are no files."
  (let* ((paths (loop for (file after) in *help-files*
                      for path = (ignore-errors (probe-file (runtime-file (concatenate 'string "../docs/" file))))
                      when path collect (list path after)))
         (stamp (mapcar (lambda (p) (ignore-errors (file-write-date (first p)))) paths)))
    (unless (and *help-topics* (equal stamp (first *help-topics*)))
      (let ((topics nil))
        (loop for (path after) in paths
              do (setf topics (append topics (%help-read path after (mapcar #'first topics)))))
        (setf *help-topics* (cons stamp topics) *help-blocks* nil *help-indexed* nil)))
    (rest *help-topics*)))

(defun %reference-sections ()
  "Every topic of help as (HEADING . TEXT), the user guide's first."
  (mapcar (lambda (topic) (cons (first topic) (cdddr topic))) (%help-topics)))

(defun %help-groups ()
  "The topics by group: ((GROUP . TOPICS) ...)."
  (let ((groups nil))
    (dolist (topic (%help-topics))
      (let ((group (assoc (second topic) groups :test #'string=)))
        (if group (push topic (cdr group)) (push (list (second topic) topic) groups))))
    (loop for (group . topics) in (nreverse groups) collect (cons group (reverse topics)))))

(defun %help-in-order ()
  "The topics as the contents have them, which is where `]' and `[' go."
  (loop for (nil . topics) in (%help-groups) append topics))

(defun %help-find (words)
  "The topic WORDS is the name of, or the first with them in its name, or NIL."
  (let ((topics (%help-topics)))
    (or (assoc words topics :test #'string-equal)
        (find-if (lambda (topic) (search words (first topic) :test #'char-equal)) topics))))

(defun %help-blocks (topic)
  "What is under TOPIC, as `doc-blocks' has it."
  (cdr (or (assoc (first topic) *help-blocks* :test #'string=)
           (first (push (cons (first topic) (doc-blocks (cdddr topic) :org)) *help-blocks*)))))

(defun %help-parts (topic)
  "The names of the headings inside TOPIC."
  (loop for block in (%help-blocks topic)
        when (and (eq (first block) :heading) (= (second block) 2))
          collect (doc-words (third block))))

;;; ---------------------------------------------------------------------------
;;; Where the reader is

(defvar *help-topic* nil "The name of the topic on show, or that was before the search.")
(defvar *help-view* nil "What the page is: `:topic', or `:search' for what was found.")
(defvar *help-back* nil "Where the reader was before, newest first: (NAME . SCROLL).")
(defvar *help-on* nil "Where the reader went back from, the same way.")
(defvar *help-from* nil "Where the reader was when they began to search, the same way.")

(defun %help-buffer-p (name) (eql 0 (search "*help: " name)))

(defun %help-open ()
  "Go to the help buffer, in the window it has or in one to the right of this."
  (let ((shown (find-if #'%help-buffer-p (window-list) :key #'second))
        ;; `buffer-list' marks one that has changed, which is part of no name.
        (have (find-if #'%help-buffer-p (buffer-list))))
    (if shown (select-window (first shown)) (split-window-right))
    (unless have (setf *help-view* nil))
    (create-buffer (if have (subseq have 0 (or (search " [+]" have) (length have))) "*help: *"))))

(defun %help-here ()
  "Where the reader is, for `*help-back*', or NIL."
  (case *help-view*
    (:topic (cons *help-topic* (or (ignore-errors (scene-scroll)) 0)))
    (:search *help-from*)))

(defun %help-go (name &key part mark (to 0))
  "Show the topic NAME in the help buffer: from PART of it on, or with MARK of it lit, or
scrolled by TO."
  (let ((topic (%help-find name)))
    ;; What was typed would be carried over to the next page's field.
    (when (eq *help-view* :search) (scene-set))
    (setf *help-topic* (first topic) *help-view* :topic *help-from* nil)
    (with-inhibited-read-only (replace-region 0 (point-max) (cdddr topic)))
    (goto-char 0)
    (unless (derived-mode-p 'help-mode) (help-mode))
    (scene-set (%help-page topic mark))
    (scene-scroll to)
    (scene-goto (%help-entry *help-topic*))
    (cond (mark (scene-goto "mark" 6))
          (part (scene-goto part)))
    ;; Last, so that the buffer is never called after a topic it does not show yet.
    (rename-buffer (format nil "*help: ~a*" *help-topic*))
    ;; Typed while the page before this one was still up, which told that page of it.
    (%help-typed (or (scene-text) "")))
  nil)

(defun %help-visit (name &rest where)
  "`%help-go' there, keeping the way back."
  (let ((here (%help-here))) (when here (push here *help-back*)))
  (setf *help-on* nil)
  (apply #'%help-go name where))

(defun help (&optional topic)
  "Show help on TOPIC beside what you are reading: a topic's name, or a word of it, or any
words that are somewhere in the text. Without one, type what you are looking for.
j/k and C-d/C-u scroll, / searches, ] and [ go to the next topic and the one before, l goes
back, and q closes it. SPC m z shows the text."
  (cond ((null (%help-topics)) (message "help: cannot find docs/guide.org"))
        (t (%help-open)
           (cond ((or (null topic) (string= topic "")) (%help-search ""))
                 ((%help-find topic) (%help-visit topic))
                 (t (%help-search topic)))
           (message "/ search  ] next  q close"))))

;;; ---------------------------------------------------------------------------
;;; A topic, as a page

(defun %help-entry (name)
  "What the line of the contents for the topic NAME is called on the page."
  (concatenate 'string "topic " name))

(defun %help-contents (current)
  "The nodes of the list of every topic, CURRENT with its parts under it."
  (loop for (group . topics) in (%help-groups)
        collect (block :pad '(12 8 3 8) (ui-label group :bold t :face "heading-3"))
        append (loop for topic in topics
                     collect (if (eq topic current)
                                 ;; One part of the page, so that all of it is in sight.
                                 (apply #'block :name (%help-entry (first topic)) :width :fill :gap 1
                                        (%help-line (first topic) nil)
                                        (loop for part in (%help-parts topic)
                                              collect (block :width :fill :pad '(2 8 2 20) :corners :control :goto part
                                                             (ui-label part :size 94 :face "secondary"))))
                                 (let ((name (first topic)))
                                   (%help-line name (lambda () (%help-visit name))))))))

(defun %help-line (name does)
  "The line of the contents for the topic NAME, which the reader is on when it DOES nothing."
  (block :width :fill :pad '(3 8) :corners :control :tag does :background (unless does "region")
         (ui-label name :bold (not does) :face (if does "secondary" "accent"))))

(defun %help-beside (topic by)
  "The topic BY places after TOPIC in the contents, or NIL."
  (let* ((topics (%help-in-order))
         (at (+ by (position topic topics :test #'eq))))
    (when (<= 0 at (1- (length topics))) (nth at topics))))

(defun %help-bar (&rest where)
  "The header of every page of help: WHERE the reader is, and the field that `/' goes to.
It is on a topic's page too, so that what is typed straight after the `/' is typed there:
see `ui-keys'."
  (ui-bar where
          (ui-space)
          (when *help-back*
            (ui-button nil :icon "chevron-left" :kind :quiet :help "Back (l)" :tag #'help-back))
          (block :width 220 :above 480 (ui-field))
          (block :width :fill :below 480 (ui-field))
          (ui-button nil :icon "cross" :kind :quiet :help "Close (q)" :tag #'help-quit)))

(defun %help-page (topic mark)
  "TOPIC as a page, with MARK of it lit."
  (let* ((*doc-follow* #'%help-follow)
         (keys (%help-keys))
         (*doc-code* (lambda (words)
                       (when (%help-key-p words)
                         (let ((command (gethash words keys)))
                           (list* :ground :key :bold t
                                  (when command
                                    (list :tag (scene-tag (lambda () (%help-say-key words command))))))))))
         (before (%help-beside topic -1)) (after (%help-beside topic 1)))
    (apply #'ui-page
           :header (%help-bar (block :dir :row :gap 8 :above 640
                                     (ui-label (second topic) :face "tertiary")
                                     (ui-label "›" :face "tertiary"))
                              ;; The tab and the page's own title say it where there is
                              ;; no room here.
                              (block :above 480 (ui-label (first topic) :bold t)))
           :placeholder "Search help" :on-type #'%help-typed
           :aside (%help-contents topic)
           (append (doc-nodes (%help-blocks topic) :mark mark)
                   (list (ui-divider)
                         (ui-row (if before
                                     (ui-button (first before) :icon "chevron-left" :key "[" :kind :quiet
                                                               :tag #'help-previous)
                                     (ui-space))
                                 (ui-space)
                                 (when after
                                   (ui-button (first after) :icon "chevron-right" :key "]" :kind :quiet
                                                            :tag #'help-next))))))))

(defun %help-follow (target)
  "What a link to TARGET does, as a function, or NIL for one that goes nowhere."
  (flet ((to (heading)
           (let ((topic (assoc heading (%help-topics) :test #'string-equal)))
             (if topic
                 (lambda () (%help-visit (first topic)))
                 ;; A heading inside a topic: this one's if it has it.
                 (lambda ()
                   (let* ((has (lambda (topic) (member heading (%help-parts topic) :test #'string-equal)))
                          (here (%help-find *help-topic*))
                          (topic (if (funcall has here) here (find-if has (%help-topics)))))
                     (cond ((null topic) (message (format nil "help: nothing is called ~a" heading)))
                           ((eq topic here) (scene-goto (first (funcall has here))))
                           (t (%help-visit (first topic) :part (first (funcall has topic)))))))))))
    (cond ((eql 0 (search "http" target)) (lambda () (browse-url target)))
          ((eql 0 (search "*" target)) (to (subseq target 1)))
          ((eql 0 (search "file:" target))
           (let* ((at (search "::" target))
                  (file (subseq target 5 at))
                  (first (find file (%help-topics) :key #'third :test #'string=)))
             (cond ((and at (> (length target) (+ at 3)) (char= (char target (+ at 2)) #\*))
                    (to (subseq target (+ at 3))))
                   (first (lambda () (%help-visit (first first))))
                   ;; A document that is not help, for somebody working on the editor.
                   (t (let ((path (ignore-errors (probe-file (runtime-file (concatenate 'string "../docs/" file))))))
                        (when path (lambda () (find-file (namestring path))))))))))))

(defun %help-key-p (words)
  "Whether WORDS, written as code, are the name of a key: `SPC f f', `C-x s', `<tab>', `g'."
  (and (string/= words "")
       (every (lambda (key)
                (or (= (length key) 1)
                    (member key '("SPC" "RET" "TAB" "S-TAB" "ESC" "Esc" "DEL" "Enter" "Backspace") :test #'string=)
                    (and (char= (char key 0) #\<) (char= (char key (1- (length key))) #\>))
                    ;; A modifier and a key: `M-x', `C-<up>'.
                    (and (> (length key) 2) (find (char key 0) "CMSA") (char= (char key 1) #\-)
                         (%help-key-p (subseq key 2)))
                    (char= (char key 0) (code-char #x2318))))
              (remove "" (split-string words #\Space) :test #'string=))))

(defun %help-keys ()
  "What each key of Normal runs, by the way help writes it."
  (let ((table (make-hash-table :test #'equal)))
    (loop for (mode keys command) in (key-bindings)
          when (string= mode "normal")
            do (setf (gethash keys table) command)
               (when (string= keys "<ret>") (setf (gethash "RET" table) command)))
    table))

(defun %help-say-key (key command)
  "Say what KEY does, which is COMMAND."
  (let* ((symbol (find-symbol (string-upcase command) :zemacs))
         (doc (and symbol (fboundp symbol) (ignore-errors (documentation symbol 'function)))))
    (message (format nil "~a runs ~a~@[: ~a~]" key command (and doc (%first-line doc))))))

;;; ---------------------------------------------------------------------------
;;; Looking for words

(defun %help-summary (topic)
  "The first sentence of TOPIC."
  (let* ((para (find :para (%help-blocks topic) :key #'first))
         (words (if para (doc-words (second para)) ""))
         (end (search ". " words)))
    (if end (subseq words 0 (1+ end)) words)))

(defun %help-rows (topic)
  "The rows of TOPIC for the search: (GUIDE NAME TEXT OF BESIDE TOPIC KIND MARK). GUIDE is the
name of a topic of the user's guide, which are found first, NAME that of another topic or
of a part of one, and OF the part that other words are in. MARK is as `doc-nodes' takes it."
  (let ((name (first topic)) (part nil) (rows nil))
    (flet ((add (text mark &optional title)
             (push (list "" (or title "") (substitute #\Space #\Newline text)
                         (if title "" (or part name)) (if (or part title) name (second topic))
                         name (if title "part" "text") (prin1-to-string mark))
                   rows)))
      (loop for block in (rest (%help-blocks topic))
            for n from 1
            do (case (first block)
                 (:heading (let ((words (doc-words (third block))))
                             (when (= (second block) 2) (setf part words))
                             (add "" n words)))
                 (:para (add (doc-words (second block)) n))
                 (:code (add (third block) n))
                 (:quote (add (%doc-plain (second block)) n))
                 (:list (loop for (nil . blocks) in (second block)
                              for i from 0
                              do (add (%doc-plain blocks) (cons n i))))
                 (:table (loop for row in (third block)
                               for i from 0
                               do (add (format nil "~{~a~^  ~}" (mapcar #'doc-words row)) (cons n i)))))))
    (cons (%help-row topic (%help-summary topic)) (nreverse rows))))

(defun %help-row (topic summary)
  "The row that TOPIC itself is found by."
  (destructuring-bind (name group file . text) topic
    (declare (ignore text))
    (let ((guide (string= file "guide.org")))
      (list (if guide name "") (if guide "" name) summary "" group name "topic" "nil"))))

(defun %help-index ()
  "The number of the table of everything there is to find. The topics' names are in it at
once, so that there is somewhere to type, and the rest as soon as it has been read."
  (let ((topics (%help-topics)))
    (unless (eq *help-indexed* topics)
      (setf *help-indexed* nil
            *help-table* (scene-table (mapcar (lambda (topic) (%help-row topic "")) (%help-in-order)) *help-table*)))
    *help-table*))

(defun %help-fill ()
  "Read the rest of the index, if that has not been done."
  (let ((topics (%help-topics)))
    (unless (eq *help-indexed* topics)
      (scene-table (let ((rows (mapcar #'%help-rows (%help-in-order))))
                     (append (mapcar #'first rows) (mapcan #'rest rows)))
                   *help-table*)
      (setf *help-indexed* topics))))

(defun %help-pick (row)
  "Go to ROW of what was found."
  (destructuring-bind (topic kind mark) (nthcdr 5 (scene-row *help-table* row))
    (if (string= kind "topic")
        (%help-visit topic)
        (%help-visit topic :mark (read-from-string mark)))))

(defvar *help-typed* nil "Whether the page of the search is one of something typed.")

(defun %help-typed (words)
  "The reader has typed WORDS. Rust keeps the page to what has them; what comes from here
is only which page it is: with nothing typed yet it is a topic's, or the list of them."
  (let ((typed (string/= words "")))
    (when (if (eq *help-view* :topic) typed (not (eq *help-typed* typed)))
      (%help-search words t))))

(defun %help-search (typed &optional again)
  "Show what there is, or what of it has TYPED in it. AGAIN is for when that is what the
reader is typing: the page has it then, and may have more by now."
  (when (eq *help-view* :topic) (setf *help-from* (%help-here)))
  (setf *help-typed* (string/= typed "") *help-view* :search)
  (let ((columns (list (list 230 (list (cell 0 :bold t) (cell 1 :bold t) (cell 3 :face "secondary")))
                       (list :fill (cell 2 :around "accent" :face (if *help-typed* "text" "secondary")))
                       (list 190 (cell 4 :face "tertiary") :above 760))))
    (unless (derived-mode-p 'help-mode) (help-mode))
    (scene-set
     (ui-page :width :fill :pad '(6 10) :gap 0 :placeholder "Search help" :select 0
              :typing t :typed (if again "" typed)
              :on-type #'%help-typed
              :header (%help-bar (ui-label (if *help-typed* "Found" "Every topic") :bold t)
                                 (text (tally-run :face "tertiary")))
              (ui-list (%help-index) columns
                       :search '(0 1 2 3) :keep (unless *help-typed* '((6 "topic"))) :tag #'%help-pick)
              (block :when-empty t :width :fill
                     (ui-empty "search" "Nothing in help has those words" "Fewer of them may find it."))))
    (%help-fill))
  nil)

;;; ---------------------------------------------------------------------------
;;; Commands

(defun help-next ()
  "Go to the next topic of help."
  (let ((topic (%help-beside (%help-find *help-topic*) 1)))
    (if topic (%help-visit (first topic)) (message "help: that is the last topic"))))

(defun help-previous ()
  "Go to the topic of help before this one."
  (let ((topic (%help-beside (%help-find *help-topic*) -1)))
    (if topic (%help-visit (first topic)) (message "help: that is the first topic"))))

(defun help-back ()
  "Go back to what you were reading in help before this."
  (cond ((%help-leave-search))
        ((null *help-back*) (message "help: that is where you began"))
        (t (push (%help-here) *help-on*)
           (destructuring-bind (name . to) (pop *help-back*) (%help-go name :to to)))))

(defun help-forward ()
  "Go again to where you went back from in help."
  (if *help-on*
      (progn (push (%help-here) *help-back*)
             (destructuring-bind (name . to) (pop *help-on*) (%help-go name :to to)))
      (message "help: you have not gone back from anything")))

(defun %help-leave-search ()
  "Go back to what was on show before the search, and answer whether there was that."
  (when (and (eq *help-view* :search) *help-from*)
    (destructuring-bind (name . to) *help-from* (%help-go name :to to))
    t))

(defun help-quit ()
  "Close help, or the search and go back to the topic you were reading."
  (cond ((%help-leave-search))
        ((rest (window-list)) (delete-window))
        (t (kill-buffer)))
  nil)

(defun help-toggle-text ()
  "Show this topic's text, to search and copy from, or the page again."
  (if (derived-mode-p 'help-text-mode)
      (%help-go *help-topic*)
      (progn (scene-set) (help-text-mode))))

(defun help-help ()
  "Open the help on help."
  (help "Help"))

;;; The commands that go from topic to topic, in both halves of the mode.
(define-derived-mode help-mode nil)
(define-derived-mode help-text-mode org-mode)

(ui-keys "help-mode")
(loop for (key command) on '("s" "scene-search" "]" "help-next" "[" "help-previous"
                             "n" "help-next" "p" "help-previous" "l" "help-back" "r" "help-forward"
                             "q" "help-quit" "SPC m ?" "help-help"
                             "SPC m z" "help-toggle-text")
      by #'cddr
      do (define-mode-key 'help-mode key command))
(define-mode-key 'help-text-mode "SPC m z" "help-toggle-text")

(when (boundp '*hidden-commands*)
  (dolist (n '("help-next" "help-previous" "help-back" "help-forward"
               "help-quit" "help-toggle-text" "help-mode" "help-text-mode"))
    (pushnew n *hidden-commands* :test #'string=)))
