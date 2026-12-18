# Rename `resolve-symbol` and let `deref` read Vars

## Goal

1. Rename the namespace-resolution native from `resolve-symbol` to `resolve`,
   matching Clojure and dropping a redundant `-symbol` suffix.
2. Let `deref` (and `@` sugar) read a `Var`'s root value, so a resolved Var is
   useful for more than a presence check.

## Scope

- `src/vm.rs`: the native registration and its Rust function; the two error
  messages; `Vm::deref_value` gains a `Var` arm; the affected unit tests.
- `tests/core_test.l`: the `resolve-symbol` assertions plus new `deref`-on-Var
  coverage.
- `CORE.md`: the `resolve` entry and the `deref` accepted-values list.
- This milestone's records.

`qualify-symbol` is unchanged: it names the resolved Var and returns the
fully-qualified symbol, which Clojure has no single-call equivalent for.

## Semantics

- `(resolve sym)` takes exactly one symbol (wrong arity raises `arity`; a
  non-symbol raises `type`) and returns the `Var` the symbol resolves to in the
  current namespace, or `nil`. Resolution is namespace-level (refers, namespace
  Vars, then the `langsam.core` fallback), so special forms — which are not
  Vars — resolve to `nil`, and macros (which are Vars) resolve.
- `(deref var)` returns the Var's root value. `@var` is the same via the deref
  sugar. `deref` on a non-Var is unchanged (Iterator, Reference, Cons,
  Exception).

The one limitation: Langsam has no `Unbound` sentinel. `Var::new` sets the root
to `nil`, and referencing a declared-but-unset Var already yields `nil`, so
`deref` cannot distinguish "holds `nil`" from "unbound" and returns `nil` for
both. This keeps `deref` consistent with Var reads elsewhere.

## Verification

- Rust unit tests cover `resolve` (present, absent, qualified) and deref of a
  core Var, a user Var holding a value, and a Var holding `nil`.
- `tests/core_test.l` covers the same at the language level, including that the
  old `resolve-symbol` name no longer resolves.
- `cargo fmt --check`, `cargo clippy --all-targets`, and `cargo test` clean.
