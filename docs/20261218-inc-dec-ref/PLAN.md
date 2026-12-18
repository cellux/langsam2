# Strictly separate the `!` and `-ref!` mutation families

## Goal

Give the read-modify-write family the same shape as `set!`/`set-ref!`, with the
two forms **strictly separate** and no inference:

- `set!`, `swap!`, `inc!`, `dec!` rebind a **binding** (their target must be a
  symbol: a local, upvalue, or Var).
- `set-ref!`, `swap-ref!`, `inc-ref!`, `dec-ref!` write through a
  **`Reference`** (their target is evaluated and must be a `Reference`, e.g. a
  `gep` result).

## Scope

| binding (symbol target) | reference (`gep` target) |
|---|---|
| `set!` | `set-ref!` |
| `swap!` | `swap-ref!` |
| `inc!` | `inc-ref!` |
| `dec!` | `dec-ref!` |

- `src/compiler.rs`: `set!` requires a symbol target; a non-symbol target is a
  `syntax` error naming `set-ref!`. The now-unused form builders are removed.
- `src/vm.rs`: `native_swap`/`native_inc`/`native_dec` require a symbol target
  and otherwise raise `syntax` naming the `-ref!` form; `native_swap_ref` (and
  the `-ref!` sugar) is unchanged. `reference_set` reports kind `set-ref` and
  says `set-ref!` in its messages.
- Migrate the reference-through-a-symbol call sites to the `-ref!` names.
- `tests/core_test.l`, `CORE.md`, superseded notes in the historical decisions.

## Semantics

- `(inc! n)` → `(set! n (+ n 1))`; `(dec! n)`; `(swap! n f x)` →
  `(set! n (f n x))`.
- `(swap-ref! target f & args)` evaluates `target` once, reads it with `deref`,
  applies `f`, and writes the result back with `set-ref!`;
  `(inc-ref! target)`/`(dec-ref! target)` are `swap-ref!` with `+ 1`/`- 1`.
- No fallback: `(inc! (gep m :a))` is a `syntax` error (use `inc-ref!`), and
  `(set-ref! 5 1)` raises `set-ref` (`set-ref! expects a Reference`).
- `(inc! r)` where `r` is a symbol holding a `Reference` rebinds `r` (it does
  not mutate through it); `(inc-ref! r)` is the way to mutate through it.

## Compatibility

Breaking: `(set! expr value)` no longer evaluates `expr` to a `Reference` (use
`set-ref!`), and call sites passing a non-symbol to `swap!`/`inc!`/`dec!` move
to the `-ref!` names. No aliases are kept. Arity is unchanged.

## Verification

- `src/vm.rs` unit test `swap_family_separates_binding_and_reference`
  (binding, reference, the `syntax` errors, and `set-ref!` on a non-reference).
- `tests/core_test.l` covers binding targets and reference targets via the
  explicit `-ref!` names.
- `tests/tuple_struct.rs` asserts `set-ref!` on a tuple slice raises `set-ref`.
- `cargo fmt --check`, `cargo clippy --all-targets`, `cargo test` clean.
