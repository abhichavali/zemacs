;;;; Dired — what a directory looks like, all of which you can change.
;;;;
;;;; The editor reads the disk, asks git, and does what the keys say; this file
;;;; draws the page. The split is on purpose at that place: a row belongs to its
;;;; file by a number the editor gave it, and not by what the row says, so
;;;; nothing you do here can make `D' mean another file. Draw whatever you like.
;;;;
;;;; From the smallest change to the largest:
;;;;
;;;;   (setf *dired-sort* :date)                  a variable, below
;;;;   (add-dired-type '(".zig") :icon "code" :face "warning" :kind "Code")
;;;;   (push (lambda (file) ...) *dired-name-functions*)   how names look
;;;;   (define-dired-column :owner (file) () "..." ...)    a column of your own
;;;;   (push 'my-line *dired-header*)             a line above the files
;;;;   (setf *dired-page-function* 'my-page)      the whole page
;;;;
;;;; Put them below `(load-runtime-modules)' in your config. In a running editor,
;;;; `(dired-redraw)' shows the change. `docs/config.org' lists every knob and
;;;; `docs/recipes.org' has examples to copy.
;;;;
;;;; A *cell* is what a row is made of: a string, or `(STRING . PLIST)' with what
;;;; `overlay-put' takes — :face :background :icon :weight :slant :scale
;;;; :help-echo :line-background :display — and `:point t' where the cursor goes.
;;;; Faces are the theme's (`face-list'), so a page follows a theme by itself.

(in-package :zemacs)

;;; ---------------------------------------------------------------------------
;;; What you can set

(defparameter *dired-layouts*
  '((:mark :icon :name :git :size :date)
    (:mark :icon :name :git :permissions :size :date)
    (:mark :icon :name))
  "The columns a listing has, left to right, one list per layout. The first is
what you start with and `(' goes to the next. `define-dired-column' makes more.")

