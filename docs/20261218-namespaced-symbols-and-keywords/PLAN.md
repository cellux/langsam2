# Namespaced Symbols and Keywords

## Purpose

This document is the milestone specification for changing Langsam symbols and
keywords from single full-name strings to Clojure-style structured values with
separate namespace and local-name components. It records the intended behavior,
compatibility changes, implementation boundaries, and verification criteria.
The implementation phases, persistent decisions, and progress diary will be
written separately once this plan has been reviewed and accepted.

## 1. Goals

1. Represent symbols and keywords with separate optional namespace and local
   name components.
2. Follow the agreed Clojure-style qualification model:
   - `foo` has no namespace and local name `foo`.
   - `ns/foo` has namespace `ns` and local name `foo`.
   - `/` remains a valid unqualified symbol for division.
   - `/foo`, `foo/`, and `a/b/c` are rejected.
3. Preserve the namespace text written by the user. Alias and namespace
   resolution remains a later compiler-resolution concern.
4. Share interned namespace/name components between symbols and keywords while
   keeping ordinary Langsam strings non-interned.
5. Add Clojure-like `(namespace x)` behavior and change `(name x)` to expose
   only the local component for symbols and keywords.
6. Keep symbol/keyword identity and equality stable for equal `(namespace,
   name)` pairs.
7. Update `core_test.l` and all relevant reader, constructor, resolution,
   representation, equality, hashing, and error tests.

## 2. Current implementation and motivation

`Object::Symbol(Box<str>)` and `Object::Keyword(Box<str>)` currently store the
complete textual spelling, such as `"ns/foo"`. Symbols and keywords are
interned by that complete spelling. The reader accepts slash-containing tokens
verbatim; the compiler later calls `split_once('/')` while resolving a
possibly-qualified variable name. `name` currently accepts symbols, keywords,
and strings and returns the complete stored text. There is no `namespace`
operation.

This milestone makes qualification intrinsic to symbol/keyword data instead of
requiring repeated textual splitting. It also brings accessors and parsing in
line with the intended Clojure model, while deliberately not interning ordinary
runtime strings.

## 3. Semantic specification

### 3.1 Symbol and keyword structure

Each symbol and keyword has:

```text
namespace: optional interned text
name:     interned text
```

The namespace is absent (`nil` at the language level) for unqualified values.
The namespace stored on a parsed value is the exact namespace text written in
source. For example, if `s` is an alias for `some.long.namespace`, then
`'s/foo` stores namespace `"s"`, not `"some.long.namespace"`.

The printed spelling is reconstructed from the components. Symbols print as
`name` or `namespace/name`; keywords print as `:name` or `:namespace/name`.

Symbols and keywords remain distinct types. Equal namespace/name pairs of the
same kind continue to be interned to one object. A symbol and a keyword with
the same pair remain different values.

### 3.2 Qualification grammar

Apply the same qualification grammar to symbols and qualified keywords:

- A token with no slash is unqualified.
- A token containing exactly one slash is qualified only when both sides are
  non-empty.
- The standalone token `/` is a valid unqualified local name for both symbols
  and keywords (`/` and `:/`; `(keyword "/")` is also valid).
- A qualified operator spelling such as `ns//` or `:ns//` has namespace `ns`
  and local name `/`.
- `/foo`, `foo/`, `//`, and tokens containing more than one slash beyond the
  qualified-operator spelling, such as `a/b/c`, are rejected.
- Existing non-slash characters such as `.` remain ordinary name characters;
  `x.y` remains one unqualified symbol.

Reader errors and dynamic constructor errors should use the existing `read` or
`cast`/`type` error conventions as appropriate. The implementation should
centralize parsing/validation so reader syntax and `(symbol ...)`/`(keyword ...)`
constructors do not diverge.

### 3.3 Reader and auto-keywords

The reader creates structured symbols and keywords directly. Literal
`:ns/name` stores namespace `ns` and name `name` without resolution.

