//! Safe, zero-copy `simdjson::dom`-style Rust wrapper over `librattle_json.so`,
//! backed by the AnTT/Rattle-verified `json_dom_candidate` RFC 8259 DOM Tape parser.

use std::ffi::c_void;
use std::fmt;
use std::slice;

mod eisel_lemire;
#[cfg(feature = "serde")]
mod de;

#[cfg(feature = "serde")]
pub use de::{from_slice, from_str, DeserializeError};

pub const TAG_SHIFT: u32 = 56;
pub const PAYLOAD_MASK: u64 = 0x00ff_ffff_ffff_ffff;

pub const TAG_NULL: u8 = 1;
pub const TAG_FALSE: u8 = 2;
pub const TAG_TRUE: u8 = 3;
pub const TAG_STRING: u8 = 4;
pub const TAG_NUMBER: u8 = 5;
pub const TAG_ARRAY_OPEN: u8 = 6;
pub const TAG_ARRAY_CLOSE: u8 = 7;
pub const TAG_OBJECT_OPEN: u8 = 8;
pub const TAG_OBJECT_CLOSE: u8 = 9;

pub const EXP10_BIAS: u64 = 0x8000_0000;
pub const EXP10_MAX_MAG: u64 = 1_000_000_000;
pub const EXP10_MIN_BIASED: u64 = EXP10_BIAS - EXP10_MAX_MAG;
pub const EXP10_MAX_BIASED: u64 = EXP10_BIAS + EXP10_MAX_MAG;

extern "C" {
    fn rattle_dom_parser_new(tape_cap: usize, str_cap: usize) -> *mut c_void;
    fn rattle_dom_parser_free(parser: *mut c_void);
    fn rattle_dom_parse(
        parser: *mut c_void,
        input_ptr: *const u8,
        input_len: usize,
        out_tape_ptr: *mut *const u64,
        out_tape_len: *mut usize,
        out_str_ptr: *mut *const u8,
        out_str_len: *mut usize,
    ) -> i32;
    fn rattle_dom_as_f64(parser: *const c_void, idx: usize, out_val: *mut f64) -> i32;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DomParseError;

impl fmt::Display for DomParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("invalid RFC 8259 JSON")
    }
}

impl std::error::Error for DomParseError {}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DomKind {
    Null,
    Bool,
    String,
    Number,
    Array,
    Object,
}

/// Reusable DOM parser arena (`simdjson::dom::parser`-style): reuses internal `tape` and
/// `strings` buffers across repeated `.parse(...)` calls with zero heap allocations after warm-up.
pub struct DomParser {
    raw: *mut c_void,
}

unsafe impl Send for DomParser {}

impl Default for DomParser {
    fn default() -> Self {
        Self::new()
    }
}

impl DomParser {
    pub fn new() -> Self {
        Self::with_capacity(1024, 4096)
    }

    pub fn with_capacity(tape_cap: usize, str_cap: usize) -> Self {
        let raw = unsafe { rattle_dom_parser_new(tape_cap, str_cap) };
        assert!(!raw.is_null(), "rattle_dom_parser_new returned null");
        Self { raw }
    }

    pub fn parse<'a>(&'a mut self, bytes: &[u8]) -> Result<DomDoc<'a>, DomParseError> {
        let mut tape_ptr: *const u64 = std::ptr::null();
        let mut tape_len: usize = 0;
        let mut str_ptr: *const u8 = std::ptr::null();
        let mut str_len: usize = 0;
        let rc = unsafe {
            rattle_dom_parse(
                self.raw,
                bytes.as_ptr(),
                bytes.len(),
                &mut tape_ptr,
                &mut tape_len,
                &mut str_ptr,
                &mut str_len,
            )
        };
        if rc != 0 {
            return Err(DomParseError);
        }
        let tape = if tape_len == 0 {
            &[]
        } else {
            unsafe { slice::from_raw_parts(tape_ptr, tape_len) }
        };
        let strings = if str_len == 0 {
            &[]
        } else {
            unsafe { slice::from_raw_parts(str_ptr, str_len) }
        };
        Ok(DomDoc {
            raw_parser: self.raw,
            tape,
            strings,
        })
    }
}

impl Drop for DomParser {
    fn drop(&mut self) {
        if !self.raw.is_null() {
            unsafe { rattle_dom_parser_free(self.raw) };
        }
    }
}