(defparameter *dired-sort* :name
  "What files are in order of: a name in `*dired-sorts*', or a function of a file
that answers a number (largest first) or a string.")

(defparameter *dired-reverse* nil "When true, the other way round.")

(defparameter *dired-directories-first* t
  "Directories above files. NIL sorts them together.")

(defparameter *dired-group* nil
  "What to put headings over: a name in `*dired-groups*', a function of a file
that answers a heading, or NIL for none. A heading is a string, or `(N . STRING)'
to say that it is the Nth; the rest are in order of their letters.")

(defparameter *dired-omit* nil
  "Files to leave out, as `dired-filter' takes them: (\"*.pyc\" \"__pycache__\").
`H' shows them, along with the dotfiles.")

(defparameter *dired-show-dots* :parent
  "The rows above the files that are not files. :PARENT is `..', which goes up when
you open it, as `-' does; T is `.' as well while hidden files are shown; NIL is
neither.")

(defparameter *dired-icons* t "Icons, or none.")

(defparameter *dired-dim* '(:face "comment" :slant :normal)
  "How everything that is not a name looks: sizes, dates, the path above. A plist
of cell properties. Upright, since a column of slanted numbers is hard to read.")

(defparameter *dired-git-faces*
  '(("M" . "warning") ("R" . "warning") ("A" . "git-added") ("?" . "git-added")
    ("U" . "error") ("D" . "git-removed") ("!" . "comment"))
  "Git's letter for a file -> the face for its name and its mark.")

(defparameter *dired-directory-suffix* ""
  "What follows a directory's name. \"/\" is the old way of saying so.")

(defparameter *dired-name-width* 48
  "The most columns a name takes. A longer one is shown with its middle left out,
and is still whole in the buffer, so searching finds it.")

(defparameter *dired-date-format* :relative
  "How a date is written: :RELATIVE, :SHORT, :ISO, or a function of a universal
time that answers a string.")

(defparameter *dired-size-format* :human
  "How a size is written: :HUMAN, :BYTES, or a function of the number of bytes.")

(defparameter *dired-header* '(dired-breadcrumbs dired-summary)
  "Functions that each answer a line above the files, as a list of cells, or NIL
for no line. Called with no arguments; `dired-directory' and `dired-files' say
what the page is about.")

(defparameter *dired-footer* nil "The same, for below the files.")

(defparameter *dired-name-functions*
  '(dired-marked-look dired-git-look dired-type-look)
  "How a name looks: functions of a file, asked in turn until one answers a plist
of cell properties.")

(defparameter *dired-page-function* 'dired-page
  "Draws everything: a function of the files that answers rows, `(KEY . CELLS)'
each, KEY being a file's `dired-file-id', or 0 for a line that is not a file.")

(defparameter *dired-after-draw-functions* nil
  "Functions called with no arguments when a page has just been drawn.")

;;; ---------------------------------------------------------------------------
;;; A file
;;;
;;; What the editor says about each one, in this order: see `file_form' in
;;; `crates/core/src/listing.rs'.

(defun dired-file-id (file) "The number of the row FILE is on." (first file))
(defun dired-file-name (file) "FILE's name, without its directory." (third file))
(defun dired-file-path (file) "FILE's full path." (fourth file))
(defun dired-file-directory-p (file) "True for a directory, or a link to one." (fifth file))
(defun dired-file-link (file)
  "What a symbolic link points at, as it is written in it; T when that cannot be
read, and NIL for a file that is no link."
  (sixth file))
(defun dired-file-size (file) "FILE's size in bytes." (seventh file))
(defun dired-file-time (file) "When FILE changed, as a universal time, or NIL." (eighth file))
(defun dired-file-mode (file) "FILE's permission bits." (ninth file))
(defun dired-file-mark (file) "\"*\" when marked, \"D\" when flagged, or NIL." (tenth file))
(defun dired-file-git (file)
  "Git's letter for FILE: \"M\" changed, \"A\" added, \"R\" renamed, \"U\" in conflict,
\"?\" new, \"!\" ignored, or NIL. On a directory, the worst of what is in it."
  (nth 10 file))
(defun dired-file-open-p (file) "True for a directory opened in place." (nth 11 file))
(defun %dired-parent (file) (second file))

(defun dired-file-hidden-p (file)
  "True for a dotfile."
  (let ((name (dired-file-name file)))
    (and (plusp (length name)) (char= (char name 0) #\.) (not (%dired-dot-p file)))))

(defun %dired-dot-p (file)
  "True for `.' and `..', which are rows and not files."
  (member (dired-file-name file) '("." "..") :test #'string=))

(defun dired-file-extension (file)
  "FILE's extension, \".rs\", in small letters; \"\" when it has none."
  (let* ((name (dired-file-name file)) (dot (position #\. name :from-end t)))
    (if (and dot (plusp dot)) (string-downcase (subseq name dot)) "")))

(defvar *dired-state* nil
  "The listing being drawn: (BUFFER VERSION DIRECTORY REMOTE HIDDEN CONCEALED
CURSOR BRANCH).")
(defvar *dired-drawn* nil "The version of the listing the page was last drawn from.")
(defvar *dired-shown* nil "The files on the page, top to bottom.")
(defvar *dired-dots* nil "What is above them that is no file.")
(defvar *dired-left-out* 0 "How many were left out of it.")
(defvar *dired-depths* (make-hash-table) "Id -> how deep, for a file opened in place.")
(defvar *dired-now* 0 "The time the page is being drawn at.")
(defvar *dired-layout* 0 "Which of `*dired-layouts*' is on.")
(defvar *dired-filter* nil "What `dired-filter' was last told, as (DIRECTORY . TEXT).")

(defun dired-directory () "The directory listed." (third *dired-state*))
(defun dired-branch () "The git branch it is on, or NIL." (eighth *dired-state*))
(defun dired-remote-p () "True when the directory is on another machine." (fourth *dired-state*))
(defun dired-files () "The files on the page, top to bottom." *dired-shown*)
(defun dired-dots ()
  "What goes above the files, for a page of your own: a list of `..', or of what
else `*dired-show-dots*' wants, and of nothing at `/'. Not among `dired-files', so
that nothing done to all of them is done to the directory above."
  *dired-dots*)

(defun dired-file ()
  "The file the cursor is on, or NIL. On `..' there is none."
  (let ((id (%query "row-key" 0 0)))
    (and id (/= id 0) (find id *dired-shown* :key #'dired-file-id))))

(defun dired-marked ()
  "The marked files, or the one the cursor is on when there are none: what a
command about files should act on."
  (or (remove "*" *dired-shown* :key #'dired-file-mark :test-not #'equal)
      (let ((file (dired-file))) (and file (list file)))))

(defun dired-filter-text ()
  "What the page is filtered by, or NIL."
  (and *dired-filter* (equal (car *dired-filter*) (dired-directory)) (cdr *dired-filter*)))

;;; ---------------------------------------------------------------------------
;;; What kind of file it is

(defvar *dired-types* (make-hash-table :test #'equal)
  "A whole name, or an ending from a dot on, in small letters -> (ICON FACE KIND).")

(defun add-dired-type (names &key (icon "file") (face "default") (kind "Other"))
  "Say what files called NAMES are. Each is an ending, \".rs\" or \".tar.gz\", or a
whole name, \"Makefile\"; case does not matter. ICON is a file in `icons/' beside
your config, or a shipped one, without its `.svg'; or a path. FACE colours it, and
KIND is its heading when files are grouped by kind. The file and buffer pickers and
a file's tab have the icon too."
  (let ((names (if (listp names) names (list names))))
    (dolist (name names)
      (setf (gethash (string-downcase name) *dired-types*) (list icon face kind)))
    ;; The pickers and the tabs mark their files with the same shapes, and are drawn
    ;; without asking the image: see `crates/core/src/file_kind.rs'.
    (%do "file-kind" (format nil "~a~%~a~{~%~a~}" icon face names) 0 0))
  names)

;; A directory and a file of no kind, which `dired-type' knows by other means.
(%do "file-kind" (format nil "folder~%function~%/") 0 0)
(%do "file-kind" (format nil "file~%comment~%") 0 0)

(loop for (icon face kind . names) in
      '(("text"     "comment"  "Documents" ".txt" ".text" ".log" ".rst")
        ("markdown" "type"     "Documents" ".md" ".markdown" ".mdx")
        ("outline"  "string"   "Documents" ".org")
        ("tex"      "type"     "Documents" ".tex" ".bib" ".sty" ".cls")
        ("pdf"      "error"    "Documents" ".pdf" ".ps" ".eps" ".djvu")
        ("book"     "constant" "Documents" ".epub" ".mobi")
        ("text"     "type"     "Documents" ".doc" ".docx" ".odt" ".rtf" ".pages")
        ("info"     "type"     "Documents" "readme" "readme.md" "readme.org" "readme.txt"
                               "changelog" "changelog.md" "contributing.md")
        ("license"  "comment"  "Documents" "license" "license.md" "license.txt" "copying" "authors")
        ("code"     "function" "Code" ".js" ".jsx" ".mjs" ".cjs" ".ts" ".tsx" ".go" ".java" ".kt"
                               ".swift" ".rb" ".php" ".lua" ".zig" ".hs" ".ml" ".mli" ".ex" ".exs"
                               ".erl" ".scala" ".dart" ".r" ".jl" ".m" ".mm" ".cs" ".fs" ".s" ".asm"
                               ".pl" ".vim" ".nix")
        ("gear"     "constant" "Code" ".rs")
        ("python"   "function" "Code" ".py" ".pyi" ".pyx")
        ("lambda"   "keyword"  "Code" ".lisp" ".lsp" ".cl" ".asd" ".el" ".scm" ".rkt" ".clj" ".cljs")
        ("c"        "type"     "Code" ".c" ".h")
        ("cpp"      "type"     "Code" ".cpp" ".cc" ".cxx" ".hpp" ".hh" ".hxx" ".cu")
        ("web"      "warning"  "Code" ".html" ".htm" ".vue" ".svelte" ".astro")
        ("style"    "keyword"  "Code" ".css" ".scss" ".sass" ".less")
        ("terminal" "string"   "Code" ".sh" ".bash" ".zsh" ".fish" ".command" ".ps1" ".bat")
        ("notebook" "warning"  "Code" ".ipynb")
        ("table"    "string"   "Data" ".csv" ".tsv" ".xls" ".xlsx" ".ods" ".numbers" ".parquet")
        ("database" "constant" "Data" ".db" ".sqlite" ".sqlite3" ".sql")
        ("braces"   "warning"  "Data" ".json" ".jsonc" ".json5" ".jsonl" ".ndjson")
        ("config"   "variable" "Settings" ".toml" ".yaml" ".yml" ".ini" ".cfg" ".conf" ".xml"
                               ".plist" ".env" ".editorconfig" ".properties")
        ("test"     "number"   "Settings" "makefile" "cmakelists.txt" "justfile" "rakefile" ".mk" ".cmake")
        ("package"  "number"   "Settings" "dockerfile" "cargo.toml" "package.json" "pyproject.toml"
                               "go.mod" "gemfile" "requirements.txt" "setup.py")
        ("lock"     "comment"  "Settings" ".lock" "package-lock.json" "go.sum" "pnpm-lock.yaml")
        ("git"      "warning"  "Settings" ".gitignore" ".gitattributes" ".gitmodules" ".gitconfig" ".patch" ".diff")
        ("key"      "warning"  "Settings" ".pem" ".key" ".pub" ".crt" ".cer" ".gpg" ".asc" ".p12")
        ("image"    "keyword"  "Images" ".png" ".jpg" ".jpeg" ".gif" ".webp" ".svg" ".bmp" ".tif"
                               ".tiff" ".ico" ".icns" ".heic" ".avif" ".psd" ".raw")
        ("video"    "number"   "Media" ".mp4" ".mov" ".mkv" ".webm" ".avi" ".m4v")
        ("audio"    "number"   "Media" ".mp3" ".wav" ".flac" ".m4a" ".aac" ".ogg" ".aiff" ".mid")
        ("font"     "type"     "Media" ".ttf" ".otf" ".woff" ".woff2" ".ttc")
        ("archive"  "warning"  "Archives" ".zip" ".tar" ".gz" ".tgz" ".bz2" ".xz" ".zst" ".7z"
                               ".rar" ".dmg" ".pkg" ".deb" ".rpm" ".jar" ".whl" ".iso")
        ("binary"   "comment"  "Other" ".o" ".a" ".so" ".dylib" ".dll" ".exe" ".bin" ".class"
                               ".pyc" ".wasm" ".rlib"))
      do (add-dired-type names :icon icon :face face :kind kind))

(defun dired-type (file)
  "`(ICON FACE KIND)' for FILE. The whole name is looked up first, then the
longest ending: `a.tar.gz' is a `.tar.gz' if somebody has said what that is, and a
`.gz' if not."
  (let ((name (string-downcase (dired-file-name file))))
    (cond ((string= name "..") '("up" "comment" "The directory above"))
          ((string= name ".") '("folder" "comment" "This directory"))
          ((dired-file-directory-p file)
           (list (cond ((dired-file-open-p file) "folder-open")
                       ((dired-file-link file) "folder-link")
                       (t "folder"))
                 "function" "Folders"))
          ((gethash name *dired-types*))
          ((loop for dot = (position #\. name) then (position #\. name :start (1+ dot))
                 while dot
                 thereis (gethash (subseq name dot) *dired-types*)))
          ((dired-file-link file) '("file-link" "link" "Other"))
          ((logtest #o111 (dired-file-mode file)) '("terminal" "string" "Programs"))
          (t '("file" "comment" "Other")))))

;;; ---------------------------------------------------------------------------
;;; Which files, and in what order

(defparameter *dired-sorts*
  '((:name) (:date . dired-file-time) (:size . dired-file-size)
    (:extension . dired-file-extension) (:kind . %dired-kind))
  "What `dired-sort' offers: a name, and the function of a file that answers what
to sort by. By name needs none, since that is the order files come in.")

(defparameter *dired-groups*
  '((:kind . %dired-kind-heading) (:date . %dired-age) (:extension . dired-file-extension))
  "What `dired-group' offers: a name, and the function that answers a heading.")

(defun %dired-kind (file) (third (dired-type file)))

(defun %dired-kind-heading (file)
  (if (dired-file-directory-p file) '(-1 . "Folders") (%dired-kind file)))

(defun %dired-age (file)
  (let ((day (%dired-days-ago (dired-file-time file))))
    (cond ((null day) '(9 . "No date"))
          ((<= day 0) '(1 . "Today"))
          ((= day 1) '(2 . "Yesterday"))
          ((< day 7) '(3 . "This week"))
          ((< day 31) '(4 . "This month"))
          ((< day 365) '(5 . "This year"))
          (t '(6 . "Older")))))

(defun %dired-chosen (choice table)
  "The function CHOICE stands for in TABLE, or CHOICE when it is one itself."
  (if (keywordp choice) (cdr (assoc choice table)) choice))

(defun %dired-before (a b)
  "Whether what one file sorts by goes above another's."
  (cond ((null b) (and a t))
        ((null a) nil)
        ((and (realp a) (realp b)) (> a b))
        (t (and (string-lessp (princ-to-string a) (princ-to-string b)) t))))

(defun %dired-sorted (files)
  "FILES, which come sorted by name, the way they are to be shown."
  (let ((key (%dired-chosen *dired-sort* *dired-sorts*)))
    ;; Stable, so that files that tie stay in order of name.
    (when key (setf files (stable-sort (copy-list files) #'%dired-before :key key)))
    (when *dired-reverse* (setf files (reverse files)))
    (when *dired-directories-first*
      (setf files (append (remove-if-not #'dired-file-directory-p files)
                          (remove-if #'dired-file-directory-p files))))
    files))

(defun %dired-glob-p (pattern name &optional (p 0) (n 0))
  "Whether NAME is as PATTERN says, where `*' is anything and `?' any one letter."
  (loop
    (cond ((= p (length pattern)) (return (= n (length name))))
          ((char= (char pattern p) #\*)
           (return (loop for at from n to (length name)
                         thereis (%dired-glob-p pattern name (1+ p) at))))
          ((or (= n (length name))
               (not (or (char= (char pattern p) #\?)
                        (char-equal (char pattern p) (char name n)))))
           (return nil)))
    (incf p) (incf n)))

(defun dired-match-p (text file)
  "Whether FILE's name has every word of TEXT in it. A word with a `*' or a `?' is
the whole name, `*.rs', and one that starts with `!' must not match."
  (let ((name (dired-file-name file)))
    (flet ((one-p (word)
             (if (find-if (lambda (c) (find c "*?")) word)
                 (%dired-glob-p word name)
                 (search word name :test #'char-equal))))
      (every (lambda (word)
               (cond ((string= word "") t)
                     ((and (char= (char word 0) #\!) (> (length word) 1))
                      (not (one-p (subseq word 1))))
                     (t (one-p word))))
             (split-string text #\Space)))))

(defun %dired-wanted-p (file)
  (cond ((and (not (fifth *dired-state*))
              (some (lambda (pattern) (dired-match-p pattern file)) *dired-omit*))
         nil)
        ;; An open directory stays, or what matches in it would hang from nothing.
        ((dired-file-open-p file) t)
        (t (let ((text (dired-filter-text))) (or (null text) (dired-match-p text file))))))

(defun %dired-dots (files)
  "Those of FILES that `*dired-show-dots*' wants above the rest."
  (when *dired-show-dots*
    (remove-if-not (lambda (file)
                     (or (string= (dired-file-name file) "..")
                         (and (eq *dired-show-dots* t) (%dired-dot-p file))))
                   files)))

(defun dired-arrange (files)
  "The page's files in groups, `(HEADING . FILES)' each, filtered, sorted, and with
what is in a directory opened in place below it. HEADING is NIL without
`*dired-group*'. Everything that asks what is on the page is answered from here,
so a page function of your own starts by calling it.

`..' is in none of the groups. It is `dired-dots', whatever the order, the filter
and the headings are, and there when there are no files at all."
  (let ((below (make-hash-table)) (groups nil)
        (heading (%dired-chosen *dired-group* *dired-groups*)))
    (clrhash *dired-depths*)
    (setf *dired-left-out* 0
          *dired-dots* (%dired-dots files))
    (dolist (file files)
      (cond ((%dired-dot-p file))
            ((%dired-wanted-p file) (push file (gethash (%dired-parent file) below)))
            (t (incf *dired-left-out*))))
    (maphash (lambda (id under) (setf (gethash id below) (%dired-sorted (nreverse under)))) below)
    (labels ((family (file depth)
               (when (plusp depth) (setf (gethash (dired-file-id file) *dired-depths*) depth))
               (cons file (when (dired-file-open-p file)
                            (loop for under in (gethash (dired-file-id file) below)
                                  nconc (family under (1+ depth)))))))
      (if (null heading)
          (setf groups (list (cons nil (loop for file in (gethash 0 below)
                                             nconc (family file 0)))))
          (progn
            (dolist (file (gethash 0 below))
              (let* ((over (funcall heading file))
                     (group (or (assoc over groups :test #'equal)
                                (first (push (list over) groups)))))
                (setf (cdr group) (revappend (family file 0) (cdr group)))))
            (setf groups
                  (sort (loop for (over . files) in groups collect (cons over (nreverse files)))
                        (lambda (a b)
                          (let ((n (if (consp a) (car a) 0)) (m (if (consp b) (car b) 0)))
                            (or (< n m) (and (= n m) (string-lessp (%dired-heading a) (%dired-heading b))))))
                        :key #'car)))))
    (setf *dired-shown* (loop for (nil . files) in groups append files))
    groups))

(defun %dired-top-p (file) (zerop (%dired-parent file)))

(defun %dired-heading (over)
  (let ((name (if (consp over) (cdr over) over)))
    (if (member name '(nil "") :test #'equal) "None" (princ-to-string name))))

;;; ---------------------------------------------------------------------------
;;; Numbers a person reads

(defparameter *dired-months* #("Jan" "Feb" "Mar" "Apr" "May" "Jun" "Jul" "Aug" "Sep" "Oct" "Nov" "Dec"))

(defvar *dired-midnight* 0 "When today began.")

(defun %dired-days-ago (time)
  "How many midnights ago TIME was, or NIL."
  (and time (ceiling (- *dired-midnight* time) 86400)))

(defun %dired-short-date (time)
  (multiple-value-bind (s mi h d mo y) (decode-universal-time time)
    (declare (ignore s))
    (if (< -1 (- *dired-now* time) (* 183 86400))
        (format nil "~2d ~a ~2,'0d:~2,'0d" d (aref *dired-months* (1- mo)) h mi)
        (format nil "~2d ~a  ~d" d (aref *dired-months* (1- mo)) y))))

(defun %dired-relative-date (time)
  (let ((ago (- *dired-now* time)) (days (%dired-days-ago time)))
    (cond ((< ago -60) (%dired-short-date time)) ; a clock that disagrees
          ((< ago 60) "just now")
          ((< ago 3600) (format nil "~d min ago" (floor ago 60)))
          ((or (<= days 0) (< ago (* 6 3600)))
           (format nil "~d hour~:p ago" (floor ago 3600)))
          ((= days 1) "yesterday")
          ((< days 7) (format nil "~d days ago" days))
          (t (multiple-value-bind (s mi h d mo y) (decode-universal-time time)
               (declare (ignore s mi h))
               (if (< ago (* 300 86400))
                   (format nil "~d ~a" d (aref *dired-months* (1- mo)))
                   (format nil "~d ~a ~d" d (aref *dired-months* (1- mo)) y)))))))

(defun dired-format-date (time)
  "TIME, a universal time or NIL, as `*dired-date-format*' has it."
  (cond ((null time) "")
        ((eq *dired-date-format* :relative) (%dired-relative-date time))
        ((eq *dired-date-format* :short) (%dired-short-date time))
        ((eq *dired-date-format* :iso)
         (multiple-value-bind (s mi h d mo y) (decode-universal-time time)
           (declare (ignore s))
           (format nil "~d-~2,'0d-~2,'0d ~2,'0d:~2,'0d" y mo d h mi)))
        (t (funcall *dired-date-format* time))))

(defun dired-format-size (bytes)
  "BYTES as `*dired-size-format*' has it. In thousands, as Finder counts."
  (cond ((eq *dired-size-format* :human)
         (if (< bytes 1000)
             (format nil "~d B" bytes)
             (loop for unit in '("KB" "MB" "GB" "TB" "PB")
                   ;; In tenths, and integers all the way: a listing asks this of
                   ;; every file, and a float printed is ten times the work.
                   for tenths = (round bytes 100) then (round tenths 1000)
                   when (or (< tenths 9995) (string= unit "PB"))
                     return (if (< tenths 100)
                                (format nil "~d.~d ~a" (floor tenths 10) (mod tenths 10) unit)
                                (format nil "~d ~a" (round tenths 10) unit)))))
        ((eq *dired-size-format* :bytes) (format nil "~:d" bytes))
        (t (funcall *dired-size-format* bytes))))

(defun %dired-permissions (mode)
  (let ((text (make-string 9 :initial-element #\-)))
    (dotimes (i 9 text)
      (when (logbitp (- 8 i) mode) (setf (char text i) (char "rwxrwxrwx" i))))))

(defun %dired-fitting (text width from-end)
  "How many characters at the start of TEXT, or FROM-END, fit in WIDTH columns: a
Chinese one takes two."
  (loop with length = (length text)
        for i from 0 below length
        sum (string-width (string (char text (if from-end (- length i 1) i)))) into wide
        when (> wide width) return i
        finally (return length)))

(defun %dired-shorten (text width)
  "TEXT in WIDTH columns, its middle left out if it must be: the end of a name says
what it is as much as the start does."
  (if (<= (string-width text) width)
      text
      (let* ((end (min 12 (floor (1- width) 3)))
             (head (%dired-fitting text (max 0 (- width end 1)) nil))
             (tail (min (%dired-fitting text end t) (- (length text) head))))
        (concatenate 'string (subseq text 0 head) "…" (subseq text (- (length text) tail))))))

;;; ---------------------------------------------------------------------------
;;; Columns

(defvar *dired-columns* (make-hash-table)
  "Name -> (FUNCTION . OPTIONS), as `define-dired-column' leaves them.")

(defmacro define-dired-column (name (file) (&rest options) doc &body body)
  "Define column NAME, a keyword to put in `*dired-layouts*'. BODY answers what it
shows of FILE: a string, a cell `(STRING . PLIST)', a list of those, or NIL.

OPTIONS are :ALIGN, :LEFT or :RIGHT; :GAP, the spaces before it, 2 unless said;
and :FACE, for what BODY gives no face of its own: a face, a plist of cell
properties, or :DIM for `*dired-dim*'. A column is as wide as the widest thing in
it."
  `(progn
     (setf (gethash ,name *dired-columns*)
           (cons (lambda (,file) (declare (ignorable ,file)) ,doc ,@body) (list ,@options)))
     ,name))

(define-dired-column :mark (file) (:gap 1)
  "A tick on a marked file, a bin on one flagged for deletion."
  (let ((mark (dired-file-mark file)))
    (cond ((null mark) "  ")
          ((not *dired-icons*) (list mark :face (if (string= mark "D") "error" "accent")))
          ((string= mark "D") '("" :icon "trash" :face "error"))
          (t '("" :icon "check" :face "accent")))))

(define-dired-column :icon (file) (:gap 1)
  "What kind of file it is."
  (when *dired-icons*
    (destructuring-bind (icon face kind) (dired-type file)
      (list "" :icon icon :help-echo kind
               :face (if (equal (dired-file-git file) "!") "comment" face)))))

(defun dired-dim (text) "TEXT as a cell that stands back." (list* text *dired-dim*))

(defvar *dired-name-room* 0 "How many columns the name has, on the page being drawn.")

(define-dired-column :name (file) (:gap 1)
  "The name, and where a link goes."
  (let* ((depth (gethash (dired-file-id file) *dired-depths* 0))
         (name (concatenate 'string (dired-file-name file)
                            (if (dired-file-directory-p file) *dired-directory-suffix* "")))
         (room (max 8 (- *dired-name-room* (* 3 depth))))
         (short (%dired-shorten name room))
         (look (some (lambda (f) (funcall f file)) *dired-name-functions*))
         (look (if (stringp look) (list :face look) look))
         (link (dired-file-link file))
         (left (- room (string-width short) 3)))
    (append (list (list* name :point t
                         (if (eq short name) look (list* :display short :help-echo name look))))
            (when (and (stringp link) (> left 5))
              (list (dired-dim (concatenate 'string " → " (%dired-shorten link left))))))))

(define-dired-column :git (file) ()
  "What git says: M changed, A added, ? new, U in conflict; a dot on a directory
with something of the kind in it."
  (let* ((git (dired-file-git file)) (face (%dired-git-face git)))
    (when (and face (string/= git "!"))
      (list (if (and (dired-file-directory-p file) (string/= git "?")) "•" git) :face face))))

(define-dired-column :permissions (file) (:face :dim)
  "Who may read, write and run it."
  (%dired-permissions (dired-file-mode file)))

(define-dired-column :size (file) (:align :right :face :dim)
  "How large it is. Nothing for a directory, whose own size says nothing."
  (unless (dired-file-directory-p file) (dired-format-size (dired-file-size file))))

(define-dired-column :date (file) (:face :dim)
  "When it last changed, as `*dired-date-format*' has it."
  (dired-format-date (dired-file-time file)))

(define-dired-column :kind (file) (:face :dim)
  "What kind of file it is, in a word."
  (%dired-kind file))

;;; How a name looks

(defun %dired-git-face (git) (cdr (assoc git *dired-git-faces* :test #'equal)))

(defun dired-marked-look (file)
  "A marked file on a band the width of the window, and a flagged one in red."
  (let ((mark (dired-file-mark file)))
    (cond ((equal mark "D") '(:face "error" :line-background "current-line"))
          (mark '(:face "accent" :weight :bold :line-background "current-line")))))

(defun dired-git-look (file)
  "A file git has something to say about, in the colour of what it says. A
directory keeps its own, and only an ignored one is dimmed."
  (let ((git (dired-file-git file)))
    (when (and git (or (string= git "!") (not (dired-file-directory-p file))))
      (if (string= git "!") *dired-dim* (list :face (%dired-git-face git))))))

(defun dired-type-look (file)
  "Directories stand out, dotfiles stand back, and so does `..'."
  (cond ((%dired-dot-p file) *dired-dim*)
        ((dired-file-directory-p file)
         (if (dired-file-hidden-p file) '(:face "function") '(:face "function" :weight :bold)))
        ((dired-file-hidden-p file) *dired-dim*)
        (t '(:face "default"))))

;;; ---------------------------------------------------------------------------
;;; The lines above

(defun dired-crumbs (directory)
  "DIRECTORY's names from the top, home being `~' and a remote one's first its host."
  (let ((at 0) (first nil))
    (if (dired-remote-p)
        ;; /ssh:HOST:PATH
        (let* ((host (1+ (or (position #\: directory) -1)))
               (path (or (position #\: directory :start host) (length directory))))
          (setf first (subseq directory host path) at (min (length directory) (1+ path))))
        (let ((home (string-right-trim "/" (namestring (user-homedir-pathname)))))
          (if (and (eql (search home directory) 0)
                   (or (= (length home) (length directory))
                       (char= (char directory (length home)) #\/)))
              (setf first "~" at (length home))
              (setf first "/"))))
    (cons first (remove "" (split-string (subseq directory at) #\/) :test #'string=))))

(defun dired-breadcrumbs ()
  "Where you are, and on which git branch."
  (let* ((crumbs (dired-crumbs (dired-directory)))
         (branch (dired-branch))
         (room (- (or (window-width) 0) 12 (if branch (+ 6 (length branch)) 0))))
    ;; A path too long for the window loses names from its middle: where it starts
    ;; and where you are is what is read.
    (loop with gone = nil
          while (and (> room 0) (> (length crumbs) 3)
                     (> (loop for c in crumbs sum (+ 3 (length c))) room))
          do (setf crumbs (list* (first crumbs) "…" (nthcdr (if gone 3 2) crumbs)) gone t))
    (append
     (when *dired-icons*
       (list (list "" :icon (if (dired-remote-p) "web" "folder-open") :face "function") " "))
     (loop for (crumb . more) on crumbs
           append (if more
                      (list (dired-dim crumb) (dired-dim " › "))
                      (list (list crumb :face "heading-1" :weight :bold))))
     (when branch
       (list "   "
             (if *dired-icons* (list "" :icon "git" :face "accent") "")
             (dired-dim (format nil " ~a" branch)))))))

(defun dired-summary ()
  "What is in it, and everything that is making the page look as it does."
  (let ((folders 0) (count 0) (bytes 0) (marked 0) (flagged 0) (parts nil)
        (hidden (+ (sixth *dired-state*) *dired-left-out*)) (filter (dired-filter-text)))
    (dolist (file *dired-shown*)
      (cond ((dired-file-directory-p file) (incf folders))
            (t (incf count) (incf bytes (dired-file-size file))))
      (let ((mark (dired-file-mark file)))
        (cond ((equal mark "*") (incf marked)) (mark (incf flagged)))))
    (flet ((part (face control &rest args)
             (when parts (push (dired-dim " · ") parts))
             (let ((text (apply #'format nil control args)))
               (push (if face (list text :face face) (dired-dim text)) parts))))
      (when (plusp folders) (part nil "~d folder~:p" folders))
      (when (plusp count)
        (part nil "~d file~:p" count)
        (part nil "~a" (dired-format-size bytes)))
      (when (= 0 folders count) (part nil (if filter "nothing matches" "empty")))
      (unless (and (eq *dired-sort* :name) (not *dired-reverse*))
        (part nil "by ~a~:[~;, reversed~]"
              (if (keywordp *dired-sort*) (string-downcase *dired-sort*) "your own order")
              *dired-reverse*))
      (when filter (part "warning" "only ~a" filter))
      (when (and (plusp hidden) (not filter)) (part nil "~d hidden" hidden))
      (when (plusp marked) (part "accent" "~d marked" marked))
      (when (plusp flagged) (part "error" "~d to delete" flagged)))
    (append (when *dired-icons* (list "   ")) (nreverse parts))))

;;; ---------------------------------------------------------------------------
;;; The page

(defun %dired-cells (shown)
  "What a column's body answered, as a list of cells."
  (cond ((null shown) nil)
        ((stringp shown) (list shown))
        ((and (stringp (first shown)) (or (null (rest shown)) (keywordp (second shown)))) (list shown))
        (t shown)))

(defun %dired-cell-width (cell)
  (cond ((stringp cell) (string-width cell))
        ((and (string= (car cell) "") (getf (cdr cell) :icon)) 2)
        (t (string-width (or (getf (cdr cell) :display) (car cell))))))

(defun %dired-measured (options rows)
  "ROWS, a list of cells each, as a column: `(OPTIONS WIDTH . ROWS)', where a row is
now `(WIDTH . CELLS)', since how wide each is is asked again when it is padded."
  (let ((rows (loop for cells in rows
                    collect (cons (loop for cell in cells sum (%dired-cell-width cell)) cells))))
    (list* options (loop for row in rows maximize (car row)) rows)))

(defun %dired-column-for-p (name file)
  "Whether column NAME has anything to say about FILE. `..' has an icon and a name,
and the room for a mark, which keeps them in line where it is alone. How old the
directory above is says nothing about this one, and a column of yours is about files;
but in a layout with no :NAME one of yours stands for it, so there all are asked."
  (or (not (%dired-dot-p file))
      (member name '(:mark :icon :name))
      (not (member :name (dired-layout)))))

(defun %dired-column (name files)
  "Column NAME for FILES, as `%dired-measured' answers one."
  (let ((column (gethash name *dired-columns*)))
    (if (null column)
        (progn (message (format nil "dired: there is no column ~s" name))
               (%dired-measured nil nil))
        (let* ((face (getf (cdr column) :face))
               (look (cond ((eq face :dim) *dired-dim*) ((stringp face) (list :face face)) (t face))))
          (%dired-measured
           (cdr column)
           (flet ((cells (file)
                    (let ((shown (when (%dired-column-for-p name file)
                                   (%dired-cells (funcall (car column) file)))))
                      (if look
                          (loop for cell in shown
                                collect (cond ((stringp cell) (list* cell look))
                                              ((getf (cdr cell) :face) cell)
                                              (t (append cell look))))
                          shown))))
             ;; One that fails is somebody's config, and says so. It is asked again
             ;; a file at a time, which is too slow to do at first, so that only the
             ;; files it fails for go without; and none ever goes without a name.
             (handler-case (mapcar #'cells files)
               (error (e)
                 (message (format nil "dired: column ~s: ~a" name e))
                 (loop for file in files
                       collect (handler-case (cells file)
                                 (error () (when (eq name :name)
                                             (list (list (dired-file-name file) :point t))))))))))))))

(defun %dired-tree (column files icons)
  "The name's COLUMN with each file as far in as it is deep. An icon that is just
before the name goes in with it, so the two become one column."
  (let ((icons (and icons (plusp (or (second icons) 0)) (cddr icons))))
    (if (and (null icons) (zerop (hash-table-count *dired-depths*)))
        column
        (%dired-measured
         (first column)
         (loop for file in files
               for (nil . name) in (cddr column)
               for icon = (cdr (pop icons))
               for depth = (gethash (dired-file-id file) *dired-depths* 0)
               collect (append (when (plusp depth)
                                 (list (make-string (* 3 depth) :initial-element #\Space)))
                               icon (when icon '(" ")) name))))))

(defun dired-layout () "The columns there are now." (nth *dired-layout* *dired-layouts*))

(defun dired-rows (files)
  "FILES as rows, in the columns of the layout, aligned. What does not fit in the
window is left out from the right, but the name never is."
  (let* ((names (dired-layout))
         (window (or (window-width) 0))
         (columns (loop for name in names
                        unless (eq name :name) collect (cons name (%dired-column name files))))
         (room 0))
    (flet ((taken (name)
             (destructuring-bind (options width . rows) (cdr (assoc name columns))
               (declare (ignore rows))
               (if (plusp (or width 0)) (+ width (getf options :gap 2)) 0))))
      (loop
        (setf room (- window 2 (loop for name in names unless (eq name :name) sum (taken name))))
        (when (or (<= window 0) (>= room 24) (not (member :name names))
                  (eq (first (last names)) :name))
          (return))
        (setf names (butlast names)))
      (setf *dired-name-room* (if (plusp window) (max 8 (min room *dired-name-width*)) *dired-name-width*)))
    (when (member :name names)
      (push (cons :name (%dired-tree (%dired-column :name files) files
                                     (let ((before (loop for (a b) on names when (eq b :name) return a)))
                                       (when (eq before :icon)
                                         (setf names (remove :icon names))
                                         (cdr (assoc :icon columns))))))
            columns))
    (let ((columns (loop for name in names
                         for column = (cdr (assoc name columns))
                         when (plusp (or (second column) 0)) collect column))
          (blanks (make-hash-table)))
      (flet ((blank (n) (or (gethash n blanks)
                            (setf (gethash n blanks) (make-string n :initial-element #\Space)))))
        (let ((rows (loop for file in files collect (list (dired-file-id file)))))
          ;; A column at a time, and each row built backwards.
          (loop for (column . more) on columns
                for (options width . shown) = column
                for gap = (getf options :gap 2)
                for right = (eq (getf options :align) :right)
                do (loop for row in rows
                         for (wide . cells) in shown
                         for pad = (- width wide)
                         do (let ((before (+ gap (if right pad 0))))
                              (when (plusp before) (push (blank before) (cdr row))))
                            (dolist (cell cells) (push cell (cdr row)))
                            (when (and more (not right) (plusp pad)) (push (blank pad) (cdr row)))))
          (dolist (row rows rows) (setf (cdr row) (nreverse (cdr row)))))))))

(defun %dired-lines (functions)
  "The lines FUNCTIONS answer, level with the icons."
  (loop for f in functions
        for cells = (handler-case (%dired-cells (funcall f))
                      (error (e) (message (format nil "dired: ~a: ~a" f e)) nil))
        when cells collect (list* 0 (if *dired-icons* "    " " ") cells)))

(defun dired-page (files)
  "The page as it is shipped: `*dired-header*', `..', the files, `*dired-footer*'."
  (let* ((groups (dired-arrange files))
         ;; Laid out together, so that a column is one column down the whole page.
         (rows (dired-rows (append *dired-dots* *dired-shown*)))
         (dots (loop repeat (length *dired-dots*) collect (pop rows)))
         (header (%dired-lines *dired-header*))
         (footer (%dired-lines *dired-footer*)))
    (append
     header
     (when header (list (list 0)))
     dots
     (loop for (heading . files) in groups
           for first = (null dots) then nil
           for here = (loop repeat (length files) collect (pop rows))
           when *dired-group*
             append (append (unless first (list (list 0)))
                            (list (list 0 (if *dired-icons* "    " " ")
                                        (list (%dired-heading heading) :face "heading-2" :weight :bold)
                                        (dired-dim (format nil "  ~d" (count-if #'%dired-top-p files))))))
           append here)
     (when footer (cons (list 0) footer)))))

(defun %dired-say ()
  "Put on the modeline what is as true of the page when its top has scrolled away: how
much is in it, what is marked or left out, and the branch."
  (let ((id (first *dired-state*)) (folders 0) (bytes 0) (marked 0) (count (length *dired-shown*))
        (hidden (+ (sixth *dired-state*) *dired-left-out*)) (filter (dired-filter-text)))
    (dolist (file *dired-shown*)
      (if (dired-file-directory-p file) (incf folders) (incf bytes (dired-file-size file)))
      (when (dired-file-mark file) (incf marked)))
    (modeline-fact :marked (and (plusp marked) (format nil "~d marked" marked)) :buffer id :face "accent"
                   :help "What a command about files acts on")
    (modeline-fact :filter (and filter (format nil "only ~a" filter)) :buffer id :face "warning"
                   :icon "filter" :command "dired-filter" :help "Click to change what is shown")
    (modeline-fact :items (format nil "~d item~:p~@[, ~a~]" count
                                  (and (< folders count) (dired-format-size bytes)))
                   :buffer id :command "dired-toggle-hidden"
                   :help (format nil "~d folder~:p and ~d file~:p~@[, and ~d hidden~]. Click to show or hide those"
                                 folders (- count folders) (and (plusp hidden) hidden)))
    (modeline-fact :branch (dired-branch) :buffer id :icon "git" :command "magit-status"
                   :help "Click for Magit")))

(defun %dired-draw ()
  "Draw the listing. The editor calls this whenever there is something new in it."
  (let* ((listing (%query "dired-listing" 0 0)) (files (rest listing)))
    ;; A key held down asks for more pages than can be drawn, and the first of the
    ;; calls that have piled up has already drawn what the last one asked for.
    (when (and (first listing) (not (eql (second (first listing)) *dired-drawn*)))
      ;; With nothing on the page but `..' the cursor is there for want of a file,
      ;; so when there are some, a filter having been put right, it is on the first.
      (when (and *dired-dots* (null *dired-shown*)
                 (equal (third (first listing)) (dired-directory))
                 (null (seventh (first listing))))
        (setf (seventh (first listing)) t))
      (setf *dired-dots* nil            ; a page that does not ask for it has none
            *dired-state* (first listing)
            *dired-drawn* (second *dired-state*)
            *dired-now* (get-universal-time)
            *dired-midnight* (multiple-value-bind (s mi h) (decode-universal-time *dired-now*)
                               (- *dired-now* s (* 60 mi) (* 3600 h))))
      (%draw-page (first *dired-state*)
                  (handler-case (funcall *dired-page-function* files)
                    (error (e)
                      ;; A page there must be, or the keys have nothing to act on.
                      (message (format nil "dired: ~a: ~a" *dired-page-function* e))
                      (setf *dired-dots* (%dired-dots files)
                            *dired-shown* (remove-if #'%dired-dot-p files))
                      (loop for file in (append *dired-dots* *dired-shown*)
                            collect (list (dired-file-id file) "  " (dired-file-name file)))))
                  (seventh *dired-state*))
      (%dired-say)
      (dolist (f *dired-after-draw-functions*)
        (handler-case (funcall f)
          (error (e) (message (format nil "dired: ~a: ~a" f e)))))))
  nil)

;;; ---------------------------------------------------------------------------
;;; Commands

(define-derived-mode dired-mode nil)

(defun dired-redraw ()
  "Draw the listing again, after changing how it looks."
  (dired "redraw")
  nil)

(defun dired-next-layout ()
  "The next of `*dired-layouts*': more about each file, or less."
  (setf *dired-layout* (mod (1+ *dired-layout*) (length *dired-layouts*)))
  (dired-redraw))

(defun %dired-choose (label table then &rest others)
  "Ask for one of TABLE's names and call THEN with it, or with NIL for another."
  (completing-read label (append (mapcar (lambda (row) (string-downcase (car row))) table) others)
                   (lambda (answer)
                     (when answer
                       (funcall then (car (find answer table :test #'string-equal :key #'car))))))
  nil) ; what a command answers is shown in the status line

(defun dired-sort ()
  "Choose what to sort by."
  (%dired-choose "Sort by: " *dired-sorts*
                 (lambda (choice)
                   (when choice
                     (setf *dired-sort* choice)
                     (dired-redraw)))))

(defun dired-reverse ()
  "Turn the order round."
  (setf *dired-reverse* (not *dired-reverse*))
  (dired-redraw))

(defun dired-group ()
  "Choose what to put headings over, or none."
  (%dired-choose "Group by: " *dired-groups*
                 (lambda (choice)
                   (setf *dired-group* choice)
                   (dired-redraw))
                 "none"))

(defun dired-filter ()
  "Show only the files whose names have some words in them, `*.rs' or `!test'
included. An empty answer shows them all again, and so does another directory."
  (read-string "Show only: "
               (lambda (text)
                 (when text
                   (setf *dired-filter* (and (string/= text "") (cons (dired-directory) text)))
                   (dired-redraw))))
  nil)

(defun dired-mark-files (files &optional (mark "*"))
  "Give FILES, from `dired-files', the MARK \"*\" or \"D\"; NIL takes it off."
  (when files
    (dired (format nil "mark-ids ~a~{ ~d~}" (or mark "-") (mapcar #'dired-file-id files)))))

(defun dired-mark-when (predicate &optional (mark "*"))
  "Mark every file on the page that PREDICATE is true of."
  (dired-mark-files (remove-if-not predicate *dired-shown*) mark))

(defun dired-mark-matching ()
  "Mark the files whose names match, as `dired-filter' takes them."
  (read-string "Mark: "
               (lambda (text)
                 (when (and text (string/= text ""))
                   (dired-mark-when (lambda (file) (dired-match-p text file))))))
  nil)

(defun dired-home () "Go to your home directory." (dired "~"))

(defun dired-toggle-icons ()
  "Icons on, or off."
  (setf *dired-icons* (not *dired-icons*))
  (dired-redraw))

(defun %dired-desktop (path &rest options)
  "Hand PATH to the desktop, unless it is on another machine."
  (cond ((dired-remote-p) (message "that file is on another machine"))
        ((null *browse-url-program*) (message "there is no desktop to open it with"))
        (t (handler-case
               (progn (ext:run-program *browse-url-program* (append options (list path))
                                       :wait nil :input nil :output nil :error nil)
                      (message (format nil "opened ~a" path)))
             (error (e) (message (format nil "could not open ~a: ~a" path e)))))))

(defun dired-open-externally ()
  "Open the marked files, or this one, the way the desktop would."
  (let ((files (dired-marked)))
    (unless files (message "no file on this line"))
    (dolist (file files) (%dired-desktop (dired-file-path file)))))

(defun dired-reveal ()
  "Show this file in the Finder."
  (let ((file (dired-file)))
    (if file
        (apply #'%dired-desktop
               #+darwin (list (dired-file-path file) "-R")
               #-darwin (list (dired-directory)))
        (message "no file on this line"))))

(defun dired-help ()
  "Dired's keys, and how to change what it looks like."
  (help "Dired")
  nil)

;;; Files that do not open as text

(defvar *dired-openers* (make-hash-table :test #'equal) "\".mp4\" -> a function of a path.")

(defun add-dired-opener (extension function)
  "Have `RET' on a file ending in EXTENSION, \".mp4\", call FUNCTION with its path
instead of opening it in a buffer."
  (setf (gethash (string-downcase extension) *dired-openers*) function)
  (dired (format nil "opener ~a" extension))
  extension)

(defun %dired-open (path)
  (let ((dot (position #\. path :from-end t)))
    (funcall (or (and dot (gethash (string-downcase (subseq path dot)) *dired-openers*)) #'find-file)
             path)))

;;; `video-mode' plays the first three itself, on a Mac.
(dolist (extension '(#-darwin ".mp4" #-darwin ".mov" #-darwin ".m4v" ".mkv" ".webm" ".avi"
                     ".mp3" ".wav" ".flac" ".m4a" ".aac" ".ogg"))
  (add-dired-opener extension '%dired-desktop))

;;; ---------------------------------------------------------------------------
;;; Keys
;;;
;;; The verbs' own keys are in `init.lisp', which is yours, so these are only the
;;; ones it cannot have had. A letter you have bound in dired yourself is left
;;; alone, whichever side of `(load-runtime-modules)' it is on.

(let ((yours (key-bindings)))
  (loop for (keys command) on
        '("s" "dired-sort"         "S" "dired-reverse"       "f" "dired-filter"
          "(" "dired-next-layout"  "<tab>" "dired-toggle-open" "o" "dired-open-externally"
          "O" "dired-reveal"       "Y" "dired-copy-path"     "*" "dired-mark-matching"
          "~" "dired-home")
        by #'cddr
        unless (find-if (lambda (row) (and (string= (first row) "dired") (string= (second row) keys)
                                           (string/= (third row) command)))
                        yours)
          do (define-key "dired" keys command)))

(loop for (key command label) on
      '("s" "dired-sort" "Sort by"               "r" "dired-reverse" "Reverse the order"
        "g" "dired-group" "Group by"             "f" "dired-filter" "Show only"
        "l" "dired-next-layout" "More or less detail"
        "i" "dired-toggle-icons" "Icons on/off"  "h" "dired-toggle-hidden" "Hidden files on/off"
        "m" "dired-mark-matching" "Mark by name" "t" "dired-toggle-open" "Open in place"
        "o" "dired-open-externally" "Open with the desktop"
        "O" "dired-reveal" "Show in Finder"      "y" "dired-copy-path" "Copy the path"
        "?" "dired-help" "Help")
      by #'cdddr
      do (define-mode-key 'dired-mode (format nil "SPC m ~a" key) command)
         (when (fboundp 'which-key-describe) (which-key-describe command label)))

(dolist (name '("dired-files" "dired-dots" "dired-file" "dired-marked" "dired-directory" "dired-branch"
                "dired-remote-p" "dired-filter-text" "dired-layout" "dired-breadcrumbs"
                "dired-summary"))
  (pushnew name *hidden-commands* :test #'string=))

;;; From here on the editor asks `%dired-draw' for the page instead of drawing the
;;; plain one it has for an image without this file.
(dired "lisp-draws")
