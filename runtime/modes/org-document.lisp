;;;; org-document — an org file drawn as the document it is.
;;;;
;;;; `org-modern.lisp' draws the markup inside a line and `org-latex.lisp' the
;;;; equations. This draws what lines add up to: a title, an abstract, a theorem
;;;; with its number, a co-author's comment beside the text, a figure over its
;;;; caption, a table in columns, and a reference as the number of what it refers
;;;; to. The `#+begin_theorem' and the `#+name:' stay in the file, where org and
;;;; every other program that reads it want them, and off the screen.
;;;;
;;;; `(org-parse)' says what there is. It is Rust's (`crates/syntax/src/org_doc.rs')
;;;; and reads the whole file in well under a millisecond, because every number in a
;;;; document depends on everything in front of it. What is here:
;;;;
;;;;   *looks*   `%org-doc-looks' turns that into a list of (BEG END . PROPERTIES),
;;;;             the whole of what should be on the screen;
;;;;   *redraw*  `org-document-refresh' makes the overlays of this file be that
;;;;             list. One that is right already is left alone, so a keystroke that
;;;;             changes one thing changes one overlay;
;;;;   *source*  what is hidden can always be got at: `org-edit-source' shows the
;;;;             lines behind the thing point is in until point leaves them, and so
;;;;             does starting to type on a line that is drawn as something else.
;;;;             `org-toggle-source' shows the whole file as it is.
;;;;
;;;; The commands that write org for you — insert a figure, comment on a sentence,
;;;; refer to an equation — are in `org-writing.lisp'.
;;;;
;;;; ponytail: the redraw is of the whole file whenever its *shape* may have
;;;; changed, which typing words does not do. In a long paper that is some
;;;; milliseconds on the Lisp thread; a book in one file would want the reader to
;;;; answer for a range.

(in-package :zemacs)

;;; ---------------------------------------------------------------------------
;;; What things look like

(defparameter *org-block-styles*
  '(("abstract" :label "Abstract" :face "comment" :bar nil :center t)
    ("comment" :label "Comment" :face "warning")
    ("quote" :face "comment")
    ("verse" :face "comment" :bar nil)
    ("center" :panel nil :align center)
    ("theorem" :label "Theorem" :face "accent")
    ("lemma" :label "Lemma" :face "accent")
    ("proposition" :label "Proposition" :face "accent")
    ("corollary" :label "Corollary" :face "accent")
    ("conjecture" :label "Conjecture" :face "accent")
    ("claim" :label "Claim" :face "accent")
    ("definition" :label "Definition" :face "string")
    ("assumption" :label "Assumption" :face "constant")
    ("hypothesis" :label "Hypothesis" :face "constant")
    ("remark" :label "Remark" :face "comment")
    ("exercise" :label "Exercise" :face "function")
    ("problem" :label "Problem" :face "function")
    ("proof" :label "Proof" :panel nil :end "□")
    ("algorithm" :label "Algorithm" :face "function" :bar nil)
    ("note" :label "Note" :face "accent")
    ("tip" :label "Tip" :face "string")
    ("warning" :label "Warning" :face "warning")
    ("caution" :label "Caution" :face "error")
    ("important" :label "Important" :face "error")
    ("src" :face "comment" :bar nil :code t)
    ("example" :face "comment" :bar nil :code t)
    ("verbatim" :face "comment" :bar nil :code t)
    ("export" :face "comment" :bar nil :code t))
  "What each `#+begin_NAME' block is drawn as, by NAME.

  :label   what is over it, in place of the `#+begin_' line. Without one that line
           is not drawn at all.
  :face    the colour of the box behind it and of the label.
  :bar     NIL for no stripe down the left of the box.
  :panel   NIL for no box.
  :center  the label is in the middle. :align is the same for the whole block.
  :end     what is drawn at the end, on the right.
  :code    the label is the language.

A block that is not here is drawn in a grey box under its own name, so a
`#+begin_hint' of yours looks like something without being told to. Set it in your
config to change one.")

(defparameter *org-caption-names* '((:figure . "Figure") (:table . "Table") (:listing . "Listing"))
  "What a caption starts with, before its number. For a paper in another language.")

(defparameter *org-reference-names*
  '(("figure" . "Figure") ("table" . "Table") ("listing" . "Listing") ("equation" . "Equation")
    ("section" . "Section"))
  "What `\\cref{...}' and a bare `[[name]]' call the thing they refer to. A block is
called what its label is in `*org-block-styles*'.")

(defparameter *org-superscripts* "⁰¹²³⁴⁵⁶⁷⁸⁹"
  "The digits a footnote's number is drawn in.")

(defvar *org-document-figures* t
  "Whether figures are drawn. `org-inline-images-clear' turns it off, and
`org-inline-images' on.")

(defparameter *org-hidden* (string (code-char #x200B))
  "What hidden text is drawn as: a zero-width space, which takes no cell. An empty
`display' is how one is taken *off*.")

;;; Higher than `org-modern.lisp''s, which draws some of the same cells — a heading's
;;; stars, a link — line by line as they are typed, and does not know their numbers.
(defconstant +org-priority+ 10)

(defun %org-style (name)
  "The properties of a block called NAME."
  (or (rest (assoc name *org-block-styles* :test #'string-equal))
      (list :label (string-capitalize name) :face "comment")))

(defun %org-style-value (style key default)
  "STYLE's KEY, which is DEFAULT when it does not say. NIL is something to say."
  (getf style key default))

;;; ---------------------------------------------------------------------------
;;; The document as last read

(defvar *org-doc-labels* (make-hash-table :test 'equal)
  "The labels of the buffer last drawn, name to (NAME KIND NUMBER AT TEXT). AT is
where it was then, which is why following a reference reads the document again.")

(defun %org-label-table (labels)
  (let ((table (make-hash-table :test 'equal)))
    (dolist (l labels table)
      ;; The first of two with the same name is the one that is referred to.
      (unless (gethash (first l) table) (setf (gethash (first l) table) l)))))

(defun %org-find-label (name &optional (table *org-doc-labels*))
  "The label NAME refers to. Org lets a heading be named by its words alone."
  (or (gethash name table)
      (gethash (concatenate 'string "*" name) table)
      (loop for key being the hash-keys of table using (hash-value label)
            when (string-equal key name) return label)))

(defun %org-kind-name (kind)
  "What a KIND of label is called in a sentence."
  (or (cdr (assoc kind *org-reference-names* :test #'string=))
      (getf (%org-style kind) :label)
      (string-capitalize kind)))

(defun %org-label-title (label)
  "LABEL in a sentence, `Figure 2', or its words when it has no number."
  (destructuring-bind (name kind number at text) label
    (declare (ignore at))
    (cond (number (format nil (if (string= kind "equation") "~a (~a)" "~a ~a")
                          (%org-kind-name kind) number))
          ((string= kind "section") text)
          ((string= kind "target") name)
          (t (%org-kind-name kind)))))

