//! Built-in English fallback, indexed without loading or parsing a language pack.

use crate::PluralForm;
use crate::catalog::{ENTRIES, TEXT, name, offset};

include!(concat!(env!("OUT_DIR"), "/keys.rs"));

pub(crate) fn value(index: usize, form: PluralForm) -> &'static str {
    let row = &ENTRIES[index];
    let one = offset(row, 1);
    let other = offset(row, 2);
    let end = ENTRIES
        .get(index + 1)
        .map_or(TEXT.len(), |row| offset(row, 0));
    if form == PluralForm::One && one != other {
        &TEXT[one..other - 1]
    } else {
        &TEXT[other..end - 1]
    }
}

pub(crate) fn find(target: &str) -> Option<usize> {
    ENTRIES.binary_search_by(|row| name(row).cmp(target)).ok()
}
