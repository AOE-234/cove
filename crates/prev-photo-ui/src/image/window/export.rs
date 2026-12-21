use super::*;

fn default_export_choice(
    format: &str,
    size: &str,
    custom_width: String,
    custom_height: String,
) -> ExportChoice {
    ExportChoice {
        format: format.to_owned(),
        quality: editor::DEFAULT_QUALITY_CHOICE.to_owned(),
        size: size.to_owned(),
        custom_width,
        custom_height,
        lock_aspect: true,
        background: editor::SvgBackground::Transparent,
        auto_black: false,
        open: false,
    }
}

fn replaces_svg(chosen: &Path, original: &Path) -> bool {
    prev_store::paths::canonical(chosen) == prev_store::paths::canonical(original)
        || crate::saving::same_file(chosen, original)
}

const SVG_REPLACE_NOTICE: &str =
    "Choose a different file name so your SVG file is not replaced by an image.";

/// Stage beside the SVG, decode the staged PNG, then publish it through
/// `prev_store::atomic::write_validated_new` so an existing file is never replaced.
pub(super) fn save_marked_png(original: &Path, frame: &Frame) -> Result<PathBuf, String> {
    let bytes = prev_image::encode::encode(frame, SaveFormat::Png).map_err(|e| e.describe())?;
    let validate = |staged: &[u8]| -> std::io::Result<()> {
        let decoded = image::load_from_memory_with_format(staged, image::ImageFormat::Png)
            .map_err(std::io::Error::other)?;
        if (decoded.width(), decoded.height()) != (frame.width, frame.height)
            || decoded.into_rgba8().as_raw() != &frame.pixels
        {
            return Err(std::io::Error::other(
                "The saved picture did not match the marked-up drawing.",
            ));
        }
        Ok(())
    };
    let mut stem = original.file_stem().unwrap_or_default().to_owned();
    stem.push(" (Marked Up)");
    for number in 1.. {
        let mut name = stem.clone();
        if number > 1 {
            name.push(format!(" {number}"));
        }
        name.push(".png");
        let path = original.with_file_name(name);
        match prev_store::atomic::write_validated_new(&path, &bytes, validate) {
            Ok(_) => return Ok(path),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(crate::fl!("export-failed", error = e.to_string())),
        }
    }
    unreachable!()
}

impl ImageWindow {
    pub(super) fn save_svg_copy(&mut self) -> Task<Message> {
        if !self.is_svg()
            || !self
                .markup()
                .is_some_and(|m| m.exporting == 0 && m.unexported())
        {
            return Task::none();
        }
        self.printed_frame()
            .and_then(|frame| self.export_marked(None, frame, None))
            .unwrap_or_else(Task::none)
    }

    pub(super) fn on_quick_export_svg2x(&mut self) -> Task<Message> {
        self.chrome.context = None;
        self.overflow = false;
        if !self.is_svg() || self.shown().is_none() {
            return Task::none();
        }
        let choice = self
            .export_choice
            .get_or_insert_with(|| default_export_choice("png", "2", String::new(), String::new()));
        choice.format = "png".to_owned();
        choice.size = "2".to_owned();
        choice.background = editor::SvgBackground::Transparent;
        choice.auto_black = false;
        choice.open = false;
        self.open_export_dialog(None, None)
    }

    pub(super) fn on_export_target(&mut self, chosen: PathBuf) -> Task<Message> {
        let Some(choice) = self.export_choice.clone() else {
            return Task::none();
        };
        let format_choice = choice.format;
        let quality_choice = choice.quality;
        let Some(format) = editor::format_for_choice(&format_choice, &quality_choice) else {
            return Task::none();
        };
        let svg = matches!(self.items[self.current].source, Source::Svg);
        if svg && replaces_svg(&chosen, &self.items[self.current].path) {
            self.notice = Some(SVG_REPLACE_NOTICE.to_owned());
            return Task::none();
        }
        let (scale, exact_size, svg_background) = if svg {
            let bg = if format_choice == "jpeg"
                && choice.background == editor::SvgBackground::Transparent
            {
                editor::SvgBackground::White
            } else {
                choice.background
            };
            if choice.size == "custom" {
                let w = choice.custom_width.parse::<u32>().ok().unwrap_or(0);
                let h = choice.custom_height.parse::<u32>().ok().unwrap_or(0);
                (None, Some((w, h)), Some(bg))
            } else {
                (
                    Some(editor::svg_scale_for_choice(&choice.size)),
                    None,
                    Some(bg),
                )
            }
        } else {
            (None, None, None)
        };
        let pending = PendingExport {
            path: chosen,
            format,
            format_choice,
            scale,
            exact_size,
            svg_background,
        };
        if editor::extension_matches(&pending.path, format) {
            return self.run_export(pending);
        }
        // Ask before saving under a name that does not fit the format.
        self.pending_export = Some(pending);
        Task::none()
    }

