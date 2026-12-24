;;;; LSP — the eglot equivalent, written in Lisp on top of `rpc.lisp'.
;;;;
;;;; Nothing in Rust knows what a language server is. This file is the whole
;;;; client: the handshake, which server serves which mode, what to do with a
;;;; reply, where a diagnostic goes. That is deliberate — it is the layer a
;;;; config wants to bend, and the image is where bending costs nothing.
;;;;
;;;; *Adding a language server is one line here and nothing anywhere else:*
;;;;
;;;;   (lsp-register-server 'go-mode "gopls")
;;;;   (lsp-register-server 'rust-mode "rust-analyzer")
;;;;   (lsp-register-server 'c-mode "clangd" "--background-index")
;;;;
;;;; What is bound to what:
;;;;
;;;;   (lsp)                      start a server for the live buffer
;;;;   (lsp-stop) (lsp-restart)
;;;;   (lsp-goto-definition)      jump to the definition under the cursor
;;;;   (lsp-diagnostics-at-point) echo the diagnostic on this line
;;;;   (lsp-list-diagnostics)     every diagnostic, in a buffer
;;;;   (lsp-status)               what is running, and which binary it is
;;;;   (lsp-diagnostics &optional path)   the data, for anything that draws it
;;;;   (lsp-complete)             ask for completions here, and pop them up
;;;;   (lsp-complete-next) (lsp-complete-previous)
;;;;   (lsp-complete-accept) (lsp-complete-abort)
;;;;
;;;; ---------------------------------------------------------------------------
;;;; What the editor tells us, and what it costs
;;;;
;;;; One signal: `after-change-hook', which the application fires whenever the
;;;; document's revision moves. It carries no *delta*, so this file keeps a
;;;; **shadow copy** of every open document — the text the server was last sent —
;;;; and `textDocument/didChange' names the one run that differs between the
;;;; shadow and the buffer, as a range in the shadow's own coordinates. A server
;;;; that offers only full sync still gets the whole document; that negotiation
;;;; is in `%lsp-initialized', and getting it backwards is the expensive mistake,
;;;; because a full-sync server handed a range takes the range's *text* as the
;;;; entire file and the damage surfaces much later as nonsense completions.
;;;;
;;;; The shadow is exactly what the server has *by construction*: it is written
;;;; in the same breath as the notification carrying it, and never from anywhere
;;;; else. So the one text this client can send wrongly — the buffer moving
;;;; between the two reads in `lsp-ensure' — repairs itself on the next keystroke
;;;; rather than desynchronising the session, which is the failure incremental
;;;; sync is otherwise famous for.
;;;;
;;;; ponytail: the buffer is still *read* whole every keystroke.
;;;; `after-edit-hook' carries (START OLD-END NEW-END TEXT) and would save that
;;;; read, and it is deliberately not used: the image evaluates it a turn or more
;;;; later (`docs/threading.org') and the record names no *buffer*, so a delta
;;;; produced while you were in one file arrives while you are in another and
;;;; nothing on this side can tell — `(buffer-file-name)' is as late as the hook
;;;; is. Applying it to the wrong shadow is precisely the corruption the
;;;; paragraph above exists to rule out, so the read stays. Ceiling: one
;;;; `buffer-string' per revision, which is a memcpy and a READ and is not felt
;;;; below a few hundred KB — the whole *document* no longer goes down the pipe,
;;;; which was the cost that mattered. Upgrade path: the buffer's path in the
;;;; record, one argument in `after_edit_form' in `crates/app/src/readers.rs'.
;;;;
;;;; The escaping of what does go out is the one thing that is *not* in Lisp
;;;; (`%json-quote'), because doing it a character at a time in the image on
;;;; every keystroke is exactly the case the boundary rule exists for.

(in-package :zemacs)

;;; ---------------------------------------------------------------------------
;;; After-change
;;;
;;; `*after-change-functions*' and the `after-change-hook' the application calls
;;; by name used to be declared here, because the LSP client was the only thing
;;; that wanted them. They are in `modes.lisp' now, beside `point-moved-hook'
;;; and for the reason the note there gives — five other files wanted them too,
;;; and a hook is not the property of whichever feature asked first. Nothing
;;; about this client changed: it registers with `add-hook' like everybody else.

;;; ---------------------------------------------------------------------------
;;; Paths and URIs
;;;
;;; **The one place in the image that still counts bytes**, and it has to: a
;;; percent-escape names a byte, so `é' in a path is `%C3%A9' and not `%E9'.
;;; Everything else — the buffer, a form arriving from a keybinding, a server's
;;; reply — is characters; see the model note at the top of
;;; `crates/lisp/src/shim.c'. `ext:string-to-octets' and `ext:octets-to-string'
;;; are the codec, because ECL ships one and a hand-rolled pair here would be a
;;; third copy of arithmetic the shim already does correctly.

(defun %uri-unreserved-p (code)
  "True for the bytes a `file:' URI may carry literally: ASCII letters and
digits, `-._~' and the separator itself."
  (or (<= 65 code 90) (<= 97 code 122) (<= 48 code 57)
      (member code '(45 46 95 126 47))))

(defun lsp-path-uri (path)
  "PATH as a `file:' URI, percent-encoded."
  (with-output-to-string (out)
    (write-string "file://" out)
    (loop for byte across (ext:string-to-octets (string path)
                                                :external-format :utf-8)
          do (if (%uri-unreserved-p byte)
                 (write-char (code-char byte) out)
                 (format out "%~2,'0X" byte)))))

(defun lsp-uri-path (uri)
  "The filesystem path inside a `file:' URI, or NIL for anything else — a
server is allowed to answer with a location in a jar, and jumping to one is not
something this editor can do.

The escapes are gathered as *bytes* and decoded in one go at the end, which is
the only order that works: `%C3%A9' is two escapes and one character, so
decoding each escape where it stands would answer with the Latin-1 reading of
its own encoding — the mojibake this whole boundary exists to prevent. A
character sitting in the URI unescaped, which is malformed and does happen,
contributes its own UTF-8 and so survives the round trip too."
  (when (and (stringp uri) (>= (length uri) 7) (string= "file://" uri :end2 7))
    (let* ((raw (subseq uri 7))
           (n (length raw))
           (out (make-array n :element-type '(unsigned-byte 8)
                              :adjustable t :fill-pointer 0))
           (i 0))
      (loop while (< i n)
            do (let ((ch (char raw i)))
                 (cond ((and (char= ch #\%) (<= (+ i 3) n)
                             (let ((v (ignore-errors
                                       (parse-integer raw :start (1+ i)
                                                          :end (+ i 3)
                                                          :radix 16))))
                               (when v (vector-push-extend v out) (incf i 3)))))
                       (t (loop for b across (ext:string-to-octets
                                              (string ch) :external-format :utf-8)
                                do (vector-push-extend b out))
                          (incf i)))))
      (ext:octets-to-string (coerce out '(vector (unsigned-byte 8)))
                            :external-format :utf-8))))

(defun %file-directory (path)
  "PATH's directory, trailing slash included."
  (let ((i (position #\/ path :from-end t)))
    (if i (subseq path 0 (1+ i)) "./")))

(defun %parent-directory (dir)
  "DIR's parent, or NIL at the filesystem root. DIR ends in a slash."
  (let ((i (position #\/ dir :from-end t :end (max 0 (1- (length dir))))))
    (when i (subseq dir 0 (1+ i)))))

(defparameter *lsp-root-markers*
  '(".git" "compile_commands.json" "CMakeLists.txt" "pyproject.toml"
    "setup.py" "setup.cfg" "Cargo.toml" "go.mod" "package.json")
  "Files that mean \"the project starts here\". A VCS root is first because it
is the answer that is right when a repository contains several build files.")

(defun lsp-project-root (path)
  "The directory a server should be started in for PATH.

Walks up looking for a marker and falls back to the file's own directory, which
is what a scratch file outside any project wants."
  (or (loop for dir = (%file-directory path) then (%parent-directory dir)
            while dir
            when (some (lambda (m)
                         (ignore-errors
                          (probe-file (concatenate 'string dir m))))
                       *lsp-root-markers*)
              return dir)
      (%file-directory path)))

(defvar *lsp-roots* (make-hash-table :test #'equal)
  "PATH -> its project root, remembered.

Not an optimisation for its own sake: `lsp-ensure' runs on every keystroke and
`lsp-project-root' walks the filesystem, so without this every character typed
would `probe-file' its way to the root of the disk. A project that grows a
`.git' while the editor is open keeps the root it had — `M-x lsp-restart' after
`git init' is the whole workaround.")

(defun %lsp-root-for (path)
  (or (gethash path *lsp-roots*)
      (setf (gethash path *lsp-roots*) (lsp-project-root path))))

;;; ---------------------------------------------------------------------------
;;; Which server for which mode
;;;
;;; The whole registry, and the whole reason a third language is a one-line
;;; change. DEFVAR so a reload does not drop what a config registered before
;;; this file was read; the two shipped entries below are re-registered anyway.

(defvar *lsp-servers* (make-hash-table :test #'equal)
  "Major mode name -> a plist of :PROGRAM and :ARGS. :OR is a list of the same,
to use where that program is not installed, and :SETUP the command that installs
one, for the message when none is.")

(defvar *lsp-companions* (make-hash-table :test #'equal)
  "Major mode name -> the servers that run beside its own: (SERVICE . SPEC) each,
SPEC being what `*lsp-servers*' holds.

One server per language is not how the languages are served. For Python the types,
the completions and the jumps are one program's and the lint, its fixes and the
formatter another's. Each gets a session of its own and the same text; a request
goes to whichever says it can answer it (`lsp-session-with'), and what they say
about a file is shown together.")

;;; A mode is a string to the editor and a symbol to whoever is writing the
;;; config. Spelled out here rather than borrowing `%mode-name' from
;;; `modes.lisp': this file needs nothing else from the mode system, and being
;;; loadable on its own is worth two lines.
(defun %lsp-mode-name (mode) (string-downcase (string mode)))

(defvar *lsp-failed* (make-hash-table :test #'equal)
  "Session key -> the file it would not start for: no such program, or one that
ended before the handshake did.

`lsp-ensure' is asked on every keystroke, and without this it answered by trying
again on every keystroke. A Python file on a machine with no `pylsp' cost a failed
`exec' per character typed, up to eight milliseconds of the image's time each, and
wrote the same complaint over the status line and into the message log.

The file and not just the key, so that the next one you open in the project asks
again: that is once per visit, and is how a server you have just installed is
found without being told. `lsp', `lsp-restart' and registering a server ask at
once.

A server that shook hands and died *later* is not recorded, and comes back on the
next keystroke as it always did.")

(defun lsp-register-server (mode program &rest args)
  "Use PROGRAM as the language server for MODE."
  (clrhash *lsp-failed*) ; a new answer to "which program" deserves a new try
  (setf (gethash (%lsp-mode-name mode) *lsp-servers*)
        (list :program (string program) :args args))
  (%lsp-mode-name mode))

(defun lsp-register-alternative (mode program &rest args)
  "Use PROGRAM for MODE where the servers registered for it so far are not
installed."
  (clrhash *lsp-failed*)
  (let ((spec (gethash (%lsp-mode-name mode) *lsp-servers*)))
    (setf (getf spec :or)
          (append (getf spec :or) (list (list :program (string program) :args args)))
          (gethash (%lsp-mode-name mode) *lsp-servers*) spec))
  (%lsp-mode-name mode))

(defun lsp-register-companion (mode program &rest args)
  "Run PROGRAM beside MODE's own server, on the same files. Registering the same
program again replaces it."
  (clrhash *lsp-failed*)
  (let* ((mode (%lsp-mode-name mode))
         (service (concatenate 'string mode "+" (string program))))
    (setf (gethash mode *lsp-companions*)
          (append (remove service (gethash mode *lsp-companions*)
                          :key #'car :test #'string=)
                  (list (cons service (list :program (string program) :args args)))))
    service))

(defun %lsp-services (mode)
  "What serves MODE: its own server's name, which is the mode's, and its
companions'."
  (append (and (gethash mode *lsp-servers*) (list mode))
          (mapcar #'car (gethash mode *lsp-companions*))))

;;; A buffer whose text is not one language — a notebook is Python cells between
;;; markdown and outputs — is served by another mode's server, shown a *view* of
;;; the text. The view must keep every line where it is, and every column on the
;;; lines the server cares about, because nothing after this point translates a
;;; position: diagnostics, completion, definitions and hover all count in the
;;; buffer's own lines. Blanking the lines that are not code is the whole trick.
(defvar *lsp-views* (make-hash-table :test #'equal)
  "Major mode name -> (SERVER-MODE-FN . TEXT-FN). SERVER-MODE-FN answers the
mode whose server serves the live buffer (NIL for none yet); TEXT-FN maps the
buffer's text to what that server is sent, line for line.")

(defun lsp-register-view (mode server-mode-fn text-fn)
  "Serve MODE's buffers with the server of the mode SERVER-MODE-FN names,
showing it (TEXT-FN buffer-text) — which must keep every line where it is."
  (setf (gethash (%lsp-mode-name mode) *lsp-views*) (cons server-mode-fn text-fn)))

(defun %lsp-mode ()
  "The mode whose server serves the live buffer: its own, or its view's."
  (let ((view (gethash (major-mode) *lsp-views*)))
    (if view (funcall (car view)) (major-mode))))

(defun %lsp-text ()
  (let ((view (gethash (major-mode) *lsp-views*)))
    (if view (funcall (cdr view) (buffer-string)) (buffer-string))))

;;; Two arguments, asked one after the other — the case that made a collector
;;; worth writing rather than nesting the callbacks by hand. Spelled as a call to
;;; `%interactive' behind an `fboundp' guard rather than as the `interactive'
;;; macro, because this file is loaded on its own by the LSP tests and by anyone
;;; who wants the client without the standard library; an undefined macro at the
;;; top level would take the rest of the file with it. Same escape hatch the math
;;; modes use for `*hidden-commands*'.
(when (fboundp '%interactive)
  (funcall '%interactive 'lsp-register-server
           ;; The mode names we already know a language id for. Not a closed set
           ;; — nothing is required to match, so registering for a mode that is
           ;; not in the table is still a matter of typing it.
           ;; `(LABEL SOURCE PREVIEW)', the shape the macro builds — a third slot
           ;; because a candidate prompt can preview, and neither of these does.
           (list (list "Mode: " (lambda () (mapcar #'car *lsp-language-ids*)) nil)
                 (list "Program: " :string nil))))

(defvar *lsp-language-ids*
  '(("python-mode" . "python") ("c-mode" . "c") ("cpp-mode" . "cpp")
    ("rust-mode" . "rust")
    ("javascript-mode" . "javascript") ("json-mode" . "json")
    ("toml-mode" . "toml") ("lisp-mode" . "commonlisp"))
  "Major mode name -> the `languageId' a server expects. A mode that is not
here sends its own name with `-mode' cut off, which is right often enough that
the table only holds the exceptions.")

(defun lsp-language-id (mode)
  (or (cdr (assoc mode *lsp-language-ids* :test #'string=))
      (let ((i (search "-mode" mode :from-end t)))
        (if i (subseq mode 0 i) mode))))

;;; ---------------------------------------------------------------------------
;;; Columns
;;;
;;; Two units meet in this file and only one of them is the editor's. LSP counts
;;; a column in **UTF-16 code units**; the editor counts *characters*
;;; (`(point)', `(column)'), and so does the text, everywhere, in both languages.
;;; The two agree exactly across the whole BMP — `café' is four of each — so an
;;; accent never moves a column.
;;;
;;; What moves one is a character **outside** the BMP: an emoji is one character
;;; and a *surrogate pair*, so a string literal with three of them in it put
;;; every position later on that line three columns to the left, and a jump asked
;;; about the wrong symbol or about none.
;;;
;;; There was a third unit until recently — buffer text arrived as UTF-8 bytes,
;;; one Lisp character per byte — and it is worth knowing it is gone, because
;;; half the arithmetic below existed only to undo it: `%lsp-char-start' snapped
;;; a `mismatch' back off the middle of an `é', and every scan here stepped over
;;; continuation bytes. The shim decodes now (`crates/lisp/src/shim.c'), the
;;; editor's offsets and Lisp's indices are the same integers, and what is left
;;; is the one conversion LSP actually asks for.
;;;
;;; Both directions are needed and both are here. Outgoing is a character column
;;; on the line point is on; incoming is a code-unit column on a line of a file
;;; that is very often *not* the buffer on screen, which is what the shadow copy
;;; below is measured against — the same string the server is talking about.
;;;
;;; In Lisp and not as a reader in `query.rs', which was the upgrade path written
;;; down for this and turns out to be the wrong half: a `didChange' range is a
;;; position in the document the server *has*, not the one the editor has, and
;;; core cannot see that string. A reader would have covered point and left the
;;; ranges needing this code anyway, and one conversion written twice is how the
;;; highlight ends up disagreeing with the jump.

(defun %lsp-utf16-length (text &key (start 0) (end (length text)))
  "How many UTF-16 code units TEXT[START:END) is.

Not simply `(- end start)' because of the astral plane: a character at #x10000
or above — an emoji — is spelled by UTF-16 as a *surrogate pair* and counts
twice. Everything else counts once."
  (loop for i from start below end
        sum (if (>= (char-code (char text i)) #x10000) 2 1)))

(defun %lsp-utf16-column (text chars)
  "The UTF-16 column CHARS characters into the line TEXT."
  (%lsp-utf16-length text :end chars))

(defun %lsp-char-column (text units)
  "The character column UNITS UTF-16 code units into the line TEXT — the
inverse of `%lsp-utf16-column'.

Stops at the end of the line rather than running past it: a server may name a
column one past the last character, and every column past *that* is the same
answer. A unit landing inside a surrogate pair rounds up to the whole character,
which is the only answer an editor with no half-characters can give."
  (let ((chars 0) (u 0) (n (length text)))
    (loop while (and (< chars n) (< u units))
          do (incf u (if (>= (char-code (char text chars)) #x10000) 2 1))
             (incf chars))
    chars))

(defun %lsp-point-position ()
  "Point as an LSP `Position'. LSP counts lines from 0 and `line-number' from 1."
  (jobj "line" (1- (line-number))
        "character" (%lsp-utf16-column (line-string) (column))))

(defun %lsp-offset-at (position)
  "The buffer offset of an LSP `Position', or NIL when it names no line here.

The inverse of `%lsp-point-position', against the *live* buffer. `line-start'
and `line-string' both count from 1 and LSP counts from 0, and the column
arrives in UTF-16 code units — see the note above — so this is the one place
both conversions happen and every caller gets a character offset like everything
else in the image.

NIL rather than a clamp for a line past the end: a range naming a line the
buffer has not got is a reply about a document that has moved on, and a caller
that silently used the last line would edit the wrong place rather than none."
  (let ((line (1+ (or (jget position "line") 0)))
        (units (or (jget position "character") 0)))
    (when (<= line (line-count))
      (+ (line-start line) (%lsp-char-column (line-string line) units)))))

(defun %lsp-position-in (text at &optional (line 0) (bol 0))
  "The LSP `Position' of the character offset AT in TEXT, a whole document.

**One walk of TEXT and not two.** This used to `count' the newlines before AT and
then find the line's start with `position ... :from-end t', which reads as a
count and a look backwards and is not one: ECL's `:from-end' on a string scans
*forward* from the beginning and remembers the last hit, so the pair walked
everything before AT twice. Measured at 287 KB, the two calls a change costs were
6.8 ms of its 12.6. Stepping `position' line by line answers both questions from
the one walk — the last newline it finds is where the line starts, and how many
it found is the line — and there is no `char' loop in it, which at this size is
the slowest thing available (15 ms) and not the fastest.

LINE and BOL are a previous answer handed back, and the second and third values
are what to hand back: the line, and the offset that line starts at. A caller
placing two positions in the same document has already walked as far as the
first, and `%lsp-content-change' is exactly that caller — its second position is
usually one character past its first. Threading turns that second walk into a
step. Both default to the top, which is the plain walk from 0.

Starting at BOL rather than at the offset it came from is deliberate and free:
there is no newline between a line's start and any offset on it, so the count is
the same and the answer is a line start either way."
  (loop for nl = (position #\Newline text :start bol :end at)
        while nl do (setf bol (1+ nl) line (1+ line)))
  (values (jobj "line" line
                "character" (%lsp-utf16-length text :start bol :end at))
          line bol))

;;; ---------------------------------------------------------------------------
;;; Sessions
;;;
;;; One per (mode, project root) pair, which is eglot's rule and the right one:
;;; two Python projects open at once want two `pylsp's, and two files in the
;;; same project want one.

(defvar *lsp-sessions* (make-hash-table :test #'equal)
  "KEY -> a plist: :conn :service :mode :root :state :queue :opened :versions :sync.
:service is the mode's name, or MODE+PROGRAM for a companion.
:state is :STARTING until `initialized' has gone out, then :READY. :sync is what
the server said about `didChange' and is NIL — meaning full text, the safe half
— until it has said it.")

(defvar *lsp-conn-keys* (make-hash-table)
  "CONN -> KEY, so an incoming message can find its session.")

(defvar *lsp-shadow* (make-hash-table :test #'equal)
  "PATH -> the document the server has, character for character.

Written only where a notification carrying that text is sent, which is what makes
it true rather than hopeful: not a cache of the buffer, a record of what went
down the pipe. It is what a `didChange' range is measured against and what an
incoming diagnostic's column is measured against — see \"Document
synchronisation\" for both. Keyed by path and not per session because
`lsp-ensure' brings every server of the live buffer up to the same text at once;
it lives up here because `%lsp-forget' drops it along with the rest of a
session's state, after which the others are sent the whole text once.")

(defun %lsp-key (service root) (concatenate 'string service " " root))
(defun %lsp-get (key prop) (getf (gethash key *lsp-sessions*) prop))
(defun %lsp-set (key prop value) (setf (getf (gethash key *lsp-sessions*) prop) value))

(defun lsp-session-for-buffer ()
  "The session KEY serving the live buffer, or NIL. Does not start one."
  (let ((path (buffer-file-name))
        (mode (%lsp-mode)))
    (when (and path (gethash mode *lsp-servers*))
      (let ((key (%lsp-key mode (%lsp-root-for path))))
        (when (gethash key *lsp-sessions*) key)))))

(defun lsp-sessions-for-buffer ()
  "The session KEYs serving the live buffer, its own server's first."
  (let ((path (buffer-file-name)) (mode (%lsp-mode)))
    (when path
      (let ((root (%lsp-root-for path)))
        (loop for service in (%lsp-services mode)
              for key = (%lsp-key service root)
              when (gethash key *lsp-sessions*) collect key)))))

(defun lsp-session-with (provider &key companion)
  "The first session of the live buffer whose server has PROVIDER among its
capabilities, as `\"hoverProvider\"'. The companions are asked first with
:COMPANION, for what a program made for it does better than the language's own."
  (let ((keys (lsp-sessions-for-buffer)))
    (find-if (lambda (key) (jget (%lsp-get key :capabilities) provider))
             (if companion (append (rest keys) (list (first keys))) keys))))

;;; The client's half of the handshake. Deliberately small: everything declared
;;; here is something this editor can actually do, and a capability you claim
;;; and do not honour is a server sending you work you throw away.
;;;
;;; No `positionEncoding' either, and that is now a claim rather than a gap: the
;;; protocol's default is UTF-16 and every column crossing this file is
;;; converted to it — see "Columns", below. The only other spelling every server
;;; offers is `utf-8', which in LSP means *bytes*, so negotiating would trade one
;;; conversion for another and buy nothing.
(defun %lsp-capabilities ()
  (jobj "general" (jobj "markdown" (jobj "parser" "none"))
        "textDocument"
        (jobj "synchronization" (jobj "didSave" t "willSave" :false)
              "definition" (jobj "linkSupport" t)
              ;; `resolveSupport' is an *object* in the protocol, and a strict
              ;; server refuses the whole handshake over a `false' there rather
              ;; than the one capability; rust-analyzer does. What it names is
              ;; what may come late: the documentation of the candidate that is
              ;; highlighted, and the import that goes with the one accepted.
              ;;
              ;; `documentationFormat' is the one claim that is now a *request*:
              ;; there is a panel beside the popup to put a docstring in, so ask
              ;; for one. Plaintext first, because that is the order of
              ;; preference and nothing here renders markdown — a server with
              ;; only markdown sends it anyway and we show the source, which for
              ;; a signature and a paragraph is very nearly the same text.
              "completion"
              (jobj "completionItem"
                    (jobj "snippetSupport" :false
                          "insertReplaceSupport" :false
                          "labelDetailsSupport" t
                          "resolveSupport"
                          (jobj "properties" (jarr "documentation" "detail"
                                                   "additionalTextEdits"))
                          "documentationFormat" (jarr "plaintext" "markdown"))
                    "contextSupport" t)
              "signatureHelp" (jobj "signatureInformation"
                                    (jobj "activeParameterSupport" t))
              "formatting" (jobj "dynamicRegistration" :false)
              "documentHighlight" (jobj "dynamicRegistration" :false)
              "inlayHint" (jobj "dynamicRegistration" :false)
              "callHierarchy" (jobj "dynamicRegistration" :false)
              "documentSymbol" (jobj "hierarchicalDocumentSymbolSupport" t)
              ;; Literals, or a server sends commands only and every fix costs
              ;; a round trip through `workspace/applyEdit'.
              "codeAction"
              (jobj "codeActionLiteralSupport"
                    (jobj "codeActionKind"
                          (jobj "valueSet" (jarr "quickfix" "refactor" "source")))
                    "dataSupport" t
                    "resolveSupport" (jobj "properties" (jarr "edit")))
              ;; `dataSupport': a diagnostic's `data' is the fix it carries, and
              ;; `lsp-raw-diagnostics' hands it back.
              ;; `tagSupport' 1 is code that is not used, which is drawn faint.
              "publishDiagnostics" (jobj "relatedInformation" :false
                                         "tagSupport" (jobj "valueSet" (jarr 1))
                                         "dataSupport" t))
        "workspace" (jobj "applyEdit" t
                          "workspaceFolders" :false
                          "configuration" t)))

;;; ---------------------------------------------------------------------------
;;; The project's own tools
;;;
;;; A language server started off `$PATH' is the *editor's* server, and for
;;; Python that is nearly always the wrong one: `pylsp' resolves imports against
;;; the interpreter it is installed under, so a globally-installed one reports
;;; every dependency in your `uv' project as missing and offers completions from
;;; a site-packages nobody asked about.
;;;
;;; Two answers, and both are needed because they fix different halves.
;;;
;;;   1. *Run the project's copy when there is one.* `.venv/bin/pylsp' is the
;;;      server that already knows about the project, and running it needs no
;;;      configuration at either end. Generalised past Python on purpose: the
;;;      same rule finds `node_modules/.bin/typescript-language-server', which
;;;      is the same problem in another ecosystem.
;;;
;;;   2. *Tell a global one where the interpreter is.* `uv` installs no server
;;;      into a project by default, so the common case is a global `pylsp' and a
;;;      local `.venv'. `pylsp' reads `pylsp.plugins.jedi.environment' — a path
;;;      to the venv's `python' — and that reaches it through the settings below.

(defparameter *lsp-local-bin* '(".venv/bin" "venv/bin" ".direnv/python/bin"
                                "node_modules/.bin")
  "Directories under a project root that may hold the project's own tools, in
precedence order. A server found in one of these is used instead of the one on
`$PATH', because it is by construction the one that knows about this project.

`uv', `venv' and `virtualenv' all write `.venv/'; `poetry' can be pointed at it
with `virtualenvs.in-project'. A poetry install left in poetry's cache is not
found and is the case `*lsp-settings*' covers instead.")

(defun %lsp-venv (root)
  "The virtualenv for ROOT, as a directory, or NIL.

Looked for in the project rather than in the environment, deliberately: the
editor was started from your login shell and `$VIRTUAL_ENV' there — if it is set
at all — names whichever project you last activated, which is the wrong answer
in every window but one. A `.venv' beside the `pyproject.toml' is a fact about
the project and is right in all of them."
  (dolist (dir '(".venv" "venv"))
    (let ((python (merge-pathnames (format nil "~a/bin/python" dir)
                                   (%lsp-directory root))))
      (when (probe-file python)
        (return (namestring (merge-pathnames (format nil "~a/" dir)
                                             (%lsp-directory root))))))))

(defun %lsp-directory (path)
  "PATH as a directory pathname, whether or not it was spelled with a slash."
  (let ((s (namestring path)))
    (pathname (if (and (plusp (length s)) (char= (char s (1- (length s))) #\/))
                  s
                  (concatenate 'string s "/")))))

(defun %lsp-program-for (program root)
  "PROGRAM as it should be run for ROOT: the project's copy when there is one.

An absolute path when it is found and the bare name otherwise, which is what
leaves a machine with no virtualenv behaving exactly as it did.

And after $PATH, `~/.local/bin': it is where `uv tool install' and pipx put a
program, and is on the $PATH of a shell only once somebody has put it there."
  (flet ((there (dir)
           (let ((candidate (merge-pathnames (format nil "~a/~a" dir program)
                                             (%lsp-directory root))))
             (and (probe-file candidate) (namestring candidate)))))
    (or (some #'there *lsp-local-bin*)
        (and (fboundp 'executable-find) (not (executable-find program))
             (there (format nil "~a.local/bin" (namestring (user-homedir-pathname)))))
        program)))

(defun %lsp-installed-p (program root)
  "Whether PROGRAM can be run for ROOT, without running it."
  (let ((found (%lsp-program-for program root)))
    (or (find #\/ found) (not (fboundp 'executable-find)) (executable-find found))))

(defun %lsp-spec (service root)
  "The spec to start SERVICE at ROOT with: the first of its programs that is
installed, or the first of them for its failure to be the one reported."
  (let* ((plus (position #\+ service))
         (spec (if plus
                   (cdr (assoc service (gethash (subseq service 0 plus) *lsp-companions*)
                               :test #'string=))
                   (gethash service *lsp-servers*))))
    (or (find-if (lambda (s) (%lsp-installed-p (getf s :program) root))
                 (cons spec (getf spec :or)))
        spec)))

(defparameter *lsp-options* (make-hash-table :test #'equal)
  "Program -> a function of ROOT and MODE answering its `initializationOptions',
for the servers that read their settings there and nowhere else.")

(defparameter *lsp-settings* (make-hash-table :test #'equal)
  "SERVICE, a mode's name for its own server, -> a function of ROOT answering this server's settings, as a JSON object
keyed by the *section* a server asks for: `(jobj \"pylsp\" (jobj ...))'.

Sent as `workspace/didChangeConfiguration' once the handshake is done, and used
to answer `workspace/configuration' when a server asks instead. Both, because
servers differ about which they read and neither costs anything.

  (setf (gethash \"go-mode\" *lsp-settings*)
        (lambda (root) (declare (ignore root)) (jobj \"gopls\" (jobj \"usePlaceholders\" t))))")

(defun %lsp-settings-for (key)
  "The settings object for a session, or NIL when its mode declares none."
  (let ((f (gethash (%lsp-get key :service) *lsp-settings*)))
    (and f (ignore-errors (funcall f (%lsp-get key :root))))))

(defun %lsp-start (service root)
  "Spawn the server SERVICE names at ROOT and begin the handshake. Answers the
session KEY, or NIL if the program could not be started."
  (let* ((spec (%lsp-spec service root))
         (key (%lsp-key service root))
         (mode (subseq service 0 (position #\+ service)))
         ;; The project's own copy when there is one — see `%lsp-program-for'.
         ;; Resolved per *root* rather than once at registration, because the
         ;; whole point is that two projects want two different binaries.
         (program (and spec (%lsp-program-for (getf spec :program) root)))
         (options (and spec (gethash (getf spec :program) *lsp-options*)))
         (missing (and spec (or (getf spec :setup) (find #\+ service))
                       (not (%lsp-installed-p (getf spec :program) root))))
         (conn (cond (missing
                      ;; What to do about it, in place of `rpc-start''s "no such
                      ;; file". A companion is an extra, and is missed in silence.
                      (when (getf spec :setup)
                        (message (format nil "No language server for ~a here. M-x ~a installs one"
                                         (lsp-language-id mode) (getf spec :setup))))
                      nil)
                     (spec
                      (rpc-start program
                                 :args (getf spec :args)
                                 :cwd root
                                 ;; The bare name in the report: an absolute path
                                 ;; to a `.venv' is forty characters of noise in a
                                 ;; status line that has to fit a message beside it.
                                 :name (getf spec :program)
                                 :on-notify #'%lsp-notification
                                 :on-request #'%lsp-request
                                 :on-exit #'%lsp-exit)))))
    (when conn
      (setf (gethash key *lsp-sessions*)
            ;; `:program' is the *resolved* one — `.venv/bin/pylsp' where the
            ;; project has its own copy — and is kept because it is the answer
            ;; `lsp-status' exists to give. The bare name in `:name' above goes
            ;; to the status line; this is the one that says which binary.
            (list :conn conn :service service :mode mode :root root :state :starting
                  :program program :name (getf spec :program)
                  :queue nil :opened nil :versions nil))
      (setf (gethash conn *lsp-conn-keys*) key)
      (rpc-request conn "initialize"
                   (append
                    (jobj "processId" nil
                          "clientInfo" (jobj "name" "zemacs")
                          "rootUri" (lsp-path-uri root)
                          "rootPath" root
                          "workspaceFolders" nil
                          "capabilities" (%lsp-capabilities))
                    (and options
                         (jobj "initializationOptions"
                               (ignore-errors (funcall options root mode)))))
                   (lambda (result error)
                     (%lsp-initialized key result error)))
      key)))

(defun %lsp-initialized (key result error)
  "The reply to `initialize'. Nothing may be sent to a server before
`initialized' goes out, which is why everything until now was queued.

RESULT is read here for two things — whether the server completes at all, and
what shape of `didChange' it will accept. The whole of what it advertises is kept
as `:capabilities', for a request that goes out unasked (`ide.lisp''s signature
help) and must not go to a server without it."
  (let ((conn (%lsp-get key :conn)))
    (cond
      (error
       (message (format nil "lsp: initialize failed: ~a" (jget error "message")))
       ;; The child is still running — a server that refuses the handshake does
       ;; not exit on its own, and leaving it would leak a process per attempt.
       (rpc-stop conn)
       (%lsp-note-failure key)
       (%lsp-forget key))
      (t
       (rpc-notify conn "initialized" :empty-object)
       ;; What this project's server should know about this project — the venv,
       ;; mostly. Sent unconditionally rather than waiting to be asked, because
       ;; `pylsp' reads this notification and only *some* servers ask with
       ;; `workspace/configuration'; the ones that ask get the same answer from
       ;; `%lsp-request'. Straight after `initialized', which is the first
       ;; moment anything may be sent at all.
       (let ((settings (%lsp-settings-for key)))
         (when settings
           (rpc-notify conn "workspace/didChangeConfiguration"
                       (jobj "settings" settings))))
       ;; `completionProvider' is an *object* when the server completes and
       ;; absent when it does not, so its presence is the whole test. Recorded
       ;; rather than asked per keystroke, and honoured rather than ignored:
       ;; a server with no provider answers `textDocument/completion' with
       ;; MethodNotFound, and a popup that produced an error message on every
       ;; word typed would be worse than one that never appears.
       (%lsp-set key :completion (and (jget result "capabilities" "completionProvider") t))
       (%lsp-set key :capabilities (jget result "capabilities"))
       (loop for (name field) in '((:resolves "resolveProvider"))
             do (%lsp-set key name (and (jget result "capabilities" "completionProvider" field) t)))
       ;; Asked on cursor movements, so a word each and not a walk of the lot.
       (loop for (name provider) in '((:uses "documentHighlightProvider")
                                      (:hints "inlayHintProvider")
                                      (:callers "callHierarchyProvider"))
             do (%lsp-set key name (and (jget result "capabilities" provider) t)))
       ;; `textDocumentSync' is either the number itself or an object with a
       ;; `change' in it, and both spellings are shipped — `jget' on an integer
       ;; answers NIL, so asking for the field is safe either way. 2 is
       ;; Incremental and is the *only* value that may be sent a range; 1, 0 and
       ;; a server that says nothing all get the whole document, which is what
       ;; every server got until now. Erring towards full is the whole reason
       ;; this is a test for one value rather than for the absence of another: a
       ;; full-sync server handed a range is a corruption that shows up much
       ;; later, where a range-capable server handed full text is merely slow.
       (%lsp-set key :sync
                 (let ((sync (jget result "capabilities" "textDocumentSync")))
                   (if (eql 2 (if (integerp sync) sync (jget sync "change")))
                       :incremental
                       :full)))
       ;; `serverInfo' is optional and most servers send it. Kept for the
       ;; listing and nothing else: knowing you are talking to pylsp 1.12
       ;; rather than 1.9 is half of every "that used to work" report.
       (%lsp-set key :server-info
                 (let ((info (jget result "serverInfo")))
                   (when info
                     (format nil "~a~@[ ~a~]"
                             (jget info "name") (jget info "version")))))
       (%lsp-set key :state :ready)
       (remhash key *lsp-failed*)
       ;; In order: the didOpen that started all this has to precede the
       ;; didChanges that piled up behind it.
       (dolist (thunk (reverse (%lsp-get key :queue))) (ignore-errors (funcall thunk)))
       (%lsp-set key :queue nil)
       (message (format nil "lsp: ~a ready in ~a"
                        (%lsp-get key :service) (%lsp-get key :root)))))))

(defun %lsp-send (key method params)
  "Send a notification, or park it until the handshake finishes.

PARAMS is built *now* even when the send is deferred: it carries the buffer text
as it is at this moment, and a thunk that read it later would send whatever the
buffer had become."
  (let ((conn (%lsp-get key :conn)))
    (if (eq (%lsp-get key :state) :ready)
        (rpc-notify conn method params)
        (%lsp-set key :queue
                  (cons (lambda () (rpc-notify conn method params))
                        (%lsp-get key :queue))))))

(defun %lsp-note-failure (key)
  "Remember that KEY's server never finished the handshake; see `*lsp-failed*'."
  (unless (eq (%lsp-get key :state) :ready)
    (setf (gethash key *lsp-failed*) (first (%lsp-get key :opened)))))

(defun %lsp-forget (key)
  "Drop the session without talking to the child — for a server that has already
died or never came up.

**Its diagnostics go with it**, and that is the whole of `lsp-stop' actually
stopping. A server's findings live in `*lsp-diagnostics*' and are drawn from
there, so hanging up the process left every error it had ever published on
screen: `SPC l q' in a Python buffer took `pylsp' down and the ruff plugin's
complaints stayed in the gutter, which reads as a server that would not quit.
Nothing was still running — the marks were a photograph.

Here rather than in `lsp-stop' because this is the funnel: a server that dies on
its own comes through the same door, and a crashed `clangd' leaving its last
opinion pinned to your file is the same bug arrived at without anyone pressing a
key.

The clearing is `%lsp-drop-diagnostics', which lives with the table it empties
rather than here — a *forward* call, which is ordinary in Common Lisp where a
forward reference to a variable would not be: this file is loaded as source, so
the function is resolved when it is called and everything below has been read by
then."
  (let ((conn (%lsp-get key :conn)))
    (when conn (remhash conn *lsp-conn-keys*))
    (dolist (path (%lsp-get key :opened))
      (remhash path *lsp-shadow*))
    (%lsp-drop-diagnostics key)
    (remhash key *lsp-sessions*)))

;;; ---------------------------------------------------------------------------
;;; Document synchronisation

(defun %lsp-version (key path)
  "The next version number for PATH, remembered per session as LSP requires
them to be monotonic per document."
  (let* ((table (%lsp-get key :versions))
         (v (1+ (or (cdr (assoc path table :test #'string=)) 0))))
    (%lsp-set key :versions
              (cons (cons path v) (remove path table :key #'car :test #'string=)))
    v))

(defun %lsp-content-change (old new)
  "One `contentChanges' entry turning OLD into NEW, or NIL when they are equal.
Both are whole documents; the range is in OLD's coordinates, because those are
the ones the server has.

Common prefix and common suffix, which is what an edit in a text editor looks
like from the outside — one contiguous run replaced. Not the *minimal* edit:
retyping a word that happens to share its middle sends the whole word. It does
not have to be minimal, only true, and a scan from each end is two compiled walks
where a real diff would be interpreted Lisp on every keystroke.

Forwards that walk is `string/=' and not `mismatch', which is the same question
asked of the specialised string function rather than the generic sequence one.
The answer is the same integer by definition: the index of the first difference,
or NIL when there is none, and a string that is a *prefix* of the other answers
its own length either way. At 287 KB it costs 0.45 ms against `mismatch''s 2.82.

Backwards there is no such pair — no `string' function takes `:from-end' — so
`mismatch' stays there, and the `string=' above it is how most keystrokes never
reach it. TAIL is capped at CAP whatever the search answers, so if the last CAP
characters already match then CAP *is* the answer and there is nothing to search
for. A character typed or deleted matches there by construction, because a pure
insertion or deletion at HEAD leaves everything after it aligned, and the check
that says so stops at the first difference when it is wrong. At 287 KB a
character typed costs 2.7 ms and one *replaced* — which fails the check on its
first comparison and pays for the search — costs 5.5.

ponytail: that search is the last O(n) walk here, at ~20 ns a character against
`string/=''s 3, which is the price of a generic sequence function. Ceiling: the
5.5 ms above, on a replacement at 287 KB. Upgrade path: a `mismatch' that knows
it has a string, next to `%json-quote' in `crates/lisp/src/shim.c' — the other
thing here that is in C for exactly this reason.

Both ends used to be snapped to a character boundary by `%lsp-char-start',
because both documents were UTF-8 bytes and a prefix comparison stopped *inside*
the `é' whose accent you had just changed — a range naming half a codepoint is
one a server is entitled to do anything at all with. Both are characters now, so
a scan can only stop between two of them, and the helper is gone."
  (let ((head (string/= old new)))
    (when head
      (let* ((lo (length old))
             (ln (length new))
             ;; From the other end, capped so the suffix can never reach back
             ;; over the prefix — `aa' becoming `aaa' matches at both ends.
             (cap (- (min lo ln) head))
             (tail (if (string= old new :start1 (- lo cap) :start2 (- ln cap))
                       cap
                       (min (- lo (or (mismatch old new :from-end t) 0)) cap)))
             (old-end (- lo tail)))
        ;; OLD-END is never before HEAD — the cap above is what guarantees it —
        ;; so the second position always walks forwards from the first.
        (multiple-value-bind (start line bol) (%lsp-position-in old head)
          (jobj "range" (jobj "start" start
                              "end" (%lsp-position-in old old-end line bol))
                "text" (subseq new head (- ln (- lo old-end)))))))))

;;; Nothing in this file encodes anything, and saying so is the point of this
;;; note, because for a while the opposite was the rule. Buffer text was one Lisp
;;; character per UTF-8 byte and `dup_utf8' encoded a character string on the way
;;; out, so a document handed straight to `%json-quote' was encoded twice and
;;; then a third time by `%rpc-send'. Every server was told a non-ASCII file
;;; contained mojibake: rust-analyzer, handed `😀', reported the literal's
;;; value as `ÃÂ°ÃÂ…' and put every column after it on that line
;;; **eighteen** places out. The repair was a `utf8-text' on every string leaving
;;; this file, plus a second one inside `json-string', two halves of which
;;; neither was sufficient, and a paragraph here saying nothing may ever drop
;;; either.
;;;
;;; Both are gone. `f_query' in `crates/lisp/src/shim.c' decodes what the editor
;;; answers and `dup_utf8' encodes what goes back, once each, so the shadow, the
;;; buffer and the strings a server sends are all the same kind of string. The
;;; shadow is stored exactly as it was sent, every `subseq' below names
;;; characters, and the one unit still converted is UTF-16 — which LSP asks for
;;; and nothing else in this editor has ever counted in.
;;;
;;; `crates/lisp/tests/lsp_sync.rs' is where the wire bytes are pinned against a
;;; real emoji, and it is the test that fails if any of this is undone.

(defun %lsp-did-open (key path text)
  (%lsp-send key "textDocument/didOpen"
             (jobj "textDocument"
                   (jobj "uri" (lsp-path-uri path)
                         "languageId" (lsp-language-id (%lsp-get key :mode))
                         "version" (%lsp-version key path)
                         "text" text)))
  (%lsp-set key :opened (cons path (%lsp-get key :opened))))

(defun %lsp-did-change (key path new change)
  "Send that PATH reads NEW: CHANGE, a range, when the server accepts one, and the
whole document when it does not or when there was nothing to measure one against."
  (%lsp-send key "textDocument/didChange"
             (jobj "textDocument" (jobj "uri" (lsp-path-uri path)
                                        "version" (%lsp-version key path))
                   "contentChanges"
                   (jarr (or (and (eq (%lsp-get key :sync) :incremental) change)
                             (jobj "text" new))))))

(defun %lsp-sync (keys path)
  "Give the servers KEYS name the live buffer's text, those that have not got it.

Nothing goes out when the text is unchanged. `after-change-hook' fires when the
*revision* moves, and a buffer switch, a mode change or a minor-mode toggle moves
it without touching a character — those used to cost a whole document each. The
text is read once and compared once however many servers there are, since on a big
file that is what a keystroke costs."
  (let* ((new (%lsp-text))
         (old (gethash path *lsp-shadow*))
         (same (equal old new))
         (change (and old (not same) (%lsp-content-change old new))))
    (setf (gethash path *lsp-shadow*) new)
    (dolist (key keys)
      (cond ((not (member path (%lsp-get key :opened) :test #'string=))
             (%lsp-did-open key path new))
            ((not same) (%lsp-did-change key path new change))))))

(defvar *lsp-stopped* (make-hash-table :test #'equal)
  "Session keys you stopped *on purpose*, which `lsp-ensure' will not start again.

`lsp-ensure' is on `after-change-hook' and starts a server for any buffer that
has none, which is what makes a server appear without being asked for — and what
made `lsp-stop' last exactly until the next keystroke. Something has to remember
that you meant it.

A key and not a buffer, because a key is `(MODE ROOT)': stopping `pylsp' in one
checkout leaves the one in another running, and stopping it once covers every
Python file in that project rather than the one you happened to be in.

**Only `lsp-stop' writes here.** A server that *died* is not a server you
stopped, and the self-repair on the next keystroke that `%lsp-forget' exists for
is worth keeping — a crashed `clangd' coming back on its own is the behaviour,
not a bug. `lsp' and `lsp-restart' clear the entry, because asking for one by
name is how you say you have changed your mind.

DEFVAR and not DEFPARAMETER: a config reload re-reads this file, and forgetting
which servers you had stopped would start them all again on your next keystroke.")

(defun %lsp-serve (service root path)
  "The key of SERVICE's session at ROOT, started if it is not running; NIL if it
was stopped by hand or would not start from PATH before."
  (let ((key (%lsp-key service root)))
    (cond ((gethash key *lsp-sessions*) key)
          ;; Stopped by hand: leave it stopped. `lsp' and `lsp-restart' are the
          ;; two ways back, and both of them say so out loud.
          ;; Tried from this file and did not start: once is enough.
          ((or (gethash key *lsp-stopped*) (equal path (gethash key *lsp-failed*))) nil)
          ((%lsp-start service root) key)
          (t (setf (gethash key *lsp-failed*) path) nil))))

(defun lsp-ensure ()
  "Make sure the live buffer's servers are running and have the buffer's text.

Called from `after-change-hook', so this runs on every keystroke in a buffer
with a server, and on nothing else: a buffer with no file, a generated buffer,
and a mode with no server registered all fall out on the first test."
  (let* ((path (buffer-file-name))
         (services (and path (%lsp-services (%lsp-mode)))))
    (when (and services (not (buffer-read-only-p))
               ;; Not a file on another machine. A server started *here* for
               ;; `/ssh:host:/src/main.rs' is a local rust-analyzer indexing a
               ;; directory that does not exist, sent URIs that name nothing.
               ;; ponytail: the server wants running on the host — `%rpc-start'
               ;; on `ssh' with the argv `zemacs_tramp::command_argv' builds —
               ;; and every URI mapped between `file:///src' and `/ssh:host:/src'
               ;; both ways, which is the larger half.
               (not (and (> (length path) 5) (string= "/ssh:" path :end2 5))))
      (let* ((root (%lsp-root-for path))
             (keys (loop for service in services
                         for key = (%lsp-serve service root path)
                         when key collect key)))
        (when keys (%lsp-sync keys path)))))
  ;; NIL on purpose, here and in every command below. `eval-string' echoes the
  ;; value of the last form into the status line, so a command that fell out of
  ;; a `rpc-notify' would flash a bare `T' — or, worse, a request id — every
  ;; time you pressed the key.
  nil)

;;; A hook added later runs earlier, so the completions go on first: they are asked
;;; for after the server has been told of the letter. The other way about it answers
;;; for the text without it, which for a new word is every name in scope and never one
;;; that would have to be imported.
(add-hook '*after-change-functions* 'lsp-complete-maybe)
(add-hook '*after-change-functions* 'lsp-ensure)

(defun lsp-did-save ()
  "Tell the servers the live buffer was saved. On `*after-save-functions*', which
the editor runs once the file is on disk, whichever way it was saved."
  (let ((path (buffer-file-name)))
    (dolist (key (and path (lsp-sessions-for-buffer)))
      (%lsp-send key "textDocument/didSave"
                 (jobj "textDocument" (jobj "uri" (lsp-path-uri path))))))
  nil)

(add-hook '*after-save-functions* 'lsp-did-save)

;;; ---------------------------------------------------------------------------
;;; Diagnostics
;;;
;;; Stored as data first and shown second: what draws them attaches to
;;; `*lsp-diagnostics-functions*' below, and so may anything else.

(defvar *lsp-diagnostics* (make-hash-table :test #'equal)
  "Absolute path -> a list of (LINE COLUMN SEVERITY MESSAGE SOURCE END-LINE
END-COLUMN UNUSED CODE), from every server that has said something, down the file.
UNUSED is true of code nothing uses and CODE is the rule's name, or NIL.
LINE is 1-based, agreeing with `line-number'; COLUMN is 0-based, agreeing with
`column' — the server counts it in UTF-16 code units and it is converted on the
way in, so this promise is now kept on a line with an emoji in it as well.
SEVERITY is 1 error, 2 warning, 3 information, 4 hint.")

;;; ---------------------------------------------------------------------------
;;; THE OVERLAY SEAM.
;;;
;;; Each function here is called with one argument, the path whose diagnostics
;;; changed, after `*lsp-diagnostics*' has been updated. An overlay-based
;;; renderer hangs off this and needs nothing from this file:
;;;
;;;   (push (lambda (path)
;;;           (when (string= path (buffer-file-name))
;;;             (clear-my-overlays)
;;;             (dolist (d (lsp-diagnostics path))
;;;               (make-overlay-on-line (first d) (face-for (third d))))))
;;;         *lsp-diagnostics-functions*)
;;;
;;; "Diagnostics in the text" below is written against this variable and nothing
;;; else. The rest of the presentation is still here beside it: a summary in the
;;; echo area when the diagnostics for the buffer you are looking at change, a
;;; command that reads out the one on the current line, and a listing buffer.
(defvar *lsp-diagnostics-functions* nil
  "Called with a path when its diagnostics change. Where flymake attaches.")

(defun lsp-diagnostics (&optional (path (buffer-file-name)))
  "Every diagnostic for PATH, as a list of (LINE COLUMN SEVERITY MESSAGE SOURCE)."
  (and path (gethash path *lsp-diagnostics*)))

(defun lsp-severity-name (n)
  (case n (1 "error") (2 "warning") (3 "info") (4 "hint") (t "note")))

;;; Diagnostics arrive for whatever the server has looked at, which for a
;;; workspace-wide analyser is mostly *not* the buffer on screen — so their
;;; columns cannot be converted against `line-string'. The shadow copy is the
;;; right ruler and the only one available: it is the very document the server
;;; measured. Split once per publish rather than once per diagnostic, because a
;;; file with a hundred problems in it would otherwise walk itself a hundred
;;; times.
(defun %lsp-shadow-lines (path)
  "PATH's document as a vector of lines, or NIL when there is no shadow of it."
  (let ((text (and path (gethash path *lsp-shadow*))))
    (when text (coerce (split-string text #\Newline) 'vector))))

(defun %lsp-diagnostic-column (lines line character)
  "CHARACTER, which the server counts in UTF-16 code units, as a character column
on 0-based LINE of LINES.

Left alone when there is nothing to measure against — a diagnostic for a file
this client never opened, which is a thing servers do. An ASCII line is the same
number either way, so the untouched answer is the old behaviour rather than a
new wrong one; zeroing it would be worse than both."
  (if lines
      (%lsp-char-column (if (< line (length lines)) (aref lines line) "") character)
      character))

(defvar *lsp-said* (make-hash-table :test #'equal)
  "Path -> ((KEY ROWS . RAW) ...): what each server last said about it, as rows of
`*lsp-diagnostics*' and as it was sent. A server is asked for a fix with its own
words for what is wrong, and is confused by another's.")

(defun lsp-raw-diagnostics (key &optional (path (buffer-file-name)))
  "What the server of session KEY said about PATH, as it said it."
  (cddr (assoc key (gethash path *lsp-said*) :test #'equal)))

(defun %lsp-diagnostic-row (d lines)
  (let* ((line (or (jget d "range" "start" "line") 0))
         (last (or (jget d "range" "end" "line") line)))
    (flet ((column (line side)
             (%lsp-diagnostic-column lines line (or (jget d "range" side "character") 0))))
      (list (1+ line)
            (column line "start")
            (or (jget d "severity") 1)
            (or (jget d "message") "")
            (or (jget d "source") "")
            (1+ last)
            (if (jget d "range" "end") (column last "end") (column line "start"))
            (and (member 1 (jget d "tags")) t)
            (let ((code (jget d "code")))
              (cond ((null code) nil)
                    ((consp code) (jget code "value"))
                    (t (princ-to-string code))))))))

(defun %lsp-publish-diagnostics (params &optional key)
  "Session KEY's server says what is wrong with a file. It says so at every pause
in the typing, mostly the same again, and then nothing is drawn."
  (let* ((path (lsp-uri-path (jget params "uri")))
         (raw (jget params "diagnostics"))
         ;; Before the first `subseq': no problems is the common answer, and the
         ;; lines are only a ruler for the columns of the ones there are.
         (lines (and raw (%lsp-shadow-lines path)))
         (rows (mapcar (lambda (d) (%lsp-diagnostic-row d lines)) raw)))
    (when path
      (let ((said (assoc key (gethash path *lsp-said*) :test #'equal)))
        (if said
            (setf (cdr said) (cons rows raw))
            (push (cons key (cons rows raw)) (gethash path *lsp-said*))))
      (%lsp-merge-diagnostics path))))

(defun %lsp-said-once (all)
  "The rows of the lists in ALL without what two servers both say: a name nobody
defined is an error to the type checker and to the linter, in the same place."
  (let ((out (first all)))
    (dolist (rows (rest all) out)
      (flet ((said (r)
               (and (eql (third r) 1)
                    (find-if (lambda (o) (and (eql (third o) 1)
                                              (eql (first o) (first r))
                                              (eql (second o) (second r))))
                             out))))
        (setf out (append out (remove-if #'said rows)))))))

(defun %lsp-merge-diagnostics (path)
  "Make `*lsp-diagnostics*' what all the servers say about PATH, and tell whoever
shows them if that is news."
  (let ((was (gethash path *lsp-diagnostics*))
        ;; A copy: a sort is destructive, and these are the lists as each said them.
        (rows (stable-sort (copy-list
                            (%lsp-said-once
                             (loop for (nil said) in (reverse (gethash path *lsp-said*))
                                   collect said)))
                           (lambda (a b) (or (< (first a) (first b))
                                             (and (= (first a) (first b))
                                                  (< (second a) (second b))))))))
    (if rows
        (setf (gethash path *lsp-diagnostics*) rows)
        (remhash path *lsp-diagnostics*))
    (when (equal path (buffer-file-name)) (%lsp-echo-summary path rows))
    (when (or (not (equal rows was)) (%lsp-marks-lost-p path))
      (dolist (f *lsp-diagnostics-functions*) (ignore-errors (funcall f path))))
    nil))

(defun %lsp-drop-diagnostics (key)
  "Forget everything session KEY's server said and tell the gutter so.

The other end of `%lsp-publish-diagnostics', and announced the same way — the
marks come off through the code that put them on, rather than through a second
route that would have to be kept in step with it. Called when a session goes,
which is `%lsp-forget' and is where the reason is written down."
  (let (paths)
    (maphash (lambda (path said)
               (when (assoc key said :test #'equal) (push path paths)))
             *lsp-said*)
    (dolist (path paths)
      (let ((left (remove key (gethash path *lsp-said*) :key #'car :test #'equal)))
        (if left (setf (gethash path *lsp-said*) left) (remhash path *lsp-said*)))
      (%lsp-merge-diagnostics path)))
  nil)

(defvar *lsp-signature-shown* nil
  "True while the signature of a call being typed is on the status line
(`ide.lisp'), which half a call's worth of errors must not cover.")

(defvar *lsp-summary* nil
  "(PATH WORST . TEXT), as last echoed: WORST is `:errors', `:some' or `:none'.")

(defun %lsp-echo-summary (path rows)
  "Count the errors and warnings: always in the modeline, and in words when a file
is first looked at and when its last error goes or its first one comes, and so for
problems of any kind. More often would be a line in the log for each pause in the
typing. A count still on the status line is kept right."
  (let* ((errors (count 1 rows :key #'third)) (warnings (count 2 rows :key #'third))
         (text (if (null rows)
                   "lsp: no diagnostics"
                   (format nil "lsp: ~d error~:p, ~d warning~:p" errors warnings)))
         (now (list* path (cond ((plusp errors) :errors) (rows :some) (t :none)) text)))
    (%do "set-problems" nil errors warnings)
    (unless (or (equal now *lsp-summary*)
                (and *lsp-signature-shown* (string= (evil-state) "insert")))
      (cond ((not (and (equal path (first *lsp-summary*))
                       (eq (second now) (second *lsp-summary*))))
             (message text))
            ((equal (%query "status" 0 0) (cddr *lsp-summary*)) (status-message text))
            (t (setf (cddr now) (cddr *lsp-summary*))))
      (setf *lsp-summary* now))))

(defun %lsp-diagnostic-text (d)
  "One diagnostic as a line of prose: severity, message, and the server that said
so. The one spelling of a diagnostic there is — the echo area reads it out of
`lsp-diagnostics-at-point' and the pointer reads it off the overlay's
`help-echo', and a keyboard and a mouse asking the same question have to get the
same answer back."
  (let ((said (remove-if (lambda (s) (or (null s) (equal s "")))
                         (list (fifth d) (ninth d)))))
    (format nil "~a: ~a~@[ [~{~a~^ ~}]~]" (lsp-severity-name (third d)) (fourth d) said)))

(defun lsp-diagnostics-at-point ()
  "Echo the diagnostics on the cursor's line."
  (let* ((line (line-number))
         (here (remove-if-not (lambda (d) (eql (first d) line)) (lsp-diagnostics))))
    (if here
        (message (format nil "~{~a~^ | ~}" (mapcar #'%lsp-diagnostic-text here)))
        (message "no diagnostic on this line"))))

;;; ---------------------------------------------------------------------------
;;; Diagnostics in the text
;;;
;;; The first thing hung off the seam above. An error is one overlay, which
;;; carries all four of the places it is shown:
;;;
;;;   - a wavy line under the text it is about, which keeps its own colour: that
;;;     is still a string or a type, and has to be read to be mended;
;;;   - a mark in the gutter, whose *shape* says how bad it is as well as its
;;;     colour, for a theme that names neither face;
;;;   - its message after the end of the line, which the renderer shows on the
;;;     line the cursor is on, on all of them or on none (`inline-diagnostics')
;;;     and never on a line being typed, where every half a word is an error;
;;;   - `help-echo', for the pointer resting on the mark. The pointer is in Rust
;;;     and no motion event ever reaches the image, so the message has to be on
;;;     the overlay already.
;;;
;;; An overlay slides with the text and dies with it, so none of the four comes to
;;; describe the wrong line while the server is thinking.
;;;
;;; Information and hints get a mark and no line, because a page where everything
;;; is underlined has nothing in it that stands out. What nothing uses is drawn
;;; faint and has no mark at all.

(defparameter *lsp-diagnostic-marks*
  '((1 . "●") (2 . "▲") (3 . "›") (4 . "·"))
  "Severity -> the mark drawn in the gutter of its line.
One cell each, and no trailing space: this goes in the gutter's spare column
rather than in front of the text, so there is nothing to pad away from.
Severities are 1 error, 2 warning, 3 information, 4 hint, as `*lsp-diagnostics*'
records them. A `defparameter' because it is the whole of the taste here: change
the strings, or set it to NIL to stop drawing marks at all.")

(defparameter *lsp-diagnostic-faces*
  '((1 . "error") (2 . "warning"))
  "Severity -> the face it is shown in.
The line under the text is in it too. Severities absent from this list take the
gutter's own colour and get no line, which is what information and hint want.")

(defvar *lsp-diagnostic-overlays* (make-hash-table :test #'equal)
  "Path -> the overlay handles drawn in that path's buffer.
Per path rather than one list, because an overlay belongs to exactly one buffer
and `delete-overlay' on a handle from another one is silently nothing — a single
list would strand a mark in every file you looked at and never take it off.")

(defvar *lsp-drawn-in* nil
  "The path `%lsp-draw-diagnostics' last painted. See `%lsp-redraw-on-switch'.")

(defun %lsp-diagnostic-range (d)
  "(BEG . END) of the text D is about, on its first line and one character long at
least. NIL when there is no such place, which is an empty last line.

One line, because a complaint about a whole function is about its name. The one
character is what `expected \";\"' needs: it is reported past the end of the line,
where there is nothing to draw under."
  (let* ((line (first d))
         (bol (line-start line)) (eol (line-end line))
         (beg (min eol (+ bol (second d))))
         (end (if (eql line (sixth d)) (min eol (+ bol (seventh d))) eol)))
    (cond ((> end beg) (cons beg end))
          ((< beg eol) (cons beg (1+ beg)))
          ((> beg bol) (cons (1- beg) beg))
          ((< bol (point-max)) (cons bol (1+ bol))))))

(defun %lsp-diagnostic-overlay (d)
  "Show D in the live buffer. NIL if there is nothing there to show it on."
  (let* ((severity (third d)) (unused (eighth d))
         (face (cdr (assoc severity *lsp-diagnostic-faces*)))
         (range (%lsp-diagnostic-range d))
         (ov (and range (make-overlay (car range) (cdr range)))))
    (when ov
      (cond (unused (overlay-put ov 'face "comment"))
            (face (overlay-put ov 'underline face)))
      (unless (and unused (not face))
        (overlay-put ov 'gutter
                     (or (cdr (assoc severity *lsp-diagnostic-marks*)) "?")))
      (when (and face (not unused))
        (let ((text (fourth d)))
          (overlay-put ov 'after (subseq text 0 (position #\Newline text)))))
      ;; What the pointer resting on that mark says. The same string `SPC l e'
      ;; echoes, from the same function.
      (overlay-put ov 'help-echo (%lsp-diagnostic-text d))
      ;; Not read by the renderer — it is how these are told from anyone else's
      ;; overlays, the way `folds-in' tells folds from org's bullets.
      (overlay-put ov 'lsp-diagnostic severity))
    ov))

(defun %lsp-marks-lost-p (path)
  "True when an edit has swallowed one of PATH's marks: deleted and pasted back,
the text is what it was and the servers say what they said, without the mark."
  (and (equal path (buffer-file-name))
       (notevery #'overlay-position (gethash path *lsp-diagnostic-overlays*))))

(defun %lsp-draw-diagnostics (&optional (path (buffer-file-name)))
  "Repaint PATH's marks. Silent unless PATH is the buffer on screen.

Silent and not queued: the positions are read off the live buffer, so a file
whose diagnostics arrived while you were looking elsewhere is painted when you
look at it — which is `%lsp-redraw-on-switch', below."
  (when (and path (equal path (buffer-file-name)))
    (dolist (ov (gethash path *lsp-diagnostic-overlays*))
      (ignore-errors (delete-overlay ov)))
    (setf (gethash path *lsp-diagnostic-overlays*)
          (when *lsp-diagnostic-marks*
            ;; The worst last: of two on a line the later one's mark and message
            ;; are the ones shown.
            (loop for d in (stable-sort (copy-list (lsp-diagnostics path)) #'> :key #'third)
                  for ov = (%lsp-diagnostic-overlay d)
                  when ov collect ov)))
    (setf *lsp-drawn-in* path)
    nil))

(push '%lsp-draw-diagnostics *lsp-diagnostics-functions*)

;;; Diagnostics arrive once; the buffer they are about goes in and out of view
;;; many times. The seam alone would therefore leave a file you came *back* to
;;; wearing whatever marks it had when you left, or none at all.
;;;
;;; `after-change-hook' fires on a buffer switch as well as on an edit — the
;;; revision moves either way — so the switch is noticed here rather than
;;; needing a hook the editor does not have. The cost on the common path, which
;;; is a keystroke, is one string compare.
(defun %lsp-redraw-on-switch ()
  (let ((path (buffer-file-name)))
    (unless (equal path *lsp-drawn-in*)
      (setf *lsp-drawn-in* path)
      (when (and path (or (lsp-diagnostics path)
                          (gethash path *lsp-diagnostic-overlays*)))
        (%lsp-draw-diagnostics path))
      (let ((rows (lsp-diagnostics path)))
        (%do "set-problems" nil (count 1 rows :key #'third) (count 2 rows :key #'third))))))

(add-hook '*after-change-functions* '%lsp-redraw-on-switch)

(defun lsp-list-diagnostics ()
  "Everything the servers say is wrong, in every file they have looked at, the
errors first. `RET' goes to one and `q' puts the list away."
  (let (rows)
    (maphash (lambda (path ds) (dolist (d ds) (push (cons path d) rows)))
             *lsp-diagnostics*)
    ;; What is only faint in the text is not a problem to go through.
    (setf rows (remove-if (lambda (r) (and (ninth r) (> (fourth r) 2))) rows)
          rows (sort rows (lambda (a b)
                            (cond ((/= (fourth a) (fourth b)) (< (fourth a) (fourth b)))
                                  ((string/= (first a) (first b)) (string< (first a) (first b)))
                                  (t (< (second a) (second b)))))))
    (if (null rows)
        (message "no problems")
        (xref-show (format nil "~a problem~:p in ~a file~:p" (length rows)
                           (length (remove-duplicates (mapcar #'first rows) :test #'string=)))
                   (loop for (path . d) in rows
                         collect (format nil "~a:~a:~a" path (first d)
                                         (substitute #\Space #\Newline
                                                     (%lsp-diagnostic-text d)))))))
  nil)

;;; ---------------------------------------------------------------------------
;;; Incoming

(defun %lsp-notification (conn method params)
  (cond ((string= method "textDocument/publishDiagnostics")
         (%lsp-publish-diagnostics params (gethash conn *lsp-conn-keys*)))
        ;; The two every server sends and nobody has to act on. Silence rather
        ;; than a message: `pylsp' logs its whole startup this way.
        ((or (string= method "window/logMessage")
             (string= method "$/progress")
             (string= method "telemetry/event")))
        ((string= method "window/showMessage")
         (message (format nil "lsp: ~a" (jget params "message"))))))

(defun %lsp-request (conn id method params)
  "Answer a request the *server* made. We advertise almost nothing, so the only
ones that arrive are the ones a server sends regardless — and every one of them
has to be answered or the server waits forever."
  (cond ((string= method "window/workDoneProgress/create") (rpc-respond conn id nil))
        ((string= method "client/registerCapability") (rpc-respond conn id nil))
        ;; The second half of a code action that is a command: the server works
        ;; the edit out and asks for it to be made.
        ((string= method "workspace/applyEdit")
         (%lsp-apply-workspace-edit (jget params "edit"))
         (rpc-respond conn id (jobj "applied" t)))
        ((string= method "workspace/configuration")
         ;; One answer per requested item, in the order asked. A server names
         ;; the *section* it wants — `pylsp', `gopls' — and gets that key out of
         ;; whatever `*lsp-settings*' answered for its mode, or NIL for "no
         ;; setting, use your default", which is what every item used to get.
         ;;
         ;; The same object the `didChangeConfiguration' above sent, so a server
         ;; that reads one, the other, or both cannot be told two different
         ;; things about the same project.
         (let ((settings (%lsp-settings-for (gethash conn *lsp-conn-keys*))))
           (rpc-respond conn id
                        (mapcar (lambda (item)
                                  (let ((section (jget item "section")))
                                    ;; `python.analysis' is a field of `python'.
                                    (and settings section
                                         (apply #'jget settings (split-string section #\.)))))
                                (jget params "items")))))
        ((and (> (length method) 8)
              (string= "/refresh" method :start2 (- (length method) 8)))
         (rpc-respond conn id nil))
        (t (rpc-respond conn id nil
                        (jobj "code" -32601
                              "message" (format nil "~a is not implemented" method))))))

(defun %lsp-exit (conn report)
  (let ((key (gethash conn *lsp-conn-keys*)))
    (when key
      (%lsp-note-failure key)
      (%lsp-forget key)
      (message (format nil "lsp: ~a ~a" key report)))))

;;; ---------------------------------------------------------------------------
;;; Commands

(defun lsp ()
  "Start the language servers for the live buffer, or report why not."
  (let ((path (buffer-file-name))
        (mode (%lsp-mode)))
    (cond ((null path) (message "lsp: this buffer has no file"))
          ((null (%lsp-services mode))
           (message (format nil "lsp: no server registered for ~a" mode)))
          ((lsp-session-for-buffer) (message "lsp: already running"))
          (t
           ;; Asking for one by name is how you take a deliberate stop back —
           ;; see `*lsp-stopped*'. Cleared *before* the start, or `lsp-ensure'
           ;; would decline the very thing it was just told to do.
           ;; One that would not start is asked again for the same reason.
           (dolist (service (%lsp-services mode))
             (let ((key (%lsp-key service (%lsp-root-for path))))
               (remhash key *lsp-stopped*)
               (remhash key *lsp-failed*)))
           (lsp-ensure))))
  nil)

(defun %lsp-hang-up (key)
  "Shut session KEY's server down, politely and then not."
  (let ((conn (%lsp-get key :conn)))
    ;; The protocol's own sequence. `rpc-stop' writes what is queued
    ;; before it closes the pipe, so both of these reach the server.
    (dolist (path (%lsp-get key :opened))
      (rpc-notify conn "textDocument/didClose"
                  (jobj "textDocument" (jobj "uri" (lsp-path-uri path)))))
    (rpc-request conn "shutdown" nil (lambda (r e) (declare (ignore r e))))
    (rpc-notify conn "exit")
    (rpc-stop conn)
    (%lsp-forget key)))

(defun lsp-stop ()
  "Shut the live buffer's servers down."
  (let ((keys (lsp-sessions-for-buffer)))
    (if (null keys)
        (message "lsp: nothing running here")
        (dolist (key keys)
          (%lsp-hang-up key)
          ;; And remember that you meant it. `lsp-ensure' is on
          ;; `after-change-hook' and starts a server for any buffer without one,
          ;; so without this line stopping lasted until the next keystroke — you
          ;; would stop it, type a character, and watch it come back.
          (setf (gethash key *lsp-stopped*) t)
          (message (format nil "lsp: stopped ~a — `M-x lsp' to start it again"
                           key)))))
  nil)

(defun lsp-restart ()
  "Stop and start again — what you reach for after changing a server's config."
  (lsp-stop)
  ;; Through `lsp' rather than `lsp-ensure', so the stop `lsp-stop' just
  ;; recorded is taken back. Restarting is the one gesture that says both
  ;; things at once.
  (lsp)
  nil)

(defun lsp-start-again (mode)
  "Start every server of MODE afresh, in every project: what installs one calls
when it is done, so that the files already open are served."
  (let (keys)
    (maphash (lambda (key plist) (when (equal (getf plist :mode) mode) (push key keys)))
             *lsp-sessions*)
    (mapc #'%lsp-hang-up keys)
    (clrhash *lsp-failed*)
    (lsp-ensure))
  nil)

(defparameter *lsp-status-buffer* "*lsp*"
  "The status listing. One buffer, refilled: a second `SPC l s' is a newer
answer to the same question rather than a second window to close.")

(defun %lsp-status-where (program)
  "PROGRAM as an answer to \"which binary\".

An absolute path is already the answer — that is `%lsp-program-for' having found
the project's own copy. A bare name is the case this listing exists for: `pylsp'
says nothing about *which* pylsp, and the one on `$PATH' is very often not the
one the project wanted. Resolved when somebody looks rather than remembered at
start, because a `$PATH' lookup per session is not worth carrying around.

`executable-find' is `modes.lisp''s, which is loaded above this file by the
shipped config and by the tests — but not necessarily by someone loading the
client on its own, so it is called the way `%interactive' is."
  (cond ((null program) "?")
        ((find #\/ program) program)
        (t (let ((found (and (fboundp 'executable-find)
                             (ignore-errors (funcall 'executable-find program)))))
             (if found
                 (namestring found)
                 (format nil "~a (not found on $PATH)" program))))))

(defun %lsp-status-lines (key)
  "The block describing one running session."
  (let* ((root (%lsp-get key :root))
         (where (%lsp-status-where (%lsp-get key :program)))
         (venv (ignore-errors (%lsp-venv root)))
         (sync (%lsp-get key :sync))
         (opened (%lsp-get key :opened))
         (problems (let ((n 0))
                     (dolist (path opened n)
                       (incf n (length (gethash path *lsp-diagnostics*)))))))
    (list
     (format nil "~a — ~a" (%lsp-get key :service)
             (string-downcase (%lsp-get key :state)))
     (format nil "  ~10a ~a" "root" root)
     (format nil "  ~10a ~a" "program" where)
     ;; The line this whole command was rewritten for. Two ways a server can
     ;; know about a virtualenv and they are not the same fact: one *inside* it
     ;; resolves imports against it by construction, where a global one only
     ;; knows because `*lsp-settings*' told it — see "The project's own tools".
     ;; A project with a `.venv' and neither is the shape where every import
     ;; reads as missing, and now it says so instead of you guessing.
     (format nil "  ~10a ~a" "venv"
             (cond ((null venv) "none in this project")
                   ((search venv where)
                    (format nil "~a  (the server runs from it)" venv))
                   (t (format nil "~a  (the server was told about it)" venv))))
     (format nil "  ~10a ~a" "server" (or (%lsp-get key :server-info) "did not say"))
     (format nil "  ~10a ~a sync, completion ~a" "protocol"
             (if sync (string-downcase sync) "not negotiated yet")
             (if (%lsp-get key :completion) "yes" "no"))
     (format nil "  ~10a ~a open, ~a diagnostic~:p" "documents"
             (length opened) problems)
     "")))

(defun lsp-status ()
  "Every server that is running, where its binary came from, and what it agreed
to. Bound to `SPC l s'.

A buffer rather than the one-line message this used to echo, because the
question it is asked is nearly always \"why is this server behaving like that\"
and the answer is a *path*. A Python project with a `.venv' and a globally
installed `pylsp' reports every import in it as missing when the two do not
meet, and neither half of that fits in a status line beside a message.

An ordinary read-only buffer, for `xref-show''s reason: this is a snapshot of an
answer rather than a view of live state, and re-rendering it would mean asking
every server again.

ponytail: no `q' and no major mode, so it is left by switching buffers like any
other. A mode wants `define-derived-mode', which is a macro this file cannot use
at the top level — see the note on `lsp-register-server' — and one binding is
not yet worth the escape hatch."
  (let ((lines (list "zemacs LSP" ""))
        (keys nil))
    (maphash (lambda (key plist) (declare (ignore plist)) (push key keys))
             *lsp-sessions*)
    (if (null keys)
        (setf lines (append lines (list "No server is running." "")))
        (dolist (key (sort keys #'string<))
          (setf lines (append lines (%lsp-status-lines key)))))
    ;; What *could* run, which is the other half of "why is nothing happening in
    ;; this buffer": a mode with no entry at all reads differently from one you
    ;; stopped by hand, and both read differently from one that simply has no
    ;; file open yet.
    (let (rows)
      (maphash (lambda (mode spec) (push (cons mode spec) rows)) *lsp-servers*)
      (setf rows (loop for (mode . spec) in (sort rows #'string< :key #'car)
                       append (loop for s in (cons spec
                                                   (append (getf spec :or)
                                                           (mapcar #'cdr (gethash mode *lsp-companions*))))
                                    for label = mode then ""
                                    collect (format nil "  ~16a ~a~{ ~a~}" label
                                                    (getf s :program) (getf s :args)))))
      ;; Under each mode its alternatives and companions, in the order asked.
      (setf lines (append lines (list "Registered for" "") rows)))
    (loop for (table title) in (list (list *lsp-stopped* "Stopped by hand — `M-x lsp' takes it back")
                                     (list *lsp-failed* "Did not start — `M-x lsp' tries again"))
          do (let (rows)
               (maphash (lambda (key value)
                          (declare (ignore value))
                          (push (format nil "  ~a" key) rows))
                        table)
               (when rows
                 (setf lines (append lines (list "" title "") (sort rows #'string<))))))
    (create-buffer *lsp-status-buffer*)
    (set-buffer-read-only nil)
    (delete-region (point-min) (point-max))
    ;; One `insert' for the whole listing — the same reason `xref-show' gives.
    (insert (format nil "~{~a~%~}" lines))
    (goto-char (point-min))
    (set-buffer-read-only t))
  nil)

(defun %lsp-goto-location (loc)
  "Jump to a Location or a LocationLink. `find-file-at' is the only way to open
a file *and* land on a line — a `goto-char' after `find-file' would move the
cursor in the buffer being left."
  (let* ((uri (or (jget loc "uri") (jget loc "targetUri")))
         (range (or (jget loc "range") (jget loc "targetSelectionRange")
                    (jget loc "targetRange")))
         (path (lsp-uri-path uri))
         (line (1+ (or (jget range "start" "line") 0)))
         ;; ponytail: in UTF-16 units, and the file is not open to count them in, so
         ;; it is a little right of the name on a line with an emoji before it.
         (column (1+ (or (jget range "start" "character") 0))))
    (if path
        (find-file-at (format nil "~a:~a:~a" path line column))
        (message (format nil "lsp: cannot open ~a" uri)))))

(defun lsp-goto-definition ()
  "Jump to the definition of whatever is under the cursor."
  (let ((key (lsp-session-for-buffer))
        (path (buffer-file-name)))
    (if (null key)
        (message "lsp: no server for this buffer")
        (rpc-request
         (%lsp-get key :conn) "textDocument/definition"
         (jobj "textDocument" (jobj "uri" (lsp-path-uri path))
               "position" (%lsp-point-position))
         (lambda (result error)
           (cond (error (message (format nil "lsp: ~a" (jget error "message"))))
                 ((null result) (message "lsp: no definition found"))
                 ;; A Location has a `uri'; a list of them, or of LocationLinks,
                 ;; does not — take the first, which is what every editor does.
                 ((jget result "uri") (%lsp-goto-location result))
                 ((jget result "targetUri") (%lsp-goto-location result))
                 ((consp result) (%lsp-goto-location (first result)))
                 (t (message "lsp: no definition found")))))))
  nil)

;;; ---------------------------------------------------------------------------
;;; The rest of the jumps
;;;
;;; Four methods with one shape. `definition' answers where a thing is written;
;;; `declaration' where it was announced (a C header, an `extern'), and the two
;;; differ in exactly the languages where the distinction is the point;
;;; `typeDefinition' where the *type* of the expression under point is written,
;;; which is how you get from a `let x = foo()' to the struct without reading
;;; `foo'; `implementation' the other way down, from a trait or an interface to
;;; the things that satisfy it.
;;;
;;; Written as a table rather than four near-identical functions, and then four
;;; `defun's over it, because `M-x' finds its candidates by asking ECL for a
;;; symbol's lambda list — a closure stuffed into `fdefinition' has none to
;;; report and would never be offered. Same reason `define-derived-mode' spells
;;; its commands out.

(defun %lsp-jump (method what)
  "Ask METHOD for a place and go there. WHAT names it in the failure message."
  (let ((key (lsp-session-for-buffer))
        (path (buffer-file-name)))
    (if (null key)
        (message "lsp: no server for this buffer")
        (rpc-request
         (%lsp-get key :conn) method
         (jobj "textDocument" (jobj "uri" (lsp-path-uri path))
               "position" (%lsp-point-position))
         (lambda (result error)
           (cond (error (message (format nil "lsp: ~a" (jget error "message"))))
                 ((null result) (message (format nil "lsp: no ~a found" what)))
                 ;; A Location has a `uri'; a list of them, or of LocationLinks,
                 ;; does not — take the first, which is what every editor does.
                 ((jget result "uri") (%lsp-goto-location result))
                 ((jget result "targetUri") (%lsp-goto-location result))
                 ((consp result) (%lsp-goto-location (first result)))
                 (t (message (format nil "lsp: no ~a found" what))))))))
  nil)

(defun lsp-goto-declaration ()
  "Jump to where the thing under the cursor was *declared*."
  (%lsp-jump "textDocument/declaration" "declaration"))

(defun lsp-goto-type-definition ()
  "Jump to the definition of the *type* of the thing under the cursor."
  (%lsp-jump "textDocument/typeDefinition" "type definition"))

(defun lsp-goto-implementation ()
  "Jump to what implements the thing under the cursor."
  (%lsp-jump "textDocument/implementation" "implementation"))

;;; ---------------------------------------------------------------------------
;;; Hover
;;;
;;; The signature and the docstring of whatever is under the cursor, which is
;;; the single most-used thing an IDE does and had no way to be asked for here.
;;;
;;; A *buffer*, and the entry above this one is why the shape took a while to
;;; settle: this file used to say hover wanted "a transient paragraph near
;;; point, which is neither the one-line echo area nor a box you navigate", and
;;; went looking for a surface. It does not need one. Documentation is prose of
;;; unbounded length that you read and then dismiss, which is a *buffer* — it is
;;; what Emacs' `describe-function' has always used, it scrolls, you can yank
;;; from it, and `q' puts it away. The echo area gets the first line, because a
;;; signature is usually the whole answer and a buffer that opens for one line
;;; is a buffer that gets in the way.

(defparameter *lsp-help-buffer* "*lsp-help*")

(define-derived-mode lsp-help-mode nil
  "Documentation from a language server. `q' puts it away."
  (set-buffer-read-only t))

(define-mode-key "lsp-help-mode" "q" "lsp-help-quit")

(defun lsp-help-quit ()
  "Dismiss the documentation buffer."
  (kill-buffer *lsp-help-buffer*)
  nil)

(defun %lsp-hover-text (result)
  "The prose out of a `Hover', whatever of the three shapes it arrived in.

`contents' is a `MarkupContent', a `MarkedString' (a bare string, or an object
with `language' and `value'), or an array of those — every one of which is
shipped by something, which is why this is a function and not a `jget'."
  (let ((c (jget result "contents")))
    (labels ((one (x)
               (cond ((stringp x) x)
                     ((null x) nil)
                     ((jget x "value"))
                     (t nil))))
      (let ((parts (if (and (consp c) (not (%json-object-p c)))
                       (remove nil (mapcar #'one c))
                       (remove nil (list (one c))))))
        (when parts
          (format nil "~{~a~^~%~%~}" parts))))))

(defun lsp-hover ()
  "Show what the server knows about the thing under the cursor. Bound to `K'.

One line goes to the echo area and the whole of it to a buffer, which is not two
answers to one question: the first line of a hover is the signature and is what
you wanted nine times in ten, and the rest is a paragraph you asked for by
looking at the buffer that is now open behind it."
  (let ((key (lsp-session-for-buffer))
        (path (buffer-file-name)))
    (if (null key)
        (message "lsp: no server for this buffer")
        (rpc-request
         (%lsp-get key :conn) "textDocument/hover"
         (jobj "textDocument" (jobj "uri" (lsp-path-uri path))
               "position" (%lsp-point-position))
         (lambda (result error)
           (let ((text (and (null error) result (%lsp-hover-text result))))
             (cond
               (error (message (format nil "lsp: ~a" (jget error "message"))))
               ((or (null text) (zerop (length (string-trim '(#\Space #\Newline) text))))
                (message "lsp: nothing to say about this"))
               (t (%lsp-help-show text))))))))
  nil)

(defun %lsp-help-show (text)
  "Put TEXT in the documentation buffer, and its first line in the echo area."
  (let* ((lines (remove "" (split-string text #\Newline) :test #'string=))
         (first-line (or (first lines) "")))
    ;; The buffer is opened *before* the message, so the message is what is left
    ;; on the status line rather than being overwritten by the switch.
    (create-buffer *lsp-help-buffer*)
    (set-buffer-read-only nil)
    (delete-region (point-min) (point-max))
    (insert text)
    (goto-char (point-min))
    (lsp-help-mode)
    (message first-line))
  nil)

;;; ---------------------------------------------------------------------------
;;; Symbols — go to one in this file, or anywhere in the project
;;;
;;; `completing-read' over a list the server built, which is the shape every
;;; picker in this editor has and the reason these are eight lines each rather
;;; than a feature. The candidate carries its own destination in the text —
;;; `NAME<TAB>PATH:LINE' — and the callback splits it back out, which is the
;;; same trick `M-x' plays with its annotations and needs no table beside the
;;; list.

(defparameter *lsp-symbol-kinds*
  '((5 . "class") (6 . "method") (9 . "constructor") (11 . "interface")
    (12 . "function") (13 . "variable") (14 . "constant") (23 . "struct"))
  "`SymbolKind' -> a word, for the ones worth naming in a picker. Anything else
is shown without one rather than with a number nobody reads.")

(defun %lsp-symbol-rows (symbols path)
  "(LABEL . PATH:LINE:) for each `DocumentSymbol' or `SymbolInformation'.

Both shapes are legal and servers ship both: the first nests its children under
`children' and puts the range on `selectionRange', the second is flat and puts a
whole `location' on each entry. PATH is the fallback for the flat shape's
cousin, which may omit the uri."
  (let (rows)
    (labels ((walk (list prefix)
               (dolist (s list)
                 (let* ((name (or (jget s "name") "?"))
                        (kind (cdr (assoc (jget s "kind") *lsp-symbol-kinds*)))
                        (loc (jget s "location"))
                        (uri (and loc (jget loc "uri")))
                        (range (or (jget s "selectionRange") (jget s "range")
                                   (and loc (jget loc "range"))))
                        (line (1+ (or (jget range "start" "line") 0)))
                        (where (or (and uri (lsp-uri-path uri)) path))
                        (label (format nil "~a~a~a" prefix name
                                       (if kind (format nil "  [~a]" kind) ""))))
                   (when where
                     (push (cons label (format nil "~a:~a:" where line)) rows))
                   ;; Children keep their parent's name in front of them, which
                   ;; is what makes a method findable by typing the class.
                   (walk (jget s "children")
                         (format nil "~a~a." prefix name))))))
      (walk symbols ""))
    (nreverse rows)))

(defun %lsp-symbol-pick (rows label)
  "Offer ROWS — (LABEL . PLACE) — and jump to the one picked."
  (if (null rows)
      (message "lsp: no symbols")
      ;; The place rides on the candidate, after a tab: the picker draws the
      ;; whole row and the callback keeps the half in front of it.
      (let ((candidates (mapcar (lambda (r) (format nil "~a~c~a" (car r) #\Tab (cdr r)))
                                rows)))
        (completing-read label candidates
          (lambda (answer)
            (when answer
              (let ((tab (position #\Tab answer)))
                (when tab (find-file-at (subseq answer (1+ tab))))))))))
  nil)

(defun lsp-document-symbols ()
  "Pick a symbol in this file and go to it. Bound to `SPC l o'."
  (let ((key (lsp-session-for-buffer))
        (path (buffer-file-name)))
    (if (null key)
        (message "lsp: no server for this buffer")
        (rpc-request
         (%lsp-get key :conn) "textDocument/documentSymbol"
         (jobj "textDocument" (jobj "uri" (lsp-path-uri path)))
         (lambda (result error)
           (cond (error (message (format nil "lsp: ~a" (jget error "message"))))
                 (t (%lsp-symbol-pick (%lsp-symbol-rows result path)
                                      "Symbol: ")))))))
  nil)

(defun lsp-workspace-symbols ()
  "Search every symbol the server knows about in the project. Bound to `SPC l w'.

Asked with an empty query, which is what the protocol says means "everything"
and what every server answers with a capped list for — the narrowing then
happens in the picker, where it is instant, rather than a round trip per
keystroke."
  (let ((key (lsp-session-for-buffer)))
    (if (null key)
        (message "lsp: no server for this buffer")
        (rpc-request
         (%lsp-get key :conn) "workspace/symbol" (jobj "query" "")
         (lambda (result error)
           (cond (error (message (format nil "lsp: ~a" (jget error "message"))))
                 (t (%lsp-symbol-pick (%lsp-symbol-rows result nil)
                                      "Project symbol: ")))))))
  nil)

;;; ---------------------------------------------------------------------------
;;; Rewriting a file nobody has open
;;;
;;; Two commands in this editor do that — `lsp-rename' below and `xref-replace'
;;; in `modes/xref.lisp' — and between them they are the only writers that can go
;;; through a whole project on one keystroke. Both spelled the write
;;; `:if-exists :supersede', which truncates the file and *then* fills it: an
;;; interrupt in between leaves half a source file and nothing that remembers the
;;; other half. The two writers that most needed the protection were the two that
;;; had none of it.
;;;
;;; `crates/app/src/files.rs' has answered this for `save-file' from the start —
;;; `backup' and then `write_file': a numbered copy into `~/.zemacs.d/backup/',
;;; and a temp file beside the target renamed over it. The answer is repeated
;;; here in Lisp rather than reached for as a new primitive because ECL already
;;; has every piece of it, and because the naming has to agree with the Rust side
;;; exactly — the two write into the same directory, and a backup you cannot find
;;; by eye beside the others is a backup you do not know you have.
;;;
;;; It lives in *this* file rather than in `xref.lisp' for one reason, and it is
;;; not taste: `*runtime-modules*' loads `lsp.lisp' first, so a definition here is
;;; in hand over there and not the other way round.

(defparameter *backup-keep* 20
  "How many past versions of one file to keep. `BACKUP_KEEP' in
`crates/app/src/files.rs' says twenty and this has to say the same thing, because
both prune the same directory — two numbers would mean how much history you have
depended on which half of the editor happened to write last.")

(defun %backup-version (type)
  "The N out of a `~N~' backup extension, or NIL for anything else.

A pathname *type* rather than a whole name, because that is what ECL hands back:
`#!home!me!x.rs#.~3~' splits at the last dot, so the stem survives intact as the
name and the version arrives here on its own."
  (and (stringp type)
       (> (length type) 2)
       (char= (char type 0) #\~)
       (char= (char type (1- (length type))) #\~)
       (ignore-errors (parse-integer type :start 1 :end (1- (length type))))))

(defun %backup-file (path)
  "Copy PATH's current contents aside as the next numbered version. T, or NIL.

The naming is `backup_into''s and has to be: the whole path with `/' turned into
`!', wrapped in `#', and `.~N~' after it. Same directory, same shape, so
`~/.zemacs.d/backup/' reads as one list whichever half of the editor filled it.

The count is read off the directory each time rather than remembered, for the
same reason it is there: the numbering then survives a restart, and a directory
somebody has pruned by hand.

**This one answers.** The Rust side is deliberately silent on every failure —
the save it belongs to is about to report for itself and the file is still on
screen — and that reasoning does not survive the trip here, where a caller is
already several files into a project and will not be looking."
  (let* ((dir (zemacs-file "backup/"))
         (stem (format nil "#~a#" (substitute #\! #\/ (namestring path)))))
    (ignore-errors
      (ensure-directories-exist dir)
      (let ((versions (sort (loop for p in (directory (make-pathname :name :wild :type :wild
                                                                    :defaults dir))
                                  for n = (and (equal (pathname-name p) stem)
                                               (%backup-version (pathname-type p)))
                                  when n collect n)
                            #'<)))
        (flet ((version (n)
                 (make-pathname :name stem :type (format nil "~~~a~~" n) :defaults dir)))
          (unless (ext:copy-file path (version (1+ (or (car (last versions)) 0))))
            (return-from %backup-file nil))
          ;; Oldest first, so a file worked on for months keeps its last twenty
          ;; versions rather than the first twenty it ever had. One more exists
          ;; than this list knows about — the copy just taken — which is what
          ;; makes the count `(1- *backup-keep*)'.
          (dolist (old (butlast versions (1- *backup-keep*)))
            (ignore-errors (delete-file (version old))))
          t)))))

(defun %write-file-safely (path text)
  "Put TEXT in PATH without ever leaving PATH half-written. T, or NIL and a message.

Two promises, and they are separate things: one is that the previous contents
survive, the other that the write cannot tear. Neither is optional for a command
that rewrites a project at once.

**A file that could not be backed up is not written at all.** That is the whole
of why this answers instead of pressing on: protection that quietly degrades to
none is worse than none, because you stop checking for it.

The temp file goes *beside* the target and never in a temp directory, for
`write_file''s reason — `rename' is atomic only within one filesystem, and `/tmp'
is routinely a different one, which would silently turn this back into a copy
that can tear. `truename' first so a save through a symlink rewrites what the
link points at rather than replacing the link with a real file.

ponytail: the target's permission bits are lost — the temp file is created at the
umask's mercy, and ECL can *set* a mode (`ext:chmod') but not read one, as
`%mw-mode-string' in `modes/math-written.lisp' found out. Ceiling: an executable
script rewritten by `lsp-rename' or `xref-replace' comes back non-executable.
The upgrade path is already written — that function, which shells out to `ls -l'
— and is deliberately not taken here, because it is a subprocess per file and
these two callers are counted in files-per-project. The cheaper upgrade is the
mode `write_file' already reads on the Rust side, offered as one primitive.

ponytail: no `fsync' either, ECL exposing none, so a power cut in the instant
after the rename can still lose the write whole. Never half of it, which is the
property being bought."
  (let* ((real (or (ignore-errors (truename path)) (pathname path)))
         ;; The pid keeps two zemacs processes rewriting one project out of each
         ;; other's way, which is `write_file''s reason and the same name it uses.
         (tmp (make-pathname :name (format nil ".#~a.zemacs~a#"
                                           (file-namestring real) (ext:getpid))
                             :type nil :version nil :defaults real)))
    (cond ((and (probe-file real) (not (%backup-file path)))
           (message (format nil "no backup for ~a — not rewritten" path))
           nil)
          ((ignore-errors
             (with-open-file (o tmp :direction :output :if-exists :supersede
                                    :if-does-not-exist :create
                                    :external-format :utf-8)
               (write-string text o))
             (rename-file tmp real :if-exists :supersede)
             t))
          (t
           ;; The target has not been touched — the rename is last — so all that
           ;; is left is not to litter somebody's source directory.
           (ignore-errors (delete-file tmp))
           (message (format nil "could not write ~a" path))
           nil))))

;;; ---------------------------------------------------------------------------
;;; Rename
;;;
;;; The one command here that *writes*, and the reason it is worth the code: a
;;; rename across a project is the operation you cannot do with search and
;;; replace, because the server knows which `count' is the field and which is a
;;; local in another function.
;;;
;;; The edits are applied **to the files** rather than to buffers, which is the
;;; same decision `xref-replace' makes and for the same reason: a `WorkspaceEdit'
;;; usually names files nothing has open, and opening each one to edit it would
;;; be a buffer per file and a round trip per edit for text nobody is looking at.
;;; A buffer that *is* open goes stale and the auto-revert sweep picks it up
;;; within its own interval — the same contract every external write in this
;;; editor has.
;;;
;;; ponytail: no undo across the rename — undo is per buffer and these files have
;;; none. The way back is `~/.zemacs.d/backup/', which `%write-file-safely' above
;;; now fills for every file this touches, and it is a copy per file rather than
;;; one gesture: the ceiling is that undoing a rename over forty files is forty
;;; copies back. Upgrade path: a command that reads a whole numbered generation
;;; out of that directory at once, which nothing has wanted yet.

(defun %lsp-offset-in (text line character &optional starts)
  "The character offset of an LSP position in TEXT, a whole document. STARTS, a
vector of where its lines begin, saves counting newlines from the top.

The inverse of `%lsp-position-in', and separate from `%lsp-offset-at' because
that one asks the *live buffer* — here the document is a string that was read
from disk and may not be open at all."
  (let ((at 0) (n (length text)))
    (if starts
        (setf at (if (< line (length starts)) (aref starts line) n))
        (dotimes (i line)
          (declare (ignore i))
          (let ((nl (position #\Newline text :start at)))
            (if nl (setf at (1+ nl)) (return)))))
    (let ((eol (or (position #\Newline text :start at) n)))
      (min n (+ at (%lsp-char-column (subseq text at eol) character))))))

(defun %lsp-edited (text edits)
  "TEXT with a list of `TextEdit' made to it.

Every range is expressed against the document as it was, so this copies forwards
from the original, taking each edit where its range begins. Nothing moves under
an edit that has not been made yet, and a formatter's thousand edits cost one
pass. Two inserts at one place keep the order they were sent in, which is what
the protocol asks for."
  (let ((starts (coerce (cons 0 (loop for i = (position #\Newline text)
                                        then (position #\Newline text :start (1+ i))
                                      while i collect (1+ i)))
                        'vector))
        (at 0))
    (flet ((offset (edit side)
             (%lsp-offset-in text (or (jget edit "range" side "line") 0)
                             (or (jget edit "range" side "character") 0) starts)))
      (with-output-to-string (out)
        (dolist (r (stable-sort (mapcar (lambda (e)
                                          (list (offset e "start") (offset e "end")
                                                (or (jget e "newText") "")))
                                        edits)
                                #'< :key #'first))
          (write-string text out :start at :end (max at (first r)))
          (write-string (third r) out)
          (setf at (max at (second r))))
        (write-string text out :start at)))))

(defun %lsp-same-place (old at new)
  "Where in NEW the character at AT in OLD went, by counting letters and digits:
formatting moves those about and adds none, where it does add commas, quotes and
bullets. On anything else, the same mark after the same letter if it is there."
  (let* ((c (and (< at (length old)) (char old at)))
         (on (and c (alphanumericp c)))
         (left (+ (count-if #'alphanumericp old :end at) (if on 1 0)))
         (place (if (zerop left)
                    0
                    (loop for i from 0 below (length new)
                          do (when (and (alphanumericp (char new i)) (zerop (decf left)))
                               (return (if on i (1+ i))))
                          finally (return (length new))))))
    (if (or on (null c))
        place
        (or (position c new :start place
                            :end (position-if #'alphanumericp new :start place))
            place))))

(defun %lsp-edit-buffer (new)
  "Make the live buffer read NEW, as one undo. Only what differs is touched, so
point, the marks and the view stay on the text they were on."
  (let ((info (%query "buffer-text-info" 0 0)))
    (when info (%do "rewrite-buffer" new (first info) (second info)))))

(defun %lsp-apply-edits (path edits)
  "Apply a list of `TextEdit' to PATH. Answers how many, or NIL if unreadable.

The buffer on screen is edited as a buffer: its text is what the server measured
against, saved or not, and the change is one `u' away. Any other file is edited
on disk."
  (if (and (equal path (buffer-file-name)) (not (gethash (major-mode) *lsp-views*)))
      (progn (%lsp-edit-buffer (%lsp-edited (buffer-string) edits))
             (length edits))
      (let ((text (ignore-errors
                    (with-open-file (in path :direction :input :external-format :utf-8)
                      (let ((s (make-string (file-length in))))
                        (subseq s 0 (read-sequence s in)))))))
        (when text
          ;; Zero when the write was refused — a file that could not be backed up
          ;; is a file this did not change, which is exactly what the count means
          ;; and is why `%lsp-apply-workspace-edit' needs no branch for it. The
          ;; refusal has already said so on the status line.
          (if (and edits (not (%write-file-safely path (%lsp-edited text edits))))
              0
              (length edits))))))

(defun %lsp-apply-workspace-edit (edit)
  "Apply a `WorkspaceEdit', in either of its two shapes. Answers how many edits
were made and in how many files.

`changes' is a uri -> edits map and `documentChanges' is an array of
`TextDocumentEdit'. Servers ship both; a client that advertises neither
capability gets `changes', which is why it is tried first."
  (let ((files 0) (count 0))
    (flet ((apply-to (uri edits)
             (let* ((path (lsp-uri-path uri))
                    ;; A notebook's positions are its *buffer's* lines, and the
                    ;; file is JSON: an edit applied to the disk would land in
                    ;; the middle of it. ponytail: skipped, not applied; the
                    ;; upgrade is edits to an open buffer via `replace-region'.
                    (nb (and path (> (length path) 6)
                             (string= ".ipynb" path :start2 (- (length path) 6))))
                    (n (and path (not nb) (%lsp-apply-edits path edits))))
               (cond (nb (message (format nil "lsp: not editing notebook ~a" path)))
                     ((null n) (message (format nil "lsp: cannot write ~a" (or path uri))))
                     ((plusp n) (incf files) (incf count n))))))
      (let ((changes (jget edit "changes")))
        (if changes
            (dolist (pair changes) (apply-to (car pair) (cdr pair)))
            (dolist (d (jget edit "documentChanges"))
              (apply-to (jget d "textDocument" "uri") (jget d "edits"))))))
    (values count files)))

(defun lsp-rename ()
  "Rename the symbol under the cursor, everywhere. Bound to `SPC l n'."
  (let ((key (lsp-session-for-buffer))
        (path (buffer-file-name)))
    (if (null key)
        (message "lsp: no server for this buffer")
        ;; The position is read *now* and carried into the callback, because by
        ;; the time the answer is typed the cursor may be somewhere else — a
        ;; prompt is a continuation and the user has the keyboard while it is up.
        (let ((position (%lsp-point-position)))
          (read-string "Rename to: "
            (lambda (new)
              (when (and new (plusp (length new)))
                (rpc-request
                 (%lsp-get key :conn) "textDocument/rename"
                 (jobj "textDocument" (jobj "uri" (lsp-path-uri path))
                       "position" position
                       "newName" new)
                 (lambda (result error)
                   (cond (error (message (format nil "lsp: ~a" (jget error "message"))))
                         ((null result) (message "lsp: nothing to rename"))
                         (t (multiple-value-bind (count files) (%lsp-apply-workspace-edit result)
                              (message (format nil "renamed ~a occurrence~:p in ~a file~:p"
                                               count files)))))))))))))
  nil)

;;; ---------------------------------------------------------------------------
;;; Find references — xref
;;;
;;; The other half of go-to-definition, and the one that needed somewhere to put
;;; an answer: a definition is a place and a reference list is a *list* of them.
;;; That place is `runtime/modes/xref.lisp', which is an ordinary buffer holding
;;; `PATH:LINE:TEXT' rows — the format ripgrep prints and `find-file-at' parses,
;;; so the listing needs no table beside it and this needs no new shape to
;;; produce.
;;;
;;; The text of each line is read *from disk*, which is the one thing here worth
;;; arguing about. A `Location' carries a file and a range and no content, and a
;;; list of bare `path:120:' rows is a list you have to open one at a time to
;;; read — which is what a picker already does, and the reason to have a buffer
;;; is to read the answer without opening anything. So the files are read, once
;;; each, grouped, and only the lines that were asked for are kept.

(defun %xref-lines-of (path wanted)
  "Read PATH and answer (LINE-NUMBER . TEXT) for each 1-based line in WANTED.
NIL for a file that cannot be read, which is reported by the caller rather than
here — a reference into a generated file is a fact about the answer, not an
error in this function."
  (ignore-errors
    (with-open-file (in path :direction :input :external-format :utf-8)
      (loop for n from 1
            for text = (read-line in nil nil)
            while text
            when (member n wanted) collect (cons n text)))))

(defun %xref-rows (locations)
  "`PATH:LINE:TEXT' for each Location, files read once and in order.

Grouped by file first: a hundred references in one file is one `open' rather
than a hundred, and the sort inside a group is what makes the listing read down
the file the way the file does."
  (let ((by-file nil))
    (dolist (loc locations)
      (let* ((path (lsp-uri-path (or (jget loc "uri") (jget loc "targetUri"))))
             (range (or (jget loc "range") (jget loc "targetSelectionRange")
                        (jget loc "targetRange")))
             (line (1+ (or (jget range "start" "line") 0))))
        (when path
          (let ((cell (assoc path by-file :test #'string=)))
            (if cell
                (push line (cdr cell))
                (push (cons path (list line)) by-file))))))
    (setf by-file (nreverse by-file))
    (let (rows)
      (dolist (cell by-file (nreverse rows))
        (let* ((path (car cell))
               (wanted (sort (remove-duplicates (cdr cell)) #'<))
               (found (%xref-lines-of path wanted)))
          (dolist (n wanted)
            (let ((text (cdr (assoc n found))))
              (push (format nil "~a:~a:~a" path n
                            ;; A line the file no longer has — the server's index
                            ;; is older than the file — still names a place worth
                            ;; jumping to, so the row keeps its position and says
                            ;; what happened instead of being dropped.
                            (or text "(file has changed)"))
                    rows))))))))

(defun lsp-find-references ()
  "Every use of the symbol under the cursor, in a buffer you can walk.

Bound to `g r', beside `g d'. `includeDeclaration' is on, which is Emacs'
default and the useful one: the definition is the reference you most often want
to get back to from the list."
  (let ((key (lsp-session-for-buffer))
        (path (buffer-file-name)))
    (if (null key)
        (message "lsp: no server for this buffer")
        (rpc-request
         (%lsp-get key :conn) "textDocument/references"
         (jobj "textDocument" (jobj "uri" (lsp-path-uri path))
               "position" (%lsp-point-position)
               "context" (jobj "includeDeclaration" t))
         (lambda (result error)
           (cond
             (error (message (format nil "lsp: ~a" (jget error "message"))))
             ;; A bare `Location' rather than a list, which is not what the spec
             ;; says and is what a server or two sends anyway.
             ((jget result "uri") (%lsp-references-show (list result)))
             ((consp result) (%lsp-references-show result))
             (t (message "lsp: no references found")))))))
  nil)

(defun %lsp-references-show (locations)
  "Put LOCATIONS in the xref listing, or say there were none."
  (let ((rows (%xref-rows locations)))
    (if (null rows)
        (message "lsp: no references found")
        (xref-show (format nil "~a reference~:p" (length rows)) rows))))

;;; ---------------------------------------------------------------------------
;;; Completion at point — corfu
;;;
;;; A server has been running this whole file and there has been no way to see
;;; anything it knows while you type. This is that: `textDocument/completion',
;;; and a box of candidates hanging off the caret.
;;;
;;; **The popup is `completion-show'/`completion-row', which is which-key's
;;; mechanism one level down** — the editor draws rows the image fills in, and
;;; the editor decides when they stop being true. Not overlays, which is the
;;; answer that keeps looking right and keeps being wrong: an overlay's payload
;;; is drawn *in the flow of the line*, so ten candidates would be ten lines of
;;; document that are not in the file. Not a prompt either, and here that is the
;;; whole feature — a prompt owns the keyboard, and completion works by your
;;; going on typing into the buffer while the list narrows.
;;;
;;; ---------------------------------------------------------------------------
;;; Three clocks, none of them the keyboard's
;;;
;;; Everything hard here is timing, so it is worth being explicit about what is
;;; late and by how much.
;;;
;;; 1. *The hook is a queue turn behind the keystroke* (`docs/threading.org').
;;;    So `lsp-complete-maybe' never trusts what it was told about the edit: it
;;;    re-reads `(point)' and the text behind it and asks "what word is point in
;;;    **now**". That is also why the delta hook is not used. `after-edit-hook'
;;;    would hand us (START OLD-END NEW-END TEXT), and that describes an edit
;;;    which may already be two edits old by the time we run — whereas a read of
;;;    the buffer at hook time is current by construction. A delta is the right
;;;    signal for something reconstructing a *history* — incremental didChange is
;;;    exactly that, and cannot use it either, for the reason at the top of this
;;;    file; it is the wrong one for a question about the present.
;;;
;;; 2. *The server is a subprocess.* The reply is validated against the buffer
;;;    as it is **when it arrives** rather than as it was when we asked — same
;;;    file, anchor unmoved, still a word there — and the candidates are then
;;;    filtered against the prefix re-read at that moment. An answer for a word
;;;    you have stopped typing is dropped rather than shown.
;;;
;;; 3. *The editor retires the popup without telling us.* Point walks out of the
;;;    word, `Esc' leaves Insert, and core hides the box on the spot — the same
;;;    way it empties which-key, and for the same reason: the image cannot see a
;;;    keystroke resolve. So `lsp-complete-accept' asks `(completion-at)' for the
;;;    anchor instead of trusting the one it stored, and inserts nothing when the
;;;    answer is NIL. Otherwise `C-y' would complete a word whose popup is not on
;;;    screen.
;;;
;;; The insertion itself is one `replace-region' over [anchor, point), which is
;;; `docs/threading.org's rule about all-or-nothing sequences: a `delete-region'
;;; and an `insert' have a keystroke's width between them.
;;;
;;; ---------------------------------------------------------------------------
;;; Why a *prefix* match, and not the minibuffer's
;;;
;;; `crates/core/src/minibuffer.rs' has a good matcher — subsequence scoring,
;;; and now orderless on top of it — and this deliberately does not use it.
;;;
;;; In a minibuffer the query is a scratch string that is thrown away when you
;;; accept; here **the query is the document**. A candidate replaces the
;;; characters you typed, so a match that is not a prefix rewrites text you
;;; chose: with subsequence matching `str' offers `from_str', and accepting it
;;; deletes the `str' you meant and leaves a symbol you never asked for. The
;;; looseness that makes `buffer switch' find `switch-to-buffer' is exactly what
;;; you do not want three characters into a word.
;;;
;;; The second reason is that the server *already filtered*, against the position
;;; we gave it and with a real index behind it. A looser client-side matcher
;;; cannot narrow that list, only widen it back out.
;;;
;;; Case-insensitive, though, which is the one looseness that is a prefix: `str'
;;; finding `String' is a completion and not a substitution.

(defparameter *lsp-completion-minimum* 2
  "How many characters of a word must be typed before the popup appears.
One is too few — every identifier in the file matches a single letter, and the
box would be up permanently. `lsp-complete' ignores this: asking explicitly is a
statement that you want the list however short the word is.")

(defparameter *lsp-completion-limit* 20
  "How many candidates to show. Past this the popup is a directory rather than a
suggestion, and you are better off typing another character.")

(defvar *lsp-completion* nil
  "The live popup, or NIL. A plist:

  :AT      buffer offset the word starts at — the popup's anchor, and the start
           of the range a candidate replaces
  :PATH    the file it belongs to, so a reply for another one is dropped
  :ITEMS   every candidate the server sent, as (INSERT FILTER ROW)
  :SHOWN   the ones matching the prefix now, same shape, capped
  :INDEX   which of :SHOWN is highlighted")

;;; Word characters, and **ASCII on purpose** — but for a smaller reason than it
;;; used to be.
;;;
;;; It was a correctness argument once. Buffer text reached Lisp as UTF-8 bytes
;;; while `(point)' counted characters, so scanning back over the text to find
;;; where a word starts answered in the wrong unit — except that every byte of a
;;; multi-byte sequence is >= #x80, so a scan stopping at the first non-ASCII
;;; byte had counted bytes that were each exactly one character. The two units
;;; are one now, and the scan below would be correct over any alphabet at all.
;;;
;;; ponytail: it still stops at the first non-ASCII letter, so `naïve' filters on
;;; `ve' and a Greek variable in a Python file filters on nothing. A shorter
;;; prefix, never a wrong offset, so the worst case is a longer list. The upgrade
;;; is a real word-constituent test — `alpha-char-p' plus the connector
;;; punctuation an identifier may carry — and it is now a one-line change here
;;; rather than a change to the boundary.

(defun %lsp-word-char-p (ch)
  "True for the ASCII characters an identifier is made of."
  (let ((c (char-code ch)))
    (or (<= 65 c 90) (<= 97 c 122) (<= 48 c 57) (= c 95))))

(defun %lsp-completion-prefix ()
  "(AT . PREFIX) for the word point sits at the end of, or NIL when it does not.

AT is a character offset, as is everything else here."
  (let* ((beg (line-start))
         (p (point))
         (text (buffer-substring beg p))
         (n (length text))
         (k 0))
    (loop while (and (< k n) (%lsp-word-char-p (char text (- n k 1))))
          do (incf k))
    (when (or (plusp k) (%lsp-member-p text n))
      (cons (- p k) (subseq text (- n k))))))

(defun %lsp-member-p (text at)
  "Whether what comes at AT in TEXT belongs to what is before it: after a `.' that is
not a number's, a `->' or a `::'. There the list is what you came for, and it is
short enough to be worth having before a letter is typed."
  (flet ((before (n) (and (>= (- at n) 0) (char text (- at n)))))
    (case (before 1)
      (#\. (let ((start (loop with i = (1- at)
                             while (and (plusp i) (%lsp-word-char-p (char text (1- i)))) do (decf i)
                             finally (return i))))
             (and (< 1 at) (char/= (before 2) #\.)
                  (not (and (< start (1- at)) (digit-char-p (char text start)))))))
      (#\> (eql (before 2) #\-))
      (#\: (eql (before 2) #\:)))))

(defun %lsp-prefix-p (prefix candidate)
  "True when CANDIDATE starts with PREFIX, ignoring case."
  (let ((n (length prefix)))
    (and (<= n (length candidate))
         (string-equal prefix candidate :end2 n))))

(defun %lsp-completion-items (result)
  "The items in a `CompletionList', or a bare array of `CompletionItem'.

Both shapes are legal and servers ship both. A decoded object is an alist, so
`jget' answers NIL for the array case without being told which one it has —
`%json-object-p' is only needed to tell an empty list apart from an object that
happens to have no items."
  (cond ((null result) nil)
        ((jget result "items"))
        ((%json-object-p result) nil)
        ((listp result) result)))

;;; What a candidate *is*, in the vocabulary the editor already has.
;;;
;;; LSP's `CompletionItemKind' is twenty-five numbers and the editor's face list
;;; is ten names, so this is a lossy map on purpose: the popup draws a badge in
;;; the theme's colour for that face, which means a function in the list is the
;;; same hue as a function call in the buffer behind it. Sending a *colour* or a
;;; *glyph* from here would put the taste in the client and take it away from
;;; the theme, which is the trade `*lsp-diagnostic-marks'" already refused for
;;; the gutter and refuses again here.
(defparameter *lsp-completion-kinds*
  '((2 . "function") (3 . "function") (4 . "function")   ; method, function, ctor
    (5 . "variable") (6 . "variable") (10 . "variable")  ; field, variable, property
    (7 . "type") (8 . "type") (13 . "type") (22 . "type") (25 . "type")
    (9 . "type") (17 . "string") (19 . "string")         ; module, file, folder
    (14 . "keyword") (15 . "keyword")                    ; keyword, snippet
    (12 . "constant") (20 . "constant") (21 . "constant")
    (24 . "operator") (11 . "number") (16 . "string"))
  "`CompletionItemKind' -> the face its badge is drawn in. Anything not here —
`Text', `Reference', `Event' — falls back to `default', which is the honest
answer for a candidate whose kind says nothing about how to read it.")

(defun %lsp-completion-kind (item)
  (or (cdr (assoc (jget item "kind") *lsp-completion-kinds*)) "default"))

(defun %lsp-doc-string (item)
  "The `documentation' on ITEM as a string, or NIL.

Two shapes are legal — a bare string, and a `MarkupContent' with `kind' and
`value' — and servers ship both, which is why this is a function rather than a
`jget'."
  (let ((doc (jget item "documentation")))
    (cond ((stringp doc) doc)
          ((null doc) nil)
          (t (jget doc "value")))))

(defun %lsp-edit-range (item)
  "Where ITEM's `textEdit' says the completion goes, as a buffer offset, or NIL.

*Only the start.* LSP's range is expressed against the document as it was when
the request went out, and by the time you accept you have typed more of the
word — so the end is stale by however many characters that was, and point is the
answer that is current by construction. The start is not stale in the same way:
it is where the *word* began, and typing further into a word does not move that.

Which is also why this is worth having at all. The range's start is regularly
*earlier* than the prefix we computed — clangd replacing a whole call, a server
completing across a `.' or a `::' that `%lsp-word-char-p' stops at — and
inserting at our own anchor there leaves the leading half of the symbol behind:
`std::ve' completing to `vector' produced `std::vector' only by luck and
`foo.ba' -> `bar()' produced `foo.bar()' or `foo.barbar()' depending on the
server.

`insertReplaceEdit' is the other shape a server may send. Its `insert' range is
taken: `replace' would eat the identifier to the *right* of point, which is a
different feature and one nobody asked for by pressing RET.

NIL for a range this buffer has no line for — a reply about a document that has
moved on — which puts the caller back on the anchor it computed itself."
  (let* ((edit (jget item "textEdit"))
         (range (and edit (or (jget edit "range") (jget edit "insert")))))
    (and range (%lsp-offset-at (jget range "start")))))

(defun %lsp-completion-row (item)
  "(INSERT FILTER ROW DOC BEG ITEM) for one `CompletionItem', or NIL for a labelless one.

INSERT is what goes in the buffer, FILTER is what the prefix is tested against,
ROW is what is drawn, DOC is what the panel beside the list shows, BEG is where
the server says the text goes, and ITEM is what it sent, which is how it is asked
for the rest. Separate fields because LSP says the first three can differ, and a server that sets `filterText' has told us the label is
not what to match on.

ROW is tab-separated into KIND, LABEL and DETAIL, which the renderer draws as
three aligned columns. Tabs and not spaces because the *alignment* has to be
done where cells can be measured, and this side of the boundary cannot measure
one — the old two-space join is exactly what that produced: a ragged second
column.

INSERT prefers `textEdit.newText' over `insertText' over the label, which is
LSP's own precedence: a server that sent an edit meant the edit's text, and
taking the label beside it is how a completion comes out with the signature its
label carried for the eye. `snippetSupport' is declined in `%lsp-capabilities',
so nothing arrives with `$1' in it either way."
  (let* ((label (or (jget item "label") ""))
         (edit (jget item "textEdit"))
         (insert (or (and edit (jget edit "newText"))
                     (jget item "insertText")
                     label))
         (filter (or (jget item "filterText") label))
         ;; Where it would be imported from says more than that it would be.
         (detail (or (jget item "labelDetails" "description") (jget item "detail") "")))
    (when (plusp (length label))
      (list insert filter
            (format nil "~a~c~a~c~a"
                    (%lsp-completion-kind item) #\Tab label #\Tab detail)
            (%lsp-doc-string item)
            (%lsp-edit-range item)
            item))))

;;; ---------------------------------------------------------------------------
;;; The documentation panel
;;;
;;; A docstring is prose and the box it goes in is a fixed number of columns, so
;;; something has to wrap it. That something is here rather than in the renderer
;;; for the reason every other layout decision went the other way: wrapping is
;;; about *words*, not cells, and a greedy fill on spaces is right at any font.
;;;
;;; ponytail: wrapped on ASCII spaces and counted in characters, so a CJK
;;; docstring wraps *early* — a character there is two cells wide, and only the
;;; renderer knows that. The upgrade is a width reader beside `highlight', which
;;; is the same answer the `line-overflow' code wants. A markdown
;;; docstring is shown as its source: no renderer, and fences and backticks read
;;; well enough that stripping them would lose more than it hides.

(defparameter *lsp-doc-columns* 56
  "Where a documentation line is wrapped. Matches `DOC_POPUP_COLS' in the
renderer — wrapping wider only means the box truncates what this already fitted.")

(defparameter *lsp-doc-lines* 10
  "Most lines of documentation shown. Matches `POPUP_ROWS': past this the panel
is a manual page hanging off your cursor.")

;;; `split-string' is `modes.lisp''s. It used to be spelled out here *and* in
;;; `ai.lisp', identical down to the docstring, under a comment saying this file
;;; was loadable on its own and that was worth two lines. Two lines was the
;;; wrong price to compare against: what it actually bought was a second copy of
;;; a function, and the standard library is loaded above this one either way.

(defun %lsp-first-n (list n)
  "The first N elements of LIST, or all of them if it is shorter."
  (subseq list 0 (min n (length list))))

(defun %lsp-wrap (text columns)
  "TEXT as a list of lines no wider than COLUMNS, breaking on spaces.

Existing newlines are kept — a docstring's paragraph breaks are the only
structure it has — and a word longer than COLUMNS is left long rather than
split, since the one thing in a docstring that is too wide to break is usually
a type or a path."
  (let ((out nil))
    (dolist (para (split-string text #\Newline) (nreverse out))
      (let ((line ""))
        (dolist (word (remove "" (split-string para #\Space) :test #'string=))
          (cond ((zerop (length line)) (setf line word))
                ((<= (+ (length line) 1 (length word)) columns)
                 (setf line (concatenate 'string line " " word)))
                (t (push line out) (setf line word))))
        (push line out)))))

(defun %lsp-completion-doc-draw ()
  "Send the selected candidate's documentation to the panel.

Cleared and refilled rather than diffed, and resent on every selection move:
the panel is about one candidate, so there is nothing to keep. `completion-doc'
with no argument is the clear, which is also what a candidate with no
documentation sends — an empty panel is not drawn at all."
  (let* ((rows (getf *lsp-completion* :shown))
         (row (nth (getf *lsp-completion* :index) rows))
         (doc (fourth row)))
    (completion-doc)
    ;; Asked for once: an empty string is a candidate that has been.
    (when (and row (null doc) (%lsp-get (lsp-session-for-buffer) :resolves))
      (setf (fourth row) "")
      (%lsp-completion-resolve
       (sixth row)
       (lambda (item)
         (let ((text (%lsp-doc-string item)))
           (when (and text (plusp (length text)))
             (setf (fourth row) text)
             (when (eq row (nth (getf *lsp-completion* :index) (getf *lsp-completion* :shown)))
               (%lsp-completion-doc-draw)))))))
    (when (and doc (plusp (length doc)))
      (dolist (line (%lsp-first-n (%lsp-wrap doc *lsp-doc-columns*) *lsp-doc-lines*))
        (completion-doc line))))
  nil)

(defun %lsp-completion-resolve (item then)
  "Ask for what the server left out of ITEM, and pass THEN the whole of it."
  (rpc-request (%lsp-get (lsp-session-for-buffer) :conn) "completionItem/resolve"
               ;; An empty list or a `false' was read as NIL, which would go back as
               ;; something it is not; a field that is not there is always legal.
               (remove nil item :key #'cdr)
               (lambda (result error) (unless error (funcall then result)))))

;;; The import a candidate needs. A server either sends the edit with the candidate
;;; (clangd) or makes it when asked about the one accepted (pyright), by which time you
;;; are typing the next thing. So it goes in where it was worked out for, provided all
;;; the text above the line you were on is still what it was, and what you are typing
;;; is below it and is not touched.

(defun %lsp-completion-import (row)
  "Make the other edits that go with accepting ROW, a `#include' or an import."
  (let* ((item (sixth row)) (path (buffer-file-name))
         (end (line-start)) (above (buffer-substring 0 end)))
    (flet ((edit (item)
             (let ((edits (jget item "additionalTextEdits")))
               (when (and edits (equal path (buffer-file-name))
                          (<= end (point-max))
                          (string= above (buffer-substring 0 end)))
                 (let ((new (%lsp-edited above edits)))
                   ;; Between what the two texts begin with and what they end with.
                   (let* ((from (or (mismatch above new) end))
                          (back (- (length new) (or (mismatch new above :from-end t) 0)))
                          (back (min back (- end from) (- (length new) from)))
                          (text (subseq new from (- (length new) back))))
                     (%do "edit-elsewhere" text from (- end back))
                     (message (format nil "added ~a"
                                      (string-trim '(#\Space #\Newline #\,)
                                                   (or (jget (first edits) "newText") ""))))))))))
      (cond ((jget item "additionalTextEdits") (edit item))
            ((%lsp-get (lsp-session-for-buffer) :resolves)
             (%lsp-completion-resolve item #'edit))))))

(defun %lsp-completion-hide ()
  "Take the popup down and forget what was in it.

The *forgetting* is the whole difference between this and the bare
`completion-show' in `%lsp-completion-draw', and only three things are entitled
to it: abandoning the word, accepting a candidate, and `C-e'. A no-op when there
is nothing up, so the common keystroke in a buffer with a server — Insert mode,
no word under point — costs a NIL test rather than a command down the channel."
  (when *lsp-completion*
    (setf *lsp-completion* nil)
    (completion-show))
  nil)

(defun %lsp-completion-draw ()
  "Send the current candidates and selection to the editor.

`completion-show' first and `completion-row' after, in that order: rows land in
a popup that exists, and showing at an anchor that has not moved keeps whatever
rows are already there — so the explicit clear is what makes this a replacement
rather than an append."
  (let ((rows (getf *lsp-completion* :shown)))
    (cond
      (rows
       (completion-show (getf *lsp-completion* :at) (getf *lsp-completion* :index))
       (completion-row)
       (dolist (r rows) (completion-row (third r)))
       (%lsp-completion-doc-draw))
      ;; Nothing to draw — and the state stays, in both of the ways this
      ;; happens.
      ;;
      ;; While the request is still out there is nothing to match against yet,
      ;; and dropping the plist here would throw away the very thing the reply
      ;; is checked against: typing a third character would *cancel the request
      ;; the second one triggered*, and the popup would only ever appear if you
      ;; stopped typing at exactly two letters.
      ;;
      ;; And once the items are in, a prefix that matches none of them is one
      ;; backspace away from matching again — so keeping them is what stops
      ;; every further keystroke re-asking the server about the same position.
      (t (completion-show))))
  nil)

(defun %lsp-completion-filter (prefix)
  "Narrow the candidates we already have to PREFIX and redraw."
  (let ((rows (loop for c in (getf *lsp-completion* :items)
                    when (%lsp-prefix-p prefix (second c)) collect c)))
    (setf (getf *lsp-completion* :shown)
          (subseq rows 0 (min (length rows) *lsp-completion-limit*))
          (getf *lsp-completion* :index) 0)
    (%lsp-completion-draw)))

(defun %lsp-completion-sorted (items)
  "ITEMS best first, by what the server says to sort them by. They need not come so:
basedpyright sends an object's `__doc__' before its own names."
  (flet ((worse-p (a b)
           (let ((a (or (jget a "sortText") (jget a "label") ""))
                 (b (or (jget b "sortText") (jget b "label") "")))
             (string< a b))))
    (if (loop for (a b) on items while b never (worse-p b a))
        items
        (stable-sort (copy-list items) #'worse-p))))

(defun %lsp-completion-reply (path at result error)
  "A server's answer, checked against the buffer as it is *now*.

Four ways an answer is stale and all four are the same answer — drop it: the
request was superseded, you are in another file, the word moved, or you stopped
typing a word at all. Nothing is retried, because the next keystroke asks again."
  (let ((live *lsp-completion*))
    (when (and live
               (null error)
               (eql at (getf live :at))
               (equal path (buffer-file-name)))
      (setf (getf *lsp-completion* :items)
            (loop for item in (%lsp-completion-sorted (%lsp-completion-items result))
                  for row = (%lsp-completion-row item)
                  when row collect row))
      ;; `isIncomplete' means "this is not the whole answer, ask me again".
      ;; Recorded here and spent in `lsp-complete-maybe', which otherwise
      ;; narrows the list it already has and would keep narrowing a *truncated*
      ;; one — so a huge namespace two characters in would stay truncated for
      ;; the rest of the word, and the candidate you were typing towards would
      ;; never appear however much of it you typed.
      ;;
      ;; A bare array of items is a complete list by definition: only a
      ;; `CompletionList' has the flag, and `%lsp-completion-items' accepts
      ;; both shapes.
      (setf (getf *lsp-completion* :incomplete)
            (and (%json-object-p result)
                 (jget result "isIncomplete")
                 t))
      (let ((where (%lsp-completion-prefix)))
        (if (and where (eql (car where) at))
            (%lsp-completion-filter (cdr where))
            (%lsp-completion-hide))))))

(defun %lsp-completion-request (at)
  "Ask the server what can follow the word starting at AT.

The old popup is replaced *before* the request goes out rather than left up
until the reply, so the anchor recorded here is what the reply is checked
against. A popup showing the previous word's candidates while the next word's
are in flight is the one stale state worth spending a frame of emptiness on.

Except when the anchor has not moved, which is the `isIncomplete' path: there
the word is the same word and the candidates on screen are about it, so they are
kept and narrowed locally while the fresh answer is in flight. Emptying them
would blink the box once per keystroke for the whole of a word — the flicker
this function's own rule is meant to prevent, arrived at from the other side."
  (let* ((key (lsp-session-for-buffer))
         (path (buffer-file-name))
         (same (and *lsp-completion*
                    (eql at (getf *lsp-completion* :at))
                    (equal path (getf *lsp-completion* :path))))
         (items (and same (getf *lsp-completion* :items)))
         (shown (and same (getf *lsp-completion* :shown)))
         (index (if same (getf *lsp-completion* :index) 0)))
    (cond
      ;; No server, or one that declined to complete. The old popup still has to
      ;; come down: point has moved to a word this list is not about, and
      ;; leaving it up would be the one thing worse than showing nothing.
      ((not (and key path (%lsp-get key :completion))) (%lsp-completion-hide))
      (t
       (setf *lsp-completion*
             (list :at at :path path :items items :shown shown :index index))
       (rpc-request
        (%lsp-get key :conn) "textDocument/completion"
        (jobj "textDocument" (jobj "uri" (lsp-path-uri path))
              "position" (%lsp-point-position)
              ;; 1 is `Invoked' — this client has no trigger characters, since
              ;; deciding to complete is a rule in this file rather than a
              ;; property of the server.
              "context" (jobj "triggerKind" 1))
        (lambda (result error) (%lsp-completion-reply path at result error)))
       nil))))

(defun lsp-complete-maybe (&optional force)
  "Keep the popup in step with the word point is in. On `*after-change-functions*'.

Cheap on the path that matters, which is a keystroke in a buffer with no server:
one string compare on the mode, then one hash lookup, and out.

Re-asks the server only when the word *starts* somewhere new. Typing further
into a word we already have candidates for narrows them locally, which is what
makes the popup feel instant — and is legitimate, because the server's list for
`fo' contains its list for `foo'.

*Unless the server said otherwise.* `isIncomplete' on the reply means the list
was truncated, so it does not contain the list for the longer prefix and
narrowing it is narrowing the wrong set: the candidate you are typing towards
was cut off two characters in and no amount of further typing would bring it
back. Those re-ask on every keystroke, which is what the flag is asking for and
is why a server only sets it when it had to."
  (when (string= (evil-state) "insert")
    (let ((where (and (lsp-session-for-buffer) (%lsp-completion-prefix))))
      (cond
        ((null where) (%lsp-completion-hide))
        ((and (not force) (< (length (cdr where)) *lsp-completion-minimum*)
              (not (let ((bol (line-start)))
                     (%lsp-member-p (buffer-substring bol (car where)) (- (car where) bol)))))
         (%lsp-completion-hide))
        ((and *lsp-completion*
              (not force)
              (not (getf *lsp-completion* :incomplete))
              (eql (car where) (getf *lsp-completion* :at))
              (equal (buffer-file-name) (getf *lsp-completion* :path)))
         (%lsp-completion-filter (cdr where)))
        (t (%lsp-completion-request (car where))))))
  nil)

;;; `lsp-complete-maybe' is on the hook already: it goes there with `lsp-ensure',
;;; which has to have run before it.

;;; ---------------------------------------------------------------------------
;;; The keys
;;;
;;; `TAB' cycles, `S-TAB' cycles back and `RET' accepts — corfu's bindings — and
;;; **none of those three is bound here**. They cannot be: a Lisp command bound
;;; to `RET' would have to insert the newline itself when no popup was up, and it
;;; would insert it a queue turn late, *after* whatever you typed next, so
;;; `a<RET>b' would come out as `ab' and a newline (`docs/threading.org').
;;;
;;; So core asks the question instead, in `Evil::insert_key': is a popup on
;;; screen *right now*? It knows synchronously, because it is what decides — and
;;; a question with no fallback in it is a question the image cannot answer. The
;;; three keys reach this file as `lsp-complete-next' and friends, which is why
;;; those stay commands even though nothing here binds them.
;;;
;;; `C-n' `C-p' `C-y' `C-e' are bound here, and stay: vim's insert-mode spelling,
;;; every one of them a dead key in Insert mode otherwise, and muscle memory for
;;; anyone who came from `C-x C-o'.

(defun %lsp-completion-move (delta)
  "Move the selection by DELTA, wrapping.

One `completion-show' and no rows: the candidates have not changed, and
resending them would be one command per candidate on a keypress whose whole
point is to be cheap.

The *documentation* does go again, because it is about the candidate rather than
about the list — a dozen short lines against a hundred candidates, which is
exactly why those are two verbs with two lifetimes."
  (let ((rows (and *lsp-completion* (getf *lsp-completion* :shown))))
    (when rows
      (let ((i (mod (+ (getf *lsp-completion* :index) delta) (length rows))))
        (setf (getf *lsp-completion* :index) i)
        (completion-show (getf *lsp-completion* :at) i)
        (%lsp-completion-doc-draw))))
  nil)

(defun lsp-complete-next ()
  "Highlight the next candidate. Nothing when no popup is up."
  (%lsp-completion-move 1))

(defun lsp-complete-previous ()
  "Highlight the previous candidate."
  (%lsp-completion-move -1))

(defun lsp-complete-abort ()
  "Dismiss the popup, leaving what you typed alone."
  (%lsp-completion-hide))

(defun lsp-complete-accept ()
  "Replace the word being typed with the highlighted candidate.

The anchor comes from the *editor* — `(completion-at)' — rather than from our own
plist, because core hides a popup point has walked out of without saying so, and
completing a word whose box is not on screen is the one failure this command can
have. NIL means there is nothing to accept."
  (let ((at (completion-at))
        (row (and *lsp-completion*
                  (nth (getf *lsp-completion* :index)
                       (getf *lsp-completion* :shown)))))
    (cond ((or (null at) (null row)) (%lsp-completion-hide))
          (t
           ;; The server's own start when it sent one and it reaches further
           ;; back than the word we found — see `%lsp-edit-range'. `min' rather
           ;; than a plain override, because a start *after* our anchor would
           ;; leave the characters between them in the buffer, and a completion
           ;; that only half-replaces what you typed is worse than one that
           ;; replaces a little too much.
           (let ((beg (min at (or (fifth row) at))))
             ;; One primitive over the whole range: `docs/threading.org'. A
             ;; `delete-region' and an `insert' would be two undo steps with a
             ;; keystroke's width between them.
             ;;
             ;; ponytail: `beg' and `(point)' are two reads, so a keystroke
             ;; landing between them widens the range by a character. Same
             ;; window every two-reader command in this editor has; closing it
             ;; means the range travelling with the command.
             ;;
             ;; Several cursors typed the same word, so it is completed at each
             ;; that has it in front of it, in one step.
             (if (cdr (cursors))
                 (%do "replace-before" (first row) (- (point) beg) 0)
                 (replace-region beg (point) (first row))))
           (%lsp-completion-hide)
           (%lsp-completion-import row))))
  nil)

(defun lsp-complete ()
  "Ask for completions here and now, however little of the word is typed."
  (cond ((null (lsp-session-for-buffer)) (message "lsp: no server for this buffer"))
        ((not (string= (evil-state) "insert")) (message "lsp: completion is an Insert-mode thing"))
        (t (lsp-complete-maybe t)))
  nil)

;;; ponytail: a signature (`ide.lisp') is one line in the echo area, and hover is
;;; a buffer. What both want is a surface this editor does not have, a *transient
;;; paragraph* near point. Building them on `completion-show' would give you a
;;; popup whose rows are wrapped prose, which is the wrong shape twice.

;;; ---------------------------------------------------------------------------
;;; What ships
;;;
;;; Python and the C family. Another language is one line, and belongs in your
;;; config rather than here.
;;;
;;; Python has two programs, both `M-x python-setup''s to install. basedpyright is
;;; pyright, the checker VS Code's Python is built on, with the parts Microsoft
;;; keeps to its own editor put back: it checks types and completes, and importing
;;; what you complete, renaming and call hierarchies are its as well. It has no
;;; formatter and no opinion about style, which are ruff's.
;;; `pylsp' does a little of everything and no types, and is used where it is all
;;; there is; plain pyright likewise.

(lsp-register-server 'python-mode "basedpyright-langserver" "--stdio")
(lsp-register-alternative 'python-mode "pyright-langserver" "--stdio")
(lsp-register-alternative 'python-mode "pylsp")
(lsp-register-companion 'python-mode "ruff" "server")
(setf (getf (gethash "python-mode" *lsp-servers*) :setup) "python-setup")

(defun %lsp-python-checker-p (root)
  "Whether something here checks Python's types, and so its syntax."
  (or (%lsp-installed-p "basedpyright-langserver" root)
      (%lsp-installed-p "pyright-langserver" root)))

;;; Python's server has to be told which interpreter the project uses, and it is
;;; the one language where getting this wrong is *loud*: every import in a `uv'
;;; or `poetry' project is reported as missing, because a globally-installed
;;; server resolves them against the interpreter it was installed under.
;;; pyright's word for it is `python.pythonPath' and pylsp's `jedi.environment'.
;;;
;;; "standard" is pyright's own default. basedpyright's, "recommended", reports
;;; every value whose type it cannot work out, which in a script is every line.
;;; A project that says otherwise in its own configuration is obeyed over this.
(setf (gethash "python-mode" *lsp-settings*)
      (lambda (root)
        (let* ((venv (%lsp-venv root))
               (analysis (jobj "typeCheckingMode" "standard"
                               "autoImportCompletions" t
                               "autoSearchPaths" t
                               "useLibraryCodeForTypes" t
                               "diagnosticMode" "openFilesOnly"
                               "inlayHints" (jobj "variableTypes" t
                                                  "functionReturnTypes" t
                                                  "callArgumentNames" :false
                                                  "genericTypes" :false))))
          (jobj "python" (append (and venv
                                      (jobj "pythonPath"
                                            (format nil "~abin/python" (%lsp-directory venv))))
                                 (jobj "analysis" analysis))
                "basedpyright" (jobj "disableOrganizeImports" t "analysis" analysis)
                "pyright" (jobj "disableOrganizeImports" t)
                ;; `ruff' in here is `python-lsp-ruff', off where ruff itself
                ;; runs, or it would say everything twice.
                "pylsp"
                (jobj "plugins"
                      (jobj "jedi" (if venv (jobj "environment" venv) :empty-object)
                            "ruff" (jobj "enabled" (if (%lsp-installed-p "ruff" root) :false t)
                                         "formatEnabled" t
                                         "lineLength" (%query "fill-column" 0 0)
                                         "select" (jarr "E" "W" "F" "I" "N" "UP" "B"))
                            ;; The same path again under `pylint', which reads
                            ;; its own key and is off by default — harmless
                            ;; when it is, and right when a config turns it on.
                            "pylint" (jobj "enabled" nil)))))))

;;; PEP 8 and its fixes, unused and unsorted imports, naming, old spellings and
;;; likely bugs. A project with ruff settings of its own has those used and none of
;;; these, which is what "filesystemFirst" says.
(setf (gethash "ruff" *lsp-options*)
      (lambda (root mode)
        (declare (ignore mode))
        (jobj "settings"
              (jobj "configurationPreference" "filesystemFirst"
                    "lineLength" (%query "fill-column" 0 0)
                    "showSyntaxErrors" (if (%lsp-python-checker-p root) :false t)
                    "lint" (jobj "select" (jarr "E" "W" "F" "I" "N" "UP" "B"))))))

;;; `--clang-tidy' checks what a `.clang-tidy' asks for, and a careful few where
;;; there is none. `fallbackFlags' are for a file no `compile_commands.json'
;;; mentions: without them it is read as whatever C++ this clangd takes for its
;;; default, with every warning off.
(dolist (mode '(c-mode cpp-mode))
  (lsp-register-server mode "clangd" "--background-index" "--clang-tidy"
                       "--completion-style=detailed" "--header-insertion=iwyu"))
(setf (gethash "clangd" *lsp-options*)
      (lambda (root mode)
        (declare (ignore root))
        (jobj "fallbackFlags"
              (jarr (if (string= mode "c-mode") "-std=c17" "-std=c++20")
                    "-Wall" "-Wextra"))))

;;; Readers and internals are not commands: running `lsp-diagnostics' by hand
;;; builds a list nobody sees. `*hidden-commands*' is the init file's lever, and
;;; is only bound when this file is loaded from one.
(when (boundp '*hidden-commands*)
  (dolist (n '("lsp-diagnostics" "lsp-ensure" "lsp-did-save" "after-change-hook"
               "lsp-session-for-buffer" "lsp-sessions-for-buffer"
               ;; The completion keys. `M-x lsp-complete-next' with no popup up
               ;; does nothing at all, which is not a command — it is half of a
               ;; key binding, and the other half is the popup.
               "lsp-complete-maybe" "lsp-complete-next" "lsp-complete-previous"
               "lsp-complete-accept" "lsp-complete-abort"
               ;; The popup's own verbs, which take an argument and answer
               ;; nothing: running one by hand draws half a box.
               "completion-doc" "completion-row" "completion-show"))
    (pushnew n (symbol-value '*hidden-commands*) :test #'string=)))

(export '(lsp lsp-stop lsp-restart lsp-status lsp-goto-definition
          lsp-find-references lsp-goto-declaration lsp-goto-type-definition
          lsp-goto-implementation lsp-hover lsp-help-quit lsp-rename
          lsp-document-symbols lsp-workspace-symbols
          lsp-diagnostics lsp-diagnostics-at-point lsp-list-diagnostics
          lsp-register-server lsp-register-alternative lsp-register-companion
          lsp-register-view lsp-sessions-for-buffer lsp-session-with lsp-start-again
          *lsp-companions* *lsp-options* lsp-project-root lsp-path-uri lsp-uri-path
          lsp-severity-name *lsp-diagnostics-functions* *lsp-servers*
          *after-change-functions*
          lsp-complete lsp-complete-next lsp-complete-previous
          lsp-complete-accept lsp-complete-abort *lsp-completion-minimum*
          *lsp-completion-limit*)
        :zemacs)
