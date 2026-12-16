use super::*;

// --- Drags out of prev -------------------------------------------------

pub(super) fn source_mask(
    context: NSDraggingContext,
    allow_move: bool,
    move_held: impl FnOnce() -> bool,
) -> NSDragOperation {
    if context == NSDraggingContext::WithinApplication {
        if allow_move && move_held() {
            NSDragOperation::Move | NSDragOperation::Generic
        } else {
            NSDragOperation::Copy | NSDragOperation::Generic
        }
    } else {
        NSDragOperation::Copy
    }
}

define_class!(
    /// Reports how a drag prev started ended.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "PrevDragSource"]
    #[ivars = bool]
    struct DragSource;

    unsafe impl NSObjectProtocol for DragSource {}

    unsafe impl NSDraggingSource for DragSource {
        /// Always copy to Finder and other apps. Shift and Command may
        /// request a move within this app when the drag allows it.
        #[unsafe(method(draggingSession:sourceOperationMaskForDraggingContext:))]
        fn mask(
            &self,
            _session: &NSDraggingSession,
            context: NSDraggingContext,
        ) -> NSDragOperation {
            source_mask(context, *self.ivars(), move_held)
        }

        /// What prev offers decides alone: AppKit would otherwise narrow
        /// it while Command is held, leaving no move.
        #[unsafe(method(ignoreModifierKeysForDraggingSession:))]
        fn ignore_modifier_keys(&self, _session: &NSDraggingSession) -> bool {
            true
        }

        #[unsafe(method(draggingSession:endedAtPoint:operation:))]
        fn ended(&self, _session: &NSDraggingSession, _point: NSPoint, operation: NSDragOperation) {
            let action = if operation.is_empty() {
                None
            } else if operation.contains(NSDragOperation::Move) {
                Some(Action::Move)
            } else {
                Some(Action::Copy)
            };
            emit(DragEvent::SourceEnded { action });
        }
    }
);

impl DragSource {
    fn new(mtm: MainThreadMarker, allow_move: bool) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(allow_move);
        // SAFETY: NSObject's designated initializer.
        unsafe { msg_send![super(this), init] }
    }
}

thread_local! {
    /// The source of the drag under way; AppKit does not keep it.
    static SOURCE: RefCell<Option<Retained<DragSource>>> = const { RefCell::new(None) };
}

/// The pasteboard items for `data`: one per file, the first also carrying
/// the other types, or one item when there are no files.
pub(super) fn items(data: &[(String, Vec<u8>)]) -> Vec<Retained<NSPasteboardItem>> {
    let files = data
        .iter()
        .filter(|(mime, _)| mime == URI_LIST_MIME)
        .flat_map(|(_, bytes)| crate::dnd::parse_uri_list(&String::from_utf8_lossy(bytes)))
        .filter(|uri| uri.starts_with("file://"))
        .filter_map(|uri| NSURL::URLWithString(&NSString::from_str(&uri)))
        .filter(|url| url.isFileURL())
        .filter_map(|url| url.absoluteString());
    let first = NSPasteboardItem::new();
    for (mime, bytes) in data {
        match mime.as_str() {
            URI_LIST_MIME => {}
            "image/png" => {
                first.setData_forType(
                    &NSData::with_bytes(bytes),
                    &NSString::from_str("public.png"),
                );
            }
            PAGES_MIME => {
                first.setData_forType(
                    &NSData::with_bytes(bytes),
                    &NSString::from_str("run.prev.pages"),
                );
            }
            "application/pdf" => {
                first.setData_forType(
                    &NSData::with_bytes(bytes),
                    &NSString::from_str("com.adobe.pdf"),
                );
            }
            text if text.starts_with("text/plain") => {
                let text = NSString::from_str(&String::from_utf8_lossy(bytes));
                first.setString_forType(&text, &NSString::from_str("public.utf8-plain-text"));
            }
            _ => {}
        }
    }
    let mut items = vec![first];
    for (index, file) in files.enumerate() {
        let item = if index == 0 {
            items[0].clone()
        } else {
            let item = NSPasteboardItem::new();
            items.push(item.clone());
            item
        };
        item.setString_forType(&file, &NSString::from_str(FILE_URL));
    }
    items
}

fn rgba_rep(width: u32, height: u32) -> Option<Retained<NSBitmapImageRep>> {
    // SAFETY: a null plane pointer asks AppKit to allocate the packed pixels.
    unsafe {
        NSBitmapImageRep::initWithBitmapDataPlanes_pixelsWide_pixelsHigh_bitsPerSample_samplesPerPixel_hasAlpha_isPlanar_colorSpaceName_bytesPerRow_bitsPerPixel(
            NSBitmapImageRep::alloc(),
            std::ptr::null_mut(),
            width as NSInteger,
            height as NSInteger,
            8, 4, true, false, NSDeviceRGBColorSpace,
            (width * 4) as NSInteger, 32,
        )
    }
}

