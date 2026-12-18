# Initial Langsam v2 Implementation Plan

## 1. Purpose

Implement a new, independently usable Rust implementation of Langsam. The implementation is not required to preserve compatibility with the current C version. It should provide the language foundation needed to implement Schnell as a Langsam library, and later use Schnell to reimplement and improve Langsam itself.

The Rust implementation is a validation vehicle for the language design. Language decisions should remain generic and should not contain Schnell-specific concepts.

## 2. Goals

1. Implement Langsam as a reusable Rust library.
2. Provide one executable using the library for:
   - an interactive REPL;
   - evaluating expressions supplied with `-e`;
   - loading and executing a source script.
3. Compile Langsam forms to bytecode and execute them with a register-based VM.
4. Ensure `eval` uses the same read, macroexpand, compile, and bytecode execution path as ordinary code.
5. Provide namespaces, Vars, protocols, records, exceptions, mutation, and compiler-oriented data structures.
6. Provide embedded-source module loading owned by Rust, while keeping namespace and symbol-resolution semantics in Langsam.
7. Keep the initial kernel small, generic, and suitable for later reimplementation in Schnell.

Performance should be competitive with Lua for ordinary interpreted workloads, but optimization will be driven by observed bottlenecks rather than a predeclared comparative benchmark suite.

## 3. Explicit non-goals for the initial implementation

The initial v2 implementation will not include:

- backward compatibility with the current C implementation;
- precompiled bytecode module loading;
- filesystem, process, device, or other OS bindings in the Langsam standard library;
- a Langsam stream subsystem;
- prototype inheritance for maps;
- persistent vectors or persistent maps;
- hygienic macros;
- multiple-arity function definitions;
- Schnell-specific types or compiler concepts in the Langsam kernel;
- XML, PEG, or architecture-specific assembler functionality in the kernel.

PEG, XML, assembler support, schemas, ordered maps, streams, and OS facilities may later be implemented as libraries or native modules.

## 4. Surface language

Retain the Lisp-oriented syntax:

- proper and dotted lists;
- vector literals;
- map literals;
- strings and numeric literals;
- symbols and keywords;
- unqualified and namespace-qualified symbols and keywords;
- quote, quasiquote, unquote, and unquote-splicing;
- `@value` dereference syntax;
- comments;
- `namespace/name` qualification.

`foo.bar` member-call syntax is deferred. Opwords are removed; protocol dispatch is explicit and does not use reserved map keys.

Protocol methods use hierarchical qualification:

```lisp
(namespace/protocol/method value)
```

For example:

```lisp
(collections/Iterable/iter values)
```

Resolution rules are:

- `name` resolves a local or namespace binding;
- `namespace/name` resolves a Var in a namespace;
- `namespace/protocol/method` resolves a protocol method;
- other slash counts are rejected initially.

> **Superseded (20261218):** the three-component `namespace/protocol/method`
> resolution form is *not* implemented in executable Langsam; protocol
> dispatch remains explicit. Symbols and keywords now store separate
> structured namespace/name components (shared qualification grammar). `/`
> is a valid unqualified name, `ns//` qualifies `/`, and `/foo`, `foo/`,
> `//`, and `a/b/c` are `read` errors. See
> `docs/20261218-namespaced-symbols-and-keywords/`.

`require` can refer a protocol method and bind it under its terminal name, with explicit renaming available for collisions.

## 5. Runtime value model

Initial core values:

- `nil`;
- `Boolean`;
- wrapping signed 64-bit `Int`;
- wrapping unsigned 64-bit `UInt`;
- 64-bit IEEE `Float`;
- `Char`, representing one Unicode scalar value;
- immutable validated UTF-8 `String`;
- mutable byte-oriented `Buffer`;
- immutable cons/list values, including dotted lists;
- mutable contiguous `Vector` values;
- unordered mutable `Map` values;
- mutable fixed-slot record values;
- first-class type descriptors;
- bytecode closures and native functions;
- namespaces and Vars;
- opaque foreign/capability values where later host integration requires them.

Strings have Unicode-codepoint semantics while being stored internally as UTF-8. Codepoint indexing need not be constant-time; a library operation can materialize a vector of codepoints when random access is needed. Indexing and iteration produce `Char` values. Buffers provide O(1) byte access and are used for binary data.

