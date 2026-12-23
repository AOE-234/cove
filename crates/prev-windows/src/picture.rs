//! Windows' own picture reader (WIC): quick small copies of photos, and
//! the pages of a TIFF. Colour numbers come out as the file has them.

use std::marker::PhantomData;

use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::core::{Interface, w};

use crate::com;

/// An open picture file. The bytes it reads must outlive it.
pub struct Reader<'a> {
    // Fields drop in this order: COM's own state last.
    decoder: IWICBitmapDecoder,
    factory: IWICImagingFactory,
    _com: com::Ready,
    _bytes: PhantomData<&'a [u8]>,
}

/// One picture of the file.
pub struct Page<'a> {
    frame: IWICBitmapFrameDecode,
    factory: &'a IWICImagingFactory,
}

pub(crate) fn factory() -> windows::core::Result<IWICImagingFactory> {
    // SAFETY: the caller keeps COM ready on this thread.
    unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER) }
}

impl<'a> Reader<'a> {
    pub fn open(bytes: &'a [u8]) -> Option<Self> {
        let _com = com::ready();
        let factory = factory().ok()?;
        // SAFETY: the stream reads the bytes in place, and they outlive
        // this reader by its lifetime.
        let decoder = unsafe {
            let stream = factory.CreateStream().ok()?;
            stream.InitializeFromMemory(bytes).ok()?;
            factory
                .CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnDemand)
                .ok()?
        };
        Some(Self {
            decoder,
            factory,
            _com,
            _bytes: PhantomData,
        })
    }

    pub fn pages(&self) -> usize {
        // SAFETY: the decoder is open.
        unsafe { self.decoder.GetFrameCount() }.unwrap_or(0) as usize
    }

    pub fn page(&self, index: usize) -> Option<Page<'_>> {
        // SAFETY: the decoder is open; a page out of range is refused.
        let frame = unsafe { self.decoder.GetFrame(u32::try_from(index).ok()?) }.ok()?;
        Some(Page {
            frame,
            factory: &self.factory,
        })
    }
}

impl Page<'_> {
    /// Width and height as stored, before any turn.
    pub fn size(&self) -> Option<(u32, u32)> {
        let (mut width, mut height) = (0, 0);
        // SAFETY: both numbers live on the stack.
        unsafe { self.frame.GetSize(&raw mut width, &raw mut height) }.ok()?;
        (width > 0 && height > 0).then_some((width, height))
    }

    /// The turn the camera noted, 1 to 8.
    pub fn orientation(&self) -> u8 {
        // SAFETY: the name is a constant; the value is owned here.
        unsafe {
            self.frame
                .GetMetadataQueryReader()
                .and_then(|notes| {
                    let mut value = Default::default();
                    notes.GetMetadataByName(w!("System.Photo.Orientation"), &raw mut value)?;
                    u16::try_from(&value)
                })
                .ok()
        }
        .and_then(|turn| u8::try_from(turn).ok())
        .filter(|turn| (1..=8).contains(turn))
        .unwrap_or(1)
    }

    /// The colour profile inside the file.
    pub fn profile(&self) -> Option<Vec<u8>> {
        // SAFETY: each buffer has the size asked for first.
        unsafe {
            let mut count = 0;
            self.frame.GetColorContexts(&mut [], &raw mut count).ok()?;
            let mut found = (0..count)
                .map(|_| self.factory.CreateColorContext().ok())
                .collect::<Vec<_>>();
            if found.is_empty() || found.iter().any(Option::is_none) {
                return None;
            }
            self.frame
                .GetColorContexts(&mut found, &raw mut count)
                .ok()?;
            found.into_iter().flatten().find_map(|context| {
                if context.GetType().ok()? != WICColorContextProfile {
                    return None;
                }
                let mut size = 0;
                let _ = context.GetProfileBytes(&mut [], &raw mut size);
                let mut bytes = vec![0u8; size as usize];
                context.GetProfileBytes(&mut bytes, &raw mut size).ok()?;
                bytes.truncate(size as usize);
                (!bytes.is_empty()).then_some(bytes)
            })
        }
    }

    /// Straight RGBA rows at `width` by `height`, smoothly reduced when
    /// that is less than the whole; a JPEG skips the detail it can.
    /// Nothing for CMYK pictures, whose numbers need a profile to mean RGB.
    pub fn rgba(&self, (width, height): (u32, u32)) -> Option<Vec<u8>> {
        let row = width.checked_mul(4)?;
        let mut out = vec![0u8; row as usize * height as usize];
        // SAFETY: the buffer holds `height` rows of `row` bytes.
        unsafe {
            let stored = self.frame.GetPixelFormat().ok()?;
            if [
                GUID_WICPixelFormat32bppCMYK,
                GUID_WICPixelFormat64bppCMYK,
                GUID_WICPixelFormat40bppCMYKAlpha,
                GUID_WICPixelFormat80bppCMYKAlpha,
            ]
            .contains(&stored)
            {
                return None;
            }
            let source: IWICBitmapSource = if self.size()? == (width, height) {
                self.frame.cast().ok()?
            } else {
                let scaler = self.factory.CreateBitmapScaler().ok()?;
                scaler
                    .Initialize(&self.frame, width, height, WICBitmapInterpolationModeFant)
                    .ok()?;
                scaler.into()
            };
            let straight = self.factory.CreateFormatConverter().ok()?;
            straight
                .Initialize(
                    &source,
                    &GUID_WICPixelFormat32bppRGBA,
                    WICBitmapDitherTypeNone,
                    None,
                    0.0,
                    WICBitmapPaletteTypeCustom,
                )
                .ok()?;
            straight.CopyPixels(std::ptr::null(), row, &mut out).ok()?;
        }
        Some(out)
    }
}
