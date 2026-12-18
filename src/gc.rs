//! Non-moving mark-sweep garbage collection (D2).
//!
//! The collector is driven explicitly (there is no background or threshold
//! trigger in v1). It marks from the caller-supplied roots plus the heap's
//! permanent interned symbols and keywords, then frees every unmarked slot.

use crate::heap::Heap;
use crate::value::{ObjId, Value};

/// Result of a collection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GcStats {
    /// Number of live objects after the sweep.
    pub live: usize,
    /// Number of objects reclaimed by the sweep.
    pub freed: usize,
}

/// Mark from `roots` (and interned symbols/keywords) and sweep unreachable
/// objects.
pub fn collect(heap: &mut Heap, roots: &[Value]) -> GcStats {
    let capacity = heap.capacity();
    let mut marked = vec![false; capacity];
    let mut stack: Vec<ObjId> = Vec::new();

    for &root in roots {
        if let Value::Ref(id) = root {
            mark(id, &mut marked, &mut stack);
        }
    }
    for id in heap.interned_ids() {
        mark(id, &mut marked, &mut stack);
    }

    while let Some(id) = stack.pop() {
        heap.get(id).trace(&mut |child| {
            mark(child, &mut marked, &mut stack);
        });
    }

    let mut freed = 0;
    for (index, is_marked) in marked.iter().enumerate() {
        if !is_marked && heap.is_allocated(index) {
            heap.free_index(index as u32);
            freed += 1;
        }
    }

    GcStats {
        live: heap.len(),
        freed,
    }
}

fn mark(id: ObjId, marked: &mut [bool], stack: &mut Vec<ObjId>) {
    let index = id.index() as usize;
    if !marked[index] {
        marked[index] = true;
        stack.push(id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::heap::Object;

    fn cons(heap: &mut Heap, car: Value, cdr: Value) -> Value {
        Value::object(heap.alloc(Object::Cons { car, cdr }))
    }

    fn string(heap: &mut Heap, value: &str) -> Value {
        Value::object(heap.alloc(Object::String(value.into())))
    }

    #[test]
    fn reachable_objects_survive() {
        let mut heap = Heap::new();
        let a = string(&mut heap, "a");
        let b = string(&mut heap, "b");
        let tail = cons(&mut heap, b, Value::NIL);
        let list = cons(&mut heap, a, tail);
        assert_eq!(heap.len(), 4);

        let stats = collect(&mut heap, &[list]);
        assert_eq!(stats.freed, 0);
        assert_eq!(stats.live, 4);
    }

    #[test]
    fn unreachable_objects_are_reclaimed() {
        let mut heap = Heap::new();
        let _keep = string(&mut heap, "keep");
        let _drop = string(&mut heap, "drop");
        assert_eq!(heap.len(), 2);

        // `_drop` is not a root.
        let stats = collect(&mut heap, &[]);
        assert_eq!(stats.freed, 2);
        assert_eq!(stats.live, 0);
        assert_eq!(heap.capacity(), 2, "slots are retained for reuse");
    }

    #[test]
    fn cycles_are_collected() {
        let mut heap = Heap::new();
        let a = heap.alloc(Object::Cons {
            car: Value::NIL,
            cdr: Value::NIL,
        });
        let b = heap.alloc(Object::Cons {
            car: Value::NIL,
            cdr: Value::object(a),
        });
        // Close the cycle: a.cdr = b.
        match heap.get_mut(a) {
            Object::Cons { cdr, .. } => *cdr = Value::object(b),
            other => panic!("unexpected object: {other:?}"),
        }
        assert_eq!(heap.len(), 2);

        let stats = collect(&mut heap, &[]);
        assert_eq!(stats.freed, 2, "an unreachable cycle must be collected");
        assert_eq!(stats.live, 0);
    }

    #[test]
    fn reachable_cycle_survives() {
        let mut heap = Heap::new();
        let a = heap.alloc(Object::Cons {
            car: Value::NIL,
            cdr: Value::NIL,
        });
        let b = heap.alloc(Object::Cons {
            car: Value::NIL,
            cdr: Value::object(a),
        });
        match heap.get_mut(a) {
            Object::Cons { cdr, .. } => *cdr = Value::object(b),
            other => panic!("unexpected object: {other:?}"),
        }

        let stats = collect(&mut heap, &[Value::object(a)]);
        assert_eq!(stats.freed, 0);
        assert_eq!(stats.live, 2);
    }

    #[test]
    fn interned_symbols_and_keywords_are_permanent_roots() {
        let mut heap = Heap::new();
        heap.intern_symbol(None, "s");
        heap.intern_keyword(None, "k");

        let stats = collect(&mut heap, &[]);
        assert_eq!(stats.freed, 0);
        assert_eq!(stats.live, 2);
    }

    #[test]
    fn stress_large_graph_with_generation_tags() {
        // Build a long list, then drop it and collect. This exercises slot
        // reuse and, in debug builds, generation-tag checking on every access.
        let mut heap = Heap::new();
        let mut list = Value::NIL;
        for i in 0..10_000 {
            list = cons(&mut heap, Value::int(i), list);
        }
        let built = heap.len();
        assert_eq!(built, 10_000);

        // Reachable: nothing freed.
        let stats = collect(&mut heap, &[list]);
        assert_eq!(stats.freed, 0);
        assert_eq!(stats.live, built);

        // Drop the root: everything freed, then the slots are reused.
        let stats = collect(&mut heap, &[]);
        assert_eq!(stats.freed, built);
        assert_eq!(stats.live, 0);

        let mut rebuilt = Value::NIL;
        for i in 0..10_000 {
            rebuilt = cons(&mut heap, Value::int(i), rebuilt);
        }
        assert_eq!(heap.len(), 10_000);
        assert_eq!(heap.capacity(), built, "slots should be reused, not grown");
        let _ = rebuilt;
    }
}
