use crate::logic;

pub const VIEW_LIMIT: u64 = 1 << 20;
pub const HEX_LIMIT: usize = 64 << 10;

#[derive(Debug, PartialEq, Eq)]
pub enum Preview {
    Empty,
    Text(String),
    Hex(String),
}

pub fn preview(bytes: &[u8]) -> Preview {
    if bytes.is_empty() {
        return Preview::Empty;
    }
    let hex = || Preview::Hex(hex_dump(&bytes[..bytes.len().min(HEX_LIMIT)]));
    if bytes.contains(&0) {
        return hex();
    }
    match std::str::from_utf8(bytes) {
        Ok(s) => Preview::Text(s.to_string()),
        Err(e) if e.error_len().is_none() => {
            Preview::Text(String::from_utf8_lossy(&bytes[..e.valid_up_to()]).into_owned())
        }
        Err(_) => {
            let printable = bytes
                .iter()
                .filter(|&&b| (0x20..0x7f).contains(&b) || matches!(b, b'\n' | b'\r' | b'\t'))
                .count();
            if printable * 100 >= bytes.len() * 90 {
                Preview::Text(String::from_utf8_lossy(bytes).into_owned())
            } else {
                hex()
            }
        }
    }
}

fn hex_dump(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() / 16 * 78 + 78);
    for (line, chunk) in bytes.chunks(16).enumerate() {
        out.push_str(&format!("{:08x}  ", line * 16));
        for i in 0..16 {
            if i == 8 {
                out.push(' ');
            }
            match chunk.get(i) {
                Some(b) => out.push_str(&format!("{b:02x}")),
                None => out.push_str("  "),
            }
            if i < 15 {
                out.push(' ');
            }
        }
        out.push_str("  |");
        out.extend(
            chunk
                .iter()
                .map(|&b| if (0x20..0x7f).contains(&b) { b as char } else { '.' }),
        );
        out.push_str("|\n");
    }
    out
}

fn truncation_note(shown: u64, total: u64) -> String {
    format!(
        "Showing the first {} of {}.",
        logic::format_bytes(shown),
        logic::format_bytes(total)
    )
}

pub fn view_note(body: &Preview, len: usize, truncated: bool, total: u64) -> Option<String> {
    let mut notes = Vec::new();
    if matches!(body, Preview::Hex(_)) {
        notes.push(format!(
            "Binary file. Showing a hex dump of the first {}.",
            logic::format_bytes(len.min(HEX_LIMIT) as u64)
        ));
    }
    if truncated {
        notes.push(truncation_note(len as u64, total));
    }
    (!notes.is_empty()).then(|| notes.join(" "))
}

pub fn progress_text(done: usize, total: usize) -> String {
    let noun = if total == 1 { "chunk" } else { "chunks" };
    if done == 0 {
        format!("Downloading {total} {noun}\u{2026}")
    } else {
        format!("Downloading {done} of {total} {noun}\u{2026}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_input_is_empty() {
        assert_eq!(preview(b""), Preview::Empty);
    }

    #[test]
    fn utf8_is_text() {
        assert_eq!(
            preview("h\u{e9}llo\nw\u{f6}rld \u{20ac}".as_bytes()),
            Preview::Text("h\u{e9}llo\nw\u{f6}rld \u{20ac}".into())
        );
    }

    #[test]
    fn truncated_multibyte_tail_is_still_text() {
        let full = "ab\u{20ac}".as_bytes();
        assert_eq!(preview(&full[..full.len() - 1]), Preview::Text("ab".into()));
    }

    #[test]
    fn nul_bytes_are_binary() {
        assert!(matches!(preview(b"abc\0def"), Preview::Hex(_)));
    }

    #[test]
    fn invalid_but_mostly_printable_is_lossy_text() {
        let mut data = b"plain ascii text that is long enough to count ".repeat(4);
        data.push(0xff);
        match preview(&data) {
            Preview::Text(t) => assert!(t.starts_with("plain ascii")),
            other => panic!("expected text, got {other:?}"),
        }
    }

    #[test]
    fn mostly_high_bytes_are_binary() {
        let data: Vec<u8> = (0..200u32).map(|i| 0x80 + (i % 100) as u8).collect();
        assert!(matches!(preview(&data), Preview::Hex(_)));
    }

    #[test]
    fn binary_preview_is_capped_at_64_kib() {
        let data = vec![0u8; HEX_LIMIT + 5000];
        let Preview::Hex(h) = preview(&data) else {
            panic!("expected hex")
        };
        assert_eq!(h.lines().count(), HEX_LIMIT / 16);
    }

    #[test]
    fn hex_dump_formats_offset_hex_and_ascii() {
        let dump = hex_dump(b"Hello, nydus!\x00\x01\xff and more");
        let lines: Vec<&str> = dump.lines().collect();
        assert_eq!(lines.len(), 2);
        assert_eq!(
            lines[0],
            "00000000  48 65 6c 6c 6f 2c 20 6e  79 64 75 73 21 00 01 ff  |Hello, nydus!...|"
        );
        assert_eq!(
            lines[1],
            "00000010  20 61 6e 64 20 6d 6f 72  65                       | and more|"
        );
    }

    #[test]
    fn truncation_note_names_sizes() {
        assert_eq!(
            truncation_note(1 << 20, 3 << 20),
            "Showing the first 1.0 MiB of 3.0 MiB."
        );
    }

    #[test]
    fn view_note_combines_binary_and_truncation() {
        let text = Preview::Text("x".into());
        assert_eq!(view_note(&text, 10, false, 10), None);
        assert_eq!(
            view_note(&text, 1 << 20, true, 3 << 20).unwrap(),
            "Showing the first 1.0 MiB of 3.0 MiB."
        );
        let note = view_note(&Preview::Hex(String::new()), 1 << 20, true, 3 << 20).unwrap();
        assert!(note.starts_with("Binary file. Showing a hex dump of the first 64.0 KiB."));
        assert!(note.ends_with("Showing the first 1.0 MiB of 3.0 MiB."));
    }

    #[test]
    fn progress_text_reads_naturally() {
        assert_eq!(progress_text(3, 28), "Downloading 3 of 28 chunks\u{2026}");
        assert_eq!(progress_text(0, 28), "Downloading 28 chunks\u{2026}");
        assert_eq!(progress_text(0, 1), "Downloading 1 chunk\u{2026}");
    }
}
