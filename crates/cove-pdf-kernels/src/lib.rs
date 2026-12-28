//! General kernels for the PDF workloads (ISO 32000) that cost a scan-converting renderer the most.
//!
//! Every entry point follows one contract: it checks its mathematical preconditions first and returns
//! `None` when any of them fails, so the caller keeps its ordinary drawing path. Nothing here looks at file
//! names, sizes or constants to decide what a page "is"; the fast paths follow from the operators alone.

pub mod adaptive_xobject;
pub mod blend;
pub mod content;
pub mod geom;
pub mod image;
pub mod par;
pub mod ps4;
pub mod recorder;
pub mod shading;
#[doc(hidden)]
pub mod test_rng;
pub mod tree;
pub mod vector;
