;; ===========================================================================
;; core_test.l — a literate, executable tour of Langsam
;; ===========================================================================
;;
;; This file is both documentation and a test. It describes Langsam as it
;; stands today, and every `(assert ...)` below checks the behavior just
;; described. Read it top to bottom and you should come away with a working
;; understanding of the whole language and standard library.
;;
;; It is written for a reader who knows Clojure. Langsam is a small, statically
;; compiled, register-VM Lisp: familiar reader syntax, a compact set of special
;; forms, protocols + records, pattern-based binding, exceptions, embedded
;; modules, and a standard library written in Langsam itself. Where Langsam
;; differs from Clojure, the prose says so.
;;
;; Run it directly:
;;
;;     cargo run -- tests/core_test.l
;;
;; Or as part of the suite:
;;
;;     cargo test --test core_test
;;
;; If an assertion fails the script stops with an `assert` exception naming the
;; failing form.

;; ---------------------------------------------------------------------------
;; 1. The reader
;; ---------------------------------------------------------------------------
;;
;; Comments start with `;` and run to end of line. There are no `#_`
;; datum comments. `(comment ...)` is a core macro that expands to
;; `nil`, so its body is read but never evaluated.

;; --- scalars ---------------------------------------------------------------

(assert (= nil nil))
(assert (= true true))
(assert (= false false))

;; Integers are wrapping signed 64-bit `Int`s. Hexadecimal, binary, and octal
;; literals are supported.
(assert (= 42 42))
(assert (= -7 -7))
(assert (= 0xff 255))
(assert (= 0b1010 10))
(assert (= 0o17 15))

;; Unsigned integers are a distinct type, written with a `u` suffix.
(assert (= 3u 3u))
(assert (= 18446744073709551615u 18446744073709551615u))

;; Floats are 64-bit IEEE doubles.
(assert (= 1.5 1.5))
(assert (= 1e3 1000.0))