#[derive(Clone, Copy)]
pub struct DomDoc<'a> {
    raw_parser: *const c_void,
    pub tape: &'a [u64],
    pub strings: &'a [u8],
}

impl<'a> DomDoc<'a> {
    #[inline]
    pub fn root(&self) -> DomNode<'a> {
        if self.tape.is_empty() {
            DomNode { doc: *self, idx: None }
        } else {
            DomNode { doc: *self, idx: Some(0) }
        }
    }

    #[inline]
    pub fn node_at(&self, idx: usize) -> DomNode<'a> {
        if idx < self.tape.len() {
            DomNode { doc: *self, idx: Some(idx) }
        } else {
            DomNode { doc: *self, idx: None }
        }
    }

    #[inline]
    pub fn next_sibling(&self, idx: usize) -> Option<usize> {
        let w0 = *self.tape.get(idx)?;
        match (w0 >> TAG_SHIFT) as u8 {
            TAG_NULL | TAG_FALSE | TAG_TRUE => Some(idx + 1),
            TAG_STRING | TAG_NUMBER => (self.tape.len() - idx >= 2).then_some(idx + 2),
            TAG_ARRAY_OPEN | TAG_OBJECT_OPEN => {
                let span = (w0 & PAYLOAD_MASK) as usize;
                (span >= 2 && span <= self.tape.len() - idx).then_some(idx + span)
            }
            _ => None,
        }
    }
}

#[derive(Clone, Copy)]
pub struct DomNode<'a> {
    pub(crate) doc: DomDoc<'a>,
    pub(crate) idx: Option<usize>,
}

impl<'a> DomNode<'a> {
    #[inline]
    pub fn is_some(&self) -> bool {
        self.idx.is_some()
    }

    #[inline]
    pub fn index(&self) -> Option<usize> {
        self.idx
    }

    #[inline]
    pub fn kind(&self) -> Option<DomKind> {
        let i = self.idx?;
        let w0 = *self.doc.tape.get(i)?;
        match (w0 >> TAG_SHIFT) as u8 {
            TAG_NULL => Some(DomKind::Null),
            TAG_FALSE | TAG_TRUE => Some(DomKind::Bool),
            TAG_STRING => Some(DomKind::String),
            TAG_NUMBER => Some(DomKind::Number),
            TAG_ARRAY_OPEN => Some(DomKind::Array),
            TAG_OBJECT_OPEN => Some(DomKind::Object),
            _ => None,
        }
    }

    #[inline]
    pub fn is_null(&self) -> bool {
        self.kind() == Some(DomKind::Null)
    }

    #[inline]
    pub fn as_bool(&self) -> Option<bool> {
        let i = self.idx?;
        let w0 = *self.doc.tape.get(i)?;
        match (w0 >> TAG_SHIFT) as u8 {
            TAG_FALSE => Some(false),
            TAG_TRUE => Some(true),
            _ => None,
        }
    }

