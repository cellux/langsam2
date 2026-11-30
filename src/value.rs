//! Runtime values and heap handles.
//!
//! `Value` is the single runtime representation (D2): a `Copy` enum holding
//! either an immediate scalar or a [`ObjId`] handle into the object heap.

use std::fmt;

/// A handle to a heap-allocated object.
///
/// The handle is a slab slot index. In debug builds it also carries a
/// generation tag so that stale handles (pointing at a freed and reused slot)
/// are detected; release builds omit the tag (D2).
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct ObjId {
    index: u32,
    #[cfg(debug_assertions)]
    generation: u32,
}

impl ObjId {
    #[cfg(debug_assertions)]
    pub(crate) fn from_parts(index: u32, generation: u32) -> Self {
        ObjId { index, generation }
    }

    #[cfg(not(debug_assertions))]
    pub(crate) fn from_parts(index: u32, generation: u32) -> Self {
        let _ = generation;
        ObjId { index }
    }

    /// The slab slot index.
    pub fn index(self) -> u32 {
        self.index
    }

    #[cfg(debug_assertions)]
    pub(crate) fn generation(self) -> u32 {
        self.generation
    }
}

impl fmt::Debug for ObjId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        #[cfg(debug_assertions)]
        {
            write!(f, "#{}:{}", self.index, self.generation)
        }
        #[cfg(not(debug_assertions))]
        {
            write!(f, "#{}", self.index)
        }
    }
}

/// A Langsam runtime value.
///
/// Equality (`PartialEq`) is *identity/equivalence* (`eq`): immediates compare
/// by value, heap values by [`ObjId`]. Structural equality (`=`) is a separate
/// operation introduced in a later phase (D2/D4).
#[derive(Clone, Copy, Debug)]
pub enum Value {
    Nil,
    Bool(bool),
    Int(i64),
    UInt(u64),
    Float(f64),
    Char(char),
    Ref(ObjId),
}

impl Value {
    /// The `nil` value.
    pub const NIL: Value = Value::Nil;

    pub fn bool(value: bool) -> Self {
        Value::Bool(value)
    }

    pub fn int(value: i64) -> Self {
        Value::Int(value)
    }

    pub fn uint(value: u64) -> Self {
        Value::UInt(value)
    }

    pub fn float(value: f64) -> Self {
        Value::Float(value)
    }

    pub fn char(value: char) -> Self {
        Value::Char(value)
    }

    /// Wrap a heap handle as a value.
    pub fn object(id: ObjId) -> Self {
        Value::Ref(id)
    }

    /// The heap handle, if this value is a reference.
    pub fn as_ref_id(self) -> Option<ObjId> {
        match self {
            Value::Ref(id) => Some(id),
            _ => None,
        }
    }

    /// Visit the referenced object, if any.
    pub(crate) fn trace(self, visit: &mut dyn FnMut(ObjId)) {
        if let Value::Ref(id) = self {
            visit(id);
        }
    }
}

impl PartialEq for Value {
    fn eq(&self, other: &Self) -> bool {
        value_eq(*self, *other)
    }
}

impl Eq for Value {}

/// Identity/equivalence (`eq`), per D2/D4.
///
/// Floats canonicalize NaNs (all NaNs are equal) and treat signed zeroes as
/// equal, as required by `PLAN.md` §5.
fn value_eq(a: Value, b: Value) -> bool {
    match (a, b) {
        (Value::Nil, Value::Nil) => true,
        (Value::Bool(a), Value::Bool(b)) => a == b,
        (Value::Int(a), Value::Int(b)) => a == b,
        (Value::UInt(a), Value::UInt(b)) => a == b,
        (Value::Float(a), Value::Float(b)) => a == b || (a.is_nan() && b.is_nan()),
        (Value::Char(a), Value::Char(b)) => a == b,
        (Value::Ref(a), Value::Ref(b)) => a == b,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_copy<T: Copy>() {}

    #[test]
    fn value_is_copy_and_sixteen_bytes() {
        assert_copy::<Value>();
        assert_eq!(std::mem::size_of::<Value>(), 16);
    }

    #[test]
    fn immediates_compare_by_value() {
        assert_eq!(Value::int(1), Value::int(1));
        assert_ne!(Value::int(1), Value::int(2));
        assert_ne!(Value::int(1), Value::uint(1));
        assert_ne!(Value::int(1), Value::float(1.0));
        assert_eq!(Value::char('a'), Value::char('a'));
        assert_eq!(Value::NIL, Value::Nil);
    }

    #[test]
    fn float_nan_and_zero_semantics() {
        assert_eq!(Value::float(f64::NAN), Value::float(f64::NAN));
        assert_eq!(Value::float(0.0), Value::float(-0.0));
        assert_ne!(Value::float(1.0), Value::int(1));
    }
}
