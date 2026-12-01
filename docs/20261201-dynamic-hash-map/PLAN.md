# Dynamic hash-backed maps

## Purpose

Replace Langsam's currently linear, insertion-ordered map representation with a hybrid representation that remains compact for small maps and provides hash-indexed lookup for large maps, without changing observable map semantics.

## Goals

- Store maps as an ordered vector of entries while they contain at most 32 entries.
- Promote a map when inserting its 33rd distinct key.
- Keep promoted maps hash-backed permanently, even if they later shrink below 32 live entries.
- Preserve insertion order for iteration, printing, `keys`, `vals`, and related operations.
- Preserve existing update, deletion, reinsertion, and order-independent map equality semantics.
- Preserve the same key semantics for compact and promoted maps.
- Use `HashMap<u64, Vec<entry-index>>` as the lookup index for promoted maps, with VM equality resolving hash collisions.
- Recursively reject mutable or otherwise non-hash-stable values nested inside list keys.
- Treat hashing as an accelerator only; invalid lookup keys behave as absent, matching current `get`/`contains?`/`del!` behavior.
- Keep the threshold as a compile-time implementation constant.

## Non-goals

- Exposing a new hash-table or hash-set type to Langsam code.
- Changing the public map API or map equality semantics.
- Reordering entries based on hash-table bucket order.
- Automatically demoting promoted maps.
- Compacting promoted maps after tombstones accumulate, for now.

## Current implementation to change

Langsam currently represents `Object::Map` as a `Vec<(Value, Value)>`. Map lookup, presence checks, updates, and deletion use a linear scan through that vector. Map iteration and printed representation already follow entry order, while map equality compares key/value membership without requiring equal insertion order.

The implementation must audit all map-related paths, including literals, `get`, `contains?`, `put!`, `del!`, `gep`, iteration, copying, deep copying, equality, representation, length, garbage-collector tracing, and any helper APIs exposing map entries.

## Proposed representation

Introduce an internal map representation with an inline/small variant and a promoted/large variant. The exact Rust names may follow existing conventions, but the large variant should contain:

- an ordered entry vector containing optional `(Value, Value)` pairs, where `None` represents a tombstone;
- a live-entry count;
- a `HashMap<u64, Vec<usize>>` mapping each key hash to candidate entry indices.

The ordered vector is the sole source for iteration and representation order. The hash index is only an accelerator. A lookup computes the requested key's hash, visits the candidate indices for that hash, skips any stale/tombstoned index defensively, and uses the existing VM equality operation to identify the matching key. Hash collisions must therefore remain correct and observable only as a possible additional equality comparison.

Promoted maps use tombstones: deleting an entry marks its ordered-vector slot vacant and removes its index from the corresponding hash bucket. This keeps ordinary deletion from shifting entries or repairing other indices. Removing an index from its collision bucket is O(k), where k is the number of candidates sharing that hash, and is acceptable; under normal hash distribution this is expected O(1). Iteration skips vacant slots, and a later insertion appends a new slot so delete-then-reinsert preserves append semantics. Promoted maps are never compacted for now, even when tombstones accumulate. Updating an existing key changes only its value and keeps its original position. Inserting a new key appends it.

## Promotion

Use a compile-time constant for the inline limit, set to 32. A map with exactly 32 distinct entries remains compact. Inserting a 33rd distinct key allocates the promoted representation, transfers entries in their existing order, computes every key hash, and builds the hash index. Updating an existing key at size 32 does not promote the map.

Map literals and all mutation paths must use the same insertion logic so that promotion and duplicate-key behavior are consistent.

## Key stability and hashing

Preserve the current accepted-key domain for immutable and identity-stable values, while strengthening list-key validation recursively. A list key is valid only when every value reachable through its list elements is hash-stable; mutable vectors, vector slices, maps, buffers, records, references, and any other currently invalid key values must be rejected even when nested in a list. Accepted opaque heap values whose Langsam equality is identity-based remain valid and use their stable object identity for hashing. Apply this validation consistently to map literals and `put!` for both representations.

Implement a VM-aware, deterministic key hash that covers every value type still accepted as a map key and is consistent with the existing type-strict/structural equality rules, including numeric edge cases and recursively hashed list contents. The hash is an internal lookup aid and is not exposed as Langsam data. If multiple keys have the same hash, equality remains authoritative.

The implementation should account for the heap access required by structural equality and hashing rather than relying on `Value`'s Rust identity/equality traits where those would differ from Langsam equality. Hashing must canonicalize values such as NaNs and signed zeroes according to equality. Hashing and validation should detect or reject cyclic key structures consistently with the existing cycle errors rather than looping indefinitely.

A non-hash-stable key is rejected when inserted, including when nested in a list key. Supplying such a key to lookup, presence, or deletion operations does not raise an error; it simply cannot match an existing valid key and is treated as absent.

## Compatibility and semantics

- `get`, keyword invocation, `contains?`, `put!`, `del!`, and `gep` must work identically before and after promotion.
- `keys`, `vals`, iteration, `repr`, and any map traversal must use the ordered entry vector, skipping tombstones.
- The public map length and `count` report live entries, not tombstone slots.
- Updating an existing key retains its insertion position.
- Deleting and reinserting a key appends it.
- Map equality remains order-independent and must not accidentally become dependent on hash bucket order or insertion order; when a hash index is available, equality may use hash-assisted membership lookup.
- Small and promoted maps must produce the same errors for invalid keys, missing keys, unsupported operations, and malformed values.
- A newly created shallow or deep copy may be rebuilt as a compact map from its live entries, even if the source was previously promoted.

## Testing and verification

Add focused tests for:

1. maps at sizes 31, 32, and 33;
2. promotion caused only by a new key;
3. lookup, update, deletion, tombstone handling, and reinsertion after promotion;
4. insertion order across promotion and after deletion;
5. live counts and iteration, `keys`, `vals`, and `repr` order;
6. order-independent equality between differently ordered maps;
7. forced or constructed hash collisions resolved by equality;
8. every supported key category, including nested list keys;
9. recursive rejection of mutable values inside list keys;
10. map literals and `put!` following the same promotion and validation rules;
11. copying, deep copying, garbage collection, and module/core behavior involving maps;
12. invalid lookup keys treated as absent and accepted identity-based key objects hashed consistently;
13. `tests/core_test.l` contains a focused section demonstrating map behavior, including ordering, promotion, mutation, and key semantics.

Run the existing Rust and golden-script test suites, formatting/lint checks, and—if the repository has suitable infrastructure—small-versus-large lookup benchmarks to verify that promoted maps avoid a linear scan of all entries.

## Deliverables

- Updated map object representation and VM map operations.
- VM-aware hashing and recursive key-stability validation.
- Regression tests covering semantics, promotion, collisions, tombstones, and ordering.
- Updated documentation describing the hybrid representation and its threshold.
- Passing formatting, lint, and test checks.
