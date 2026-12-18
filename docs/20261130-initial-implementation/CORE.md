# Langsam Core Reference

This file documents the language surface implemented so far. It is grown phase
by phase; entries are marked with the phase that introduced them. See
`PLAN.md` for the target surface and `PHASES.md` for what is deferred.

For an executable, literate tour of the whole surface, read and run
`tests/core_test.l` (`cargo run -- tests/core_test.l`). It is the best single
description of what Langsam is today.

## Runtime values

`nil`, `Boolean`, `Int` (i64, wrapping), `UInt` (u64, wrapping), `Float` (f64),
`Char`, `String`, `Buffer`, symbols, keywords, cons lists, tuples, structs,
vectors, maps, functions, Vars, and namespaces. P8 adds `VectorSlice`/
`StringSlice` (shared views), `Reference` (a mutable slot), and `Iterator`.
P9/P10 add `Type` descriptors, `Protocol`/`Method`, and `Record` instances.
Exceptions are P12. P18 splits immutable `Tuple`/`Struct` from mutable
`Vector`/`Map`; mutability is part of type identity and equality.

Only `nil` and `false` are falsey; every other value (including `0`, `0.0`,
`""`, `[]`, `{}`) is truthy.

## Reader literals

- `nil`, `true`, `false` (P3)
- integers: decimal, `0x`/`0o`/`0b`, optional `u`/`U` suffix for `UInt`
- floats: `1.5`, `1e3`, `1.5e-3`
- strings `"..."` with escapes `\a \b \f \n \r \t \v \xHH \u{...} \" \\`
- chars `#\a`, `#\newline`, `#\space`, `#\tab`, `#\return`, `#\backspace`,
  `#\formfeed`, `#\nul`, `#\u{...}`
- keywords `:name`, `:ns/name`, `::name`, `::alias/name`
- symbols are taken verbatim; `namespace/name` is a qualified symbol
  (structured namespace/name components since the 20261218 milestone)
- quote sugar `'x` `` `x `` `,x` `,@x`, deref sugar `@x`
- lists `(...)` (including dotted `(a . b)`)
- tuples `[...]` (immutable) and vectors `@[...]` (mutable)
- structs `{k v ...}` (immutable) and maps `@{k v ...}` (mutable); `@` before
  any other expression still reads as deref sugar

## Special forms (P5)

| Form | Meaning |
|---|---|
| `(quote x)` | Return `x` unevaluated. |
| `(quasiquote t)` | Build `t`, evaluating `(unquote e)` and splicing `(unquote-splicing e)` (see below). |
| `(if c t)` / `(if c t e)` | Evaluate `c`; if truthy evaluate `t`, else `e` (or `nil`). |
| `(do body...)` | Evaluate in order; the last value is the result. |
| `(while c body...)` | Loop while `c` is truthy; returns `nil`. |
| `(let [pat expr ...] body...)` | Sequential bindings; each `expr` can see earlier bindings. Patterns may be symbols, literals, tuples, or type heads. |
| `(if-let [pat expr ...] then else?)` | Evaluate each `expr`; a falsey value runs `else`; otherwise bind the pattern (a binding failure aborts). |
| `(if-match [pat expr ...] then else?)` | Like `if-let`, but a pattern match failure runs `else`. |
| `(def name expr)` | Define/update a Var in the current namespace; returns the value. |
| `(fn [params...] body...)` | Create a closure. Parameters are patterns; a trailing `& rest` binds the remaining arguments as a list. |
| `(defmacro name [params...] body...)` | Define a compile-time macro (see below). An optional docstring may follow the name. |
| `(try body* (catch pattern handler*)* (finally body*)?)` | Evaluate `body`; a raised exception is matched against the `catch` patterns in order; `finally` runs on every exit path (P12). |
| `(return value?)` | Return from the enclosing function, running any enclosing `finally` first (P12). |
| `(ns name (:require spec...))` | Create/switch to a namespace and process `:require` clauses (P13). |

`defn`/`defn-` are **native macros** (P7, per D6) over `def` + `fn`; they
support an optional docstring and, for `defn-`, the private convention.

## Exceptions and control flow (P12)

An exception is a first-class `Exception` value wrapping an arbitrary
`payload`. The payload is conventionally a cons `(kind . detail)`, where `kind`
is a `Symbol` (or `Keyword`).

| Form | Meaning |
|---|---|
| `(throw x)` | Raise `x`; an `Exception` is rethrown, any other value becomes the payload. |
| `(raise kind fmt & args)` | Throw `(cons kind (format fmt args...))`. |
| `(ex-kind payload)` | `(car payload)` when it is a cons with a symbol/keyword car, else `nil`. |
| `(ex-message payload)` | The cdr of a cons payload, else `nil`. |
| `(Exception x)` | Construct a first-class exception wrapping `x` (`deref` unwraps it). |
| `(assert condition)` / `(assert condition message)` | Macro: raise kind `assert` when falsey. |
| `(eval form)` / `(eval form namespace)` | Read → macroexpand → compile → execute `form`; the namespace is the current one or the given namespace/symbol/keyword. |
| `(gc)` | Run a collection; returns the number of freed objects. |

```lisp
(try body*
     (catch pattern handler*)*
     (finally body*)?)