`Buffer` invocation accepts either a non-negative size, producing zero-filled storage, or an iterable of byte values, producing copied storage. Buffers support `get`, `put!`, `len`, `slice`, and iteration. Buffer representations are diagnostic-only; binary serialization is a library concern.

Vectors and maps are separate types. Vectors are dense arrays with O(1) integer indexing. Maps preserve insertion order and use linear lookup. Map keys must be recursively hash-stable: scalars, strings, symbols, keywords, and immutable composites whose contents are themselves hash-stable are allowed. Mutable vectors, maps, buffers, and records are unhashable.

Mutable collections use explicit operations such as `put!` and `del!`. Lists are immutable; mutation is provided by vectors, maps, buffers, records, and Vars.

Equality is divided into identity/equivalence (`eq`) and structural equality (`=`). `=` first uses `eq` as a fast path, then performs structural comparison for supported values. Structural comparison is element-wise for lists and vectors, byte-wise for buffers, key/value-wise for maps, field-wise for records of compatible descriptors, and content-wise for strings. Structural comparison detects cycles and raises rather than recursing indefinitely. Floating-point equality canonicalizes NaNs and treats signed zeroes as equal. Mutable values are unhashable.

`repr` must round-trip through `read-string` for readable data values. Functions, namespaces, Vars, buffers, records, foreign objects, resources, and cyclic structures receive diagnostic-only representations. Map entries are emitted in deterministic key order.

## 6. Types, records, and schemas

Langsam provides one generic nominal `Type` descriptor facility, with no Schnell-specific built-ins.

A type descriptor may have:

- a name;
- one parent type;
- metadata;
- optional fixed fields and slot layout;
- protocol implementations;
- conversion/constructor behavior.

A type with fields is a fixed-slot record type; no separate runtime `RecordType` class is required. Record slots hold arbitrary Langsam `Value`s and are traced by the GC. Child types inherit parent fields and protocol implementations; child fields are appended after parent slots. Duplicate inherited field names are rejected. Type hierarchy cycles and multiple parents are rejected.

Type invocation always takes exactly one argument and delegates to `Type/new`:

- scalar types perform explicit conversion;
- record types construct from a map-like value or return an existing instance of the exact target descriptor;
- sequential types may construct from a vector or iterable;
- unsupported conversions raise an exception.

Type descriptors are structurally fixed per descriptor. Changing fields, field order, parent, or layout creates a new descriptor; existing instances satisfy `isa?` only against the exact descriptor they were created with. Metadata, conversion behavior, and protocol implementations may be redefined, with relevant dispatch caches invalidated.

Schema validation is not part of raw record construction or mutation. It is a separate library facility, similar in spirit to Malli or Pydantic, providing explicit validation and coercion operations.

Schnell will later define its own type hierarchy using these generic descriptors. Langsam itself must not know about `U32`, `Struct`, `Pointer`, or other Schnell concepts.

## 7. Protocols and generic operations

Protocols unify the current C `LangsamT` operation table with user-extensible polymorphism.

Built-in generic operations include, as applicable:

- truthiness;
- hashing;
- equality and comparison;
- arithmetic;
- conversion;
- indexing and associative access;
- mutation;
- length;
- iteration;
- dereferencing;
- invocation;
- string/repr/name conversion;
- slicing.

GC marking/freeing and compilation/evaluation internals are not public protocols.

User code may define protocols and must be able to extend any built-in or user-created `Type` descriptor:

```lisp
(defprotocol Iterable
  (iter [value]))

(extend-type Vector
  Iterable
  ...)
```

Protocols support default implementations. Implementations may be redefined at runtime. Built-in protocol implementations use optimized type-descriptor slots; user-defined implementations use a generic extension table.

Protocol dispatch caches are invalidated through generation counters when implementations change. Built-in operations may use specialized bytecodes with protocol-dispatch fallback.

## 8. Multimethods

Multimethods are a library feature, not a VM primitive. They use Clojure-like hierarchy-aware dispatch:

1. call the dispatch function;
2. try exact dispatch values;
3. search ancestor dispatch values using `isa?`;
4. use a default method if no match exists;
5. report ambiguity unless an explicit preference resolves it.

Each multimethod should use an explicit hierarchy rather than relying on a globally mutable hierarchy. Hierarchies support operations such as:

```lisp
(derive hierarchy child parent)
(isa? hierarchy child parent)
```

The same mechanism can relate type descriptors and arbitrary dispatch values such as keywords. Schnell can use multimethods for operations such as `emit`, dispatching on ordinary Langsam values that represent Schnell IR and type descriptors.