    pub(super) fn on_export_format(&mut self, format: &'static str) -> Task<Message> {
        let is_svg = self.is_svg();
        let light_svg = self
            .shown()
            .and_then(|s| s.image.svg_ink_luminance)
            .is_some_and(|lum| lum > 0.80);
        if let Some(choice) = &mut self.export_choice {
            choice.format = format.to_owned();
            if is_svg {
                if format == "jpeg" && choice.background == editor::SvgBackground::Transparent {
                    if light_svg {
                        choice.background = editor::SvgBackground::Black;
                        choice.auto_black = true;
                    } else {
                        choice.background = editor::SvgBackground::White;
                        choice.auto_black = false;
                    }
                } else if format != "jpeg" && choice.auto_black {
                    choice.background = editor::SvgBackground::Transparent;
                    choice.auto_black = false;
                }
            }
        }
        Task::none()
    }

    pub(super) fn export(&mut self) -> Task<Message> {
        let Some(shown) = self.shown() else {
            return Task::none();
        };
        let format = match self.items[self.current].source {
            Source::Svg => "png",
            Source::Raster(_) if !shown.is_editable() => {
                self.notice = Some(crate::fl!("image-cannot-export-animation"));
                return Task::none();
            }
            Source::Raster(format) => editor::default_format_choice(format, false),
        };
        let (has_svg, default_size, custom_w, custom_h) =
            if let Some(svg) = shown.image.svg.as_ref() {
                let (w, h) = svg.size();
                (
                    true,
                    "2",
                    ((w * 2.0).ceil().max(1.0) as u32).to_string(),
                    ((h * 2.0).ceil().max(1.0) as u32).to_string(),
                )
            } else {
                (false, editor::SVG_SIZES[0].0, String::new(), String::new())
            };
        let choice = self.export_choice.get_or_insert_with(|| {
            default_export_choice(format, default_size, custom_w.clone(), custom_h.clone())
        });
        if has_svg && (choice.custom_width.is_empty() || choice.custom_height.is_empty()) {
            choice.custom_width = custom_w;
            choice.custom_height = custom_h;
        }
        choice.open = true;
        Task::none()
    }

    /// Opens the save dialog, suggesting a name with the chosen format's
    /// extension, or `name` in `folder` when choosing again.
    pub(super) fn open_export_dialog(
        &mut self,
        name: Option<String>,
        folder: Option<PathBuf>,
    ) -> Task<Message> {
        let format = self
            .export_choice
            .as_ref()
            .map_or("png", |choice| choice.format.as_str());
        let name = name.unwrap_or_else(|| {
            if self.is_svg()
                && let Some(choice) = &self.export_choice
            {
                let custom = if choice.size == "custom" {
                    choice
                        .custom_width
                        .parse::<u32>()
                        .ok()
                        .zip(choice.custom_height.parse::<u32>().ok())
                } else {
                    None
                };
                editor::svg_export_name(
                    &self.items[self.current].path,
                    format,
                    &choice.size,
                    custom,
                )
            } else {
                editor::export_name(&self.items[self.current].path, format)
            }
        });
        let index = self.current;
        let load = self.items[index].load;
        self.export_picker_open += 1;
        // Cancel any in-flight live reload so it cannot race with the native
        // save picker and replace `item.load` before Save returns.
        if self.live_reload_in_flight {
            self.live_reload_generation = self.live_reload_generation.wrapping_add(1).max(1);
            self.live_reload_in_flight = false;
        }
        Task::perform(
            dialog::save_file_with_menus(crate::fl!("export-title"), name, folder, Vec::new()),
            move |result| Message::ExportTargetFor(index, load, result),
        )
    }

