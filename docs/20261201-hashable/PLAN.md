# Hash-aware collections and the `Hashable` protocol

## Purpose

This document is the milestone specification for making hashing a Langsam protocol and separating immutable, hashable collections from mutable collections. It records the intended observable semantics, implementation work, compatibility break, and verification required before implementation begins.

## 1. Goals

1. Add a public, user-extensible `Hashable` protocol in `langsam.core`:
   - protocol method: `hash`;
   - method result: `UInt`;
   - built-in implementations are fixed VM implementations and cannot be overridden;
   - user-defined types may implement it with `extend-type`.
2. Make map-key admissibility protocol-based: a key is admissible only if hashing it succeeds.
3. Make the existing `=` relation the equality relation for hash consistency and map-key matching, including user-defined `Equatable` implementations.
4. Guarantee the semantic contract `a = b => hash(a) = hash(b)` for implementations that obey the protocol. Runtime does not enforce the law.
5. Split mutable and immutable collection types:
   - `Vector`: mutable, not Hashable;
   - `Tuple`: immutable, structurally Hashable;
   - `Map`: mutable, not Hashable;
   - `Struct`: immutable, structurally Hashable.
6. Make collection literals breaking-change defaults:
   - `[...]` reads/evaluates as a `Tuple`;
   - `{...}` reads/evaluates as a `Struct`;
   - `@[...]` is a mutable `Vector` literal;
   - `@{...}` is a mutable `Map` literal.
   Existing `@expr` dereference syntax remains unchanged except for the special map/vector literal forms.
7. Preserve existing collection operations, iteration order, duplicate-key behavior, and copying semantics where they make sense, while rejecting mutation of immutable collections with an `immutable` error.
8. Preserve the current built-in hash behavior initially as an implementation choice, without promising numeric hash stability across processes or versions.

## 2. Established semantic contracts

### 2.1 Hashing and equality

- `Hashable/hash` returns a `UInt` directly; no second VM hash is applied to user results.
- Hash values are opaque. The only public guarantee is that equal values hash equally while the relevant values live in a VM. Hash values must not be persisted or compared across processes or versions.
- Hash collisions are valid and are resolved by `=`.
- Equality-law violations by user `Equatable` implementations (asymmetry, non-transitivity, or inconsistency with Hashable) are user responsibility; the runtime does not enforce them.
- Map lookup compares the stored key as the left operand against the lookup key, i.e. it uses the same protocol-aware relation as `(= stored-key lookup-key)`.
- Equality is recursively protocol-aware: comparisons of elements, fields, and map/struct keys use the same `=` path, including user-defined `Equatable` implementations.
- Existing maps are not rebuilt when a `Hashable/hash` implementation is redefined. Their stored index reflects the hash used at insertion time; subsequent lookup uses the currently installed implementation.

### 2.2 Hash operation and errors

- `(hash value)` is public.
- Calling `hash` on a value whose type has no Hashable implementation raises an exception of kind `hash`.
- Built-in structural hash implementations recursively hash their contents. A non-Hashable nested value or a cycle raises a `hash` exception.
- A map or struct insertion hashes every key, even while the collection is in its small/linear representation. This is required because Hashable conformance determines key admissibility.
- Map/struct insertion propagates hash errors directly.
- `get`, `contains?`, and `del!` treat a missing Hashable implementation or a `hash` failure for the requested key as “not present,” preserving the current absent-key behavior. Other errors, including errors from equality or unrelated user code, propagate normally.

### 2.3 Collection types and equality

- `Vector` and `Map` are mutable and have no fixed Hashable implementation. They cannot be made Hashable by extending their built-in types.
- `Tuple` and `Struct` are immutable and have fixed VM Hashable implementations. Their hashes are structural.
- Mutability is part of collection type identity and equality. A `Tuple` is not equal to a `Vector` with the same contents; a `Struct` is not equal to a `Map` with the same entries.
- `Record` remains a separate nominal, fixed-field, mutable user value. It has no default Hashable implementation, but a user may explicitly extend a user-defined record type with Hashable and accept responsibility for stability.
- Lists/conses remain immutable and receive a fixed structural Hashable implementation. A list containing a mutable/non-Hashable value can exist, but hashing it fails when hashing is required.
- Opaque identity-equality built-ins that were previously accepted as keys (for example functions and type/protocol objects) receive identity-based fixed Hashable implementations. Their hashes are only meaningful for the lifetime of the values in the VM.

### 2.4 Composite hashing

