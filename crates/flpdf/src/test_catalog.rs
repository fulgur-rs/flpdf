//! Test-only fixture helper for qpdf 12.4.3's open-time Catalog check.
//!
//! qpdf correspondence: none; a test-only fixture helper for qpdf 12.4.3 test migration.

/// Give a classic test PDF its own Catalog so its subject objects stay unread
/// at open.
///
/// qpdf 12.4.3 ends `Objects::parse` with `getRoot()` and a `/Pages` check
/// (`QPDF_objects.cc:280-283`), so a fixture whose `/Root` is the object
/// under test would now be read, and usually rejected, while opening. This
/// inserts a new object (numbered `/Size`) holding a Catalog with a direct
/// `/Pages` just before the last `xref` keyword, adds a one-row subsection
/// for it, points `/Root` at it, bumps `/Size`, and fixes `startxref`. The
/// old root stays reachable as the Catalog's `/Probe`.
pub(crate) fn with_separate_catalog(bytes: &[u8]) -> Vec<u8> {
    fn rfind(haystack: &[u8], needle: &[u8]) -> Option<usize> {
        haystack
            .windows(needle.len())
            .rposition(|window| window == needle)
    }
    fn find_from(haystack: &[u8], needle: &[u8], from: usize) -> Option<usize> {
        haystack[from..]
            .windows(needle.len())
            .position(|window| window == needle)
            .map(|position| position + from)
    }
    fn integer_after(bytes: &[u8], key: &[u8], from: usize) -> (usize, usize, i64) {
        let key_at = find_from(bytes, key, from).expect("fixture trailer key");
        let mut start = key_at + key.len();
        while bytes[start].is_ascii_whitespace() {
            start += 1;
        }
        let mut end = start;
        while bytes[end].is_ascii_digit() {
            end += 1;
        }
        let value = std::str::from_utf8(&bytes[start..end])
            .unwrap()
            .parse()
            .unwrap();
        (start, end, value)
    }

    let xref_at = rfind(bytes, b"\nxref").expect("classic fixture") + 1;
    let trailer_at = find_from(bytes, b"trailer", xref_at).expect("fixture trailer");
    let (size_start, size_end, size) = integer_after(bytes, b"/Size", trailer_at);
    let root_at = find_from(bytes, b"/Root", trailer_at).expect("fixture /Root");
    let root_end = find_from(bytes, b" R", root_at).expect("fixture /Root reference") + 2;
    let old_root = String::from_utf8(bytes[root_at + 5..root_end].to_vec()).unwrap();
    let startxref_at = find_from(bytes, b"startxref", trailer_at).expect("fixture startxref");
    let (sx_start, sx_end, old_startxref) = integer_after(bytes, b"startxref", startxref_at);

    let catalog = format!(
        "{size} 0 obj\n<< /Type /Catalog /Pages << /Type /Pages /Kids [] /Count 0 >> /Probe{old_root} >>\nendobj\n"
    );
    let catalog_offset = xref_at;
    // Keep a deliberately wrong startxref wrong, relative to the bytes it
    // pointed at.
    let old_startxref = usize::try_from(old_startxref).unwrap();
    let new_startxref = if old_startxref >= xref_at {
        old_startxref + catalog.len()
    } else {
        old_startxref
    };
    let mut out = Vec::with_capacity(bytes.len() + catalog.len() + 64);
    out.extend_from_slice(&bytes[..xref_at]);
    out.extend_from_slice(catalog.as_bytes());
    out.extend_from_slice(&bytes[xref_at..trailer_at]);
    out.extend_from_slice(format!("{size} 1\n{catalog_offset:010} 00000 n \n").as_bytes());
    out.extend_from_slice(&bytes[trailer_at..size_start]);
    out.extend_from_slice((size + 1).to_string().as_bytes());
    out.extend_from_slice(&bytes[size_end..root_at]);
    out.extend_from_slice(format!("/Root {size} 0 R").as_bytes());
    out.extend_from_slice(&bytes[root_end..sx_start]);
    out.extend_from_slice(new_startxref.to_string().as_bytes());
    out.extend_from_slice(&bytes[sx_end..]);
    out
}

#[cfg(test)]
mod tests {
    use super::with_separate_catalog;

    #[test]
    fn a_startxref_before_the_xref_keyword_stays_where_it_pointed() {
        let bytes = b"%PDF-1.4\n1 0 obj\n<< >>\nendobj\nxref\n0 2\n0000000000 65535 f \n0000000009 00000 n \ntrailer\n<< /Size 2 /Root 1 0 R >>\nstartxref\n5\n%%EOF\n";
        let out = with_separate_catalog(bytes);
        let text = String::from_utf8(out).unwrap();
        assert!(text.contains("2 0 obj\n<< /Type /Catalog"));
        assert!(text.contains("/Root 2 0 R"));
        assert!(text.contains("/Size 3"));
        assert!(text.ends_with("startxref\n5\n%%EOF\n"));
    }
}
