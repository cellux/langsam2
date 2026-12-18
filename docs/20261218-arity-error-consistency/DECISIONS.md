# Design Decisions

## Purpose

This document records the design decisions that shape the implementation of
this milestone. Decisions remain in force across phases; when a decision
changes, the original is retained and explicitly marked as superseded by a new
decision rather than deleted.

---

## AE1. A wrong argument count is always `arity`

**Status:** accepted

Every native and every built-in callable reports the standard `arity` kind when
called with the wrong number of arguments, regardless of the values passed.
This continues RV4 (`docs/20261218-resolve-and-var-deref/`), which fixed
`resolve`/`qualify-symbol`, and applies it uniformly. Previously these raised
`proto`-era or semantic kinds — `syntax`, `invoke`, `type`, `slice`, `format`,
`apply` — or silently ignored extra arguments.

The argument count is checked before any value/shape check, so an argument-type
problem is still reported as `type`/`syntax` once the count is right.

## AE2. Ranges use dedicated helpers

**Status:** accepted

`arity_error_min(min, actual)` and `arity_error_range(min, max, actual)` join
`arity_error(expected, actual)`:

- `expected N arguments, got M`
- `expected at least N arguments, got M`
- `expected min to max arguments, got M`

They are `pub(crate)` so `protocols.rs` and `types.rs` can use them.

## AE3. Extra arguments are rejected

**Status:** accepted

Fixed-arity natives and built-in callables now reject extra arguments instead of
ignoring them (for example `(throw 1 2)`, `(in-ns 'a 'b)`, `(eval 'a 'ns 'x)`,
`({:a 1} :a :b)`, `(Vector @[1] @[2])`). Variadic forms keep their documented
minima (`require`, `refer`, `raise`, `format`, `swap!`, protocol methods).

## AE4. Scope boundaries

**Status:** accepted

Special forms (`def`, `fn`, `let`, `if`, `quote`, `try`, …) keep their `syntax`
errors: a malformed special form is a syntax problem, not a mistyped call, and
this matches the existing compiler treatment. Value/shape guards within natives
(`… must be an unqualified symbol`, `bindings must be a vector`, `:refer expects
a vector`) remain `syntax`/`type`. `ex-kind`/`ex-message` remain total
(returning `nil` for a missing payload), and `gc` takes no meaningful arguments.

Macro arity errors occur during expansion, so they carry kind `arity` but are
not catchable by `try`; this is a property of macro expansion, not of the error.
