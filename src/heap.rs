//! The object heap: slab storage, allocation, and interning.
//!
//! P2 stores only the data each object kind needs to exist and to be traced by
//! the collector. Operations on these objects arrive in later phases. The
//! `Map` variant in particular is placeholder storage that becomes a hash table
//! in P8.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::fmt;
use std::hash::{Hash, Hasher};
use std::ops::Deref;
use std::rc::Rc;

use crate::bytecode::FunctionProto;
use crate::error::Result;
use crate::map::Map;
use crate::namespace::{Namespace, Var};
use crate::value::{ObjId, Value};
use crate::vm::Vm;

/// The Rust implementation of a native function.
///
/// Natives receive their evaluated arguments and return a value. They must
/// register any live values they allocate through the VM root stack if they
/// can trigger collection.
pub type NativeFn = fn(&mut Vm, &[Value]) -> Result<Value>;

/// A heap-allocated object.
///
/// P2 defines every object kind named in D2 as storage only. Several variants
/// are not constructed or read until the phases that implement their
/// operations, hence the module-scoped allowance below.
#[allow(dead_code)]
#[derive(Debug)]
pub enum Object {
    String(Box<str>),
    Buffer(Vec<u8>),
    Symbol {
        /// The optional interned namespace component.
        namespace: Option<InternedText>,
        /// The interned local-name component.
        name: InternedText,
    },
    Keyword {
        /// The optional interned namespace component.
        namespace: Option<InternedText>,
        /// The interned local-name component.
        name: InternedText,
    },
    Cons {
        car: Value,
        cdr: Value,
    },
    Vector(Vec<Value>),
    /// An immutable sequence (P18). Structural equality and hashing.
    Tuple(Vec<Value>),
    /// An immutable associative collection (P18). Structural,
    /// order-independent equality and hashing.
    Struct(Map),
    /// A shared view over a vector's elements (P8). Writes go to the base.
    VectorSlice {
        base: ObjId,
        start: usize,
        end: usize,
    },
    /// A read-only view over a string's codepoints (P8).
    StringSlice {
        base: ObjId,
        start: usize,
        end: usize,
    },
    /// An explicit mutable reference into a map or vector (P8).
    Reference {
        collection: ObjId,
        key: Value,
    },
    /// A snapshot iterator over a sequence (P8).
    Iterator {
        items: Vec<Value>,
        index: usize,
        consumed: bool,
    },
    /// A hybrid map: compact below the inline limit, hash-backed afterwards.
    Map(Map),
    Record {
        descriptor: ObjId,
        fields: Vec<Value>,
    },
    Function {
        proto: Rc<FunctionProto>,
        upvalues: Vec<Rc<RefCell<Upvalue>>>,
    },
    Native {
        name: Box<str>,
        function: NativeFn,
    },
    Type {
        name: Box<str>,
        id: u32,
        parent: Option<ObjId>,
        fields: Vec<Box<str>>,
        /// User metadata (a map or `nil`).
        meta: Value,
        /// Whether this is a built-in descriptor. Built-in types use the
        /// runtime fast paths and are closed to built-in-protocol overrides;
        /// user types dispatch through the protocol extension table (P9/P10).
        builtin: bool,
    },
    Protocol {
        name: Box<str>,
        methods: Vec<Box<str>>,
    },
    /// A callable that dispatches to a protocol implementation (P9).
    Method {
        protocol: ObjId,
        name: Box<str>,
    },
    Namespace(Namespace),
    Var(Var),
    Exception {
        payload: Value,
    },
    Foreign {
        kind: Box<str>,
    },
}

/// Interned component text shared by symbols and keywords.
///
/// A handle is a reference-counted string with content-based equality and
/// hashing, so two spellings of the same component compare and hash alike.
/// Handles are produced only by [`Heap::intern_text`]; ordinary Langsam strings
/// are never wrapped in one, which keeps them non-interned and collectable.
#[derive(Clone, Debug)]
pub struct InternedText(Rc<str>);

impl InternedText {
    fn new(text: &str) -> Self {
        InternedText(Rc::from(text))
    }

    /// The text as a string slice.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl Deref for InternedText {
    type Target = str;

    fn deref(&self) -> &str {
        &self.0
    }
}

impl std::borrow::Borrow<str> for InternedText {
    fn borrow(&self) -> &str {
        &self.0
    }
}

impl PartialEq for InternedText {
    fn eq(&self, other: &Self) -> bool {
        self.as_str() == other.as_str()
    }
}

impl Eq for InternedText {}

impl Hash for InternedText {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.as_str().hash(state);
    }
}