(defun %org-label-echo (label)
  "What pointing at a reference to LABEL says."
  (destructuring-bind (name kind number at text) label
    (declare (ignore at))
    (let ((title (%org-label-title label))
          (text (string-trim '(#\Space) text)))
      (cond ((string= kind "target") (if (string= text "") name text))
            ((or (string= text "") (and (null number) (string= title text))) title)
            (t (format nil "~a: ~a" title text))))))

;;; ---------------------------------------------------------------------------
;;; The bibliography
;;;
;;; `#+bibliography: refs.bib', which is all of org-cite's setup, and as much of
;;; BibTeX as it takes to say who wrote what and when. Read once and again when the
;;; file is written.

(defvar *org-bibliographies* (make-hash-table :test 'equal)
  "Path to (WRITTEN . ENTRIES), each entry (KEY AUTHORS YEAR TITLE).")

(defun %bib-value (text i)
  "The value that starts at or after I in TEXT, `{...}', `\"...\"' or a bare word,
and where it ends."
  (let* ((n (length text))
         (i (or (position-if-not #'%org-white-p text :start i) n)))
    (if (>= i n)
        (values "" n)
        (case (char text i)
          (#\{ (let ((depth 0))
                 (loop for j from i below n
                       do (case (char text j) (#\{ (incf depth)) (#\} (decf depth)))
                       when (zerop depth) return (values (subseq text (1+ i) j) (1+ j))
                       finally (return (values (subseq text (1+ i)) n)))))
          (#\" (let ((j (or (position #\" text :start (1+ i)) n)))
                 (values (subseq text (1+ i) j) (min n (1+ j)))))
          (t (let ((j (or (position-if (lambda (c) (member c '(#\, #\} #\Newline))) text :start i) n)))
               (values (string-trim " " (subseq text i j)) j)))))))

(defun %org-white-p (c) (member c '(#\Space #\Tab #\Newline #\Return)))

(defun %bib-plain (text)
  "TEXT without BibTeX's braces and with its line breaks as spaces."
  (string-trim " " (substitute #\Space #\Newline (remove-if (lambda (c) (member c '(#\{ #\}))) text))))

(defun %bib-surnames (authors)
  "The surnames in BibTeX's `Knuth, Donald and Leslie Lamport', in order."
  (let ((names nil) (from 0) (authors (%bib-plain authors)))
    (loop for at = (search " and " authors :start2 from)
          do (let* ((name (string-trim " " (subseq authors from at)))
                    (comma (position #\, name))
                    (space (position #\Space name :from-end t)))
               (push (cond (comma (subseq name 0 comma)) (space (subseq name (1+ space))) (t name))
                     names))
          while at do (setf from (+ at 5)))
    (nreverse names)))

(defun %bib-parse (text)
  "The entries of the .bib file TEXT."
  (let ((out nil) (n (length text)) (i 0))
    (loop
      (let* ((at (position #\@ text :start (min i n)))
             (open (and at (position #\{ text :start at)))
             (comma (and open (position #\, text :start open))))
        (unless comma (return (nreverse out)))
        (let ((key (string-trim '(#\Space #\Newline #\Tab) (subseq text (1+ open) comma)))
              (fields nil)
              (j (1+ comma)))
          ;; NAME = VALUE, until the brace that closes the entry.
          (loop
            (let* ((start (or (position-if (lambda (c) (or (alpha-char-p c) (char= c #\}))) text :start (min j n)) n))
                   (equals (and (< start n) (char/= (char text start) #\})
                                (position #\= text :start start))))
              (when (null equals) (setf j (min n (1+ start))) (return))
              (multiple-value-bind (value end) (%bib-value text (1+ equals))
                (push (cons (string-trim " " (string-downcase (subseq text start equals))) value) fields)
                (setf j end))))
          (flet ((field (name) (cdr (assoc name fields :test #'string=))))
            (push (list key
                        (%bib-surnames (or (field "author") (field "editor") ""))
                        (%bib-plain (or (field "year") (subseq (or (field "date") "") 0 (min 4 (length (or (field "date") ""))))))
                        (%bib-plain (or (field "title") "")))
                  out))
          (setf i j))))))

(defun %org-bibliography (items)
  "Every entry of the files the document's `#+bibliography:' lines name, by key."
  (let ((table (make-hash-table :test 'equal)))
    (dolist (item items table)
      (when (and (eq (first item) :setting) (string= (fourth item) "bibliography"))
        (let* ((path (%org-expand-file (string-trim "\" " (fifth item))))
               (written (ignore-errors (file-write-date path)))
               (known (gethash path *org-bibliographies*)))
          (when written
            (unless (eql written (car known))
              (setf known (cons written
                                (ignore-errors
                                 (%bib-parse
                                  (with-open-file (in path :external-format :utf-8)
                                    (let* ((text (make-string (file-length in)))
                                           (n (read-sequence text in)))
                                      (subseq text 0 n))))))
                    (gethash path *org-bibliographies*) known))
            (dolist (entry (cdr known)) (setf (gethash (first entry) table) entry))))))))

(defun %org-cite-authors (entry)
  (let ((names (second entry)))
    (case (length names)
      (0 (first entry))
      (1 (first names))
      (2 (format nil "~a and ~a" (first names) (second names)))
      (t (format nil "~a et al." (first names))))))

(defun %org-cite-text (keys textual bib)
  "The citation of KEYS as it is read: `(Knuth, 1984; Lamport, 1994)', or for a
TEXTUAL one `Knuth (1984)'. Second value, whether every key is in BIB."
  (let* ((entries (mapcar (lambda (k) (gethash k bib)) keys))
         (parts (loop for key in keys for e in entries
                      collect (cond ((null e) (format nil "~a?" key))
                                    (textual (format nil "~a (~a)" (%org-cite-authors e) (third e)))
                                    (t (format nil "~a, ~a" (%org-cite-authors e) (third e)))))))
    (values (format nil (if textual "~{~a~^; ~}" "(~{~a~^; ~})") parts)
            (every #'identity entries))))

(defun %org-split-keys (names)
  (loop with from = 0
        for at = (position #\, names :start from)
        collect (subseq names from at)
        while at do (setf from (1+ at))))

;;; ---------------------------------------------------------------------------
;;; Looks
;;;
;;; One function for each kind of thing, given what `org-parse' said and a LOOK
;;; to call with a range and its properties.

(defvar *org-look* nil "The function that collects a look, while they are being made.")

(defun %look (beg end &rest properties)
  (when (< beg end) (funcall *org-look* beg end properties)))

(defun %look-hidden (lines &optional (how t))
  "LINES, each (BEG END), are not drawn."
  (dolist (l lines) (%look (first l) (second l) 'hide how)))

(defun %look-prefix (beg text label &rest more)
  "The markup from BEG to TEXT is drawn as LABEL, and is not there to the cursor."
  (apply #'%look beg text 'display (if (string= label "") *org-hidden* label)
         'intangible t 'weight 'bold 'slant 'normal :priority +org-priority+ more))

(defun %org-front-p (item)
  "Whether ITEM is a setting that a reader reads."
  (member (fourth item) '("title" "subtitle" "author" "date") :test #'string=))

(defun %look-front (item text)
  "The title, and who by, and when, in the middle of the page."
  (destructuring-bind (beg end key value) (rest item)
    (let* ((from (- end (length value)))
           (from (if (and (<= beg from) (string= value text :start2 from :end2 end)) from
                     ;; Blanks after it, which VALUE has not got.
                     (or (search value text :start2 beg :end2 end) end)))
           (title (string= key "title")))
      (if (string= value "")
          (%look beg end 'display (format nil "~a" (string-capitalize key)) 'face "comment"
                         'weight 'normal 'slant 'normal 'align 'center :priority +org-priority+ :opens t)
          (progn
            (%look-prefix beg from "")
            (apply #'%look beg end 'align 'center
                   (if title
                       (list 'scale *org-title-scale* 'weight 'bold 'face "default")
                       (list 'face "comment"))))))))

(defun %look-settings (run)
  "RUN, settings on consecutive lines, as one line that says how many there are."
  (let* ((beg (second (first run)))
         (end (third (car (last run))))
         (first-end (third (first run))))
    (if (null (rest run))
        (%look beg end 'face "comment" 'weight 'normal 'slant 'normal :priority +org-priority+)
        (progn
          (%look beg first-end 'display (format nil "~d document settings" (length run))
                 'face "comment" 'weight 'normal 'slant 'normal 'align 'center :opens t
                 :priority +org-priority+
                 'help-echo (format nil "~{~a~^, ~}. RET shows them." (remove-duplicates (mapcar #'fourth run) :test #'string= :from-end t)))
          (%look (1+ first-end) end 'hide 'with-above)))))

(defun %org-block-label (name args titled number style)
  "What is written over a block, or NIL for nothing."
  (let* ((args (string-trim " " args))
         (words (if (and (plusp (length args)) (char/= (char args 0) #\:))
                    (string-right-trim " " (subseq args 0 (or (search " :" args) (length args))))
                    "")))
    (cond (titled nil)
          ((getf style :code)
           (cond ((string/= words "") (subseq words 0 (position #\Space words)))
                 ((string-equal name "src") "code")
                 (t name)))
          ((getf style :label)
           (format nil "~a~@[ ~a~]~@[~a~]" (getf style :label) number
                   (cond ((string= words "") nil)
                         ((string-equal name "comment") (format nil " · ~a" words))
                         (t (format nil " (~a)" words))))))))

(defun %org-resolved-p (args) (and (search ":resolved" args) t))

(defun %look-block (item limit)
  "A block: a box, a label for its first line, and nothing for its last. LIMIT is
the end of the buffer."
  (destructuring-bind (beg end name args opaque titled tail caption rest number) (rest item)
    (declare (ignore opaque))
    (when tail
      (let* ((style (%org-style name))
             (face (getf style :face))
             (panel (and face (%org-style-value style :panel t)
                         (if (%org-style-value style :bar t) face (list face))))
             (resolved (%org-resolved-p args))
             (label (%org-block-label name (if resolved (subseq args 0 (search ":resolved" args)) args)
                                      titled number style))
             (tbeg (first tail)) (tend (second tail)))
        (when (or panel (getf style :align))
          (%look beg tend 'panel (and (not resolved) panel) 'align (getf style :align)))
        (%look-hidden rest)
        (when caption
          (destructuring-bind (cbeg cend text) caption
            (%look-prefix cbeg text (%org-caption-label :listing number))
            (%look cbeg cend 'face "comment")))
        (cond
          (resolved
           (%look beg end 'display (format nil "~a, resolved" (or label name)) 'face "comment"
                  'weight 'normal 'slant 'italic :opens t :priority +org-priority+)
           (%look (1+ end) tend 'hide 'with-above))
          (t
           (if label
               (%look beg end 'display label 'face (or face "default") :opens t
                      'weight (if (getf style :code) 'normal 'bold)
                      'slant (if (or (getf style :code) (not (%org-style-value style :panel t))) 'italic 'normal)
                      'align (and (getf style :center) 'center) :priority +org-priority+)
               (%look beg end 'hide t))
           (cond ((getf style :end)
                  (%look tbeg tend 'display (getf style :end) 'face "default" 'weight 'normal 'slant 'normal
                         'align 'right :opens t :priority +org-priority+))
                 ;; Something has to be there to be under the last line, or there
                 ;; would be no way to go on writing after the block.
                 ((= tend limit)
                  (%look tbeg tend 'display *org-hidden* :priority +org-priority+))
                 (t (%look tbeg tend 'hide t)))))))))

(defun %org-caption-label (kind number)
  (format nil "~a~@[ ~a~]. " (cdr (assoc kind *org-caption-names*)) number))

(defun %org-width-ems (width)
  "`:width 0.6\\textwidth', `300px', `60%' or `8cm' as ems, or NIL for as wide as a
figure is. It is as wide as the text at the most, whatever this says."
  (let* ((width (string-trim "\" " (or width "")))
         (end (or (position-if-not (lambda (c) (or (digit-char-p c) (char= c #\.))) width) (length width)))
         (n (and (plusp end) (ignore-errors (let ((*read-eval* nil)) (read-from-string (subseq width 0 end))))))
         (n (if (realp n) n 1))
         (unit (string-left-trim " " (subseq width end)))
         ;; A cell is six tenths of an em in every monospace face there is.
         (text (* 0.6 (%org-text-columns))))
    (cond ((string= width "") nil)
          ((or (search "width" unit)) (* n text))
          ((string= unit "%") (* n 1/100 text))
          ((string= unit "cm") (* n 2.4))
          ((string= unit "in") (* n 6))
          ((string= unit "em") n)
          ((member unit '("" "px" "pt") :test #'string=) (/ n 16))
          (t nil))))

(defun %org-text-columns ()
  "How many columns of text there are room for."
  (let ((set (text-width)) (window (window-width)))
    (max 20 (cond ((zerop window) (if (plusp set) set 80)) ((plusp set) (min set window)) (t window)))))

(defun %look-figure (item)
  "A picture over its caption. What the picture is and is called is not drawn."
  (destructuring-bind (beg end link path width caption rest number) (rest item)
    (declare (ignore beg end))
    (let ((figure (list path (or (%org-width-ems width) *org-image-width*)))
          (there (ignore-errors (probe-file (%org-expand-file path)))))
      (if (null caption)
          (progn (%look-hidden rest)
                 (when there
                   (%look (first link) (second link) :figure figure 'align 'center :priority +org-priority+)))
          (destructuring-bind (cbeg cend text) caption
            (dolist (r rest)
              (%look (first r) (second r) 'hide (if (< (first r) cbeg) t 'with-above)))
            (%look-prefix cbeg text (%org-caption-label :figure number))
            (%look cbeg cend 'align (and (< (- cend text) (- (%org-text-columns) 12)) 'center))
            (when there
              (%look cbeg cend :figure figure 'image-place 'above 'align 'center)
              (%look (first link) (second link) 'hide 'with-above))))
      (unless there
        (%look (first link) (second link) 'display (format nil "no picture at ~a" path)
               'face "error" 'align 'center :opens t :priority +org-priority+)))))

;;; A table's columns are lined up in the file by how its cells are *spelled*, and
;;; `\(\sigma\)' is nine characters and one letter wide. So the blanks between two
;;; cells are drawn as however many it takes to line up what is on the screen, and
;;; the bars as nothing: columns, a rule under the head, as in print.

(defun drawn-width (beg end)
  "How many columns the text between BEG and END, on one line, is drawn in: an image
over it, or anything else drawn in its place, is as wide as it is on the screen."
  (%query "drawn-width" beg end))

(defvar *org-held* nil
  "The line that was left as it is because it was being typed, or NIL.")

(defparameter *org-table-gap* 3 "Columns between two columns of a table.")

(defun %org-cell-spans (text beg end)
  "Where the bars of the row BEG..END are."
  (loop for i from beg below end when (char= (char text i) #\|) collect i))

(defvar *org-cells-cut* nil "Whether a table was last drawn with cells that end in `…'.")

(defun %org-cell-width (text a b)
  "How many columns the cell A..B is drawn in. Only asked of the editor when it may
not be its own length."
  (if (find-if (lambda (c) (or (> (char-code c) 126) (find c "\\$*/=~+[<_"))) text :start a :end b)
      (let ((cut (and *org-cells-cut*
                      (find-if (lambda (o) (and (overlay-get (first o) :org-cut) (<= a (second o))))
                               (%org-doc-overlays a b)))))
        ;; What is behind the `…' there now is not drawn, so it is as long as it is.
        (if cut
            (+ (drawn-width a (min b (second cut))) (max 0 (- b (second cut))))
            (drawn-width a b)))
      (- b a)))

(defun %org-fit-widths (widths room)
  "WIDTHS with the widest of them made narrower until they come to ROOM, as far as
that goes: a column of a few letters is no column."
  (let ((widths (copy-list widths)))
    (loop for widest = (reduce #'max widths :initial-value 0)
          while (and (> (reduce #'+ widths) room) (> widest 8))
          do (decf (nth (position widest widths) widths)))
    widths))

(defun %look-cut-cell (cell column text)
  "CELL as `%look-row' takes one, with what COLUMN has no room for drawn as `…'."
  (destructuring-bind (open a b width) cell
    (if (or (null a) (<= width column))
        cell
        ;; By halves: an equation in it is far longer than it is drawn, so where to
        ;; cut is no sum, and each guess at it is a question to the editor.
        (let ((cut (loop with low = (1+ a) with high = (1- b)
                         for middle = (ceiling (+ low high) 2)
                         while (< low high)
                         do (if (<= (%org-cell-width text a middle) (1- column))
                                (setf low middle)
                                (setf high (1- middle)))
                         finally (return low))))
          (%look cut b 'display "…" 'face "comment" 'intangible t :priority +org-priority+ :org-cut t)
          (setf *org-cells-cut* t)
          (list open a b (1+ (%org-cell-width text a cut)))))))

(defun %org-table-rows (text beg end)
  "The lines of the table BEG..END, each (BEG END CELLS), and a cell (OPEN FROM TO
WIDTH): the bar before it, and its text. A rule has :RULE for its cells."
  (let ((rows nil) (from beg))
    (loop
      (let* ((stop (min end (or (position #\Newline text :start from) end)))
             (bars (%org-cell-spans text from stop)))
        (push (list from stop
                    (if (and bars (< (1+ (first bars)) stop) (char= (char text (1+ (first bars))) #\-))
                        :rule
                        (loop for (open close) on bars while close
                              collect (let* ((a (position-if-not #'%org-blank-p text :start (1+ open) :end close))
                                             (b (and a (1+ (position-if-not #'%org-blank-p text :start (1+ open) :end close :from-end t)))))
                                        (if a
                                            (list open a b (%org-cell-width text a b))
                                            (list open nil nil 0))))))
              rows)
        (when (>= stop end) (return (nreverse rows)))
        (setf from (1+ stop))))))

(defun %org-spaces (n &optional edge)
  "N blanks to draw. Those at the EDGE of a row, `left' or `right', are held to be a
part of it: a row is put in the middle by what is on it, and rows of one table have to
be put there together."
  (if (plusp n)
      (let ((out (make-string n :initial-element #\Space)))
        (case edge
          (left (setf (char out 0) (code-char 160)))
          (right (setf (char out (1- n)) (code-char 160))))
        out)
      *org-hidden*))

;;; Laying a table out is nearly all there is to the drawing of a document, and a key
;;; changes one table at the most. In a file of eighty it was a tenth of a second for
;;; every key typed in any of them, or in a heading, and a third more than that fell
;;; behind for every key that came meanwhile. So a table is left as it stands when it is
;;; the text it was laid out for, and nobody is in it.

(defvar *org-standing* nil
  "(BEG END) of each table left as it is, last first, while what is drawn is an edit's;
:NONE when every table is to be laid out.")

(defvar *org-laid* nil "(BEG END TEXT) of each table laid out, while that is being done.")

(defun %org-table-overlay (beg end)
  "The overlay over the whole of the table BEG..END, or NIL."
  (first (find-if (lambda (o) (and (= (second o) beg) (= (third o) end) (overlay-get (first o) :org-table)))
                  (overlays-in beg (1+ beg)))))

(defun %org-table-stands-p (beg end text)
  "Whether the table BEG..END is drawn already as its text says."
  (and (listp *org-standing*)
       (not (<= beg (point) end))
       (let* ((ov (%org-table-overlay beg end)) (laid (and ov (overlay-get ov :laid))))
         (and laid
              (eql (car laid) (%org-text-columns))
              (= (length (cdr laid)) (- end beg))
              (string= (cdr laid) text :start2 beg :end2 end)
              (push (list beg end) *org-standing*)))))

(defun %org-tables-laid ()
  "Note on each table that was laid out what it was laid out for. Not on the one point is
in: markers are shown in it that are as wide as a letter, and will be hidden again."
  (loop for (beg end text) in *org-laid*
        for ov = (%org-table-overlay beg end)
        when ov do (overlay-put ov :laid (unless (<= beg (point) end)
                                           (cons (%org-text-columns) (subseq text beg end))))))

(defun %look-table (item text &optional here mentioned)
  "A table in the middle of the page, in columns, under its caption. One that is wider
than the page has its widest columns cut, but for the row on HERE. MENTIONED is whether
there is a reference in it, whose number is not in its text."
  (destructuring-bind (beg end caption rest number) (rest item)
    (%look-hidden rest)
    (when caption
      (destructuring-bind (cbeg cend from) caption
        (%look-prefix cbeg from (%org-caption-label :table number))
        (%look cbeg cend 'align (and (< (- cend from) (- (%org-text-columns) 12)) 'center))))
    (cond (mentioned (%look-table-rows beg end text here))
          ((not (%org-table-stands-p beg end text))
           (push (list beg end text) *org-laid*)
           (%look-table-rows beg end text here)))))

(defun %look-table-rows (beg end text here)
  "The table BEG..END in columns, as `%look-table' has it."
  (let* ((rows (%org-table-rows text beg end))
         (cells (remove :rule (mapcar #'third rows)))
         (columns (reduce #'max cells :key #'length :initial-value 0))
         (widths (loop for k below columns
                       collect (reduce #'max cells :key (lambda (r) (or (fourth (nth k r)) 0)) :initial-value 1)))
         (rights (loop for k below columns
                       collect (let ((texts (loop for r in (or (rest cells) cells)
                                                  for (nil a b) = (nth k r)
                                                  when a collect (subseq text a b))))
                                 (and texts (> (* 2 (count-if #'%org-table-number-p texts)) (length texts))))))
         (gaps (* *org-table-gap* (max 0 (1- columns))))
         ;; One for the blank after the last cell, which is there to be typed in.
         (fitted (%org-fit-widths widths (- (%org-text-columns) gaps 1)))
         (total (+ (reduce #'+ fitted) gaps))
         (head (and (find :rule rows :key #'third) (not (eq (third (first rows)) :rule)))))
    (when (plusp columns)
      (%look beg end 'align 'center :org-table t)
      (dolist (row rows)
        (destructuring-bind (from stop cells) row
          (cond
            ((eq cells :rule)
             (setf head nil)
             (%look from stop 'display (make-string total :initial-element #\─) 'face "divider"
                    :priority +org-priority+))
            (t
             (when head (%look from stop 'weight 'bold))
             (cond
               ((equal fitted widths) (%look-row text from stop cells widths rights))
               ;; The row being typed in is all there, however far it goes on.
               ((and here (<= (first here) from) (<= stop (second here)))
                (setf *org-held* (line-number))
                (%look-row text from stop cells widths rights))
               (t (%look-row text from stop
                             (loop for cell in cells for column in fitted
                                   collect (%look-cut-cell cell column text))
                             fitted rights))))))))))

(defun %look-row (text from stop cells widths rights)
  "The blanks and bars of one row, as one piece between each two cells. In front of an
empty cell there are two, meeting where its text will go, which in a column of
figures is at its right: that is the one place in all of this where point can be."
  (let ((after from) (pad 0))
    (loop for ((open a b width) next) on cells
          for close = (if next (first next) (1- stop))
          for column in widths
          for right in rights
          for first = t then nil
          for gap = (+ pad (if first 0 *org-table-gap*))
          for inner = (cond ((and right (null a) (> (- close open) 3)) (1- close))
                            ((and (< (+ open 2) stop) (char= (char text (1+ open)) #\Space)) (+ open 2))
                            (t (1+ open)))
          do (%look after (or a inner)
                    'display (%org-spaces (+ gap (if right (- column width) 0)) (and first 'left))
                    'intangible t :priority +org-priority+)
             (cond
               (a ;; The first blank after the text stays a blank: what is typed
                  ;; there has to be outside of what is drawn as something else.
                  (let ((own (if (and (< b stop) (char= (char text b) #\Space)) 1 0)))
                    (setf after (+ b own) pad (- (if right 0 (- column width)) own))))
               (t (setf after inner pad (if right 0 column)))))
    (%look after stop 'display (%org-spaces pad 'right) 'intangible t :priority +org-priority+)))

(defun %org-superscript (number)
  (map 'string (lambda (c) (let ((d (digit-char-p c))) (if d (char *org-superscripts* d) c))) number))

(defun %look-mention (mention text labels bib)
  "A reference as what it refers to."
  (destructuring-bind (beg end kind name) mention
    (flet ((chip (display known echo &rest more)
             (apply #'%look beg end 'display display 'face (if known "link" "error")
                    'weight 'normal 'intangible 'atom 'help-echo echo
                    :mention name :shows display :priority +org-priority+ more)))
      (cond
        ((string= kind "target")
         (%look beg end 'display *org-hidden* 'intangible t :shows *org-hidden* :priority +org-priority+))
        ((string= kind "footnote")
         (let* ((label (gethash (concatenate 'string "fn:" name) labels))
                (own (find #\: text :start (+ beg 4) :end end))
                (number (or (and label (third label)) (if own "*" name))))
           (chip (%org-superscript number) (or label own)
                 (cond (label (string-trim " " (fifth label)))
                       (own (subseq text (1+ (position #\: text :start (+ beg 4) :end end)) (1- end)))
                       (t (format nil "no footnote ~a" name))))))
        ((member kind '("cite" "citet") :test #'string=)
         (let ((keys (%org-split-keys name)))
           (multiple-value-bind (display known) (%org-cite-text keys (string= kind "citet") bib)
             (chip display known
                   (format nil "~{~a~^; ~}"
                           (loop for k in keys for e = (gethash k bib)
                                 collect (if e (format nil "~a: ~a" (%org-cite-authors e) (fourth e))
                                             (format nil "~a is in no #+bibliography: file" k))))))))
        (t
         (let* ((names (if (string= kind "link") (list name) (%org-split-keys name)))
                (found (mapcar (lambda (n) (%org-find-label n labels)) names)))
           ;; A link to nothing in here may be to a file, and is a link either way.
           (unless (and (string= kind "link") (null (first found)))
             (chip (cond ((notevery #'identity found) (if (string= kind "eqref") "(??)" "??"))
                         ((string= kind "eqref") (format nil "~{(~a)~^, ~}" (mapcar #'third found)))
                         ((string= kind "ref") (format nil "~{~a~^, ~}" (mapcar (lambda (l) (or (third l) (first l))) found)))
                         (t (format nil "~{~a~^, ~}" (mapcar #'%org-label-title found))))
                   (every #'identity found)
                   (format nil "~{~a~^; ~}"
                           (loop for n in names for l in found
                                 collect (if l (%org-label-echo l) (format nil "nothing here is called ~a" n))))))))))))

(defun %look-heading (item)
  "A heading's number, in place of its stars."
  (destructuring-bind (beg end level number) (rest item)
    (declare (ignore end))
    (when number
      (%look beg (+ beg level 1) 'display (format nil "~a  " number) :priority +org-priority+))))

(defun %org-open-p (beg end open)
  "Whether the lines BEG..END are ones whose source is being shown."
  (and open (<= beg (second open)) (>= end (first open))))

(defun %org-item-lines (item)
  "(BEG END) of the lines of ITEM that `org-edit-source' shows: all of a figure, and
of a block the ones in front of its text."
  (case (first item)
    (:block (list (reduce #'min (tenth item) :key #'first
                          :initial-value (or (first (ninth item)) (second item)))
                  (third item)))
    (:table (list (reduce #'min (fifth item) :key #'first
                          :initial-value (or (first (fourth item)) (second item)))
                  (third item)))
    (t (list (second item) (third item)))))

(defun %org-setting-runs (items)
  "The settings nobody reads among ITEMS, in runs of consecutive lines."
  (let ((runs nil))
    (dolist (item items)
      (when (and (eq (first item) :setting) (not (%org-front-p item)))
        (if (and runs (= (second item) (1+ (third (car (last (first runs)))))))
            (setf (first runs) (append (first runs) (list item)))
            (push (list item) runs))))
    (nreverse runs)))

(defun %org-held-p (item here)
  "Whether ITEM would hide the line HERE, (BEG END), out from under the typing of it:
the `#+end_quote' whose last letter makes the block a block."
  (when here
    (let ((lines (case (first item)
                   (:block (eighth item))
                   (:figure (fourth item))
                   (:drawer (list (second item) (third item))))))
      (when (and lines (%org-open-p (first lines) (second lines) here))
        (setf *org-held* (line-number))))))

(defun %org-doc-looks (doc text open &optional here)
  "What should be drawn over TEXT, which DOC is the document of, as a list of
(BEG END . PROPERTIES). OPEN is the (BEG END) whose source is being shown, and HERE
the line being typed on."
  (destructuring-bind (items labels mentions) doc
    (let* ((out nil)
           (*org-look* (lambda (beg end properties) (push (list* beg end properties) out)))
           (table (%org-label-table labels))
           (bib (%org-bibliography items))
           (limit (length text)))
      (setf *org-doc-labels* table)
      (dolist (run (%org-setting-runs items))
        (unless (%org-open-p (second (first run)) (third (car (last run))) open)
          (%look-settings run)))
      (dolist (item items)
        (unless (or (destructuring-bind (beg end) (%org-item-lines item) (%org-open-p beg end open))
                    (%org-held-p item here))
          (case (first item)
            (:setting (when (%org-front-p item) (%look-front item text)))
            (:drawer (%look (second item) (third item) 'hide 'with-above))
            (:heading (%look-heading item))
            (:block (%look-block item limit))
            (:figure (when *org-document-figures* (%look-figure item)))
            (:table
             (%look-table item text here
                          (find-if (lambda (m) (and (<= (second item) (first m)) (<= (second m) (third item))))
                                   mentions))))))
      (dolist (m mentions)
        (unless (%org-open-p (first m) (second m) open) (%look-mention m text table bib)))
      (nreverse out))))

;;; ---------------------------------------------------------------------------
;;; Making the screen be that
;;;
;;; An overlay made here is marked `:org-doc' with the properties it was made with,
;;; so whether it is still the right one is one comparison: the same place, the same
;;; list. Text typed in front of it has moved it along by then.

(defun %org-doc-overlays (&optional (beg (point-min)) (end (point-max)))
  "(ID BEG END) of each overlay this file made that touches BEG..END."
  (remove-if-not (lambda (o) (overlay-get (first o) :org-doc)) (overlays-in beg end)))

(defun %org-doc-put (look)
  "One overlay, for LOOK."
  (destructuring-bind (beg end . properties) look
    (let ((ov (make-overlay beg end)))
      (when ov
        (overlay-put ov :org-doc properties)
        (loop for (key value) on properties by #'cddr
              do (case key
                   (:figure
                    (let ((id (image-file (%org-expand-file (first value)) (second value))))
                      (when id (overlay-put ov 'image id))))
                   ((:opens :mention :shows :org-table :org-cut) (overlay-put ov key value))
                   (t (when value (overlay-put ov key value)))))
        ov))))

(defun %org-doc-overlays-round (standing)
  "`%org-doc-overlays' but for the ones in the tables STANDING, last first."
  (let ((seen (make-hash-table)) (out nil) (to (point-max)))
    (loop for (beg end) in (append standing (list (list nil (point-min))))
          do (when (< end to)
               ;; What is round a table is found on both sides of it.
               (dolist (o (%org-doc-overlays end to))
                 (unless (gethash (first o) seen)
                   (setf (gethash (first o) seen) t)
                   (push o out))))
             (setf to beg))
    out))

(defun %org-doc-apply (looks &optional standing)
  "Make this file's overlays be LOOKS, and let those in the tables STANDING be. Answers
how many were made or taken away."
  (let ((have (make-hash-table :test 'equal)) (new nil) (changed 0) (panels nil))
    (dolist (o (if standing (%org-doc-overlays-round standing) (%org-doc-overlays)))
      (push (first o) (gethash (list* (second o) (third o) (overlay-get (first o) :org-doc)) have)))
    (dolist (look looks)
      (if (gethash look have) (pop (gethash look have)) (push look new)))
    (loop for look being the hash-keys of have using (hash-value ids)
          do (dolist (id ids)
               (when (getf (cddr look) 'panel) (setf panels t))
               (delete-overlay id) (incf changed)))
    (dolist (look (nreverse new))
      (when (getf (cddr look) 'panel) (setf panels t))
      (%org-doc-put look) (incf changed))
    (values changed panels)))

;;; ---------------------------------------------------------------------------
;;; The source of one thing
;;;
;;; What is open is an overlay like any other, over the lines that are shown, so
;;; that it moves with them. Point leaving those lines closes it.

(defvar *org-open* nil
  "The overlay over the lines whose source is shown, or NIL.")

(defun %org-open-range ()
  "(BEG END) of the lines whose source is shown, or NIL."
  (let ((at (and *org-open* (overlay-position *org-open*))))
    (and at (list (car at) (cdr at)))))

(defun %org-thing-at (point)
  "The (BEG END) of the source lines `org-edit-source' shows at POINT, or NIL: of the
smallest thing drawn as something else that POINT is on, or in."
  (destructuring-bind (items labels mentions) (org-parse)
    (declare (ignore labels mentions))
    (flet ((within (beg end) (and (<= beg point) (<= point end))))
      (or (dolist (run (%org-setting-runs items))
            (when (within (second (first run)) (third (car (last run))))
              (return (list (second (first run)) (third (car (last run)))))))
          (let ((best nil))
            (dolist (item items best)
              (let* ((lines (%org-item-lines item))
                     (tail (and (eq (first item) :block) (eighth item)))
                     (from (first lines))
                     (to (max (second lines) (or (second tail) 0))))
                (when (and (member (first item) '(:block :figure :table))
                           (within from to)
                           (or (null best) (>= from (first best))))
                  (setf best lines)))))
          ;; On a heading, or anywhere under it, its drawers.
          (let ((heading nil) (drawer nil))
            (dolist (item items)
              (when (<= (second item) point)
                (case (first item)
                  (:heading (setf heading item drawer nil))
                  (:drawer (when heading (setf drawer item))))))
            (or (and drawer (list (second drawer) (third drawer)))
                (let ((next (and heading
                                 (find-if (lambda (i) (and (eq (first i) :drawer) (= (second i) (1+ (third heading)))))
                                          items))))
                  (and next (list (second next) (third next))))))))))

(defun %org-open-source (range)
  "Show the source of RANGE."
  (when *org-open* (delete-overlay *org-open*))
  (setf *org-open* (make-overlay (first range) (max (second range) (1+ (first range)))))
  (when *org-open*
    (overlay-put *org-open* :org-open t)
    ;; What the block was called, for `%org-close-source' to keep its last line in
    ;; step with.
    (overlay-put *org-open* :fence (%org-fence-at (first range) (second range))))
  (org-document-refresh)
  *org-open*)

(defun org-edit-source ()
  "Show the lines behind what point is in: the `#+begin_src' line of a block with its
options, the name and size of a figure, the properties of a heading, how a reference
is spelled. They go back to being drawn when you leave them."
  (let ((range (%org-thing-at (point)))
        (reference (find-if (lambda (o)
                              (and (overlay-get (first o) :shows) (<= (second o) (point)) (< (point) (third o))))
                            (%org-doc-overlays (point) (1+ (point))))))
    (cond (reference (%org-show-reference (first reference)))
          ((null range) (message "nothing here is drawn as anything but itself"))
          (t (%org-open-source range)
             (when (or (< (point) (first range)) (> (point) (second range)))
               (goto-char (first range))))))
  nil)

(defun %org-fence-at (beg end)
  "(NAME . TAIL) of the block whose `#+begin_' line is in BEG..END, TAIL a marker of
its last line. NIL for anything else."
  (dolist (item (first (org-parse)))
    (when (and (eq (first item) :block) (<= beg (second item)) (<= (second item) end))
      (let ((tail (eighth item)))
        (when tail
          (let ((ov (make-overlay (first tail) (second tail))))
            (return (and ov (cons (fourth item) ov)))))))))

(defun %org-close-source ()
  "Draw again what `org-edit-source' showed. If the block is called something else
now, so is its last line: `#+begin_theorem' made a lemma is a whole edit."
  (let* ((ov (shiftf *org-open* nil))
         (at (and ov (overlay-position ov)))
         (fence (and ov (overlay-get ov :fence)))
         (tail (and fence (overlay-position (cdr fence)))))
    (when (and at tail)
      (let* ((text (buffer-substring (car at) (cdr at)))
             (from (search "#+begin_" text :test #'char-equal))
             (name (and from (subseq text (+ from 8)
                                     (position-if #'%org-white-p text :start (+ from 8))))))
        (when (and name (string/= name "") (not (string-equal name (car fence))))
          (let* ((line (buffer-substring (car tail) (cdr tail)))
                 (cut (search "#+end_" line :test #'char-equal)))
            (when cut
              (replace-region (+ (car tail) cut 6) (cdr tail) name))))))
    (when fence (delete-overlay (cdr fence)))
    (when ov (delete-overlay ov))
    (org-document-refresh)))

;;; ---------------------------------------------------------------------------
;;; Point

(defvar *org-shown* nil
  "The overlay of the reference whose spelling is shown because it is being typed in.")

(defun %org-show-reference (ov)
  "Spell out the reference OV draws as what it refers to, until point leaves it."
  (overlay-put ov 'display nil)
  (overlay-put ov 'intangible nil)
  (setf *org-shown* ov))

(defun %org-reveal (point)
  "Draw the reference `org-edit-source' spelled out again, once POINT has left it.

Being next to one does not spell it out. It is one letter to the cursor, so that is
where you are after every one you put in, and the line would jump each time."
  (let ((at (and *org-shown* (overlay-position *org-shown*))))
    (unless (and at (<= (car at) point) (<= point (cdr at)))
      (when at
        (overlay-put *org-shown* 'display (overlay-get *org-shown* :shows))
        (overlay-put *org-shown* 'intangible (getf (overlay-get *org-shown* :org-doc) 'intangible)))
      (setf *org-shown* nil))))

(defvar *org-echoed* nil "The reference last said something about.")

(defun %org-echo (point)
  "Say what the reference at POINT refers to, once."
  (let ((on (find-if (lambda (o) (and (overlay-get (first o) :mention) (<= (second o) point) (< point (third o))))
                     (%org-doc-overlays point (1+ point)))))
    (unless (eql (first on) *org-echoed*)
      (setf *org-echoed* (first on))
      (when on (message (overlay-get (first on) 'help-echo))))))

(defun org-document-appear ()
  "What point moving, or starting to type, changes. On `point-moved-hook'."
  (when (minor-mode-p 'org-document)
    (let* ((point (point))
           (open (%org-open-range))
           (typing (string= (evil-state) "insert")))
      (when (and *org-held* (not (and typing (= *org-held* (line-number)))))
        (%org-document-draw nil))
      ;; Typing in a row that ends in `…' somewhere: all of it, from here on.
      (when (and typing *org-cells-cut* (null *org-held*)
                 (find-if (lambda (o) (overlay-get (first o) :org-cut)) (%org-doc-overlays (line-start) (line-end))))
        (%org-document-draw nil))
      (when (and *org-open* (or (null open) (< point (first open)) (> point (second open))))
        (%org-close-source))
      (when (and typing (null *org-open*)
                 (find-if (lambda (o) (and (overlay-get (first o) :opens) (<= (second o) point) (<= point (third o))))
                          (%org-doc-overlays (max 0 (1- point)) (1+ point))))
        (let ((range (%org-thing-at point)))
          (when (and range (<= (first range) point) (<= point (second range)))
            (%org-open-source range))))
      (%org-reveal point)
      (unless typing (%org-echo point))))
  nil)

;;; ---------------------------------------------------------------------------
;;; Edits

(defvar *org-drawn* nil "What the buffer was when it was last drawn for an edit.")

(defun org-document-refresh ()
  "Draw this org file again as the document it now is."
  (%org-document-draw :none))

(defun %org-document-draw (standing)
  "`org-document-refresh', or with NIL for STANDING what an edit may have changed of it."
  (when (minor-mode-p 'org-document)
    (setf *org-held* nil
          *org-drawn* (%query "buffer-text-info" 0 0))
    (let* ((text (buffer-string)) (*org-standing* standing) (*org-laid* nil)
           (here (and (string= (evil-state) "insert") (list (line-start) (line-end))))
           (looks (%org-doc-looks (org-parse) text (%org-open-range) here)))
      (multiple-value-bind (changed panels)
          (%org-doc-apply looks (and (listp *org-standing*) *org-standing*))
        (%org-tables-laid)
        (when (plusp changed)
          (setf *org-shown* nil)
          (%org-reveal (point))
          (when (fboundp 'org-latex-renumber) (org-latex-renumber))
          ;; An equation is as wide as the box it is in, when it has a number.
          (when (and panels (fboundp '%org-latex-retypeset)) (%org-latex-retypeset))))))
  nil)

(defvar *org-doc-size* nil
  "(BUFFER . LINES) when the document was last looked at.")

(defun %org-shaping-p (line)
  "Whether LINE may be a part of the document's shape, rather than words in it."
  (let ((i (position-if-not #'%org-blank-p line)))
    (and i
         (or (find (char line i) "#*:|\\[")
             (search "ref{" line) (search "<<" line) (search "[fn:" line) (search "cite" line)
             (search "[[" line) (search "\\label" line)))))

(defun org-document-note-change ()
  "Redraw after an edit that may have changed more than words. On
`after-change-hook', so in a line of prose this is a few comparisons."
  (when (minor-mode-p 'org-document)
    (let* ((size (cons (buffer-name) (line-count)))
           (same (equal size *org-doc-size*)))
      (setf *org-doc-size* size)
      ;; A few keys may have been typed by the time the first of them is looked at, and
      ;; what was drawn for that one is all of them.
      (when (and (or (not same)
                     (%org-shaping-p (line-string))
                     ;; It was part of it a moment ago: the `#' has just been deleted.
                     (find-if (lambda (o) (let ((look (overlay-get (first o) :org-doc))) (and look (not (getf look 'panel)))))
                              (overlays-in (line-start) (line-end))))
                 (not (equal *org-drawn* (%query "buffer-text-info" 0 0))))
        (%org-document-draw nil))))
  nil)

(defun latex-overlays-drawn ()
  "The editor has put up images it was asked for with `latex-overlay'. A table is
laid out by how wide its cells are, and those were spelled out until now."
  (when (and (minor-mode-p 'org-document)
             (find-if (lambda (o) (overlay-get (first o) :org-table)) (%org-doc-overlays)))
    (org-document-refresh))
  nil)

(defun org-document-laid-out ()
  "The text has another width, or equations have arrived: a table's columns are as
wide as what is in them, and a figure as wide as the text."
  (when (minor-mode-p 'org-document) (org-document-refresh))
  nil)

(define-minor-mode org-document
  "Draw an org file as the document it is: a title, boxes for an abstract, a theorem
or a comment, numbered figures and tables with their captions, and references as
what they refer to. The `#+...' lines are still there: `org-edit-source' shows the
ones behind what point is in, and `org-toggle-source' all of them."
  (:on (setf *org-doc-size* (cons (buffer-name) (line-count)))
       (org-document-refresh))
  (:off (when *org-open* (delete-overlay (shiftf *org-open* nil)))
        (setf *org-shown* nil *org-echoed* nil)
        (mapc (lambda (o) (delete-overlay (first o))) (%org-doc-overlays))))

(defvar *org-document* t
  "Whether org files are drawn as documents when they are opened.")

(defvar *org-document-inhibit* nil
  "Functions of no arguments. A buffer one of them answers true in is left as it is:
the tutorial's, whose lessons are about what org looks like in the file.")

(defun org-document-on ()
  "Turn `org-document' on here, unless something says not to. The `org-mode' body
calls this before anything is typeset, since a box is what an equation in it is as
wide as."
  (when (and *org-document*
             (minor-mode-p 'org-modern)
             (notany #'funcall *org-document-inhibit*))
    (unless (enable-minor-mode 'org-document) (org-document-refresh))))

(defvar *org-source-shown* nil
  "The buffers `org-toggle-source' has shown the source of.")

(defun org-toggle-source ()
  "Show this file as it is, every `#+' and `$' of it, or draw it again."
  (let ((name (buffer-name)))
    (cond
      ((member name *org-source-shown* :test #'string=)
       (setf *org-source-shown* (remove name *org-source-shown* :test #'string=))
       (setf *org-latex-auto* t)
       (org-mode)
       (message "drawn"))
      (t
       (push name *org-source-shown*)
       (when (minor-mode-p 'org-document) (org-document))
       (when (minor-mode-p 'org-modern) (org-modern))
       (mapc #'delete-overlay (org-latex-previews (point-min) (point-max)))
       (mapc #'delete-overlay (%org-images))
       (setf *org-latex-auto* nil)
       (message "source"))))
  nil)

(add-hook '*after-change-functions* 'org-document-note-change)
(add-hook '*point-moved-functions* 'org-document-appear)
(add-hook '*text-width-changed-functions* 'org-document-laid-out)

;;; ---------------------------------------------------------------------------
;;; Going there

(defun %org-mention-at (point)
  "The (BEG END KIND NAME) of the reference at POINT, or NIL."
  (find-if (lambda (m) (and (<= (first m) point) (< point (second m)) (string/= (third m) "target")))
           (third (org-parse))))

(defun %org-follow (mention)
  "Go to what MENTION refers to. NIL when it is nothing in this file."
  (destructuring-bind (beg end kind name) mention
    (declare (ignore end))
    (let* ((labels (%org-label-table (second (org-parse))))
           (key (if (string= kind "footnote") (concatenate 'string "fn:" name) (first (%org-split-keys name))))
           (label (and (not (member kind '("cite" "citet") :test #'string=)) (%org-find-label key labels))))
      (cond
        ;; On the footnote itself, back to where it is referred to.
        ((and label (string= kind "footnote") (= beg (fourth label)))
         (let ((m (find-if (lambda (m) (and (string= (third m) "footnote") (string= (fourth m) name) (/= (first m) beg)))
                           (third (org-parse)))))
           (when m (goto-char (first m)) t)))
        (label (goto-char (fourth label)) (message (%org-label-echo label)) t)
        ((member kind '("cite" "citet") :test #'string=)
         (%org-open-citation (first (%org-split-keys name))))))))

(defun %org-open-citation (key)
  "Open the bibliography at KEY."
  (dolist (item (first (org-parse)))
    (when (and (eq (first item) :setting) (string= (fourth item) "bibliography"))
      (let* ((path (%org-expand-file (string-trim "\" " (fifth item))))
             (entries (cdr (gethash path *org-bibliographies*))))
        (when (find key entries :key #'first :test #'string=)
          (let ((line (ignore-errors
                       (with-open-file (in path :external-format :utf-8)
                         (loop for n from 1 for l = (read-line in nil) while l
                               when (search (format nil "{~a," key) l) return n)))))
            (if line (find-file-at (format nil "~a:~d:" path line)) (find-file path))
            (return t)))))))

(define-key "org-mode" "SPC m ." "org-edit-source")
(define-key "org-mode" "SPC m /" "org-toggle-source")
