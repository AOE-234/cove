use std::{io, ptr, slice};

use mupdf_sys::*;

use crate::{context, Error};

/// Bytes in memory of MuPDF's.
#[derive(Debug)]
pub struct Buffer {
    pub(crate) inner: *mut fz_buffer,
}

impl Buffer {
    pub(crate) unsafe fn from_raw(ptr: *mut fz_buffer) -> Self {
        Self { inner: ptr }
    }

    pub fn from_bytes(bytes: &[u8]) -> Result<Self, Error> {
        let mut buf = Self::with_capacity(bytes.len())?;
        buf.append(bytes)?;
        Ok(buf)
    }

    pub(crate) fn from_static(bytes: &'static [u8]) -> Result<Self, Error> {
        // SAFETY: the bytes outlive the buffer, and MuPDF copies them before a change.
        unsafe {
            ffi_try!(mupdf_new_buffer_from_static(
                context(),
                bytes.as_ptr(),
                bytes.len()
            ))
        }
        .map(|inner| Self { inner })
    }

    pub(crate) fn with_capacity(cap: usize) -> Result<Self, Error> {
        unsafe { ffi_try!(mupdf_new_buffer(context(), cap)) }.map(|inner| Self { inner })
    }

    pub(crate) fn as_bytes(&self) -> &[u8] {
        let mut data = ptr::null_mut();
        // SAFETY: the buffer owns its storage, and changes it only through `&mut self`.
        unsafe {
            let len = fz_buffer_storage(context(), self.inner, &mut data);
            if data.is_null() {
                &[]
            } else {
                slice::from_raw_parts(data, len)
            }
        }
    }

    fn append(&mut self, bytes: &[u8]) -> Result<(), Error> {
        unsafe {
            ffi_try!(mupdf_buffer_write_bytes(
                context(),
                self.inner,
                bytes.as_ptr(),
                bytes.len()
            ))
        }
    }
}

impl io::Write for Buffer {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.append(bytes).map_err(io::Error::other)?;
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Drop for Buffer {
    fn drop(&mut self) {
        unsafe { fz_drop_buffer(context(), self.inner) };
    }
}
