use std::ffi::{c_char, CStr, CString};
use std::fmt;
use std::ptr::NonNull;
use std::slice;

use mupdf_sys::*;

use crate::pdf::PdfDocument;
use crate::{context, Buffer, Error};

#[derive(Debug)]
pub struct PdfObject {
    pub(crate) inner: *mut pdf_obj,
}

impl PdfObject {
    pub(crate) unsafe fn from_raw(ptr: *mut pdf_obj) -> Self {
        Self { inner: ptr }
    }

    pub(crate) unsafe fn from_raw_keep_ref(ptr: *mut pdf_obj) -> Self {
        unsafe {
            pdf_keep_obj(context(), ptr);
            Self { inner: ptr }
        }
    }

    pub fn try_clone(&self) -> Result<Self, Error> {
        unsafe { ffi_try!(mupdf_pdf_clone_obj(context(), self.inner)) }.map(|inner| Self { inner })
    }

    pub(crate) fn new_null() -> PdfObject {
        unsafe {
            let inner = mupdf_pdf_new_null();
            PdfObject::from_raw(inner)
        }
    }

    pub(crate) fn new_bool(b: bool) -> PdfObject {
        unsafe {
            let inner = mupdf_pdf_new_bool(b);
            PdfObject::from_raw(inner)
        }
    }

    pub fn new_int(i: i32) -> Result<PdfObject, Error> {
        unsafe { ffi_try!(mupdf_pdf_new_int(context(), i)) }
            .map(|inner| unsafe { PdfObject::from_raw(inner) })
    }

    pub fn new_real(f: f32) -> Result<PdfObject, Error> {
        unsafe { ffi_try!(mupdf_pdf_new_real(context(), f)) }
            .map(|inner| unsafe { PdfObject::from_raw(inner) })
    }

    pub fn new_string(s: &str) -> Result<PdfObject, Error> {
        let c_str = CString::new(s)?;
        unsafe { ffi_try!(mupdf_pdf_new_string(context(), c_str.as_ptr())) }
            .map(|inner| unsafe { PdfObject::from_raw(inner) })
    }

    pub fn new_name(name: &str) -> Result<PdfObject, Error> {
        let c_name = CString::new(name)?;
        unsafe { ffi_try!(mupdf_pdf_new_name(context(), c_name.as_ptr())) }
            .map(|inner| unsafe { PdfObject::from_raw(inner) })
    }

    pub fn is_indirect(&self) -> Result<bool, Error> {
        unsafe { ffi_try!(mupdf_pdf_is_indirect(context(), self.inner)) }
    }

    pub fn is_null(&self) -> Result<bool, Error> {
        unsafe { ffi_try!(mupdf_pdf_is_null(context(), self.inner)) }
    }

    pub fn is_bool(&self) -> Result<bool, Error> {
        unsafe { ffi_try!(mupdf_pdf_is_bool(context(), self.inner)) }
    }

    pub fn is_int(&self) -> Result<bool, Error> {
        unsafe { ffi_try!(mupdf_pdf_is_int(context(), self.inner)) }
    }

    pub fn is_real(&self) -> Result<bool, Error> {
        unsafe { ffi_try!(mupdf_pdf_is_real(context(), self.inner)) }
    }

    pub fn is_string(&self) -> Result<bool, Error> {
        unsafe { ffi_try!(mupdf_pdf_is_string(context(), self.inner)) }
    }

    pub fn is_name(&self) -> Result<bool, Error> {
        unsafe { ffi_try!(mupdf_pdf_is_name(context(), self.inner)) }
    }

    pub fn is_array(&self) -> Result<bool, Error> {
        unsafe { ffi_try!(mupdf_pdf_is_array(context(), self.inner)) }
    }

    pub fn is_dict(&self) -> Result<bool, Error> {
        unsafe { ffi_try!(mupdf_pdf_is_dict(context(), self.inner)) }
    }

    pub fn is_stream(&self) -> Result<bool, Error> {
        unsafe { ffi_try!(mupdf_pdf_is_stream(context(), self.inner)) }
    }

    pub fn as_bool(&self) -> Result<bool, Error> {
        unsafe { ffi_try!(mupdf_pdf_to_bool(context(), self.inner)) }
    }

    pub fn as_int(&self) -> Result<i32, Error> {
        unsafe { ffi_try!(mupdf_pdf_to_int(context(), self.inner)) }
    }

    pub fn as_float(&self) -> Result<f32, Error> {
        unsafe { ffi_try!(mupdf_pdf_to_float(context(), self.inner)) }
    }

    pub fn as_indirect(&self) -> Result<i32, Error> {
        unsafe { ffi_try!(mupdf_pdf_to_indirect(context(), self.inner)) }
    }

    pub fn as_name(&self) -> Result<Vec<u8>, Error> {
        let name_ptr = unsafe { ffi_try!(mupdf_pdf_to_name(context(), self.inner)) }?;
        if name_ptr.is_null() {
            return Err(Error::UnexpectedNullPtr);
        }
        Ok(unsafe { CStr::from_ptr(name_ptr) }.to_bytes().to_vec())
    }

