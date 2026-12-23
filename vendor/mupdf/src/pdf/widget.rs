use std::ffi::{CStr, CString};

use mupdf_sys::*;

use crate::pdf::annotation::with_annot;
use crate::pdf::{PdfAnnotation, PdfDocument};
use crate::{context, from_enum, Error};

from_enum! { pdf_widget_type => pdf_widget_type,
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum WidgetType {
        Unknown = PDF_WIDGET_TYPE_UNKNOWN,
        Button = PDF_WIDGET_TYPE_BUTTON,
        Checkbox = PDF_WIDGET_TYPE_CHECKBOX,
        Combobox = PDF_WIDGET_TYPE_COMBOBOX,
        Listbox = PDF_WIDGET_TYPE_LISTBOX,
        RadioButton = PDF_WIDGET_TYPE_RADIOBUTTON,
        Signature = PDF_WIDGET_TYPE_SIGNATURE,
        Text = PDF_WIDGET_TYPE_TEXT,
    }
}

bitflags::bitflags! {
    /// The flags used here.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub struct FieldFlags: i32 {
        const READ_ONLY = PDF_FIELD_IS_READ_ONLY as i32;
        const MULTILINE = PDF_TX_FIELD_IS_MULTILINE as i32;
        const PASSWORD = PDF_TX_FIELD_IS_PASSWORD as i32;
        const EDIT = PDF_CH_FIELD_IS_EDIT as i32;
    }
}

/// A place on a page where a form field is filled in.
#[derive(Debug)]
pub struct PdfWidget {
    annot: PdfAnnotation,
}

impl PdfWidget {
    pub(crate) fn new(annot: PdfAnnotation) -> Self {
        Self { annot }
    }

    pub fn annotation(&self) -> &PdfAnnotation {
        &self.annot
    }

    pub fn xref(&self) -> Result<i32, Error> {
        self.annot.xref()
    }

    pub fn r#type(&self) -> Result<WidgetType, Error> {
        with_annot!(&self.annot, mupdf_pdf_widget_type)
            .map(|kind| WidgetType::try_from(kind).unwrap_or(WidgetType::Unknown))
    }

    /// Request an appearance that will be written into the PDF.
    pub fn request_appearance(&mut self) -> Result<(), Error> {
        self.annot.page_ptr()?;
        // SAFETY: the mark is on a page. This call only sets flags.
        unsafe { pdf_annot_request_resynthesis(context(), self.annot.inner.as_ptr()) };
        Ok(())
    }

    pub fn update(&mut self) -> Result<bool, Error> {
        with_annot!(&self.annot, mupdf_pdf_update_widget).map(|updated| updated != 0)
    }

    pub fn name(&self) -> Result<Option<String>, Error> {
        let ptr = with_annot!(&self.annot, mupdf_pdf_load_widget_field_name)?;
        if ptr.is_null() {
            return Ok(None);
        }
        // SAFETY: a C string that is ours to free.
        unsafe {
            let name = CStr::from_ptr(ptr).to_string_lossy().into_owned();
            fz_free(context(), ptr.cast());
            Ok(Some(name))
        }
    }

    pub fn field_flags(&self) -> Result<FieldFlags, Error> {
        with_annot!(&self.annot, mupdf_pdf_widget_field_flags).map(FieldFlags::from_bits_truncate)
    }

    pub fn value(&self) -> Result<Option<String>, Error> {
        let ptr = with_annot!(&self.annot, mupdf_pdf_widget_field_value)?;
        if ptr.is_null() {
            return Ok(None);
        }
        // SAFETY: a C string the field's object keeps.
        let value = unsafe { CStr::from_ptr(ptr) };
        Ok(Some(value.to_string_lossy().into_owned()))
    }

    /// Fills the field in without running the document's own scripts.
    pub fn set_value(&mut self, doc: &mut PdfDocument, value: &str) -> Result<bool, Error> {
        let page = self.annot.page_ptr()?;
        assert_eq!(
            doc.inner,
            unsafe { (*page).doc },
            "the form field belongs to another document"
        );
        let value = CString::new(value)?;
        with_annot!(
            &self.annot,
            mupdf_pdf_set_widget_field_value,
            doc.inner,
            value.as_ptr()
        )
        .map(|accepted| accepted != 0)
    }
}
