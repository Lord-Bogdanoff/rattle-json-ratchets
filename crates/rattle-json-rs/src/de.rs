//! 1-line `serde::Deserialize` adapter over Rattle's verified 64-bit DOM Tape (`DomDoc` / `DomNode`),
//! supporting both zero-allocation thread-local `from_slice` / `from_str` AND true zero-copy
//! `&'de str` / `&'de [u8]` borrowing (even on escaped JSON strings!) via `DomDoc::deserialize`.

use crate::{
    DomDoc, DomNode, DomParseError, DomParser, PAYLOAD_MASK, TAG_ARRAY_CLOSE, TAG_ARRAY_OPEN,
    TAG_FALSE, TAG_NULL, TAG_NUMBER, TAG_OBJECT_CLOSE, TAG_OBJECT_OPEN, TAG_SHIFT, TAG_STRING,
    TAG_TRUE,
};
use serde::de::{
    self, DeserializeOwned, DeserializeSeed, EnumAccess, Expected, MapAccess, SeqAccess,
    Unexpected, VariantAccess, Visitor,
};
use serde::{Deserialize, Deserializer};
use std::cell::RefCell;
use std::fmt;

/// Maximum retained thread-local parser arena footprint (64 MiB).
/// Repeated `from_slice` / `from_str` calls reuse the thread-local tape and string buffers
/// with zero heap allocations after warm-up; oversized payloads shrink back after completion.
const MAX_RETAINED_ARENA_BYTES: usize = 64 * 1024 * 1024;
const DEFAULT_TL_TAPE_CAP: usize = 8192;
const DEFAULT_TL_STR_CAP: usize = 32768;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DeserializeError {
    Parse(DomParseError),
    InvalidDom,
    InvalidUtf8,
    NumberOutOfRange,
    Custom(String),
}

impl fmt::Display for DeserializeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Parse(e) => fmt::Display::fmt(e, f),
            Self::InvalidDom => f.write_str("corrupt or empty Rattle DOM tape node"),
            Self::InvalidUtf8 => f.write_str("invalid UTF-8 in Rattle DOM string buffer"),
            Self::NumberOutOfRange => f.write_str("JSON number out of range"),
            Self::Custom(msg) => f.write_str(msg),
        }
    }
}

impl std::error::Error for DeserializeError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Parse(e) => Some(e),
            _ => None,
        }
    }
}

impl From<DomParseError> for DeserializeError {
    fn from(e: DomParseError) -> Self {
        Self::Parse(e)
    }
}

impl de::Error for DeserializeError {
    fn custom<T: fmt::Display>(msg: T) -> Self {
        Self::Custom(msg.to_string())
    }
}

struct ThreadLocalArena {
    parser: DomParser,
    peak_used_bytes: usize,
}

thread_local! {
    static TL_ARENA: RefCell<ThreadLocalArena> = RefCell::new(ThreadLocalArena {
        parser: DomParser::with_capacity(DEFAULT_TL_TAPE_CAP, DEFAULT_TL_STR_CAP),
        peak_used_bytes: 0,
    });
}

/// Parse RFC 8259 JSON bytes and deserialize `T` in one call (`serde_json::from_slice` drop-in),
/// reusing a thread-local `DomParser` arena for zero parser buffer allocations after warm-up.
pub fn from_slice<T: DeserializeOwned>(bytes: &[u8]) -> Result<T, DeserializeError> {
    TL_ARENA.with(|cell| {
        if let Ok(mut arena) = cell.try_borrow_mut() {
            let (used, res) = match arena.parser.parse(bytes) {
                Ok(doc) => {
                    let used = doc
                        .tape
                        .len()
                        .saturating_mul(std::mem::size_of::<u64>())
                        .saturating_add(doc.strings.len());
                    (used, doc.deserialize::<T>())
                }
                Err(e) => (0, Err(DeserializeError::Parse(e))),
            };
            if used > arena.peak_used_bytes {
                arena.peak_used_bytes = used;
            }
            if arena.peak_used_bytes > MAX_RETAINED_ARENA_BYTES
                || bytes.len() > (MAX_RETAINED_ARENA_BYTES / 4)
            {
                arena.parser = DomParser::with_capacity(DEFAULT_TL_TAPE_CAP, DEFAULT_TL_STR_CAP);
                arena.peak_used_bytes = 0;
            }
            res
        } else {
            // Re-entrant `from_slice` inside a custom `Deserialize` implementation.
            let mut fallback = DomParser::new();
            let doc = fallback.parse(bytes)?;
            doc.deserialize::<T>()
        }
    })
}

/// Parse an RFC 8259 JSON `&str` and deserialize `T` (`serde_json::from_str` drop-in).
#[inline]
pub fn from_str<T: DeserializeOwned>(s: &str) -> Result<T, DeserializeError> {
    from_slice(s.as_bytes())
}