    pub fn as_string(&self) -> Result<String, Error> {
        let str_ptr = unsafe { ffi_try!(mupdf_pdf_to_string(context(), self.inner)) }?;
        // SAFETY: null, or a text MuPDF keeps with this object.
        unsafe { readable_text(str_ptr) }.ok_or(Error::UnexpectedNullPtr)
    }

    pub fn as_bytes(&self) -> Result<Vec<u8>, Error> {
        let mut len = 0;
        let ptr = unsafe { ffi_try!(mupdf_pdf_to_bytes(context(), self.inner, &mut len)) }?;
        if ptr.is_null() {
            return Err(Error::UnexpectedNullPtr);
        }
        Ok(unsafe { slice::from_raw_parts(ptr, len) }.to_vec())
    }

    pub fn resolve(&self) -> Result<Option<Self>, Error> {
        let inner = unsafe { ffi_try!(mupdf_pdf_resolve_indirect(context(), self.inner)) }?;
        if inner.is_null() {
            return Ok(None);
        }
        Ok(Some(Self { inner }))
    }

    pub fn read_stream(&self) -> Result<Vec<u8>, Error> {
        let inner = unsafe { ffi_try!(mupdf_pdf_read_stream(context(), self.inner)) }?;
        Ok(unsafe { Buffer::from_raw(inner) }.as_bytes().to_vec())
    }

    /// As [`Self::read_stream`], but data that breaks off is an error.
    pub fn read_sound_stream(&self) -> Result<Vec<u8>, Error> {
        let inner = unsafe { ffi_try!(mupdf_pdf_read_sound_stream(context(), self.inner)) }?;
        Ok(unsafe { Buffer::from_raw(inner) }.as_bytes().to_vec())
    }

    pub fn read_raw_stream(&self) -> Result<Vec<u8>, Error> {
        let inner = unsafe { ffi_try!(mupdf_pdf_read_raw_stream(context(), self.inner)) }?;
        Ok(unsafe { Buffer::from_raw(inner) }.as_bytes().to_vec())
    }

    pub fn write_object(&mut self, obj: &PdfObject) -> Result<(), Error> {
        unsafe { ffi_try!(mupdf_pdf_write_object(context(), self.inner, obj.inner)) }
    }

    pub fn write_stream_buffer(&mut self, buf: &Buffer) -> Result<(), Error> {
        self.write_stream(buf, false)
    }

    /// `buf` is as the stream's filter left it, compressed for example.
    pub fn write_raw_stream_buffer(&mut self, buf: &Buffer) -> Result<(), Error> {
        self.write_stream(buf, true)
    }

    fn write_stream(&mut self, buf: &Buffer, raw: bool) -> Result<(), Error> {
        unsafe {
            ffi_try!(mupdf_pdf_write_stream_buffer(
                context(),
                self.inner,
                buf.inner,
                raw.into()
            ))
        }
    }

    pub fn get_array(&self, index: i32) -> Result<Option<Self>, Error> {
        let inner = unsafe { ffi_try!(mupdf_pdf_array_get(context(), self.inner, index)) }?;
        if inner.is_null() {
            return Ok(None);
        }
        Ok(Some(Self { inner }))
    }

    pub fn dict_len(&self) -> Result<usize, Error> {
        unsafe { ffi_try!(mupdf_pdf_dict_len(context(), self.inner)) }.map(|size| size as usize)
    }

    pub fn get_dict_val(&self, idx: i32) -> Result<Option<Self>, Error> {
        let inner = unsafe { ffi_try!(mupdf_pdf_dict_get_val(context(), self.inner, idx)) }?;
        if inner.is_null() {
            return Ok(None);
        }
        Ok(Some(Self { inner }))
    }
    pub fn get_dict_key(&self, idx: i32) -> Result<Option<Self>, Error> {
        let inner = unsafe { ffi_try!(mupdf_pdf_dict_get_key(context(), self.inner, idx)) }?;
        if inner.is_null() {
            return Ok(None);
        }
        Ok(Some(Self { inner }))
    }

    pub fn get_dict(&self, key: impl Into<Vec<u8>>) -> Result<Option<Self>, Error> {
        let key = CString::new(key)?;
        let inner = unsafe { ffi_try!(mupdf_pdf_dict_get(context(), self.inner, key.as_ptr())) }?;
        if inner.is_null() {
            return Ok(None);
        }
        Ok(Some(Self { inner }))
    }

    /// The entry of this page or, failing that, of the page tree above it.
    pub fn get_dict_inheritable(&self, key: impl Into<Vec<u8>>) -> Result<Option<Self>, Error> {
        let key = CString::new(key)?;
        let inner = unsafe {
            ffi_try!(mupdf_pdf_dict_get_inheritable(
                context(),
                self.inner,
                key.as_ptr()
            ))
        }?;
        if inner.is_null() {
            return Ok(None);
        }
        Ok(Some(Self { inner }))
    }

