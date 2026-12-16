//! Wire format for the phone <-> PC data link.
//!
//! One message per line of UTF-8 text, terminated by `\n`. Inside a message,
//! a backslash is written `\\` and a newline `\n` (backslash + n), so multi-line
//! clipboard text fits on one line. Plain single-line text is sent as-is, which
//! keeps the link usable from a simple Bluetooth terminal app.

/// Largest clipboard text we send or accept, in bytes.
pub const MAX_CLIP_BYTES: usize = 64 * 1024;

/// Unterminated input beyond this is discarded (escaping can roughly double the size).
const MAX_PENDING: usize = MAX_CLIP_BYTES * 4;

pub fn encode(text: &str) -> String {
    text.replace('\\', "\\\\")
        .replace("\r\n", "\n")
        .replace('\r', "\n")
        .replace('\n', "\\n")
}

pub fn decode(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut chars = line.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('n') => out.push('\n'),
            Some('\\') => out.push('\\'),
            Some(other) => {
                out.push('\\');
                out.push(other);
            }
            None => out.push('\\'),
        }
    }
    out
}

/// Reassembles messages from byte chunks that may split a line anywhere.
#[derive(Default)]
pub struct LineBuffer {
    pending: Vec<u8>,
}

impl LineBuffer {
    /// Add received bytes; returns every complete, decoded message.
    pub fn push(&mut self, chunk: &[u8]) -> Vec<String> {
        self.pending.extend_from_slice(chunk);
        let mut out = Vec::new();
        while let Some(pos) = self.pending.iter().position(|&b| b == b'\n') {
            let line: Vec<u8> = self.pending.drain(..=pos).collect();
            let text = String::from_utf8_lossy(&line[..line.len() - 1]);
            out.push(decode(text.trim_end_matches('\r')));
        }
        if self.pending.len() > MAX_PENDING {
            self.pending.clear();
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_multiline_and_backslashes() {
        for s in [
            "hello",
            "a\nb\nc",
            r"C:\path\to\file",
            "tail\\",
            "mix \\n literal\nreal",
        ] {
            assert_eq!(decode(&encode(s)), s, "input: {s:?}");
        }
    }

    #[test]
    fn crlf_becomes_single_newline() {
        assert_eq!(decode(&encode("a\r\nb")), "a\nb");
    }

    #[test]
    fn encoded_text_is_one_line() {
        assert!(!encode("a\nb\r\nc").contains('\n'));
    }

    #[test]
    fn reassembles_split_lines_and_utf8() {
        let mut buf = LineBuffer::default();
        let msg = "héllo wörld\n";
        let bytes = msg.as_bytes();
        let (a, b) = bytes.split_at(2); // splits inside the multi-byte 'é'
        assert!(buf.push(a).is_empty());
        assert_eq!(buf.push(b), vec!["héllo wörld".to_string()]);
    }

    #[test]
    fn handles_several_messages_per_chunk_and_crlf() {
        let mut buf = LineBuffer::default();
        assert_eq!(buf.push(b"one\r\ntwo\nthr"), vec!["one", "two"]);
        assert_eq!(buf.push(b"ee\n"), vec!["three"]);
    }
}
