//! One difference of a pack: how to write an object with pieces of another one.

use crate::error::{Error, Result};

/// The step copies a piece of the base, instead of bringing its own bytes.
const COPIES: u8 = 0x80;
/// What a copy without a length copies.
const WHOLE_COPY: usize = 0x1_0000;

pub(super) struct Delta {
    /// The length of the object that it starts from.
    base: usize,
    /// The length of the one that it writes.
    pub(super) len: usize,
    content: Vec<u8>,
    /// Where its steps start.
    at: usize,
}

impl Delta {
    /// The difference `content`, already decompressed. What its steps say is seen later.
    pub(super) fn new(content: Vec<u8>) -> Result<Self> {
        let mut bytes = content.iter();
        let (base, len) = (varint(&mut bytes)?, varint(&mut bytes)?);
        let at = content.len() - bytes.len();
        Ok(Self {
            base,
            len,
            content,
            at,
        })
    }

    /// Writes in `out`, over what it had, the object that comes from `base`.
    pub(super) fn apply(&self, base: &[u8], out: &mut Vec<u8>) -> Result<()> {
        if base.len() != self.base {
            return Err(Error::Damaged);
        }
        out.clear();
        out.reserve(self.len);
        let mut steps = &self.content[self.at..];
        while let Some((&step, rest)) = steps.split_first() {
            let piece;
            (piece, steps) = if step & COPIES != 0 {
                let (from, rest) = number(step & 0xf, rest)?;
                let (len, rest) = number(step >> 4 & 7, rest)?;
                let len = if len == 0 { WHOLE_COPY } else { len };
                (base.get(from..from + len).ok_or(Error::Damaged)?, rest)
            } else {
                // None at all is kept for the future.
                let own = rest.split_at_checked(step.into()).filter(|_| step != 0);
                own.ok_or(Error::Damaged)?
            };
            if piece.len() > self.len - out.len() {
                return Err(Error::Damaged);
            }
            out.extend_from_slice(piece);
        }
        if out.len() == self.len {
            Ok(())
        } else {
            Err(Error::Damaged)
        }
    }
}

/// A number whose bytes, the lowest first, are only there where `present` has a bit; and what
/// follows it.
fn number(present: u8, bytes: &[u8]) -> Result<(usize, &[u8])> {
    let mut number = 0;
    let mut bytes = bytes.iter();
    for n in 0..4 {
        if present >> n & 1 == 1 {
            number |= usize::from(*bytes.next().ok_or(Error::Damaged)?) << (8 * n);
        }
    }
    Ok((number, bytes.as_slice()))
}

/// A length in groups of 7 bits, the lowest first.
fn varint<'a>(bytes: &mut impl Iterator<Item = &'a u8>) -> Result<usize> {
    let mut number = 0;
    for shift in (0..u64::BITS).step_by(7) {
        let byte = bytes.next().ok_or(Error::Damaged)?;
        number |= u64::from(byte & 0x7f) << shift;
        if byte & 0x80 == 0 {
            return usize::try_from(number).map_err(|_| Error::TooLong);
        }
    }
    Err(Error::Damaged)
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    pub(in super::super) fn varint_of(mut n: u64) -> Vec<u8> {
        let mut out = Vec::new();
        while n > 0x7f {
            out.push(u8::try_from(n & 0x7f).unwrap() | 0x80);
            n >>= 7;
        }
        out.push(u8::try_from(n).unwrap());
        out
    }

    fn apply(base: &[u8], len: u64, steps: &[u8]) -> Result<Vec<u8>> {
        let content = [varint_of(base.len() as u64), varint_of(len), steps.into()].concat();
        let mut out = b"what was there".to_vec();
        Delta::new(content)?.apply(base, &mut out)?;
        Ok(out)
    }

    #[test]
    fn copies_and_own_bytes_make_the_object() {
        let base = b"0123456789";
        // From 2, 3 bytes; "ab"; from 0, 1 byte.
        let steps = [0x91, 2, 3, 2, b'a', b'b', 0x90, 1];
        assert_eq!(apply(base, 6, &steps), Ok(b"234ab0".to_vec()));
        assert_eq!(apply(base, 0, &[]), Ok(Vec::new()));
        // Every byte of the place and of the length, and the length that is not written.
        let mut long = vec![0; 0x0102_0304 + 0x01_0203];
        long[0x0102_0304] = 7;
        let far = [0xff, 0x04, 0x03, 0x02, 0x01, 0x03, 0x02, 0x01];
        let copy = apply(&long, 0x01_0203, &far).unwrap();
        assert_eq!((copy.len(), copy[0]), (0x01_0203, 7));
        assert_eq!(apply(&long, 0x1_0000, &[0x80]).unwrap().len(), 0x1_0000);
        // Only the second byte of each: the others are 0.
        assert_eq!(apply(&long, 0x100, &[0xa2, 1, 1]), Ok(vec![0; 0x100]));
    }

    #[test]
    fn what_does_not_add_up_is_damaged() {
        let base = b"0123456789";
        for (len, steps) in [
            (3, &[0x91, 8, 3][..]),
            (3, &[0x9f, 0xff, 0xff, 0xff, 0xff, 3]),
            (0x1_0000, &[0x80]),
            (3, &[0x91, 2]),
            (3, &[3, b'a', b'b']),
            (0, &[0]),
            // Shorter and longer than it says.
            (4, &[0x90, 3]),
            (2, &[0x90, 3]),
        ] {
            assert_eq!(apply(base, len, steps), Err(Error::Damaged), "{steps:?}");
        }
        let other = Delta::new([varint_of(9), varint_of(0)].concat()).unwrap();
        assert_eq!(other.apply(base, &mut Vec::new()), Err(Error::Damaged));
    }

    #[test]
    fn a_length_that_does_not_end_is_damaged() {
        assert_eq!(varint(&mut [0x80_u8; 20].iter()), Err(Error::Damaged));
        assert_eq!(varint(&mut [0x80_u8].iter()), Err(Error::Damaged));
        assert_eq!(varint(&mut [0x91, 0x2e].iter()), Ok(5905));
        let longest = varint_of(u64::MAX);
        assert_eq!(varint(&mut longest.iter()), Ok(usize::MAX));
    }
}
