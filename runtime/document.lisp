;;;; Written text on a page: Markdown and org, read into blocks and drawn as widgets.
;;;;
;;;; Help is org and Claude answers in Markdown, and a page shows both the same way, so
;;;; the reading and the drawing are two halves that meet in a list:
;;;;
;;;;   (doc-blocks TEXT :org)        -> ((:heading 2 ("Moving")) (:para ("Press " (:code "j"))) ...)
;;;;   (doc-nodes BLOCKS)            -> what a `ui-page' takes
;;;;
;;;; The first half knows two grammars and no widget, the second one knows the widgets and
;;;; no grammar. What either gets wrong can be seen in the list between them, which is also
;;;; what the tests look at.
;;;;
;;;; This is not `modes/org-frozen.lisp', which shows an org *file* as the document it is:
;;;; that one draws equations, figures and drawers, is a page to print, and reads the
;;;; buffer. This one is for a string, on a page of an application.
;;;;
;;;; BLOCKS are
;;;;
;;;;   (:heading LEVEL INLINES)   (:para INLINES)   (:rule)   (:quote BLOCKS)
;;;;   (:code LANGUAGE TEXT)      (:list ((MARKER . BLOCKS) ...))
;;;;   (:table HEAD-ROWS ROWS), a row being a list of INLINES
;;;;
;;;; and INLINES are strings and
;;;;
;;;;   (:code STRING) (:bold . INLINES) (:italic . INLINES) (:link TARGET . INLINES)

(in-package :zemacs)

;;; ---------------------------------------------------------------------------
;;; Words

(defun %doc-special (text from marks)
  "Where the first of MARKS, a string, is in TEXT from FROM on, or NIL.

A search for each and not a loop over the characters: the image runs this file as it
reads it, and nearly all of a text is none of them."
  (let ((best nil))
    (loop for c across marks
          do (let ((at (position c text :start from :end best)))
               (when at (setf best at))))
    best))