```

- `catch` clauses are tried in order against the exception payload; the first
  matching pattern binds and runs its handlers. If none match, the exception
  propagates.
- `finally` runs on every exit: normal completion, `throw`, and `return`.
- A `throw` or `return` inside a `finally` overrides the pending action.
- Rust-originated failures (`get`, `cast`, `div`, …) are catchable and carry a
  `(kind . message)` payload.
- Lexical locals are **not** visible to `eval`; only Var/namespace bindings are.
  `eval` runs on the same read/expand/compile/execute path as top-level code.

## Modules and namespaces (P13)

Modules are embedded in the binary and loaded by Rust (D10). A module is
resolved by name from the embedded registry, compiled once, cached, and loaded
into a namespace.

| Form | Meaning |
|---|---|
| `(require name :as a :refer [n...] :rename {old new})` | Load `name` (or return the cached namespace) and install an alias/refers. Symbols must be quoted in function position. |
| `(ns name (:require spec...))` | Compile-time directive: switch to `name` and process `:require` specs. |
| `(in-ns name)` | Create/switch the current namespace. |
| `(alias alias target)` | Alias a namespace in the current namespace. |
| `(refer target name...)` | Refer Vars from a namespace into the current namespace. |

A `:require` spec is a bare `module` symbol or a tuple
`[module :as alias :refer [names] :rename {old new}]`. Requiring the same module
twice returns the cached namespace; a cyclic chain raises kind `require`
(`cyclic require: a -> b -> a`); an unknown module raises `require`
(`module not found: X`). Evaluation advances by top-level form (C
read-eval-print style), so `ns`, `in-ns`, `alias`, and `refer` affect the forms
that follow within one source, module, or REPL session.

## The core library (P13)

`src/core.l` is embedded and loaded into `langsam.core` at VM startup, so its
bindings are available unqualified everywhere. It provides (D6):

- predicates: `nil? some? boolean? integer? uint? float? string? char?
  symbol? keyword? cons? vector? map? buffer? function? number?`;
- short-circuit `and`/`or`, `when`/`unless`/`cond`/`case`;
- threading `-> ->> as-> doto`;
- `identity`, `min`, `max`, `member?`;
- collections: `count map filter reduce each some every concat sort keys vals
  range for`;
- `declare`, `def-`, `defrecord`.

## CLI and REPL (P13)

| Invocation | Behavior |
|---|---|
| no arguments | REPL: read and evaluate complete top-level forms as lines arrive, printing `repr` of each result and reporting errors without ending the session; an incomplete trailing form is buffered (an unterminated form is `Error::Incomplete`). |
| `-e EXPR` | Evaluate and print; exit 0, or 1 on an uncaught exception. |
| `SCRIPT` | Read a host file and execute it (a CLI concern; Langsam has no filesystem API); exit 0, or 1 on an uncaught exception. |
| `--dump-bytecode` | Compile without executing, printing the disassembly. |

## Multimethods and hierarchies (P14)

A hierarchy is a mutable map `{child [parent...]}`; multimethods carry their
own hierarchy (no global mutable hierarchy).

| Form | Meaning |
|---|---|
| `(make-hierarchy)` | An empty hierarchy. |
| `(derive h child parent)` | Record a derivation in `h`; returns `h`. |
| `(isa? x y)` / `(isa? h x y)` | Type check / hierarchy-aware check (identity, derivation, or type). |
| `(defmulti name dispatch &opt hierarchy)` | Define a multimethod. |
| `(defmethod name dispatch-value [args] body)` | Attach an implementation. |
| `(prefer-method mm a b)` | Prefer `a` over `b` when both match. |
| `(multimethod? x)` | True for a multimethod. |

Dispatch order: the exact dispatch value, then ancestors via `isa?`, then
`:default`. Multiple ancestor matches raise `invoke` `ambiguous dispatch: ...`
unless a preference resolves them. `add-method`/`prefer-method` clear the
resolve cache. Dispatch values may be composite (e.g. vectors).

`isa?` is a library function over the native `type-isa?`; `type-isa?` is the
plain type-descriptor check used by the core predicates and type-head patterns.

## Schemas (P14)

Schemas are ordinary data validated/coerced by `langsam.schema`:

| Schema | Meaning |
|---|---|
| `T` | A type descriptor (`Int`, `String`, `Point`, ...). |
| `[:vector S]` | Every element satisfies `S`. |
| `[:map [:k S] ...]` | Each present field satisfies its `S`. |
| `[:or S ...]` | Satisfies at least one. |
| `[:enum v ...]` | Is one of the listed values. |

`(validate schema value)` returns the value or raises kind `schema` naming the
location and reason (e.g. `at :age: expected Int, got String`); `(valid? schema
value)` is the boolean form. `(coerce schema value)` applies the documented
rules — a type descriptor converts through `Type/new`, `:or` tries alternatives
in order, `:vector`/`:map` coerce their elements/fields, and `:enum` only
validates.

## Compiler intrinsics (P5)

These are currently recognized by name in operator position and compile to
specialized opcodes; they become core natives/protocols in later phases.

- `(+ a b ...)`, `(- a b ...)`, `(* a b ...)`, `(/ a b ...)`, `(mod a b)`
- `(= a b ...)`, `(not= a b ...)`
- `(< a b)`, `(<= a b)`, `(> a b)`, `(>= a b)`
- `(not x)`

Arithmetic follows D4: `Int`/`UInt` wrap, mixed numeric types promote to
`Float`, `Int`/`UInt` mixing raises `cast`, and division/modulo by zero raises
`div`/`mod`. Non-numeric operands reach the `protocol` fallback (P9).

## Patterns (P6/P11)

A pattern is ordinary data. It is shared by `let`, `fn` parameters, `if-let`,
`if-match`, `def`, and (in P12) `catch` clauses.

| Pattern | Meaning |
|---|---|
| `sym` | Bind `sym` to the value (`_` is an ordinary symbol, not a wildcard). |
| `nil`, `true`, `false`, number, `Char`, `String`, `Keyword` | Literal match with `=`. |
| `[p0 p1 ...]` | Sequence pattern (positional). |
| `[p0 p1 & rest]` | Bind `rest` to the remaining elements as a list. |
| `[p0 &opt (p1 default) (p2 default flag)]` | Optional positions; a missing position uses its default, and `flag` (if given) binds whether the position was present. |
| `{pat key}` | Map pattern: bind `pat` to `(get rhs key)`. |
| `{:keys [a (b default)]}` | Keyword shorthand: look up `:a`/`:b`; a missing key uses its default. |
| `(cons p0 p1 ...)` | Cons destructuring: `p0` gets `car`, then each `cdr`, the last taking the tail. |
| `(and p0 p1 ...)` | All patterns must match the same value. |
| `(or p0 p1 ...)` | First matching branch wins; its bindings are visible to the enclosing scope. |
| `(pred f)` | `(f value)` must be truthy. |
| `(guard expr)` | `expr` is evaluated in the binding scope and must be truthy. |
| `(Type p)` | Type-head pattern: `(isa? value Type)`, then match `p`. |
| `(quote x)` / `'x` | Literal match against `x`. |
| `` `(a ,p ,@rest) `` | Quasiquoted pattern: `,p` binds a subvalue, `,@rest` binds the remaining tail. |

Rules:

- Tuple and quasiquoted patterns consume the value as a sequence (`nil`, a
  proper list, a tuple, a vector, or a vector slice). A non-sequence or too few
  elements fails the match.
- `&opt` defaults and `:keys` defaults are evaluated in the binding scope and
  can reference earlier bindings in the same pattern.
- `:keys` uses exact map presence (a present `nil` does not use the default);
  for non-map associatives presence is inferred from a non-`nil` `get`.
- A map pattern requires an associative rhs (`associative?`); otherwise it is a
  bind failure.
- Extra elements are ignored unless captured with `&`.
- A binding failure in `let`/`fn`/`def` aborts with a `bind` error (real
  exceptions are P12); `if-match` runs its else branch; `if-let` aborts on a
  binding failure but runs else on a falsey value.

### Function parameters

`fn`/`defn` parameters are a single tuple pattern bound against the argument
list:

```lisp
(fn [x y &opt (z (+ x y)) & rest] ...)
```

- A function with only required parameters binds them directly to registers
  (no allocation).
- A function with `&opt`/`&` receives its arguments packed into a list and binds
  the parameter tuple as a pattern; the arity must be in
  `required..=required+optional` (or `>= required` with `&`).

### Binding wrappers

`when-let`, `while-let`, `when-match`, `while-match`, `cond-let`, and
`cond-match` are macros over `if-let`/`if-match`/`while`.

## Macros (P7)

Macros are compile-time bindings and are intentionally unhygienic. `defmacro`
compiles the macro function and installs it immediately, so later forms in the
same compilation unit can use it.

| Form | Meaning |
|---|---|
| `(defmacro name [params...] body...)` | Define a macro in the current namespace. |
| `(gensym)` / `(gensym prefix)` | Return a fresh symbol (default prefix `G`; `prefix__N`). |
| `(with-gensyms [a b ...] body...)` | Macro: expand to `(let [a (gensym "a") ...] body...)`. |
| `(macroexpand-1 form)` / `(macroexpand form)` | Expand one step / fully, using the current namespace. |
| `(macroexpand-1 form ns)` | As above with an explicit namespace. |
| `(qualify-symbol sym)` | Fully-qualified symbol (`ns/name`) for the Var `sym` resolves to, else `sym`. |
| `(resolve sym)` | The Var `sym` resolves to in the current namespace, or `nil`. |

Expansion order: the compiler checks a list head for a macro **before**
special-form dispatch, recursively compiling the expansion until the head is no
longer a macro. Patterns are data, so macro expansion does not descend into
`let`/`fn` patterns; a macro used as a binding *value* expands when that value
is compiled. A macro that keeps expanding (e.g. to itself) is stopped with a
`syntax` error after 200 levels. Macros cannot capture enclosing local
bindings.

## Quasiquote (P7)

`(quasiquote t)` (reader: `` `t ``) builds `t` at run time:

