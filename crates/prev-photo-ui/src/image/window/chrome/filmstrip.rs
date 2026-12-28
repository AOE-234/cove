use super::super::types::Copying;
use super::{column, *};
use crate::ui::reading::reading_scroll::{self, Kind};
use std::sync::Arc;

impl ImageWindow {
    pub(in super::super) fn filmstrip_over<'a>(
        &'a self,
        canvas: Element<'a, Message>,
    ) -> Element<'a, Message> {
        stack![
            canvas,
            mouse_area(bar::frame::full_layer()).on_press(Message::ToggleSidebar),
            iced::widget::opaque(
                container(self.sidebar_view())
                    .width(132)
                    .height(Fill)
                    .style(bar::menu_surface),
            ),
        ]
        .into()
    }

    pub(in super::super) fn sidebar_view(&self) -> Element<'_, Message> {
        let entries = self.order.iter().map(|&index| {
            let item = &self.items[index];
            let key = (
                index,
                item.load,
                &item.path,
                item.size,
                item.source == Source::Svg,
                item.thumbnail.as_ref().map(|h| h.id()),
                index == self.current,
                ui::component::tooltips_suppressed(),
            );
            let row = container(iced::widget::lazy(
                key,
                move |key| -> Element<'static, Message> {
                    let (width, height) = item.size.map_or((98., 73.5), |(w, h)| {
                        let scale = 98. / w.max(h).max(1) as f32;
                        (w as f32 * scale, h as f32 * scale)
                    });
                    let picture: Element<'_, Message> = if let Some(handle) = &item.thumbnail {
                        image(handle.clone())
                            .width(width)
                            .height(height)
                            .border_radius(3)
                            .into()
                    } else {
                        space().width(width).height(height).into()
                    };
                    let picture = if item.source == Source::Svg {
                        stack![
                            canvas(Check {
                                tile: 8.,
                                swatch: false,
                                ring: false,
                            })
                            .width(width)
                            .height(height),
                            picture
                        ]
                        .into()
                    } else {
                        picture
                    };
                    let current = index == self.current;
                    let framed = container(picture).style(move |theme| {
                        let color = if current {
                            bar::accent(theme)
                        } else {
                            Color::BLACK.scale_alpha(0.18)
                        };
                        container::Style::default()
                            .border(
                                iced::border::rounded(3)
                                    .width(if current { 2. } else { 0.5 })
                                    .color(color),
                            )
                            .shadow(iced::Shadow {
                                color: Color::BLACK.scale_alpha(0.14),
                                offset: iced::Vector::new(0., 1.),
                                blur_radius: 3.,
                            })
                    });
                    let stem = item
                        .path
                        .file_stem()
                        .and_then(|name| name.to_str())
                        .unwrap_or_default();
                    let font = if current {
                        bar::name_font()
                    } else {
                        ui::font::TEXT
                    };
                    let name = bar::fit_name(stem, |name| {
                        doc::measure(name, FILMSTRIP_NAME_SIZE, font) <= 98.
                    });
                    let shortened = name != stem;
                    let label = text(name)
                        .size(FILMSTRIP_NAME_SIZE)
                        .font(font)
                        .wrapping(text::Wrapping::None)
                        .style(move |theme| text::Style {
                            color: Some(if current {
                                doc::link(theme)
                            } else {
                                bar::ink(theme)
                            }),
                        });
                    let face = container(column![framed, label].align_x(Center).spacing(4))
                        .center_x(Fill)
                        .padding(iced::Padding {
                            top: 7.,
                            right: 7.,
                            bottom: 4.,
                            left: 7.,
                        })
                        .style(move |theme| {
                            let (background, border) = if current {
                                bar::picked_row(theme)
                            } else {
                                Default::default()
                            };
                            container::Style {
                                background,
                                border,
                                ..Default::default()
                            }
                        });
                    let entry = mouse_area(face)
                        .on_press(Message::SidebarPressed(index))
                        .interaction(iced::mouse::Interaction::Pointer);
                    let entry = doc::on_context(entry.into(), move |at| {
                        Message::FilmstripContext(Some((index, at)))
                    });
                    let entry = if shortened && !key.7 {
                        let name = item.path.file_name().unwrap_or_default().to_string_lossy();
                        bar::file_reveal(entry, name.into_owned(), None, bar::FilePlacement::Beside)
                    } else {
                        entry
                    };
                    Element::new(ui::bound::Bound::new((index, item.load), entry))
                },
            ))
            .width(Fill);
            iced::widget::sensor(row)
                .key(index)
                .anticipate(1400.)
                .on_show(move |_| Message::FilmstripRow(index, true))
                .on_hide(Message::FilmstripRow(index, false))
                .into()
        });
        // The divider takes its point from the gap beside the pictures.
        let gap = iced::Padding::new(10.).right(10. - bar::frame::SIDEBAR_DIVIDER);
        let list = mouse_area(column(entries).spacing(6).padding(gap).width(Fill))
            .on_move(Message::SidebarMoved)
            .on_release(Message::SidebarReleased);
        let scroll = reading_scroll::decorate(
            reading_scroll::scroll(list, Kind::Sidebar)
                .id(self.sidebar_id.clone())
                .height(Fill),
            Kind::Sidebar,
        );
        let target = self
            .chrome
            .filmstrip_context
            .filter(|(index, _)| *index < self.items.len());
        doc::context_overlay(
            scroll,
            target.map(|(_, at)| at),
            || self.filmstrip_context_menu(target.map(|(index, _)| index)),
            Message::FilmstripContext(None),
        )
    }

    pub(super) fn copy_image_at(&mut self, index: usize) -> Task<Message> {
        self.chrome.context = None;
        self.chrome.filmstrip_context = None;
        if index >= self.items.len()
            || self.item_is_early_preview(index)
            || self.refuses_picture(index)
        {
            return Task::none();
        }
        let commit = if index == self.current {
            self.cancel_crop();
            self.settle_edits()
        } else {
            Task::none()
        };
        let copying = Copying {
            path: self
                .item_matches_clean_disk_file(index)
                .then(|| self.items[index].path.clone()),
            turn: crate::paste::CopyTurn::begin(),
            _under_way: self.copies.begin(),
        };
        let png = |frame: prev_image::decode::Frame| {
            crate::paste::png_bytes(frame.width, frame.height, &frame.pixels).map(Arc::from)
        };
        let stopped = || Err(crate::fl!("image-loading-stopped"));
        let drawn = if let Some(svg) = self
            .item_shown(index)
            .and_then(|shown| shown.image.svg.clone())
            .filter(|_| !self.item_is_marked(index))
        {
            Task::perform(
                spawn(move || {
                    let (w, h) = svg.size();
                    let max_side = w.max(h).max(1.0);
                    let scale = 2.0f32.min(4096.0 / max_side);
                    svg.render(scale)
                        .map_err(|error| crate::i18n::Describe::describe(&error))
                        .and_then(png)
                }),
                move |result| Message::Copied(copying, result.unwrap_or_else(|_| stopped())),
            )
        } else if let Some(frame) = self.printed_frame_at(index) {
            let drawn = self.marked_frame(index, frame, crate::fl!("image-loading-stopped"));
            Task::perform(
                async move {
                    let frame = drawn.await?;
                    spawn(move || png(frame))
                        .await
                        .unwrap_or_else(|_| stopped())
                },
                move |result| Message::Copied(copying, result),
            )
        } else {
            Task::none()
        };
        Task::batch([commit, drawn])
    }

    fn filmstrip_context_menu<'a>(&self, target: Option<usize>) -> Element<'a, Message> {
        let Some(target) = target.filter(|&index| index < self.items.len()) else {
            return doc::menu(column![]);
        };
        use bar::context_menu::command;
        let mut menu = column![command(
            Icon::FolderOpen,
            crate::fl!("reading-reveal-file"),
            Message::FilmstripReveal(target),
        )];
        // An SVG copies as a PNG at twice its size, named as on its page.
        menu = menu.push(doc::menu_row(
            Icon::ContentCopy,
            if self.item_is_svg(target) {
                crate::fl!("svg-copy-png")
            } else {
                crate::fl!("reading-copy-image")
            },
            "",
            (!self.item_is_early_preview(target) && self.item_shown(target).is_some())
                .then_some(Message::FilmstripCopyImage(target)),
        ));
        let editable = (self.item_editable(target) && !self.item_is_marked(target))
            || (target == self.current && self.can_queue_turn(target));
        if !self.item_is_svg(target) && editable {
            let turn = |icon, label: String, edit| {
                command(icon, label, Message::FilmstripEdit(target, edit))
            };
            menu = menu
                .push(doc::divider())
                .push(turn(
                    Icon::RotateLeft,
                    crate::fl!("reading-rotate-left"),
                    Edit::RotateLeft,
                ))
                .push(turn(
                    Icon::RotateRight,
                    crate::fl!("reading-rotate-right"),
                    Edit::RotateRight,
                ));
        }
        doc::menu(menu)
    }
}
