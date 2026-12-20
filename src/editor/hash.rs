//! A fast 64-bit fingerprint of any `Serialize` value, without building JSON.
//!
//! The journal fingerprints every entity before and after a mutating tool call to find the ones that
//! changed. Formatting 16k entities as JSON twice per call would cost milliseconds; this serializer
//! feeds the raw bits of each field (an f32 as its 32 bits, a string as its bytes) into an Fx-style
//! hash, so it costs about as much as reading the fields once. Because it goes through serde it sees
//! every field, including fields added to `Entity` later.

use serde::ser::{self, Serialize};

const K: u64 = 0x517c_c1b7_2722_0a95;

#[derive(Default)]
pub struct Fx(u64);

impl Fx {
    #[inline]
    fn word(&mut self, w: u64) {
        self.0 = (self.0.rotate_left(5) ^ w).wrapping_mul(K);
    }
    fn bytes(&mut self, b: &[u8]) {
        let mut chunks = b.chunks_exact(8);
        for c in &mut chunks {
            self.word(u64::from_le_bytes(c.try_into().unwrap()));
        }
        let rest = chunks.remainder();
        if !rest.is_empty() {
            let mut buf = [0u8; 8];
            buf[..rest.len()].copy_from_slice(rest);
            self.word(u64::from_le_bytes(buf));
        }
        self.word(b.len() as u64 ^ 0xff00);
    }
}

/// Fingerprint of a value (the same value always gives the same number within one build).
pub fn fingerprint<T: Serialize + ?Sized>(v: &T) -> u64 {
    let mut h = Fx(0x9e37_79b9_7f4a_7c15);
    let _ = v.serialize(&mut h);
    h.0
}

#[derive(Debug)]
pub struct Never;
impl std::fmt::Display for Never {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("hash")
    }
}
impl std::error::Error for Never {}
impl ser::Error for Never {
    fn custom<T: std::fmt::Display>(_: T) -> Self {
        Never
    }
}

type R = Result<(), Never>;

impl ser::Serializer for &mut Fx {
    type Ok = ();
    type Error = Never;
    type SerializeSeq = Self;
    type SerializeTuple = Self;
    type SerializeTupleStruct = Self;
    type SerializeTupleVariant = Self;
    type SerializeMap = Self;
    type SerializeStruct = Self;
    type SerializeStructVariant = Self;

    fn serialize_bool(self, v: bool) -> R {
        self.word(v as u64 | 0x10);
        Ok(())
    }
    fn serialize_i8(self, v: i8) -> R {
        self.serialize_i64(v as i64)
    }
    fn serialize_i16(self, v: i16) -> R {
        self.serialize_i64(v as i64)
    }
    fn serialize_i32(self, v: i32) -> R {
        self.serialize_i64(v as i64)
    }
    fn serialize_i64(self, v: i64) -> R {
        self.word(v as u64);
        Ok(())
    }
    fn serialize_u8(self, v: u8) -> R {
        self.serialize_u64(v as u64)
    }
    fn serialize_u16(self, v: u16) -> R {
        self.serialize_u64(v as u64)
    }
    fn serialize_u32(self, v: u32) -> R {
        self.serialize_u64(v as u64)
    }
    fn serialize_u64(self, v: u64) -> R {
        self.word(v);
        Ok(())
    }
    fn serialize_f32(self, v: f32) -> R {
        self.word(v.to_bits() as u64 | 0x1_0000_0000);
        Ok(())
    }
    fn serialize_f64(self, v: f64) -> R {
        self.word(v.to_bits());
        Ok(())
    }
    fn serialize_char(self, v: char) -> R {
        self.serialize_u64(v as u64)
    }
    fn serialize_str(self, v: &str) -> R {
        self.bytes(v.as_bytes());
        Ok(())
    }
    fn serialize_bytes(self, v: &[u8]) -> R {
        self.bytes(v);
        Ok(())
    }
    fn serialize_none(self) -> R {
        self.word(0x4e4f4e45);
        Ok(())
    }
    fn serialize_some<T: ?Sized + Serialize>(self, v: &T) -> R {
        self.word(0x534f4d45);
        v.serialize(self)
    }
    fn serialize_unit(self) -> R {
        self.word(0x554e4954);
        Ok(())
    }
    fn serialize_unit_struct(self, _: &'static str) -> R {
        self.serialize_unit()
    }
    fn serialize_unit_variant(self, _: &'static str, i: u32, _: &'static str) -> R {
        self.serialize_u32(i)
    }
    fn serialize_newtype_struct<T: ?Sized + Serialize>(self, _: &'static str, v: &T) -> R {
        v.serialize(self)
    }
    fn serialize_newtype_variant<T: ?Sized + Serialize>(self, _: &'static str, i: u32, _: &'static str, v: &T) -> R {
        self.word(i as u64);
        v.serialize(self)
    }
    fn serialize_seq(self, len: Option<usize>) -> Result<Self, Never> {
        self.word(len.unwrap_or(usize::MAX) as u64 ^ 0x5345);
        Ok(self)
    }
    fn serialize_tuple(self, _: usize) -> Result<Self, Never> {
        Ok(self)
    }
    fn serialize_tuple_struct(self, _: &'static str, _: usize) -> Result<Self, Never> {
        Ok(self)
    }
    fn serialize_tuple_variant(self, _: &'static str, i: u32, _: &'static str, _: usize) -> Result<Self, Never> {
        self.word(i as u64);
        Ok(self)
    }
    fn serialize_map(self, len: Option<usize>) -> Result<Self, Never> {
        self.word(len.unwrap_or(usize::MAX) as u64 ^ 0x4d41);
        Ok(self)
    }
    fn serialize_struct(self, _: &'static str, _: usize) -> Result<Self, Never> {
        Ok(self)
    }
    fn serialize_struct_variant(self, _: &'static str, i: u32, _: &'static str, _: usize) -> Result<Self, Never> {
        self.word(i as u64);
        Ok(self)
    }
}