    #[inline]
    pub fn as_str_bytes(&self) -> Option<&'a [u8]> {
        let i = self.idx?;
        if i + 1 >= self.doc.tape.len() {
            return None;
        }
        let w0 = self.doc.tape[i];
        if (w0 >> TAG_SHIFT) as u8 != TAG_STRING {
            return None;
        }
        let off = (w0 & PAYLOAD_MASK) as usize;
        let len = self.doc.tape[i + 1] as usize;
        self.doc.strings.get(off..off.checked_add(len)?)
    }

    #[inline]
    pub fn as_str(&self) -> Option<&'a str> {
        // Every JSON string written by the verified Rattle parser is proved valid UTF-8!
        std::str::from_utf8(self.as_str_bytes()?).ok()
    }

    #[inline]
    pub fn as_decimal(&self) -> Option<(bool, u64, i32)> {
        let i = self.idx?;
        if i + 1 >= self.doc.tape.len() {
            return None;
        }
        let w0 = self.doc.tape[i];
        if (w0 >> TAG_SHIFT) as u8 != TAG_NUMBER {
            return None;
        }
        let payload = w0 & PAYLOAD_MASK;
        let flags = payload >> 32;
        let exp_b = payload & 0xffff_ffff;
        if !(EXP10_MIN_BIASED..=EXP10_MAX_BIASED).contains(&exp_b) {
            return None;
        }
        let neg = (flags & 1) != 0;
        let exp10 = (exp_b as i64 - EXP10_BIAS as i64) as i32;
        Some((neg, self.doc.tape[i + 1], exp10))
    }

    #[inline]
    pub fn as_u64(&self) -> Option<u64> {
        let i = self.idx?;
        if i + 1 >= self.doc.tape.len() {
            return None;
        }
        let w0 = self.doc.tape[i];
        if (w0 >> TAG_SHIFT) as u8 != TAG_NUMBER {
            return None;
        }
        let flags = (w0 & PAYLOAD_MASK) >> 32;
        if (flags & 2) != 0 && (flags & 1) == 0 {
            Some(self.doc.tape[i + 1])
        } else {
            None
        }
    }

    #[inline]
    pub fn as_i64(&self) -> Option<i64> {
        let i = self.idx?;
        if i + 1 >= self.doc.tape.len() {
            return None;
        }
        let w0 = self.doc.tape[i];
        if (w0 >> TAG_SHIFT) as u8 != TAG_NUMBER {
            return None;
        }
        let flags = (w0 & PAYLOAD_MASK) >> 32;
        if (flags & 2) == 0 {
            return None;
        }
        let mant = self.doc.tape[i + 1];
        if (flags & 1) == 0 {
            (mant <= i64::MAX as u64).then_some(mant as i64)
        } else if mant == 0 {
            Some(0)
        } else if mant < 0x8000_0000_0000_0000 {
            Some(-(mant as i64))
        } else if mant == 0x8000_0000_0000_0000 {
            Some(i64::MIN)
        } else {
            None
        }
    }

    #[inline]
    pub fn as_f64(&self) -> Option<f64> {
        let i = self.idx?;
        if i + 1 >= self.doc.tape.len() {
            return None;
        }
        let w0 = self.doc.tape[i];
        if (w0 >> TAG_SHIFT) as u8 != TAG_NUMBER {
            return None;
        }
        let payload = w0 & PAYLOAD_MASK;
        let flags = payload >> 32;
        let mant = self.doc.tape[i + 1];
        if (flags & 2) != 0 {
            let v = mant as f64;
            return Some(if (flags & 1) != 0 { -v } else { v });
        }
        let exp_b = payload & 0xffff_ffff;
        if !(EXP10_MIN_BIASED..=EXP10_MAX_BIASED).contains(&exp_b) {
            return None;
        }
        let neg = (flags & 1) != 0;
        let exp10 = (exp_b as i64 - EXP10_BIAS as i64) as i32;
        if let Some(fast) = eisel_lemire::try_fast_decimal_to_f64(neg, mant, exp10) {
            return Some(fast);
        }
        let mut out: f64 = 0.0;
        let rc = unsafe { rattle_dom_as_f64(self.doc.raw_parser, i, &mut out) };
        (rc == 0).then_some(out)
    }

    /// O(1) element/member count for arrays and objects.
    #[inline]
    pub fn len(&self) -> Option<usize> {
        let i = self.idx?;
        let w0 = *self.doc.tape.get(i)?;
        let tag = (w0 >> TAG_SHIFT) as u8;
        if tag != TAG_ARRAY_OPEN && tag != TAG_OBJECT_OPEN {
            return None;
        }
        let span = (w0 & PAYLOAD_MASK) as usize;
        if span < 2 || span > self.doc.tape.len() - i {
            return None;
        }
        let wc = self.doc.tape[i + span - 1];
        let close_tag = (wc >> TAG_SHIFT) as u8;
        if (tag == TAG_ARRAY_OPEN && close_tag == TAG_ARRAY_CLOSE)
            || (tag == TAG_OBJECT_OPEN && close_tag == TAG_OBJECT_CLOSE)
        {
            Some((wc & PAYLOAD_MASK) as usize)
        } else {
            None
        }
    }

    #[inline]
    pub fn is_empty(&self) -> Option<bool> {
        self.len().map(|n| n == 0)
    }

    /// Chained object lookup (`doc.root().get("statuses")`), skipping non-matching subtrees in O(1).
    #[inline]
    pub fn get(&self, key: &str) -> DomNode<'a> {
        self.get_bytes(key.as_bytes())
    }

    pub fn get_bytes(&self, key: &[u8]) -> DomNode<'a> {
        let Some(i) = self.idx else {
            return *self;
        };
        let Some(&w0) = self.doc.tape.get(i) else {
            return DomNode { doc: self.doc, idx: None };
        };
        if (w0 >> TAG_SHIFT) as u8 != TAG_OBJECT_OPEN {
            return DomNode { doc: self.doc, idx: None };
        }
        let span = (w0 & PAYLOAD_MASK) as usize;
        if span < 2 || span > self.doc.tape.len() - i {
            return DomNode { doc: self.doc, idx: None };
        }
        let close_idx = i + span - 1;
        let mut cur = i + 1;
        while cur < close_idx {
            let k_node = DomNode { doc: self.doc, idx: Some(cur) };
            let Some(kbytes) = k_node.as_str_bytes() else {
                return DomNode { doc: self.doc, idx: None };
            };
            if close_idx - cur <= 2 {
                return DomNode { doc: self.doc, idx: None };
            }
            let val_idx = cur + 2;
            if kbytes == key {
                return DomNode { doc: self.doc, idx: Some(val_idx) };
            }
            let Some(next) = self.doc.next_sibling(val_idx) else {
                return DomNode { doc: self.doc, idx: None };
            };
            if next <= cur {
                return DomNode { doc: self.doc, idx: None };
            }
            cur = next;
        }
        DomNode { doc: self.doc, idx: None }
    }

    /// Chained array index (`node.at(0)`), skipping preceding subtrees in O(1) each.
    pub fn at(&self, n: usize) -> DomNode<'a> {
        let Some(mut it) = self.array_iter() else {
            return DomNode { doc: self.doc, idx: None };
        };
        it.nth(n).unwrap_or(DomNode { doc: self.doc, idx: None })
    }

    pub fn array_iter(&self) -> Option<DomArrayIter<'a>> {
        let i = self.idx?;
        let w0 = *self.doc.tape.get(i)?;
        if (w0 >> TAG_SHIFT) as u8 != TAG_ARRAY_OPEN {
            return None;
        }
        let span = (w0 & PAYLOAD_MASK) as usize;
        if span < 2 || span > self.doc.tape.len() - i {
            return None;
        }
        Some(DomArrayIter {
            doc: self.doc,
            cur: i + 1,
            close_idx: i + span - 1,
        })
    }

    pub fn object_iter(&self) -> Option<DomObjectIter<'a>> {
        let i = self.idx?;
        let w0 = *self.doc.tape.get(i)?;
        if (w0 >> TAG_SHIFT) as u8 != TAG_OBJECT_OPEN {
            return None;
        }
        let span = (w0 & PAYLOAD_MASK) as usize;
        if span < 2 || span > self.doc.tape.len() - i {
            return None;
        }
        Some(DomObjectIter {
            doc: self.doc,
            cur: i + 1,
            close_idx: i + span - 1,
        })
    }
}