- `(unquote e)` (`,e`) evaluates `e`;
- `(unquote-splicing e)` (`,@e`) splices the elements of any iterable `e`
  (see the Iterable list under collections) into the enclosing list, tuple, or
  vector; a non-iterable raises `type`;
- nested `(quasiquote ...)` increases the depth and preserves inner `unquote`s
  as data;
- lists (including dotted pairs), tuples, vectors, structs, and maps are built
  structurally; other values are quoted.

## Collections and mutation (P8)

### Operations

| Operation | Meaning |
|---|---|
| `(get coll key)` | Element at `key`; missing map keys and `nil` give `nil`; vector/string/buffer indices may be negative. Out-of-range vector/string/buffer access raises `get`. |
| `(contains? coll key)` | Presence (distinguishes a missing key from a key holding `nil`). |
| `(put! coll key value)` | Set a vector/buffer element or a map entry; returns the value. |
| `(del! coll key)` | Remove a map entry or vector element; returns the removed value (or `nil`). |
| `(len coll)` | Number of elements: `nil` 0, list/vector/map/buffer lengths, string/slice codepoint counts. |
| `(slice coll start end?)` | Shared vector view or read-only string view; negative indices count from the end. |
| `(copy value)` | Shallow copy of a list/vector/map/buffer; other values are returned unchanged. |
| `(deepcopy value)` | Recursive copy; raises `copy` on a cyclic structure. |
| `(gep coll key)` | A mutable `Reference` into a map entry or vector slot, or `nil` when missing. |
| `(apply f args)` | Call `f` with the elements of the list/vector `args`. |
| `(reverse coll)` | A list of the elements of any iterable `coll` reversed (lists are immutable in v2). |
| `(eq a b)` | Identity/equivalence equality (immediates by value, heap values by handle, NaN-equal floats). |
| `(cmp a b)` | `-1`/`0`/`1` via the `Comparable` protocol, string order, or numeric order. |
| `(read-string s)` | Read exactly one form from a string, rejecting trailing input. |

