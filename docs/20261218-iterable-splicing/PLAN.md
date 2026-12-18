# Splice and materialise any iterable

## Goal

Make `unquote-splicing` (`,@`) and the other operations that *materialise the
elements of a value into a fresh sequence* accept any built-in iterable, not
only sequences. This removes the accidental gap where `` `(1 ,@"ab") `` or
`` `(1 ,@(slice v 1)) `` fail even though `(iter "ab")` and `(iter (slice v 1))`
succeed.

## Scope

The operations that materialise elements are:

- the `Append` opcode emitted for `,@`;
- `(reverse coll)`;
- the `(Vector x)` / `(Tuple x)` type conversions;
- the `ToVector` / `ToTuple` opcodes emitted for quasiquoted `@[...]` / `[...]`
  literals.

All of them currently call `Vm::sequence_items`, which accepts only `nil`,
proper lists, tuples, and vectors. This milestone introduces
`Vm::iterable_items`, which additionally covers strings, buffers, string/vector
slices, and maps/structs, and routes the operations above through it.

`Vm::sequence_items` remains the strict *sequence* predicate. Its remaining
callers (`:refer` option validation and the `Vector`/`Tuple` equality fast path)
are unchanged.

## Semantics

The accepted values and their element types are exactly those of `iter`:

- `nil` → nothing;
- proper lists, tuples, vectors → their elements;
- vector slices → the viewed elements;
- strings and string slices → `Char`s (codepoints);
- buffers → `Int`s (bytes);
- maps and structs → immutable `[key value]` tuples, in insertion order.

`reverse` returns a list of these elements reversed. `,@` appends them into the
enclosing quasiquoted list/tuple/vector. `(Vector x)`/`(Tuple x)` produce a
vector/tuple of them.

Improper lists remain non-iterable. Error kinds and messages are preserved:

| Operation | Kind | Message |
|---|---|---|
| `,@` | `type` | `cannot append a <Type>` |
| `reverse` | `reverse` | `cannot reverse a <Type>` |
| `(Vector x)` / `(Tuple x)` | `type` | `cannot convert a <Type> to a Vector/Tuple` |
| `iter` on an improper list | `iter` | `cannot iterate an improper list` |

## Implementation approach

1. Add `Vm::iterable_items(&mut self, value: Value) -> Option<Vec<Value>>`,
   returning the iteration-order elements of any built-in iterable and `None`
   otherwise (mirroring `make_iterator`'s accepted kinds).
2. Refactor `Vm::make_iterator` to delegate to `iterable_items`, preserving the
   specific improper-list diagnostic.
3. Switch `Append`, `ToVector`, `ToTuple`, `native_reverse`, and the `Vector`/
   `Tuple` arms of `Vm::type_new` to `iterable_items`, keeping their existing
   error kinds and messages.
4. Leave `sequence_items` and its strict callers untouched.

## Verification

- Rust unit tests for splicing/reversing/converting strings, buffers, slices,
  maps, and structs, plus the preserved error kinds and the improper-list
  diagnostic.
- `tests/core_test.l` coverage for the same, including the enclosing
  list/tuple/vector splice targets.
- `cargo fmt --check`, `cargo clippy --all-targets`, and `cargo test` all clean.
