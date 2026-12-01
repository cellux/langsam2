# Design Decisions

## Purpose

This file records the design decisions that shape the implementation across
phases. Decisions remain in force until explicitly superseded; changed
decisions are retained and linked to their replacements.

The decisions below (`DH1`–`DH7`) implement `PLAN.md` and refine `D2`/`D4`
from `docs/20261130-initial-implementation/DECISIONS.md`. They do not supersede
those decisions; they specialise the map representation that `D2` left as
"placeholder storage".

---

## DH1. Hybrid map representation

**Status:** accepted
**Blocks:** the map object, VM map operations, equality, iteration, `repr`.

### Decision

`Object::Map` holds a [`crate::map::Map`], an enum with two variants:

- `Map::Small(Vec<(Value, Value)>)` — a compact, insertion-ordered entry
  vector scanned linearly.
- `Map::Promoted(PromotedMap)` — an ordered `Vec<Option<(Value, Value)>>`
  (with `None` tombstones), a live-entry count, and a
  `HashMap<u64, Vec<usize>>` index from key hash to candidate entry indices.

The ordered entry vector is the sole source of truth for iteration and printed
order. The hash index is an accelerator only.

### Rationale

Small maps stay allocation-cheap and cache-friendly while the common case is
tiny; large maps avoid a full linear scan. Keeping one ordered vector in both
forms avoids a second ordering structure and makes "order is insertion order"
a local invariant.

### Alternatives considered

- Always hash-backed: rejected; overhead on the dominant small-map case.
- Persistent/immutable maps: out of scope per the initial plan.

---

## DH2. Promotion threshold and permanence

**Status:** accepted

### Decision

The inline limit is the compile-time constant `map::INLINE_LIMIT = 32`. A map
with **32** distinct entries remains `Small`. Inserting a **33rd distinct key**
promotes it. Updating an existing key at size 32 does **not** promote. Maps are
never demoted or compacted, even after deletions drive the live count below 32.

### Rationale

A single, easily stated threshold keeps tests and reasoning simple. Permanent
promotion avoids oscillation and the index-rebuild cost on every shrink.

---

## DH3. Tombstones and order

**Status:** accepted

### Decision

Deleting from a promoted map marks the ordered-vector slot vacant (`None`) and
removes its index from the hash bucket; it never shifts entries. Deleting from
a compact map removes the vector element (shifting later entries), matching the
previous behaviour. Updating an existing key changes only the value and keeps
its position. Inserting a new key appends. Delete-then-reinsert therefore
appends in both forms. Promoted maps are not compacted for now.

### Rationale

Tombstones keep the hash index valid without repairing other indices; removal
from a collision bucket is O(k) in the bucket size, expected O(1).

---

## DH4. Hashing

**Status:** accepted

### Decision

The VM computes a deterministic FNV-1a hash of a key:

- immediates hash by type tag and payload; `Float` canonicalises NaN and
  signed zeroes so the hash agrees with `=`;
- strings hash by content;
- lists (`Cons`) hash recursively over `car` and `cdr`;
- every other accepted heap object hashes by stable object identity.

The hash is internal and never exposed as Langsam data. When hashes collide,
the existing VM structural equality (`=`/`equal`) is authoritative.

### Rationale

Hash consistency with `=` is the only hard requirement; collisions are
correctness-neutral. FNV-1a is small, deterministic, dependency-free, and easy
to reproduce.

### OPEN / limitation

Identity hashing is used for object kinds that are not valid keys (vectors,
maps, records, buffers). Those keys are rejected on insertion, so the
inconsistency is unobservable for valid maps.

---

## DH5. Key validation and lookup behaviour

**Status:** accepted

### Decision

Keys are validated recursively:

- scalars, strings, symbols, keywords, and `nil` are always valid;
- lists are valid only when every reachable element is valid — mutable
  vectors, vector slices, maps, buffers, records, and references nested inside
  a list reject the whole key;
- cycles in a list key are rejected with the existing `cycle` error.

`put!` and compiled map literals reject an invalid key with a `key` error.
Lookup, presence (`contains?`), deletion (`del!`), and `gep` treat an invalid
key as **absent** and do not raise, matching the previous behaviour.

The raw constructor `Vm::alloc_map` (used by the reader and by copying) does
not validate: source-level map literals are validated when they are compiled
and executed, so `(raises? 'key (fn [] {[1] :bad}))` still holds while the
reader can still represent arbitrary quoted data.

### Rationale

Insertion is where a bad key can corrupt invariants, so it errors there.
Reads are total and never surprise, which matches the plan's "hashing is an
accelerator only".

---

## DH6. Copies are rebuilt from live entries

**Status:** accepted

### Decision

`copy` and `deepcopy` rebuild maps from their live entries only, so tombstones
are never carried into the copy. The rebuilt map uses the raw constructor and
is compact when it has at most `INLINE_LIMIT` entries.

### Rationale

A copy is a fresh value; preserving tombstone slots would leak an internal
representation detail into a new object and inflate its ordered vector.

---

## DH7. Equality

**Status:** accepted

### Decision

Map equality remains order-independent and compares live entries only. When a
map is promoted, membership is resolved through the hash index; otherwise it
falls back to a linear scan. Identical handles still short-circuit via `eq`.

### Rationale

Order independence is an existing guarantee (`PLAN.md` §11) and must not
regress. Hash-assisted membership keeps large-map equality from becoming
quadratic.
