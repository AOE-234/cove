//! Count the RGBA storage behind the renderer's image bindings, including
//! empty atlas space. Clones of a binding keep one reservation alive. The
//! reader combines this number across all renderers with its CPU caches.

use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

static GPU: AtomicUsize = AtomicUsize::new(0);

pub fn texture_bytes() -> usize {
    GPU.load(Relaxed)
}

#[derive(Debug)]
pub struct Texture(usize);

impl Texture {
    pub fn new(width: u32, height: u32, layers: u32) -> Self {
        let bytes = width as usize * height as usize * layers as usize * 4;
        GPU.fetch_add(bytes, Relaxed);
        Self(bytes)
    }
}

impl Drop for Texture {
    fn drop(&mut self) {
        GPU.fetch_sub(self.0, Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    #[test]
    fn charge_a_texture_once_until_its_last_binding_is_gone() {
        let before = texture_bytes();
        let texture = Arc::new(Texture::new(3, 4, 2));
        let clone = Arc::clone(&texture);
        drop(texture);
        assert_eq!(texture_bytes(), before + 96);
        drop(clone);
        assert_eq!(texture_bytes(), before);
    }
}