Multimethod caches use the same generation-based invalidation approach as protocol dispatch.

## 9. Functions, macros, and evaluation

Functions are first-class lexical closures with one parameter pattern. Optional and rest parameters are expressed with `&opt` and `&`; multiple-arity definitions are deferred. Proper tail calls should be implemented if frame reuse remains reasonably simple.

Vars own definition metadata:

- namespace and name;
- documentation;
- visibility convention;
- user metadata;
- source location;
- macro status;
- optional argument-list metadata.

Function objects own executable state:

- bytecode reference;
- captured environment;
- VM arity information;
- optional debug name/source information.

Function bodies and parameter ASTs are not retained by default.

Macros are compile-time bindings and are intentionally unhygienic. Provide `gensym`, `with-gensyms`, macro expansion APIs, and symbol-qualification helpers. Runtime code can use `eval` to construct and compile forms dynamically, but macros are not ordinary runtime functions.

`eval` is implemented as:

```text
read → resolve namespace → macroexpand → compile → execute bytecode
```

`(eval form)` uses the current namespace. `(eval form namespace)` uses the supplied namespace. Lexical locals are not implicitly available; an explicit capture/environment mechanism can be added later.

There is no separate AST-walking evaluator.

## 10. Pattern binding

Retain one shared pattern language across `let`, function parameters, definitions, `if-let`, `if-match`, catch clauses, and related macros.

Retain:

- symbol bindings and literal patterns;
- type-head patterns;
- positional vector patterns;
- `&` rest patterns;
- `&opt` optional patterns and presence flags;
- map destructuring and `:keys` shorthand;
- cons patterns;
- `and` and `or` patterns;
- `pred` patterns;
- `guard` patterns;
- quoted and quasiquoted patterns;
- unquote and unquote-splicing in quasiquoted patterns.

Compile patterns into specialized bytecode. Simple symbol parameters should compile to direct register moves with no environment-map allocation. Complex patterns may use generic fallback helpers. `if-let` remains truthiness-based; `if-match` remains match-failure-based.

## 11. Mutation and collection operations

Core mutation forms:

```lisp
(set! target value)
(swap! target function & args)
(inc! target)
(dec! target)
```

Collection operations include:

```lisp
(get collection key)
(contains? collection key)
(put! collection key value)
(del! collection key)
(slice collection start end)
(copy value)
(deepcopy value)
```

For ordinary maps, missing `get` and `gep` lookups return `nil`; `contains?` distinguishes a missing key from a present key containing `nil`. `gep` remains a low-level operation, but returns an explicit mutable reference object rather than a mutable cons cell. `swap!` and `update!` can use these references. Prototype-specific operations such as `rawgep`, `get-own`, and `contains-own?` are removed. `deepcopy` rejects cyclic structures.

Maps, vectors, keywords, and type-specific values may implement `Invokable/invoke` for convenient forms such as:

```lisp
(map :key)
(vector index)
(:key map)
```

`apply` remains a core operation.

## 12. Iteration and collections

Retain the explicit iterator protocol as the primitive iteration model:

```lisp
(iter collection)
(deref iterator)
(next iterator)
```

Strings iterate Unicode codepoints. Buffers iterate integer byte values. Lists, vectors, maps, and `nil` remain iterable. Higher-level operations (`for`, `map`, `filter`, `reduce`, `range`, and related helpers) remain library conveniences built on iterators, with common forms eligible for compiler optimization. Lazy sequences are deferred.

## 13. Exceptions and control flow

Retain arbitrary exception payloads:

```lisp
(throw any-value)
```

Retain `try`, `catch`, `finally`, pattern-based handlers, assertions, and debugging helpers. The VM uses dedicated handler frames and non-local unwinding; ordinary successful operations do not return exception wrappers.

Core control forms include:

- `if`;
- `do`;
- `let`;
- `while`.

Conditional, sequencing, threading, and collection conveniences remain standard-library macros.

## 14. Namespaces and modules

Namespaces are first-class objects containing Vars, aliases, refers, metadata, and version information. Vars are stable binding cells; referring a name aliases the same Var rather than copying its value.

Use a Clojure-inspired namespace system:

```lisp
(ns app
  (:require [collections :as c]
            [collections :refer [Iterable/iter]]))
```

Support aliases, explicit refers, and explicit renaming. Visibility remains conventional rather than enforced.

