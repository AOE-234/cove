//! Export a picture or draw the document on printed pages.
use super::*;

impl MarkdownWindow {
    /// One sheet at a time: Export and Cove Tips make way for the next.
    pub fn dismiss_sheets(&mut self) {
        self.tips = false;
        self.tips_more = false;
        if let Some(choice) = &mut self.export {
            choice.open = false;
        }
    }

    pub fn export_open(&self) -> bool {
        self.export.as_ref().is_some_and(|choice| choice.open)
    }

    pub(super) fn export_dialog<'a>(
        &'a self,
        page: Element<'a, Message>,
        choice: &'a ExportChoice,
    ) -> Element<'a, Message> {
        let (width, height) = self.picture_size(picture_scale(&choice.size));
        ui::export::dialog(
            page,
            ui::export::Dialog {
                format: &choice.format,
                quality: &choice.quality,
                warning: self.export_warning(picture_scale(&choice.size)),
                sizes: Some(ui::export::Sizes {
                    options: PICTURE_SIZES,
                    chosen: &choice.size,
                    note: crate::fl!(
                        "markdown-export-size",
                        width = (width as u32),
                        height = (height as u32)
                    ),
                }),
                svg: None,
                on_format: Message::ExportFormat,
                on_quality: Message::ExportQuality,
                on_size: Message::ExportSize,
                on_cancel: Message::ExportCancel,
                on_choose: Message::ExportChoose,
            },
        )
    }

    /// What the exported picture will lack, said before it is made.
    fn export_warning(&self, scale: f32) -> Option<String> {
        let small = fitting_scale(self.export_height, scale) < scale;
        let small = small.then(|| crate::fl!("markdown-export-small"));
        let warnings: Vec<_> = small.into_iter().chain(self.missing_pictures()).collect();
        (!warnings.is_empty()).then(|| warnings.join("\n\n"))
    }

    /// Says how many pictures of the note have only their description on the
    /// page, as those on the internet have.
    fn missing_pictures(&self) -> Option<String> {
        let mut urls = Vec::new();
        image_urls(&self.items, &mut urls);
        let missing = urls.iter().filter(|url| !self.images.contains_key(*url));
        let count = missing.count();
        (count > 0).then(|| crate::fl!("markdown-output-pictures", count = count))
    }

    /// The picture's size in pixels at `scale`, scaled down to the longest
    /// side a picture may have.
    pub(super) fn picture_size(&self, scale: f32) -> (f32, f32) {
        let scale = fitting_scale(self.export_height, scale);
        (
            (MAX_WIDTH * self.zoom() * scale).round(),
            (self.export_height * scale).round(),
        )
    }

    /// The document as the picture draws it: the page at its full width
    /// on the page color, without matches marked.
    fn picture_page<'a>(
        &'a self,
        theme: &Theme,
        extra_rich: &'a HashMap<rich::RichKey, rich::RichOutput>,
    ) -> Element<'a, Message> {
        container(self.rendered_with(
            theme,
            "",
            &self.picture_found,
            MAX_WIDTH * self.zoom() - 80.,
            Some(extra_rich),
        ))
        .width(MAX_WIDTH * self.zoom())
        .padding([32, 40])
        .style(style::surface)
        .into()
    }

    /// Measure exactly the page used for the exported picture.
    pub(super) fn picture_layout(&self) -> Option<PictureLayout> {
        let theme = self.theme.borrow().clone()?;
        let dark = ui::Scheme::of(&theme).dark;
        let extra = self.missing_rich_sync(dark);
        let renderer = picture_renderer()?;
        let width = MAX_WIDTH * self.zoom();
        let height = laid_out_height(&mut self.picture_page(&theme, &extra), &renderer, width);
        Some(PictureLayout {
            theme,
            extra,
            renderer,
            bounds: iced::Size::new(width, height),
        })
    }

    pub(super) fn prepare_output(&mut self) -> Task<Message> {
        if self.edit.is_dirty() || self.edit.active {
            self.sync_preview_from_buffer()
        } else {
            Task::none()
        }
    }

    /// Brings the page up to date and reads the pictures that are not on it:
    /// one just typed, one still on its way, and once more any that failed.
    /// Also returns whether there are any to wait for.
    fn read_pictures(&mut self) -> (bool, Task<Message>) {
        let missing = |window: &Self| -> Vec<String> {
            let requested = window.images_requested.iter();
            let missing = requested.filter(|url| !window.images.contains_key(*url));
            missing.cloned().collect()
        };
        let earlier = missing(self);
        let preview = self.prepare_output();
        if missing(self).is_empty() {
            return (false, preview);
        }
        let again = earlier
            .into_iter()
            .filter(|url| self.images_requested.remove(url))
            .collect();
        (true, Task::batch([preview, self.request_images(again)]))
    }

    /// Drawing a missing diagram can be much slower than laying out the page.
    /// Finish those drawings off the window thread before measuring or printing.
    /// A picture that is not read yet would leave its description on the paper.
    pub(super) fn start_output(&mut self, print: bool) -> Task<Message> {
        if self
            .pending_picture
            .as_ref()
            .is_some_and(|(source, _, _)| Arc::ptr_eq(source, self.edit.text()))
        {
            self.notice = Some("Wait for the current export to finish.".into());
            return Task::none();
        }
        if print && Arc::strong_count(&self.printing) > 1 {
            return Task::none();
        }
        if print
            && let Some(source) = &self.pending_print
            && Arc::ptr_eq(source, self.edit.text())
        {
            self.notice = Some(crate::fl!("markdown-print-waiting"));
            return Task::none();
        }
        self.pending_picture = None;
        let (waits, pictures) = self.read_pictures();
        if !self.has_content() {
            return pictures;
        }
        let dark = !print
            && self
                .theme
                .borrow()
                .as_ref()
                .is_some_and(|t| ui::Scheme::of(t).dark);
        let missing = self.missing_rich(dark);
        if missing.is_empty() && !waits {
            return Task::batch([pictures, self.finish_output(print)]);
        }
        if print {
            self.pending_print = Some(Arc::clone(&self.source));
        }
        let source = Arc::clone(&self.source);
        let load = self.edit.load;
        let font_size = self.font_size;
        let diagrams = Task::perform(
            crate::bg::spawn(move || rich::render_all(missing)),
            move |result| Message::OutputReady {
                print,
                load,
                source: source.clone(),
                font_size,
                pictures: result.ok(),
            },
        );
        if waits {
            pictures.chain(diagrams)
        } else {
            Task::batch([pictures, diagrams])
        }
    }

    pub(super) fn finish_output(&mut self, print: bool) -> Task<Message> {
        if !print {
            if let Some((source, choice, target)) = self.pending_picture.take()
                && Arc::ptr_eq(&source, &self.source)
            {
                return self.write_picture(choice, target);
            }
            self.export_height = self
                .picture_layout()
                .map_or(0.0, |layout| layout.bounds.height);
            self.export
                .get_or_insert_with(|| ExportChoice {
                    format: "png".to_owned(),
                    quality: crate::picture_export::DEFAULT_QUALITY_CHOICE.to_owned(),
                    size: PICTURE_SIZES[1].0.to_owned(),
                    open: false,
                })
                .open = true;
            return Task::none();
        }
        match self.printout() {
            Ok((printout, title)) => {
                if let Some(missing) = self.missing_pictures() {
                    self.notice = Some(missing);
                }
                let printing = Arc::clone(&self.printing);
                let print = async move {
                    let printed = printout.print(title).await;
                    drop(printing);
                    printed
                };
                Task::perform(print, Message::PrintFinished)
            }
            Err(error) => {
                self.notice = Some(error);
                Task::none()
            }
        }
    }

    /// The document drawn on pages of paper, with the name the print
    /// queue shows.
    pub fn printout(&self) -> Result<(print::Printout, String), String> {
        let title = self
            .path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        Ok((self.draw_printout()?, title))
    }

    /// The document as printed: `width` pixels wide on the paper's white,
    /// without matches marked.
    fn print_page<'a>(
        &'a self,
        theme: &Theme,
        width: f32,
        extra_rich: &'a HashMap<rich::RichKey, rich::RichOutput>,
    ) -> Element<'a, Message> {
        container(self.rendered_with(theme, "", &self.picture_found, width, Some(extra_rich)))
            .width(width)
            .into()
    }

    /// The document drawn on pages within the paper's margins, a page at
    /// a time, each ending between lines. It is drawn light, in the
    /// window's accent, whatever the window's theme.
    fn draw_printout(&self) -> Result<print::Printout, String> {
        use iced::advanced::Renderer as _;
        use iced::advanced::renderer::Headless;
        let failed = || crate::fl!("markdown-draw-failed");
        let theme = self.theme.borrow().clone().ok_or_else(failed)?;
        let scheme = ui::Scheme::of(&theme);
        let theme = if scheme.dark {
            ui::scheme::theme("prev".to_owned(), scheme.primary, false, true)
        } else {
            theme
        };
        let scheme = ui::Scheme::of(&theme);
        let extra = self.missing_rich_sync(false);
        let mut renderer = picture_renderer().ok_or_else(failed)?;
        let paper = print::paper();
        let width = (paper.width - 2.0 * print::MARGIN) / print::POINTS_PER_PIXEL;
        let height = laid_out_height(
            &mut self.print_page(&theme, width, &extra),
            &renderer,
            width,
        );
        let scale = print::DOTS_PER_PIXEL;
        let dots_wide = (width * scale).round() as u32;
        let row_bytes = dots_wide as usize * 4;
        let total = (height * scale).ceil() as usize;
        let page_rows = ((paper.height - 2.0 * print::MARGIN) / print::POINTS_PER_PIXEL * scale)
            .floor() as usize;
        // How far down a page's top may start, past blank rows.
        let lead_room = page_rows / 8;
        // Pages end at gaps two pixels tall or more, as between lines.
        let gap = (2.0 * scale).round() as usize;
        let mut ui = iced_runtime::UserInterface::build(
            self.print_page(&theme, width, &extra),
            iced::Size::new(width, height),
            iced_runtime::user_interface::Cache::default(),
            &mut renderer,
        );
        let style = iced::advanced::renderer::Style {
            text_color: scheme.on_surface,
        };
        let mut found = Pictures(Vec::new());
        ui.operate(&renderer, &mut found);
        // In rows of dots; one taller than a page is cut wherever it must.
        let pictures: Vec<std::ops::Range<usize>> = found
            .0
            .iter()
            .map(|&(above, below)| {
                (above * scale).floor() as usize..(below * scale).ceil() as usize
            })
            .filter(|picture| picture.len() <= page_rows)
            .collect();
        let printout = print::Printout::new();
        let mut top = 0;
        while top < total {
            let rows = (page_rows + lead_room).min(total - top);
            // A page starts past blank rows, up to a picture's top.
            let to_picture = pictures
                .iter()
                .filter(|picture| picture.end > top)
                .map(|picture| picture.start.saturating_sub(top))
                .min()
                .unwrap_or(rows);
            renderer.with_translation(iced::Vector::new(0.0, -(top as f32) / scale), |renderer| {
                ui.draw(renderer, &theme, &style, iced::mouse::Cursor::Unavailable);
            });
            let pixels = renderer.screenshot(
                iced::Size::new(dots_wide, rows as u32),
                scale,
                iced::Color::WHITE,
            );
            let lead = print::plain_rows(
                &pixels,
                dots_wide as usize,
                lead_room.min(rows).min(to_picture),
            );
            let left = total - top - lead;
            if left == 0 {
                break;
            }
            let end = if left <= page_rows {
                left
            } else {
                let start = top + lead;
                let on_page: Vec<std::ops::Range<usize>> = pictures
                    .iter()
                    .filter(|picture| picture.end > start && picture.start < start + page_rows)
                    .map(|picture| picture.start.saturating_sub(start)..picture.end - start)
                    .collect();
                print::page_end(
                    &pixels[lead * row_bytes..],
                    dots_wide as usize,
                    page_rows,
                    gap,
                    &on_page,
                )
            };
            let picture = print::Bitmap {
                width: dots_wide,
                height: end as u32,
                pixels: pixels[lead * row_bytes..(lead + end) * row_bytes].to_vec(),
            };
            let page_top = paper.height - print::MARGIN;
            let tall = end as f32 / scale * print::POINTS_PER_PIXEL;
            printout.add(print::Page {
                picture,
                size: paper,
                place: print::Rect::new(
                    print::MARGIN,
                    page_top - tall,
                    paper.width - print::MARGIN,
                    page_top,
                ),
            });
            top += lead + end;
        }
        // Text is drawn from paragraphs the interface owns, so it lives
        // until the last page is taken.
        drop(ui);
        Ok(printout)
    }

    /// Draws the document into a picture and saves it at `target`.
    pub(super) fn export_to(&mut self, target: PathBuf) -> Task<Message> {
        let target = prev_store::atomic::ExportTarget::capture(target);
        // Never allow a raster image export to overwrite the editable Markdown source.
        let same_path =
            prev_store::paths::canonical(&target) == prev_store::paths::canonical(&self.path);
        let same_id = prev_store::atomic::FileIdentity::of_path(&target)
            .ok()
            .zip(prev_store::atomic::FileIdentity::of_path(&self.path).ok())
            .is_some_and(|(a, b)| a == b);
        if same_path || same_id {
            self.notice = Some(
                "Choose a different file name so your Markdown file is not replaced by an image."
                    .to_owned(),
            );
            return Task::none();
        }
        let Some(choice) = self.export.clone() else {
            return Task::none();
        };
        // A newly typed picture, or one still loading from an earlier edit,
        // must be in the layout before the output is drawn. Retain the exact
        // destination revision from the dialog throughout the wait.
        let (waits, loading) = self.read_pictures();
        if waits {
            self.pending_picture = Some((Arc::clone(&self.source), choice, target));
            let ready = Message::OutputReady {
                print: false,
                load: self.edit.load,
                source: Arc::clone(&self.source),
                font_size: self.font_size,
                pictures: Some(HashMap::new()),
            };
            return loading.chain(Task::done(ready));
        }
        Task::batch([loading, self.write_picture(choice, target)])
    }

    fn write_picture(
        &mut self,
        choice: ExportChoice,
        target: prev_store::atomic::ExportTarget,
    ) -> Task<Message> {
        let Some(format) =
            crate::picture_export::format_for_choice(&choice.format, &choice.quality)
        else {
            return Task::none();
        };
        let frame = match self.draw_picture(picture_scale(&choice.size)) {
            Ok(frame) => frame,
            Err(error) => {
                self.notice = Some(error);
                return Task::none();
            }
        };
        let original = self.path.clone();
        Task::perform(
            crate::bg::spawn(move || {
                crate::saving::picture::export_revision(&original, &frame, &target, format, None)
                    .map(|()| target.into_path())
            }),
            |result| {
                Message::Exported(result.unwrap_or_else(|_| Err(crate::fl!("export-stopped"))))
            },
        )
    }

    pub(super) fn draw_picture(&self, scale: f32) -> Result<prev_image::decode::Frame, String> {
        use iced::advanced::renderer::Headless;
        let PictureLayout {
            theme,
            extra,
            mut renderer,
            bounds,
        } = self
            .picture_layout()
            .ok_or_else(|| crate::fl!("markdown-draw-failed"))?;
        let iced::Size { width, height } = bounds;
        let scale = fitting_scale(height, scale);
        let mut ui = iced_runtime::UserInterface::build(
            self.picture_page(&theme, &extra),
            bounds,
            iced_runtime::user_interface::Cache::default(),
            &mut renderer,
        );
        let scheme = ui::Scheme::of(&theme);
        ui.draw(
            &mut renderer,
            &theme,
            &iced::advanced::renderer::Style {
                text_color: scheme.on_surface,
            },
            iced::mouse::Cursor::Unavailable,
        );
        let size = iced::Size::new(
            (width * scale).round() as u32,
            (height * scale).round() as u32,
        );
        // Text is drawn from paragraphs the interface owns, so it must still
        // be alive when the picture is taken.
        let pixels = renderer.screenshot(size, scale, scheme.surface);
        drop(ui);
        Ok(prev_image::decode::Frame {
            width: size.width,
            height: size.height,
            pixels,
            delay: Duration::ZERO,
        })
    }
}

