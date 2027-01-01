//! Reading protobuf without its schema: Antigravity doesn't publish one, so
//! fields go by their number. Nothing in here trusts the data. A message is
//! only ever looked through, never built up in memory, and how deep to look
//! comes from the code that asks, not from the data.

use std::borrow::Cow;

/// How many fields of one message to look at. A long chat's last request has
/// some thousands.
const MAX_FIELDS: usize = 200_000;

/// What a field holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Held<'a> {
    Number(u64),
    /// Text, a message, or packed numbers: only the reader knows which.
    Bytes(&'a [u8]),
    /// Eight or four bytes, which nothing Grace reads is kept in.
    Fixed,
}

/// A message's bytes. Reading stops at the first thing that isn't protobuf,
/// and what came before it still counts.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct Message<'a>(pub &'a [u8]);

impl<'a> Message<'a> {
    fn fields(self) -> Fields<'a> {
        Fields {
            rest: self.0,
            left: MAX_FIELDS,
            broken: false,
        }
    }

    /// Whether all of it reads as protobuf.
    pub fn is_whole(self) -> bool {
        let mut fields = self.fields();
        fields.by_ref().for_each(drop);
        !fields.broken
    }

    /// The field's number. Of several the last one counts, as in protobuf.
    pub fn number(self, field: u32) -> Option<u64> {
        self.fields()
            .filter_map(|(n, held)| match held {
                Held::Number(number) if n == field => Some(number),
                _ => None,
            })
            .last()
    }

    /// Every one of a repeated field, in order.
    pub fn all(self, field: u32) -> impl Iterator<Item = Message<'a>> {
        self.fields().filter_map(move |(n, held)| match held {
            Held::Bytes(bytes) if n == field => Some(Message(bytes)),
            _ => None,
        })
    }

    pub fn get(self, field: u32) -> Option<Message<'a>> {
        self.all(field).last()
    }

    pub fn text(self, field: u32) -> Option<Cow<'a, str>> {
        self.get(field).map(Message::as_text)
    }

    /// Its bytes as text. What isn't UTF-8 shows as `�`.
    pub fn as_text(self) -> Cow<'a, str> {
        String::from_utf8_lossy(self.0)
    }

    /// A list of numbers, packed into one field or each in its own.
    pub fn numbers(self, field: u32) -> Vec<u64> {
        let mut found = Vec::new();
        for (n, held) in self.fields().filter(|(n, _)| *n == field) {
            debug_assert_eq!(n, field);
            match held {
                Held::Number(number) => found.push(number),
                Held::Bytes(mut packed) => {
                    while let Some((number, rest)) = varint(packed) {
                        if found.len() >= MAX_FIELDS {
                            break;
                        }
                        found.push(number);
                        packed = rest;
                    }
                }
                Held::Fixed => {}
            }
        }
        found
    }

    /// The first text in it that `wanted` takes, in messages up to `depth`
    /// deep.
    pub fn find_text(self, depth: u32, wanted: &dyn Fn(&str) -> bool) -> Option<String> {
        self.fields().find_map(|(_, held)| {
            let Held::Bytes(bytes) = held else {
                return None;
            };
            if let Ok(text) = std::str::from_utf8(bytes)
                && wanted(text)
            {
                return Some(text.to_string());
            }
            match depth {
                0 => None,
                _ => Message(bytes).find_text(depth - 1, wanted),
            }
        })
    }
}

struct Fields<'a> {
    rest: &'a [u8],
    left: usize,
    broken: bool,
}

