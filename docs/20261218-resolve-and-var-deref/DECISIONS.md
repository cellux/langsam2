# Design Decisions

## Purpose

This document records the design decisions that shape the implementation of
this milestone. Decisions remain in force across phases; when a decision
changes, the original is retained and explicitly marked as superseded by a new
decision rather than deleted.

---

## RV1. `resolve-symbol` is renamed `resolve`

**Status:** accepted

The namespace-resolution native is now `(resolve sym)`, matching Clojure and
removing the redundant `-symbol` suffix (the function only accepts a symbol).
`qualify-symbol` keeps its name: it returns the resolved Var's fully-qualified
symbol, a job Clojure composes from `resolve` plus var metadata, so there is no
single-call Clojure name to adopt.

No compatibility alias is kept. A user `(defn resolve ...)` in the current
namespace shadows the core fallback, so reserving the word is not a barrier.

## RV2. `deref` reads a Var's root value

**Status:** accepted

`Vm::deref_value` gains a `Var` arm returning `var.root`, so
`(deref (resolve 'sym))` and `@(resolve 'sym)` reach the resolved value. This
makes `resolve` useful for more than a presence check, and mirrors Clojure's
`IDeref` on Vars.

Langsam has no `Unbound` sentinel: `Var::new` initialises `root` to `nil`, and
a declared-but-unset Var already reads as `nil` when referenced. `deref`
therefore returns `nil` for both "holds `nil`" and "unbound". Introducing an
unbound state would be a much larger change for little benefit, so this
milestone keeps the existing conflation and documents it.

Deref on other values (Iterator, Reference, Cons, Exception) is unchanged, and
`deref` remains extensible through the `Iterator` protocol for user types.

## RV3. Documentation policy

**Status:** accepted

`CORE.md` (living) is corrected in place: the `resolve` entry and the `deref`
accepted-values list. Historical plans, phases, and diary entries that name
`resolve-symbol` are left untouched as records; no prior decision document
named the native, so no superseded note is needed for the rename.

## RV4. `resolve` and `qualify-symbol` raise `arity` for wrong arity

**Status:** accepted

Both natives now check `args.len() != 1` and raise the standard `arity` error,
instead of reading `args.first()` and raising `syntax` for a missing argument
(and silently ignoring extra arguments). A non-symbol argument still raises
`type`. This matches the other unary natives, and fixes `(resolve 'a 'b)` and
`(qualify-symbol 'a 'b)`, which previously ignored the second argument.
