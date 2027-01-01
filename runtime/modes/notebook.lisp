;;;; notebook.lisp — Jupyter notebooks, cell by cell, and the kernels that run them.
;;;;
;;;; A `.ipynb' opens in `notebook-mode' as text you edit like any other: each
;;;; cell is a header line and its source, and a code cell's outputs follow it
;;;; under a header of their own.
;;;;
;;;;   # %% [markdown] 1f0c2a9e        drawn as  Markdown
;;;;   # %% [code] 7d4b11c0           drawn as  In [3]:
;;;;   # %% [out] 7d4b11c0            drawn as  Out[3]:
;;;;
;;;; The headers are the percent format jupytext and VS Code read, so the
;;;; buffer is a Python file to tree-sitter and to you, and a new cell is a new
;;;; header — typed, or `SPC m o'. The id after the bracket is the cell's id in
;;;; the file, and it is what ties the text back to everything the buffer does
;;;; not show: metadata, attachments and the outputs as Jupyter stored them.
;;;;
;;;; *The file is never the buffer.* `jupyter_bridge.py' (a child, standard
;;;; library only) parses the JSON and hands back each cell's other keys
;;;; already serialised the way nbformat writes them, and `:w' writes the file
;;;; by concatenating those with the sources typed here — byte for byte what
;;;; Jupyter would have written, so a save shows up in `git diff' as the cells
;;;; you changed. The editor's side of that is one claim, `set-codec': saving
;;;; and reverting this buffer ask `notebook-codec' rather than writing the
;;;; buffer's text over the notebook.
;;;;
;;;; *Kernels are on a Jupyter server*, local or not, which is what makes
;;;; remote notebooks the same code as local ones. The first `C-c C-c' starts a
;;;; private server on this machine and a kernel from the notebook's own
;;;; kernelspec. `SPC m k' picks instead: a server URL (a JupyterLab link with
;;;; its `?token=' pasted whole), or `ssh HOST', which finds the servers running
;;;; there, starts one if there are none, and tunnels to it. Then one of the
;;;; server's sessions or kernels, or a new kernel from any of its specs.
;;;;
;;;; *Markdown cells are org*: written in org and drawn as org — faces,
;;;; org-modern's glyphs, LaTeX — see "Markdown cells are org" below.
;;;;
;;;; *A cell says how it stands* beside its number: queued, running and for how
;;;; long, how long it took, or that it failed. A traceback has the line of each
;;;; frame marked, and so has the cell itself. A table of pandas' is laid out from
;;;; its cells, and an output of more than `*notebook-output-lines*' shows its
;;;; first ones until `TAB' asks for the rest.
;;;;
;;;; ponytail: outputs are text in the buffer, so they can be typed over; the
;;;; next run or reload puts them back, and the file always gets the outputs the
;;;; kernel sent. Widgets, and HTML that is no table, show their MIME types only. The
;;;; upgrade for both is outputs as a scene below each cell rather than as text
;;;; in it. Sources are percent format: a source line starting `# %% [' splits
;;;; its cell. A kernel and its tunnel live as long as the bridge, not the
;;;; buffer; killing the buffer leaves them until the editor quits.

(in-package :zemacs)

(defparameter *jupyter-python* "python3"
  "The Python that runs `jupyter_bridge.py'. Any Python 3.8+: the bridge needs
nothing outside the standard library.")

