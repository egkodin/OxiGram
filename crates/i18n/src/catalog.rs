//! File format shared by the runtime lookup and the build-time key generator.

pub(crate) const TEXT: &str = include_str!("../data/english.txt");
type Row = [u8; 12];

pub(crate) const ENTRIES: &[Row] = {
    let (rows, rest) = include_bytes!("../data/english.idx").as_chunks();
    assert!(rest.is_empty());
    rows
};

/// Each row stores the UTF-8 byte offsets of the name, singular and other.
pub(crate) fn offset(row: &Row, column: usize) -> usize {
    let (words, _) = row.as_chunks();
    u32::from_le_bytes(words[column]) as usize
}

pub(crate) fn name(row: &Row) -> &'static str {
    &TEXT[offset(row, 0)..offset(row, 1) - 1]
}