fn picture_scale(choice: &str) -> f32 {
    PICTURE_SIZES
        .iter()
        .find(|(id, ..)| *id == choice)
        .map_or(1.0, |(.., scale)| *scale)
}

/// `scale`, or less, so a picture `height` points tall fits the longest
/// side a picture may have.
pub(super) fn fitting_scale(height: f32, scale: f32) -> f32 {
    if height * scale > PICTURE_SIDE {
        PICTURE_SIDE / height
    } else {
        scale
    }
}

/// Where the document's pictures are, as their tops and bottoms.
struct Pictures(Vec<(f32, f32)>);

impl iced::advanced::widget::Operation for Pictures {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn iced::advanced::widget::Operation)) {
        operate(self);
    }

    fn container(&mut self, id: Option<&Id>, bounds: iced::Rectangle) {
        if id == Some(&PICTURE) {
            self.0.push((bounds.y, bounds.y + bounds.height));
        }
    }
}

pub(super) struct PictureLayout {
    theme: Theme,
    extra: HashMap<rich::RichKey, rich::RichOutput>,
    renderer: iced::Renderer,
    pub(super) bounds: iced::Size,
}

/// How tall `page` is, laid out `width` wide.
fn laid_out_height(page: &mut Element<'_, Message>, renderer: &iced::Renderer, width: f32) -> f32 {
    let mut tree = iced::advanced::widget::Tree::new(&*page);
    let node = page.as_widget_mut().layout(
        &mut tree,
        renderer,
        &iced::advanced::layout::Limits::new(
            iced::Size::ZERO,
            iced::Size::new(width, f32::INFINITY),
        ),
    );
    node.size().height.ceil()
}

/// A renderer that draws on the CPU, into pictures rather than a window.
pub(super) fn picture_renderer() -> Option<iced::Renderer> {
    use iced::advanced::renderer::Headless;
    iced::futures::executor::block_on(iced::Renderer::new(
        ui::font::TEXT,
        iced::Pixels(16.0),
        Some("tiny-skia"),
    ))
}

#[cfg(test)]
mod tests;
