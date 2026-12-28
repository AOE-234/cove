use std::ffi::{c_char, c_int, CStr, CString};
use std::io::{self, Read, Write};
use std::ptr;

use bitflags::bitflags;

use mupdf_sys::*;

use crate::link::{LinkDestination, Outline};
use crate::pdf::{PdfGraftMap, PdfObject, PdfPage};
use crate::{context, from_enum, Buffer, Error, Image, Page};

bitflags! {
    pub struct Permission: u32 {
        const PRINT = PDF_PERM_PRINT as _;
        const MODIFY = PDF_PERM_MODIFY as _;
        const COPY = PDF_PERM_COPY as _;
        const ANNOTATE = PDF_PERM_ANNOTATE as _;
        const FORM = PDF_PERM_FORM as _;
        const ACCESSIBILITY = PDF_PERM_ACCESSIBILITY as _;
        const ASSEMBLE = PDF_PERM_ASSEMBLE as _;
        const PRINT_HQ = PDF_PERM_PRINT_HQ as _;
    }
}

from_enum! { c_int => c_int,
    #[derive(Debug, Copy, Clone, PartialEq, Default)]
    pub enum Encryption {
        Aes128 = PDF_ENCRYPT_AES_128,
        Aes256 = PDF_ENCRYPT_AES_256,
        Rc4_40 = PDF_ENCRYPT_RC4_40,
        Rc4_128 = PDF_ENCRYPT_RC4_128,
        Keep = PDF_ENCRYPT_KEEP,
        #[default]
        None = PDF_ENCRYPT_NONE,
        Unknown = PDF_ENCRYPT_UNKNOWN,
    }
}

#[derive(Clone, Copy)]
pub struct PdfWriteOptions {
    inner: pdf_write_options,
}

impl Default for PdfWriteOptions {
    fn default() -> Self {
        unsafe {
            Self {
                inner: pdf_default_write_options,
            }
        }
    }
}

impl PdfWriteOptions {
    pub fn set_incremental(&mut self, value: bool) -> &mut Self {
        self.inner.do_incremental = value.into();
        self
    }

    pub fn set_compress(&mut self, value: bool) -> &mut Self {
        self.inner.do_compress = value.into();
        self
    }

    pub fn set_compress_images(&mut self, value: bool) -> &mut Self {
        self.inner.do_compress_images = value.into();
        self
    }

    pub fn set_compress_fonts(&mut self, value: bool) -> &mut Self {
        self.inner.do_compress_fonts = value.into();
        self
    }

    pub fn set_decompress(&mut self, value: bool) -> &mut Self {
        self.inner.do_decompress = value.into();
        self
    }

    pub fn set_garbage_level(&mut self, value: i32) -> &mut Self {
        self.inner.do_garbage = value.clamp(0, 4);
        self
    }

    pub fn set_encryption(&mut self, value: Encryption) -> &mut Self {
        self.inner.do_encrypt = value.into();
        self
    }

    pub fn set_permissions(&mut self, value: Permission) -> &mut Self {
        self.inner.permissions = value.bits() as _;
        self
    }

    /// At most 127 bytes: a longer password panics.
    pub fn set_owner_password(&mut self, pwd: &str) -> &mut Self {
        set_password(&mut self.inner.opwd_utf8, pwd);
        self
    }

    /// At most 127 bytes: a longer password panics.
    pub fn set_user_password(&mut self, pwd: &str) -> &mut Self {
        set_password(&mut self.inner.upwd_utf8, pwd);
        self
    }
}

fn set_password(field: &mut [c_char; 128], pwd: &str) {
    assert!(pwd.len() < field.len());
    field.fill(0);
    for (to, from) in field.iter_mut().zip(pwd.bytes()) {
        *to = from as c_char;
    }
}

/// What a PDF says about itself.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum MetadataName {
    Format,
    Encryption,
    Author,
    Title,
    Producer,
    Creator,
    CreationDate,
    ModDate,
    Subject,
    Keywords,
}

impl MetadataName {
    fn key(self) -> &'static CStr {
        match self {
            Self::Format => c"format",
            Self::Encryption => c"encryption",
            Self::Author => c"info:Author",
            Self::Title => c"info:Title",
            Self::Producer => c"info:Producer",
            Self::Creator => c"info:Creator",
            Self::CreationDate => c"info:CreationDate",
            Self::ModDate => c"info:ModDate",
            Self::Subject => c"info:Subject",
            Self::Keywords => c"info:Keywords",
        }
    }
}

#[derive(Debug)]
pub struct PdfDocument {
    pub(crate) inner: *mut pdf_document,
}