impl<'de> DomDoc<'de> {
    /// Deserialize `T` from the root of this `DomDoc<'de>`, supporting true zero-copy
    /// `&'de str` and `&'de [u8]` borrowing directly from `self.strings` — including
    /// JSON strings that contained `\"`, `\n`, or `\uXXXX` escapes in the raw input!
    #[inline]
    pub fn deserialize<T: Deserialize<'de>>(&self) -> Result<T, DeserializeError> {
        if self.tape.is_empty() {
            return Err(DeserializeError::InvalidDom);
        }
        T::deserialize(NodeDe { doc: self, idx: 0 })
    }
}

impl<'de> DomNode<'de> {
    /// Deserialize `T` from this `DomNode<'de>`, supporting true zero-copy `&'de str`
    /// and `&'de [u8]` borrowing from the underlying `DomDoc<'de>` string buffer.
    #[inline]
    pub fn deserialize<T: Deserialize<'de>>(&self) -> Result<T, DeserializeError> {
        let idx = self.idx.ok_or(DeserializeError::InvalidDom)?;
        T::deserialize(NodeDe {
            doc: &self.doc,
            idx,
        })
    }
}

/// Compact 2-register (`16`-byte on x86-64) internal node deserializer (`(&DomDoc<'de>, usize)`).
#[derive(Clone, Copy)]
struct NodeDe<'doc, 'de> {
    doc: &'doc DomDoc<'de>,
    idx: usize,
}

impl<'doc, 'de> NodeDe<'doc, 'de> {
    #[inline]
    fn as_dom_node(self) -> DomNode<'de> {
        DomNode {
            doc: *self.doc,
            idx: Some(self.idx),
        }
    }

    #[inline]
    fn str_bytes_at(doc: &DomDoc<'de>, idx: usize) -> Result<&'de [u8], DeserializeError> {
        if idx + 1 >= doc.tape.len() {
            return Err(DeserializeError::InvalidDom);
        }
        let w0 = doc.tape[idx];
        if (w0 >> TAG_SHIFT) as u8 != TAG_STRING {
            return Err(DeserializeError::InvalidDom);
        }
        let off = (w0 & PAYLOAD_MASK) as usize;
        let len = doc.tape[idx + 1] as usize;
        let end = off.checked_add(len).ok_or(DeserializeError::InvalidDom)?;
        doc.strings
            .get(off..end)
            .ok_or(DeserializeError::InvalidDom)
    }

    #[inline(always)]
    fn is_ascii_fast(bytes: &[u8]) -> bool {
        let mut i = 0;
        let n = bytes.len();
        while i + 8 <= n {
            let mut chunk = [0u8; 8];
            chunk.copy_from_slice(&bytes[i..i + 8]);
            if (u64::from_ne_bytes(chunk) & 0x8080_8080_8080_8080) != 0 {
                return false;
            }
            i += 8;
        }
        while i < n {
            if bytes[i] >= 0x80 {
                return false;
            }
            i += 1;
        }
        true
    }

    #[inline(always)]
    fn str_at(doc: &DomDoc<'de>, idx: usize) -> Result<&'de str, DeserializeError> {
        let bytes = Self::str_bytes_at(doc, idx)?;
        if Self::is_ascii_fast(bytes) {
            // SAFETY: Every byte in `bytes` was just verified `< 0x80` (7-bit ASCII),
            // which is unconditionally valid UTF-8.
            return Ok(unsafe { std::str::from_utf8_unchecked(bytes) });
        }
        std::str::from_utf8(bytes).map_err(|_| DeserializeError::InvalidUtf8)
    }

    #[cold]
    fn unexpected(self) -> Unexpected<'de> {
        let Some(&w0) = self.doc.tape.get(self.idx) else {
            return Unexpected::Other("invalid DOM node");
        };
        match (w0 >> TAG_SHIFT) as u8 {
            TAG_NULL => Unexpected::Other("null"),
            TAG_FALSE => Unexpected::Bool(false),
            TAG_TRUE => Unexpected::Bool(true),
            TAG_STRING => match Self::str_at(self.doc, self.idx) {
                Ok(s) => Unexpected::Str(s),
                Err(_) => Unexpected::Other("invalid UTF-8 string"),
            },
            TAG_NUMBER => {
                let node = self.as_dom_node();
                if let Some(u) = node.as_u64() {
                    Unexpected::Unsigned(u)
                } else if let Some(i) = node.as_i64() {
                    Unexpected::Signed(i)
                } else if let Some(f) = node.as_f64() {
                    Unexpected::Float(f)
                } else {
                    Unexpected::Other("number")
                }
            }
            TAG_ARRAY_OPEN => Unexpected::Seq,
            TAG_OBJECT_OPEN => Unexpected::Map,
            _ => Unexpected::Other("invalid DOM tag"),
        }
    }

    #[cold]
    fn invalid_type(self, exp: &dyn Expected) -> DeserializeError {
        de::Error::invalid_type(self.unexpected(), exp)
    }

    #[cold]
    fn invalid_number(self, exp: &dyn Expected) -> DeserializeError {
        let unexp = self.unexpected();
        match unexp {
            Unexpected::Unsigned(_) | Unexpected::Signed(_) => de::Error::invalid_value(unexp, exp),
            _ => de::Error::invalid_type(unexp, exp),
        }
    }

    #[cold]
    fn classify_non_string(self, exp: &dyn Expected) -> DeserializeError {
        match self.doc.tape.get(self.idx) {
            Some(&w0) if (w0 >> TAG_SHIFT) as u8 != TAG_STRING => self.invalid_type(exp),
            _ => DeserializeError::InvalidDom,
        }
    }

    #[inline(always)]
    fn parse_finite_f64(self, exp: &dyn Expected) -> Result<f64, DeserializeError> {
        let Some(f) = self.as_dom_node().as_f64() else {
            return Err(match self.doc.tape.get(self.idx) {
                Some(&w0) if (w0 >> TAG_SHIFT) as u8 != TAG_NUMBER => self.invalid_type(exp),
                _ => DeserializeError::InvalidDom,
            });
        };
        if !f.is_finite() {
            return Err(DeserializeError::NumberOutOfRange);
        }
        Ok(f)
    }

    #[inline]
    fn visit_array<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, DeserializeError> {
        let &w0 = self
            .doc
            .tape
            .get(self.idx)
            .ok_or(DeserializeError::InvalidDom)?;
        if (w0 >> TAG_SHIFT) as u8 != TAG_ARRAY_OPEN {
            return Err(self.invalid_type(&visitor));
        }
        let span = (w0 & PAYLOAD_MASK) as usize;
        if span < 2 || span > self.doc.tape.len() - self.idx {
            return Err(DeserializeError::InvalidDom);
        }
        let close_idx = self.idx + span - 1;
        let wc = self.doc.tape[close_idx];
        if (wc >> TAG_SHIFT) as u8 != TAG_ARRAY_CLOSE {
            return Err(DeserializeError::InvalidDom);
        }
        let rem = (wc & PAYLOAD_MASK) as usize;
        visitor.visit_seq(ArraySeqAccess {
            doc: self.doc,
            cur: self.idx + 1,
            close_idx,
            rem,
        })
    }

    #[inline]
    fn visit_object<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, DeserializeError> {
        let &w0 = self
            .doc
            .tape
            .get(self.idx)
            .ok_or(DeserializeError::InvalidDom)?;
        if (w0 >> TAG_SHIFT) as u8 != TAG_OBJECT_OPEN {
            return Err(self.invalid_type(&visitor));
        }
        let span = (w0 & PAYLOAD_MASK) as usize;
        if span < 2 || span > self.doc.tape.len() - self.idx {
            return Err(DeserializeError::InvalidDom);
        }
        let close_idx = self.idx + span - 1;
        let wc = self.doc.tape[close_idx];
        if (wc >> TAG_SHIFT) as u8 != TAG_OBJECT_CLOSE {
            return Err(DeserializeError::InvalidDom);
        }
        let rem = (wc & PAYLOAD_MASK) as usize;
        visitor.visit_map(ObjectMapAccess {
            doc: self.doc,
            cur: self.idx + 1,
            close_idx,
            pending_val_idx: 0,
            rem,
        })
    }
}