`(list x...)`, `(tuple x...)`, and `(vector x...)` build a list, an immutable
tuple, and a mutable vector from their arguments.
| `(symbol x)` / `(keyword x)` | Intern a symbol/keyword from a symbol, keyword, or string. |

Symbol and keyword components are exposed by type-specific accessors (the
generic `name`/`namespace` functions were removed in the 20261218
`drop-namespace-and-name` milestone). The `-name`/`-namespace` accessors return
ordinary (non-interned) strings or `nil`; the `-parts` accessors return an
immutable `[namespace name]` tuple whose namespace slot is a string or `nil`:

| Accessor | Meaning |
|---|---|
| `(symbol-name s)` / `(keyword-name k)` | The local component as a string. |
| `(symbol-namespace s)` / `(keyword-namespace k)` | The written namespace as a string, or `nil`. |
| `(symbol-parts s)` / `(keyword-parts k)` | An immutable `[namespace name]` tuple. |

Each accepts exactly one argument of its own kind; a mismatch raises a `type`
error.

Map/struct keys are admissible exactly when hashing succeeds (see “Hashing”
below): scalars, strings, symbols, keywords, `nil`, tuples, structs, and lists
are allowed; mutable vectors, maps, buffers, and references are rejected with a
`hash` error. `get`/`contains?`/`del!` treat an inadmissible lookup key as
absent rather than raising; insertion propagates the `hash` error.

