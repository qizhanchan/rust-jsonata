//! Copyable value handles stored in a [`Store`](crate::Store).

/// A byte slice stored in a store's byte pool.
///
/// The high bit of `off` marks bytes that live in a frozen base store; the
/// remaining bits are the offset within that store's byte pool.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Str {
    /// Byte offset (with the base-store bit in the highest position).
    pub(crate) off: u32,
    /// Length in bytes.
    pub(crate) len: u32,
}

impl Str {
    /// Returns the byte length.
    pub const fn len(self) -> usize {
        self.len as usize
    }

    /// Reports whether the string is empty.
    pub const fn is_empty(self) -> bool {
        self.len == 0
    }
}

/// Handle to an array record.
///
/// The high bit marks records in a frozen base store.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ArrId(pub(crate) u32);

/// Handle to an object record.
///
/// The high bit marks records in a frozen base store.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ObjId(pub(crate) u32);

/// Handle to a function record interpreted by the evaluator.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct FuncId(u32);

impl FuncId {
    /// Creates a function handle from an evaluator function index.
    pub const fn new(raw: u32) -> Self {
        FuncId(raw)
    }

    /// Returns the raw evaluator function index.
    pub const fn get(self) -> u32 {
        self.0
    }
}

/// Property flags attached to an array record.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct ArrFlags(pub u32);

impl ArrFlags {
    /// No flags.
    pub const EMPTY: Self = ArrFlags(0);
    /// The array is a path evaluation result sequence.
    pub const SEQUENCE: Self = ArrFlags(1 << 0);
    /// A singleton result that must remain an array.
    pub const KEEP_SINGLETON: Self = ArrFlags(1 << 1);
    /// The array is a cons (head + tail) node.
    pub const CONS: Self = ArrFlags(1 << 2);
    /// The array is an outer wrapper.
    pub const OUTER_WRAPPER: Self = ArrFlags(1 << 3);
    /// The array is a tuple stream.
    pub const TUPLE_STREAM: Self = ArrFlags(1 << 4);

    /// Returns the raw bits.
    pub const fn bits(self) -> u32 {
        self.0
    }

    /// Reports whether all bits in `other` are present.
    pub const fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }

    /// Reports whether no flags are set.
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }
}

impl std::ops::BitOr for ArrFlags {
    type Output = Self;

    fn bitor(self, rhs: Self) -> Self {
        ArrFlags(self.0 | rhs.0)
    }
}

impl std::ops::BitOrAssign for ArrFlags {
    fn bitor_assign(&mut self, rhs: Self) {
        self.0 |= rhs.0;
    }
}

impl std::ops::BitAnd for ArrFlags {
    type Output = Self;

    fn bitand(self, rhs: Self) -> Self {
        ArrFlags(self.0 & rhs.0)
    }
}

impl std::ops::Not for ArrFlags {
    type Output = Self;

    fn not(self) -> Self {
        ArrFlags(!self.0)
    }
}

/// One object member stored in a store.
#[derive(Clone, Copy, Debug)]
pub struct Entry {
    /// Member key, stored in the byte pool.
    pub key: Str,
    /// Member value.
    pub val: Val,
    /// Cached FNV-1a hash of the key.
    pub(crate) hash: u64,
}

/// One JSONata value.
///
/// `Val` is a copyable handle; strings, arrays and objects live in a
/// [`Store`](crate::Store). Its size is checked at compile time to stay within
/// two machine words.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Val {
    /// No value (JSONata `undefined`).
    Undef,
    /// JSON `null`.
    Null,
    /// Boolean.
    Bool(bool),
    /// Exact signed 64-bit integer.
    Int(i64),
    /// IEEE-754 double (normalised outside the exact integer range).
    Num(f64),
    /// Number preserved as its original decimal text.
    Big(Str),
    /// UTF-8/WTF-8 string in the byte pool.
    Str(Str),
    /// Array handle.
    Arr(ArrId),
    /// Object handle.
    Obj(ObjId),
    /// Evaluator function handle.
    Func(FuncId),
}

const _: () = assert!(std::mem::size_of::<Val>() <= 16);

impl Val {
    /// Reports whether this is `Undef`.
    pub const fn is_undef(self) -> bool {
        matches!(self, Val::Undef)
    }

    /// Returns whether the value is a number (`Int`, `Num` or `Big`).
    pub const fn is_number(self) -> bool {
        matches!(self, Val::Int(_) | Val::Num(_) | Val::Big(_))
    }

    /// Returns the array handle if this is an array.
    pub const fn as_arr(self) -> Option<ArrId> {
        match self {
            Val::Arr(id) => Some(id),
            _ => None,
        }
    }

    /// Returns the object handle if this is an object.
    pub const fn as_obj(self) -> Option<ObjId> {
        match self {
            Val::Obj(id) => Some(id),
            _ => None,
        }
    }

    /// Returns the string handle if this is a string.
    pub const fn as_str(self) -> Option<Str> {
        match self {
            Val::Str(s) => Some(s),
            _ => None,
        }
    }
}