;; Characters are written `#\x`; named characters cover the usual escapes.
(assert (= #\a #\a))
(assert (= #\newline #\newline))
(assert (= #\space #\space))
(assert (= #\u{263A} #\☺))

;; Strings are immutable UTF-8. The reader understands the standard escapes and
;; `\u{...}`.
(assert (= "plain" "plain"))
(assert (= "tab\there" "tab\there"))
(assert (= "\u{263A}" "☺"))

;; Symbols are interned identifiers, read verbatim.
(assert (= 'foo 'foo))
(assert (= 'x.y 'x.y))

;; Keywords are interned and self-evaluating.
(assert (= :key :key))

;; --- namespaced symbols and keywords ---------------------------------------

;; Both symbols and keywords can be namespace-qualified.
(assert (= 'ns/foo 'ns/foo))
(assert (= :ns/kw :ns/kw))

;; A double-colon keyword is namespace-qualified by the reader. In `user`,
;; `::foo` is `:user/foo`.
(assert (= ::foo :user/foo))

;; Symbols and keywords carry separate namespace and local-name components. The
;; stored namespace is the exact text written in source (aliases are not
;; resolved at read time). Accessors are type-specific: `symbol-name`/
;; `symbol-namespace` and `keyword-name`/`keyword-namespace` expose the local
;; name and the written namespace, while `symbol-parts`/`keyword-parts` return
;; an immutable `[namespace name]` tuple.

(assert (= (symbol-name 'foo) "foo"))
(assert (= (symbol-name 'ns/foo) "foo"))
(assert (= (symbol-namespace 'foo) nil))
(assert (= (symbol-namespace 'ns/foo) "ns"))
(assert (= (keyword-name :ns/kw) "kw"))
(assert (= (keyword-namespace :ns/kw) "ns"))
(assert (= (keyword-namespace :key) nil))

;; `/` is a valid unqualified symbol/keyword name; `ns//` qualifies `/`.
(assert (= (symbol-name '/) "/"))
(assert (= (symbol-namespace '/) nil))
(assert (= (keyword-name :/) "/"))
(assert (= (symbol-name 'ns//) "/"))
(assert (= (symbol-namespace 'ns//) "ns"))
(assert (= (keyword-name :ns//) "/"))
(assert (= (keyword-namespace :ns//) "ns"))

;; The parts accessors return immutable `[namespace name]` tuples; the namespace
;; slot is an ordinary string or `nil`, and the name slot is always a string.
(assert (= (symbol-parts 'ns/foo) ["ns" "foo"]))
(assert (= (symbol-parts 'foo) [nil "foo"]))
(assert (= (keyword-parts :ns/kw) ["ns" "kw"]))
(assert (= (keyword-parts :key) [nil "key"]))
(assert (tuple? (symbol-parts 'foo)))
(assert (tuple? (keyword-parts :foo)))

;; `symbol` and `keyword` parse the shared qualification grammar and preserve
;; the components of existing symbols/keywords.
(assert (= (symbol "ns/foo") 'ns/foo))
(assert (= (symbol 'ns/foo) 'ns/foo))
(assert (= (symbol-name (symbol "ns/foo")) "foo"))
(assert (= (keyword "ns/foo") :ns/foo))
(assert (= (keyword :ns/foo) :ns/foo))
(assert (= (keyword-namespace (keyword "ns/foo")) "ns"))
(assert (= (symbol "/") '/))
(assert (= (keyword "ns//") :ns//))

;; Equal components intern to one object; symbols and keywords stay distinct.
(assert (eq 'ns/foo 'ns/foo))
(assert (eq :ns/kw :ns/kw))
(assert (not (eq 'ns/foo 'foo)))
(assert (not (= 'foo :foo)))

;; The accessors allocate ordinary (non-interned) strings: content `=` holds
;; while identity `eq` is not promised.
(assert (= (symbol-name 'foo) "foo"))
(assert (not (eq (symbol-name 'foo) (symbol-name 'foo))))
(assert (not (eq (symbol-namespace 'ns/foo) (symbol-namespace 'ns/foo))))
(assert (= (symbol-parts 'ns/foo) ["ns" "foo"]))
(assert (not (= (symbol-parts 'foo) (symbol-parts 'ns/foo))))

;; Repr/read round trips preserve the structured components.
(assert (= (repr 'ns/foo) "ns/foo"))
(assert (= (repr :ns/foo) ":ns/foo"))
(assert (= (repr '/) "/"))
(assert (= (repr 'a//) "a//"))
(assert (= (read-string (repr 'a//)) 'a//))
(assert (= (read-string ":ns//") :ns//))

;; --- collections -----------------------------------------------------------

;; Lists are immutable cons cells; proper and dotted lists are both readable.
(assert (= (list 1 2 3) '(1 2 3)))
(assert (= '(1 2 3) (cons 1 (cons 2 (cons 3 nil)))))
(assert (= '(1 . 2) (cons 1 2)))
(assert (= '(1 2 . 3) (cons 1 (cons 2 3))))

;; Vectors are mutable and indexable sequences
(assert (= @[1 2 3] (vector 1 2 3) (Vector '(1 2 3))))

;; Tuples are immutable and indexable sequences
(assert (= [1 2 3] (tuple 1 2 3) (Tuple @[1 2 3])))

;; Maps are mutable associative containers
(assert (= @{:a 1 :b 2} @{:a 1 :b 2}))

;; Structs are immutable associative containers
(assert (= (len {:a 1 :b 2}) 2))

;; both maps and structs preserve insertion order
;;
;; Order is insertion order, not key order: the keys below are deliberately
;; unsorted. `keys`/`vals`, direct iteration, `repr`, and copies all follow the
;; same sequence for both the mutable `@{}` map and the immutable `{}` struct.
(assert (= (keys @{:b 1 :a 2 :c 3}) '(:b :a :c)))
(assert (= (vals @{:b 1 :a 2 :c 3}) '(1 2 3)))
(assert (= (keys {:b 1 :a 2 :c 3}) '(:b :a :c)))
(assert (= (vals {:b 1 :a 2 :c 3}) '(1 2 3)))

;; Iterating yields `[key value]` tuples in insertion order too.
(assert (= (map (fn [[k _]] k) @{:b 1 :a 2 :c 3}) '(:b :a :c)))
(assert (= (map (fn [[_ v]] v) {:b 1 :a 2 :c 3}) '(1 2 3)))

;; `repr` and copies keep the order; a repeated struct key keeps its first
;; position and takes the last value.
(assert (= (repr @{:b 1 :a 2}) "@{:b 1 :a 2}"))
(assert (= (repr {:b 1 :a 2}) "{:b 1 :a 2}"))
(assert (= (keys (copy @{:b 1 :a 2})) '(:b :a)))
(assert (= (keys (deepcopy {:b 1 :a 2})) '(:b :a)))
(assert (= (keys {:a 1 :b 2 :a 3}) '(:a :b)))
(assert (= (vals {:a 1 :b 2 :a 3}) '(3 2)))

;; --- quote and quasiquote sugar --------------------------------------------

;; `'x` abbreviates `(quote x)`; `` `x `` abbreviates `(quasiquote x)`; `,x` and
;; `,@x` abbreviate unquote forms inside a quasiquote; `@x` abbreviates
;; `(deref x)`.
(assert (= 'a (quote a)))
(assert (= `(1 ,(+ 1 1) 3) '(1 2 3)))
(assert (= `(1 ,@(list 2 3) 4) '(1 2 3 4)))

;; `,@` splices the elements of any iterable, in iteration order: lists,
;; tuples, vectors, strings (as chars), buffers (as ints), slices, and
;; maps/structs (as `[key value]` tuples). Nil contributes nothing.
(assert (= `(1 ,@nil) '(1)))
(assert (= `(1 ,@[2 3]) '(1 2 3)))
(assert (= `(1 ,@@[2 3]) '(1 2 3)))
(assert (= `(1 ,@"ab") '(1 #\a #\b)))
(assert (= `(1 ,@(buffer 1 2)) '(1 1 2)))
(assert (= `(1 ,@(slice @[1 2 3] 0 2)) '(1 1 2)))
(assert (= `(1 ,@{:a 1 :b 2}) '(1 [:a 1] [:b 2])))
(assert (= `(1 ,@@{:a 1 :b 2}) '(1 [:a 1] [:b 2])))
(assert (= `[1 ,@"ab"] [1 #\a #\b]))
(assert (= `@[1 ,@{:a 1}] @[1 [:a 1]]))

;; --- readability -----------------------------------------------------------

;; `repr` produces reader syntax for readable values, so it round-trips through
;; `read-string` (which reads exactly one form and rejects trailing input).
(assert (= (repr 42) "42"))
(assert (= (repr "a\n") "\"a\\n\""))
(assert (= (repr [1 2]) "[1 2]"))
(assert (= (repr {:a 1}) "{:a 1}"))
(assert (= (repr '(1 . 2)) "(1 . 2)"))
(assert (= (read-string (repr [1 {:a "s"}])) [1 {:a "s"}]))

;; ---------------------------------------------------------------------------
;; 2. Truthiness
;; ---------------------------------------------------------------------------
;;
;; As in Clojure, only `nil` and `false` are falsey. Everything else — including
;; `0`, `0.0`, `""`, `[]`, and `{}` — is truthy.

(assert (= (if nil :t :f) :f))
(assert (= (if false :t :f) :f))
(assert (= (if 0 :t :f) :t))
(assert (= (if "" :t :f) :t))
(assert (= (if [] :t :f) :t))
(assert (= (if {} :t :f) :t))
(assert (= (not 0) false))

;; A small helper used throughout for exception assertions.
(defn raises? [kind thunk]
  (try (do (thunk) false)
       (catch e (= (ex-kind e) kind))))

;; ---------------------------------------------------------------------------
;; 3. Numbers
;; ---------------------------------------------------------------------------
;;
;; `Int` and `UInt` wrap on overflow; `Float` is IEEE. Arithmetic on mixed
;; Int/Float (or UInt/Float) promotes to Float, but mixing Int and UInt raises
;; `cast`. Division and modulo by zero raise `div`/`mod`.

(assert (= (+ 1 2 3) 6))
(assert (= (- 10 3 2) 5))
(assert (= (- 5) -5))
(assert (= (* 2 3 4) 24))
(assert (= (/ 7 2) 3))                 ; integer division
(assert (= (mod 7 2) 1))
(assert (= (+ 1 2.5) 3.5))
(assert (= (* 2u 3u) 6u))
(assert (= (mod 7u 3u) 1u))

(assert (raises? 'div (fn [] (/ 1 0))))
(assert (raises? 'mod (fn [] (mod 1 0))))
(assert (raises? 'cast (fn [] (+ 1 2u))))

;; Comparison is total; `cmp` returns -1/0/1.
(assert (= (< 1 2) true))
(assert (= (<= 2 2) true))
(assert (= (> 3 2) true))
(assert (= (>= 2 3) false))
(assert (= (cmp 1 2) -1))
(assert (= (cmp 2 1) 1))
(assert (= (cmp 1 1) 0))

;; `=` is structural and type-strict; `eq` is identity/equivalence. Two equal
;; vectors are `=` but not `eq` because they are distinct objects.
(assert (= (= [1 2] [1 2]) true))
(assert (= (eq [1 2] [1 2]) false))
(assert (= (eq 1 1) true))
(assert (= (= 1 1u) false))
(assert (= (not= 1 2) true))

;; Strings compare lexicographically by Unicode codepoint; mixed types do not.
(assert (= (cmp "a" "b") -1))
(assert (= (cmp "a" "a") 0))
(assert (= (cmp "b" "a") 1))
(assert (= (< "a" "b") true))
(assert (raises? 'protocol (fn [] (cmp "a" 1))))

;; ---------------------------------------------------------------------------
;; 4. Strings, chars, and formatting
;; ---------------------------------------------------------------------------
;;
;; Strings are sequences for `len`/`get`/`slice`/`iter`, but not for `put!`.
;; Indices count Unicode codepoints; negative indices count from the end.

(assert (= (len "abc") 3))
(assert (= (get "abc" 0) #\a))
(assert (= (get "abc" -1) #\c))
(assert (= (str (slice "abcd" 1 3)) "bc"))  ; a StringSlice view
(assert (= (str "a" 1 :k [2]) "a1:k[2]"))
(assert (= (str :k) ":k"))
(assert (= (format "%s|%r|%%" "a" "b") "a|\"b\"|%"))

;; ---------------------------------------------------------------------------
;; 5. Collections, mutation, references, iteration
;; ---------------------------------------------------------------------------
;;
;; Lists are immutable. Unlike Clojure, `get`/`slice` do not index a list; walk
;; one with `car`/`cdr` or iterate it. `reverse` returns a new reversed list,
;; and `nil` is the empty list.

(assert (= (car '(1 2 3)) 1))
(assert (= (cdr '(1 2 3)) '(2 3)))
(assert (= (reverse '(1 2 3)) '(3 2 1)))
(assert (= (len nil) 0))

;; `reverse` and the `Vector`/`Tuple` conversions also accept any iterable,
;; materialising its elements in iteration order (same element types as above).
(assert (= (reverse "abc") '(#\c #\b #\a)))
(assert (= (reverse @[1 2 3]) '(3 2 1)))
(assert (= (reverse (slice @[1 2 3] 0 2)) '(2 1)))
(assert (= (reverse {:a 1 :b 2}) '([:b 2] [:a 1])))
(assert (= (reverse @{:a 1 :b 2}) '([:b 2] [:a 1])))
(assert (= (Vector "ab") @[#\a #\b]))
(assert (= (Tuple "ab") [#\a #\b]))
(assert (= (Vector {:a 1}) @[[:a 1]]))
(assert (= (try (reverse 5) (catch e (ex-kind e))) 'reverse))
(assert (= (try (Vector 5) (catch e (ex-kind e))) 'type))

;; Tuples `[...]` are immutable and indexable; vectors `@[...]` are mutable.
;; `get` indexes (negatives from the end), `put!`/`del!` mutate a vector, and
;; `slice` of a vector returns a *shared view* whose writes are visible through
;; the base; `slice` of a tuple returns a new tuple.
(assert (= (get [10 20 30] 1) 20))
(assert (= (get [10 20 30] -1) 30))
(let [v @[1 2 3]]
  (put! v 0 99)
  (assert (= v @[99 2 3]))
  (assert (= (del! v 1) 2))
  (assert (= v @[99 3])))
(let [v @[1 2 3]
      s (slice v 0 2)]
  (put! s 0 99)
  (assert (= v @[99 2 3])))
(assert (= (slice [1 2 3] 0 2) [1 2]))

;; Maps `@{...}` preserve insertion order. They stay in a compact, linearly
;; scanned form while they hold at most 32 entries and become hash-indexed on
;; the 33rd distinct key. Promotion is invisible: entry order, `keys`, `vals`,
;; `repr`, and `count`/`len` are the same either way. Keys must be immutable
;; ("hash-stable"): scalars, strings, symbols, keywords, nil, tuples, structs,
;; and lists whose contents are themselves hash-stable.
(assert (= (keys {:b 2 :a 1}) '(:b :a)))
(assert (= (vals {:b 2 :a 1}) '(2 1)))
(let [m @{:a 1}]
  (put! m :b 2)
  (assert (= m @{:a 1 :b 2}))
  (assert (= (get m :b) 2))
  (assert (= (contains? m :a) true))
  (assert (= (del! m :a) 1))
  (assert (= (contains? m :a) false))
  (assert (= m @{:b 2})))
(assert (= ({:a 1} :a) 1))             ; structs are invokable
(assert (= (:a {:a 1}) 1))             ; as are keywords
(assert (= ([10 20] 1) 20))            ; and tuples
(assert (raises? 'hash (fn [] {@[1] :bad})))  ; a mutable vector is not a valid key

;; --- dynamic hash-backed maps ---------------------------------------------
;;
;; A map with 32 entries is still compact; the 33rd distinct key promotes it.
;; Lookups, updates, deletions, and counts behave identically in both forms.
(let [m @{}]
  (each (fn [i] (put! m i (* i 10))) (range 32))
  (assert (= (len m) 32)))
(let [m @{}]
  (each (fn [i] (put! m i (* i 10))) (range 33))
  (assert (= (len m) 33))
  (assert (= (get m 0) 0))
  (assert (= (get m 32) 320)))

;; Updating an existing key keeps its original position.
(let [m @{:a 1 :b 2}]
  (put! m :a 9)
  (assert (= (keys m) '(:a :b)))
  (assert (= (repr m) "@{:a 9 :b 2}")))

;; Deleting then re-inserting appends the key, in both the compact and the
;; promoted form (the promoted form leaves a tombstone rather than shifting).
(let [m @{:a 1 :b 2}]
  (del! m :a)
  (put! m :a 3)
  (assert (= (keys m) '(:b :a))))
(let [m @{}]
  (each (fn [i] (put! m i i)) (range 35))
  (del! m 0)
  (put! m 0 :first)
  (assert (= (keys m) (concat (range 1 35) (list 0))))
  (assert (= (len m) 35))
  (assert (= (get m 0) :first)))

;; Lists are valid keys, validated recursively; mutable values nested inside a
;; list key are rejected. Supplying an invalid key to a lookup is not an error;
;; it simply cannot match and is treated as absent.
(assert (= (get {(list 1 (list 2 3)) :nested} (list 1 (list 2 3))) :nested))
(assert (raises? 'hash (fn [] {(list 1 @[2]) :bad})))
(assert (= (get {:a 1} [1]) nil))
(assert (= (contains? {:a 1} [1]) false))

;; Map equality is order-independent and unaffected by the representation.
(assert (= {:a 1 :b 2} {:b 2 :a 1}))
(assert (= (let [m @{}] (each (fn [i] (put! m i i)) (range 40)) m)
           (let [m @{}] (each (fn [i] (put! m (- 39 i) (- 39 i))) (range 40)) m)))

;; Buffers are mutable byte storage, built from integer/string bytes.
(let [b (buffer 1 2 3)]
  (assert (= (len b) 3))
  (put! b 0 255)
  (assert (= (get b 0) 255)))
(assert (= (len (buffer "abc")) 3))
(assert (= (buffer 1 2 3) (buffer 1 2 3)))

;; References: `gep` returns a mutable reference into a map entry or vector
;; slot. `deref` (or `@`) reads it; `set-ref!` writes through it, and
;; `swap!`/`inc!`/`dec!` update it by function application.
(let [m @{:a 1}]
  (set-ref! (gep m :a) 42)
  (assert (= (:a m) 42)))
(let [m @{:a 1}]
  (swap! (gep m :a) + 5)
  (assert (= (:a m) 6))
  (inc! (gep m :a))
  (assert (= (:a m) 7))
  (dec! (gep m :a))
  (assert (= (:a m) 6)))

;; Iteration uses an explicit iterator: `iter` returns an iterator (or nil when
;; empty), `deref` reads the current element, and `next` advances.
(assert (= (deref (iter [1 2 3])) 1))
(let [it (iter [1 2 3])
      acc nil]
  (while it
    (set! acc (cons (deref it) acc))
    (set! it (next it)))
  (assert (= (reverse acc) '(1 2 3))))

;; Iterating a map or struct yields `[key value]` pairs.
(assert (= (map (fn [pair] pair) {:a 1 :b 2}) '([:a 1] [:b 2])))
(assert (= (map (fn [pair] pair) @{:a 1 :b 2}) '([:a 1] [:b 2])))

;; `apply` spreads the elements of its list/vector arguments.
(assert (= (apply + (list 1 2 3)) 6))
(assert (= (apply list 1 2 [3 4]) '(1 2 3 4)))

;; `copy` is a shallow mutable copy; `deepcopy` recurses (and rejects cycles).
(let [origin @[1 2]
      c (copy origin)]
  (put! c 0 99)
  (assert (= origin @[1 2]))
  (assert (= c @[99 2])))
(assert (= (deepcopy {:a [1 2]}) {:a [1 2]}))

;; ---------------------------------------------------------------------------
;; 6. Special forms: if, do, let, while
;; ---------------------------------------------------------------------------
;;
;; The compiler owns a small set of special forms: `quote`, `quasiquote`, `if`,
;; `do`, `let`, `while`, `def`, `fn`, `defmacro`, `set!`, `try`, `return`, and
;; `ns`. Everything else is a function or a macro.

(assert (= (if true :yes :no) :yes))
(assert (= (if false :yes) nil))       ; no else branch yields nil
(assert (= (do 1 2 3) 3))
(assert (= (let [x 1 y (+ x 1)] (* x y)) 2))
(assert (= (let [x 1 x (+ x 1)] x) 2))  ; later bindings shadow earlier ones

;; `while` evaluates a body until its test is falsey and returns nil.
(let [i 0 acc nil]
  (while (< i 3)
    (set! acc (cons i acc))
    (set! i (+ i 1)))
  (assert (= (reverse acc) '(0 1 2))))

;; `set!` re-binds a local, an upvalue, or a Var.
(let [x 1]
  (set! x 2)
  (assert (= x 2)))

;; ---------------------------------------------------------------------------
;; 7. Functions, closures, and parameters
;; ---------------------------------------------------------------------------
;;
;; Functions are first-class lexical closures. Calls in tail position reuse the
;; frame, so deep tail recursion does not grow the stack.

(assert (= ((fn [x] (* x x)) 5) 25))
(assert (= ((fn [] 42)) 42))

;; Closures capture their environment by reference; `set!` on a captured binding
;; is visible to the enclosing scope.
(let [n 0
      inc-n (fn [] (set! n (+ n 1)) n)]
  (inc-n)
  (inc-n)
  (assert (= n 2)))

;; Named recursion via `defn`.
(defn factorial [n]
  (if (<= n 1) 1 (* n (factorial (- n 1)))))
(assert (= (factorial 5) 120))

;; Parameters are a single vector pattern. `&` collects the remaining arguments
;; as a list; `&opt` supplies optional positions with defaults, and an optional
;; extra name binds whether that position was present.
(assert (= ((fn [a b] (list a b)) 1 2) '(1 2)))
(assert (= ((fn [a & rest] (list a rest)) 1 2 3) '(1 (2 3))))
(assert (= ((fn [a &opt (b 10)] (list a b)) 1) '(1 10)))
(assert (= ((fn [a &opt (b 10)] (list a b)) 1 2) '(1 2)))
(assert (= ((fn [a &opt (b 10 present)] (list a b present)) 1) '(1 10 false)))
(assert (= ((fn [a &opt (b 10 present)] (list a b present)) 1 2) '(1 2 true)))

;; Arity is checked at call time.
(assert (raises? 'arity (fn [] ((fn [a b] a) 1))))

;; Parameters can be full patterns, destructuring their arguments.
(assert (= ((fn [[a b]] (+ a b)) [3 4]) 7))
(assert (= ((fn [{:keys [x y]}] (+ x y)) {:x 1 :y 2}) 3))

;; ---------------------------------------------------------------------------
;; 8. The pattern language
;; ---------------------------------------------------------------------------
;;
;; One pattern language is shared by `let`, function parameters, `if-let`,
;; `if-match`, `def`, and `catch`. A pattern is ordinary data.

;; Symbols bind; literals match with `=`.
(assert (= (let [x 5] x) 5))
(assert (raises? 'bind (fn [] (let [5 6] :ok))))
(assert (= (if-match [5 5] :yes :no) :yes))
(assert (= (if-match [5 6] :yes :no) :no))

;; Vector patterns are positional; `&` captures the tail; `&opt` gives
;; defaults.
(assert (= (let [[a b c] [1 2 3]] (list a b c)) '(1 2 3)))
(assert (= (let [[a & rest] [1 2 3]] (list a rest)) '(1 (2 3))))
(assert (= (let [[a &opt (b 9)] [1]] (list a b)) '(1 9)))

;; Map patterns bind fields; `:keys` is shorthand. A missing key uses its
;; default; a key present with value nil keeps nil.
(assert (= (let [{a :a b :b} {:a 1 :b 2}] (list a b)) '(1 2)))
(assert (= (let [{:keys [a b]} {:a 1 :b 2}] (list a b)) '(1 2)))
(assert (= (let [{:keys [(a 9)]} {}] a) 9))
(assert (= (let [{:keys [(a 9)]} {:a nil}] a) nil))

;; `cons` destructuring splits a list into head and tail.
(assert (= (let [(cons x y) '(1 2 3)] (list x y)) '(1 (2 3))))

;; `and`, `or`, `pred`, and `guard` combine patterns. `pred` applies a predicate
;; to the value; `guard` evaluates an expression in the binding scope.
(assert (= (let [(and (Int n) (guard (> n 0))) 5] n) 5))
(assert (= (let [(or (Int n) (String n)) "s"] n) "s"))
(assert (= (let [(pred (fn [x] (> x 10))) 11] :big) :big))
(assert (raises? 'bind (fn [] (let [(and (Int n) (guard (> n 0))) -1] n))))

;; Type-head patterns `(Type p)` match with `isa?` and then match `p`. With
;; several binding pairs, `if-match` destructures nested values left to right.
(assert (= (if-match [(Int n) 5] n :no) 5))
(assert (= (if-match [(Symbol s) 'x] s :no) 'x))
(assert (= (if-match [(Int a) 1 (Int b) 2] (+ a b) :no) 3))

;; Quasiquoted patterns bind unquote subvalues and splice tails.
(assert (= (let [`(a ,x) '(a 7)] x) 7))
(assert (= (let [`(a ,@rest) '(a 1 2 3)] rest) '(1 2 3)))

;; `if-let` is truthiness-based; `if-match` is match-failure-based. A binding
;; failure in `if-let` propagates, but `if-match` falls back.
(assert (= (if-let [x 5] x :no) 5))
(assert (= (if-let [x nil] x :no) :no))
(assert (= (if-match [[a b] [1 2]] (+ a b) :no) 3))
(assert (= (if-match [[a b] [1]] (+ a b) :no) :no))

;; `cond-match` and `cond-let` chain patterns/truthiness with a final else.
(assert (= (cond-match [(Int n) 5] (list :int n) :other) '(:int 5)))
(assert (= (cond-let [x 5] x :none) 5))

;; ---------------------------------------------------------------------------
;; 9. Macros and quasiquote
;; ---------------------------------------------------------------------------
;;
;; Macros are ordinary compile-time bindings and are unhygienic. `gensym` makes
;; fresh symbols and `with-gensyms` binds several.

(defmacro unless- [test & body]
  `(if ,test nil (do ,@body)))
(assert (= (unless- false :ran) :ran))
(assert (= (unless- true :ran) nil))

;; `gensym` avoids capturing a user binding.
(defmacro twice [expr]
  (let [x (gensym "x")]
    `(let [,x ,expr] (+ ,x ,x))))
(assert (= (twice 3) 6))

;; `with-gensyms` binds several fresh symbols at once.
(defmacro sum-of [a b]
  (with-gensyms [x y]
    `(let [,x ,a ,y ,b] (+ ,x ,y))))
(assert (= (sum-of 1 2) 3))

;; A macro can expand to a sequence of mutations.
(defmacro swap-values [a b]
  (let [tmp (gensym "tmp")]
    `(let [,tmp ,a] (set! ,a ,b) (set! ,b ,tmp))))
(let [x 1 y 2]
  (swap-values x y)
  (assert (= (list x y) '(2 1))))

;; `comment` is a macro that expands to `nil`; its arguments are read but never
;; evaluated, so unresolved symbols and side-effecting forms are harmless.
(assert (= (comment) nil))
(assert (= (comment (+ 1 2) undefined-symbol) nil))
(assert (= (macroexpand-1 '(comment (+ 1 2))) nil))
(let [x 1]
  (comment (set! x 2) undefined-symbol)
  (assert (= x 1)))

;; `macroexpand-1` expands one step; `macroexpand` expands fully. Only macro
;; calls expand.
(assert (= (macroexpand-1 '(unless- true :x)) '(if true nil (do :x))))
(assert (= (macroexpand '(unless- true :x)) '(if true nil (do :x))))
(assert (= (macroexpand '(+ 1 2)) '(+ 1 2)))

;; `resolve` returns the Var a symbol resolves to (or nil); `deref` reads a
;; resolved Var's root value. `qualify-symbol` returns its fully-qualified name
;; where possible.
(assert (= (some? (resolve 'factorial)) true))
(assert (= (resolve 'no-such-name-here) nil))
(assert (= (deref (resolve 'factorial)) factorial))
(assert (= ((deref (resolve 'car)) '(1 2)) 1))
(assert (= (resolve 'if) nil))        ; special forms are not Vars
(assert (= (some? (resolve 'when)) true))  ; macros are Vars
(assert (= (resolve 'resolve-symbol) nil)) ; the old name is gone

;; Wrong arity raises `arity`; a non-symbol argument raises `type`.
(assert (= (try (resolve) (catch e (ex-kind e))) 'arity))
(assert (= (try (resolve 'a 'b) (catch e (ex-kind e))) 'arity))
(assert (= (try (resolve "x") (catch e (ex-kind e))) 'type))
(assert (= (try (qualify-symbol) (catch e (ex-kind e))) 'arity))
(assert (= (try (qualify-symbol 'a 'b) (catch e (ex-kind e))) 'arity))
(assert (= (try (qualify-symbol 1) (catch e (ex-kind e))) 'type))

;; Natives raise `arity` for a wrong argument count rather than a semantic
;; kind, and no longer silently ignore extra arguments. (Macro arity errors
;; happen at expansion time and are not catchable here.)
(assert (= (try (macroexpand-1) (catch e (ex-kind e))) 'arity))
(assert (= (try (macroexpand-1 'a 'b 'c) (catch e (ex-kind e))) 'arity))
(assert (= (try (slice) (catch e (ex-kind e))) 'arity))
(assert (= (try (slice @[1] 0 1 2) (catch e (ex-kind e))) 'arity))
(assert (= (try (throw) (catch e (ex-kind e))) 'arity))
(assert (= (try (eval 'a 'user 'extra) (catch e (ex-kind e))) 'arity))
(assert (= (try (format) (catch e (ex-kind e))) 'arity))

;; Built-in callables (keywords, maps, vectors, tuples, type descriptors) also
;; take exactly one argument.
(assert (= (try (:k) (catch e (ex-kind e))) 'arity))
(assert (= (try ({:a 1}) (catch e (ex-kind e))) 'arity))
(assert (= (try (@[1 2]) (catch e (ex-kind e))) 'arity))
(assert (= (try ([1 2]) (catch e (ex-kind e))) 'arity))
(assert (= (try ({:a 1} :a :b) (catch e (ex-kind e))) 'arity))
(assert (= (try (Vector) (catch e (ex-kind e))) 'arity))

;; ---------------------------------------------------------------------------
;; 10. Protocols
;; ---------------------------------------------------------------------------
;;
;; Protocols are sets of named methods; `extend-type` registers an
;; implementation for a type. A method may carry a default implementation that
;; other methods of the same protocol can call.

(defprotocol Greeter
  (greet [self])
  (greet-loud [self] (str (greet self) "!")))

(deftype Dog [name])
(extend-type Dog Greeter
  (greet [self] (str "woof from " (:name self))))

(assert (= (greet (Dog {:name "Rex"})) "woof from Rex"))
(assert (= (greet-loud (Dog {:name "Rex"})) "woof from Rex!"))
(assert (= (protocol? Greeter) true))

;; Built-in protocols unify ordinary operations: `Equatable`, `Comparable`,
;; `Arithmetic`, `Indexable`, `Sized`, `Iterable`, `Iterator`, `Invokable`,
;; `Showable`, and `Sliceable`. A user type may implement them, but built-in
;; types stay on the fast path and cannot be overridden.
(deftype Temp [celsius])
(extend-type Temp Showable
  (repr [self] (str "#<Temp " (:celsius self) "C>"))
  (str [self] (str (:celsius self) "C")))
(assert (= (repr (Temp {:celsius 20})) "#<Temp 20C>"))
(assert (= (str (Temp {:celsius 20})) "20C"))

;; A user type can implement `Invokable` to become callable.
(deftype Doubler [])
(extend-type Doubler Invokable
  (invoke [self x] (* 2 x)))
(assert (= ((Doubler {}) 21) 42))

;; `Equatable`/`equal`, `Comparable`/`cmp`, and `Arithmetic`/`add`, ... let a
;; user type participate in `=`, `<`, and `+` (for non-built-in operand types).
(deftype Vec2 [x y])
(extend-type Vec2 Equatable
  (equal [self other]
    (and (= (:x self) (:x other)) (= (:y self) (:y other)))))
(extend-type Vec2 Comparable
  (cmp [self other] (if (< (:x self) (:x other)) -1 1)))
(extend-type Vec2 Arithmetic
  (add [self other] (Vec2 {:x (+ (:x self) (:x other))
                           :y (+ (:y self) (:y other))})))
(assert (= (= (Vec2 {:x 1 :y 2}) (Vec2 {:x 1 :y 2})) true))
(assert (= (< (Vec2 {:x 1}) (Vec2 {:x 2})) true))
(assert (= (:x (+ (Vec2 {:x 1 :y 2}) (Vec2 {:x 3 :y 4}))) 4))

;; `Indexable`, `Sized`, `Iterable`, `Iterator`, and `Sliceable` cover the
;; collection operations.
(deftype Slice [items])
(extend-type Slice Sliceable
  (slice [self start end]
    (Vector (map (fn [x] x) (slice (:items self) start end)))))
(assert (= (slice (Slice {:items [1 2 3 4]}) 1 3) @[2 3]))

;; `Iterator` provides `deref` (the current element) and `next` (advance).
(deftype Once [value])
(extend-type Once Iterator
  (deref [self] (:value self))
  (next [self] nil))
(assert (= (deref (Once {:value 7})) 7))
(assert (= (next (Once {:value 7})) nil))

;; ---------------------------------------------------------------------------
;; 11. Type descriptors and records
;; ---------------------------------------------------------------------------
;;
;; `deftype` creates a nominal type descriptor with optional fixed fields and a
;; single parent. Invoking a descriptor (exactly one argument) is `Type/new`:
;; for a user type it builds a record from a map-like value (or returns an
;; exact-descriptor instance unchanged); for a built-in it converts.

(deftype Point [x y])
(deftype Point3 Point [z])

(assert (= (type-name Point) 'Point))
(assert (= (type-name (type (Point {:x 1 :y 2}))) 'Point))
(assert (= (:x (Point {:x 1 :y 2})) 1))
(assert (= (record? Point) false))
(assert (= (record? (Point {:x 1 :y 2})) true))

;; `isa?` (and its native cousin `type-isa?`) checks a value against a type
;; descriptor, walking the parent chain. Relating two *descriptors* is done
;; with an explicit hierarchy (see §16).
(assert (= (type-isa? (Point3 {:x 1 :y 2 :z 3}) Point) true))
(assert (= (:x (Point3 {:x 1 :y 2 :z 3})) 1))
(assert (= (:z (Point3 {:x 1 :y 2 :z 3})) 3))

;; Records compare structurally by descriptor and field values.
(assert (= (Point {:x 1 :y 2}) (Point {:x 1 :y 2})))
(assert (not= (Point {:x 1 :y 2}) (Point {:x 1 :y 3})))

;; Fields are fixed: `put!` accepts a known field and rejects an unknown one.
(let [p (Point {:x 1 :y 2})]
  (put! p :x 9)
  (assert (= (:x p) 9))
  (assert (raises? 'put (fn [] (put! p :nope 1)))))

;; Type metadata is user data.
(set-type-meta! Point {:doc "a 2D point"})
(assert (= (:doc (type-meta Point)) "a 2D point"))

;; Built-in descriptors are Vars in `langsam.core`; invoking them converts.
(assert (= (Int 3.7) 3))
(assert (= (Float 2) 2.0))
(assert (= (String 42) "42"))
(assert (= (Char 65) #\A))
(assert (= (Boolean 0) true))
(assert (= (Symbol "s") 's))
(assert (= (Keyword "k") :k))
(assert (= (Vector '(1 2)) @[1 2]))
(assert (raises? 'cast (fn [] (Int "not-a-number"))))

;; ---------------------------------------------------------------------------
;; 12. Exceptions, unwinding, and early return
;; ---------------------------------------------------------------------------
;;
;; An exception is a first-class `Exception` wrapping an arbitrary payload. The
;; payload is conventionally a cons `(kind . detail)`. `throw` raises a value;
;; `raise` builds `(cons kind (format ...))`; `catch` binds the payload.

(assert (= (try (throw 'boom) (catch e e)) 'boom))
(assert (= (try (throw '(oops . "boom")) (catch (cons k m) (list k m)))
           '(oops "boom")))
(assert (= (try (raise 'my-error "code %s" 42) (catch e (ex-message e)))
           "code 42"))
(assert (= (try (raise 'my-error "x") (catch e (ex-kind e))) 'my-error))

;; Rust-originated failures are catchable and carry a `(kind . message)`
;; payload.
(assert (= (try (get 5 0) (catch e (ex-kind e))) 'get))
(assert (= (try (/ 1 0) (catch e (ex-kind e))) 'div))

;; Catch clauses are patterns, tried in order; an unmatched exception
;; propagates.
(assert (= (try (throw 5) (catch (Int n) (list :int n)) (catch e :other))
           '(:int 5)))
(assert (= (try (throw 's) (catch (Int n) :int) (catch (Symbol s) (list :sym s)))
           '(:sym s)))
(assert (= (try (try (throw 'inner) (catch e (throw (cons 'wrapped e))))
                (catch e e))
           '(wrapped . inner)))

;; `finally` runs on normal completion, on throw, and on early `return`; a
;; throw or return inside `finally` overrides the pending action.
(let [log ""]
  (try
    (try (throw 'x) (finally (set! log (str log "a"))))
    (catch e (set! log (str log "b")))
    (finally (set! log (str log "c"))))
  (assert (= log "abc")))

(assert (= ((fn [] (try (return 1) (finally :f)))) 1))
(assert (= ((fn [] (try (return 1) (finally (return 2))))) 2))
(assert (= ((fn [] (try (throw 'x) (catch e (return :caught)) (finally nil)))) :caught))

;; `assert` raises kind `assert` with the source form (or a supplied message).
(assert (= (try (assert (= 1 2)) false (catch e (= (ex-kind e) 'assert))) true))
(assert (= (try (assert false "custom") (catch e (ex-message e))) "custom"))

;; `Exception` values are first-class and `deref` unwraps them.
(assert (= (deref (Exception :payload)) :payload))
(assert (= (try (throw (Exception :p)) (catch e e)) :p))

;; ---------------------------------------------------------------------------
;; 13. eval and gc
;; ---------------------------------------------------------------------------
;;
;; `eval` runs the same read/expand/compile/execute path, in the current
;; namespace or a supplied one. Lexical locals are not visible to it.

(assert (= (eval '(+ 1 2)) 3))
(def an-answer 42)
(assert (= (eval 'an-answer) 42))
(assert (= (try (eval '(throw 'deep)) (catch e e)) 'deep))
(assert (raises? 'syntax (fn [] (eval 'definitely-unbound))))

;; `(gc)` requests a collection and returns the number of objects reclaimed.
(assert (integer? (gc)))

;; ---------------------------------------------------------------------------
;; 14. Namespaces and modules
;; ---------------------------------------------------------------------------
;;
;; Namespaces hold Vars. `require` loads an embedded module once and returns its
;; namespace; `ns` is a compile-time directive that switches namespace and
;; processes `:require` specs. Evaluation advances by top-level form, so a
;; runtime `in-ns`/`alias`/`refer` affects the forms that follow.

(require 'langsam.multimethod :refer '[make-hierarchy])
(assert (= (type (make-hierarchy)) (type @{})))

;; Requiring the same module again returns the cached namespace.
(assert (= (require 'langsam.schema) (require 'langsam.schema)))
(assert (raises? 'require (fn [] (require 'no.such.module))))

;; `ns` switches namespace and installs `:as` aliases, `:refer`red names, and
;; `:rename`d refers for the forms that follow.
(ns core-test-ns
  (:require [langsam.schema :as schema :refer [valid?]]))
(assert (= (schema/validate Int 1) 1))
(assert (= (valid? Int 1) true))

(ns core-test-rename
  (:require [langsam.schema :rename {validate check-valid}]))
(assert (= (check-valid Int 2) 2))

;; `alias` and `refer` are the programmatic equivalents.
(in-ns 'core-test-alias)
(alias 'schema 'langsam.schema)
(refer 'langsam.schema 'validate)
(assert (= (schema/valid? Int 1) true))
(assert (= (validate Int 2) 2))

;; A symbol's written namespace is preserved verbatim (aliases are not resolved
;; at read time), while `qualify-symbol` resolves the alias to a full name.
(assert (= (symbol-namespace 'schema/validate) "schema"))
(assert (= (symbol-name 'schema/validate) "validate"))
(assert (= (qualify-symbol 'schema/validate) 'langsam.schema/validate))

;; `in-ns` switches back at runtime; the next top-level form compiles in `user`.
(in-ns 'user)
(assert (= (in-ns 'user) (in-ns 'user)))

;; ---------------------------------------------------------------------------
;; 15. The core library
;; ---------------------------------------------------------------------------
;;
;; `langsam.core` is an embedded library loaded at startup. It provides
;; predicates, short-circuit control, threading, and sequence helpers.

;; Predicates.
(assert (= (nil? nil) true))
(assert (= (some? false) true))
(assert (= (integer? 1) true))
(assert (= (integer? 1.0) false))
(assert (= (number? 1.5) true))
(assert (= (string? "s") true))
(assert (= (keyword? :k) true))
(assert (= (vector? @[1]) true))
(assert (= (tuple? [1]) true))
(assert (= (map? @{}) true))
(assert (= (struct? {}) true))
(assert (= (cons? '(1)) true))
(assert (= (function? (fn [] 1)) true))

;; Short-circuit `and`/`or`, and `when`/`unless`/`cond`/`case`.
(assert (= (and 1 2 3) 3))
(assert (= (and 1 nil 3) nil))
(assert (= (or nil 2 3) 2))
(assert (= (or nil false) false))     ; the last falsey value
(assert (= (when true :yes) :yes))
(assert (= (when false :yes) nil))
(assert (= (unless false :no) :no))
(assert (= (cond false :a true :b :else :c) :b))
(assert (= (case 2 1 :one 2 :two :other) :two))
(assert (= (case 9 1 :one :other) :other))

;; Threading macros.
(assert (= (-> 5 (+ 1) (* 2)) 12))
(assert (= (->> [1 2 3] (map (fn [x] (* x 2)))) '(2 4 6)))
(assert (= (as-> 5 v (+ v 1) (* v 2)) 12))
(assert (= (doto @[1 2 3] (put! 0 9)) @[9 2 3]))  ; calls then returns the value

;; The binding conveniences build on `if-let`/`if-match` and `while`.
(assert (= (when-let [x 5] x) 5))
(assert (= (when-let [x nil] x) nil))
(assert (= (when-match [[a b] [1 2]] (+ a b)) 3))
(assert (= (cond-let [x 5] x :none) 5))
(let [i 0]
  (while-let [x (if (< i 3) i nil)]
    (set! i (+ i 1)))
  (assert (= i 3)))
(let [items [1 2 3] total 0]
  (while-match [[first & rest] items]
    (set! total (+ total first))
    (set! items rest))
  (assert (= total 6)))

;; `qualify-symbol` returns a symbol's fully-qualified name (or the symbol
;; unchanged); `type?` detects type descriptors.
(assert (= (qualify-symbol 'factorial) 'user/factorial))
(assert (= (type? Point) true))
(assert (= (type? 1) false))

;; Numeric and identity helpers.
(assert (= (identity :x) :x))
(assert (= (min 3 1 2) 1))
(assert (= (max 3 1 2) 3))
(assert (= (member? 2 [1 2 3]) true))

;; Sequence helpers are eager and build lists.
(assert (= (count [1 2 3]) 3))
(assert (= (map (fn [x] (* x x)) [1 2 3]) '(1 4 9)))
(assert (= (filter (fn [x] (> x 1)) [1 2 3]) '(2 3)))
(assert (= (reduce (fn [x acc] (+ x acc)) 0 [1 2 3]) 6))
(assert (= (some (fn [x] (> x 2)) [1 2 3]) true))
(assert (= (every (fn [x] (> x 0)) [1 2 3]) true))
(assert (= (concat [1 2] [3 4]) '(1 2 3 4)))
(assert (= (reverse [1 2 3]) '(3 2 1)))
(assert (= (sort [3 1 2]) '(1 2 3)))
(assert (= (range 4) '(0 1 2 3)))
(assert (= (range 2 5) '(2 3 4)))
(assert (= (keys {:a 1 :b 2}) '(:a :b)))
(assert (= (vals {:a 1 :b 2}) '(1 2)))

;; `for` is a side-effecting loop macro (it returns nil); `each` applies a
;; function for its side effects.
(let [acc nil]
  (for [x [1 2] y [10 20]]
    (set! acc (cons (list x y) acc)))
  (assert (= (reverse acc) '((1 10) (1 20) (2 10) (2 20)))))
(let [acc nil]
  (each (fn [x] (set! acc (cons x acc))) [1 2 3])
  (assert (= (reverse acc) '(1 2 3))))

;; `declare` forward-declares names; `def-` defines a private Var; `defrecord`
;; is a convenience alias for `deftype`.
(declare later-defined)
(defn later-defined [] :later)
(assert (= (later-defined) :later))
(defrecord Pair [a b])
(assert (= (:a (Pair {:a 1 :b 2})) 1))

;; ---------------------------------------------------------------------------
;; 16. Multimethods, hierarchies, and schemas
;; ---------------------------------------------------------------------------
;;
;; These are library modules (`langsam.multimethod`, `langsam.schema`) referred
;; into core.

;; Hierarchies relate arbitrary dispatch values; `isa?` also understands type
;; descriptors and identity.
(def h (make-hierarchy))
(derive h :dog :animal)
(derive h :animal :creature)
(assert (= (isa? h :dog :animal) true))
(assert (= (isa? h :dog :creature) true))
(assert (= (isa? h :cat :animal) false))
(assert (= (isa? 5 Int) true))

;; Multimethods dispatch on a function's result: the exact value, then
;; ancestors via the hierarchy, then `:default`. Methods may be keyed by type
;; descriptors, with an explicit hierarchy expressing the type tree.
(deftype Node [])
(deftype IntLit Node [value])
(deftype VarRef Node [name])
(def node-hierarchy (make-hierarchy))
(derive node-hierarchy IntLit Node)
(derive node-hierarchy VarRef Node)

(defmulti emit (fn [node] (type node)) node-hierarchy)
(defmethod emit IntLit [n] (str "const " (:value n)))
(defmethod emit VarRef [n] (str "load " (:name n)))
(defmethod emit Node [n] "unknown-node")

(assert (= (emit (IntLit {:value 7})) "const 7"))
(assert (= (emit (VarRef {:name 'x})) "load x"))
(assert (raises? 'invoke (fn [] (emit :not-a-node))))  ; no matching method

;; A multimethod with `:default`; redefining a method invalidates its cache.
(defmulti describe (fn [x] (type x)))
(defmethod describe Int [x] :int)
(defmethod describe :default [x] :other)
(assert (= (describe 1) :int))
(assert (= (describe "s") :other))
(defmethod describe Int [x] :still-int)
(assert (= (describe 1) :still-int))

;; When several ancestors match without a preference, dispatch is ambiguous and
;; raises; `prefer-method` resolves it. `add-method` is the primitive under
;; `defmethod`.
(def h2 (make-hierarchy))
(derive h2 :a :x)
(derive h2 :a :y)
(defmulti pick (fn [v] v) h2)
(defmethod pick :x [v] :x)
(defmethod pick :y [v] :y)
(assert (raises? 'invoke (fn [] (pick :a))))
(prefer-method pick :x :y)
(assert (= (pick :a) :x))
(add-method pick :z (fn [v] :z))
(assert (= (pick :z) :z))

;; Schemas validate and coerce ordinary data. Failures name the location and
;; reason.
(assert (= (validate Int 5) 5))
(assert (= (validate [:vector Int] [1 2 3]) [1 2 3]))
(assert (= (valid? [:or Int String] "x") true))
(assert (= (coerce Int "42") 42))
(assert (= (coerce [:vector Int] ["1" "2"]) [1 2]))
(assert (= (coerce [:map [:age Int]] {:age "7"}) {:age 7}))
(assert (= (try (validate [:map [:age Int]] {:age "old"}) false
                (catch e (ex-message e)))
           "at :age: expected Int, got String"))

;; ---------------------------------------------------------------------------
;; Done
;; ---------------------------------------------------------------------------
;;
;; If every assertion above held, Langsam behaved exactly as documented.

:core-test-passed