`slice` shares storage: writes through a `VectorSlice` are visible through the
base vector and vice versa, and slicing a slice keeps the same base.

### Mutation

The two columns are strictly separate: the bare `!` forms rebind a **binding**
(their target must be a symbol — a local, upvalue, or Var), and the `-ref!`
forms write through a **`Reference`** (their target is evaluated and must be a
`Reference`, e.g. a `gep` result). There is no automatic fallback between them,
so a reference held in a local or Var is updated with `inc-ref!`, not `inc!`,
and a non-symbol target to a bare form is a `syntax` error naming the `-ref!`
form to use.

| Binding (symbol target) | Reference (`gep` target) |
|---|---|
| `(set! sym value)` | `(set-ref! ref value)` |
| `(swap! sym f & args)` → `(f sym args...)` | `(swap-ref! ref f & args)` → `(f (deref ref) args...)` |
| `(inc! sym)` / `(dec! sym)` | `(inc-ref! ref)` / `(dec-ref! ref)` |

### Iteration

| Operation | Meaning |
|---|---|
| `(iter coll)` | A snapshot `Iterator`, or `nil` when the collection is empty. |
| `(deref it)` / `@it` | The current element. |
| `(next it)` | Advance; returns the iterator, or `nil` at the end. |

Iterable: `nil`, lists, tuples, vectors, vector slices, structs and maps
(yielding immutable `[key value]` tuples), buffers (byte `Int`s), and strings
(codepoints as `Char`s). Calling
`deref`/`next` on a consumed iterator raises (`deref`/`next`). `deref` also
accepts a `Reference` (its value), a `Cons` cell (its cdr), an `Exception` (its
payload), or a `Var` (its root value); `Var::new` defaults the root to `nil`, so
a declared-but-unset Var derefs to `nil`.