Module loading is owned by Rust for the initial implementation. Rust resolves embedded source modules, manages the module cache, creates namespaces, compiles and loads source, and rejects cyclic `require` chains. Langsam retains namespace, Var, alias, refer, and symbol-resolution semantics; `require` is a Rust-backed core operation rather than a user-extensible loader protocol. Precompiled bytecode modules and filesystem module loading are deferred. The Rust CLI may read the main source script directly from the host filesystem, but Langsam code has no filesystem API.

## 15. Memory management

Use an initial automatic non-moving tracing collector for Langsam values. VM registers and stack frames are scanned explicitly, and native Rust calls register live values through VM-managed roots or handles. No Rust stack scanning is attempted. Retain `(gc)` as an explicit collection/diagnostic request.

Schnell is not given an independent heap. Arena support is deferred until Schnell requires it. If later generated native code uses arenas, arenas are allocated through Langsam/runtime ownership and may contain only plain non-GC data:

- fixed-width primitives;
- packed fields;
- fixed arrays;
- raw pointers visible only to Schnell/native code.

Arenas may not contain Langsam references or GC-managed objects. Langsam should not expose raw addresses; low-level memory mappings and device regions remain Schnell/native concerns.

## 16. Compiler and VM pipeline

The implementation pipeline is:

```text
source bytes
  → reader
  → Langsam forms
  → namespace/macro resolution
  → macro expansion
  → AST/IR compilation
  → register bytecode
  → register VM
```

The first implementation should use a straightforward Rust tagged `Value` representation for correctness and portability. A compact 64-bit tagged or NaN-boxed representation may replace it later if observed performance requires it.

The VM should provide:

- register-based instructions;
- lexical locals in registers rather than environment maps;
- closure/upvalue support;
- direct Var/global access;
- specialized arithmetic, vector, map, call, loop, and slice instructions;
- protocol fast paths with cache fallback;
- generation-aware dispatch caches;
- VM exception handlers;
- tail-call instructions if frame reuse is practical.

The bytecode format should be documented and independent of Rust-specific object layouts so that a later Grund/Schnell implementation can reproduce it.

## 17. Rust library and executable structure

The Rust library should expose at least:

- VM creation/configuration;
- reader APIs;
- compilation APIs;
- bytecode/function objects;
- namespace and Var operations;
- Rust-owned embedded module registration and loading;
- evaluation through the common compile/execute path;
- native protocol/type registration;
- diagnostics and error values.

The Rust CLI may additionally read a main source script from the host filesystem. This is a CLI concern, not a Langsam filesystem facility.

The executable should provide:

- interactive REPL;
- `-e` expression evaluation;
- source-script execution;
- embedded standard/core modules.

No OS module is required for the initial v2 implementation.

## 18. Implementation order

The implementation should proceed from a minimal executable core toward the language features above:

1. Rust library skeleton, error model, VM lifecycle, and CLI shell.
2. Tagged `Value` representation, non-moving tracing GC, explicit root handling, and diagnostics.
3. Reader, readable scalar/collection data, `Char` literals, and `read-string`.
4. Register bytecode and primitive compiler/VM pipeline.
5. Functions, closures, Vars, namespaces, and core control flow.
6. Basic pattern compilation for symbols, literals, and function parameters.
7. Macro definitions, namespace-aware expansion, `gensym`, and macro tooling.
8. Lists, vectors, maps, buffers, generic operations, mutation, references, copying, and iteration.
9. Protocols, built-in protocol slots, user-defined extensions, default methods, and dispatch caches.
10. Unified type descriptors, fixed-slot records, type invocation through `Type/new`, and single-inheritance checks.
11. Full pattern compiler and shared binding semantics, including predicates, guards, map patterns, and quasiquoted patterns.
12. Exceptions, handler unwinding, `eval`, and tail-call support if frame reuse remains straightforward.
13. Rust-owned embedded source module loading, namespace `require`, and the REPL/script CLI.
14. Multimethods with explicit hierarchies, schemas, ordered maps, and other library-level facilities.
15. An end-to-end smoke test implementing a small Schnell-like type/IR/emission library in Langsam.

Each stage should have focused unit, integration, CLI, and REPL tests before dependent features are added. The test suite should cover reader, values, GC, protocols, records, patterns, compiler, VM, exceptions, embedded modules, and the eventual Schnell smoke test. The detailed phase breakdown, persistent design decisions, and progress diary will be created after this plan is reviewed.