pub struct DomArrayIter<'a> {
    doc: DomDoc<'a>,
    cur: usize,
    close_idx: usize,
}

impl<'a> Iterator for DomArrayIter<'a> {
    type Item = DomNode<'a>;

    #[inline]
    fn next(&mut self) -> Option<Self::Item> {
        if self.cur >= self.close_idx {
            return None;
        }
        let idx = self.cur;
        let next = self.doc.next_sibling(idx)?;
        if next <= idx || next > self.close_idx {
            self.cur = self.close_idx;
            return None;
        }
        self.cur = next;
        Some(DomNode {
            doc: self.doc,
            idx: Some(idx),
        })
    }
}

pub struct DomObjectIter<'a> {
    doc: DomDoc<'a>,
    cur: usize,
    close_idx: usize,
}

impl<'a> Iterator for DomObjectIter<'a> {
    type Item = (&'a [u8], DomNode<'a>);

    #[inline]
    fn next(&mut self) -> Option<Self::Item> {
        if self.cur >= self.close_idx {
            return None;
        }
        let k_node = DomNode {
            doc: self.doc,
            idx: Some(self.cur),
        };
        let kbytes = k_node.as_str_bytes()?;
        if self.close_idx - self.cur <= 2 {
            self.cur = self.close_idx;
            return None;
        }
        let val_idx = self.cur + 2;
        let next = self.doc.next_sibling(val_idx)?;
        if next <= self.cur || next > self.close_idx {
            self.cur = self.close_idx;
            return None;
        }
        self.cur = next;
        Some((
            kbytes,
            DomNode {
                doc: self.doc,
                idx: Some(val_idx),
            },
        ))
    }
}