macro_rules! impl_signed_int {
    ($method:ident, $visit:ident, $ty:ty) => {
        #[inline]
        fn $method<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Self::Error> {
            let Some(i) = self.as_dom_node().as_i64() else {
                return Err(self.invalid_number(&visitor));
            };
            match <$ty>::try_from(i) {
                Ok(v) => visitor.$visit(v),
                Err(_) => Err(de::Error::invalid_value(Unexpected::Signed(i), &visitor)),
            }
        }
    };
}

macro_rules! impl_unsigned_int {
    ($method:ident, $visit:ident, $ty:ty) => {
        #[inline]
        fn $method<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Self::Error> {
            let Some(u) = self.as_dom_node().as_u64() else {
                return Err(self.invalid_number(&visitor));
            };
            match <$ty>::try_from(u) {
                Ok(v) => visitor.$visit(v),
                Err(_) => Err(de::Error::invalid_value(Unexpected::Unsigned(u), &visitor)),
            }
        }
    };
}

impl<'doc, 'de> Deserializer<'de> for NodeDe<'doc, 'de> {
    type Error = DeserializeError;

    #[inline]
    fn deserialize_any<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Self::Error> {
        let &w0 = self
            .doc
            .tape
            .get(self.idx)
            .ok_or(DeserializeError::InvalidDom)?;
        match (w0 >> TAG_SHIFT) as u8 {
            TAG_NULL => visitor.visit_unit(),
            TAG_FALSE => visitor.visit_bool(false),
            TAG_TRUE => visitor.visit_bool(true),
            TAG_STRING => {
                let s = Self::str_at(self.doc, self.idx)?;
                visitor.visit_borrowed_str(s)
            }
            TAG_NUMBER => {
                if self.idx + 1 >= self.doc.tape.len() {
                    return Err(DeserializeError::InvalidDom);
                }
                let flags = (w0 & PAYLOAD_MASK) >> 32;
                let mant = self.doc.tape[self.idx + 1];
                if (flags & 2) != 0 {
                    if (flags & 1) == 0 {
                        return visitor.visit_u64(mant);
                    } else if mant == 0 {
                        return visitor.visit_f64(-0.0);
                    } else if mant < 0x8000_0000_0000_0000 {
                        return visitor.visit_i64(-(mant as i64));
                    } else if mant == 0x8000_0000_0000_0000 {
                        return visitor.visit_i64(i64::MIN);
                    }
                }
                let f = self.parse_finite_f64(&visitor)?;
                visitor.visit_f64(f)
            }
            TAG_ARRAY_OPEN => self.visit_array(visitor),
            TAG_OBJECT_OPEN => self.visit_object(visitor),
            _ => Err(DeserializeError::InvalidDom),
        }
    }

    #[inline]
    fn deserialize_bool<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Self::Error> {
        let &w0 = self
            .doc
            .tape
            .get(self.idx)
            .ok_or(DeserializeError::InvalidDom)?;
        match (w0 >> TAG_SHIFT) as u8 {
            TAG_FALSE => visitor.visit_bool(false),
            TAG_TRUE => visitor.visit_bool(true),
            _ => Err(self.invalid_type(&visitor)),
        }
    }

    impl_signed_int!(deserialize_i8, visit_i8, i8);
    impl_signed_int!(deserialize_i16, visit_i16, i16);
    impl_signed_int!(deserialize_i32, visit_i32, i32);

    #[inline]
    fn deserialize_i64<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Self::Error> {
        match self.as_dom_node().as_i64() {
            Some(i) => visitor.visit_i64(i),
            None => Err(self.invalid_number(&visitor)),
        }
    }

    #[inline]
    fn deserialize_i128<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Self::Error> {
        if self.idx + 1 >= self.doc.tape.len() {
            return Err(self.invalid_number(&visitor));
        }
        let w0 = self.doc.tape[self.idx];
        if (w0 >> TAG_SHIFT) as u8 != TAG_NUMBER {
            return Err(self.invalid_type(&visitor));
        }
        let flags = (w0 & PAYLOAD_MASK) >> 32;
        if (flags & 2) == 0 {
            return Err(DeserializeError::NumberOutOfRange);
        }
        let mant = self.doc.tape[self.idx + 1] as i128;
        let val = if (flags & 1) != 0 { -mant } else { mant };
        visitor.visit_i128(val)
    }

    impl_unsigned_int!(deserialize_u8, visit_u8, u8);
    impl_unsigned_int!(deserialize_u16, visit_u16, u16);
    impl_unsigned_int!(deserialize_u32, visit_u32, u32);

    #[inline]
    fn deserialize_u64<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Self::Error> {
        match self.as_dom_node().as_u64() {
            Some(u) => visitor.visit_u64(u),
            None => Err(self.invalid_number(&visitor)),
        }
    }

    #[inline]
    fn deserialize_u128<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Self::Error> {
        match self.as_dom_node().as_u64() {
            Some(u) => visitor.visit_u128(u as u128),
            None => Err(self.invalid_number(&visitor)),
        }
    }

    #[inline]
    fn deserialize_f32<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Self::Error> {
        let f = self.parse_finite_f64(&visitor)? as f32;
        if !f.is_finite() {
            return Err(DeserializeError::NumberOutOfRange);
        }
        visitor.visit_f32(f)
    }

    #[inline]
    fn deserialize_f64<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Self::Error> {
        let f = self.parse_finite_f64(&visitor)?;
        visitor.visit_f64(f)
    }

    #[inline]
    fn deserialize_char<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Self::Error> {
        let &w0 = self
            .doc
            .tape
            .get(self.idx)
            .ok_or(DeserializeError::InvalidDom)?;
        if (w0 >> TAG_SHIFT) as u8 != TAG_STRING {
            return Err(self.invalid_type(&visitor));
        }
        let s = Self::str_at(self.doc, self.idx)?;
        let mut chars = s.chars();
        match (chars.next(), chars.next()) {
            (Some(c), None) => visitor.visit_char(c),
            _ => Err(de::Error::invalid_value(Unexpected::Str(s), &visitor)),
        }
    }

    #[inline(always)]
    fn deserialize_str<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Self::Error> {
        match Self::str_at(self.doc, self.idx) {
            Ok(s) => visitor.visit_borrowed_str(s),
            Err(DeserializeError::InvalidUtf8) => Err(DeserializeError::InvalidUtf8),
            Err(_) => Err(self.classify_non_string(&visitor)),
        }
    }

    #[inline]
    fn deserialize_string<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Self::Error> {
        self.deserialize_str(visitor)
    }

    #[inline]
    fn deserialize_bytes<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Self::Error> {
        let &w0 = self
            .doc
            .tape
            .get(self.idx)
            .ok_or(DeserializeError::InvalidDom)?;
        match (w0 >> TAG_SHIFT) as u8 {
            TAG_STRING => {
                let bytes = Self::str_bytes_at(self.doc, self.idx)?;
                visitor.visit_borrowed_bytes(bytes)
            }
            TAG_ARRAY_OPEN => self.visit_array(visitor),
            _ => Err(self.invalid_type(&visitor)),
        }
    }

    #[inline]
    fn deserialize_byte_buf<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Self::Error> {
        self.deserialize_bytes(visitor)
    }

    #[inline]
    fn deserialize_option<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Self::Error> {
        let &w0 = self
            .doc
            .tape
            .get(self.idx)
            .ok_or(DeserializeError::InvalidDom)?;
        if (w0 >> TAG_SHIFT) as u8 == TAG_NULL {
            visitor.visit_none()
        } else {
            visitor.visit_some(self)
        }
    }

    #[inline]
    fn deserialize_unit<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Self::Error> {
        let &w0 = self
            .doc
            .tape
            .get(self.idx)
            .ok_or(DeserializeError::InvalidDom)?;
        if (w0 >> TAG_SHIFT) as u8 == TAG_NULL {
            visitor.visit_unit()
        } else {
            Err(self.invalid_type(&visitor))
        }
    }

    #[inline]
    fn deserialize_unit_struct<V: Visitor<'de>>(
        self,
        _name: &'static str,
        visitor: V,
    ) -> Result<V::Value, Self::Error> {
        self.deserialize_unit(visitor)
    }

    #[inline]
    fn deserialize_newtype_struct<V: Visitor<'de>>(
        self,
        _name: &'static str,
        visitor: V,
    ) -> Result<V::Value, Self::Error> {
        visitor.visit_newtype_struct(self)
    }

    #[inline]
    fn deserialize_seq<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Self::Error> {
        self.visit_array(visitor)
    }

    #[inline]
    fn deserialize_tuple<V: Visitor<'de>>(
        self,
        _len: usize,
        visitor: V,
    ) -> Result<V::Value, Self::Error> {
        self.visit_array(visitor)
    }

    #[inline]
    fn deserialize_tuple_struct<V: Visitor<'de>>(
        self,
        _name: &'static str,
        _len: usize,
        visitor: V,
    ) -> Result<V::Value, Self::Error> {
        self.visit_array(visitor)
    }

    #[inline]
    fn deserialize_map<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Self::Error> {
        self.visit_object(visitor)
    }

    #[inline]
    fn deserialize_struct<V: Visitor<'de>>(
        self,
        _name: &'static str,
        _fields: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value, Self::Error> {
        let &w0 = self
            .doc
            .tape
            .get(self.idx)
            .ok_or(DeserializeError::InvalidDom)?;
        match (w0 >> TAG_SHIFT) as u8 {
            TAG_OBJECT_OPEN => self.visit_object(visitor),
            TAG_ARRAY_OPEN => self.visit_array(visitor),
            _ => Err(self.invalid_type(&visitor)),
        }
    }

    #[inline]
    fn deserialize_enum<V: Visitor<'de>>(
        self,
        _name: &'static str,
        _variants: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value, Self::Error> {
        let &w0 = self
            .doc
            .tape
            .get(self.idx)
            .ok_or(DeserializeError::InvalidDom)?;
        match (w0 >> TAG_SHIFT) as u8 {
            TAG_STRING => {
                let variant = Self::str_at(self.doc, self.idx)?;
                visitor.visit_enum(UnitEnumAccess { variant })
            }
            TAG_OBJECT_OPEN => {
                let span = (w0 & PAYLOAD_MASK) as usize;
                if span < 2 || span > self.doc.tape.len() - self.idx {
                    return Err(DeserializeError::InvalidDom);
                }
                let close_idx = self.idx + span - 1;
                let wc = self.doc.tape[close_idx];
                if (wc >> TAG_SHIFT) as u8 != TAG_OBJECT_CLOSE {
                    return Err(DeserializeError::InvalidDom);
                }
                let count = (wc & PAYLOAD_MASK) as usize;
                if count != 1 || close_idx - (self.idx + 1) <= 2 {
                    return Err(de::Error::invalid_value(
                        Unexpected::Map,
                        &"map with a single key",
                    ));
                }
                let key_idx = self.idx + 1;
                let val_idx = key_idx + 2;
                let next = self
                    .doc
                    .next_sibling(val_idx)
                    .ok_or(DeserializeError::InvalidDom)?;
                if next != close_idx {
                    return Err(de::Error::invalid_value(
                        Unexpected::Map,
                        &"map with a single key",
                    ));
                }
                let variant = Self::str_at(self.doc, key_idx)?;
                visitor.visit_enum(MapEnumAccess {
                    variant,
                    value: NodeDe {
                        doc: self.doc,
                        idx: val_idx,
                    },
                })
            }
            _ => Err(self.invalid_type(&visitor)),
        }
    }

    #[inline]
    fn deserialize_identifier<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Self::Error> {
        self.deserialize_str(visitor)
    }

    /// O(1) subtree skip! `ArraySeqAccess` / `ObjectMapAccess` already jumped past the value's
    /// container span on the DOM tape, so ignoring an arbitrarily deep unknown JSON subtree
    /// touches zero child nodes!
    #[inline]
    fn deserialize_ignored_any<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Self::Error> {
        let &w0 = self
            .doc
            .tape
            .get(self.idx)
            .ok_or(DeserializeError::InvalidDom)?;
        let tag = (w0 >> TAG_SHIFT) as u8;
        if !(TAG_NULL..=TAG_OBJECT_OPEN).contains(&tag)
            || tag == TAG_ARRAY_CLOSE
            || tag == TAG_OBJECT_CLOSE
        {
            return Err(DeserializeError::InvalidDom);
        }
        visitor.visit_unit()
    }
}

