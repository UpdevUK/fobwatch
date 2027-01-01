use std::collections::VecDeque;

/// The end of what a command prints. A command may print gigabytes, so the beginning is dropped once there is too much.
pub(super) struct Tail {
    bytes: VecDeque<u8>,
    limit: usize,
    seen: u64,
}

impl Tail {
    pub(super) fn new(limit: usize) -> Self {
        Self {
            bytes: VecDeque::new(),
            limit,
            seen: 0,
        }
    }

    pub(super) fn push(&mut self, bytes: &[u8]) {
        self.seen += bytes.len() as u64;
        let bytes = &bytes[bytes.len().saturating_sub(self.limit)..];
        let excess = (self.bytes.len() + bytes.len()).saturating_sub(self.limit);
        self.bytes.drain(..excess);
        self.bytes.extend(bytes);
    }

    /// How many bytes there were so far. It changes with each new output.
    pub(super) const fn seen(&self) -> u64 {
        self.seen
    }

    /// The text, at most as long as the limit, and whether its beginning is missing.
    pub(super) fn text(&self) -> (String, bool) {
        let mut bytes: Vec<u8> = self.bytes.iter().copied().collect();
        let mut cut = self.seen > bytes.len() as u64;
        // PostgreSQL can't store zero bytes in a text.
        bytes.retain(|byte| *byte != 0);
        if cut {
            // The cut may have gone through a character.
            let start = bytes.iter().position(|byte| byte & 0b1100_0000 != 0b1000_0000);
            bytes.drain(..start.unwrap_or(bytes.len()));
        }

        let mut text = String::from_utf8_lossy(&bytes).into_owned();
        // Each byte that isn't text became a sign of three bytes.
        if text.len() > self.limit {
            cut = true;
            let mut start = text.len() - self.limit;
            while !text.is_char_boundary(start) {
                start += 1;
            }
            text.drain(..start);
        }

        (text, cut)
    }
}

#[cfg(test)]
mod tests {
    use super::Tail;

    #[test]
    fn keeps_everything_that_fits() {
        let mut tail = Tail::new(10);
        tail.push(b"one ");
        tail.push("zw\u{f6}lf".as_bytes());
        assert_eq!((tail.text(), tail.seen()), (("one zw\u{f6}lf".to_owned(), false), 10));
    }

    #[test]
    fn keeps_the_end_of_a_long_output() {
        let mut tail = Tail::new(6);
        for number in 0..1000 {
            tail.push(format!("{number}\n").as_bytes());
        }
        assert_eq!(tail.text(), ("8\n999\n".to_owned(), true));

        tail.push(&[b'x'; 100]);
        assert_eq!(tail.text(), ("xxxxxx".to_owned(), true));
    }

    #[test]
    fn never_starts_inside_a_character() {
        let mut tail = Tail::new(4);
        tail.push("\u{20ac}\u{20ac}".as_bytes());
        assert_eq!(tail.text(), ("\u{20ac}".to_owned(), true));
    }

    #[test]
    fn copes_with_bytes_that_are_not_text() {
        let mut tail = Tail::new(9);
        tail.push(b"a\0b");
        assert_eq!(tail.text(), ("ab".to_owned(), false));

        tail.push(&[0xff; 6]);
        assert_eq!(tail.text(), ("\u{fffd}".repeat(3), true));
    }
}