impl fmt::Display for InternedText {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// The `(namespace, name)` components of an interned symbol or keyword.
pub type InternedParts = (Option<InternedText>, InternedText);

/// The state of a captured variable (D1 open/closed upvalues).
#[derive(Debug, Clone, Copy)]
pub enum UpvalueState {
    /// Points at a live stack slot (the enclosing frame's register).
    Open(usize),
    /// Owns the value; the enclosing frame has returned or the scope exited.
    Closed(Value),
}

/// A shared, mutable upvalue cell.
#[derive(Debug)]
pub struct Upvalue {
    pub state: UpvalueState,
}

impl Upvalue {
    pub fn open(index: usize) -> Self {
        Upvalue {
            state: UpvalueState::Open(index),
        }
    }

    pub fn closed(value: Value) -> Self {
        Upvalue {
            state: UpvalueState::Closed(value),
        }
    }
}

impl Object {
    /// The diagnostic type name of this object.
    pub fn kind(&self) -> &'static str {
        match self {
            Object::String(_) => "String",
            Object::Buffer(_) => "Buffer",
            Object::Symbol { .. } => "Symbol",
            Object::Keyword { .. } => "Keyword",
            Object::Cons { .. } => "Cons",
            Object::Vector(_) => "Vector",
            Object::Tuple(_) => "Tuple",
            Object::Struct(_) => "Struct",
            Object::VectorSlice { .. } => "VectorSlice",
            Object::StringSlice { .. } => "StringSlice",
            Object::Reference { .. } => "Reference",
            Object::Iterator { .. } => "Iterator",
            Object::Map(_) => "Map",
            Object::Record { .. } => "Record",
            Object::Function { .. } => "Function",
            Object::Native { .. } => "Native",
            Object::Type { .. } => "Type",
            Object::Protocol { .. } => "Protocol",
            Object::Method { .. } => "Method",
            Object::Namespace(_) => "Namespace",
            Object::Var(_) => "Var",
            Object::Exception { .. } => "Exception",
            Object::Foreign { .. } => "Foreign",
        }
    }

    /// Visit every object directly referenced by this object.
    pub fn trace(&self, visit: &mut dyn FnMut(ObjId)) {
        match self {
            Object::Cons { car, cdr } => {
                car.trace(visit);
                cdr.trace(visit);
            }
            Object::Vector(items) => {
                for item in items {
                    item.trace(visit);
                }
            }
            Object::Tuple(items) => {
                for item in items {
                    item.trace(visit);
                }
            }
            Object::Struct(map) => {
                for (key, value) in map.iter_live() {
                    key.trace(visit);
                    value.trace(visit);
                }
            }
            Object::VectorSlice { base, .. } | Object::StringSlice { base, .. } => visit(*base),
            Object::Reference { collection, key } => {
                visit(*collection);
                key.trace(visit);
            }
            Object::Iterator { items, .. } => {
                for item in items {
                    item.trace(visit);
                }
            }
            Object::Map(entries) => {
                for (key, value) in entries.iter_live() {
                    key.trace(visit);
                    value.trace(visit);
                }
            }
            Object::Record { descriptor, fields } => {
                visit(*descriptor);
                for field in fields {
                    field.trace(visit);
                }
            }
            Object::Function { proto, upvalues } => {
                proto.trace_constants(visit);
                for upvalue in upvalues {
                    if let UpvalueState::Closed(value) = upvalue.borrow().state {
                        value.trace(visit);
                    }
                }
            }
            Object::Var(var) => var.root.trace(visit),
            Object::Namespace(namespace) => {
                for id in namespace.vars.values() {
                    visit(*id);
                }
                for id in namespace.aliases.values() {
                    visit(*id);
                }
                for id in namespace.refers.values() {
                    visit(*id);
                }
            }
            Object::Exception { payload } => payload.trace(visit),
            Object::Type { parent, .. } => {
                if let Some(parent) = parent {
                    visit(*parent);
                }
            }
            Object::Method { protocol, .. } => visit(*protocol),
            Object::String(_)
            | Object::Buffer(_)
            | Object::Symbol { .. }
            | Object::Keyword { .. }
            | Object::Native { .. }
            | Object::Protocol { .. }
            | Object::Foreign { .. } => {}
        }
    }
}

/// The slab heap.
///
/// Slots are allocated by pushing to `slots` and reclaimed by pushing their
/// index onto `free`. Reclaimed slots are reused. In debug builds each slot
/// carries a generation that is bumped on free, so a handle to a reclaimed
/// slot can be recognized as stale.
pub struct Heap {
    slots: Vec<Option<Object>>,
    free: Vec<u32>,
    #[cfg(debug_assertions)]
    generations: Vec<u32>,
    texts: HashSet<InternedText>,
    symbols: HashMap<InternedParts, ObjId>,
    keywords: HashMap<InternedParts, ObjId>,
    live: usize,
    allocations: usize,
}

