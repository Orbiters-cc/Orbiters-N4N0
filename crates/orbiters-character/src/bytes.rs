//! A file's bytes inside another one, taken over in one piece instead of one by one. They are written as any list of numbers up to
//! 255 is, so files of before read the same.
use serde::de::{Deserializer, SeqAccess, Visitor};
use serde::Serializer;

pub fn serialize<S: Serializer>(bytes: &[u8], s: S) -> Result<S::Ok, S::Error> {
    s.serialize_bytes(bytes)
}

pub fn deserialize<'d, D: Deserializer<'d>>(d: D) -> Result<Vec<u8>, D::Error> {
    struct Bytes;
    impl<'d> Visitor<'d> for Bytes {
        type Value = Vec<u8>;
        fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
            f.write_str("bytes")
        }
        fn visit_bytes<E>(self, bytes: &[u8]) -> Result<Vec<u8>, E> {
            Ok(bytes.to_vec())
        }
        fn visit_byte_buf<E>(self, bytes: Vec<u8>) -> Result<Vec<u8>, E> {
            Ok(bytes)
        }
        fn visit_seq<A: SeqAccess<'d>>(self, mut list: A) -> Result<Vec<u8>, A::Error> {
            let mut bytes = vec![];
            while let Some(b) = list.next_element()? {
                bytes.push(b);
            }
            Ok(bytes)
        }
    }
    d.deserialize_byte_buf(Bytes)
}

#[cfg(test)]
mod tests {
    use serde::{Deserialize, Serialize};
    #[derive(Serialize, Deserialize)]
    struct Before {
        a: u32,
        data: Vec<u8>,
        b: u32,
    }
    #[derive(Serialize, Deserialize)]
    struct Now {
        a: u32,
        #[serde(with = "super")]
        data: Vec<u8>,
        b: u32,
    }
    /// What was written before reads the same, and the other way round.
    #[test]
    fn a_file_is_the_same_as_before() {
        let data: Vec<u8> = (0..1000).map(|i| (i * 7) as u8).collect();
        let (before, now) = (postcard::to_allocvec(&Before { a: 3, data: data.clone(), b: 4 }).unwrap(), postcard::to_allocvec(&Now { a: 3, data: data.clone(), b: 4 }).unwrap());
        assert_eq!(before, now);
        let read: Now = postcard::from_bytes(&before).unwrap();
        assert_eq!((read.a, read.data, read.b), (3, data, 4));
        assert!(postcard::from_bytes::<Now>(&before[..500]).is_err());
    }
}