    #[allow(clippy::len_without_is_empty)]
    pub fn len(&self) -> Result<usize, Error> {
        unsafe { ffi_try!(mupdf_pdf_array_len(context(), self.inner)) }.map(|size| size as usize)
    }

    /// Creates a shallow copy of this array, resolving any indirect reference.
    ///
    /// Wraps `pdf_copy_array`: resolves `self` if indirect, then copies each
    /// element into a new direct array. Returns an error if `self` is not an
    /// array.
    pub fn copy_array(&self) -> Result<Self, Error> {
        unsafe { ffi_try!(mupdf_pdf_copy_array(context(), self.inner)) }
            .map(|inner| unsafe { Self::from_raw(inner) })
    }

    /// Creates a shallow copy of this dictionary, resolving any indirect reference.
    ///
    /// Wraps `pdf_copy_dict`: resolves `self` if indirect, then copies each
    /// entry into a new direct dictionary. Returns an error if `self` is not a
    /// dictionary.
    pub fn copy_dict(&self) -> Result<Self, Error> {
        unsafe { ffi_try!(mupdf_pdf_copy_dict(context(), self.inner)) }
            .map(|inner| unsafe { Self::from_raw(inner) })
    }

    pub fn array_put(&mut self, index: i32, value: Self) -> Result<(), Error> {
        unsafe {
            ffi_try!(mupdf_pdf_array_put(
                context(),
                self.inner,
                index,
                value.inner
            ))
        }
    }

    pub fn array_push(&mut self, value: Self) -> Result<(), Error> {
        unsafe { ffi_try!(mupdf_pdf_array_push(context(), self.inner, value.inner)) }
    }

    pub fn array_delete(&mut self, index: i32) -> Result<(), Error> {
        unsafe { ffi_try!(mupdf_pdf_array_delete(context(), self.inner, index)) }
    }

    pub fn dict_put(&mut self, key: impl Into<Vec<u8>>, value: Self) -> Result<(), Error> {
        let key = CString::new(key)?;
        unsafe {
            ffi_try!(mupdf_pdf_dict_put(
                context(),
                self.inner,
                key.as_ptr(),
                value.inner
            ))
        }
    }

    pub fn dict_delete(&mut self, key: impl Into<Vec<u8>>) -> Result<(), Error> {
        let key = CString::new(key)?;
        unsafe { ffi_try!(mupdf_pdf_dict_delete(context(), self.inner, key.as_ptr())) }
    }

    /// The elements, each its own reference. An error if this is not an array.
    pub fn array_iter(&self) -> Result<impl Iterator<Item = Result<Self, Error>> + '_, Error> {
        if !self.is_array()? {
            return Err(Error::InvalidArgument(
                "PdfObject is not an array".to_string(),
            ));
        }
        let len = i32::try_from(self.len()?)?;
        Ok((0..len).map(|index| self.get_array(index)?.ok_or(Error::UnexpectedNullPtr)))
    }

    /// The document this array, dictionary or reference is part of.
    pub fn document(&self) -> Option<PdfDocument> {
        // SAFETY: neither function throws, and the second adds the reference
        // that the document takes over.
        unsafe {
            let doc = NonNull::new(pdf_get_bound_document(context(), self.inner))?;
            Some(PdfDocument::from_raw(pdf_keep_document(
                context(),
                doc.as_ptr(),
            )))
        }
    }
}

impl Drop for PdfObject {
    fn drop(&mut self) {
        unsafe { pdf_drop_obj(context(), self.inner) };
    }
}

/// The words of a text, as far as they can be read: half of a letter pair is
/// shown as a stand-in, and a zero character, which MuPDF writes as `C0 80`,
/// is left out. One such letter must not hide the others.
///
/// # Safety
///
/// `text` is null or a C string.
pub(super) unsafe fn readable_text(text: *const c_char) -> Option<String> {
    if text.is_null() {
        return None;
    }
    // SAFETY: Upheld by the caller.
    let mut rest = unsafe { CStr::from_ptr(text) }.to_bytes();
    let mut words = Vec::with_capacity(rest.len());
    while let Some(zero) = rest.windows(2).position(|pair| pair == [0xC0, 0x80]) {
        words.extend_from_slice(&rest[..zero]);
        rest = &rest[zero + 2..];
    }
    words.extend_from_slice(rest);
    Some(String::from_utf8_lossy(&words).into_owned())
}

/// As it would be written in a PDF.
impl fmt::Display for PdfObject {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        let ptr = unsafe { ffi_try!(mupdf_pdf_obj_to_string(context(), self.inner)) }
            .map_err(|_| fmt::Error)?;
        // SAFETY: a C string that is ours to free.
        unsafe {
            let written = f.write_str(&CStr::from_ptr(ptr).to_string_lossy());
            fz_free(context(), ptr.cast());
            written
        }
    }
}
