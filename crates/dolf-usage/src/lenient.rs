//! Fields of formats that are not a stable API: a value of another type counts as absent
//! instead of losing the whole record.

use std::borrow::Cow;
use std::fmt;

use serde::de::{Deserialize, Deserializer, IgnoredAny, MapAccess, SeqAccess, Visitor};

/// Drains a value of no interest.
macro_rules! ignore_compound {
    ($value:expr) => {
        fn visit_seq<A: SeqAccess<'de>>(self, mut a: A) -> Result<Self::Value, A::Error> {
            while a.next_element::<IgnoredAny>()?.is_some() {}
            Ok($value)
        }
        fn visit_map<A: MapAccess<'de>>(self, mut a: A) -> Result<Self::Value, A::Error> {
            while a.next_entry::<IgnoredAny, IgnoredAny>()?.is_some() {}
            Ok($value)
        }
    };
}

macro_rules! ignore_scalar {
    ($value:expr => $($method:ident($ty:ty)),*) => {
        $(fn $method<E>(self, _: $ty) -> Result<Self::Value, E> {
            Ok($value)
        })*
    };
}

/// A count: 0 for anything that is not a number, or below 0.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Num(pub(crate) f64, pub(crate) u64);

impl Num {
    pub(crate) fn count(self) -> u64 {
        self.1
    }
}

impl<'de> Deserialize<'de> for Num {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct V;
        impl<'de> Visitor<'de> for V {
            type Value = Num;
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a number")
            }
            #[allow(clippy::cast_precision_loss)]
            fn visit_u64<E>(self, v: u64) -> Result<Num, E> {
                Ok(Num(v as f64, v))
            }
            #[allow(clippy::cast_precision_loss)]
            fn visit_i64<E>(self, v: i64) -> Result<Num, E> {
                Ok(Num(v as f64, u64::try_from(v).unwrap_or(0)))
            }
            // A float-to-integer cast saturates, and NaN is 0.
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            fn visit_f64<E>(self, v: f64) -> Result<Num, E> {
                Ok(Num(v, v as u64))
            }
            ignore_scalar!(Num::default() => visit_bool(bool), visit_str(&str));
            fn visit_unit<E>(self) -> Result<Num, E> {
                Ok(Num::default())
            }
            ignore_compound!(Num::default());
        }
        d.deserialize_any(V)
    }
}

/// A string, borrowed from the line when it has no escapes; empty for anything else.
///
/// No `Debug`: it can hold what the user typed.
#[derive(Clone, Default)]
pub(crate) struct Text<'a>(pub(crate) Cow<'a, str>);

impl<'de: 'a, 'a> Deserialize<'de> for Text<'a> {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct V;
        impl<'de> Visitor<'de> for V {
            type Value = Cow<'de, str>;
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a string")
            }
            fn visit_borrowed_str<E>(self, v: &'de str) -> Result<Self::Value, E> {
                Ok(Cow::Borrowed(v))
            }
            fn visit_str<E>(self, v: &str) -> Result<Self::Value, E> {
                Ok(Cow::Owned(v.to_owned()))
            }
            ignore_scalar!(Cow::Borrowed("") => visit_bool(bool), visit_u64(u64), visit_i64(i64), visit_f64(f64));
            fn visit_unit<E>(self) -> Result<Self::Value, E> {
                Ok(Cow::Borrowed(""))
            }
            ignore_compound!(Cow::Borrowed(""));
        }
        d.deserialize_any(V).map(Text)
    }
}

/// `true` only for `true`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Flag(pub(crate) bool);

impl<'de> Deserialize<'de> for Flag {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct V;
        impl<'de> Visitor<'de> for V {
            type Value = bool;
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a boolean")
            }
            fn visit_bool<E>(self, v: bool) -> Result<bool, E> {
                Ok(v)
            }
            ignore_scalar!(false => visit_u64(u64), visit_i64(i64), visit_f64(f64), visit_str(&str));
            fn visit_unit<E>(self) -> Result<bool, E> {
                Ok(false)
            }
            ignore_compound!(false);
        }
        d.deserialize_any(V).map(Flag)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wrong_types_are_absent_values() {
        let nums: Vec<Num> =
            serde_json::from_str(r#"[5, -5, 2.9, 1e30, null, "7", true, [1], {"a":1}]"#).unwrap();
        let counts: Vec<u64> = nums.into_iter().map(Num::count).collect();
        assert_eq!(counts, [5, 0, 2, u64::MAX, 0, 0, 0, 0, 0]);
        let texts: Vec<Text<'_>> =
            serde_json::from_str(r#"["a", "b\nc", 5, null, true, ["x"], {"a":"b"}]"#).unwrap();
        let texts: Vec<&str> = texts.iter().map(|t| &*t.0).collect();
        assert_eq!(texts, ["a", "b\nc", "", "", "", "", ""]);
        let flags: Vec<Flag> =
            serde_json::from_str(r#"[true, false, 1, "true", null, []]"#).unwrap();
        assert_eq!(flags.iter().filter(|f| f.0).count(), 1);
    }
}