macro_rules! forward_dom_node_method {
    ($method:ident ( $($arg:ident : $ty:ty),* )) => {
        #[inline]
        fn $method<V: Visitor<'de>>(
            self,
            $($arg : $ty,)*
            visitor: V,
        ) -> Result<V::Value, Self::Error> {
            let idx = self.idx.ok_or(DeserializeError::InvalidDom)?;
            NodeDe {
                doc: &self.doc,
                idx,
            }
            .$method($($arg,)* visitor)
        }
    };
}

impl<'de> Deserializer<'de> for DomNode<'de> {
    type Error = DeserializeError;

    forward_dom_node_method!(deserialize_any());
    forward_dom_node_method!(deserialize_bool());
    forward_dom_node_method!(deserialize_i8());
    forward_dom_node_method!(deserialize_i16());
    forward_dom_node_method!(deserialize_i32());
    forward_dom_node_method!(deserialize_i64());
    forward_dom_node_method!(deserialize_i128());
    forward_dom_node_method!(deserialize_u8());
    forward_dom_node_method!(deserialize_u16());
    forward_dom_node_method!(deserialize_u32());
    forward_dom_node_method!(deserialize_u64());
    forward_dom_node_method!(deserialize_u128());
    forward_dom_node_method!(deserialize_f32());
    forward_dom_node_method!(deserialize_f64());
    forward_dom_node_method!(deserialize_char());
    forward_dom_node_method!(deserialize_str());
    forward_dom_node_method!(deserialize_string());
    forward_dom_node_method!(deserialize_bytes());
    forward_dom_node_method!(deserialize_byte_buf());
    forward_dom_node_method!(deserialize_option());
    forward_dom_node_method!(deserialize_unit());
    forward_dom_node_method!(deserialize_unit_struct(name: &'static str));
    forward_dom_node_method!(deserialize_newtype_struct(name: &'static str));
    forward_dom_node_method!(deserialize_seq());
    forward_dom_node_method!(deserialize_tuple(len: usize));
    forward_dom_node_method!(deserialize_tuple_struct(name: &'static str, len: usize));
    forward_dom_node_method!(deserialize_map());
    forward_dom_node_method!(deserialize_struct(
        name: &'static str,
        fields: &'static [&'static str]
    ));
    forward_dom_node_method!(deserialize_enum(
        name: &'static str,
        variants: &'static [&'static str]
    ));
    forward_dom_node_method!(deserialize_identifier());
    forward_dom_node_method!(deserialize_ignored_any());
}

struct ArraySeqAccess<'doc, 'de> {
    doc: &'doc DomDoc<'de>,
    cur: usize,
    close_idx: usize,
    rem: usize,
}

impl<'doc, 'de> SeqAccess<'de> for ArraySeqAccess<'doc, 'de> {
    type Error = DeserializeError;

    #[inline]
    fn next_element_seed<T: DeserializeSeed<'de>>(
        &mut self,
        seed: T,
    ) -> Result<Option<T::Value>, Self::Error> {
        if self.cur >= self.close_idx {
            return Ok(None);
        }
        let elem_idx = self.cur;
        let next = self
            .doc
            .next_sibling(elem_idx)
            .ok_or(DeserializeError::InvalidDom)?;
        if next <= elem_idx || next > self.close_idx {
            return Err(DeserializeError::InvalidDom);
        }
        self.cur = next;
        self.rem = self.rem.saturating_sub(1);
        seed.deserialize(NodeDe {
            doc: self.doc,
            idx: elem_idx,
        })
        .map(Some)
    }

    #[inline]
    fn size_hint(&self) -> Option<usize> {
        Some(self.rem)
    }
}

struct ObjectMapAccess<'doc, 'de> {
    doc: &'doc DomDoc<'de>,
    cur: usize,
    close_idx: usize,
    pending_val_idx: usize,
    rem: usize,
}

impl<'doc, 'de> MapAccess<'de> for ObjectMapAccess<'doc, 'de> {
    type Error = DeserializeError;

    #[inline]
    fn next_key_seed<K: DeserializeSeed<'de>>(
        &mut self,
        seed: K,
    ) -> Result<Option<K::Value>, Self::Error> {
        if self.cur >= self.close_idx {
            return Ok(None);
        }
        let key_idx = self.cur;
        if self.close_idx - key_idx <= 2 {
            return Err(DeserializeError::InvalidDom);
        }
        let key_str = NodeDe::str_at(self.doc, key_idx)?;
        let val_idx = key_idx + 2;
        let next = self
            .doc
            .next_sibling(val_idx)
            .ok_or(DeserializeError::InvalidDom)?;
        if next <= key_idx || next > self.close_idx {
            return Err(DeserializeError::InvalidDom);
        }
        self.cur = next;
        self.pending_val_idx = val_idx;
        self.rem = self.rem.saturating_sub(1);
        seed.deserialize(MapKeyDeserializer { key: key_str })
            .map(Some)
    }

    #[inline]
    fn next_value_seed<V: DeserializeSeed<'de>>(
        &mut self,
        seed: V,
    ) -> Result<V::Value, Self::Error> {
        seed.deserialize(NodeDe {
            doc: self.doc,
            idx: self.pending_val_idx,
        })
    }

    #[inline]
    fn size_hint(&self) -> Option<usize> {
        Some(self.rem)
    }
}