    pub(super) fn run_export(&mut self, pending: PendingExport) -> Task<Message> {
        let index = self.current;
        if let Some(svg) = self.shown().and_then(|shown| shown.image.svg.clone()) {
            let original = self.items[index].path.clone();
            if replaces_svg(&pending.path, &original) {
                let err = SVG_REPLACE_NOTICE.to_owned();
                self.notice = Some(err.clone());
                self.exports_running += 1;
                return Task::done(Message::Exported(index, None, Err(err)));
            }
            let bg = pending
                .svg_background
                .unwrap_or(editor::SvgBackground::Transparent);
            let frame = LatestFrame::svg(
                svg,
                pending.scale.unwrap_or(1.),
                pending.exact_size,
                bg.rgb(),
            );
            if self.markup().is_some_and(Markup::has_content) {
                return self
                    .export_marked(
                        Some(PendingExport {
                            svg_background: Some(bg),
                            ..pending
                        }),
                        frame,
                        None,
                    )
                    .unwrap_or_else(Task::none);
            }
            let PendingExport { path, format, .. } = pending;
            self.exports_running += 1;
            return Task::perform(
                spawn(move || {
                    let frame = frame.draw()?;
                    let matte = bg.rgb().unwrap_or([255; 3]);
                    editor::export_with_matte(&original, &frame, &path, format, matte)
                        .map(|()| path)
                }),
                move |result| {
                    Message::Exported(
                        index,
                        None,
                        result.unwrap_or_else(|_| Err(crate::fl!("export-stopped"))),
                    )
                },
            );
        }
        // With the latest edit, even one whose full-size image is still
        // being drawn.
        let Some(shown) = self.shown() else {
            return Task::none();
        };
        let Some(frame) = shown.latest_frame() else {
            return Task::none();
        };
        let generation = shown.editor.as_ref().map(|editor| editor.generation);
        let revision = shown.image.revision.clone();
        if self.markup().is_some_and(Markup::has_content) {
            return self
                .export_marked(Some(pending), frame, generation)
                .unwrap_or_else(Task::none);
        }
        let original = self.items[index].path.clone();
        let PendingExport { path, format, .. } = pending;
        self.exports_running += 1;
        Task::perform(
            spawn(move || {
                let frame = frame.draw()?;
                editor::export_revision(&original, &frame, &path, format, revision.as_ref())
                    .map(|()| path)
            }),
            move |result| {
                Message::Exported(
                    index,
                    generation,
                    result.unwrap_or_else(|_| Err(crate::fl!("export-stopped"))),
                )
            },
        )
    }

    pub(super) fn exported(
        &mut self,
        index: usize,
        generation: Option<u64>,
        result: Result<PathBuf, String>,
    ) {
        if let Ok(path) = &result
            && let Some(item) = self.items.get_mut(index)
        {
            let same = crate::saving::same_file(path, &item.path);
            let mut photo_saved = false;
            if let Some(generation) = generation
                && let ItemState::Loaded(shown) = &mut item.state
                && let Some(editor) = &mut shown.editor
            {
                shown.exported_generation = shown.exported_generation.max(generation);
                if same {
                    editor.saved(generation, None);
                    item.save_failed = false;
                    photo_saved = editor.is_saved();
                }
            }
            if same {
                if let Some(file) = self.shared_files.get_mut(&index) {
                    file.publish(());
                }
                if photo_saved
                    && self
                        .save_failed_notice
                        .as_ref()
                        .is_some_and(|(failed_path, _)| *failed_path == item.path)
                {
                    self.save_failed_notice = None;
                }
                if self.unsaved().next().is_none() && self.pending_edits.is_empty() {
                    self.flushing = false;
                }
            }
        }
        self.notice = Some(match result {
            Ok(path) => crate::fl!("export-done", path = path.display().to_string()),
            Err(error) => error,
        });
    }

    /// Prints the image shown as export would write it, with its edits
    /// and any markup; an animation prints the frame shown.
    pub(super) fn print(&mut self) -> Task<Message> {
        let commit = self
            .with_markup(|window, _| window.commit_markup_typing().0)
            .unwrap_or_else(Task::none);
        let Some((page, title)) = self.printed_page() else {
            return commit;
        };
        let print = Task::perform(
            async move { crate::print::print_page(page.await?, title).await },
            Message::PrintFinished,
        );
        Task::batch([commit, print])
    }