(defparameter *jupyter-program* "jupyter"
  "The `jupyter' that starts a local server. A `.venv/bin/jupyter' in the
notebook's directory, or a directory above it, is used instead when there is
one — it is by construction the one with the project's packages.")

(defparameter *jupyter-remote-program* "jupyter"
  "The `jupyter' run on a remote host over ssh, through its login shell — so a
PATH set in the profile applies. Set a full path when the right one is only on
PATH in interactive shells (conda's `init' block in `.bashrc').")

(defparameter *notebook-image-width* 50
  "The widest a plot is drawn, in ems.")

(defparameter *notebook-code-band* nil
  "The face whose colour is the band behind a code cell, or NIL for none.")

(defparameter *notebook-header-band* nil
  "The face whose colour is the band behind a cell's header, or NIL for none.")

(defparameter *notebook-output-lines* 20
  "How many lines of a cell's output are shown before the rest of a longer one is
folded away under \"80 more lines\". NIL to show every output whole.")

(defparameter *notebook-table-width* 90
  "The widest a table of pandas' is drawn, in characters. Columns are left out of the
middle of a wider one.")

(defparameter *jupyter-servers-file* (zemacs-file "jupyter-servers.lisp")
  "Where the servers `SPC m k' connected to are remembered, newest first.")

(defstruct notebook
  buffer             ; its buffer id
  path               ; its file, as of the last load
  cells              ; cell id -> `nbcell'
  tail               ; the file's top-level keys but "cells", as (KEY . JSON)
  spec               ; the kernelspec named in the file's metadata
  language           ; the tree-sitter language its code is coloured as
  rendered           ; T once the buffer holds cells rather than the file's JSON
  stale              ; T when it changed while not on screen: redraw on arrival
  url token kernel   ; the server and kernel it is attached to
  name               ; what the kernel is called, which outlives it
  mark               ; the overlay down the cell point is in
  connecting         ; T while a kernel is being found
  queue              ; closures waiting for one
  running            ; ids of cells the kernel has not finished
  overlays
  org                ; the markdown cells' overlays, kept across a redraw
  shape)             ; the cells' kinds, outputs aside, when `org' was drawn

(defstruct nbcell
  pairs              ; (KEY . JSON) for every key Lisp does not own
  count              ; execution_count
  display            ; ((KIND TEXT-OR-PATH MORE) ...) — what the bridge says to show
  items              ; (DISPLAY . ITEMS): `%nb-items' of it, worked out once
  state took         ; how its run stands: see `%nb-standing'
  code               ; the source that was run
  clock              ; the overlay that says so, while it runs
  whole)             ; T when all of a long output is to be seen

(defvar *notebooks* (make-hash-table)
  "Buffer id -> its `notebook'. DEFVAR so a config reload keeps every kernel.")

(defvar *nb-bridge* nil "The `jupyter_bridge.py' connection.")
(defvar *nb-local-server* nil "(URL TOKEN) of the private local server, once started.")
(defvar *nb-local-waiters* nil
  "(NOTEBOOK . CONTINUATION) for everything waiting on that server while it
starts, so two notebooks run at once share one server rather than racing to two.")
(defvar *nb-random* (make-random-state t))

;;; ---------------------------------------------------------------------------
;;; The bridge

(defun %nb-notify (conn method params)
  (declare (ignore conn))
  (cond ((string= method "jupyter/output") (%nb-output params))
        ((string= method "jupyter/tick") (%nb-tick params))
        ((string= method "jupyter/closed")
         (let ((nb (%nb-of params)))
           (when nb
             (setf (notebook-kernel nb) nil)
             (%nb-none-running nb)
             (%nb-redecorate nb)
             (message "jupyter: the kernel connection closed — C-c C-c reconnects"))))))

(defun %nb-of (params)
  "The notebook a note from the bridge is about."
  (gethash (parse-integer (jget params "key") :junk-allowed t) *notebooks*))

(defun %nb-none-running (nb)
  "Nothing NB's kernel was running, or had yet to, will be finished."
  (dolist (id (notebook-running nb))
    (setf (nbcell-state (%nb-cell nb id)) :stopped))
  (setf (notebook-running nb) nil))

(defun %nb-bridge-gone (conn report)
  "The bridge died, and every kernel, server and tunnel it held with it."
  (declare (ignore conn))
  (setf *nb-bridge* nil *nb-local-server* nil *nb-local-waiters* nil)
  (maphash (lambda (k nb) (declare (ignore k))
             (setf (notebook-kernel nb) nil (notebook-connecting nb) nil
                   (notebook-queue nb) nil)
             (%nb-none-running nb)
             (%nb-redecorate nb))
           *notebooks*)
  (message (format nil "jupyter: the bridge stopped — ~a" report)))

(defun %nb-bridge ()
  (or (and (rpc-live-p *nb-bridge*) *nb-bridge*)
      (setf *nb-bridge*
            (rpc-start *jupyter-python*
                       :args (list (namestring (runtime-file "jupyter_bridge.py")))
                       :name "jupyter"
                       :on-notify #'%nb-notify
                       :on-exit #'%nb-bridge-gone))))

(defun %nb-call (method params on-ok &optional on-fail)
  "Ask the bridge METHOD; ON-OK gets the result. A failure is said in the status
line, and ON-FAIL (if any) is called with no arguments so a caller can unwind."
  (let ((conn (%nb-bridge)))
    (if (null conn)
        (progn (message (format nil "jupyter: cannot run ~a" *jupyter-python*))
               (when on-fail (funcall on-fail)))
        (rpc-request conn method params
                     (lambda (result error)
                       (if error
                           (progn (message (format nil "jupyter: ~a" (jget error "message")))
                                  (when on-fail (funcall on-fail)))
                           (funcall on-ok result)))))))

;;; ---------------------------------------------------------------------------
;;; The buffer's text: sections, and making them

(defun %nb-prefixp (prefix string &optional (start 0))
  (let ((end (+ start (length prefix))))
    (and (<= end (length string)) (string= prefix string :start2 start :end2 end))))

(defun %nb-sections (text)
  "Every cell in TEXT, in order, as (KIND ID START BODY END): the header line
starts at START, the source at BODY, and the next header at END. Text above the
first header is a code cell of its own with no id, so nothing typed there is
lost when the file is written."
  (let ((heads '()) (pos 0) (n (length text)))
    (loop while (< pos n)
          do (let ((eol (or (position #\Newline text :start pos) n)))
               (when (%nb-prefixp "# %% [" text pos)
                 (let ((close (position #\] text :start pos :end eol)))
                   (when close
                     (push (list (string-downcase (subseq text (+ pos 6) close))
                                 (string-trim " " (subseq text (1+ close) eol))
                                 pos (min n (1+ eol)))
                           heads))))
               (setf pos (1+ eol))))
    (setf heads (nreverse heads))
    (let ((first-start (if heads (third (first heads)) n)))
      (when (string/= "" (string-trim '(#\Space #\Tab #\Newline #\Return)
                                      (subseq text 0 first-start)))
        (push (list "code" "" 0 0) heads)))
    (loop for (h . rest) on heads
          collect (append h (list (if rest (third (first rest)) n))))))

(defun %nb-body (text section)
  "SECTION's source: its lines, less the newline that ends the last of them."
  (destructuring-bind (kind id start body end) section
    (declare (ignore kind id start))
    (let ((s (subseq text body end)))
      (if (and (plusp (length s)) (char= (char s (1- (length s))) #\Newline))
          (subseq s 0 (1- (length s)))
          s))))

(defun %nb-new-id ()
  (format nil "~(~8,'0x~)" (random #xffffffff *nb-random*)))

(defun %nb-header (kind id) (format nil "# %% [~a] ~a~%" kind id))

(defun %nb-defuse (s)
  "S with a space before any line that would read as a cell header — output
printing a percent-format file must not become cells. Outputs are never written
back from the buffer, so the space costs nothing."
  (with-output-to-string (out)
    (loop for (line . more) on (split-string s #\Newline)
          do (when (%nb-prefixp "# %% [" line) (write-char #\Space out))
             (write-string line out)
             (when more (write-char #\Newline out)))))

;;; A table

(defun %nb-number-p (text)
  "True of what belongs at the right of its column: 12, -0.5, 1.2e+05, 3,400, 7%."
  (and (some #'digit-char-p text)
       (every (lambda (c) (or (digit-char-p c) (find c "+-.,eE%"))) text)
       (find (char text 0) "0123456789+-.")))

(defun %nb-fit (text width right)
  "TEXT in exactly WIDTH characters, against the right of them when RIGHT."
  (let* ((text (if (> (length text) width) (concatenate 'string (subseq text 0 (1- width)) "…") text))
         (air (make-string (- width (length text)) :initial-element #\Space)))
    (if right (concatenate 'string air text) (concatenate 'string text air))))

(defun %nb-narrower (rows widths)
  "ROWS and WIDTHS with columns left out of the middle, and one of ellipses for them,
until what is left fits `*notebook-table-width*'."
  (let ((n (length widths)) (left '()) (right '()) (room (- *notebook-table-width* 3)))
    (if (<= (+ (reduce #'+ widths) (* 2 (1- n))) *notebook-table-width*)
        (values rows widths)
        ;; From both ends in turn, as pandas does it.
        (let ((cols (loop for i below (floor (1+ n) 2)
                          collect i unless (= i (- n i 1)) collect (- n i 1))))
          (loop for c in cols
                while (>= (decf room (+ 2 (nth c widths))) 0)
                do (if (< c (/ n 2)) (push c left) (push c right)))
          (setf left (nreverse left))
          (flet ((pick (list gap) (append (loop for c in left collect (nth c list)) (list gap)
                                          (loop for c in right collect (nth c list)))))
            (values (loop for r in rows collect (pick r "…")) (pick widths 1)))))))

(defun %nb-table (table)
  "TABLE, the bridge's reading of a data frame, as text in columns: its titles, a rule
under them, its rows. Second, the places in that text that are not its plain words:
(START END WHAT), WHAT being :head, :rule, :index or :foot."
  (let* ((heads (length (jget table "head"))) (spots '())
         (all (mapcar (lambda (r) (mapcar (lambda (c) (substitute #\Space #\Newline c)) r))
                      (append (jget table "head") (jget table "rows"))))
         (widths (apply #'mapcar (lambda (&rest col) (min 40 (reduce #'max col :key #'length))) all)))
    (multiple-value-bind (rows widths) (%nb-narrower all widths)
      (let ((right (apply #'mapcar
                          (lambda (&rest col)
                            (let ((col (remove-if (lambda (c) (member c '("" "NaN" "None" "…") :test #'string=)) col)))
                              (and col (every #'%nb-number-p col))))
                          (or (nthcdr heads rows) rows))))
        (values
         (with-output-to-string (out)
           (let ((at 0))
             (flet ((line (text what &optional end)
                      (when what (push (list at (+ at (or end (length text))) what) spots))
                      (write-string text out)
                      (incf at (length text))))
               (loop for row in rows for i from 0
                     do (when (= i heads)
                          (when (plusp heads)
                            (line (make-string (+ (reduce #'+ widths) (* 2 (1- (length widths))))
                                               :initial-element #\─)
                                  :rule)
                            (line (string #\Newline) nil)))
                        (line (format nil "~{~a~^  ~}" (mapcar #'%nb-fit row widths right))
                              (if (< i heads) :head :index)
                              (if (< i heads) nil (first widths)))
                        (unless (= i (1- (length rows))) (line (string #\Newline) nil)))
               (when (string/= (jget table "foot") "")
                 (line (string #\Newline) nil)
                 (line (jget table "foot") :foot)))))
         (nreverse spots))))))

(defun %nb-items (cell)
  "What CELL shows, as the lines it takes up: (KIND TEXT-IN-BUFFER PAYLOAD) for each.
Asked several times for one redraw, and a table is some work, so it is kept for as long
as what the bridge said is the same."
  (let ((display (nbcell-display cell)))
    (unless (and (nbcell-items cell) (eq (car (nbcell-items cell)) display))
      (setf (nbcell-items cell)
            (cons display
                  (loop for (kind text more) in display
                        collect (cond ((string= kind "image") (list kind "[image]" text))
                                      ((string= kind "table")
                                       (multiple-value-bind (shown spots) (%nb-table more)
                                         (list kind (%nb-defuse shown) spots)))
                                      (t (list kind (%nb-defuse text) more)))))))
    (cdr (nbcell-items cell))))

(defun %nb-out-text (nb id)
  "The text of a code cell's outputs, header included; empty for none."
  (let ((cell (gethash id (notebook-cells nb))))
    (if (or (null cell) (null (nbcell-display cell)))
        ""
        (with-output-to-string (s)
          (write-string (%nb-header "out" id) s)
          (dolist (item (%nb-items cell))
            (write-string (second item) s)
            (terpri s))))))

(defun %nb-render (nb cells)
  "The whole buffer for CELLS, the bridge's parse."
  (with-output-to-string (s)
    (dolist (c cells)
      (let ((id (jget c "id")) (kind (jget c "type")))
        (write-string (%nb-header kind id) s)
        (format s "~a~%" (or (jget c "source") ""))
        (when (string= kind "code")
          (write-string (%nb-out-text nb id) s))))))

(defun %nb-cell (nb id)
  (or (gethash id (notebook-cells nb))
      (setf (gethash id (notebook-cells nb)) (make-nbcell))))

(defun %nb-pairs (list)
  "The bridge's [[KEY, JSON], ...] as an alist."
  (mapcar (lambda (p) (cons (first p) (second p))) list))

(defun %nb-after-newline (text pos new)
  "NEW, with a newline first if POS in TEXT is not at the start of a line — a
file that ends without one must not glue a header onto its last line."
  (if (and (plusp pos) (char/= (char text (1- pos)) #\Newline))
      (concatenate 'string (string #\Newline) new)
      new))

;;; ---------------------------------------------------------------------------
;;; Writing to the buffer
;;;
;;; Every edit goes through `%nb-edit', by buffer id and against the version the
;;; text was read at. Output arrives for a notebook whether or not it is on
;;; screen, and a keystroke can land between reading the text and writing it;
;;; `%replace-buffer-range' refuses a stale edit, and FN is simply asked again
;;; with the new text. It also keeps the cursor where it was relative to the
;;; text around it, which `replace-region' does not.

(defun %nb-text (id) (%query-string "buffer-text" id 0))

(defun %nb-edit (id fn)
  "Call FN with buffer ID's text; it answers (START END NEW) or NIL for no
edit. T once applied (or not needed), NIL if the buffer is gone."
  (loop repeat 8
        for info = (%query "buffer-text-info" id 0)
        while info
        do (let ((edit (funcall fn (%nb-text id))))
             (when (or (null edit) (apply #'%replace-buffer-range id (second info) edit))
               (return t)))))

(defun %nb-live-p (nb)
  (eql (first (%query "buffer-text-info" 0 0)) (notebook-buffer nb)))

(defun %nb-find (secs kind id)
  (find-if (lambda (s) (and (string= (first s) kind) (string= (second s) id))) secs))

;;; ---------------------------------------------------------------------------
;;; Drawing it

(defun %nb-label (nb kind id)
  (let* ((cell (gethash id (notebook-cells nb)))
         (count (cond ((member id (notebook-running nb) :test #'string=) "*")
                      ((and cell (nbcell-count cell)))
                      (t " "))))
    (cond ((string= kind "code") (format nil "In [~a]:" count))
          ((string= kind "out") (format nil "Out[~a]:" count))
          ((string= kind "markdown") "Markdown")
          (t (string-capitalize kind)))))

(defun %nb-time (seconds)
  "SECONDS as somebody would say them: 30 ms, 1.2 s, 34 s, 2 min 5 s."
  (cond ((< seconds 1) (format nil "~d ms" (round (* 1000 seconds))))
        ((< seconds 10) (format nil (if (integerp seconds) "~d s" "~,1f s") seconds))
        ((< seconds 60) (format nil "~d s" (floor seconds)))
        (t (multiple-value-bind (min sec) (floor (floor seconds) 60) (format nil "~d min ~d s" min sec)))))

(defun %nb-standing (cell)
  "How CELL's run stands, in words, and the face that says it; NIL for a cell that has
not been run since the notebook was opened."
  (let ((took (nbcell-took cell)))
    (ecase (nbcell-state cell)
      ((nil) nil)
      (:queued (values "queued" "comment"))
      (:running (values (format nil "running~@[ ~a~]" (and took (>= took 1) (%nb-time (floor took)))) "warning"))
      (:done (values (%nb-time (or took 0)) "comment"))
      (:failed (values (format nil "failed~@[ after ~a~]" (and took (%nb-time took))) "error"))
      (:skipped (values "not run: one before it failed" "warning"))
      (:stopped (values "stopped" "warning")))))

(defun %nb-say-kernel (nb)
  "The kernel and what it is doing, beside the mode's name on the modeline."
  (let ((todo (length (notebook-running nb))))
    (mode-line-process
     (cond ((notebook-connecting nb) "starting a kernel")
           ((null (notebook-name nb)) nil)
           ((null (notebook-kernel nb)) (format nil "~a is gone" (notebook-name nb)))
           ((zerop todo) (notebook-name nb))
           ((= todo 1) (format nil "~a, busy" (notebook-name nb)))
           (t (format nil "~a, ~d to run" (notebook-name nb) todo)))
     (notebook-buffer nb))))

(defun %nb-overlay (nb beg end &rest props)
  (let ((ov (and (< beg end) (make-overlay beg end))))
    (when ov
      (if (getf props :nb-org)
          (push ov (notebook-org nb))
          (push ov (notebook-overlays nb)))
      (loop for (k v) on props by #'cddr do (overlay-put ov k v)))
    ov))

;;; ponytail: every overlay is rebuilt on every redraw, up to ten times a second
;;; while a cell streams. Fine at notebook sizes; the upgrade is redrawing only
;;; the cell whose output changed.
(defun %nb-shape (secs)
  "What the markdown cells' drawing depends on: every cell's kind, in order.
Outputs are left out, so output arriving does not redraw any org."
  (loop for s in secs unless (string= (first s) "out") collect (first s)))

(defun %nb-decorate (nb &optional org)
  "Redraw every header, band and plot of the live buffer, which is NB's — and
the markdown cells as org too when ORG, or when cells came or went or changed
kind. Otherwise their overlays stand: nothing but typing in a cell changes one,
and `%nb-org-change' redraws that cell. Output streams in through here ten times
a second, and a notebook of prose is most of the cost of a full redraw."
  (mapc #'delete-overlay (notebook-overlays nb))
  (setf (notebook-overlays nb) nil)
  (%nb-say-kernel nb)
  (let* ((text (buffer-string)) (secs (%nb-sections text)) (at (point))
         (org (or org (not (equal (%nb-shape secs) (notebook-shape nb))))))
    (when org
      (%nb-forget-revealed (notebook-org nb))
      (mapc #'delete-overlay (notebook-org nb))
      (setf (notebook-org nb) nil
            (notebook-shape nb) (%nb-shape secs)))
    (dolist (sec secs)
      (destructuring-bind (kind id start body end) sec
        (when (< start body) (%nb-draw-header nb text sec))
        (when (< body end)
          (let ((last (max (1+ body) (1- end))))
            (cond ((string= kind "code")
                   (%nb-overlay nb body last 'line-background *notebook-code-band*)
                   (%nb-mark-failed nb text sec))
                  ((string= kind "out") (%nb-decorate-out nb text id body end))
                  ((string= kind "markdown") (when org (%nb-draw-org nb text body end at)))
                  (t (%nb-overlay nb body last 'face "default")))))))
    (%nb-mark-cell nb (%nb-section-at secs at) secs)))

(defun %nb-label-face (kind)
  "What is asked in green and what is answered in red, as Jupyter's own terminal has
them, and the word over prose out of the way."
  (cond ((string= kind "code") "git-added") ((string= kind "out") "git-removed") (t "comment")))

(defun %nb-draw-header (nb text sec)
  "The header of SEC: what the cell is, and beside that how its run stands. The words
take the place of the id, which is of use to nobody but the file."
  (destructuring-bind (kind id start body end) sec
    (declare (ignore end))
    (let* ((cell (and (string= kind "code") (gethash id (notebook-cells nb))))
           (eol (if (char= (char text (1- body)) #\Newline) (1- body) body))
           (split (and cell (nbcell-state cell) (string/= id "") (position #\Space text :start (+ start 5) :end eol))))
      (%nb-overlay nb start (or split eol)
                   'display (%nb-label nb kind id) 'face (%nb-label-face kind) 'weight 'bold 'slant 'normal
                   'line-background *notebook-header-band* 'line-rule (string/= kind "out"))
      (when split
        (multiple-value-bind (words face) (%nb-standing cell)
          (setf (nbcell-clock cell)
                (%nb-overlay nb split eol 'display (format nil "  ~a" words) 'face face 'slant 'normal)))))))

;;; ---------------------------------------------------------------------------
;;; The cell point is in

(defun %nb-mark-cell (nb sec secs)
  "Mark SEC, one of SECS, as the cell point is in: a bar down the side of it, its
outputs too. Nothing is done when it is marked already, which is what most keys find."
  (let* ((beg (and sec (third sec)))
         (end (and sec (max (1+ beg) (1- (%nb-cell-end secs sec)))))
         (at (and (notebook-mark nb) (overlay-position (notebook-mark nb)))))
    (unless (or (null sec) (and at (= (car at) beg) (= (cdr at) end)))
      (when (notebook-mark nb) (delete-overlay (notebook-mark nb)))
      (let ((ov (make-overlay beg end)))
        (when ov
          (overlay-put ov 'line-bar "accent"))
        (setf (notebook-mark nb) ov)))))

;;; ---------------------------------------------------------------------------
;;; Markdown cells are org
;;;
;;; A markdown cell is written in org and drawn as org: org's faces from
;;; `highlight', which colours a string as a language whatever the buffer is,
;;; then org-modern's glyphs over them — bullets, links, checkboxes, emphasis
;;; with its markers hidden and revealed under the cursor — and LaTeX typeset by
;;; `org-latex.lisp', which this mode hosts (`*org-hosts*'), so `$x^2$' in a cell
;;; is an equation and a `$' in code is not. The file keeps the org source as
;;; the cell's text: Jupyter shows it as markdown, which reads, mostly.
;;;
;;; Order is priority: of overlapping overlays the newest wins, so the default
;;; face (hiding the kernel language's colours) goes down first and the glyphs
;;; last. Every one is marked `:nb-org', so a cell can be redrawn by itself.
;;;
;;; ponytail: what an org *buffer* adds by being one is not here — TAB folding,
;;; table alignment, `RET' on a link, inline figures. Each is a command over the
;;; whole buffer; the upgrade is narrowing it to the cell, or `C-c '' editing a
;;; cell in an org buffer of its own.

(defun %nb-draw-org (nb text body end at)
  "Draw the markdown cell BODY..END of TEXT as org. AT is point, so markup the
cursor is in is born revealed."
  (let ((src (subseq text body end)))
    (%nb-overlay nb body (max (1+ body) (1- end)) 'face "default" :nb-org t)
    (dolist (run (highlight "org" src))
      (destructuring-bind (a b face) run
        (%nb-overlay nb (+ body a) (+ body b) 'face face :nb-org t)))
    (dolist (hit (%org-modern-scan src))
      (destructuring-bind (a b kind str) hit
        (let ((ov (%org-modern-draw (+ body a) (+ body b) kind str at)))
          (when ov
            (overlay-put ov :nb-org t)
            (push ov (notebook-org nb))))))))

(defun %nb-forget-revealed (doomed)
  "Tell org-modern its open overlay is about to go, when it is among DOOMED. An
overlay id can be handed out again, and org-modern holding a dead one would
take the next overlay to get that id for one already open and never open it."
  (when (member *org-modern-revealed* doomed)
    (setf *org-modern-revealed* nil)))

(defun %nb-prose ()
  "(BEG . END) of every markdown cell in the live notebook: its org prose."
  (loop for (kind nil nil body end) in (%nb-sections (buffer-string))
        when (string= kind "markdown") collect (cons body end)))

(pushnew (cons 'notebook-mode '%nb-prose) *org-hosts* :key #'car)

(defun %nb-org-change ()
  "Redraw the markdown cell being typed in, or every cell when an edit made,
unmade or retyped a header. On the change hook.

One `buffer-string' and a scan per keystroke in a notebook: cells are found by
their headers and nothing cheaper knows where one ends. A notebook is small
beside the files org-modern redraws a line at a time for."
  (let ((nb (gethash (first (%query "buffer-text-info" 0 0)) *notebooks*)))
    (when (and nb (notebook-rendered nb))
      (let* ((text (buffer-string)) (secs (%nb-sections text)) (at (point)))
        (if (not (equal (%nb-shape secs) (notebook-shape nb)))
            (%nb-decorate nb t)
            (let ((sec (find-if (lambda (s) (<= (third s) at)) secs :from-end t)))
              (when (and sec (string= (first sec) "markdown"))
                (destructuring-bind (kind id start body end) sec
                  (declare (ignore kind id start))
                  (let ((old (loop for (o) in (overlays-in body (max (1+ body) end))
                                   when (overlay-get o :nb-org) collect o)))
                    (%nb-forget-revealed old)
                    (mapc #'delete-overlay old)
                    (setf (notebook-org nb) (set-difference (notebook-org nb) old))
                    (%nb-draw-org nb text body end at))))))))))

(add-hook '*after-change-functions* '%nb-org-change)

;;; ---------------------------------------------------------------------------
;;; Drawing what came out

(defun %nb-decorate-out (nb text id body end)
  (let* ((cell (gethash id (notebook-cells nb)))
         (expected (%nb-out-text nb id))
         (header (length (%nb-header "out" id))))
    (if (or (string= expected "")
            (/= (- end body) (- (length expected) header))
            (< body header)
            (string/= expected (subseq text (- body header) end)))
        ;; Typed over: still an output, but no longer the one described.
        (%nb-overlay nb body (max (1+ body) (1- end)) 'face "comment")
        (let ((pos body))
          (loop for (kind shown payload) in (%nb-items cell)
                for to = (+ pos (length shown))
                do (cond ((string= kind "image")
                          (let ((img (image-file payload *notebook-image-width*)))
                            (when img (%nb-overlay nb pos to 'image img))))
                         ((string= kind "traceback") (%nb-draw-traceback nb pos shown payload))
                         ((string= kind "table")
                          (%nb-overlay nb pos to 'face "default")
                          (loop for (a b what) in payload
                                do (%nb-overlay nb (+ pos a) (+ pos b) 'face (if (eq what :head) "default" "comment")
                                                'weight (if (eq what :head) 'bold 'normal))))
                         ((string= kind "error") (%nb-overlay nb pos to 'face "warning"))
                         (t (%nb-overlay nb pos to 'face "default")))
                   (unless (or (nbcell-whole cell) (member kind '("image" "traceback") :test #'string=))
                     (%nb-fold-rest nb pos shown))
                   (setf pos (1+ to)))))))

(defun %nb-long-p (shown)
  "Where in SHOWN, an output, the part of it to fold away starts, and how many lines
that is; NIL when it is not long. A few lines too many are no reason to hide them."
  (when *notebook-output-lines*
    (let ((at 0) (lines (count #\Newline shown)))
      (when (> lines (+ *notebook-output-lines* 3))
        (loop repeat *notebook-output-lines* do (setf at (1+ (position #\Newline shown :start at))))
        ;; The line that stays is drawn as what is folded under it, and an empty one
        ;; has nothing to draw in the place of.
        (loop for left from (- lines *notebook-output-lines* -1) downto 2
              for eol = (position #\Newline shown :start at)
              do (if (eql eol at) (incf at) (return (values at left eol))))))))

(defun %nb-fold-rest (nb pos shown)
  "Fold what is past the first lines of SHOWN, which is at POS, under a line that says
how much that is."
  (multiple-value-bind (at left eol) (%nb-long-p shown)
    (when at
      ;; The fold puts an ellipsis after it.
      (%nb-overlay nb (+ pos at) (+ pos eol) 'face "link"
                   'display (format nil "~:d more line~:p, TAB shows all" left))
      (%nb-overlay nb (+ pos at) (+ pos (length shown)) 'fold t))))

(defun %nb-code-line (line)
  "Of a LINE of a traceback that has one of the program's in it, where that starts and
whether it is the one the frame is at: `----> 5     return x / 0'."
  (let* ((arrow (and (char= (char line 0) #\-) (search "> " line)))
         (digit (position-if #'digit-char-p line))
         (past (and digit (position-if-not #'digit-char-p line :start digit))))
    (when (and digit
               (every (lambda (c) (or (char= c #\Space) (and arrow (find c "->")))) (subseq line 0 digit))
               (or arrow (> digit 1))
               (or (null past) (char= (char line past) #\Space)))
      (values (min (length line) (1+ (or past (length line)))) (and arrow t)))))

(defun %nb-draw-traceback (nb pos shown name)
  "The traceback SHOWN at POS, of an exception called NAME: the program's lines in their
colours, the one each frame is at on a ground of its own, and the last word in red."
  (let ((code '()) (size 0) (at 0))
    (dolist (line (split-string shown #\Newline))
      (let ((beg (+ pos at)) (end (+ pos at (length line))))
        (when (plusp (length line))
          (multiple-value-bind (from here) (%nb-code-line line)
            (cond (from
                   (%nb-overlay nb beg (+ beg from) 'face (if here "error" "comment") 'weight (if here 'bold 'normal))
                   (when here (%nb-overlay nb beg end 'line-background "region"))
                   (push (list size (+ beg from) (subseq line from)) code)
                   (incf size (1+ (- (length line) from))))
                  ((%nb-prefixp name line)
                   (%nb-overlay nb beg end 'face "error")
                   (%nb-overlay nb beg (+ beg (length name)) 'weight 'bold)
                   ;; Set against the 75th column, which a narrow window wraps.
                   (let ((rest (search "Traceback (" line)))
                     (when rest
                       (%nb-overlay nb (+ beg (length name)) (+ beg rest) 'display "  ")
                       (%nb-overlay nb (+ beg rest) end 'face "comment"))))
                  ;; IPython's own rule across the top, where the cell has one.
                  ((every (lambda (c) (char= c #\-)) line)
                   (%nb-overlay nb beg end 'hide t))
                  ((or (%nb-prefixp "File " line) (search "In[" line) (search "In [" line))
                   (%nb-overlay nb beg end 'face "function"))
                  (t (%nb-overlay nb beg end 'face "comment")))))
        (incf at (1+ (length line)))))
    (setf code (nreverse code))
    ;; All of the program's lines at once: a frame's few are coloured as the text they
    ;; are, and asking for each by itself would read a string's second line as code.
    (when (and code (< size 20000))
      (loop for (a b face) in (highlight (or (notebook-language nb) "python")
                                         (format nil "~{~a~^~%~}" (mapcar #'third code)))
            do (loop for (from buffer text) in code
                     for lo = (max a from) for hi = (min b (+ from (length text)))
                     when (< lo hi)
                       do (%nb-overlay nb (+ buffer (- lo from)) (+ buffer (- hi from)) 'face face))))))

(defun %nb-failed-line (cell)
  "The line of CELL's own source that its run failed at, counted from 1, or NIL: the
last frame of the traceback that is in this cell, by the number it was run under."
  (let ((trace (and (eq (nbcell-state cell) :failed)
                    (second (find "traceback" (nbcell-display cell) :key #'first :test #'string=)))))
    (when (and trace (nbcell-count cell))
      (let* ((name (format nil "In[~a], line " (nbcell-count cell)))
             (at (search name trace :from-end t)))
        (and at (parse-integer trace :start (+ at (length name)) :junk-allowed t))))))

(defun %nb-mark-failed (nb text sec)
  "Mark the line of SEC, a code cell, that its last run failed at, until what is there is
not what was run."
  (destructuring-bind (kind id start body end) sec
    (declare (ignore kind start))
    (let* ((cell (gethash id (notebook-cells nb)))
           (line (and cell (%nb-failed-line cell))))
      (when (and line (equal (nbcell-code cell) (%nb-body text sec)))
        (let ((at body))
          (loop repeat (1- line)
                do (let ((eol (position #\Newline text :start at :end end)))
                     (if eol (setf at (1+ eol)) (return))))
          (let ((eol (or (position #\Newline text :start at :end end) end)))
            (%nb-overlay nb at eol 'line-background "region" 'gutter "▶" 'gutter-face "error")))))))

(defun %nb-redecorate (nb)
  "Redraw NB now if it is on screen, or when it next is."
  (if (%nb-live-p nb)
      (%nb-decorate nb)
      (progn (%nb-say-kernel nb)
             (setf (notebook-stale nb) t))))

(defun %nb-show (nb)
  "NB's language and drawing, now or when it is next on screen."
  (if (%nb-live-p nb)
      (progn (setf (notebook-stale nb) nil)
             (set-language (notebook-language nb))
             (%nb-decorate nb t)
             ;; The cells' equations, as an org file arrives typeset.
             (org-latex-preview-new)
             (when (fboundp 'video-inline-new) (video-inline-new)))
      (setf (notebook-stale nb) t)))

(defun %nb-switched ()
  "A notebook coming on screen catches up with what happened while it was not."
  (let ((nb (gethash (first (%query "buffer-text-info" 0 0)) *notebooks*)))
    (when (and nb (notebook-stale nb))
      (%nb-show nb))))

(pushnew '%nb-switched *buffer-switch-functions*)

;;; ---------------------------------------------------------------------------
;;; The codec: the file in, the file out

(defun notebook-codec (op id path)
  "What the editor asks to read and write a notebook buffer's file — see
`set-codec'. OP is :load (the buffer holds the file's JSON; show it as cells)
or :save (answer the file's text for PATH)."
  (ecase op
    (:load (%nb-load id path))
    (:save (%nb-save id path))))

(defun %nb-load (id path)
  (let ((json (%nb-text id))
        (old (gethash id *notebooks*)))
    ;; From here until the parse lands, the buffer is the file's JSON again,
    ;; and a save must write it as it stands.
    (when old (setf (notebook-rendered old) nil))
    (when json
      (%nb-call "parse" (jobj "text" json)
        (lambda (r)
          (let ((nb (or (gethash id *notebooks*)
                        (setf (gethash id *notebooks*)
                              (make-notebook :buffer id :cells (make-hash-table :test #'equal))))))
            (setf (notebook-path nb) path
                  (notebook-tail nb) (%nb-pairs (jget r "tail"))
                  (notebook-spec nb) (jget r "kernel")
                  (notebook-language nb) (jget r "language"))
            (clrhash (notebook-cells nb))
            (dolist (c (jget r "cells"))
              (setf (gethash (jget c "id") (notebook-cells nb))
                    (make-nbcell :pairs (%nb-pairs (jget c "pairs"))
                                 :count (jget c "count")
                                 :display (jget c "display"))))
            (when (%query "buffer-text-info" id 0)
              (%do "load-text" (%nb-render nb (jget r "cells")) id 0)
              (setf (notebook-rendered nb) t)
              (%nb-show nb))))))))

(defun %nb-source-json (source)
  "SOURCE as nbformat writes it: a list of lines, each keeping its newline."
  (if (string= source "")
      "[]"
      (let ((lines (loop with start = 0
                         for i = (position #\Newline source :start start)
                         collect (subseq source start (and i (1+ i)))
                         while (and i (< (1+ i) (length source)))
                         do (setf start (1+ i)))))
        (format nil "[~%~{    ~a~^,~%~}~%   ]" (mapcar #'json-string lines)))))

(defun %nb-valid-id-p (id)
  "nbformat's rule for a cell id: 1 to 64 of letters, digits, `-' and `_'."
  (and (<= 1 (length id) 64)
       (every (lambda (c) (or (alphanumericp c) (char= c #\-) (char= c #\_))) id)
       (every (lambda (c) (< (char-code c) 128)) id)))

(defun %nb-kind (kind)
  "A header's kind as a cell_type nbformat accepts; anything unknown is code."
  (cond ((member kind '("code" "markdown" "raw") :test #'string=) kind)
        ((member kind '("md" "text") :test #'string=) "markdown")
        (t "code")))

(defun %nb-cell-json (nb kind from id source)
  "One cell, written as nbformat writes it. FROM is the id its keys are kept
under, ID the one it is written with — they differ when a pasted copy of a
cell needs an id of its own."
  (let* ((cell (gethash from (notebook-cells nb)))
         (pairs (copy-list (and cell (nbcell-pairs cell)))))
    (flet ((default (key json)
             (unless (assoc key pairs :test #'string=) (push (cons key json) pairs)))
           (drop (&rest keys)
             (setf pairs (remove-if (lambda (p) (member (car p) keys :test #'string=)) pairs))))
      ;; A cell whose type was changed by editing its header: only a code cell
      ;; carries outputs, and a code cell may not carry attachments.
      (if (string= kind "code")
          (progn (default "outputs" "[]") (default "execution_count" "null") (drop "attachments"))
          (drop "outputs" "execution_count"))
      (default "metadata" "{}"))
    (push (cons "cell_type" (json-string kind)) pairs)
    (push (cons "id" (json-string id)) pairs)
    (push (cons "source" (%nb-source-json source)) pairs)
    (format nil "  {~%~{   ~a~^,~%~}~%  }"
            (mapcar (lambda (p) (format nil "~a: ~a" (json-string (car p)) (cdr p)))
                    (sort pairs #'string< :key #'car)))))

(defun notebook-json (nb text)
  "The notebook file for TEXT, NB's buffer: what nbformat would write. A header
with an id nbformat would refuse, or one a pasted copy duplicates, is written
with a fresh one."
  (let* ((seen (make-hash-table :test #'equal))
         (cells (loop for sec in (%nb-sections text)
                      for (kind id) = sec
                      unless (string= kind "out")
                        collect (let ((new (if (or (not (%nb-valid-id-p id)) (gethash id seen))
                                               (%nb-new-id)
                                               id)))
                                  (setf (gethash new seen) t)
                                  (%nb-cell-json nb (%nb-kind kind) id new (%nb-body text sec)))))
         (top (sort (cons (cons "cells" (if cells (format nil "[~%~{~a~^,~%~}~% ]" cells) "[]"))
                          (copy-list (notebook-tail nb)))
                    #'string< :key #'car)))
    (format nil "{~%~{ ~a~^,~%~}~%}~%"
            (mapcar (lambda (p) (format nil "~a: ~a" (json-string (car p)) (cdr p))) top))))

(defun %nb-save (id path)
  "Answer the editor's save: the notebook file, or — when the buffer never
became cells (the bridge is missing, or the file is not a notebook it can read)
— the buffer as it stands, since then it still *is* the file. The version sent
with it is the one the text was read at, so anything typed meanwhile stays
unsaved. An empty path tells the editor no answer is coming."
  (let* ((nb (gethash id *notebooks*))
         (info (%query "buffer-text-info" id 0))
         (text (%nb-text id))
         (file (handler-case (if (and nb (notebook-rendered nb)) (notebook-json nb text) text)
                 (error (e) (message (format nil "notebook: not saved — ~a" e)) nil))))
    (if (and info file)
        (%do "save-text" (format nil "~a~%~a" path file) id (second info))
        (%do "save-text" (string #\Newline) id 0))))

;;; ---------------------------------------------------------------------------
;;; Running cells

(defun %nb-here ()
  "The live buffer's notebook, or NIL having said why not."
  (let ((nb (gethash (first (%query "buffer-text-info" 0 0)) *notebooks*)))
    (cond ((null nb) (message "not a notebook buffer") nil)
          ((not (notebook-rendered nb)) (message "notebook: still reading the file") nil)
          (t nb))))

(defun %nb-section-at (secs pos)
  "The code or text cell POS is in, as a section; an output counts as the cell
it belongs to, and a point above every cell is in the first."
  (let ((sec (or (find-if (lambda (s) (and (<= (third s) pos) (< pos (fifth s)))) secs)
                 (if (and secs (< pos (third (first secs)))) (first secs) (car (last secs))))))
    (if (and sec (string= (first sec) "out"))
        (or (%nb-find secs "code" (second sec)) sec)
        sec)))

(defun %nb-cell-end (secs sec)
  "Where SEC ends once its outputs are counted in."
  (let ((next (second (member sec secs))))
    (if (and next (string= (first next) "out") (string= (second next) (second sec)))
        (fifth next)
        (fifth sec))))

(defun %nb-output (params)
  (let* ((nb (%nb-of params)) (id (jget params "cell")))
    (when nb
      (let ((cell (%nb-cell nb id)))
        (setf (nbcell-state cell) (cdr (assoc (jget params "state")
                                              '(("running" . :running) ("done" . :done)
                                                ("failed" . :failed) ("skipped" . :skipped))
                                              :test #'equal))
              (nbcell-took cell) (jget params "took")
              (nbcell-count cell) (jget params "count")
              (nbcell-display cell) (jget params "display"))
        (dolist (p (%nb-pairs (jget params "pairs")))
          (let ((old (assoc (car p) (nbcell-pairs cell) :test #'string=)))
            (if old (setf (cdr old) (cdr p)) (push p (nbcell-pairs cell))))))
      (when (jget params "done")
        (setf (notebook-running nb) (remove id (notebook-running nb) :test #'string=)))
      (%nb-show-output nb id))))

(defun %nb-tick (params)
  "A cell has been running for another second. Only the words that say so are drawn."
  (let* ((nb (%nb-of params)) (cell (and nb (gethash (jget params "cell") (notebook-cells nb)))))
    (when (and cell (eq (nbcell-state cell) :running))
      (setf (nbcell-took cell) (jget params "took"))
      (when (nbcell-clock cell)
        (overlay-put (nbcell-clock cell) 'display (format nil "  ~a" (%nb-standing cell)))))))

(defun %nb-show-output (nb id)
  "Rewrite cell ID's outputs in NB's buffer, on screen or not."
  (%nb-edit (notebook-buffer nb)
    (lambda (text)
      (let* ((secs (%nb-sections text))
             (code (%nb-find secs "code" id)))
        (when code
          (let* ((beg (fifth code))
                 (end (%nb-cell-end secs code))
                 (new (%nb-out-text nb id)))
            (when (and (= beg end) (string/= new ""))
              (setf new (%nb-after-newline text beg new)))
            (unless (string= new (subseq text beg end))
              (list beg end new)))))))
  (%nb-redecorate nb))

(defun %nb-with-kernel (nb then)
  "Call THEN once NB has a kernel — starting one on this machine, from the
notebook's own kernelspec, if it has none and nobody has picked one."
  (cond ((notebook-kernel nb) (funcall then))
        ((notebook-connecting nb) (setf (notebook-queue nb) (append (notebook-queue nb) (list then))))
        (t (setf (notebook-connecting nb) t (notebook-queue nb) (list then))
           (%nb-say-kernel nb)
           (%nb-local-server nb
             (lambda (url token) (%nb-attach nb url token (jobj "spec" (notebook-spec nb))))))))

(defun %nb-unwind (nb)
  "A kernel could not be had: forget what was waiting for one."
  (setf (notebook-connecting nb) nil (notebook-queue nb) nil)
  (%nb-none-running nb)
  (%nb-redecorate nb))

(defun %nb-attach (nb url token how)
  "Attach NB to a kernel on URL — HOW is (\"kernel\" . ID) or (\"spec\" . NAME).
The kernel it had stays until the new one is attached."
  (setf (notebook-connecting nb) t)
  (%nb-say-kernel nb)
  (message "jupyter: connecting…")
  (let ((file (or (notebook-path nb) "notebook.ipynb")))
    (%nb-call "attach"
              (append (jobj "key" (princ-to-string (notebook-buffer nb)) "url" url "token" (or token "")
                            ;; The private server is rooted at /, so the session's
                            ;; path is the file's own and the kernel starts in its
                            ;; directory; on anybody else's server only the name means
                            ;; anything.
                            "path" (if (equal url (first *nb-local-server*))
                                       (string-left-trim "/" file)
                                       (file-namestring file)))
                      how)
      (lambda (r)
        (setf (notebook-url nb) url (notebook-token nb) token
              (notebook-kernel nb) (jget r "kernel") (notebook-connecting nb) nil
              (notebook-name nb) (or (jget r "name") "kernel"))
        (%nb-say-kernel nb)
        (message (format nil "jupyter: ~a kernel on ~a" (jget r "name") url))
        (let ((queue (notebook-queue nb)))
          (setf (notebook-queue nb) nil)
          (mapc #'funcall queue)))
      (lambda () (%nb-unwind nb)))))

(defun %nb-local-program (nb)
  "`.venv/bin/jupyter' nearest NB's file, else `*jupyter-program*'."
  (let ((file (notebook-path nb)))
    (do ((dir (and file (directory-namestring file))
              (directory-namestring (string-right-trim "/" dir))))
        ((member dir '(nil "" "/") :test #'equal) *jupyter-program*)
      (dolist (venv '(".venv" "venv"))
        (let ((found (probe-file (format nil "~a~a/bin/jupyter" dir venv))))
          (when found (return-from %nb-local-program (namestring found))))))))

(defun %nb-local-server (nb then)
  "THEN with the URL and token of this editor's own local server, started once."
  (cond (*nb-local-server* (apply then *nb-local-server*))
        (*nb-local-waiters* (push (cons nb then) *nb-local-waiters*))
        (t
         (setf *nb-local-waiters* (list (cons nb then)))
         (message "jupyter: starting a local server…")
         (%nb-call "start_server" (jobj "program" (%nb-local-program nb) "cwd" "/")
           (lambda (r)
             (let ((waiting (reverse *nb-local-waiters*)))
               (setf *nb-local-server* (list (jget r "url") (jget r "token"))
                     *nb-local-waiters* nil)
               (dolist (w waiting) (apply (cdr w) *nb-local-server*))))
           (lambda ()
             (let ((waiting *nb-local-waiters*))
               (setf *nb-local-waiters* nil)
               (dolist (w waiting) (%nb-unwind (car w)))))))))

(defun %nb-execute (nb id code)
  "Send cell ID's CODE to the kernel. It is not drawn as queued until the caller has sent
all it has to."
  (let ((cell (%nb-cell nb id)))
    (setf (nbcell-state cell) :queued (nbcell-took cell) nil (nbcell-code cell) code
          (nbcell-whole cell) nil))
  (push id (notebook-running nb))
  (%nb-with-kernel nb
    (lambda ()
      (%nb-call "execute" (jobj "key" (princ-to-string (notebook-buffer nb)) "cell" id "code" code)
                (lambda (r) (declare (ignore r)))
                (lambda ()
                  (setf (notebook-running nb) (remove id (notebook-running nb) :test #'string=)
                        (nbcell-state (%nb-cell nb id)) :stopped)
                  (%nb-redecorate nb))))))

(defun %nb-run (nb text sec)
  "Run SEC, read from TEXT, if it is code. A cell typed without an id gets one."
  (when (string= (first sec) "code")
    (let ((id (second sec)) (start (third sec)))
      (when (string= id "")
        (setf id (%nb-new-id))
        (%nb-edit (notebook-buffer nb)
          (lambda (now)
            (let ((s (find-if (lambda (s) (and (= (third s) start) (string= (second s) "")))
                              (%nb-sections now))))
              (and s (list (third s) (fourth s)
                           (%nb-after-newline now (third s) (%nb-header "code" id))))))))
      (%nb-execute nb id (%nb-body text sec))
      (%nb-redecorate nb))))

(defun %nb-at-point ()
  "(NOTEBOOK TEXT SECTIONS SECTION) for point, or NIL having said why."
  (let ((nb (%nb-here)))
    (when nb
      (let* ((text (%nb-text (notebook-buffer nb))) (secs (%nb-sections text)))
        (list nb text secs (%nb-section-at secs (point)))))))

(defun notebook-run-cell ()
  "Run the cell point is in; its outputs appear under it as they arrive."
  (destructuring-bind (&optional nb text secs sec) (%nb-at-point)
    (declare (ignore secs))
    (cond ((null nb))
          ((null sec) (message "no cell here"))
          (t (%nb-run nb text sec))))
  nil)

(defun notebook-run-cell-and-next ()
  "Run the cell point is in and move to the next one, making one at the end."
  (destructuring-bind (&optional nb text secs sec) (%nb-at-point)
    (when sec
      (when (eq sec (car (last (remove "out" secs :key #'first :test #'string=))))
        (%nb-edit (notebook-buffer nb)
          (lambda (now)
            (let ((n (length now)))
              (list n n (%nb-after-newline now n (format nil "~a~%" (%nb-header "code" (%nb-new-id)))))))))
      (%nb-run nb text sec)
      (notebook-next-cell)
      (%nb-redecorate nb)))
  nil)

(defun %nb-run-those (which)
  "Run the code cells WHICH is true of, top to bottom. It is asked about the section and
the one point is in."
  (destructuring-bind (&optional nb text secs here) (%nb-at-point)
    (when nb
      (loop for sec in secs
            when (and (string= (first sec) "code") (string/= (second sec) "") (funcall which sec here))
              do (%nb-execute nb (second sec) (%nb-body text sec)))
      (%nb-redecorate nb)))
  nil)

(defun notebook-run-all ()
  "Run every code cell, top to bottom."
  (%nb-run-those (constantly t)))

(defun notebook-run-above ()
  "Run every code cell above the one point is in."
  (%nb-run-those (lambda (sec here) (< (third sec) (third here)))))

(defun notebook-run-below ()
  "Run the cell point is in and every code cell under it."
  (%nb-run-those (lambda (sec here) (>= (third sec) (third here)))))

(defun notebook-interrupt ()
  "Interrupt the kernel — KeyboardInterrupt in whatever is running."
  (let ((nb (%nb-here)))
    (when (and nb (notebook-kernel nb))
      (%nb-call "interrupt" (jobj "key" (princ-to-string (notebook-buffer nb)))
                (lambda (r) (declare (ignore r)) (message "jupyter: interrupted")))))
  nil)

(defun notebook-restart ()
  "Restart the kernel: every variable is gone, the outputs stay."
  (let ((nb (%nb-here)))
    (when (and nb (notebook-kernel nb))
      (%nb-call "restart" (jobj "key" (princ-to-string (notebook-buffer nb)))
                (lambda (r) (declare (ignore r))
                  (%nb-none-running nb)
                  (%nb-redecorate nb)
                  (message "jupyter: kernel restarted")))))
  nil)

;;; ---------------------------------------------------------------------------
;;; Editing cells

(defun notebook-next-cell ()
  "Move to the source of the next cell."
  (let* ((secs (remove "out" (%nb-sections (buffer-string)) :key #'first :test #'string=))
         (next (find-if (lambda (s) (> (third s) (point))) secs)))
    (when next (goto-char (fourth next))))
  nil)

(defun notebook-previous-cell ()
  "Move to the source of this cell, or of the previous one from there."
  (let* ((secs (%nb-sections (buffer-string)))
         (here (%nb-section-at secs (point)))
         (prev (and here (find-if (lambda (s) (and (string/= (first s) "out") (< (third s) (third here))))
                                  secs :from-end t))))
    (cond ((null here))
          ((> (point) (fourth here)) (goto-char (fourth here)))
          (prev (goto-char (fourth prev)))))
  nil)

(defun %nb-insert-cell (below)
  "A new code cell next to the one point is in, with point in it."
  (destructuring-bind (&optional nb text secs sec) (%nb-at-point)
    (declare (ignore text secs))
    (when nb
      (let ((id (%nb-new-id))
            (anchor (and sec (list (first sec) (second sec) (third sec)))))
        (%nb-edit (notebook-buffer nb)
          (lambda (now)
            (let* ((secs (%nb-sections now))
                   (sec (and anchor (find-if (lambda (s) (equal (list (first s) (second s) (third s)) anchor))
                                             secs)))
                   (at (cond ((null sec) (length now)) (below (%nb-cell-end secs sec)) (t (third sec)))))
              (list at at (%nb-after-newline now at (format nil "~a~%" (%nb-header "code" id)))))))
        (let ((new (%nb-find (%nb-sections (buffer-string)) "code" id)))
          (when new (goto-char (fourth new))))
        (%nb-decorate nb))))
  nil)

(defun notebook-insert-cell-below ()
  "A new code cell after this one."
  (%nb-insert-cell t))

(defun notebook-insert-cell-above ()
  "A new code cell before this one."
  (%nb-insert-cell nil))

(defun %nb-rewrite-cell (fn)
  "Replace the cell point is in, outputs and all, with what FN answers for its
section and the text — found again by its kind, id and start, so a keystroke
in between cannot aim the edit at another cell."
  (destructuring-bind (&optional nb text secs sec) (%nb-at-point)
    (declare (ignore text secs))
    (when sec
      (let ((anchor (list (first sec) (second sec) (third sec))))
        (%nb-edit (notebook-buffer nb)
          (lambda (now)
            (let* ((secs (%nb-sections now))
                   (s (find-if (lambda (s) (equal (list (first s) (second s) (third s)) anchor)) secs)))
              (and s (list (third s) (%nb-cell-end secs s) (funcall fn s now)))))))
      (%nb-decorate nb))))

(defun notebook-delete-cell ()
  "Delete the cell point is in, outputs and all. `u' brings it back."
  (%nb-rewrite-cell (lambda (sec text) (declare (ignore sec text)) ""))
  nil)

(defun %nb-move-cell (down)
  "Change places with the next cell or the one before, outputs and all, point going with
the cell it is in."
  (destructuring-bind (&optional nb text secs sec) (%nb-at-point)
    (declare (ignore text secs))
    (when sec
      (let ((anchor (list (first sec) (second sec) (third sec))) (within (- (point) (third sec))) (to nil))
        (%nb-edit (notebook-buffer nb)
          (lambda (now)
            (let* ((secs (%nb-sections now))
                   (cells (remove "out" secs :key #'first :test #'string=))
                   (i (position-if (lambda (s) (equal (list (first s) (second s) (third s)) anchor)) cells))
                   (j (and i (if down (1+ i) (1- i)))))
              (setf to nil)
              (when (and j (< -1 j (length cells)))
                (let* ((a (nth (min i j) cells)) (b (nth (max i j) cells))
                       (beg (third a)) (end (%nb-cell-end secs b)))
                  (flet ((whole (s)
                           ;; Code above the first header has none, and would be part of
                           ;; whatever it was put under. The last line may have no newline.
                           (let ((it (subseq now (third s) (%nb-cell-end secs s))))
                             (format nil "~@[~a~]~a~:[~%~;~]"
                                     (and (= (third s) (fourth s)) (%nb-header "code" (%nb-new-id)))
                                     it (and (plusp (length it)) (char= (char it (1- (length it))) #\Newline))))))
                    (let ((first (whole b)) (second (whole a)))
                      (setf to (+ beg within (if down (length first) 0)))
                      (list beg end (concatenate 'string first second)))))))))
        (if to
            (progn (goto-char to) (%nb-decorate nb))
            (message (if down "this is the last cell" "this is the first cell"))))))
  nil)

(defun notebook-move-cell-down ()
  "Move the cell point is in past the next one, outputs and all."
  (%nb-move-cell t))

(defun notebook-move-cell-up ()
  "Move the cell point is in before the one above it, outputs and all."
  (%nb-move-cell nil))

(defun notebook-toggle-output ()
  "Show all of a long output, or its first lines only. Away from one, fold or unfold what
is under point, as `TAB' does anywhere."
  (let* ((nb (gethash (first (%query "buffer-text-info" 0 0)) *notebooks*))
         (secs (and nb (notebook-rendered nb) (%nb-sections (buffer-string))))
         (sec (find-if (lambda (s) (and (<= (third s) (point)) (< (point) (fifth s)))) secs))
         (cell (and sec (string= (first sec) "out") (gethash (second sec) (notebook-cells nb)))))
    (cond ((and cell (some (lambda (item) (and (not (member (first item) '("image" "traceback") :test #'string=))
                                               (%nb-long-p (second item))))
                           (%nb-items cell)))
           (setf (nbcell-whole cell) (not (nbcell-whole cell)))
           ;; What is folded away is no place for the cursor.
           (unless (nbcell-whole cell) (goto-char (third sec)))
           (%nb-decorate nb))
          ((fboundp 'fold-dwim) (funcall 'fold-dwim))))
  nil)

(defun notebook-help ()
  "The guide's page on notebooks."
  (help "Notebooks"))

(defun notebook-toggle-cell-type ()
  "Code to markdown, or anything else to code. A markdown cell keeps no outputs."
  (%nb-rewrite-cell
   (lambda (sec text)
     (format nil "~a~a~%"
             (%nb-header (if (string= (first sec) "code") "markdown" "code")
                         (if (string= (second sec) "") (%nb-new-id) (second sec)))
             (%nb-body text sec))))
  nil)

(defun notebook-clear-outputs ()
  "Remove every output, in the buffer and in the file when it is next saved."
  (let ((nb (%nb-here)))
    (when nb
      (maphash (lambda (id cell) (declare (ignore id))
                 (setf (nbcell-display cell) nil (nbcell-count cell) nil)
                 (unless (member (nbcell-state cell) '(:queued :running)) (setf (nbcell-state cell) nil))
                 (dolist (p (nbcell-pairs cell))
                   (cond ((string= (car p) "outputs") (setf (cdr p) "[]"))
                         ((string= (car p) "execution_count") (setf (cdr p) "null")))))
               (notebook-cells nb))
      ;; One edit, from the first output to the end of the last, so it is one
      ;; step for `u'.
      (%nb-edit (notebook-buffer nb)
        (lambda (text)
          (let* ((outs (remove "out" (%nb-sections text) :key #'first :test-not #'string=)))
            (when outs
              (let ((beg (third (first outs))) (end (fifth (car (last outs)))))
                (list beg end
                      (with-output-to-string (s)
                        (loop for (o . more) on outs
                              do (when more
                                   (write-string text s :start (fifth o) :end (third (first more))))))))))))
      (%nb-decorate nb)))
  nil)

;;; ---------------------------------------------------------------------------
;;; Connecting, interactively

(defun %nb-recent ()
  (or (ignore-errors (with-open-file (in *jupyter-servers-file*) (read in))) '()))

(defun %nb-remember (where)
  (let ((list (cons where (remove where (%nb-recent) :test #'string=))))
    (ignore-errors
      (with-open-file (out *jupyter-servers-file* :direction :output :if-exists :supersede)
        (prin1 (subseq list 0 (min 20 (length list))) out)))
    ;; A pasted URL carries its token, which runs code as you on that server.
    (run-process "chmod" (list "600" (namestring *jupyter-servers-file*)))))

(defun %nb-ssh-host (where)
  "The host in `ssh HOST', `/ssh:HOST:' or a bare HOST."
  (cond ((%nb-prefixp "ssh " where) (string-trim " " (subseq where 4)))
        ((%nb-prefixp "/ssh:" where)
         (subseq where 5 (or (position #\: where :start 5) (length where))))
        (t where)))

(defun %nb-pick (label items describe then)
  "Ask LABEL with ITEMS described by DESCRIBE; THEN with the item picked."
  (let ((labels (mapcar describe items)))
    (completing-read label labels
      (lambda (answer)
        (let ((i (and answer (position answer labels :test #'string=))))
          (cond (i (funcall then (nth i items)))
                (answer (message (format nil "jupyter: no such choice: ~a" answer)))))))))

(defun notebook-connect ()
  "Attach this notebook to a kernel you choose: `local', a Jupyter server URL
(paste a JupyterLab link, token and all), or `ssh HOST' for the servers on
another machine — one is started there if none is running, and the connection
goes through an ssh tunnel. Then pick a running session or kernel on that
server, or start a new kernel from one of its kernelspecs."
  (let ((nb (%nb-here)))
    (when nb
      (completing-read "Jupyter server (local, a URL, or ssh HOST): "
                       (remove-duplicates (cons "local" (%nb-recent)) :test #'string= :from-end t)
        (lambda (answer)
          (let ((where (string-trim " " (or answer ""))))
            (cond ((null answer))
                  ((member where '("" "local") :test #'string=) (%nb-choose-server nb nil))
                  ((or (%nb-prefixp "http://" where) (%nb-prefixp "https://" where))
                   (%nb-remember where)
                   (%nb-choose-kernel nb where nil))
                  (t (let ((host (%nb-ssh-host where)))
                       (%nb-remember (format nil "ssh ~a" host))
                       (%nb-choose-server nb host)))))))))
  nil)

(defun %nb-choose-server (nb host)
  "Pick among the Jupyter servers running on HOST (NIL for this machine)."
  (message (format nil "jupyter: looking for servers~@[ on ~a~]…" host))
  (flet ((start ()
           (if (null host)
               (%nb-local-server nb (lambda (url token) (%nb-choose-kernel nb url token)))
               (progn
                 (message (format nil "jupyter: starting a server on ~a…" host))
                 (%nb-call "start_server" (jobj "host" host "program" *jupyter-remote-program*)
                           (lambda (s) (%nb-tunnel nb host s)))))))
    (%nb-call "servers" (jobj "host" host "program" (if host *jupyter-remote-program* (%nb-local-program nb)))
      (lambda (r)
        (let ((servers (jget r "servers")))
          (if (null servers)
              (start)
              (%nb-pick (format nil "Server~@[ on ~a~]: " host)
                        (cons :new servers)
                        (lambda (s) (if (eq s :new)
                                        (if host "start a new server" "this editor's own server")
                                        (format nil "~a  ~a" (jget s "url") (or (jget s "root") ""))))
                        (lambda (s) (cond ((eq s :new) (start))
                                          (host (%nb-tunnel nb host s))
                                          (t (%nb-choose-kernel nb (jget s "url") (jget s "token"))))))))))))

(defun %nb-tunnel (nb host s)
  (message (format nil "jupyter: tunnelling to ~a…" host))
  (%nb-call "tunnel" (jobj "host" host "url" (jget s "url") "token" (or (jget s "token") ""))
            (lambda (r) (%nb-choose-kernel nb (jget r "url") (jget r "token")))))

(defun %nb-choose-kernel (nb url token)
  (%nb-call "kernels" (jobj "url" url "token" (or token ""))
    (lambda (r)
      (let* ((url (jget r "url")) (token (jget r "token"))
             (want (notebook-spec nb))
             (specs (stable-sort (copy-list (jget r "specs"))
                          (lambda (a b) (declare (ignore b)) (equal (jget a "name") want))))
             (items (append (mapcar (lambda (s) (cons :spec s)) specs)
                            (mapcar (lambda (s) (cons :session s)) (jget r "sessions"))
                            (mapcar (lambda (k) (cons :kernel k)) (jget r "kernels")))))
        (%nb-pick "Kernel: " items
                  (lambda (item)
                    (let ((x (cdr item)))
                      (ecase (car item)
                        (:spec (format nil "new ~a  (~a)" (jget x "display") (jget x "name")))
                        (:session (format nil "session ~a  (~a, ~a)" (jget x "path") (jget x "name") (jget x "state")))
                        (:kernel (format nil "kernel ~a  ~a (~a)" (jget x "name")
                                         (subseq (jget x "kernel") 0 (min 8 (length (jget x "kernel"))))
                                         (jget x "state"))))))
                  (lambda (item)
                    (let ((x (cdr item)))
                      (%nb-attach nb url token
                                  (if (eq (car item) :spec)
                                      (jobj "spec" (jget x "name"))
                                      (jobj "kernel" (jget x "kernel")))))))))))

;;; ---------------------------------------------------------------------------
;;; The mode

(define-derived-mode notebook-mode nil
  (let ((id (first (%query "buffer-text-info" 0 0))))
    (when id
      (%do "set-codec" "ZEMACS::NOTEBOOK-CODEC" 0 0)
      ;; Markdown cells are org, so photographs of handwriting belong here as
      ;; much as in an org file: the modeline counts them and `SPC n m' reads
      ;; one. `mathsync.lisp' loads after this file, hence the `fboundp'.
      (when (fboundp 'mathsync-enable) (mathsync-enable))
      ;; Entered again — a buffer switch, a config reload — over text that is
      ;; already cells: redraw rather than re-read.
      (let ((nb (gethash id *notebooks*)))
        (if (and nb (notebook-rendered nb))
            (%nb-show nb)
            (%nb-load id (buffer-file-name)))))))

(add-auto-mode ".ipynb" 'notebook-mode)

;;; LSP: the kernel's language's server (`python-mode''s pylsp for most), shown
;;; the code cells only. Every other cell's lines become a bare `#' rather than
;;; going, so a line in the buffer is the same line to the server and nothing in
;;; `lsp.lisp' translates a position. A comment and not an empty line or spaces,
;;; which pycodestyle reports (E303, W293) on every markdown cell. Headers stay.
(defun %nb-code-view (text)
  (with-output-to-string (out)
    (let ((at 0))
      (dolist (sec (%nb-sections text))
        (destructuring-bind (kind id start body end) sec
          (declare (ignore id start))
          (unless (string= kind "code")
            (write-string text out :start at :end body)
            (loop for i from body below end
                  when (char= (char text i) #\Newline) do (format out "#~%"))
            ;; A last line with no newline is still a line.
            (when (and (< body end) (char/= (char text (1- end)) #\Newline))
              (write-char #\# out))
            (setf at end))))
      (write-string text out :start at))))

(when (fboundp 'lsp-register-view)     ; `lsp.lisp' failed to load, or was left out
  (funcall 'lsp-register-view
           'notebook-mode
           (lambda ()
             (let ((nb (gethash (first (%query "buffer-text-info" 0 0)) *notebooks*)))
               ;; Not before the cells are drawn: until then the buffer is JSON.
               (and nb (notebook-rendered nb) (notebook-language nb)
                    (concatenate 'string (notebook-language nb) "-mode"))))
           #'%nb-code-view))

(loop for (keys command) on
      '("C-c C-c" "notebook-run-cell"        "S-<ret>" "notebook-run-cell-and-next"
        "SPC m c" "notebook-run-cell"        "SPC m n" "notebook-run-cell-and-next"
        "SPC m a" "notebook-run-all"         "SPC m k" "notebook-connect"
        "SPC m i" "notebook-interrupt"       "SPC m 0" "notebook-restart"
        "SPC m o" "notebook-insert-cell-below" "SPC m O" "notebook-insert-cell-above"
        "SPC m d" "notebook-delete-cell"     "SPC m m" "notebook-toggle-cell-type"
        "SPC m x" "notebook-clear-outputs"   "SPC m ?" "notebook-help"
        "SPC m A" "notebook-run-above"       "SPC m B" "notebook-run-below"
        "M-j" "notebook-move-cell-down"      "M-k" "notebook-move-cell-up"
        "<tab>" "notebook-toggle-output"     "z a" "notebook-toggle-output"
        "] ]" "notebook-next-cell"           "[ [" "notebook-previous-cell")
      by #'cddr
      do (define-mode-key 'notebook-mode keys command))

;;; ---------------------------------------------------------------------------
;;; Org's keys in markdown cells
;;;
;;; A markdown cell is org (see "Markdown cells are org"), so its keys should be
;;; org's: `TAB', `SPC m b', a link, a table. Keymaps are looked up by mode
;;; *name*, minor modes before the major one, so a minor mode that is on while
;;; point is in a markdown cell and holds org-mode's bindings is all it takes.
;;; Not a minor mode *called* `org-mode', which would be one line shorter and
;;; wrong: minor modes' setting claims apply too, and org's wrapping, prose font
;;; and gutter would land on the whole notebook every time you entered prose.
;;; (Not `notebook-org' either: that is the `org' slot's accessor.)
;;;
;;; The bindings are copied from `(key-bindings)' — every config's `define-key'
;;; for org-mode included — each time point enters prose and org's set has
;;; changed since the last copy. ponytail: a binding org-mode *drops* stays in
;;; the copy until restart; nothing unbinds a key yet.

(defparameter *notebook-cell-keys*
  '("C-c C-c" "S-<ret>" "SPC m n" "SPC m a" "SPC m k" "SPC m 0" "SPC m o"
    "SPC m O" "SPC m d" "SPC m m" "SPC m x" "SPC m A" "SPC m B" "SPC m ?" "M-j" "M-k"
    "] ]" "[ [")
  "Keys that stay the notebook's inside a markdown cell, where org's otherwise
win: the cell's own commands. `SPC m c' and `SPC m i' are not here, so in prose
they are org's code and italic; in a code cell they still run and interrupt.")

(define-minor-mode notebook-prose
  "Org's keys, while point is in a notebook's markdown cell. Switched on and off
by the notebook as point crosses cells; `*notebook-cell-keys*' stay the
notebook's.")

(defvar *nb-org-keys* nil "The org-mode bindings last copied to `notebook-prose'.")
(defvar *nb-sections-cache* nil
  "((BUFFER-ID CHANGES) . SECTIONS): the cells as of one buffer's one revision, so
moving point costs no scan of the text.")

(defun %nb-copy-org-keys ()
  (let ((rows (loop for (mode keys command) in (key-bindings)
                    when (and (string= mode "org-mode")
                              (not (member keys *notebook-cell-keys* :test #'string=)))
                      collect (cons keys command))))
    (unless (equal rows *nb-org-keys*)
      (dolist (r rows) (define-key "notebook-prose" (car r) (cdr r)))
      (setf *nb-org-keys* rows))))

(defun %nb-sections-now ()
  "`%nb-sections' of the live buffer, scanned once for each of its revisions."
  (let* ((info (%query "buffer-text-info" 0 0))
         (key (and info (list (first info) (second info)))))
    (unless (equal key (car *nb-sections-cache*))
      (setf *nb-sections-cache* (cons key (%nb-sections (buffer-string)))))
    (cdr *nb-sections-cache*)))

(defun %nb-in-prose-p (secs)
  "True when point is in the text of a markdown cell, one of SECS."
  (let ((p (point)))
    (loop for (kind nil nil body end) in secs
            thereis (and (string= kind "markdown")
                         (or (< body p end) (= body p)
                             ;; The last cell's end is the buffer's, and point can sit there.
                             (and (= p end) (= p (point-max))))))))

(defun %nb-org-keys-follow ()
  "The cell point has come to marked, and org's keys on in a markdown one and off
everywhere else. On `point-moved-hook'."
  (when (equal *major-mode* "notebook-mode")
    (let* ((secs (%nb-sections-now))
           (in (%nb-in-prose-p secs))
           (on (minor-mode-p "notebook-prose"))
           (nb (gethash (first (%query "buffer-text-info" 0 0)) *notebooks*)))
      (when (and nb (notebook-rendered nb))
        (%nb-mark-cell nb (%nb-section-at secs (point)) secs))
      (cond ((and in (not on)) (%nb-copy-org-keys) (%set-minor-mode "notebook-prose" t))
            ((and on (not in)) (%set-minor-mode "notebook-prose" nil)))))
  nil)

(add-hook '*point-moved-functions* '%nb-org-keys-follow)

(when (boundp '*hidden-commands*)
  (pushnew "notebook-prose" (symbol-value '*hidden-commands*) :test #'string=))
