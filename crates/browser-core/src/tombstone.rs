//! Reads the stack out of Android's report about a crash in native code.
//!
//! From version 12, Android hands apps their own tombstones as a protocol buffer. Only
//! the few fields that explain a crash are read here, and none of the memory contents.
//! The field numbers are those of `tombstone.proto` in Android's `debuggerd`.

use std::fmt::Write;

const MAX_FRAMES: usize = 48;

/// The signal, the abort message and the stack of the thread that crashed, or `None`
/// if this is not a tombstone.
pub fn describe(tombstone: &[u8]) -> Option<String> {
    let mut crashed = 0;
    let mut text = String::new();
    for (field, value) in Fields(tombstone) {
        match (field, value) {
            (6, Value::Number(id)) => crashed = id,
            (10, Value::Bytes(signal)) => {
                let name = |number| string(signal, number).unwrap_or_default();
                let _ = writeln!(text, "signal {} {}", name(2), name(4));
            }
            (14, Value::Bytes(message)) => {
                let _ = writeln!(text, "abort: {}", String::from_utf8_lossy(message));
            }
            _ => {}
        }
    }
    let thread = Fields(tombstone).find_map(|(field, value)| {
        let Value::Bytes(entry) = value else { return None };
        let id = Fields(entry).find_map(|(field, value)| match value {
            Value::Number(id) if field == 1 => Some(id),
            _ => None,
        });
        if field == 16 && id == Some(crashed) { bytes(entry, 2) } else { None }
    })?;
    let _ = writeln!(text, "thread {}", string(thread, 2).unwrap_or_default());
    let frames = Fields(thread).filter_map(|(field, value)| match value {
        Value::Bytes(frame) if field == 4 => Some(frame),
        _ => None,
    });
    for (index, frame) in frames.take(MAX_FRAMES).enumerate() {
        let position = Fields(frame).find_map(|(field, value)| match value {
            Value::Number(position) if field == 1 => Some(position),
            _ => None,
        });
        let file = string(frame, 6).unwrap_or_default();
        let file = file.rsplit('/').next().unwrap_or_default();
        let _ = write!(text, "#{index:02} 0x{:x} {file}", position.unwrap_or_default());
        if let Some(function) = string(frame, 4).filter(|function| !function.is_empty()) {
            let _ = write!(text, " ({function})");
        }
        text.push('\n');
    }
    Some(text)
}

fn bytes(message: &[u8], wanted: u64) -> Option<&[u8]> {
    Fields(message).find_map(|(field, value)| match value {
        Value::Bytes(bytes) if field == wanted => Some(bytes),
        _ => None,
    })
}

fn string(message: &[u8], wanted: u64) -> Option<String> {
    bytes(message, wanted).map(|bytes| String::from_utf8_lossy(bytes).into_owned())
}

enum Value<'a> {
    Number(u64),
    Bytes(&'a [u8]),
}

/// The fields of a message. Ends early at anything that is not well-formed.
struct Fields<'a>(&'a [u8]);

impl<'a> Fields<'a> {
    fn varint(&mut self) -> Option<u64> {
        let mut number = 0_u64;
        for shift in (0..64).step_by(7) {
            let (byte, rest) = self.0.split_first()?;
            self.0 = rest;
            number |= u64::from(byte & 0x7f) << shift;
            if byte & 0x80 == 0 {
                return Some(number);
            }
        }
        None
    }

    fn take(&mut self, length: usize) -> Option<&'a [u8]> {
        let (taken, rest) = self.0.split_at_checked(length)?;
        self.0 = rest;
        Some(taken)
    }
}

impl<'a> Iterator for Fields<'a> {
    type Item = (u64, Value<'a>);

    fn next(&mut self) -> Option<Self::Item> {
        let tag = self.varint()?;
        let value = match tag & 7 {
            0 => Value::Number(self.varint()?),
            1 => Value::Bytes(self.take(8)?),
            2 => {
                let length = usize::try_from(self.varint()?).ok()?;
                Value::Bytes(self.take(length)?)
            }
            5 => Value::Bytes(self.take(4)?),
            _ => return None,
        };
        Some((tag >> 3, value))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn number(field: u8, value: u8) -> Vec<u8> {
        vec![field << 3, value]
    }

    /// Fields from 16 on need two bytes for their tag.
    fn message(field: u8, content: &[u8]) -> Vec<u8> {
        let tag = u16::from(field) << 3 | 2;
        let mut bytes = if tag < 128 {
            vec![tag as u8]
        } else {
            vec![(tag & 0x7f) as u8 | 0x80, (tag >> 7) as u8]
        };
        assert!(content.len() < 16384);
        bytes.extend([(content.len() & 0x7f) as u8 | 0x80, (content.len() >> 7) as u8]);
        bytes.extend(content);
        bytes
    }

    fn thread(id: u8, name: &str, function: &str) -> Vec<u8> {
        let frame = [
            number(1, 0x42),
            message(4, function.as_bytes()),
            message(6, b"/data/app/x/lib/arm64/libxul.so"),
        ]
        .concat();
        let thread = [number(1, id), message(2, name.as_bytes()), message(4, &frame)].concat();
        message(16, &[number(1, id), message(2, &thread)].concat())
    }

    fn tombstone() -> Vec<u8> {
        [
            number(5, 10),
            number(6, 11),
            message(
                10,
                &[number(1, 11), message(2, b"SIGSEGV"), message(4, b"SEGV_MAPERR")].concat(),
            ),
            message(14, b"it broke"),
            thread(10, "main", "wait"),
            thread(11, "Renderer", "draw"),
        ]
        .concat()
    }

    #[test]
    fn the_thread_that_crashed_is_described() {
        assert_eq!(
            describe(&tombstone()).unwrap(),
            "signal SIGSEGV SEGV_MAPERR\nabort: it broke\nthread Renderer\n#00 0x42 libxul.so (draw)\n"
        );
    }

    #[test]
    fn anything_else_is_refused_without_a_panic() {
        assert_eq!(describe(b""), None);
        assert_eq!(describe(b"----- pid 1 at 2026 -----"), None);
        let whole = tombstone();
        for end in 0..whole.len() {
            let _ = describe(&whole[..end]);
        }
        for index in 0..whole.len() {
            let mut damaged = whole.clone();
            damaged[index] = 0xff;
            let _ = describe(&damaged);
        }
    }
}
