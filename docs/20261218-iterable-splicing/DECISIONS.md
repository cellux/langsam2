# Design Decisions

## Purpose

This document records the design decisions that shape the implementation of
this milestone. Decisions remain in force across phases; when a decision
changes, the original is retained and explicitly marked as superseded by a new
decision rather than deleted.

---

## IS1. Materialisation accepts iterables, not just sequences

**Status:** accepted

`unquote-splicing`, `reverse`, and the `Vector`/`Tuple` conversions consume
*any* built-in iterable, matching `iter`. Previously they accepted only
`nil`, proper lists, tuples, and vectors via `sequence_items`, which was an
accidental narrowing: the language already has a single iterable abstraction,
and Clojure's `seq`-based splicing and Python's iterable unpacking both accept
any iterable.

The element types and order are exactly `iter`'s: strings/string slices yield
`Char`s, buffers yield `Int`s, and maps/structs yield immutable `[key value]`
tuples in insertion order.

## IS2. `sequence_items` stays the strict sequence predicate

**Status:** accepted

`Vm::sequence_items` is retained unchanged and keeps its remaining callers:
`:refer` option validation (which requires a vector of symbols) and the
`Vector`/`Tuple` structural-equality fast path. Widening the materialising
operations does not widen the notion of "sequence" used by those internal,
type-specific paths.

## IS3. One shared `iterable_items` helper

**Status:** accepted

`Vm::iterable_items` implements the accepted kinds once; `Vm::make_iterator`
delegates to it so the iterable domain is defined in a single place.
`iterable_items` returns `Option<Vec<Value>>` so callers keep their own error
kinds and messages.

## IS4. Error kinds and diagnostics are preserved

**Status:** accepted

Widening is a purely additive change: previously failing inputs that are now
iterable produce values, while every existing error is unchanged. `,@` still
raises `type`, `reverse` still raises `reverse`, the conversions still raise
`type`, and `iter` on an improper list keeps its specific
"cannot iterate an improper list" message (which `iterable_items` cannot carry,
so `make_iterator` special-cases it).

## IS5. Fast path preserved for sequences

**Status:** accepted

`iterable_items` matches the sequence kinds first and clones their items
directly; map/struct iteration still allocates a `[key value]` tuple per entry,
exactly as `make_iterator` did. No new allocation is introduced for the common
list/tuple/vector case.
