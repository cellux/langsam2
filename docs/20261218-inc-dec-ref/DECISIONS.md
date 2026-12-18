# Design Decisions

## Purpose

This document records the design decisions that shape the implementation of
this milestone. Decisions remain in force across phases; when a decision
changes, the original is retained and explicitly marked as superseded by a new
decision rather than deleted.

---

## IR1. `inc!`/`dec!`/`swap!` infer the location; `-ref!` forces a reference

**Status:** superseded by IR6 (the fallback was removed)

The `set!`/`set-ref!` convention is lifted to the read-modify-write family:

- `swap!`/`inc!`/`dec!` mirror `set!`: a **symbol** target names a binding and
  is rebound; any other target is evaluated once to a `Reference` and written
  through.
- `swap-ref!`/`inc-ref!`/`dec-ref!` mirror `set-ref!`: the target's *value* is
  always treated as a `Reference`, even when the target is a symbol.

This gives `(inc! n)` on locals/upvalues/Vars without boxing locals into cells,
and keeps first-class references usable: a reference held in a local is updated
with `(inc-ref! r)`, not `(inc! r)`.

## IR2. Syntax-based inference, not a runtime type test

**Status:** superseded by IR6 (there is no inference at all)

The macro inspects the *unevaluated* target form at expansion time
(`vm.symbol_parts`), exactly as the `set!` special form does, rather than
emitting a runtime `reference?` branch. This keeps the meaning of a call
determined by its syntax (learnable and predictable) and avoids a
type-dependent overload of `*!`.

## IR3. Breaking rename, no aliases

**Status:** accepted

`(inc! sym)`/`(dec! sym)`/`(swap! sym …)` where `sym` holds a `Reference`
previously mutated through it; it now rebinds `sym`. Such call sites migrate to
the `-ref!` variants. No compatibility alias is kept; Langsam has no users.

## IR4. `inc!`/`dec!` stay sugar

**Status:** accepted

`inc!`/`dec!` expand to `swap!` and `inc-ref!`/`dec-ref!` to `swap-ref!`, so
there is one primitive per location kind. Arity is unchanged: the family raises
`arity` for a wrong count (extended to the `-ref!` names).

## IR5. Documentation policy

**Status:** accepted

`CORE.md` (living) is updated in place. The historical statements that the
`swap!`-family macros "operate on references" are marked superseded in place in
`docs/20261130-initial-implementation/DECISIONS.md`, pointing at this milestone.

## IR6. No automatic fallback; `X!` and `X-ref!` are strictly separate

**Status:** accepted (supersedes IR1 and IR2)

Inference based on the target's syntax is hidden magic: the same `set!`/`inc!`
means two different things depending on the shape of its target, which a reader
cannot see without knowing the rule, and it makes the newly explicit `-ref!`
names redundant for expression targets.

The two families are therefore strictly separate:

- `set!`/`swap!`/`inc!`/`dec!` require a **symbol** target and rebind that
  binding; a non-symbol target is a compile-time `syntax` error naming the
  matching `-ref!` form.
- `set-ref!`/`swap-ref!`/`inc-ref!`/`dec-ref!` evaluate their target and
  require a `Reference`.

`reference_set` now reports kind `set-ref` and says `set-ref!` in its messages
(previously it said `set!` and raised kind `set`, reachable only through the
removed `set!` fallback). This completes the milestone: `!` always mutates a
binding and `-ref!` always mutates through a `Reference`.