/// Zero-copy JSON object key deserializer supporting `&'de str`, `String`, struct identifiers,
/// enum tags, AND `serde_json`-compatible numeric/bool map keys (e.g. `HashMap<u64, V>`).
#[derive(Clone, Copy)]
struct MapKeyDeserializer<'de> {
    key: &'de str,
}

macro_rules! impl_parsed_map_key {
    ($method:ident, $visit:ident, $ty:ty) => {
        #[inline]
        fn $method<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Self::Error> {
            match self.key.parse::<$ty>() {
                Ok(v) => visitor.$visit(v),
                Err(_) => Err(de::Error::invalid_value(Unexpected::Str(self.key), &visitor)),
            }
        }
    };
}

impl<'de> Deserializer<'de> for MapKeyDeserializer<'de> {
    type Error = DeserializeError;

    #[inline]
    fn deserialize_any<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Self::Error> {
        visitor.visit_borrowed_str(self.key)
    }

    #[inline]
    fn deserialize_str<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Self::Error> {
        visitor.visit_borrowed_str(self.key)
    }

    #[inline]
    fn deserialize_string<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Self::Error> {
        visitor.visit_borrowed_str(self.key)
    }

    #[inline]
    fn deserialize_identifier<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Self::Error> {
        visitor.visit_borrowed_str(self.key)
    }

    #[inline]
    fn deserialize_bytes<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Self::Error> {
        visitor.visit_borrowed_bytes(self.key.as_bytes())
    }

    #[inline]
    fn deserialize_byte_buf<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Self::Error> {
        visitor.visit_borrowed_bytes(self.key.as_bytes())
    }

    #[inline]
    fn deserialize_bool<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Self::Error> {
        match self.key {
            "true" => visitor.visit_bool(true),
            "false" => visitor.visit_bool(false),
            _ => Err(de::Error::invalid_type(Unexpected::Str(self.key), &visitor)),
        }
    }

    impl_parsed_map_key!(deserialize_i8, visit_i8, i8);
    impl_parsed_map_key!(deserialize_i16, visit_i16, i16);
    impl_parsed_map_key!(deserialize_i32, visit_i32, i32);
    impl_parsed_map_key!(deserialize_i64, visit_i64, i64);
    impl_parsed_map_key!(deserialize_i128, visit_i128, i128);
    impl_parsed_map_key!(deserialize_u8, visit_u8, u8);
    impl_parsed_map_key!(deserialize_u16, visit_u16, u16);
    impl_parsed_map_key!(deserialize_u32, visit_u32, u32);
    impl_parsed_map_key!(deserialize_u64, visit_u64, u64);
    impl_parsed_map_key!(deserialize_u128, visit_u128, u128);

    #[inline]
    fn deserialize_f32<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Self::Error> {
        match self.key.parse::<f32>() {
            Ok(v) if v.is_finite() => visitor.visit_f32(v),
            _ => Err(de::Error::invalid_value(Unexpected::Str(self.key), &visitor)),
        }
    }

    #[inline]
    fn deserialize_f64<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Self::Error> {
        match self.key.parse::<f64>() {
            Ok(v) if v.is_finite() => visitor.visit_f64(v),
            _ => Err(de::Error::invalid_value(Unexpected::Str(self.key), &visitor)),
        }
    }

    #[inline]
    fn deserialize_char<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Self::Error> {
        let mut chars = self.key.chars();
        match (chars.next(), chars.next()) {
            (Some(c), None) => visitor.visit_char(c),
            _ => Err(de::Error::invalid_value(Unexpected::Str(self.key), &visitor)),
        }
    }

    #[inline]
    fn deserialize_option<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Self::Error> {
        visitor.visit_some(self)
    }

    #[inline]
    fn deserialize_newtype_struct<V: Visitor<'de>>(
        self,
        _name: &'static str,
        visitor: V,
    ) -> Result<V::Value, Self::Error> {
        visitor.visit_newtype_struct(self)
    }

    #[inline]
    fn deserialize_enum<V: Visitor<'de>>(
        self,
        _name: &'static str,
        _variants: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value, Self::Error> {
        visitor.visit_enum(UnitEnumAccess { variant: self.key })
    }

    #[inline]
    fn deserialize_ignored_any<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Self::Error> {
        visitor.visit_unit()
    }

    serde::forward_to_deserialize_any! {
        unit unit_struct seq tuple tuple_struct map struct
    }
}