### Invokable values

Maps, structs, vectors, tuples, vector slices, and keywords are callable:
`({:a 1} :a)`, `([10 20] 1)`, and `(:a {:a 1})` all read through `get`.

### Structural equality

`=` is structural for strings, buffers, lists, tuples, structs, vectors, and
maps (order-independent), and identity for other heap values. A `Tuple` is not
`=` to a `Vector` with the same contents, and a `Struct` is not `=` to a `Map`
with the same entries. Comparing two distinct cyclic structures raises `cycle`;
comparing a value with itself is always true.

### Hashing (P18)

`Hashable` is a protocol with one method, `(hash value)`, returning a `UInt`.
Built-in types use fixed VM fast paths and cannot be overridden; user types
dispatch through `extend-type`. Scalars, strings, symbols, keywords, lists,
tuples, structs, and opaque identity values are hashable; mutable vectors,
maps, buffers, slices, references, and records without an implementation raise
`hash`. `Tuple` hashes its elements in order; `Struct` hashes entries without
regard to insertion order. A `Hashable` implementation that returns a non-`UInt`
raises `hash`, as does a cycle (including re-entry through a user
implementation). Hash values are opaque and only meaningful within one VM.

## Protocols and types (P9)

Types are first-class descriptors (printed `#<Type Vector>`), one per built-in
kind, bound in `langsam.core` (`Nil`, `Boolean`, `Int`, ..., `Vector`, `Tuple`,
`Map`, `Struct`, ...). `(type x)` returns the descriptor and `(isa? x T)` tests
it (walking a single parent chain in P10).

`defprotocol` defines a protocol and a Var per method; invoking a method
dispatches on the receiver's type. A method body is its **default**
implementation:

```lisp
(defprotocol Greet
  (greet [x] "default"))

(extend-type Int Greet (greet [x] "int"))
(greet 1)   ; => "int"
(greet [1]) ; => "default"
```

- `extend-type` registers implementations for a `(protocol, type)` pair.
- Dispatch resolves the extension table first, then the protocol default, then
  raises a `protocol` error.
- Redefining an implementation bumps a generation counter and clears the
  dispatch cache, so new behavior takes effect immediately.
- `defprotocol`/`extend-type` are macros over the `extend*` and
  `register-default` primitives.

Built-in protocols and methods (full table in `D8`): `Equatable`/`equal`,
`Comparable`/`cmp`, `Arithmetic`/`add sub mul div mod neg`, `Indexable`/`get
put del contains`, `Sized`/`len`, `Iterable`/`iter`, `Iterator`/`deref next`,
`Invokable`/`invoke`, `Showable`/`repr str`, `Sliceable`/`slice`.

