use super::*;

fn grab_pill<'a>(face: Element<'a, Message>, radius: f32, selected: bool) -> Element<'a, Message> {
    iced::widget::mouse_area(container(face).style(move |theme| {
        container::Style::default().border(
            iced::border::rounded(radius)
                .width(if selected { 1.75 } else { 0.0 })
                .color(bar::accent(theme)),
        )
    }))
    .interaction(mouse::Interaction::Grab)
    .into()
}

fn card_rows<'a>(
    rows: &[Vec<CardBox>],
    align_center: bool,
    mut build: impl FnMut(CardBox) -> Element<'a, Message>,
) -> Column<'a, Message> {
    Column::with_children(rows.iter().map(|cards| {
        let mut row = Row::with_children(cards.iter().copied().map(&mut build)).spacing(CARD_GAP);
        if align_center {
            row = row.align_y(Center);
        }
        row.into()
    }))
    .spacing(CARD_GAP)
}

impl PdfWindow {
    pub(in crate::pdf::window) fn visible_on_strip(&self, item: Item, width: f32) -> bool {
        self.markup_bar
            && self.markup_layout.items.contains(&item)
            && Fit::new(&self.markup_layout, width)
                .slots
                .iter()
                .any(|slot| slot.item == item)
    }

    pub(in crate::pdf::window) fn arranging_markup<'a>(
        &'a self,
        viewer: &'a PdfViewer,
    ) -> Element<'a, Message> {
        let state = self.customizing.as_ref().unwrap();
        responsive(move |size| {
            let fit = Fit::new(&self.markup_layout, size.width);
            let drag = state.active_drag();
            let dragging_item = drag.and_then(|d| d.item).map(Action::on_strip);
            let over_strip = drag.is_some_and(|d| matches!(d.target, Target::Strip { .. }));
            let removing_item = drag
                .filter(|d| d.target == Target::Tray)
                .and_then(|d| d.item)
                .map(|item| self.tool_name(item));
            let selected = state
                .selected
                .filter(|_| state.strip_selected)
                .map(Action::on_strip);
            let slot_pill = |slot: Slot, docked: bool, radius: f32| {
                let face = capsules::strip_preview(
                    self,
                    slot.item,
                    viewer,
                    fit.named,
                    slot.compact,
                    docked,
                    slot.width,
                );
                grab_pill(face, radius, selected == Some(slot.item))
            };
            // 1. Live 40 pt markup strip at the top (y = 0..40)
            let mut strip = Row::new()
                .align_y(Center)
                .push(self.strip_pointers(viewer, false));
            let mut slot_iter = fit.slots.iter().enumerate().peekable();
            while let Some((index, &slot)) = slot_iter.next() {
                if index > 0 {
                    strip = strip.push(space().width(2.0));
                }
                if slot.item.parent().is_none()
                    && slot_iter.peek().is_some_and(|(_, next)| next.docked)
                {
                    let mut group = Row::new()
                        .align_y(Center)
                        .spacing(1)
                        .push(slot_pill(slot, false, 8.0));
                    while slot_iter.peek().is_some_and(|(_, next)| next.docked) {
                        let (_, &docked_slot) = slot_iter.next().unwrap();
                        group = group.push(slot_pill(docked_slot, true, 8.0));
                    }
                    strip = strip.push(
                        container(group)
                            .height(30.0)
                            .align_y(Center)
                            .style(|theme| capsules::outline(theme, 9.0, true)),
                    );
                } else {
                    strip = strip.push(slot_pill(slot, slot.docked, 8.5));
                }
            }
            let top = container(strip)
                .width(Fill)
                .height(HEIGHT)
                .padding(iced::Padding::default().left(centred_start(size.width, fit.span())))
                .align_y(Center)
                .style(move |theme| {
                    let mut st = bar::paper(theme);
                    if over_strip {
                        st.background = Some(
                            bar::paper(theme)
                                .background
                                .map_or(bar::accent(theme).scale_alpha(0.08), |_| {
                                    let base = Scheme::of(theme).chrome;
                                    let acc = bar::accent(theme);
                                    Color::from_rgb(
                                        base.r * 0.92 + acc.r * 0.08,
                                        base.g * 0.92 + acc.g * 0.08,
                                        base.b * 0.92 + acc.b * 0.08,
                                    )
                                })
                                .into(),
                        );
                    }
                    st
                });

            if let Some(draft) = &self.markup_customizing {
                let rect = editor_rect(size);
                return attached_sheet(top.into(), draft.view(rect.size()), rect.size(), false);
            }
            let sheet =
                SheetLayout::compute(size, state.scroll_y, state.target, &self.toolbar_favorites);
            // 2. Attached floating sheet body
            let mut body = Column::new()
                .width(sheet.inner_width)
                .push(space().height(SECTION_TOP));
            let on_either = |item| {
                self.markup_layout.items.contains(&item)
                    || self.main_has(state.target, Action::from_strip(item))
            };
            if !sheet.favorite_rows.is_empty() {
                let rows = Column::with_children(sheet.favorite_rows.iter().map(|cards| {
                    let mut row = Row::new().spacing(CARD_GAP);
                    for card in cards {
                        let Item::Favorite(id) = card.item else {
                            continue;
                        };
                        let width = card.rect.width - EDIT_W;
                        let face = card_container(
                            self.favorite_face(id, true, width - 16.),
                            width,
                            FAVORITE_H,
                            on_either(card.item),
                            dragging_item == Some(card.item),
                        );
                        let edit = favorites::small_button(
                            crate::fl!("toolbar-edit-favorite"),
                            FavoriteEvent::Edit(id),
                        );
                        row = row.push(face).push(
                            container(edit)
                                .center_x(EDIT_W - CARD_GAP)
                                .center_y(FAVORITE_H),
                        );
                    }
                    row.into()
                }))
                .spacing(CARD_GAP);
                body = body
                    .push(section_heading(crate::fl!("toolbar-favorites")))
                    .push(space().height(SECTION_GAP))
                    .push(rows)
                    .push(space().height(14.));
            }

            let tools_col = card_rows(&sheet.tool_rows, true, |card| {
                card_container(
                    capsules::card_face(self, card.item, viewer),
                    card.rect.width,
                    TOOL_CARD_H,
                    on_either(card.item),
                    dragging_item == Some(card.item),
                )
            });
            let reading = card_rows(&sheet.reading_rows, false, |card| {
                let item = Action::from_strip(card.item);
                let icon = container(item.glyph().image_at_opacity(bar::BarScale::Standard, 1.))
                    .height(21.)
                    .align_y(Center)
                    .style(|theme| container::Style::default().color(bar::ink(theme)));
                let face = Column::new()
                    .align_x(Center)
                    .spacing(2.)
                    .push(icon)
                    .push(text(item.label()).size(11.).wrapping(text::Wrapping::None));
                card_container(
                    face.into(),
                    card.rect.width,
                    READING_H,
                    on_either(card.item),
                    dragging_item == Some(card.item),
                )
            });
            let groups_col = Column::with_children(sheet.setting_rows.iter().map(|group_row| {
                Row::with_children(group_row.iter().map(|group| {
                    let mark = Mark::from_item(group.tool).unwrap();
                    let caption = container(
                        Row::new()
                            .spacing(5)
                            .align_y(Center)
                            .push(
                                container(mark.glyph().image())
                                    .max_width(12.0)
                                    .max_height(12.0),
                            )
                            .push(
                                text(mark.label())
                                    .size(11)
                                    .font(semibold())
                                    .style(hint_style),
                            ),
                    )
                    .height(GROUP_CAPTION_H)
                    .align_y(Center);
                    let card_rows_col = card_rows(&group.rows, true, |card| {
                        setting_card(
                            self,
                            viewer,
                            card.item,
                            card.rect.width,
                            on_either(card.item),
                            dragging_item == Some(card.item),
                        )
                    });
                    Column::new()
                        .width(group.width)
                        .push(caption)
                        .push(space().height(GROUP_CAPTION_GAP))
                        .push(card_rows_col)
                        .into()
                }))
                .spacing(GROUP_GAP_X)
                .align_y(Alignment::Start)
                .into()
            }))
            .spacing(GROUP_GAP_Y);

            body = body
                .push(section_heading(crate::fl!("markup-section-tools")))
                .push(space().height(SECTION_GAP))
                .push(tools_col)
                .push(space().height(14.))
                .push(section_heading(crate::fl!("toolbar-reading-tools")))
                .push(space().height(SECTION_GAP))
                .push(reading)
                .push(space().height(14.0))
                .push(section_heading(crate::fl!("markup-section-tool-settings")))
                .push(space().height(SECTION_GAP))
                .push(groups_col)
                // Default set drag well
                .push(space().height(DEFAULT_RULE_TOP))
                .push(crate::pdf::window::tips::rule())
                .push(space().height(DEFAULT_CAPTION_TOP))
                .push(
                    container(
                        text(crate::fl!("markup-default-set"))
                            .size(11.5)
                            .style(hint_style),
                    )
                    .height(DEFAULT_CAPTION_H)
                    .align_y(Center),
                )
                .push(space().height(DEFAULT_WELL_GAP))
                .push(default_set_well(viewer, sheet.inner_width))
                .push(space().height(BODY_BOTTOM_PAD));

            let body_padded = container(body).padding([0.0, PAD_X]).width(Fill);
            let body_view: Element<'_, Message> =
                if sheet.body_content_height > sheet.body_rect.height + 1.0 {
                    crate::pdf::window::reading_scroll::decorate(
                        menu_scroll(body_padded)
                            .id("toolbar-catalog")
                            .height(sheet.body_rect.height)
                            .width(Fill)
                            .on_scroll(|vp| {
                                Message::Customize(Customize::Scroll(vp.absolute_offset().y))
                            }),
                        crate::pdf::window::reading_scroll::Kind::Menu,
                    )
                } else {
                    container(body_padded)
                        .height(sheet.body_rect.height)
                        .width(Fill)
                        .clip(true)
                        .into()
                };

            let highlight_remove = removing_item.is_some();
            let header = sheet_header(self, state, removing_item, sheet.sheet_rect.width);
            let footer = sheet_footer(
                !self.main_standard(state.target) || self.markup_layout != MarkupBar::default(),
            );
            let contents = Column::new()
                .push(header)
                .push(crate::pdf::window::tips::rule())
                .push(body_view)
                .push(crate::pdf::window::tips::rule())
                .push(footer);
            attached_sheet(
                top.into(),
                contents.into(),
                sheet.sheet_rect.size(),
                highlight_remove,
            )
        })
        .width(Fill)
        .height(Fill)
        .into()
    }
}