impl<'a> Iterator for Fields<'a> {
    type Item = (u32, Held<'a>);

    fn next(&mut self) -> Option<Self::Item> {
        if self.rest.is_empty() || self.broken {
            return None;
        }
        let found = self.left.checked_sub(1).and_then(|left| {
            self.left = left;
            field(self.rest)
        });
        match found {
            Some((number, held, rest)) => {
                self.rest = rest;
                Some((number, held))
            }
            None => {
                self.broken = true;
                None
            }
        }
    }
}

fn field(bytes: &[u8]) -> Option<(u32, Held<'_>, &[u8])> {
    let (key, rest) = varint(bytes)?;
    let number = u32::try_from(key >> 3).ok().filter(|number| *number > 0)?;
    let (held, rest) = match key & 7 {
        0 => {
            let (value, rest) = varint(rest)?;
            (Held::Number(value), rest)
        }
        1 => (Held::Fixed, rest.get(8..)?),
        2 => {
            let (len, rest) = varint(rest)?;
            let (inside, rest) = rest.split_at_checked(usize::try_from(len).ok()?)?;
            (Held::Bytes(inside), rest)
        }
        5 => (Held::Fixed, rest.get(4..)?),
        // Groups, which went out of use long ago, and what doesn't exist.
        _ => return None,
    };
    Some((number, held, rest))
}

/// A number of up to ten bytes, and what follows it.
fn varint(bytes: &[u8]) -> Option<(u64, &[u8])> {
    let mut value = 0u64;
    for (n, byte) in bytes.iter().take(10).enumerate() {
        let part = u64::from(byte & 0x7f);
        // The tenth byte has room for one more bit.
        if n == 9 && part > 1 {
            return None;
        }
        value |= part << (7 * n);
        if byte & 0x80 == 0 {
            return Some((value, &bytes[n + 1..]));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_numbers_text_and_messages() {
        // 1: 300, 2: "hi", 3: { 1: 5 }, 1: 7
        let bytes = [
            0x08, 0xac, 0x02, 0x12, 2, b'h', b'i', 0x1a, 2, 0x08, 5, 0x08, 7,
        ];
        let message = Message(&bytes);
        assert!(message.is_whole());
        assert_eq!(message.number(1), Some(7), "the last one counts");
        assert_eq!(message.text(2).as_deref(), Some("hi"));
        assert_eq!(message.get(3).unwrap().number(1), Some(5));
        assert_eq!(message.number(2), None);
        assert_eq!(message.get(9), None);
    }

    #[test]
    fn reads_lists_packed_or_not() {
        assert_eq!(Message(&[0x12, 3, 1, 0xac, 2]).numbers(2), [1, 300]);
        assert_eq!(Message(&[0x10, 1, 0x10, 2]).numbers(2), [1, 2]);
        assert_eq!(Message(&[0x12, 2, 1, 0xff]).numbers(2), [1], "cut off");
    }

    #[test]
    fn skips_what_it_doesnt_need() {
        // 1: eight bytes, 2: four bytes, 3: 1
        let bytes = [0x09, 0, 0, 0, 0, 0, 0, 0, 0, 0x15, 0, 0, 0, 0, 0x18, 1];
        assert!(Message(&bytes).is_whole());
        assert_eq!(Message(&bytes).number(3), Some(1));
    }

    #[test]
    fn stops_where_it_breaks_and_keeps_what_came_before() {
        for end in [
            &[0x12, 200][..], // longer than what's there
            &[
                0x12, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 1,
            ], // the longest
            &[0xff; 20],      // a number without an end
            &[0x10],          // no value
            &[0x13, 0x14],    // a group
            &[0x00, 0x00],    // field 0
            &[0x11, 1, 2],    // eight bytes that aren't there
        ] {
            let bytes = [&[0x08, 9][..], end].concat();
            let message = Message(&bytes);
            assert!(!message.is_whole(), "{end:?}");
            assert_eq!(message.number(1), Some(9), "{end:?}");
        }
    }

    #[test]
    fn looks_only_as_deep_as_asked_and_at_so_many_fields() {
        let mut nested = b"needle".to_vec();
        for _ in 0..50 {
            let len = nested.len() as u8;
            nested = [&[0x0a, len][..], &nested].concat();
        }
        let wanted = |text: &str| text == "needle";
        assert_eq!(Message(&nested).find_text(3, &wanted), None);
        assert!(Message(&nested).find_text(60, &wanted).is_some());

        let many = [0x08, 1].repeat(MAX_FIELDS + 1);
        assert!(!Message(&many).is_whole());
        assert_eq!(Message(&many).number(1), Some(1));
    }

    /// Every cut and every changed byte of a message.
    #[test]
    fn never_panics() {
        let bytes = [
            0x08, 0xac, 0x02, 0x12, 2, b'h', b'i', 0x1a, 2, 0x08, 5, 0x09, 1, 2, 3, 4, 5, 6, 7, 8,
        ];
        let look = |bytes: &[u8]| {
            let message = Message(bytes);
            message.is_whole();
            for field in 0..5 {
                message.number(field);
                message.text(field);
                message.numbers(field);
            }
            message.find_text(4, &|_| false);
        };
        for at in 0..bytes.len() {
            look(&bytes[..at]);
            for byte in 0..=255 {
                let mut changed = bytes;
                changed[at] = byte;
                look(&changed);
            }
        }
    }
}
