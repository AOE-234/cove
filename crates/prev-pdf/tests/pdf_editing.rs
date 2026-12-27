#![allow(clippy::disallowed_methods, reason = "Only disposable test files")]
mod common;
#[path = "common/harness.rs"]
mod harness;

#[path = "pdf_editing/annotations.rs"]
mod annotations;
#[path = "pdf_editing/clean_copy.rs"]
mod clean_copy;
#[path = "pdf_editing/no_old_copies.rs"]
mod no_old_copies;
#[path = "pdf_editing/pages.rs"]
mod pages;
#[path = "pdf_editing/second_save.rs"]
mod second_save;
#[path = "pdf_editing/shared_ap.rs"]
mod shared_ap;
#[path = "pdf_editing/shrink.rs"]
mod shrink;
#[path = "pdf_editing/tagged_redaction.rs"]
mod tagged_redaction;
#[path = "pdf_editing/undo_carry.rs"]
mod undo_carry;
#[path = "pdf_editing/worker.rs"]
mod worker;
