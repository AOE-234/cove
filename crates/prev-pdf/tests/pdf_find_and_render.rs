#![allow(clippy::disallowed_methods, reason = "Only disposable test files")]
mod common;
#[path = "common/harness.rs"]
mod harness;
#[path = "../../test_rng.rs"]
mod random;

#[path = "pdf_find_and_render/find_visible_text.rs"]
mod find_visible_text;
#[path = "pdf_find_and_render/forms_and_clips.rs"]
mod forms_and_clips;
#[path = "pdf_find_and_render/large_file.rs"]
mod large_file;
#[path = "pdf_find_and_render/many_threads.rs"]
mod many_threads;
#[path = "pdf_find_and_render/mupdf_engine.rs"]
mod mupdf_engine;
#[path = "pdf_find_and_render/page_features.rs"]
mod page_features;
#[path = "pdf_find_and_render/page_tree.rs"]
mod page_tree;
#[path = "pdf_find_and_render/patterns.rs"]
mod patterns;
#[path = "pdf_find_and_render/render_regression.rs"]
mod render_regression;
#[path = "pdf_find_and_render/shape_edges.rs"]
mod shape_edges;
#[path = "pdf_find_and_render/store_race.rs"]
mod store_race;
#[path = "pdf_find_and_render/tiles.rs"]
mod tiles;