struct UnitEnumAccess<'de> {
    variant: &'de str,
}

impl<'de> EnumAccess<'de> for UnitEnumAccess<'de> {
    type Error = DeserializeError;
    type Variant = UnitOnlyVariantAccess;

    #[inline]
    fn variant_seed<V: DeserializeSeed<'de>>(
        self,
        seed: V,
    ) -> Result<(V::Value, Self::Variant), Self::Error> {
        let v = seed.deserialize(MapKeyDeserializer { key: self.variant })?;
        Ok((v, UnitOnlyVariantAccess))
    }
}

struct UnitOnlyVariantAccess;

impl<'de> VariantAccess<'de> for UnitOnlyVariantAccess {
    type Error = DeserializeError;

    #[inline]
    fn unit_variant(self) -> Result<(), Self::Error> {
        Ok(())
    }

    fn newtype_variant_seed<T: DeserializeSeed<'de>>(
        self,
        _seed: T,
    ) -> Result<T::Value, Self::Error> {
        Err(de::Error::invalid_type(
            Unexpected::UnitVariant,
            &"newtype variant",
        ))
    }

    fn tuple_variant<V: Visitor<'de>>(
        self,
        _len: usize,
        _visitor: V,
    ) -> Result<V::Value, Self::Error> {
        Err(de::Error::invalid_type(
            Unexpected::UnitVariant,
            &"tuple variant",
        ))
    }

    fn struct_variant<V: Visitor<'de>>(
        self,
        _fields: &'static [&'static str],
        _visitor: V,
    ) -> Result<V::Value, Self::Error> {
        Err(de::Error::invalid_type(
            Unexpected::UnitVariant,
            &"struct variant",
        ))
    }
}

