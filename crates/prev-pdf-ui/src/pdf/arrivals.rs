//! What a person has begun that is not an edit yet, such as a picture still
//! being read. Each thing on its way carries an [`Arrival`]. It counts until
//! its last copy is gone, so an answer that is refused or lost ends it too.
use std::sync::Arc;

#[derive(Debug, Default)]
pub struct Arrivals(Arc<()>);

#[derive(Debug, Clone)]
pub struct Arrival(#[expect(dead_code, reason = "held only to be counted")] Arc<()>);

impl Arrivals {
    pub fn begin(&self) -> Arrival {
        Arrival(Arc::clone(&self.0))
    }

    pub fn any(&self) -> bool {
        Arc::strong_count(&self.0) > 1
    }
}