(defun %doc-url-end (text from)
  "Where the address that begins at FROM in TEXT ends. A full stop after one is the
sentence's."
  (let ((end (or (position-if (lambda (c) (find c '(#\Space #\Tab #\Newline #\) #\] #\> #\< #\"))) text :start from)
                 (length text))))
    (loop while (and (> end from) (find (char text (1- end)) ".,;:!?'*_")) do (decf end))
    end))

(defun %doc-markdown-inlines (text)
  "TEXT, a paragraph of Markdown, as inlines. A mark with no partner is itself, which is
what an answer that is still arriving is full of."
  (let ((out nil) (from 0) (i 0) (n (length text)))
    (labels ((plain (end) (when (< from end) (push (subseq text from end) out)))
             (word-at (at) (and (<= 0 at (1- n)) (alphanumericp (char text at))))
             (closed (mark at)
               ;; Where MARK closes what it opened just before AT. Not round a space,
               ;; which tells `a * b' from *emphasis*, nor in a word, for a_name_of_it.
               (let ((wide (length mark)))
                 (when (and (< at n) (char/= (char text at) #\Space)
                            (not (and (char= (char mark 0) #\_) (word-at (- at wide 1)))))
                   (loop for end = (search mark text :start2 (1+ at)) then (search mark text :start2 (1+ end))
                         while end
                         when (and (char/= (char text (1- end)) #\Space)
                                   (not (and (char= (char mark 0) #\_) (word-at (+ end wide)))))
                           return end))))
             (take (start end thing) (plain start) (push thing out) (setf i end from end)))
      (loop
        (let ((at (%doc-special text i "`*_[\\h~")))
          (when (null at) (return))
          (setf i at)
          (let ((c (char text i)))
            (or
             (case c
               (#\` (let* ((wide (- (or (position #\` text :start i :test #'char/=) n) i))
                           (mark (subseq text i (+ i wide)))
                           (end (search mark text :start2 (+ i wide))))
                      (when end
                        (let ((code (subseq text (+ i wide) end)))
                          ;; Double marks are for code with one in it, spaced off.
                          (take i (+ end wide)
                                (list :code (if (and (> wide 1) (string/= (string-trim " " code) ""))
                                                (string-trim " " code)
                                                code))))
                        t)))
               ((#\* #\_)
                (let* ((double (and (< (1+ i) n) (char= (char text (1+ i)) c)))
                       (mark (make-string (if double 2 1) :initial-element c))
                       (start (+ i (length mark)))
                       (end (closed mark start)))
                  (cond (end
                         (take i (+ end (length mark))
                               (cons (if double :bold :italic)
                                     (%doc-markdown-inlines (subseq text start end))))
                         t)
                        ;; Both of them, or the second would be taken for a single one.
                        (double (incf i 2) t))))
               (#\~ (when (eql (search "~~" text :start2 i) i)
                      (let ((end (closed "~~" (+ i 2))))
                        (when end
                          (plain i)
                          (dolist (x (%doc-markdown-inlines (subseq text (+ i 2) end))) (push x out))
                          (setf i (+ end 2) from i)
                          t))))
               (#\[ (let* ((mid (search "](" text :start2 i))
                           (end (and mid (position #\) text :start mid))))
                      (when (and end (not (find #\[ text :start (1+ i) :end mid)))
                        (take i (1+ end)
                              (list* :link (subseq text (+ mid 2) end)
                                     (%doc-markdown-inlines (subseq text (1+ i) mid))))
                        t)))
               (#\\ (when (and (< (1+ i) n) (find (char text (1+ i)) "\\`*_{}[]()#+-.!|~<>"))
                      (plain i)
                      (setf from (1+ i) i (+ i 2))
                      t))
               (#\h (when (and (not (word-at (1- i)))
                               (or (eql (search "https://" text :start2 i) i)
                                   (eql (search "http://" text :start2 i) i)))
                      (let* ((end (%doc-url-end text i)) (url (subseq text i end)))
                        (take i end (list :link url url))
                        t))))
             (incf i)))))
      (plain n))
    (nreverse out)))

(defun %doc-org-inlines (text)
  "TEXT, a paragraph of org, as inlines: org-modern's scanner says where the markup is, so
that it is the same in a file and here."
  (let ((out nil) (from 0))
    (loop for (a b kind) in (%org-modern-inline text 0)
          do (let* ((piece (subseq text a b))
                    (inside (and (> (length piece) 2) (subseq piece 1 (1- (length piece)))))
                    (link (and (eq kind :link) (%org-link-parts piece)))
                    (thing (cond (link (list* :link (car link)
                                              (if (string= (car link) (cdr link))
                                                  (list (cdr link))
                                                  (%doc-org-inlines (cdr link)))))
                                 ((not (and inside (eq kind :emphasis))) nil)
                                 (t (case (char piece 0)
                                      ((#\= #\~) (list :code inside))
                                      (#\* (cons :bold (%doc-org-inlines inside)))
                                      (#\/ (cons :italic (%doc-org-inlines inside))))))))
               (when thing
                 (when (< from a) (push (subseq text from a) out))
                 (push thing out)
                 (setf from b))))
    (when (< from (length text)) (push (subseq text from) out))
    (nreverse out)))

(defun doc-words (inlines)
  "INLINES as the words in them and nothing else."
  (with-output-to-string (out)
    (labels ((walk (x)
               (cond ((stringp x) (write-string x out))
                     ((eq (first x) :link) (mapc #'walk (cddr x)))
                     (t (mapc #'walk (rest x))))))
      (mapc #'walk inlines))))

;;; ---------------------------------------------------------------------------
;;; Blocks

(defun %doc-indent (line)
  "How many spaces LINE begins with; all of it for one of nothing else."
  (or (position #\Space line :test #'char/=) (length line)))

(defun %doc-cut (line n)
  "LINE without as much of its first N spaces as it has."
  (subseq line (min n (%doc-indent line))))

(defun %doc-item (line org)
  "(MARKER COLUMN) when LINE is an item of a list, COLUMN being where its words begin."
  (let* ((at (%doc-indent line))
         (gap (or (position #\Space line :start at) (length line)))
         (wide (- gap at))
         (c (and (plusp wide) (char line at))))
    (when (and c (or (< gap (length line)) (= wide 1))
               (if (= wide 1)
                   (or (find c "-+") (and (char= c #\*) (or (not org) (plusp at))))
                   (and (digit-char-p c) (find (char line (1- gap)) ".)")
                        (every #'digit-char-p (subseq line at (1- gap))))))
      (list (if (= wide 1) "-" (subseq line at gap))
            (min (length line) (or (position #\Space line :start gap :test #'char/=) (length line)))))))

(defun %doc-heading (words org)
  "(LEVEL TEXT) when WORDS, a line, is a heading."
  (let* ((mark (if org #\* #\#))
         (level (or (position mark words :test #'char/=) 0)))
    (when (and (plusp level) (or org (<= level 6))
               (< level (length words)) (char= (char words level) #\Space))
      (list level (string-trim (if org " " " #") (subseq words level))))))

(defun %doc-rule-p (words org)
  "Whether WORDS, a line, is one across the page."
  (let ((marks (remove #\Space words)))
    (and (>= (length marks) (if org 5 3))
         (find (char marks 0) (if org "-" "-*_"))
         (every (lambda (c) (char= c (char marks 0))) marks))))

(defun %doc-fence (words org)
  "What closes the listing that WORDS, a line, opens, and the rest of that line."
  (if org
      (when (and (> (length words) 8) (string-equal "#+begin_" words :end2 8))
        (let ((end (or (position #\Space words) (length words))))
          (values (concatenate 'string "#+end_" (subseq words 8 end)) (string-trim " " (subseq words end)))))
      (when (and (>= (length words) 3) (or (string= "```" words :end2 3) (string= "~~~" words :end2 3)))
        (let ((wide (or (position (char words 0) words :test #'char/=) (length words))))
          (values (subseq words 0 wide) (string-trim " " (subseq words wide)))))))

(defun %doc-table-rule-p (words)
  "Whether WORDS, a line, is the one under the titles of a table."
  (and (find #\- words) (find #\| words)
       (every (lambda (c) (find c "|-:+ ")) words)))

(defun %doc-begins-p (line org)
  "Whether LINE is not more of the paragraph above it."
  (let ((words (string-left-trim " " line)))
    (or (string= words "")
        (and (%doc-heading (if org line words) org) t)
        (and (%doc-fence words org) t)
        (%doc-rule-p words org)
        (char= (char words 0) #\|)
        (and (not org) (char= (char words 0) #\>))
        (and org (char= (char words 0) #\#) (or (= (length words) 1) (find (char words 1) " +")))
        (let ((item (%doc-item line org)))
          ;; A year at the start of a line of Markdown is not the item by that number.
          (and item (or org (string= (first item) "-") (string= (first item) "1.")))))))

(defun %doc-cells (line)
  "The cells of a row of a table, a bar after a backslash being one of its characters."
  (let ((line (string-trim " " line)) (cells nil) (from 0) (i 0))
    (when (and (plusp (length line)) (char= (char line 0) #\|)) (setf from 1 i 1))
    (loop for at = (position #\| line :start i)
          while at
          do (if (and (plusp at) (char= (char line (1- at)) #\\))
                 (setf i (1+ at))
                 (progn (push (subseq line from at) cells) (setf from (1+ at) i from))))
    (when (string/= (string-trim " " (subseq line from)) "") (push (subseq line from) cells))
    (flet ((unbarred (c)
             ;; `\\|' is one character of a cell, and only there.
             (loop for at = (search "\\|" c) while at
                   do (setf c (concatenate 'string (subseq c 0 at) (subseq c (1+ at)))))
             (string-trim " " c)))
      (mapcar #'unbarred (nreverse cells)))))

(defun doc-blocks (text syntax)
  "TEXT as blocks: see the top of runtime/document.lisp. SYNTAX is `:markdown' or `:org'.
Nothing is refused: what is not a block of another kind is a paragraph, and a listing
that is never closed goes on to the end, which is what one that is still arriving does."
  (let ((org (eq syntax :org)))
    (%doc-read (mapcar (lambda (line) (string-right-trim '(#\Space #\Tab #\Return) (substitute #\Space #\Tab line)))
                       (split-string text #\Newline))
               org)))

(defun %doc-inlines (text org)
  (if org (%doc-org-inlines text) (%doc-markdown-inlines text)))

(defun %doc-read (lines org)
  "LINES as blocks."
  (let ((out nil))
    (loop while lines
          do (let* ((line (first lines)) (at (%doc-indent line)) (words (subseq line at)))
               (multiple-value-bind (fence language) (%doc-fence words org)
                 (let ((heading (%doc-heading (if org line words) org))
                       (item (%doc-item line org)))
                   (cond
                     ((string= words "") (pop lines))
                     (fence
                      (pop lines)
                      (let* ((end (position-if (lambda (l) (string-equal (string-trim " " l) fence)) lines))
                             (body (mapcar (lambda (l) (%doc-cut l at)) (subseq lines 0 end))))
                        (setf lines (when end (nthcdr (1+ end) lines)))
                        (push (cond ((and org (string-equal fence "#+end_quote")) (list :quote (%doc-read body org)))
                                    (t (list :code (first (split-string language #\Space))
                                             (format nil "~{~a~^~%~}"
                                                     ;; Org's comma, for a line that would
                                                     ;; be one of its own.
                                                     (if org
                                                         (mapcar (lambda (l) (if (and (> (length l) 1) (char= (char l 0) #\,)
                                                                                      (find (char l 1) "*#,"))
                                                                                 (subseq l 1)
                                                                                 l))
                                                                 body)
                                                         body)))))
                              out)))
                     (heading
                      (pop lines)
                      (push (list :heading (first heading) (%doc-inlines (second heading) org)) out))
                     ((%doc-rule-p words org) (pop lines) (push (list :rule) out))
                     ((or (char= (char words 0) #\|)
                          (and (not org) (rest lines) (find #\| words) (%doc-table-rule-p (string-trim " " (second lines)))))
                      (let* ((end (or (position-if-not (lambda (l) (find #\| l)) lines) (length lines)))
                             (rows (subseq lines 0 end))
                             (rule (position-if #'%doc-table-rule-p rows))
                             (read (lambda (row) (mapcar (lambda (c) (%doc-inlines c org)) (%doc-cells row)))))
                        (setf lines (nthcdr end lines))
                        (push (list :table
                                    (mapcar read (subseq rows 0 (or rule 0)))
                                    (mapcar read (remove-if #'%doc-table-rule-p (if rule (nthcdr rule rows) rows))))
                              out)))
                     ((and (not org) (char= (char words 0) #\>))
                      (let ((end (or (position-if-not (lambda (l) (and (string/= l "") (char= (char (string-left-trim " " l) 0) #\>)))
                                                      lines)
                                     (length lines))))
                        (push (list :quote (%doc-read (mapcar (lambda (l) (%doc-cut (subseq (string-left-trim " " l) 1) 1))
                                                              (subseq lines 0 end))
                                                      org))
                              out)
                        (setf lines (nthcdr end lines))))
                     (item
                      (multiple-value-bind (items rest) (%doc-items lines org)
                        (push (list :list items) out)
                        (setf lines rest)))
                     ;; A comment or a keyword of org's: a line about the text.
                     ((and org (%doc-begins-p line org)) (pop lines))
                     (t
                      (let* ((end (or (position-if (lambda (l) (%doc-begins-p l org)) (rest lines))
                                      (length (rest lines))))
                             (mine (subseq lines 0 (1+ end))))
                        (push (list :para (%doc-inlines (format nil "~{~a~^ ~}"
                                                                (mapcar (lambda (l) (string-trim " " l)) mine))
                                                        org))
                              out)
                        (setf lines (nthcdr (1+ end) lines)))))))))
    (nreverse out)))

(defun %doc-items (lines org)
  "The items LINES begin with, each (MARKER . BLOCKS), and the lines after them."
  (let* ((first-at (%doc-indent (first lines))) (items nil))
    (loop
      (let* ((line (first lines)) (item (and line (%doc-item line org))))
        ;; Another list, or the words after this one. Markdown may set the same list in
        ;; by a space or two more or less.
        (when (or (null item) (< (%doc-indent line) first-at) (>= (%doc-indent line) (+ first-at 2)))
          (return))
        (destructuring-bind (marker column) item
          (pop lines)
          (let ((mine (list (subseq line column))) (blank nil))
            (loop while lines
                  do (let* ((next (first lines)) (in (%doc-indent next)))
                       (cond ((string= next "") (setf blank t))
                             ;; Under its words, or a line of them that was not set in.
                             ((> in first-at))
                             ((and (not blank) (not (%doc-begins-p next org)) (not (%doc-item next org))))
                             (t (return)))
                       (when (string/= next "") (setf blank nil))
                       (push (%doc-cut next column) mine)
                       (pop lines)))
            (push (cons marker (%doc-read (nreverse mine) org)) items)))))
    (values (nreverse items) lines)))

(defun %doc-plain (blocks)
  "The words in BLOCKS, on one line."
  (format nil "~{~a~^ ~}"
          (loop for block in blocks
                append (ecase (first block)
                         (:heading (list (doc-words (third block))))
                         (:para (list (doc-words (second block))))
                         (:code (list (third block)))
                         (:quote (list (%doc-plain (second block))))
                         (:list (mapcar (lambda (item) (%doc-plain (rest item))) (second block)))
                         (:table (loop for row in (append (second block) (third block))
                                       append (mapcar #'doc-words row)))
                         (:rule nil)))))

;;; ---------------------------------------------------------------------------
;;; On the page

(defvar *doc-follow* nil
  "What a link does while `doc-nodes' draws: a function of its target that answers a
function to call when it is clicked, or NIL for a link that is only words.")

(defvar *doc-code* (constantly nil)
  "How words written as code look: a function of them that answers a plist of a `run''s
keywords, or NIL for the ordinary way. What is a key and not code is for the page to say.")

(defun doc-key-p (words)
  "Whether WORDS, written as code, are the name of a key: `SPC f f', `C-x s', `<tab>', `g'."
  (and (string/= words "")
       (every (lambda (key)
                (or (= (length key) 1)
                    (member key '("SPC" "RET" "TAB" "S-TAB" "ESC" "Esc" "DEL" "Enter" "Backspace") :test #'string=)
                    (and (char= (char key 0) #\<) (char= (char key (1- (length key))) #\>))
                    ;; A modifier and a key: `M-x', `C-<up>'.
                    (and (> (length key) 2) (find (char key 0) "CMSA") (char= (char key 1) #\-)
                         (doc-key-p (subseq key 2)))
                    (char= (char key 0) (code-char #x2318))))
              (remove "" (split-string words #\Space) :test #'string=))))

(defun doc-runs (inlines &rest style)
  "INLINES as `run's in STYLE, a plist of a `run''s keywords."
  (let ((out nil))
    (labels ((with (style &rest more)
               (loop for (k v) on more by #'cddr do (setf style (list* k v (let ((s (copy-list style))) (remf s k) s))))
               style)
             (walk (x style)
               (if (stringp x)
                   (push (apply #'run x style) out)
                   (case (first x)
                     (:code (push (apply #'run (second x)
                                         (apply #'with style :family :mono
                                                (or (funcall *doc-code* (second x)) '(:ground :code))))
                                  out))
                     (:bold (dolist (y (rest x)) (walk y (with style :bold t))))
                     (:italic (dolist (y (rest x)) (walk y (with style :italic t))))
                     (:link (let ((does (and *doc-follow* (funcall *doc-follow* (second x)))))
                              (dolist (y (cddr x))
                                (walk y (if does (with style :face "link" :tag (scene-tag does)) style)))))))))
      (dolist (x inlines) (walk x style)))
    (nreverse out)))

(defparameter *doc-languages*
  '(("py" "python") ("python3" "python") ("js" "javascript") ("jsx" "javascript") ("ts" "javascript")
    ("typescript" "javascript") ("rs" "rust") ("c++" "cpp") ("cc" "cpp") ("h" "c") ("elisp" "lisp")
    ("emacs-lisp" "lisp") ("common-lisp" "lisp") ("commonlisp" "lisp") ("cl" "lisp") ("scheme" "lisp")
    ("yml" "yaml") ("sh" "bash") ("shell" "bash") ("zsh" "bash"))
  "What a listing is said to be in, and what the highlighter calls that.")

(defun doc-copy (text)
  "Put TEXT on the clipboard, saying how much it was."
  (%do "set-register" text 0 0) ; which is the clipboard too
  (message (format nil "copied ~d line~:p" (1+ (count #\Newline (string-right-trim '(#\Newline) text))))))

(defun %doc-listing (language code)
  "CODE as a panel whose button copies it."
  (let ((language (or (second (assoc language *doc-languages* :test #'string-equal)) language)))
    (ui-code code :language (unless (string= language "") language) :title language
                  :actions (ui-button "Copy" :kind :quiet :tag (lambda () (doc-copy code))))))

(defun doc-nodes (blocks &key mark)
  "BLOCKS as a list of nodes, for a page. `*doc-follow*' says what its links do. A heading
is a part of the page by its words: see `scene-goto'. So is, called \"mark\", the block of
the number MARK or, MARK being (BLOCK . N), the Nth row of a table or item of a list."
  (loop for block in blocks
        for n from 0
        for inside = (and (consp mark) (eql n (car mark)) (cdr mark))
        for node =
        (ecase (first block)
          (:heading
           (destructuring-bind (level inlines) (rest block)
             (block :name (doc-words inlines) :width :fill :pad (list (if (<= level 2) 8 4) 0 0 0)
                    (apply #'text :fit t
                           (case level
                             (1 (doc-runs inlines :bold t :size 120 :face "heading-1"))
                             (2 (doc-runs inlines :bold t :size 110 :face "heading-2"))
                             (t (doc-runs inlines :bold t :face "heading-3")))))))
          (:para (apply #'ui-text (doc-runs (second block))))
          (:code (%doc-listing (second block) (third block)))
          (:rule (ui-divider))
          (:quote (block :dir :row :gap 12 :width :fill :align :stretch
                         (block :width 2 :background "line")
                         (apply #'ui-column (doc-nodes (second block)))))
          (:list (apply #'block :width :fill :gap 5
                        (loop for (marker . words) in (second block)
                              for i from 0
                              collect (block :dir :row :gap 9 :width :fill
                                             :name (when (eql i inside) "mark")
                                             (ui-text (run (if (string= marker "-") "•" marker) :face "tertiary"))
                                             (apply #'block :width :fill :gap 5 (doc-nodes words))))))
          (:table (destructuring-bind (head rows) (rest block)
                    (flet ((cells (row &rest style) (mapcar (lambda (c) (apply #'doc-runs c style)) row)))
                      (ui-cells (mapcar #'cells rows)
                                :mark inside
                                :head (mapcar (lambda (row) (cells row :bold t :face "secondary")) head))))))
        collect (if (eql n mark) (block :name "mark" :width :fill node) node)))

(when (boundp '*hidden-commands*)
  (dolist (n '("doc-runs" "doc-nodes"))
    (pushnew n *hidden-commands* :test #'string=)))