/// `icon` as an image `scale` screen pixels to the point.
fn image(icon: &crate::dnd::Icon, scale: f64) -> Option<Retained<NSImage>> {
    let rep = rgba_rep(icon.width, icon.height)?;
    let pixels = rep.bitmapData();
    if pixels.is_null() {
        return None;
    }
    let length = (icon.width * icon.height * 4) as usize;
    // SAFETY: AppKit allocated `length` bytes for the plane above.
    let target = unsafe { std::slice::from_raw_parts_mut(pixels, length) };
    // AppKit's bitmaps hold premultiplied alpha.
    for (out, pixel) in target
        .as_chunks_mut::<4>()
        .0
        .iter_mut()
        .zip(icon.rgba.as_chunks::<4>().0)
    {
        let alpha = u16::from(pixel[3]);
        for channel in 0..3 {
            out[channel] = ((u16::from(pixel[channel]) * alpha) / 255) as u8;
        }
        out[3] = pixel[3];
    }
    let size = NSSize::new(
        f64::from(icon.width) / scale,
        f64::from(icon.height) / scale,
    );
    let image = NSImage::initWithSize(NSImage::alloc(), size);
    image.addRepresentation(&rep);
    Some(image)
}

fn color(value: iced::Color) -> Retained<NSColor> {
    NSColor::colorWithSRGBRed_green_blue_alpha(
        value.r.into(),
        value.g.into(),
        value.b.into(),
        value.a.into(),
    )
}

fn rounded(rect: NSRect, radius: f64) -> Retained<AnyObject> {
    // SAFETY: NSBezierPath is an AppKit class and the constructor returns
    // a path retained by objc2 for use on this thread.
    unsafe {
        msg_send![class!(NSBezierPath), bezierPathWithRoundedRect: rect, xRadius: radius, yRadius: radius]
    }
}

fn drag_text(
    value: &str,
    size: f64,
    weight: NSFontWeight,
    ink: iced::Color,
) -> Retained<NSAttributedString> {
    let font = NSFont::systemFontOfSize_weight(size, weight);
    let ink = color(ink);
    // SAFETY: these names are AppKit's font and foreground attributes;
    // their values are an NSFont and an NSColor respectively.
    unsafe {
        let attrs = NSDictionary::from_slices(
            &[NSFontAttributeName, NSForegroundColorAttributeName],
            &[&*font as &AnyObject, &*ink as &AnyObject],
        );
        NSAttributedString::initWithString_attributes(
            NSAttributedString::alloc(),
            &NSString::from_str(value),
            Some(&attrs),
        )
    }
}

fn draw_centered(text: &NSAttributedString, rect: NSRect) {
    let size = text.size();
    text.drawAtPoint(NSPoint::new(
        rect.origin.x + (rect.size.width - size.width) / 2.,
        rect.origin.y + (rect.size.height - size.height) / 2.,
    ));
}

pub(super) struct DragPicture {
    pub(super) image: Retained<NSImage>,
    pub(super) hotspot: (f64, f64),
    front_origin: NSPoint,
}