impl PdfDocument {
    pub(crate) unsafe fn from_raw(ptr: *mut pdf_document) -> Self {
        Self { inner: ptr }
    }

    /// The part of the document every kind of file has.
    fn base(&self) -> *mut fz_document {
        // SAFETY: the document is open as long as `self` is.
        unsafe { &raw mut (*self.inner).super_ }
    }

    /// A PDF without pages.
    pub fn new() -> Result<Self, Error> {
        unsafe { ffi_try!(mupdf_pdf_create_document(context())) }.map(|inner| Self { inner })
    }

    pub fn open(path: &str) -> Result<Self, Error> {
        Self::from_bytes(&std::fs::read(path)?)
    }

    pub fn from_bytes(bytes: &[u8]) -> Result<Self, Error> {
        Self::from_buffer(Buffer::from_bytes(bytes)?)
    }

    /// Uses `bytes` where they are, without a copy.
    pub fn from_static(bytes: &'static [u8]) -> Result<Self, Error> {
        Self::from_buffer(Buffer::from_static(bytes)?)
    }

    /// Read exactly one snapshot. Keep the buffer private so nobody can append
    /// to it and invalidate the stream's pointers while the PDF is open.
    pub fn from_reader(reader: impl Read, size: u64) -> Result<Self, Error> {
        let capacity = usize::try_from(size)?;
        let mut buf = Buffer::with_capacity(capacity)?;
        let mut source =
            io::BufReader::with_capacity(capacity.clamp(8192, 1024 * 1024), reader.take(size));
        if io::copy(&mut source, &mut buf)? != size {
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "PDF shortened while opening",
            )
            .into());
        }
        Self::from_buffer(buf)
    }

    fn from_buffer(buf: Buffer) -> Result<Self, Error> {
        unsafe { ffi_try!(mupdf_pdf_open_document_from_bytes(context(), buf.inner)) }
            .map(|inner| Self { inner })
    }

    pub fn needs_password(&self) -> Result<bool, Error> {
        unsafe { ffi_try!(mupdf_needs_password(context(), self.base())) }
    }

    pub fn authenticate(&mut self, password: &str) -> Result<bool, Error> {
        let password = CString::new(password)?;
        unsafe {
            ffi_try!(mupdf_authenticate_password(
                context(),
                self.base(),
                password.as_ptr()
            ))
        }
    }

    pub fn page_count(&self) -> Result<i32, Error> {
        unsafe { ffi_try!(mupdf_document_page_count(context(), self.base())) }
    }

    /// Whether the document lists a group of pages in two places, so that a
    /// page taken out of one place would go from the other too.
    pub fn lists_pages_twice(&self) -> Result<bool, Error> {
        // MuPDF finds this out while it counts.
        self.page_count()?;
        // SAFETY: the document lives as long as this reference to it.
        Ok(unsafe { (*self.inner).page_group_twice } != 0)
    }

    /// Empty when the document does not say.
    pub fn metadata(&self, name: MetadataName) -> Result<String, Error> {
        let info = unsafe {
            ffi_try!(mupdf_lookup_metadata(
                context(),
                self.base(),
                name.key().as_ptr()
            ))
        }?;
        if info.is_null() {
            return Ok(String::new());
        }
        // SAFETY: a C string that is ours to drop.
        unsafe {
            let text = CStr::from_ptr(info).to_string_lossy().into_owned();
            fz_free(context(), info.cast());
            Ok(text)
        }
    }

    pub fn outlines(&self) -> Result<Vec<Outline>, Error> {
        let outline = unsafe { ffi_try!(mupdf_load_outline(context(), self.base())) }?;
        // SAFETY: MuPDF's tree of bookmarks, or null, and ours to drop.
        unsafe {
            let outlines = self.outlines_from(outline, 0);
            fz_drop_outline(context(), outline);
            Ok(outlines)
        }
    }

    /// `first` and the bookmarks after it. One that says little or leads
    /// nowhere never costs the others.
    unsafe fn outlines_from(&self, first: *const fz_outline, depth: usize) -> Vec<Outline> {
        if depth >= 128 {
            return Vec::new();
        }
        // SAFETY: `first` starts a list that ends in null, or is null, as `down` is.
        let outlines = std::iter::successors(unsafe { first.as_ref() }, |outline| unsafe {
            outline.next.as_ref()
        });
        // SAFETY: MuPDF's strings are C strings, or null.
        let text = |text: *const c_char| (!text.is_null()).then(|| unsafe { CStr::from_ptr(text) });
        let owned = |text: &CStr| text.to_string_lossy().into_owned();
        outlines
            .map(|outline| Outline {
                title: text(outline.title).map(owned).unwrap_or_default(),
                uri: text(outline.uri).map(owned),
                dest: text(outline.uri).and_then(|uri| LinkDestination::from_uri(self.base(), uri)),
                down: unsafe { self.outlines_from(outline.down, depth + 1) },
            })
            .collect()
    }

    pub fn new_null(&self) -> PdfObject {
        PdfObject::new_null()
    }

    pub fn new_bool(&self, b: bool) -> PdfObject {
        PdfObject::new_bool(b)
    }

    pub fn new_int(&self, i: i32) -> Result<PdfObject, Error> {
        PdfObject::new_int(i)
    }

    pub fn new_real(&self, f: f32) -> Result<PdfObject, Error> {
        PdfObject::new_real(f)
    }

    pub fn new_string(&self, s: &str) -> Result<PdfObject, Error> {
        PdfObject::new_string(s)
    }

    pub fn new_name(&self, name: &str) -> Result<PdfObject, Error> {
        PdfObject::new_name(name)
    }

    pub fn new_indirect(&self, num: i32, gen: i32) -> Result<PdfObject, Error> {
        unsafe { ffi_try!(mupdf_pdf_new_indirect(context(), self.inner, num, gen)) }
            .map(|inner| unsafe { PdfObject::from_raw(inner) })
    }

    pub fn new_array(&self) -> Result<PdfObject, Error> {
        unsafe { ffi_try!(mupdf_pdf_new_array(context(), self.inner)) }
            .map(|inner| unsafe { PdfObject::from_raw(inner) })
    }

    pub fn new_dict(&self) -> Result<PdfObject, Error> {
        unsafe { ffi_try!(mupdf_pdf_new_dict(context(), self.inner)) }
            .map(|inner| unsafe { PdfObject::from_raw(inner) })
    }

    pub fn new_graft_map(&self) -> Result<PdfGraftMap, Error> {
        unsafe { ffi_try!(mupdf_pdf_new_graft_map(context(), self.inner)) }
            .map(|inner| unsafe { PdfGraftMap::from_raw(inner) })
    }

    pub fn new_object_from_str(&self, src: &str) -> Result<PdfObject, Error> {
        let c_src = CString::new(src)?;
        unsafe {
            ffi_try!(mupdf_pdf_obj_from_str(
                context(),
                self.inner,
                c_src.as_ptr()
            ))
        }
        .map(|inner| unsafe { PdfObject::from_raw(inner) })
    }

    pub fn add_object(&mut self, obj: &PdfObject) -> Result<PdfObject, Error> {
        unsafe { ffi_try!(mupdf_pdf_add_object(context(), self.inner, obj.inner)) }
            .map(|inner| unsafe { PdfObject::from_raw(inner) })
    }

    /// Adds a new indirect PDF stream object with the given buffer and optional dictionary.
    pub fn add_stream(
        &mut self,
        buf: &Buffer,
        obj: Option<&PdfObject>,
        compressed: bool,
    ) -> Result<PdfObject, Error> {
        let obj = obj.map_or(ptr::null_mut(), |obj| obj.inner);
        unsafe {
            ffi_try!(mupdf_pdf_add_stream(
                context(),
                self.inner,
                buf.inner,
                obj,
                compressed as c_int
            ))
        }
        .map(|inner| unsafe { PdfObject::from_raw(inner) })
    }

    pub fn create_object(&mut self) -> Result<PdfObject, Error> {
        unsafe { ffi_try!(mupdf_pdf_create_object(context(), self.inner)) }
            .map(|inner| unsafe { PdfObject::from_raw(inner) })
    }

    pub fn add_image(&mut self, obj: &Image) -> Result<PdfObject, Error> {
        unsafe { ffi_try!(mupdf_pdf_add_image(context(), self.inner, obj.inner)) }
            .map(|inner| unsafe { PdfObject::from_raw(inner) })
    }

    pub fn has_unsaved_changes(&self) -> bool {
        unsafe { pdf_has_unsaved_changes(context(), self.inner) != 0 }
    }

    pub fn can_be_saved_incrementally(&self) -> bool {
        unsafe { pdf_can_be_saved_incrementally(context(), self.inner) != 0 }
    }

    pub fn bake(&mut self, bake_annots: bool, bake_widgets: bool) -> Result<(), Error> {
        unsafe {
            ffi_try!(mupdf_pdf_bake_document(
                context(),
                self.inner,
                bake_annots,
                bake_widgets
            ))
        }
    }

    pub fn trailer(&self) -> Result<PdfObject, Error> {
        unsafe { ffi_try!(mupdf_pdf_trailer(context(), self.inner)) }
            .map(|inner| unsafe { PdfObject::from_raw(inner) })
    }

    pub fn catalog(&self) -> Result<PdfObject, Error> {
        unsafe { ffi_try!(mupdf_pdf_catalog(context(), self.inner)) }
            .map(|inner| unsafe { PdfObject::from_raw(inner) })
    }

    /// Reads the settings for which layers show again.
    pub fn reload_layers(&mut self) {
        unsafe { mupdf_pdf_reload_layers(context(), self.inner) }
    }

    pub fn permissions(&self) -> Permission {
        let bits = unsafe { pdf_document_permissions(context(), self.inner) };
        // PDF sets reserved high bits in /P. Keep the known permission
        // bits instead of promoting a restricted reader to full access.
        Permission::from_bits_truncate(bits as u32)
    }

    pub fn write_to_with_options<W: Write>(
        &self,
        w: &mut W,
        options: PdfWriteOptions,
    ) -> Result<(), Error> {
        let buf = unsafe {
            ffi_try!(mupdf_pdf_write_document(
                context(),
                self.inner,
                options.inner
            ))
            .map(|buf| Buffer::from_raw(buf))
        }?;
        Ok(w.write_all(buf.as_bytes())?)
    }

    pub fn write_to<W: Write>(&self, w: &mut W) -> Result<(), Error> {
        self.write_to_with_options(w, PdfWriteOptions::default())
    }

    pub fn find_page(&self, page_no: i32) -> Result<PdfObject, Error> {
        unsafe { ffi_try!(mupdf_pdf_lookup_page_obj(context(), self.inner, page_no)) }
            .map(|inner| unsafe { PdfObject::from_raw(inner) })
    }

    /// Given a page object reference, returns its zero-based page number.
    pub fn lookup_page_number(&self, page_obj: &PdfObject) -> Result<i32, Error> {
        unsafe {
            ffi_try!(mupdf_pdf_lookup_page_number(
                context(),
                self.inner,
                page_obj.inner
            ))
        }
    }

    pub fn load_page(&self, page_no: i32) -> Result<Page, Error> {
        let inner = unsafe { ffi_try!(mupdf_load_page(context(), self.base(), page_no)) }?;
        Ok(Page {
            inner: crate::non_null(inner)?,
        })
    }

    /// The page, with what only a PDF's pages have.
    pub fn load_pdf_page(&self, page_no: i32) -> Result<PdfPage, Error> {
        // SAFETY: a PDF has no other kind of page.
        Ok(unsafe { PdfPage::new(self.load_page(page_no)?) })
    }

    /// Adds an empty page before page `page_no`, or as the last one when that is -1.
    pub fn new_page_at(&mut self, page_no: i32, width: f32, height: f32) -> Result<(), Error> {
        unsafe {
            ffi_try!(mupdf_pdf_new_page(
                context(),
                self.inner,
                page_no,
                width,
                height
            ))
        }
    }

    pub fn insert_page(&mut self, page_no: i32, page: &PdfObject) -> Result<(), Error> {
        unsafe {
            ffi_try!(mupdf_pdf_insert_page(
                context(),
                self.inner,
                page_no,
                page.inner
            ))
        }
    }

    pub fn delete_page(&mut self, page_no: i32) -> Result<(), Error> {
        unsafe { ffi_try!(mupdf_pdf_delete_page(context(), self.inner, page_no)) }
    }

    /// Moves page `from`, which is then page `to`.
    pub fn move_page(&mut self, from: usize, to: usize) -> Result<(), Error> {
        let (from, to) = (i32::try_from(from)?, i32::try_from(to)?);
        let page = self.find_page(from)?;
        self.delete_page(from)?;
        self.insert_page(to, &page).or_else(|error| {
            // The page must not be lost.
            self.insert_page(from, &page)?;
            Err(error)
        })
    }

    pub fn page_label(&self, page_index: usize) -> Result<String, Error> {
        let page_index = i32::try_from(page_index)?;
        let mut buf = [0 as c_char; 128];
        unsafe {
            ffi_try!(mupdf_pdf_page_label(
                context(),
                self.inner,
                page_index,
                buf.as_mut_ptr(),
                buf.len()
            ))?
        };
        let label = unsafe { CStr::from_ptr(buf.as_ptr()) };
        Ok(label.to_string_lossy().into_owned())
    }

    pub fn xref_len(&self) -> Result<usize, Error> {
        let len = unsafe { ffi_try!(mupdf_pdf_count_objects(context(), self.inner)) }?;
        Ok(usize::try_from(len)?)
    }
}

impl Drop for PdfDocument {
    fn drop(&mut self) {
        // SAFETY: this reference is ours to drop.
        unsafe { pdf_drop_document(context(), self.inner) };
        crate::system_font::give_back();
    }
}
