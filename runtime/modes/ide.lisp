;;;; ide.lisp — what makes Python and C++ buffers an IDE's
;;;;
;;;; The typing half is not here. Splitting a line that is too long, carrying a
;;;; comment on, closing brackets and `g c' happen per keystroke, so they are
;;;; Rust (`crates/core/src/evil/code.rs') with `smart-keys' and `fill-column' as
;;;; their knobs. Completion, definitions, hover, rename and diagnostics are
;;;; `lsp.lisp', for every language with a server.
;;;;
;;;; This file is the rest: reformat (`SPC m f', and on save), fixes and
;;;; refactorings (`SPC m a'), the signature of the call being typed, run
;;;; (`SPC m r') and check a whole project (`SPC m c'), a header and its source (`SPC m s'), what the two languages need
;;;; installed or written down first (`python-setup', `cpp-setup'), and the line
;;;; length and indent the project has.

(in-package :zemacs)

;;; ---------------------------------------------------------------------------
;;; Asking the server

(defun %ide-ask (method params callback &key (key (lsp-session-for-buffer)) quiet)
  "Send METHOD about the live buffer and pass a result to CALLBACK. PARAMS go
beside the document's name; with none, the name is all that is sent. KEY is the
session to ask, the language's own by default, and QUIET says nothing about an
error. A buffer shown to its server as something else (a notebook) is refused:
edits to that text are not edits to this one."
  (let* ((path (buffer-file-name))
         (document (and path (jobj "uri" (lsp-path-uri path)))))
    (if (or (null key) (gethash (major-mode) *lsp-views*))
        (unless quiet (message "no language server for this buffer"))
        ;; Before the request, so the server answers about the text on screen.
        (progn
          (lsp-ensure)
          (rpc-request (%lsp-get key :conn) method
                       (if params (append (jobj "textDocument" document) params) document)
                       (lambda (result error)
                         (cond (error (unless quiet
                                        (message (format nil "lsp: ~a" (jget error "message")))))
                               ;; You have moved to another buffer meanwhile.
                               ((equal path (buffer-file-name)) (funcall callback result)))))))
    nil))

;;; ---------------------------------------------------------------------------
;;; Reformat
;;;
;;; For Python that is two things a server does apart, the imports and the rest,
;;; and the second has to start from what the first made of the text. So the
;;; formatter is shown that text for the length of one request and then given back
;;; what is in the buffer: what comes of it is one edit and one undo, and nothing
;;; half done is ever on the screen.

(defun %ide-format (&key quiet then)
  "Reformat the live buffer with whichever of its servers formats, and call THEN
if that changed it. QUIET is for a reformat nobody asked for by name: it says
nothing, and gives up where an asked for one would be waited for."
  (let* ((key (lsp-session-with "documentFormattingProvider" :companion t))
         (path (buffer-file-name)) (before (buffer-string))
         (asked (get-universal-time)))
    (labels ((say (text) (unless quiet (message text)))
             (current-p ()
               (cond ((not (equal before (buffer-string)))
                      (say "format: the text changed meanwhile, try again")
                      nil)
                     ;; Nobody wants the text they are typing in pulled straight
                     ;; under them, or an answer to a save they have forgotten.
                     (quiet (and (string= (evil-state) "normal")
                                 (<= (- (get-universal-time) asked) 3)))
                     (t t)))
             (finish (text)
               (when (current-p)
                 (cond ((equal text before) (say "format: nothing to change"))
                       (t (%lsp-edit-buffer text)
                          (say "formatted")
                          (when then (funcall then))))))
             (layout (text)
               (when (current-p)
                 (let ((same (equal text before)))
                   (unless same (%lsp-did-change key path text nil))
                   (%ide-ask "textDocument/formatting"
                             (jobj "options" (jobj "tabSize" (tab-width) "insertSpaces" t))
                             (lambda (edits) (finish (%lsp-edited text edits)))
                             :key key :quiet quiet)
                   (unless same (%lsp-did-change key path before nil))))))
      (cond ((null key)
             (say (if (derived-mode-p 'python-mode)
                      "format: no formatter here. M-x python-setup installs one"
                      "format: no language server here that formats")))
            ((and (derived-mode-p 'python-mode)
                  (%ide-offers-p key "source.organizeImports"))
             (let ((everything (jobj "start" (jobj "line" 0 "character" 0)
                                     "end" (jobj "line" (line-count) "character" 0))))
               (%ide-ask "textDocument/codeAction"
                         (jobj "range" everything
                               "context" (jobj "diagnostics" :empty-array
                                               "only" (jarr "source.organizeImports")))
                         (lambda (actions)
                           (%ide-resolved key (first actions)
                                          (lambda (action)
                                            (layout (%ide-action-text action path before)))))
                         :key key :quiet quiet)))
            (t (layout before)))))
  nil)

(defun %ide-offers-p (key kind)
  "Whether the server of session KEY has code actions of KIND. Kinds are a tree
spelled with dots, and ruff's is `source.organizeImports.ruff'."
  (let ((provider (jget (%lsp-get key :capabilities) "codeActionProvider")))
    (and (consp provider)
         (some (lambda (k) (let ((n (min (length k) (length kind))))
                             (string= k kind :end1 n :end2 n)))
               (jget provider "codeActionKinds")))))

(defun %ide-action-text (action path text)
  "What ACTION makes of TEXT, which is what PATH reads."
  (let* ((edit (jget action "edit"))
         (uri (lsp-path-uri path))
         (edits (or (cdr (assoc uri (jget edit "changes") :test #'equal))
                    (loop for d in (jget edit "documentChanges")
                          when (equal (jget d "textDocument" "uri") uri)
                            append (jget d "edits")))))
    (if edits (%lsp-edited text edits) text)))

(defun %ide-ask-style-first (path then)
  "Offer to write PATH's project a `.clang-format', then THEN.

clangd's own default indents by two whatever the file does, so a first reformat
without a style would touch every line."
  (completing-read
   (format nil "No .clang-format. Write ~a.clang-format (indent ~a, ~a columns)? "
           (lsp-project-root path) (tab-width) (fill-column))
   '("yes" "no, format in LLVM style")
   (lambda (answer)
     (when (equal answer "yes") (%ide-write-clang-format path))
     (when answer (funcall then)))))

(defun %ide-write-clang-format (path)
  (with-open-file (out (format nil "~a.clang-format" (lsp-project-root path))
                       :direction :output :if-exists :error)
    (format out "BasedOnStyle: LLVM~%IndentWidth: ~a~%AccessModifierOffset: -~a~%ColumnLimit: ~a~%"
            (tab-width) (tab-width) (fill-column))))

(defun ide-format ()
  "Reformat this buffer: ruff for Python, its imports sorted too, and clang-format
for C and C++. `u' undoes it. A C++ project with no `.clang-format' is asked about
one first."
  (let ((path (buffer-file-name)))
    (if (and path (derived-mode-p 'c-mode) (null (%ide-clang-format path)))
        (%ide-ask-style-first path #'%ide-format)
        (%ide-format)))
  nil)

(defun %ide-clang-format (path)
  (%ide-find path '(".clang-format" "_clang-format")))

;;; On save. The file is written first and reformatted after, by the server's
;;; answer to a question asked once it is on disk, and then written again: a server
;;; that is slow, stuck or gone costs the reformat and never the save.
;;;
;;; ponytail: a buffer that is gone by the time the answer comes, as after `:wq',
;;; stays as you wrote it. Holding the quit back for a formatter would be the way to
;;; have it, and is the wrong way round.

(defvar *ide-formatted* nil
  "What `buffer-text-info' said once a reformat on save was in: the save of that
very text is the one that puts it on disk, and is not a reason for another.")

(defun %ide-says-p (file text)
  "Whether a line of FILE begins with TEXT."
  (ignore-errors
    (with-open-file (in file :external-format :utf-8)
      (loop for line = (read-line in nil) while line
              thereis (and (>= (length line) (length text))
                           (string= text line :end2 (length text)))))))

(defun %ide-project-formats-p (path)
  "Whether PATH's project has written down that this formatter is the one it uses."
  (if (derived-mode-p 'c-mode)
      (%ide-clang-format path)
      (or (%ide-find path '("ruff.toml" ".ruff.toml"))
          (let ((file (%ide-find path '("pyproject.toml"))))
            (and file (%ide-says-p file "[tool.ruff")
                 (not (%ide-says-p file "[tool.black]")))))))

(defun ide-format-on-save ()
  "Reformat what was just saved, where `format-on-save' says to, and save that."
  (let ((path (buffer-file-name)) (info (%query "buffer-text-info" 0 0)))
    (when (and path (or (derived-mode-p 'python-mode) (derived-mode-p 'c-mode))
               (not (equal info *ide-formatted*))
               (let ((when (format-on-save)))
                 (or (string= when "always")
                     (and (string= when "project") (%ide-project-formats-p path)))))
      (%ide-format :quiet t
                   :then (lambda ()
                           (setf *ide-formatted* (%query "buffer-text-info" 0 0))
                           (save-file)))))
  nil)

(add-hook '*after-save-functions* 'ide-format-on-save)

;;; ---------------------------------------------------------------------------
;;; Fixes and refactorings

(defun %ide-resolved (key action then)
  "Pass ACTION to THEN with its edit in it. A server may offer an action without
having worked it out, and be asked for the rest once it is chosen."
  (if (or (null action) (jget action "edit") (jget action "command")
          (null (jget (%lsp-get key :capabilities) "codeActionProvider" "resolveProvider")))
      (funcall then action)
      (rpc-request (%lsp-get key :conn) "codeAction/resolve" action
                   (lambda (result error)
                     (if error
                         (message (format nil "lsp: ~a" (jget error "message")))
                         (funcall then result))))))

(defun %ide-perform (key action)
  "Carry out one CodeAction of session KEY's server, or a bare Command."
  (let ((path (buffer-file-name)) (info (%query "buffer-text-info" 0 0)))
    (%ide-resolved
     key action
     (lambda (action)
       (let ((edit (jget action "edit")) (command (jget action "command")))
         (cond ((not (and (equal path (buffer-file-name))
                          (equal info (%query "buffer-text-info" 0 0))))
                (message "the text changed meanwhile, try again"))
               (t (when edit (%lsp-apply-workspace-edit edit))
                  (when command
                    (let ((command (if (stringp command) action command)))
                      (%ide-ask-command key (jget command "command")
                                        (jget command "arguments")))))))))))

(defun %ide-ask-command (key name arguments)
  (rpc-request (%lsp-get key :conn) "workspace/executeCommand"
               (jobj "command" name "arguments" (or arguments :empty-array))
               (lambda (result error)
                 (declare (ignore result))
                 (when error (message (format nil "lsp: ~a" (jget error "message")))))))

(defun %ide-actions-here (key start end callback)
  "Pass CALLBACK the actions session KEY's server has between two positions. On a
line with something wrong in it and point elsewhere, they are about what is wrong."
  (flet ((in-p (d first last)
           ;; Lines first and columns after, as one number each.
           (flet ((at (p) (+ (* 100000 (or (jget p "line") 0)) (or (jget p "character") 0))))
             (and (<= (at (jget d "range" "start")) (at last))
                  (>= (at (jget d "range" "end")) (at first))))))
    (let* ((raw (lsp-raw-diagnostics key))
           (here (remove-if-not (lambda (d) (in-p d start end)) raw))
           (line (jget start "line"))
           (near (and (null here) (equal start end)
                      (find line raw :key (lambda (d) (jget d "range" "start" "line")))))
           (path (buffer-file-name)))
      (when near
        (setf here (list near) start (jget near "range" "start") end (jget near "range" "end")))
      (rpc-request (%lsp-get key :conn) "textDocument/codeAction"
                   (jobj "textDocument" (jobj "uri" (lsp-path-uri path))
                         "range" (jobj "start" start "end" end)
                         "context" (jobj "diagnostics" (or here :empty-array)))
                   (lambda (result error)
                     (when (equal path (buffer-file-name))
                       (funcall callback (and (null error) result))))))))

(defun %ide-action-rank (action)
  "Mending what is wrong comes first, then reshaping, then what is done to the
whole file, and silencing a complaint last."
  (let ((title (or (jget action "title") "")) (kind (or (jget action "kind") "")))
    (cond ((or (search "Disable" title) (search "ignore" title)) 9)
          ((jget action "isPreferred") 0)
          ((search "quickfix" kind) 1)
          ((search "source" kind) 3)
          (t 2))))

(defun ide-actions ()
  "Pick from the fixes and refactorings there are here, or for the selection."
  (let* ((text (buffer-string)) (region (region))
         (start (if region (%lsp-position-in text (car region)) (%lsp-point-position)))
         (end (if region (%lsp-position-in text (cdr region)) start))
         (keys (remove-if-not (lambda (key)
                                (jget (%lsp-get key :capabilities) "codeActionProvider"))
                              (lsp-sessions-for-buffer)))
         (left (length keys)) (all nil))
    (cond
      ((or (null keys) (gethash (major-mode) *lsp-views*))
       (message "no language server for this buffer"))
      (t
       (lsp-ensure)
       (dolist (key keys)
         (let ((key key))
           (%ide-actions-here
            key start end
            (lambda (actions)
              (dolist (a actions) (push (cons key a) all))
              (when (zerop (decf left))
                (%ide-pick-action
                 (stable-sort (nreverse all) #'< :key (lambda (a) (%ide-action-rank (cdr a)))))))))))))
  nil)

(defun %ide-pick-action (actions)
  "ACTIONS is ((KEY . ACTION) ...), best first."
  (flet ((title (a) (or (jget (cdr a) "title") "")))
    (if (null actions)
        (message "no fixes or refactorings here")
        (completing-read "Do: "
                         (remove-duplicates (mapcar #'title actions) :test #'string= :from-end t)
                         (lambda (title)
                           (let ((action (find title actions :test #'equal :key #'title)))
                             (when action (%ide-perform (car action) (cdr action)))))))))

(defun ide-other-file ()
  "Go between a C++ source file and its header."
  (%ide-ask "textDocument/switchSourceHeader" nil
            (lambda (uri)
              (if uri (find-file (lsp-uri-path uri)) (message "no matching header or source"))))
  nil)

;;; ---------------------------------------------------------------------------
;;; The signature of the call being typed

(defun %ide-signature-text (help)
  "The active signature of a `SignatureHelp', its active parameter in «»."
  (let* ((signatures (jget help "signatures"))
         (sig (or (nth (or (jget help "activeSignature") 0) signatures) (first signatures)))
         (label (jget sig "label"))
         (active (or (jget sig "activeParameter") (jget help "activeParameter") 0))
         (parameter (jget (nth active (jget sig "parameters")) "label"))
         ;; After the opening bracket: `f' is the first letter of `f(f)'.
         (at (and (stringp parameter) (plusp (length parameter))
                  (search parameter label :start2 (or (position #\( label) 0)))))
    (if at
        (concatenate 'string (subseq label 0 at) "«" parameter "»"
                     (subseq label (+ at (length parameter))))
        label)))

(defun ide-signature-maybe ()
  "After a `(' or `,' typed inside a call, show what it takes."
  (when (string= (evil-state) "insert")
    ;; Past blanks, because one frame's change can be `, ' and not just `,'.
    (let* ((before (string-right-trim " " (buffer-substring (line-start) (point))))
           (last (and (plusp (length before)) (char before (1- (length before))))))
      (cond ((and (member last '(#\( #\,))
                  (derived-mode-p 'prog-mode)
                  (jget (%lsp-get (lsp-session-for-buffer) :capabilities) "signatureHelpProvider"))
             (%ide-ask "textDocument/signatureHelp" (jobj "position" (%lsp-point-position))
                       (lambda (help)
                         (let ((text (%ide-signature-text help)))
                           (when text
                             (setf *lsp-signature-shown* t)
                             (status-message (substitute #\Space #\Newline text)))))))
            ((and *lsp-signature-shown* (eql last #\)))
             (setf *lsp-signature-shown* nil)
             (status-message ""))))))

(add-hook '*after-change-functions* 'ide-signature-maybe)

;;; ---------------------------------------------------------------------------
;;; Run and check

(defun %ide-output (name directory &rest words)
  "Run WORDS in the output pane called NAME, from DIRECTORY."
  (terminal (format nil "cd:~a" directory))
  (terminal (format nil "output:~a:~{~s~^ ~}" name words)))

(defun %ide-aside (name directory &rest words)
  "`%ide-output' without going to the pane."
  (terminal (format nil "cd:~a" directory))
  (terminal (format nil "aside:~a:~{~s~^ ~}" name words)))

(defun %ide-close-pane (name)
  "Put away the pane showing NAME, `*tests*', unless you are in it."
  (let ((pane (first (find name (window-list) :key #'second :test #'equal)))
        (here (window-id)))
    (when (and pane (not (eql pane here)) (rest (window-list)))
      (select-window pane)
      (delete-window)
      (select-window here))))

(defun %ide-python (path)
  "The project's interpreter, or the one on $PATH."
  (let ((venv (%lsp-venv (lsp-project-root path))))
    (if venv (format nil "~abin/python" (%lsp-directory venv)) "python3")))

(defun %ide-compile (path)
  "The words that compile the live buffer's file, PATH, and the program they make."
  (let ((program (format nil "~a~a" (%expand-home "~/.zemacs.d/run/") (pathname-name path))))
    (values (append (if (derived-mode-p 'cpp-mode) '("c++" "-std=c++20") '("cc"))
                    (list "-g" "-Wall" "-Wextra" path "-o" program))
            program)))

(defun ide-run ()
  "Save this file and run it: Python with the project's interpreter, C and C++
compiled first. For a whole project's build use `SPC p c'."
  (let ((path (buffer-file-name)))
    (if (null path)
        (message "run: this buffer has no file")
        (let ((dir (directory-namestring path)) (name (pathname-name path)))
          (save-file)
          (cond ((derived-mode-p 'python-mode) (%ide-output name dir (%ide-python path) path))
                ((derived-mode-p 'c-mode)
                 (multiple-value-bind (words program) (%ide-compile path)
                   (ensure-directories-exist program)
                   ;; The paths are arguments and not part of the script, so no
                   ;; name a file can have is read by the shell.
                   (apply #'%ide-output name dir "/bin/sh" "-c" "\"$@\" && exec \"$0\""
                          program words)))
                (t (message "run: Python, C and C++ only"))))))
  nil)

(defun ide-check ()
  "Check every Python file of the project, open or not: lint with ruff, types with
the type checker. `] e' goes through what they find."
  (let* ((path (buffer-file-name)) (root (and path (lsp-project-root path))))
    (flet ((program (name) (if (%lsp-installed-p name root) (%lsp-program-for name root) "")))
      (cond ((null path) (message "check: this buffer has no file"))
            ((not (or (%lsp-installed-p "ruff" root) (%lsp-python-checker-p root)))
             (message "check: nothing here checks Python. M-x python-setup installs it"))
            (t
             (when (buffer-modified-p) (save-file))
             ;; `--level error' is what the editor's own level comes to: this
             ;; program's default warns of every value it cannot put a type to.
             (%ide-output "check" root "/bin/sh" "-c"
                          "bad=0
if [ -n \"$1\" ]; then \"$1\" check --output-format concise . || bad=1; fi
if [ -n \"$2\" ]; then \"$2\" --level error --pythonpath \"$3\" . || bad=1; fi
exit $bad"
                          "sh" (program "ruff")
                          (let ((own (program "basedpyright")))
                            (if (string= own "") (program "pyright") own))
                          (%ide-python path))))))
  nil)

;;; ---------------------------------------------------------------------------
;;; What has to be there first
;;;
;;; Python needs two programs and C++ needs to be told how the project is built.
;;; Neither can be guessed and both are asked for once, so opening the first file
;;; says which command does it, and the command does the whole of it.

(defun python-setup ()
  "Install what checks, completes and formats Python, with uv: basedpyright for
types, completion, imports and jumps, and ruff for lint, fixes and layout. Once for
the machine; again brings both up to date."
  (let ((uv (%lsp-program-for "uv" "/")))
    (if (or (find #\/ uv) (executable-find uv))
        (%ide-aside "python-setup" "/" "/bin/sh" "-c"
                     "\"$1\" tool install --upgrade basedpyright && \"$1\" tool install --upgrade ruff"
                     "sh" uv)
        (message "python-setup needs uv. Install it with: brew install uv")))
  nil)

(defun %ide-build-described-p (root)
  "Whether clangd will find out how the files under ROOT are compiled. Those are
the places it looks in."
  (some (lambda (name) (probe-file (concatenate 'string root name)))
        '("compile_commands.json" "build/compile_commands.json" "compile_flags.txt" ".clangd")))

(defun %ide-cmake (root)
  "Have CMake write down how ROOT is built."
  (let ((cmake (%lsp-program-for "cmake" root)))
    (if (or (find #\/ cmake) (executable-find cmake))
        (%ide-aside "cpp-setup" root cmake "-S" "." "-B" "build"
                     "-DCMAKE_EXPORT_COMPILE_COMMANDS=ON")
        (message "This needs CMake. Install it with: brew install cmake"))))

(defparameter *ide-tidy-checks*
  '("bugprone-*" "-bugprone-easily-swappable-parameters" "performance-*" "modernize-*"
    "-modernize-use-trailing-return-type" "misc-unused-*" "readability-container-size-empty"
    "readability-redundant-*" "cppcoreguidelines-init-variables")
  "The checks `cpp-setup' writes into a new `.clang-tidy': likely bugs, needless
copies, old spellings and dead code, and none of the ones about taste.")

(defun %ide-write-clang-tidy (root)
  (with-open-file (out (concatenate 'string root ".clang-tidy")
                       :direction :output :if-exists :error)
    (format out "# What clangd and clang-tidy check here.~%Checks: >~%~{  ~a~^,~%~}~%"
            *ide-tidy-checks*))
  (lsp-start-again "cpp-mode")
  (lsp-start-again "c-mode")
  (message (format nil "wrote ~a.clang-tidy" root)))

(defun cpp-setup ()
  "Offer what this C or C++ project has not got: a record of how it is built, which
is what clangd needs to find its headers, the checks to make and a style to format
in."
  (let* ((path (buffer-file-name)) (root (lsp-project-root path))
         (offers
           (append
            (and (probe-file (concatenate 'string root "CMakeLists.txt"))
                 (list (cons (if (%ide-build-described-p root)
                                 "Run cmake again, after a change to CMakeLists.txt"
                                 "Run cmake, so clangd knows the headers and flags")
                             (lambda () (%ide-cmake root)))))
            (and (null (%ide-find path '(".clang-tidy")))
                 (list (cons "Write .clang-tidy, for more checks than the few there are"
                             (lambda () (%ide-write-clang-tidy root)))))
            (and (null (%ide-clang-format path))
                 (list (cons (format nil "Write .clang-format: indent ~a, ~a columns"
                                     (tab-width) (fill-column))
                             (lambda ()
                               (%ide-write-clang-format path)
                               (message (format nil "wrote ~a.clang-format" root)))))))))
    (if (null offers)
        (message "cpp-setup: this project has all of it")
        (completing-read "Set up: " (mapcar #'car offers)
                         (lambda (answer)
                           (let ((offer (assoc answer offers :test #'equal)))
                             (when offer (funcall (cdr offer))))))))
  nil)

(defvar *ide-told* nil "Project roots whose missing build record has been mentioned.")

(defun ide-mention-build ()
  "Once for a project, say that clangd cannot know how it is built, and what to do."
  (let* ((path (buffer-file-name)) (root (and path (lsp-project-root path))))
    (when (and root (not (member root *ide-told* :test #'string=))
               (probe-file (concatenate 'string root "CMakeLists.txt"))
               (not (%ide-build-described-p root)))
      (push root *ide-told*)
      (message "clangd does not know how this project is built. M-x cpp-setup tells it"))))

(defun ide-setup-finished (name status)
  "Start the servers again once what they were missing is there."
  (let ((modes (cond ((equal name "*python-setup*") '("python-mode"))
                     ((equal name "*cpp-setup*") '("c-mode" "cpp-mode")))))
    (when modes
      (cond ((eql status 0)
             (%ide-close-pane name)
             (mapc #'lsp-start-again modes)
             (message (format nil "~a is done" (string-trim "*" name))))
            (t (message (format nil "~a did not finish; its output says why"
                                (string-trim "*" name))))))))

(add-hook '*terminal-exit-functions* 'ide-setup-finished)

;;; ---------------------------------------------------------------------------
;;; The project's own line length and indent
;;;
;;; What `Enter' splits at should be what the project's formatter splits at.

(defun %ide-find (path names)
  "The nearest file called one of NAMES in PATH's directory or above it."
  (loop for dir = (%file-directory path) then (%parent-directory dir)
        while dir
        do (dolist (name names)
             (let ((file (concatenate 'string dir name)))
               (when (probe-file file) (return-from %ide-find file))))))

(defun %ide-number (file key)
  "The number after `KEY =' or `KEY:' at the start of a line of FILE."
  (ignore-errors
    (with-open-file (in file :external-format :utf-8)
      (loop for line = (read-line in nil) while line
            do (let ((n (length key)))
                 (when (and (> (length line) n) (string= key line :end2 n)
                            (find (char line n) " =:"))
                   (return (parse-integer (string-left-trim " =:" (subseq line n))
                                          :junk-allowed t))))))))

(defvar *ide-claims* nil
  "((MODE SETTING) . VALUE) for each claim this file has put in place of the
mode's own, with the value that was there, so that a project with no opinion
gets the mode's own back.")

(defun %ide-claim (mode setting value)
  "Claim SETTING for MODE while VALUE is a number; put back what was there when
it is not."
  (let* ((key (list mode setting)) (held (assoc key *ide-claims* :test #'equal))
         (own (assoc setting (gethash mode *mode-locals*))))
    (cond ((integerp value)
           (unless held (push (cons key own) *ide-claims*))
           (unless (and own (eql (cdr own) value)) (set-mode-local mode setting value)))
          (held
           (setf *ide-claims* (remove held *ide-claims*)
                 (gethash mode *mode-locals*)
                 (append (and (cdr held) (list (cdr held)))
                         (remove setting (gethash mode *mode-locals*) :key #'car)))
           (%refresh-settings)))))

(defun ide-project-style ()
  "Take the line length and indent of the project the live buffer is in."
  (let ((mode (major-mode)) (path (buffer-file-name)))
    (when path
      (cond ((equal mode "python-mode")
             (let ((file (%ide-find path '("ruff.toml" ".ruff.toml" "pyproject.toml"))))
               (%ide-claim mode 'fill-column (and file (%ide-number file "line-length")))))
            ((derived-mode-p 'c-mode)
             (let* ((file (%ide-find path '(".clang-format" "_clang-format")))
                    (columns (and file (%ide-number file "ColumnLimit"))))
               ;; Zero is clang-format's "no limit".
               (%ide-claim mode 'fill-column (if (eql columns 0) 400 columns))
               (%ide-claim mode 'tab-width (and file (%ide-number file "IndentWidth")))))))))

(add-hook '*buffer-switch-functions* 'ide-project-style)

;;; ---------------------------------------------------------------------------
;;; The modes

(defvar *c-mode-functions* nil
  "Functions called with no arguments when a buffer enters `c-mode' or
`cpp-mode'. As `*python-mode-functions*': push here, do not declare the mode
again.")

(define-derived-mode c-mode prog-mode
  (dolist (f *c-mode-functions*) (ignore-errors (funcall f))))
(define-derived-mode cpp-mode c-mode)

(add-hook '*python-mode-functions* 'ide-project-style)
(add-hook '*c-mode-functions* 'ide-project-style)
(add-hook '*c-mode-functions* 'ide-mention-build)

(defun ide-help ()
  "How to use the Python and C++ modes."
  (help "Python and C++"))

(dolist (mode '(python-mode c-mode))
  (loop for (key command) on '("f" "ide-format" "a" "ide-actions" "r" "ide-run" "?" "ide-help")
          by #'cddr
        do (define-mode-key mode (format nil "SPC m ~a" key) command)))
(define-mode-key 'python-mode "SPC m c" "ide-check")
(define-mode-key 'c-mode "SPC m c" "project-compile")
(define-mode-key 'c-mode "SPC m s" "ide-other-file")

(when (boundp '*hidden-commands*)
  (dolist (n '("ide-signature-maybe" "ide-project-style" "ide-format-on-save"
               "ide-mention-build"))
    (pushnew n *hidden-commands* :test #'string=)))

(when (fboundp 'which-key-describe)
  (loop for (command label) on
        '("ide-format" "Reformat" "ide-actions" "Fixes and refactorings"
          "ide-run" "Run this file" "ide-check" "Check the whole project"
          "ide-other-file" "Header or source" "ide-help" "Help")
        by #'cddr
        do (which-key-describe command label)))