`::foo` continues to resolve against the reader context and becomes a
structured keyword whose namespace is the current namespace. `::alias/foo`
continues to resolve the alias before constructing the keyword. Auto-keyword
resolution affects the stored namespace component, while ordinary symbol
qualification does not resolve aliases at read time.

### 3.4 Resolution

Compilation resolves an unquoted symbol as follows:

- A symbol with a namespace component resolves that component first as a
  current-namespace alias, then as a full namespace name, and looks up the
  symbol's local name in the target namespace.
- An unqualified symbol follows the existing local/upvalue/var/refer/core
  resolution order.
- Quoted symbols remain data and are never resolved.
- `qualify-symbol` continues to resolve the symbol using aliases currently in
  effect and returns a symbol containing the resolved, fully-qualified
  namespace and local name.

The implementation must remove textual `split_once('/')` from symbol
resolution and use the structured components instead.

The obsolete `namespace/protocol/method` three-component syntax is not part of
this milestone. It is not used by current executable Langsam code; protocol
dispatch remains explicit. Active documentation and tests should mark this
syntax deferred or superseded rather than describing it as an implemented
resolution form.

### 3.5 Accessors and constructors

Add a native `(namespace x)` operation:

```lisp
(namespace 'foo)    ; nil
(namespace 'ns/foo) ; "ns"
(namespace :ns/foo) ; "ns"
```

`namespace` accepts only symbols and keywords. It returns an ordinary,
non-interned Langsam string or `nil`.

Change `(name x)` to accept only symbols and keywords:

```lisp
(name 'foo)    ; "foo"
(name 'ns/foo) ; "foo"
(name :ns/foo) ; "foo"
```

`(name "foo")` becomes a type error. The strings returned by `name` and
`namespace` are ordinary runtime strings, so repeated calls may produce
separate string objects: content equality uses `=`, while identity equality
with `eq` is not promised.

`symbol` and `keyword` constructors parse string input using the same shared
qualification grammar as the reader, including `/` and `ns//` (the leading
`:` is source syntax for keyword literals, not part of constructor input).
They also preserve the structured parts when passed a symbol or keyword.
Malformed runtime constructor input raises a conversion-style error;
malformed source syntax raises a reader error. Existing supported conversion
forms should be retained where they remain semantically valid.

### 3.6 Equality, hashing, and interning

Symbols and keywords are interned by their structured pair, not by reparsing a
full spelling. The empty namespace and an explicitly present namespace are not
interchangeable; an unqualified `foo` differs from qualified `ns/foo`.

Existing identity/equivalence behavior must remain coherent:

- Repeated construction of the same symbol pair returns the same interned
  symbol object.
- Repeated construction of the same keyword pair returns the same interned
  keyword object.
- Symbols and keywords remain distinct from each other.
- Ordinary strings remain separately allocated, non-interned heap values.
- Preserve the current identity-based hashing for symbols and keywords. Pair
  interning guarantees that equal structured values are the same object, so
  identity hashing remains consistent without changing map-key behavior.

## 4. Proposed implementation

### 4.1 Interned component text

Add a heap-owned pool for interned component text. A shared internal text
handle should be used by both symbol and keyword objects. The pool is an
implementation detail and is not exposed as the ordinary Langsam `String`
type.

The pool must be owned and traced/retained consistently with the existing
permanent symbol/keyword intern tables. Since component text is used only by
interned symbols and keywords, it may remain permanently interned in this
milestone; ordinary strings must remain collectable and non-interned.

Change the object representation from single strings to structured variants,
for example:

```rust
Object::Symbol {
    namespace: Option<InternedText>,
    name: InternedText,
},
Object::Keyword {
    namespace: Option<InternedText>,
    name: InternedText,
},
```

The exact Rust handle type may be chosen during implementation, provided that
it gives content-based component interning, cheap cloning, stable hashing, and
no accidental conversion of ordinary strings into interned values.

### 4.2 Shared name parsing

Introduce one parser/validator for symbol and keyword spellings. It should
return structured components and handle `/` and `ns//` consistently for
both kinds; the reader supplies the leading `:` only as keyword syntax. Use it
from:

