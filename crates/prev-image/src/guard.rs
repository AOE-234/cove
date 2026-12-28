//! Checks for files made to stop Cove: what a reader or a drawing cannot
//! finish ends as an ordinary error, and unsaved work elsewhere stays.

use std::cell::Cell;
use std::collections::HashSet;
use std::panic::{AssertUnwindSafe, catch_unwind};

use crate::decode::DecodeError;

thread_local! {
    static CAUGHT_HERE: Cell<bool> = const { Cell::new(false) };
}

/// Whether a panic on this thread now is caught here, and stops nothing.
pub fn catches() -> bool {
    CAUGHT_HERE.get()
}

/// The packages that read pictures and drawings can panic on damaged ones.
pub(crate) fn caught<T>(work: impl FnOnce() -> Result<T, DecodeError>) -> Result<T, DecodeError> {
    let outer = CAUGHT_HERE.replace(true);
    let answer = catch_unwind(AssertUnwindSafe(work));
    CAUGHT_HERE.set(outer);
    answer.unwrap_or_else(|_| Err(DecodeError::Invalid("Cove stopped reading it".into())))
}

/// How many bindings of names to addresses the XML reader could have to
/// copy: every element that declares one gets all those around it as well.
/// Programs that repeat the same name on each element stay cheap.
fn bindings(xml: &str) -> u64 {
    let mut names = HashSet::new();
    let mut declared = 0;
    for rest in xml.split("xmlns").skip(1) {
        declared += 1;
        let end = rest.find(|c: char| c == '=' || c.is_whitespace());
        names.insert(&rest[..end.unwrap_or(0)]);
    }
    declared * names.len() as u64
}

pub(crate) fn few_bindings(xml: &str) -> Result<(), roxmltree::Error> {
    const MOST: u64 = 10_000_000;
    let few = bindings(xml) <= MOST;
    few.then_some(())
        .ok_or(roxmltree::Error::NamespacesLimitReached)
}

/// The XML of a photo's notes.
pub(crate) fn notes(xml: &str) -> Result<roxmltree::Document<'_>, roxmltree::Error> {
    few_bindings(xml)?;
    roxmltree::Document::parse(xml)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reader_that_panics_gives_an_error() {
        assert!(!catches());
        let answer = caught(|| -> Result<(), _> {
            assert!(catches());
            panic!("on purpose, in a test")
        });
        assert!(matches!(answer, Err(DecodeError::Invalid(_))));
        assert!(!catches());
        assert_eq!(caught(|| Ok(7)), Ok(7));
    }
}