    /// The image shown as a printed page, as export would write it, with
    /// its edits and any markup, and for an animation the frame shown;
    /// with the name the print queue shows.
    pub fn printed_page(
        &self,
    ) -> Option<(
        iced::futures::future::BoxFuture<'static, Result<crate::print::Page, String>>,
        String,
    )> {
        use iced::futures::FutureExt;
        let shown = self.shown()?;
        let title = self.items[self.current]
            .path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        if let Some(svg) = shown.image.svg.clone() {
            let (width, height) = svg.size();
            // Fine enough for paper, short of a picture too large to draw.
            let scale =
                crate::print::DOTS_PER_PIXEL.min(PRINTED_SVG_SIDE / width.max(height).max(1.0));
            let frame = LatestFrame::svg(svg, scale, None, None);
            let marked = self.marked_frame(self.current, frame, crate::fl!("print-stopped"));
            let page = async move {
                let frame = marked.await?;
                Ok(crate::print::picture_page(frame, width, height))
            };
            return Some((page.boxed(), title));
        }
        let frame = self.printed_frame()?;
        let marked = self.marked_frame(self.current, frame, crate::fl!("print-stopped"));
        let page = async move {
            let frame = marked.await?;
            let (width, height) = (frame.width as f32, frame.height as f32);
            Ok(crate::print::picture_page(frame, width, height))
        };
        Some((page.boxed(), title))
    }

    /// The image shown, with every edit, even one whose full-size image
    /// is still being drawn; for an animation, the frame shown.
    pub(super) fn printed_frame(&self) -> Option<LatestFrame> {
        self.printed_frame_at(self.current)
    }

    pub(super) fn printed_frame_at(&self, index: usize) -> Option<LatestFrame> {
        let shown = self.item_shown(index)?;
        if let Some(svg) = shown.image.svg.clone() {
            let (w, h) = svg.size();
            let limit = prev_image::svg::MAX_EXPORT_SIDE;
            let scale = 2f32.min(limit as f32 / w.max(h));
            let size = |side: f32| ((side * scale).ceil() as u32).clamp(1, limit);
            return Some(LatestFrame::Svg {
                svg,
                size: (size(w), size(h)),
                background: None,
            });
        }
        let frame_index = if index == self.current { self.frame } else { 0 };
        if shown.image.frames.len() > 1
            && let Some((
                Handle::Rgba {
                    width,
                    height,
                    pixels,
                    ..
                },
                _,
            )) = shown.image.frames.get(frame_index)
        {
            return Some(LatestFrame::Drawn(Arc::new(Frame {
                width: *width,
                height: *height,
                pixels: pixels.to_vec(),
                delay: Duration::ZERO,
            })));
        }
        shown.latest_frame()
    }
}

#[cfg(test)]
mod export_sync_tests {
    use super::*;

    #[test]
    fn exporting_over_original_notifies_sibling_tab_and_clears_save_failure() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("photo.png");
        image::RgbaImage::from_pixel(16, 16, image::Rgba([20, 40, 60, 255]))
            .save(&path)
            .unwrap();
        let source = Source::Raster(prev_image::ImageFormat::Png);
        let (mut owner, _) = ImageWindow::open(vec![(path.clone(), source)]);
        let _ = owner.update(Message::Loaded(0, owner.items[0].load, load(&path, source)));
        let (mut peer, _) = ImageWindow::open(vec![(path.clone(), source)]);
        let _ = peer.update(Message::Loaded(0, peer.items[0].load, load(&path, source)));
        assert!(peer.share_edits_with(&mut owner, &path));

        let _ = owner.update(Message::Edit(Edit::RotateRight));
        let _ = owner.update(Message::Saved(0, 1, Err("disk full".into())));
        assert!(owner.save_failed_notice.is_some());

        let _ = owner.update(Message::Exported(0, Some(1), Ok(path.clone())));
        assert!(owner.save_failed_notice.is_none());
        let _ = owner.sync_saved_photos();
        assert!(
            peer.sync_saved_photos().is_some(),
            "sibling tab must reload after export overwrites the original"
        );
    }
}