- reader symbol parsing;
- literal keyword parsing;
- auto-keyword construction after reader resolution;
- `symbol` and `keyword` native constructors;
- any internal path that creates a symbol or keyword from text.

Avoid reconstructing and reparsing a combined string in normal runtime paths.
A reconstructed full spelling is permitted only at explicit text/presentation
boundaries such as `repr`, diagnostics, or APIs that intentionally consume a
module/name string. Resolution and semantic checks must use structured
components directly; do not introduce generic `symbol_full_name` or
`keyword_full_name` helpers as a substitute for structured access.

### 4.3 VM and compiler integration

Audit all `Object::Symbol` and `Object::Keyword` matches and replace assumptions
that the variant contains one `Box<str>`.

Provide internal accessors for:

- optional namespace component;
- local name component;
- narrowly scoped printable formatting where needed.

Update:

- compiler symbol resolution;
- `resolve_var_in` and alias lookup;
- definition and binding-name validation (`def`, `defn`, `declare`, locals,
  parameters, destructuring, and macro bindings), rejecting qualified binding
  names;
- `qualify-symbol` and `resolve-symbol`;
- macro lookup and special-form recognition, requiring unqualified symbols
  where appropriate;
- protocol/type/namespace code that consumes symbol names;
- `repr`, `str`, diagnostics, and error messages;
- map hashing and equality paths;
- GC/intern-table handling.

Keep narrowly scoped internal text extraction for APIs such as `require`,
`alias`, `refer`, namespace operations, `symbol`, `keyword`, and `gensym`.
This is separate from the public `(name ...)` operation.

The compiler's existing local/upvalue behavior must remain unchanged.

### 4.4 Public API and core installation

Register the new native `namespace` function alongside `name`, `symbol`, and
`keyword`. Change `native_name` to reject ordinary strings and return only the
local component for symbols and keywords. `namespace` accepts only symbols and
keywords and returns an ordinary string or `nil`. Remove `name` from the
`Showable` protocol rather than preserving user-defined `Showable/name`
extensions. Add clear arity/type errors.

## 5. Tests and documentation

Update `tests/core_test.l` so it explicitly covers:

- unqualified and qualified symbol/keyword literals;
- `(name ...)` for both kinds;
- `(namespace ...)` for qualified and unqualified values;
- `(name "foo")` raising a type error;
- `symbol` and `keyword` construction from qualified strings and existing
  symbol/keyword values;
- alias-preserving `namespace` versus alias-resolving `qualify-symbol`;
- `/` remaining a valid symbol;
- rejection of `/foo`, `foo/`, and `a/b/c`;
- equality and identity/interning behavior;
- `name` and `namespace` results remain ordinary non-interned strings;
- readable round trips, including `/`, `:/`, `ns//`, and `:ns//`.

Update Rust reader/VM/type tests and golden fixtures as needed. Add focused
unit tests for component interning across symbols and keywords and for ordinary
strings remaining non-interned.

Update active documentation and comments that currently say `a/b/c` is a
plain symbol or describe `namespace/protocol/method` as an implemented
resolution form. Preserve historical decision records where appropriate by
marking superseded decisions instead of silently rewriting history.

## 6. Verification criteria

The milestone is complete when:

1. `cargo fmt --check` and the project's lint/test commands pass.
2. All existing tests pass after intentional expectations are updated.
3. Reader and constructor parsing agree on valid and invalid qualified names.
4. Qualified aliases resolve exactly as before, but without textual splitting in
   the resolution path.
5. Quoted qualified symbols preserve their written namespace text.
6. `name` and `namespace` have the specified type and allocation semantics.
7. Symbol/keyword interned identity is pair-based and cross-kind independent.
8. Ordinary strings remain non-interned and separately collectable.
9. Repr/read round trips preserve structured symbol and keyword components.
10. No current executable source relies on the rejected three-component form.
11. `Showable` contains only `repr` and `str` after the change; no
    `Showable/name` extension remains.