struct MapEnumAccess<'doc, 'de> {
    variant: &'de str,
    value: NodeDe<'doc, 'de>,
}

impl<'doc, 'de> EnumAccess<'de> for MapEnumAccess<'doc, 'de> {
    type Error = DeserializeError;
    type Variant = NodeVariantAccess<'doc, 'de>;

    #[inline]
    fn variant_seed<V: DeserializeSeed<'de>>(
        self,
        seed: V,
    ) -> Result<(V::Value, Self::Variant), Self::Error> {
        let v = seed.deserialize(MapKeyDeserializer { key: self.variant })?;
        Ok((v, NodeVariantAccess { value: self.value }))
    }
}

struct NodeVariantAccess<'doc, 'de> {
    value: NodeDe<'doc, 'de>,
}

impl<'doc, 'de> VariantAccess<'de> for NodeVariantAccess<'doc, 'de> {
    type Error = DeserializeError;

    #[inline]
    fn unit_variant(self) -> Result<(), Self::Error> {
        Deserialize::deserialize(self.value)
    }

    #[inline]
    fn newtype_variant_seed<T: DeserializeSeed<'de>>(
        self,
        seed: T,
    ) -> Result<T::Value, Self::Error> {
        seed.deserialize(self.value)
    }

    #[inline]
    fn tuple_variant<V: Visitor<'de>>(
        self,
        _len: usize,
        visitor: V,
    ) -> Result<V::Value, Self::Error> {
        self.value.deserialize_seq(visitor)
    }

    #[inline]
    fn struct_variant<V: Visitor<'de>>(
        self,
        fields: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value, Self::Error> {
        self.value.deserialize_struct("", fields, visitor)
    }
}
