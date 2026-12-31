;;;; org-writing — the commands that write org for you.
;;;;
;;;; `org-document.lisp' takes the syntax off the screen. This takes it off your
;;;; hands. There are two ways in, and neither asks what anything is spelled like:
;;;;
;;;;   `/'  on an empty line, while typing: everything there is to insert, narrowed
;;;;        by what you type after it. `/the' and RET is a theorem.
;;;;   `@'  in a sentence: every equation, figure, table, theorem, section and paper
;;;;        there is to refer to, by number, name or words. `@heat' and RET is (1).
;;;;
;;;; The same two from Normal mode are `org-insert' and `org-insert-reference', and
;;;; `\eqref{', `[[' and `[cite:@' bring up the second for anyone who knows them.
;;;; Something with no name can be referred to like the rest: it is given one then.
;;;;
;;;; Below those, what the menu does, comments, and changing one block for another.
;;;; Every command here writes ordinary org, in one undo step.

(in-package :zemacs)

(defvar *completion-sources* nil
  "What offers completions while typing where no language server does. `lsp.lisp'
says what one answers.")

;;; ---------------------------------------------------------------------------
;;; Putting things on lines of their own

(defun %org-blank-line-p (&optional (line (line-number)))
  (every #'%org-blank-p (line-string line)))

(defun %org-paragraph-end (&optional (line (line-number)))
  "The last line of the paragraph LINE is in, or of what LINE is a line of: a figure
with its caption, a table."
  (let* ((at (line-start line))
         (item (find-if (lambda (i)
                          (and (member (first i) '(:figure :table))
                               (<= (first (%org-item-lines i)) at) (<= at (third i))))
                        (first (org-parse)))))
    (if item
        (progn (line-number-at (third item)))
        (loop with last = (line-count)
              for n from line
              when (or (>= n last)
                       (%org-blank-line-p (1+ n))
                       (find (char (string-left-trim " " (line-string (1+ n))) 0) "#*|"))
                return n))))

(defun line-number-at (offset)
  "The number of the line OFFSET is on."
  (1+ (count #\Newline (buffer-substring 0 offset))))

(defun %org-put (before &optional (after "") (line (line-number)))
  "Put BEFORE and AFTER on lines of their own at LINE, or under the paragraph there,
with point between the two, typing. A blank line is used as it stands."
  (let* ((blank (%org-blank-line-p line))
         (line (if blank line (%org-paragraph-end line)))
         (beg (if blank (line-start line) (line-end line)))
         (above (if blank
                    (if (or (= line 1) (%org-blank-line-p (1- line))) "" (string #\Newline))
                    (format nil "~%~%")))
         (below (if (or (= line (line-count)) (%org-blank-line-p (1+ line))) "" (string #\Newline)))
         ;; A list or a heading does not need air around it, a block does.
         (above (if (and blank (string= after "")) "" above)))
    (with-undo-group
      (replace-region beg (line-end line) (concatenate 'string above before after below)))
    (set-evil-state "insert")
    (goto-char (+ beg (length above) (length before)))
    nil))

(defun %org-put-block (name &optional (args "") (body ""))
  "An empty NAME block with point in it, or one around the selection."
  (let ((region (region)))
    (if region
        (%org-wrap-lines name args (car region) (cdr region))
        (%org-put (format nil "#+begin_~a~a~%~a" name (if (string= args "") "" (format nil " ~a" args)) body)
                  (format nil "~%#+end_~a" name)))))

(defun %org-wrap-lines (name args beg end)
  "Put the lines BEG..END in a NAME block."
  (let* ((beg (line-start (line-number-at beg)))
         (end (line-end (line-number-at (max beg (if (and (> end beg) (string= (buffer-substring (1- end) end) (string #\Newline))) (1- end) end))))))
    (with-undo-group
      (insert-at end (format nil "~%#+end_~a" name))
      (insert-at beg (format nil "#+begin_~a~a~%" name (if (string= args "") "" (format nil " ~a" args)))))
    (set-evil-state "normal")
    (goto-char beg)
    (org-document-refresh)
    nil))

;;; ---------------------------------------------------------------------------
;;; The things there are to insert

(defun org-insert-heading-here ()
  "A heading on this line, at the level of the section it is in."
  (%org-put (%org-new-heading-prefix)))

(defun org-insert-subheading ()
  "A heading on this line, one level under the section it is in."
  (%org-put (concatenate 'string "*" (%org-new-heading-prefix))))

(defun org-insert-equation ()
  "A display equation. It is drawn under what you type, as you type it."
  (%org-put (format nil "\\[~%") (format nil "~%\\]")))

(defun org-insert-numbered-equation ()
  "A display equation with a number."
  (%org-put (format nil "\\begin{equation}~%") (format nil "~%\\end{equation}")))

(defun org-insert-aligned-equations ()
  "Several equations lined up at their `&', each with a number."
  (%org-put (format nil "\\begin{align}~%") (format nil " &= ~%\\end{align}")))

(defun org-insert-table ()
  "An empty table. TAB goes from cell to cell, and on from the last one to a new row."
  (read-string "Columns (3): "
    (lambda (answer)
      (when answer
        (let* ((n (max 1 (min 20 (or (parse-integer answer :junk-allowed t) 3))))
               (row (format nil "|~{~a~}" (make-list n :initial-element "  |")))
               (rule (format nil "|~{~a~^+~}|" (make-list n :initial-element "--"))))
          (%org-put "| " (format nil "~a~%~a~%~a" (subseq row 2) rule row))))))
  nil)

(defparameter *org-code-languages*
  '("python" "cpp" "c" "rust" "sh" "lisp" "javascript" "julia" "r" "sql" "latex" "json" "text")
  "What `/code' offers. Any other can be typed.")

(defun org-insert-code ()
  "A block of code, asking for its language."
  (completing-read "Language: " *org-code-languages*
    (lambda (language)
      (when language (%org-put-block "src" language))))
  nil)

(defun %org-image-files ()
  "The pictures beside this file and one folder down, as it would name them."
  (let* ((file (buffer-file-name))
         (dir (and file (directory-namestring file))))
    (when dir
      (loop for pattern in '("*.*" "*/*.*")
            append (loop for path in (ignore-errors (directory (concatenate 'string dir pattern)))
                         for name = (namestring path)
                         when (member (string-downcase (or (pathname-type path) "")) *org-image-file-types* :test #'string=)
                           collect (%org-image-link-path name))))))

(defun org-insert-figure ()
  "A picture from a file, over a caption you go on to type."
  (completing-read "Picture: " (%org-image-files)
    (lambda (path)
      (when (and path (string/= path ""))
        (%org-put "#+caption: " (format nil "~%[[file:~a]]" (string-trim " " path))))))
  nil)

(defun org-insert-date ()
  "A date, asked for the way `org-schedule' does: `2027-01-15', `+3d', or nothing
for today."
  (read-string "Date: "
    (lambda (answer)
      (when answer
        (let ((date (%org-parse-date answer)))
          (if date
              (%org-refer (apply #'%org-timestamp date))
              (message (format nil "no date in ~s" answer)))))))
  nil)

(defun org-insert-footnote ()
  "A footnote: its number here, and point at the end of the document to write it. RET
on the number there comes back."
  (let* ((n (1+ (loop for (name kind) in (second (org-parse))
                      maximize (or (and (string= kind "footnote")
                                        (parse-integer name :start (1+ (position #\: name)) :junk-allowed t))
                                   0))))
         (mark (format nil "[fn:~d]" n))
         (text (buffer-string))
         (end (1+ (or (position-if-not #'%org-white-p text :from-end t) -1)))
         (at (min (%org-insertion-point) end))
         ;; Notes are together at the end, with a blank line in front of the first.
         (gap (if (= n 1) (format nil "~%~%") (string #\Newline))))
    (with-undo-group
      (replace-region end (length text) (format nil "~a~a ~%" gap mark))
      (insert-at at mark))
    (set-evil-state "insert")
    (goto-char (+ end (* 2 (length mark)) (length gap) 1)))
  nil)

(defun org-insert-title ()
  "The title, who by and when, at the top of the document. The first that is not there
is where you type."
  (let* ((items (first (org-parse)))
         (missing (remove-if (lambda (key) (find-if (lambda (i) (and (eq (first i) :setting) (string= (fourth i) key))) items))
                             '("title" "author" "date"))))
    (if (null missing)
        (let ((title (find-if (lambda (i) (and (eq (first i) :setting) (string= (fourth i) "title"))) items)))
          (goto-char (third title)))
        (let ((text (format nil "~{#+~a: ~%~}" missing)))
          (insert-at 0 (concatenate 'string text (if (string= (line-string 1) "") "" (string #\Newline))))
          (set-evil-state "insert")
          (goto-char (+ 4 (length (first missing)))))))
  nil)

(defparameter *org-insert-menu*
  '(("Heading" org-insert-heading-here "section" "keyword/H")
    ("Subheading" org-insert-subheading "subsection" "keyword/h")
    ("Bulleted list" "- " "ul item" "default/•")
    ("Numbered list" "1. " "ol enumerate" "default/1")
    ("Checklist" "- [ ] " "todo task box" "string/✓")
    ("Equation" org-insert-equation "math display latex" "number/=")
    ("Numbered equation" org-insert-numbered-equation "math latex eq" "number/#")
    ("Aligned equations" org-insert-aligned-equations "math latex" "number/&")
    ("Figure" org-insert-figure "image picture photo file" "function/F")
    ("Figure from the clipboard" org-paste-figure "image picture paste" "function/F")
    ("Table" org-insert-table "grid" "function/T")
    ("Code" org-insert-code "source program" "string/>")
    ("Reference" org-insert-reference "cite citation cross eqref link" "link/@")
    ("Footnote" org-insert-footnote "note" "link/*")
    ("Link" org-insert-link "url web" "link/~")
    ("Date" org-insert-date "time stamp" "constant/D")
    ("Line across the page" "-----" "rule divider hr separator" "comment/-")
    ("Title and author" org-insert-title "date front matter" "keyword/T"))
  "What `/' and `org-insert' offer: (NAME WHAT WORDS BADGE). WHAT is a command, or
text for the line; WORDS are others it is found by; BADGE is a face and a letter.
Every kind of block in `*org-block-styles*' that has a label is offered after these.")

(defun %org-insert-entries ()
  (flet ((block-entry (name label style)
           (list label (if (string= name "comment") 'org-comment (list :block name)) "block box"
                 (format nil "~a/~a" (or (getf style :face) "default") (char label 0)))))
    (append *org-insert-menu*
            (loop for (name . style) in *org-block-styles*
                  when (or (getf style :label) (member name '("quote" "verse") :test #'string=))
                    collect (block-entry name (or (getf style :label) (string-capitalize name)) style)))))

(defun %org-insert-entry (entry)
  "Do what ENTRY of the menu says."
  (let ((what (second entry)))
    (cond ((stringp what) (%org-put what))
          ((consp what) (%org-put-block (second what)))
          (t (funcall what)))))

(defun org-insert ()
  "Insert something: a heading, an equation, a figure, a theorem, a comment... With a
selection, a block is put around it. While typing, `/' on an empty line is the same."
  (let ((entries (%org-insert-entries)))
    (completing-read "Insert: " (mapcar #'first entries)
      (lambda (answer)
        (let ((entry (find answer entries :key #'first :test #'equal)))
          (when entry (%org-insert-entry entry))))))
  nil)

(defun org-paste-figure ()
  "The picture on the clipboard, over a caption you go on to type."
  (org-paste-image)
  (org-caption))

;;; ---------------------------------------------------------------------------
;;; Referring to things

(defun %org-slug (text fallback)
  "The first few words of TEXT as a name, `error-of-the-scheme', or FALLBACK."
  (let* ((words (split-string (map 'string (lambda (c) (if (alphanumericp c) (char-downcase c) #\Space)) text) #\Space))
         (words (remove-if (lambda (w) (or (< (length w) 2) (member w '("the" "an" "of" "in" "for" "and" "to" "is" "with") :test #'string=)))
                           words)))
    (if words
        (format nil "~{~a~^-~}" (subseq words 0 (min 3 (length words))))
        fallback)))

(defun %org-free-name (name labels)
  "NAME, or NAME-2 and so on when something in LABELS is called that already."
  (flet ((taken (n) (find n labels :key #'first :test #'string-equal)))
    (if (taken name)
        (loop for i from 2 for n = (format nil "~a-~d" name i) unless (taken n) return n)
        name)))

(defun %org-reference-to (name kind)
  "How a KIND of thing called NAME is referred to in org."
  (format nil (if (string= kind "equation") "\\eqref{~a}" "[[~a]]") name))

(defun %org-insertion-point ()
  "Where a word put in now goes: at point, or from Normal mode on the last letter of a
line, after it, since there is no being there."
  (let ((at (point)))
    (if (and (string/= (evil-state) "insert") (= (1+ at) (line-end))) (1+ at) at)))

(defun %org-refer (text &optional (at (%org-insertion-point)))
  "Write TEXT at AT and go on typing after it."
  (insert-at at text)
  (goto-char (+ at (length text)))
  nil)

(defun %org-item-kind (item text)
  "What the thing ITEM is counted as, or NIL for one that has no number."
  (case (first item)
    (:figure (and (first (last item)) "figure"))
    (:table (and (first (last item)) "table"))
    (:block (and (first (last item)) (string-downcase (fourth item))))
    ;; One number and no name for it. The rows of an `align' have several.
    (:equation (let ((source (subseq text (second item) (third item))))
                 (and (starts-with-p "\\begin{equation}" source)
                      (not (search "\\label{" source)) (not (search "\\tag" source))
                      "equation")))))

(defun %org-item-number (item)
  "Its number as text. An equation knows how many there are before it."
  (if (eq (first item) :equation) (princ-to-string (1+ (fourth item))) (first (last item))))

(defparameter *org-name-prefixes*
  '(("figure" . "fig") ("table" . "tab") ("theorem" . "thm") ("lemma" . "lem") ("definition" . "def")
    ("corollary" . "cor") ("proposition" . "prop") ("example" . "ex") ("remark" . "rem"))
  "How the name of a KIND of thing starts, when referring to it is what names it.")

(defun %org-name-and-refer (n)
  "Give the Nth thing in the document a name, and refer to it at point."
  (destructuring-bind (items labels mentions) (org-parse)
    (declare (ignore mentions))
    (let* ((text (buffer-string))
           (item (nth n items))
           (kind (and item (%org-item-kind item text)))
           (point (%org-insertion-point)))
      (when kind
        (let* ((equation (string= kind "equation"))
               (at (if equation (+ (second item) (length "\\begin{equation}")) (first (%org-item-lines item))))
               (slug (%org-slug (if equation "" (%org-item-words item text)) (%org-item-number item)))
               (name (%org-free-name
                      (format nil "~a~a" (if equation
                                             "eq:"
                                             (format nil "~a-" (or (cdr (assoc kind *org-name-prefixes* :test #'string=))
                                                                   (subseq kind 0 (min 4 (length kind))))))
                              slug)
                      labels))
               (new (if equation (format nil " \\label{~a}" name) (format nil "#+name: ~a~%" name))))
          (with-undo-group
            (insert-at at new)
            (%org-refer (%org-reference-to name kind) (if (<= at point) (+ point (length new)) point))))))))

(defun %org-item-words (item text)
  "ITEM's caption, or the start of what is in it."
  (let ((caption (case (first item) (:figure (seventh item)) (:table (fourth item)) (:block (ninth item)))))
    (string-trim " "
      (substitute #\Space #\Newline
        (cond (caption (subseq text (third caption) (second caption)))
              ((eq (first item) :equation) (%org-equation-words (subseq text (second item) (third item))))
              ((and (eq (first item) :block) (eighth item))
               (let ((from (min (1+ (third item)) (first (eighth item)))))
                 (subseq text from (min (first (eighth item)) (+ from 80)))))
              (t ""))))))

(defun %org-named-p (item labels)
  "Whether one of LABELS is on ITEM."
  (let ((from (first (%org-item-lines item))))
    (find-if (lambda (l) (and (<= from (fourth l)) (<= (fourth l) (third item)) (string/= (second l) "section"))) labels)))

(defun %org-referables ()
  "Everything there is to refer to, in the order of the document and then the
bibliography: (INSERT FILTER ROW DOC), as `*completion-sources*' wants them."
  (destructuring-bind (items labels mentions) (org-parse)
    (declare (ignore mentions))
    (let ((text (buffer-string)))
    (flet ((row (badge title words)
             (format nil "~a~c~a~c~a" badge #\Tab title #\Tab (subseq words 0 (min 60 (length words))))))
      (append
       (loop for (name kind number at about) in labels
             for section = (string= kind "section")
             for words = (string-trim " " (if (string= kind "equation") (%org-equation-words about) about))
             ;; A section is there twice when it has an id of its own.
             unless (or (string= kind "footnote")
                        (and section (char= (char name 0) #\*)
                             (find-if (lambda (l) (and (= (fourth l) at) (char= (char (first l) 0) #\#))) labels)))
               collect (let ((title (cond (section (format nil "Section~@[ ~a~]" number))
                                          ((string= kind "target") name)
                                          (t (%org-label-title (list name kind number at about))))))
                         (list (%org-reference-to name kind) (format nil "~a ~a ~a" title words name)
                               (row (%org-kind-badge kind) title words) nil)))
       (loop for item in items
             for n from 0
             for kind = (%org-item-kind item text)
             when (and kind (not (%org-named-p item labels)))
               collect (let ((n n)
                             (title (format nil (if (string= kind "equation") "~a (~a)" "~a ~a") (%org-kind-name kind) (%org-item-number item)))
                             (words (%org-item-words item text)))
                         (list (lambda () (%org-name-and-refer n)) (format nil "~a ~a" title words)
                               (row (%org-kind-badge kind) title words) nil)))
       (let ((bib (%org-bibliography items)) (out nil))
         (maphash (lambda (key entry)
                    (let ((title (format nil "~a ~a" (%org-cite-authors entry) (third entry))))
                      (push (list (format nil "[cite:@~a]" key)
                                  (format nil "~{~a~^ ~} ~a ~a ~a" (second entry) (third entry) (fourth entry) key)
                                  (row "string/B" title (fourth entry)) nil)
                            out)))
                  bib)
         (sort out #'string< :key #'third)))))))

(defun %org-kind-badge (kind)
  "What a KIND of thing has in front of it in the list of what there is to refer to."
  (cond ((string= kind "equation") "number/=")
        ((string= kind "section") "keyword/§")
        ((member kind '("figure" "table") :test #'string=) (format nil "function/~a" (char-upcase (char kind 0))))
        (t (format nil "~a/~a" (or (getf (%org-style kind) :face) "default") (char-upcase (char kind 0))))))

(defun %org-row-text (row)
  "A ROW of the list as one line for a prompt: without its badge."
  (let ((parts (split-string row #\Tab)))
    (string-right-trim " " (format nil "~a  ~a" (second parts) (or (third parts) "")))))

(defun %org-equation-words (source)
  "The SOURCE of an equation without its `\\begin', `\\label' and `\\end'."
  (let ((out source))
    (loop for word in '("\\begin{" "\\end{" "\\label{" "\\tag{")
          do (loop for at = (search word out)
                   for end = (and at (position #\} out :start at))
                   while end
                   do (setf out (concatenate 'string (subseq out 0 at) (subseq out (1+ end))))))
    (string-trim " " out)))

(defun org-insert-reference ()
  "Refer to something: an equation, a figure, a table, a theorem, a section or a paper
in the bibliography, found by its number or its words. One without a name is given
one. While typing, `@' is the same."
  (let ((all (%org-referables)))
    (if (null all)
        (message "nothing to refer to yet: no headings, captions, numbered equations or bibliography")
        (completing-read "Refer to: " (mapcar (lambda (e) (%org-row-text (third e))) all)
          (lambda (answer)
            (let ((entry (find answer all :key (lambda (e) (%org-row-text (third e))) :test #'equal)))
              (when entry
                (if (functionp (first entry)) (funcall (first entry)) (%org-refer (first entry)))
                (org-document-refresh)))))))
  nil)

;;; ---------------------------------------------------------------------------
;;; `/' and `@' while typing

(defparameter *org-reference-triggers* '("\\eqref{" "\\ref{" "\\cref{" "\\autoref{" "\\cite{" "\\citep{" "\\citet{" "[cite:@" "[cite/t:@" "[[" "@")
  "What brings up the list of things to refer to, and is replaced with the one taken.")

(defun org-completions ()
  "What `/' on an empty line and `@' in a sentence offer. On `*completion-sources*'."
  (when (and (derived-mode-p 'org-mode) (minor-mode-p 'org-modern))
    (let* ((line (line-string))
           (start (line-start))
           (col (- (point) start))
           (before (subseq line 0 (min col (length line)))))
      (cond
        ((and (plusp col) (char= (char before 0) #\/) (= col (length line)) (not (find #\/ before :start 1)))
         (list start (subseq before 1)
               (loop for entry in (%org-insert-entries)
                     collect (let ((entry entry))
                               (list (lambda () (%org-insert-entry entry))
                                     (format nil "~a ~a" (first entry) (third entry))
                                     (format nil "~a~c~a" (fourth entry) #\Tab (first entry))
                                     (%org-entry-doc entry))))))
        ((%org-modern-in-block-p (line-number)) nil)
        (t
         (loop for trigger in *org-reference-triggers*
               for at = (search trigger before :from-end t)
               for from = (and at (+ at (length trigger)))
               when (and at
                         (< (- col from) 40)
                         (notany (lambda (c) (find c "]}@")) (subseq before from))
                         ;; `@' opens a word. In the middle of one it is an address.
                         (or (string/= trigger "@") (zerop at) (find (char before (1- at)) " ([")))
                 return (list (+ start at) (subseq before from) (%org-referables))))))))

(defun %org-entry-doc (entry)
  "The first sentence of what ENTRY does, for the panel beside the list."
  (let ((doc (and (symbolp (second entry)) (documentation (second entry) 'function))))
    (and doc (substitute #\Space #\Newline (subseq doc 0 (let ((dot (search ". " doc))) (if dot (1+ dot) (length doc))))))))

(pushnew 'org-completions *completion-sources*)

;;; ---------------------------------------------------------------------------
;;; Captions

(defun %org-captioned-at (point)
  "The figure, table or listing POINT is on, or the nearest one above it."
  (let ((best nil))
    (dolist (item (first (org-parse)) best)
      (when (and (or (member (first item) '(:figure :table))
                     (and (eq (first item) :block) (string-equal (fourth item) "src")))
                 (<= (first (%org-item-lines item)) point))
        (setf best item)))))

(defun org-caption ()
  "Write the caption of the figure, table or listing at point, or the one above it."
  (let* ((item (%org-captioned-at (point)))
         (caption (and item (case (first item) (:figure (seventh item)) (:table (fourth item)) (t (ninth item))))))
    (cond ((null item) (message "no figure, table or listing here to caption"))
          (caption (set-evil-state "insert") (goto-char (second caption)))
          (t (let ((at (if (eq (first item) :figure) (first (fourth item)) (second item))))
               (insert-at at (format nil "#+caption: ~%"))
               (set-evil-state "insert")
               (goto-char (+ at 11))
               (org-document-refresh)))))
  nil)

;;; ---------------------------------------------------------------------------
;;; Comments
;;;
;;; `#+begin_comment' blocks, which no exporter prints. The first word after it is
;;; who wrote it, and `:resolved' there folds it to a line.

(defvar *org-comment-author* nil
  "Who your comments are by, or NIL to leave it out.")

(defun org-comment ()
  "Comment on this paragraph, or on the selected words, in a box under it."
  (let* ((region (region))
         (words (and region (string-trim '(#\Space #\Newline) (buffer-substring (car region) (cdr region)))))
         (words (and words (substitute #\Space #\Newline (if (> (length words) 60) (format nil "~a…" (subseq words 0 60)) words)))))
    (when region (goto-char (car region)))
    (%org-put (format nil "#+begin_comment~@[ ~a~]~%~@[“~a”: ~]" *org-comment-author* words)
              (format nil "~%#+end_comment")))
  nil)

(defun %org-comments ()
  "The comment blocks of the document."
  (remove-if-not (lambda (i) (and (eq (first i) :block) (string-equal (fourth i) "comment") (eighth i)))
                 (first (org-parse))))

(defun %org-to-comment (item)
  (goto-char (min (1+ (third item)) (first (eighth item)))))

(defun org-next-comment ()
  "Go to the next comment."
  (let* ((at (point)) (next (find-if (lambda (i) (> (second i) at)) (%org-comments))))
    (if next (%org-to-comment next) (message "no comment after this")))
  nil)

(defun org-previous-comment ()
  "Go to the comment before this."
  (let* ((at (point)) (last (find-if (lambda (i) (< (first (eighth i)) at)) (%org-comments) :from-end t)))
    (if last (%org-to-comment last) (message "no comment before this")))
  nil)

(defun org-comments ()
  "Every comment in the document, the open ones first, to go to one."
  (let* ((text (buffer-string))
         (all (%org-comments))
         (all (append (remove-if #'%org-resolved-p all :key #'fifth) (remove-if-not #'%org-resolved-p all :key #'fifth)))
         (rows (loop for item in all
                     for n from 1
                     collect (cons (format nil "~d. ~a~a" n (if (%org-resolved-p (fifth item)) "resolved: " "")
                                           (%org-item-words item text))
                                   item))))
    (if (null rows)
        (message "no comments")
        (completing-read (format nil "Comment (~d): " (length rows)) (mapcar #'car rows)
          (lambda (answer)
            (let ((row (assoc answer rows :test #'equal)))
              (when row (%org-to-comment (cdr row))))))))
  nil)

(defun org-resolve-comment ()
  "Mark the comment at point as dealt with, which leaves one line of it, or open it
again."
  (let* ((at (point))
         (item (find-if (lambda (i) (and (<= (second i) at) (<= at (second (eighth i))))) (%org-comments))))
    (if (null item)
        (message "no comment here")
        (let* ((line (buffer-substring (second item) (third item)))
               (cut (search " :resolved" line)))
          (replace-region (second item) (third item)
                          (if cut
                              (concatenate 'string (subseq line 0 cut) (subseq line (+ cut 10)))
                              (concatenate 'string (string-right-trim " " line) " :resolved")))
          (goto-char (second item))
          (org-document-refresh))))
  nil)

;;; ---------------------------------------------------------------------------
;;; One block for another

(defun %org-block-at (point)
  "The innermost block POINT is in."
  (let ((best nil))
    (dolist (item (first (org-parse)) best)
      (when (and (eq (first item) :block) (eighth item)
                 (<= (second item) point) (<= point (second (eighth item))))
        (setf best item)))))

(defun %org-rename-block (item name)
  (let* ((tail (eighth item))
         (last (buffer-substring (first tail) (second tail)))
         (head (buffer-substring (second item) (third item)))
         (cut (+ (search "#+end_" last :test #'char-equal) 6))
         (from (+ (search "#+begin_" head :test #'char-equal) 8)))
    (with-undo-group
      (replace-region (+ (first tail) cut) (second tail) name)
      (replace-region (+ (second item) from) (+ (second item) from (length (fourth item))) name))))

(defun org-wrap ()
  "Make the block point is in another kind of block: a lemma of a theorem. Outside of
one, or with a selection, put this paragraph in a block."
  (let* ((point (point))
         (region (region))
         (item (and (null region) (%org-block-at point)))
         (names (loop for (name . style) in *org-block-styles* collect (cons (or (getf style :label) (string-capitalize name)) name))))
    (completing-read (if item (format nil "Make this ~(~a~) a: " (fourth item)) "Put in a: ")
                     (mapcar #'car names)
      (lambda (answer)
        (when (and answer (string/= answer ""))
          (let ((name (or (cdr (assoc answer names :test #'string-equal)) (string-downcase answer))))
            (cond (item (%org-rename-block item name) (goto-char point) (org-document-refresh))
                  (region (%org-wrap-lines name "" (car region) (cdr region)))
                  (t (let ((first (loop for n downfrom (line-number) to 1
                                        when (or (= n 1) (%org-blank-line-p (1- n))) return n)))
                       (%org-wrap-lines name "" (line-start first) (line-end (%org-paragraph-end)))))))))))
  nil)

(defun org-unwrap ()
  "Take the box off the block point is in, and leave what was in it."
  (let ((item (%org-block-at (point))))
    (if (null item)
        (message "not in a block")
        (let ((tail (eighth item)))
          (with-undo-group
            (replace-region (max 0 (1- (first tail))) (second tail) "")
            (replace-region (second item) (1+ (third item)) ""))
          (goto-char (second item))
          (org-document-refresh))))
  nil)

(defun org-help ()
  "How to write org here: what the keys are and what is drawn as what."
  (help "Org")
  nil)

;;; ---------------------------------------------------------------------------
;;; Keys

(define-key "org-mode" "SPC m n" "org-insert")
(define-key "org-mode" "SPC m r" "org-insert-reference")
(define-key "org-mode" "SPC m C" "org-caption")
(define-key "org-mode" "SPC m k" "org-comment")
(define-key "org-mode" "SPC m K" "org-comments")
(define-key "org-mode" "SPC m R" "org-resolve-comment")
(define-key "org-mode" "] k" "org-next-comment")
(define-key "org-mode" "[ k" "org-previous-comment")
(define-key "org-mode" "SPC m w" "org-wrap")
(define-key "org-mode" "SPC m W" "org-unwrap")
(define-key "org-mode" "SPC m ?" "org-help")