Built-in types use the runtime fast path and are **closed to operation
overrides**: a built-in operation consults the protocol extension table only
for user-defined types (P10 records) and operand types the fast path does not
handle. Extending a built-in *type* to a *new* protocol still works (that is
ordinary method dispatch). Truthiness and map-key hashing are intentionally not
extensible.

## Types and records (P10)

`deftype` defines a nominal type descriptor with a fixed field list and an
optional single parent:

```lisp
(deftype Point [x y])
(deftype Point3 Point [z])   ; fields: x y z (parent fields first)
```

- Child fields are appended after the parent's; duplicate field names (own or
  inherited) are rejected, and a parent must be a user-defined type.
- A record is an instance of a descriptor. `(Point {:x 1 :y 2})` constructs one
  from a map-like value (missing fields default to `nil`); `(Point existing)`
  returns an instance of the *exact* descriptor unchanged and rejects other
  descriptors.
- Field access uses the field name as a keyword (or symbol): `(get p :x)`,
  `(put! p :x 10)`, `(contains? p :x)`. `(len p)` is the field count. Records
  have a fixed set of fields, so `put!` on an unknown field raises.
- `(isa? x T)` walks the single-parent chain; it reflects descriptor identity,
  not structural layout. `(type x)` returns the descriptor and
  `(type-name T)` its name. Records compare structurally (same descriptor and
  equal fields).
- `(set-type-meta! T m)` / `(type-meta T)` read and write descriptor metadata;
  redefining metadata or a protocol implementation bumps a generation counter
  and clears the dispatch cache.

### Type invocation (`Type/new`)

Invoking a descriptor takes exactly one argument and delegates to `Type/new`:

- user (record) descriptors construct from a map-like value or an exact
  instance;
- built-in scalars convert explicitly — `(Int 3.9)` → `3`, `(Float 3)` → `3.0`,
  `(String x)`, `(Char 97)` → `#\a`, `(Boolean x)`;
- `(Vector seq)`/`(Tuple seq)` build a mutable/immutable sequence from any
  iterable, `(Map assoc)`/`(Struct assoc)` build a mutable map/immutable
  struct from a map-like value, `(Buffer x)` from a string/vector of bytes,
  `(Symbol x)`/`(Keyword x)` from a name;
- unsupported conversions raise `cast` or `type`.

## Namespaces and Vars (P5)

- `Vm` starts with the namespaces `langsam.core` (empty for now) and `user`
  (the default/REPL namespace).
- A `Var` is a stable binding cell: referring a name aliases the same `Var`;
  `def` updates its root value.
- `def`/`defn` create the `Var` at compile time (so functions can recurse by
  name) and set its root at run time.
- `ns` is a compile-time directive that switches the namespace used for
  subsequent forms and sets the VM's current namespace.
- The `langsam.core` namespace is a fallback for name resolution; it is empty
  until builtins move there.

### Symbol resolution order (D7)

1. a lexical local in the current function;
2. an upvalue (a local of an enclosing function);
3. `namespace/name`, resolving `namespace` as an alias or a namespace name;
4. a referred name in the current namespace;
5. a Var defined in the current namespace;
6. a Var in `langsam.core`;
7. otherwise a `syntax` error (`unbound symbol`).

## Closures and upvalues (P5)

- Functions capture free variables as upvalues using the open/closed model
  (D1): an upvalue starts `Open` pointing at the enclosing frame's stack slot
  and is `Closed` (value copied) when its scope exits or the frame returns.
- `let` scope exit emits `CLOSE` so registers can be safely reused.
- Tail calls reuse the current frame and close its upvalues first.

## Deferred

- multimethods/hierarchies/schemas done in P14 (library modules);
- lazy sequences and higher-level sequence functions beyond the core library;
- `_` as a wildcard (currently an ordinary symbol);
- filesystem module loading and precompiled bytecode modules.