impl ser::SerializeSeq for &mut Fx {
    type Ok = ();
    type Error = Never;
    fn serialize_element<T: ?Sized + Serialize>(&mut self, v: &T) -> R {
        v.serialize(&mut **self)
    }
    fn end(self) -> R {
        Ok(())
    }
}
impl ser::SerializeTuple for &mut Fx {
    type Ok = ();
    type Error = Never;
    fn serialize_element<T: ?Sized + Serialize>(&mut self, v: &T) -> R {
        v.serialize(&mut **self)
    }
    fn end(self) -> R {
        Ok(())
    }
}
impl ser::SerializeTupleStruct for &mut Fx {
    type Ok = ();
    type Error = Never;
    fn serialize_field<T: ?Sized + Serialize>(&mut self, v: &T) -> R {
        v.serialize(&mut **self)
    }
    fn end(self) -> R {
        Ok(())
    }
}
impl ser::SerializeTupleVariant for &mut Fx {
    type Ok = ();
    type Error = Never;
    fn serialize_field<T: ?Sized + Serialize>(&mut self, v: &T) -> R {
        v.serialize(&mut **self)
    }
    fn end(self) -> R {
        Ok(())
    }
}
impl ser::SerializeMap for &mut Fx {
    type Ok = ();
    type Error = Never;
    fn serialize_key<T: ?Sized + Serialize>(&mut self, k: &T) -> R {
        k.serialize(&mut **self)
    }
    fn serialize_value<T: ?Sized + Serialize>(&mut self, v: &T) -> R {
        v.serialize(&mut **self)
    }
    fn end(self) -> R {
        Ok(())
    }
}
impl ser::SerializeStruct for &mut Fx {
    type Ok = ();
    type Error = Never;
    // (a struct's fields always come in the same order, so their names need not be hashed; a skipped field
    // leaves a marker so that skipping one changes the fingerprint)
    fn serialize_field<T: ?Sized + Serialize>(&mut self, _: &'static str, v: &T) -> R {
        v.serialize(&mut **self)
    }
    fn skip_field(&mut self, _: &'static str) -> R {
        self.word(0x534b4950);
        Ok(())
    }
    fn end(self) -> R {
        Ok(())
    }
}
impl ser::SerializeStructVariant for &mut Fx {
    type Ok = ();
    type Error = Never;
    fn serialize_field<T: ?Sized + Serialize>(&mut self, k: &'static str, v: &T) -> R {
        self.bytes(k.as_bytes());
        v.serialize(&mut **self)
    }
    fn end(self) -> R {
        Ok(())
    }
}

/// Bytes a value takes as JSON (for the journal's memory estimate), without building the string.
pub fn json_len<T: Serialize + ?Sized>(v: &T) -> usize {
    struct Count(usize);
    impl std::io::Write for Count {
        fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
            self.0 += b.len();
            Ok(b.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let mut c = Count(0);
    let _ = serde_json::to_writer(&mut c, v);
    c.0
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene::Entity;

    #[test]
    fn fingerprint_sees_every_field() {
        let a = Entity { id: 3, mesh: "cube".into(), ..Default::default() };
        let base = fingerprint(&a);
        assert_eq!(base, fingerprint(&a.clone()));
        let mut b = a.clone();
        b.position[1] += 0.001;
        assert_ne!(base, fingerprint(&b));
        let mut b = a.clone();
        b.data = serde_json::json!({"hp": 3});
        assert_ne!(base, fingerprint(&b));
        let mut b = a.clone();
        b.tags.push("x".into());
        assert_ne!(base, fingerprint(&b));
        let mut b = a.clone();
        b.dynamic = true; // a field skipped when false
        assert_ne!(base, fingerprint(&b));
        assert!(json_len(&a) > 20);
    }
}
