# Design Decisions

## Purpose

This file records the design decisions that shape the implementation across phases. Decisions remain in force until explicitly superseded; changed decisions are retained and linked to their replacements. The implementing agent will add decisions here as implementation work resolves design questions.

## H1 decisions

- **D-H1-1 — Struct storage reuses `Map`.** `Object::Struct(Map)` shares the
  hybrid small/promoted `Map` representation with mutable maps, but no mutation
  API is exposed for a Struct. This keeps insertion order, promotion, and
  duplicate-key behavior identical while separating the types for equality,
  hashing, and mutation.
- **D-H1-2 — New opcodes append, never renumber.** `NewTuple`, `NewStruct`, and
  `ToTuple` were added after `ToVector` so every existing opcode keeps its
  on-disk number.
- **D-H1-3 — `repr` encodes mutability.** Vectors and maps print with a leading
  `@` (`@[1 2]`, `@{:a 1}`); tuples and structs print bare (`[1 2]`, `{:a 1}`).
  `str` follows `repr` for these values.
- **D-H1-4 — Collection patterns are kind-agnostic.** The pattern compiler
  accepts both Tuple and Vector patterns against either kind (and likewise
  Struct/Map), so destructuring works across the split. Type-head patterns
  (`(Vector p)`, `(Tuple p)`) remain kind-strict.
- **D-H1-5 — Struct iteration yields Tuples.** Iterating a Struct produces
  immutable `[key value]` tuples; iterating a mutable Map keeps producing
  mutable `[key value]` vectors, preserving prior mutable-map behavior.
- **D-H1-6 — Schema library accepts both kinds.** `langsam.schema` recognizes
  Tuple/Vector and Struct/Map values and coerces by building a fresh collection
  of the input's kind rather than mutating in place.

## H2 decisions

- **D-H2-1 — Hash context lives on the VM.** `hash_seen: Vec<ObjId>` and
  `hash_depth: usize` carry the active-hash identity set across nested calls so
  re-entry through a user implementation or a callback into `hash` is detected.
  The set is cleared only when the outermost `hash_value` returns (success or
  error).
- **D-H2-2 — Identity-hash tag for opaque values.** Symbols, keywords,
  functions, natives, types, protocols, methods, namespaces, Vars, exceptions,
  string slices, iterators, and foreign values hash by handle. The last two are
  included to preserve the prior behavior of accepting them as map keys.
- **D-H2-3 — `hash` result is a direct `UInt`.** No second VM hash is applied
  to a user implementation's result; a non-`UInt` result is a `hash` error.

## H3 decisions

- **D-H3-1 — Admissibility is hashing success.** The error kind for inserting a
  non-hashable key is `hash` (the underlying failure), not `key`. The prior
  `key` error kind is retired.
- **D-H3-2 — Suppression is at the lookup boundary.** `key_hash_for_lookup`
  converts a `hash` failure into `None`; callers that require presence
  (`put!`, constructors) call `hash_value` directly and propagate.
- **D-H3-3 — Map equality clones both entry lists.** `equal_inner` copies each
  map's live entries out of the heap, then resolves keys with the
  protocol-aware equality path (stored key as the left operand). This trades
  hash-indexed equality for a simpler borrow story; correctness is unchanged.
- **D-H3-4 — Raw construction has an identity fallback.** `map_from_raw` indexes
  non-hashable raw entries by identity so the reader's syntax maps and copies of
  valid maps never panic. Runtime insertion never reaches this path.

## Post-H4 refinements

- **D-H4-1 — Nested equality dispatches `Equatable`.** `equal_element` tries the
  left operand's `Equatable` implementation before structural recursion and
  threads the caller's cycle-detection set, so elements, record fields, and
  map/struct entries all use the same `=` path as top-level comparisons.
- **D-H4-2 — Struct hash includes the entry count.** The struct hash folds the
  type tag, the live entry count, and the order-independent accumulator, as
  specified in `PLAN.md` §2.4.

## Superseding decision

- **D-S1 — `set-ref` is renamed `set-ref!`.** The reference-write primitive now
  carries the `!` mutation suffix, consistent with `put!`/`del!`/`swap!`/`inc!`/
  `dec!`. This supersedes the `set-ref` spelling used in
  `docs/20261130-initial-implementation/DECISIONS.md` (§ the mutation-operation
  table and the `set!` semantics entry). The `deref`/`set-ref!` read/write pair
  is now asymmetric in punctuation, but uniform with the rest of the mutation
  surface.

- **D-S2 — Map and Struct iteration both yield tuples.** Iterating a `Map` or a
  `Struct` produces immutable `[key value]` tuples. Entries are associations,
  not mutable containers, so exposing them as tuples avoids a misleading
  mutable value whose writes would not affect the source map, and keeps the two
  collection kinds consistent.