impl Default for Heap {
    fn default() -> Self {
        Self::new()
    }
}

impl Heap {
    pub fn new() -> Self {
        Heap {
            slots: Vec::new(),
            free: Vec::new(),
            #[cfg(debug_assertions)]
            generations: Vec::new(),
            texts: HashSet::new(),
            symbols: HashMap::new(),
            keywords: HashMap::new(),
            live: 0,
            allocations: 0,
        }
    }

    /// Allocate a new object, reusing a freed slot when possible.
    pub fn alloc(&mut self, object: Object) -> ObjId {
        let index = match self.free.pop() {
            Some(index) => {
                self.slots[index as usize] = Some(object);
                index
            }
            None => {
                let index = self.slots.len() as u32;
                self.slots.push(Some(object));
                #[cfg(debug_assertions)]
                self.generations.push(0);
                index
            }
        };
        self.live += 1;
        self.allocations += 1;
        self.make_id(index)
    }

    fn make_id(&self, index: u32) -> ObjId {
        #[cfg(debug_assertions)]
        let generation = self.generations[index as usize];
        #[cfg(not(debug_assertions))]
        let generation = 0;
        ObjId::from_parts(index, generation)
    }

    /// Borrow an object by handle.
    ///
    /// In debug builds this asserts that the handle is not stale.
    pub fn get(&self, id: ObjId) -> &Object {
        let index = id.index() as usize;
        let slot = self.slots[index].as_ref();
        #[cfg(debug_assertions)]
        assert_eq!(
            self.generations[index],
            id.generation(),
            "stale ObjId (object was freed and its slot reused)"
        );
        slot.unwrap_or_else(|| panic!("ObjId {} points to a freed slot", id.index()))
    }

    /// Mutably borrow an object by handle.
    ///
    /// In debug builds this asserts that the handle is not stale. Used from
    /// `Vm::obj_mut`; first exercised by the compiler in P3–P4.
    #[allow(dead_code)]
    pub fn get_mut(&mut self, id: ObjId) -> &mut Object {
        let index = id.index() as usize;
        #[cfg(debug_assertions)]
        assert_eq!(
            self.generations[index],
            id.generation(),
            "stale ObjId (object was freed and its slot reused)"
        );
        self.slots[index]
            .as_mut()
            .unwrap_or_else(|| panic!("ObjId {} points to a freed slot", id.index()))
    }

    /// Whether the slot at `index` currently holds an object.
    pub fn is_allocated(&self, index: usize) -> bool {
        matches!(self.slots.get(index), Some(Some(_)))
    }

    /// Free the slot at `index` if it is allocated. Used by the collector.
    pub fn free_index(&mut self, index: u32) {
        let slot = &mut self.slots[index as usize];
        if slot.is_some() {
            *slot = None;
            #[cfg(debug_assertions)]
            {
                self.generations[index as usize] = self.generations[index as usize].wrapping_add(1);
            }
            self.free.push(index);
            self.live -= 1;
        }
    }

    /// Number of live objects.
    pub fn len(&self) -> usize {
        self.live
    }

    /// Total number of allocations since the heap was created.
    pub fn allocations(&self) -> usize {
        self.allocations
    }

    #[allow(dead_code)]
    pub fn is_empty(&self) -> bool {
        self.live == 0
    }

    /// Number of allocated slab slots (including free slots).
    pub fn capacity(&self) -> usize {
        self.slots.len()
    }

    /// Intern a component of symbol/keyword text, returning a shared handle.
    ///
    /// Component text is used only by interned symbols and keywords and may
    /// remain permanently interned in this milestone.
    pub fn intern_text(&mut self, text: &str) -> InternedText {
        if let Some(existing) = self.texts.get(text) {
            return existing.clone();
        }
        let handle = InternedText::new(text);
        self.texts.insert(handle.clone());
        handle
    }

    /// Intern a symbol by its `(namespace, name)` components, returning the
    /// existing handle if present.
    ///
    /// Interned symbols are permanent: the collector treats them as roots.
    pub fn intern_symbol(&mut self, namespace: Option<&str>, name: &str) -> ObjId {
        let key = (
            namespace.map(|ns| self.intern_text(ns)),
            self.intern_text(name),
        );
        if let Some(&id) = self.symbols.get(&key) {
            return id;
        }
        let id = self.alloc(Object::Symbol {
            namespace: key.0.clone(),
            name: key.1.clone(),
        });
        self.symbols.insert(key, id);
        id
    }