/// Compose in AppKit into a bitmap with two samples per logical point,
/// including on a non-Retina display. The coordinates below are pixels.
pub(super) fn page_picture(icon: &crate::dnd::Icon, opacity: u8) -> Option<DragPicture> {
    let page = icon.page.as_ref()?;
    let palette = page.colors;
    let preview = (!icon.rgba.is_empty()).then(|| image(icon, 1.)).flatten();
    let count = icon.count.map(|count| {
        // SAFETY: this is AppKit's constant for the system font weight.
        drag_text(
            &count.to_string(),
            23.,
            unsafe { NSFontWeightSemibold },
            palette.count,
        )
    });
    let pill_width = count
        .as_ref()
        .map_or(0., |text| (text.size().width + 24.).max(40.));
    let backs = icon.count.unwrap_or(1).saturating_sub(1).min(2);
    let width = f64::from(icon.width);
    let height = f64::from(icon.height);
    let x = 40.;
    let y = 52. + 8. * backs as f64;
    let total_width = (x + width + 40. + (10. * backs as f64).max(4. + pill_width / 2.)).ceil();
    let total_height = (y + height + if count.is_some() { 25. } else { 2. }).ceil();
    let front = NSRect::new(NSPoint::new(x, y), NSSize::new(width, height));
    let rep = rgba_rep(total_width as u32, total_height as u32)?;
    let context = NSGraphicsContext::graphicsContextWithBitmapImageRep(&rep)?;
    let pixels = rep.bitmapData();
    if pixels.is_null() {
        return None;
    }
    let length = total_width as usize * total_height as usize * 4;
    // SAFETY: this is the packed bitmap plane allocated above, with four
    // bytes per pixel. Clear it before drawing translucent shapes.
    unsafe { std::ptr::write_bytes(pixels, 0, length) };
    NSGraphicsContext::saveGraphicsState_class();
    NSGraphicsContext::setCurrentContext(Some(&context));
    for card in (0..=backs).rev() {
        let rect = NSRect::new(
            NSPoint::new(x + 10. * card as f64, y - 8. * card as f64),
            front.size,
        );
        let path = rounded(rect, 12.);
        let fill = if card == 0 && preview.is_some() {
            iced::Color::WHITE
        } else {
            palette.back
        };
        context.saveGraphicsState();
        // SAFETY: these are the drawing selectors on NSShadow and
        // NSBezierPath. The current context is the private bitmap above.
        unsafe {
            if card == backs {
                let shadow: Retained<AnyObject> = msg_send![class!(NSShadow), new];
                let shadow_color = color(palette.shadow);
                let _: () = msg_send![&shadow, setShadowColor: &*shadow_color];
                let _: () = msg_send![&shadow, setShadowOffset: NSSize::new(0., -12.)];
                let _: () = msg_send![&shadow, setShadowBlurRadius: f64::from(palette.blur) * 2.];
                let _: () = msg_send![&shadow, set];
            }
            color(fill).setFill();
            let _: () = msg_send![&path, fill];
        }
        context.restoreGraphicsState();
        if card == 0 {
            if let Some(preview) = &preview {
                context.saveGraphicsState();
                // SAFETY: NSBezierPath clips the bitmap's current context.
                unsafe {
                    let _: () = msg_send![&path, addClip];
                }
                preview.drawInRect(rect);
                context.restoreGraphicsState();
            } else if let Some(label) = &page.label {
                draw_centered(&drag_text(label, 22., 0., page.hint), rect);
            }
        }
        color(palette.border).setStroke();
        // SAFETY: NSBezierPath's line width is a CGFloat on this platform.
        unsafe {
            let _: () = msg_send![&path, setLineWidth: 2_f64];
            let _: () = msg_send![&path, stroke];
        }
    }
    if let Some(count) = count {
        let rect = NSRect::new(
            NSPoint::new(x + width + 4. - pill_width / 2., y + height + 4. - 20.),
            NSSize::new(pill_width, 40.),
        );
        let path = rounded(rect, 20.);
        color(palette.accent).setFill();
        color(palette.ring).setStroke();
        // SAFETY: path is the rounded NSBezierPath made above.
        unsafe {
            let _: () = msg_send![&path, fill];
            let _: () = msg_send![&path, setLineWidth: 3_f64];
            let _: () = msg_send![&path, stroke];
        }
        draw_centered(&count, rect);
    }
    context.flushGraphics();
    NSGraphicsContext::restoreGraphicsState_class();
    if opacity < 255 {
        // SAFETY: AppKit no longer draws to the private bitmap plane.
        // Premultiplied RGB and alpha must be scaled together.
        for channel in unsafe { std::slice::from_raw_parts_mut(pixels, length) } {
            *channel = (u16::from(*channel) * u16::from(opacity) / 255) as u8;
        }
    }
    let size = NSSize::new(total_width / 2., total_height / 2.);
    rep.setSize(size);
    let image = NSImage::initWithSize(NSImage::alloc(), size);
    image.addRepresentation(&rep);
    Some(DragPicture {
        image,
        front_origin: NSPoint::new(x / 2., (total_height - y - height) / 2.),
        hotspot: (
            (x + width / 2.) / 2.,
            (total_height - y - height * 0.6) / 2.,
        ),
    })
}

/// The in-window stack is made once per preview and theme, then drawn
/// as one translucent image so overlapping cards keep the same opacity.
pub struct GhostBitmap {
    pub handle: iced::widget::image::Handle,
    pub size: iced::Size,
    pub front_origin: iced::Vector,
}

pub fn ghost_bitmap(icon: &crate::dnd::Icon) -> Option<GhostBitmap> {
    let picture = page_picture(icon, 255)?;
    let rep = picture
        .image
        .representations()
        .firstObject()?
        .downcast::<NSBitmapImageRep>()
        .ok()?;
    let width = rep.pixelsWide() as u32;
    let height = rep.pixelsHigh() as u32;
    let data = rep.bitmapData();
    if data.is_null() {
        return None;
    }
    // SAFETY: page_picture allocated this packed, RGBA AppKit bitmap.
    let bytes = unsafe { std::slice::from_raw_parts(data, (width * height * 4) as usize) };
    let mut rgba = bytes.to_vec();
    for [r, g, b, a] in rgba.as_chunks_mut::<4>().0 {
        if *a != 0 && *a != 255 {
            for channel in [r, g, b] {
                *channel = ((u16::from(*channel) * 255) / u16::from(*a)).min(255) as u8;
            }
        }
    }
    Some(GhostBitmap {
        handle: iced::widget::image::Handle::from_rgba(width, height, rgba),
        size: iced::Size::new(width as f32 / 2., height as f32 / 2.),
        front_origin: iced::Vector::new(
            picture.front_origin.x as f32,
            picture.front_origin.y as f32,
        ),
    })
}