- Scalars, strings, symbols, keywords, lists, and opaque identity values retain the current type-domain distinctions and current deterministic algorithm initially, subject to the opaque-hash disclaimer.
- Numeric equality remains type-strict, so `Int`, `UInt`, and `Float` use separate hash domains. NaNs and signed zero retain current equality-compatible canonicalization.
- `Tuple` and lists hash elements in order.
- `Struct` hashes key/value pairs without regard to insertion order, because Struct equality is order-independent. The implementation uses a type tag, entry count, and an order-independent combination of per-entry pair hashes.
- Hash recursion tracks active composite/object identities and reports cycles as `hash` errors. It must not fall back to identity for a cycle.
- `Tuple` and `Struct` constructors are shallow conversions, equivalent to the outer-container behavior of `copy`; nested objects are not recursively frozen or converted. Consequently, a tuple/struct can contain mutable values and later fail hashing because of them.

### 2.5 Collection syntax and operations

- `[]` creates a Tuple; `@[...]` creates a mutable Vector.
- `{}` creates a Struct; `@{...}` creates a mutable Map.
- `@{...}` and `@[...]` are recognized specially by the reader/compiler; `@` before other expressions retains dereference behavior.
- `Tuple` supports the sequence operations currently supported by Vector: indexing, `len`, iteration, invocation by index, and slicing. Mutation operations raise `immutable`.
- Slicing a Tuple returns a new Tuple. Slicing a mutable Vector retains the existing shared mutable `VectorSlice` behavior.
- `Struct` retains ordinary map semantics: arbitrary keys, `get`, `contains?`, iteration, invocation where maps are invokable, `len`, and order-independent structural equality. Mutation operations raise `immutable`.
- Struct duplicate keys retain current map-literal behavior: the last value wins while the first key position is retained.
- `repr` preserves mutability and round-trips: `[1 2]`, `@[1 2]`, `{:a 1}`, and `@{:a 1}` represent Tuple, Vector, Struct, and Map respectively.
- `copy` and `deepcopy` preserve the source collection kind. Explicit type constructors perform conversion instead.
- `Tuple` and `Struct` constructors shallow-copy sequence/associative inputs. `Vector` and `Map` constructors produce mutable copies. Constructors must use the same key validation and duplicate-key rules as their target collections.
- Mutation paths including `put!`, `del!`, vector element writes, and `set-ref!` reject Tuple/Struct targets with an `immutable` exception.

## 3. Implementation design

### 3.1 Protocol and dispatch

- Add `("Hashable", ["hash"])` to the built-in protocol registry.
- Keep built-in protocol types closed to user overrides, matching the current protocol fast-path policy.
- Add a public native/core `hash` operation that:
  1. dispatches user-defined Hashable implementations for user-defined types;
  2. uses fixed VM fast paths for fixed Hashable built-ins;
  3. raises `hash` when no implementation exists;
  4. verifies that implementations return `UInt`.
- Refactor protocol-aware hashing so recursive built-in hashing can call the same operation on children, including user-defined Hashable children.
- Maintain a per-operation hash context through nested calls so cycles are detected for every value currently being hashed, including user-defined Hashable records and values reached through callbacks. Re-entry raises `hash`, even when a user-defined implementation calls back into `(hash ...)`. Ensure context cleanup on success and all error paths.
- Hashable implementations are trusted user code. They may have side effects, mutate collections, or redefine protocols; the runtime adds no purity, reentrancy, or mutation protections. Rust borrow boundaries must nevertheless be released before dispatching user code.
- Preserve runtime protocol redefinition behavior and generation/cache invalidation. Do not attempt to repair existing maps after a Hashable implementation changes.

### 3.2 Runtime values and types

- Add runtime storage for `Tuple` and `Struct`; retain `Vector` and `Map` as mutable types.
- Add built-in type descriptors named `Tuple` and `Struct` while retaining `Vector`, `Map`, and `Record`.
- Update `type`, `isa?`, `type` constructors, type names, `repr`, tracing, copying, deep copying, invocation, indexing, iteration, sizing, slicing, and collection conversion paths.
- Keep `Record` as its current fixed-slot mutable representation and ensure its default Hashable status is absent.
- Ensure immutable values cannot be modified through direct collection operations, references, slices, or any alternate mutation path.

### 3.3 Maps and structs

