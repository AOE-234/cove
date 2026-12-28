#![allow(clippy::disallowed_methods, reason = "Only disposable test files")]
mod common;
#[path = "common/harness.rs"]
mod harness;
#[path = "../../test_rng.rs"]
mod random;

#[path = "pdf_editing/annotations.rs"]
mod annotations;
#[path = "pdf_editing/beside_redactions.rs"]
mod beside_redactions;
#[path = "pdf_editing/broken_links.rs"]
mod broken_links;
#[path = "pdf_editing/clean_copy.rs"]
mod clean_copy;
#[path = "pdf_editing/covered_answers.rs"]
mod covered_answers;
#[path = "pdf_editing/covered_marks.rs"]
mod covered_marks;
#[path = "pdf_editing/deleted_page.rs"]
mod deleted_page;
#[path = "pdf_editing/locked_copies.rs"]
mod locked_copies;
#[path = "pdf_editing/no_old_copies.rs"]
mod no_old_copies;
#[path = "pdf_editing/nobody_edited.rs"]
mod nobody_edited;
#[path = "pdf_editing/odd_files.rs"]
mod odd_files;
#[path = "pdf_editing/odd_marks.rs"]
mod odd_marks;
#[path = "pdf_editing/page_counts.rs"]
mod page_counts;
#[path = "pdf_editing/page_groups.rs"]
mod page_groups;
#[path = "pdf_editing/pages.rs"]
mod pages;
#[path = "pdf_editing/redaction_leftovers.rs"]
mod redaction_leftovers;
#[path = "pdf_editing/second_save.rs"]
mod second_save;
#[path = "pdf_editing/shared_ap.rs"]
mod shared_ap;
#[path = "pdf_editing/shared_lists.rs"]
mod shared_lists;
#[path = "pdf_editing/shrink.rs"]
mod shrink;
#[path = "pdf_editing/shuffled.rs"]
mod shuffled;
#[path = "pdf_editing/tag_trees.rs"]
mod tag_trees;
#[path = "pdf_editing/tagged_redaction.rs"]
mod tagged_redaction;
#[path = "pdf_editing/taken_out.rs"]
mod taken_out;
#[path = "pdf_editing/text_beside_redactions.rs"]
mod text_beside_redactions;
#[path = "pdf_editing/undo_carry.rs"]
mod undo_carry;
#[path = "pdf_editing/unread_pictures.rs"]
mod unread_pictures;
#[path = "pdf_editing/ways_out.rs"]
mod ways_out;
#[path = "pdf_editing/worker.rs"]
mod worker;