/// The mouse event the drag starts from: the one AppKit is handling, when
/// it is the button being held, else one made at the pointer.
fn start_event(mtm: MainThreadMarker) -> Option<(Retained<NSEvent>, Retained<NSWindow>)> {
    let app = NSApplication::sharedApplication(mtm);
    if let Some(event) = app.currentEvent()
        && matches!(
            event.r#type(),
            NSEventType::LeftMouseDown | NSEventType::LeftMouseDragged
        )
        && let Some(window) = event.window(mtm)
    {
        return Some((event, window));
    }
    let window = app.keyWindow().or_else(|| app.mainWindow())?;
    let event = NSEvent::mouseEventWithType_location_modifierFlags_timestamp_windowNumber_context_eventNumber_clickCount_pressure(
        NSEventType::LeftMouseDragged,
        window.mouseLocationOutsideOfEventStream(),
        NSEvent::modifierFlags_class(),
        0.0,
        window.windowNumber(),
        None,
        0,
        1,
        1.0,
    )?;
    Some((event, window))
}

/// Starts `drag` from the window the pointer button is held on. AppKit
/// runs it after this returns and reports its end to the source.
pub fn start_drag(drag: Drag) -> bool {
    let Some(mtm) = MainThreadMarker::new() else {
        return false;
    };
    let Some((event, window)) = start_event(mtm) else {
        return false;
    };
    let Some(view) = window.contentView() else {
        return false;
    };
    let items = items(&drag.data);
    let scale = window.backingScaleFactor().max(1.0);
    let point = view.convertPoint_fromView(event.locationInWindow(), None);
    let picture = drag.icon.as_ref().and_then(|icon| {
        if icon.page.is_some() {
            page_picture(icon, 220)
        } else {
            image(icon, scale).map(|image| DragPicture {
                image,
                front_origin: NSPoint::ZERO,
                hotspot: (
                    f64::from(icon.hotspot.0) / scale,
                    f64::from(icon.hotspot.1) / scale,
                ),
            })
        }
    });
    let file_icon = if picture.is_none() {
        drag.data
            .iter()
            .filter(|(mime, _)| mime == URI_LIST_MIME)
            .flat_map(|(_, bytes)| crate::dnd::parse_uri_list(&String::from_utf8_lossy(bytes)))
            .find_map(|uri| {
                let url = NSURL::URLWithString(&NSString::from_str(&uri))?;
                if !url.isFileURL() {
                    return None;
                }
                let path = url.path()?;
                let icon = objc2_app_kit::NSWorkspace::sharedWorkspace().iconForFile(&path);
                icon.setSize(NSSize::new(48.0, 48.0));
                Some(icon)
            })
    } else {
        None
    };
    let dragging: Vec<Retained<NSDraggingItem>> = items
        .iter()
        .enumerate()
        .map(|(index, item)| {
            let dragging = NSDraggingItem::initWithPasteboardWriter(
                NSDraggingItem::alloc(),
                ProtocolObject::from_ref(&**item),
            );
            let (frame, contents) = match (&picture, &file_icon) {
                (Some(picture), _) if index == 0 => {
                    let size = picture.image.size();
                    let (hot_x, hot_y) = picture.hotspot;
                    let y = if view.isFlipped() {
                        point.y - hot_y
                    } else {
                        point.y - (size.height - hot_y)
                    };
                    (
                        NSRect::new(NSPoint::new(point.x - hot_x, y), size),
                        Some(&*picture.image as &AnyObject),
                    )
                }
                (None, Some(icon)) if index == 0 => {
                    let size = icon.size();
                    let y = point.y - size.height / 2.0;
                    (
                        NSRect::new(NSPoint::new(point.x - size.width / 2.0, y), size),
                        Some(&**icon as &AnyObject),
                    )
                }
                _ => (NSRect::new(point, NSSize::new(1.0, 1.0)), None),
            };
            // SAFETY: the contents are an NSImage or nothing.
            unsafe { dragging.setDraggingFrame_contents(frame, contents) };
            dragging
        })
        .collect();
    let source = DragSource::new(mtm, drag.allow_move);
    view.beginDraggingSessionWithItems_event_source(
        &NSArray::from_retained_slice(&dragging),
        &event,
        ProtocolObject::from_ref(&*source),
    );
    SOURCE.with(|slot| *slot.borrow_mut() = Some(source));
    true
}
