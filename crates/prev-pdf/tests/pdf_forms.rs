#![allow(clippy::disallowed_methods, reason = "Only disposable test files")]
mod common;
#[path = "common/harness.rs"]
mod harness;

#[path = "pdf_forms/form_fields.rs"]
mod form_fields;
#[path = "pdf_forms/form_fields_cleanup.rs"]
mod form_fields_cleanup;
#[path = "pdf_forms/form_list_null.rs"]
mod form_list_null;