- Generalize map insertion/lookup helpers to accept protocol-aware hashing and equality. They currently use immutable `&self` helpers and direct structural equality; refactor borrow boundaries so user protocol calls can safely occur. Key matching must invoke the protocol-aware equality path with the stored key as the left operand.
- Every insertion validates/hashes the key before deciding whether to update, append, or promote.
- Small mutable Maps continue to use linear lookup. Promoted mutable Maps continue to use the ordered-entry vector plus `HashMap<u64, Vec<usize>>` index and collision resolution by protocol-aware `=`.
- Structs use the same insertion-order and duplicate-key semantics but cannot be mutated after construction. Their implementation may use the same small/promoted internal storage; no mutation API may expose it.
- Ensure map equality remains order-independent, uses the correct map/struct type identity, and uses the protocol-aware key equality relation.
- Audit raw allocation helpers: reader-created literals, bytecode-created literals, copies, deep copies, constructors, and any test-only construction must not bypass required key hashing/validation for normal Map/Struct values.

### 3.4 Reader, compiler, and core library

- Teach the reader to distinguish `Tuple`/`Struct` literals from `@[...]`/`@{...}` mutable literals while preserving ordinary dereference syntax.
- Add or adapt bytecode operations for Tuple, Struct, Vector, and Map construction, ensuring literal construction uses the same insertion/key validation logic as runtime mutation.
- Update quasiquote/unquote and compile-time data handling to preserve collection kind.
- Update embedded core code and all existing tests/scripts that relied on `[]` or `{}` being mutable. Mutable sites must use `@[]`/`@{}`.
- Expose `Hashable` and `hash` in `langsam.core`, and update documentation/examples for `extend-type` on user-defined types.

### 3.5 Hash algorithms and implementation details

- Preserve the current FNV-1a helpers and scalar/string/list canonicalization initially where compatible.
- Add fixed tags/domains for Tuple and Struct distinct from list, Vector, Map, and Record.
- Implement order-independent Struct combination with a count and commutative pair-hash accumulators; document that the exact numeric result is unspecified.
- Use `UInt` results directly from user implementations and ensure wrapping arithmetic is defined for internal combiners.
- Do not use Rust `Hash`/`PartialEq` as a substitute for Langsam equality; all VM heap access and protocol dispatch must go through VM-aware operations.

## 4. Compatibility break and migration

This is an intentional language compatibility break. Existing source that mutates vector/map literals must be migrated from `[...]`/`{...}` to `@[...]`/`@{...}`. Existing source that expects literal collections to be mutable must be audited, including core implementation forms, compiler helpers, tests, examples, and scripts.

The implementation should update the project’s current documentation and golden tests to describe the new defaults rather than preserving old syntax through compatibility aliases.

## 5. Verification plan

Add focused Rust and Langsam tests for:

1. `Hashable` protocol installation, public `(hash ...)`, `UInt` result checking, missing implementations, and user-defined implementations.
2. Equality/hash consistency for all scalar categories, strings, symbols, keywords, lists, tuples, structs, and identity objects.
3. NaN, signed-zero, numeric type-domain, and collision behavior.
4. Recursive hash failures for nested Vector/Map/Record/non-Hashable values and cycle detection.
5. Mutable Vector/Map rejection as direct keys and as nested hash components.
6. User-defined mutable records implementing Hashable, including mutation-induced key invalidation as documented user responsibility.
7. Map insertion hashing at all sizes, including small maps; promoted lookup/index behavior; collision resolution via protocol-aware equality.
8. Lookup suppression of hash failures versus propagation of unrelated errors.
9. Hashable/Equatable redefinition leaving existing map indexes unchanged.
10. Tuple/Vector and Struct/Map type identity, equality, indexing, iteration, invocation, slicing, and immutable mutation errors.
11. `@[]`/`@{}` reader/compiler behavior, ordinary `@expr` dereference, quoting, quasiquoting, and round-tripping `repr`.
12. Struct order-independent hashing and equality, duplicate-key behavior, arbitrary map semantics, and key/value hashability timing.
13. Shallow constructors, `copy`, and `deepcopy` preserving or explicitly converting collection kinds.
14. GC tracing, references, slices, modules, core loading, and all existing collection behavior after the representation split.
15. Full Rust tests, Langsam script/golden tests, formatting, and lint checks.

## 6. Deliverables

- Hashable protocol and public `hash` operation.
- VM fast-path Hashable implementations and user-type dispatch.
- Immutable Tuple/Struct and mutable Vector/Map collection split.
- New literal syntax and updated constructors, operations, copying, slicing, repr, reader, compiler, and core library.
- Protocol-aware map hashing/equality with specified error behavior.
- Updated documentation and comprehensive regression tests.