    /// Intern a keyword by its `(namespace, name)` components, returning the
    /// existing handle if present.
    ///
    /// Interned keywords are permanent: the collector treats them as roots.
    pub fn intern_keyword(&mut self, namespace: Option<&str>, name: &str) -> ObjId {
        let key = (
            namespace.map(|ns| self.intern_text(ns)),
            self.intern_text(name),
        );
        if let Some(&id) = self.keywords.get(&key) {
            return id;
        }
        let id = self.alloc(Object::Keyword {
            namespace: key.0.clone(),
            name: key.1.clone(),
        });
        self.keywords.insert(key, id);
        id
    }

    /// Handles of all interned symbols and keywords (collector roots).
    pub fn interned_ids(&self) -> impl Iterator<Item = ObjId> + '_ {
        self.symbols.values().chain(self.keywords.values()).copied()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn string(heap: &mut Heap, value: &str) -> ObjId {
        heap.alloc(Object::String(value.into()))
    }

    #[test]
    fn slab_allocates_and_grows() {
        let mut heap = Heap::new();
        let a = string(&mut heap, "a");
        let b = string(&mut heap, "b");
        assert_eq!(a.index(), 0);
        assert_eq!(b.index(), 1);
        assert_eq!(heap.len(), 2);
        assert_eq!(heap.capacity(), 2);
        assert!(heap.is_allocated(0));
        assert!(heap.is_allocated(1));
    }

    #[test]
    fn slab_reuses_freed_slots() {
        let mut heap = Heap::new();
        let a = string(&mut heap, "a");
        let b = string(&mut heap, "b");
        heap.free_index(a.index());
        assert_eq!(heap.len(), 1);
        assert!(!heap.is_allocated(a.index() as usize));

        let c = string(&mut heap, "c");
        assert_eq!(c.index(), a.index(), "freed slot should be reused");
        assert_eq!(heap.capacity(), 2);
        assert_eq!(heap.len(), 2);
        let _ = b;
    }

    #[test]
    fn get_returns_allocated_objects() {
        let mut heap = Heap::new();
        let id = string(&mut heap, "hello");
        match heap.get(id) {
            Object::String(s) => assert_eq!(&**s, "hello"),
            other => panic!("unexpected object: {other:?}"),
        }
    }

    #[test]
    fn symbols_and_keywords_intern_by_components() {
        let mut heap = Heap::new();
        let a = heap.intern_symbol(None, "foo");
        let b = heap.intern_symbol(None, "foo");
        assert_eq!(a, b, "same symbol pair must intern to the same id");
        let qualified = heap.intern_symbol(Some("ns"), "foo");
        assert_ne!(a, qualified, "unqualified and qualified differ");
        assert_eq!(heap.len(), 2);

        let k1 = heap.intern_keyword(None, "bar");
        let k2 = heap.intern_keyword(None, "bar");
        assert_eq!(k1, k2, "same keyword pair must intern to the same id");
        assert_ne!(a, k1, "symbols and keywords are distinct objects");
        assert_eq!(heap.len(), 3);
    }

    #[test]
    fn component_text_is_shared_between_kinds() {
        let mut heap = Heap::new();
        let symbol = heap.intern_symbol(Some("shared"), "name");
        let keyword = heap.intern_keyword(Some("shared"), "name");
        let (symbol_ns, symbol_name) = match heap.get(symbol) {
            Object::Symbol { namespace, name } => (namespace.clone(), name.clone()),
            other => panic!("unexpected object: {other:?}"),
        };
        let (keyword_ns, keyword_name) = match heap.get(keyword) {
            Object::Keyword { namespace, name } => (namespace.clone(), name.clone()),
            other => panic!("unexpected object: {other:?}"),
        };
        assert!(Rc::ptr_eq(&symbol_ns.unwrap().0, &keyword_ns.unwrap().0));
        assert!(Rc::ptr_eq(&symbol_name.0, &keyword_name.0));
    }

    #[test]
    fn strings_are_not_interned() {
        let mut heap = Heap::new();
        let a = string(&mut heap, "foo");
        let b = string(&mut heap, "foo");
        assert_ne!(a, b);
        assert_eq!(heap.len(), 2);
    }

    #[test]
    fn interned_ids_cover_symbols_and_keywords() {
        let mut heap = Heap::new();
        let s = heap.intern_symbol(None, "s");
        let k = heap.intern_keyword(None, "k");
        let mut ids: Vec<ObjId> = heap.interned_ids().collect();
        ids.sort_by_key(|id| id.index());
        assert_eq!(ids, vec![s, k]);
    }

    #[cfg(debug_assertions)]
    #[test]
    #[should_panic(expected = "stale ObjId")]
    fn stale_handles_are_detected_in_debug_builds() {
        let mut heap = Heap::new();
        let a = string(&mut heap, "a");
        heap.free_index(a.index());
        let _reused = heap.alloc(Object::String("reused".into()));
        // `a` carries the pre-free generation, so accessing it must panic.
        let _ = heap.get(a);
    }
}
