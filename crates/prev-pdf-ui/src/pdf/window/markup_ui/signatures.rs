use super::{column, *};

impl PdfWindow {
    pub(super) fn signature_menu(&self) -> Vec<Entry<Message>> {
        let mut entries = Vec::new();
        if self.signatures.is_empty() {
            entries.push(Entry::note(crate::fl!("signature-menu-empty")));
        }
        for (index, loaded) in self.signatures.iter().enumerate() {
            entries.push(
                Entry::picture(
                    loaded.handle.clone(),
                    &loaded.signature.description,
                    Message::PlaceSignature(index),
                )
                .action(
                    Icon::Delete,
                    crate::fl!("signature-delete"),
                    Message::RemoveSignature(index),
                ),
            );
        }
        entries.push(Entry::divider());
        entries.push(
            Entry::item(crate::fl!("signature-create"), Message::NewSignature).icon(Icon::Add),
        );
        if !self.image_mode {
            use crate::pdf::markup::QuickStamp;
            entries.push(Entry::divider());
            entries.push(Entry::heading(crate::fl!("stamp-title")));
            for (stamp, icon, label) in [
                (QuickStamp::Check, Icon::Check, crate::fl!("stamp-check")),
                (QuickStamp::Cross, Icon::Close, crate::fl!("stamp-cross")),
                (
                    QuickStamp::Date,
                    Icon::CalendarToday,
                    crate::fl!("stamp-date"),
                ),
            ] {
                entries.push(
                    Entry::item(label, edit(EditMessage::SetTool(Tool::Stamp(stamp)))).icon(icon),
                );
            }
        }
        entries
    }

    pub(in crate::pdf::window) fn signature_dialog_view<'a>(
        &'a self,
        base: Element<'a, Message>,
    ) -> Element<'a, Message> {
        let Some(dialog) = &self.signature_dialog else {
            return base;
        };
        let tab = |label: &'a str, which: SignatureTab| component::Tab {
            label,
            icon: None,
            selected: dialog.tab == which,
            on_press: Message::SignatureTab(which),
        };
        let white_card = |_: &Theme| iced::widget::container::Style {
            background: Some(Color::WHITE.into()),
            border: iced::border::rounded(shape::MEDIUM),
            ..Default::default()
        };
        let surface: Element<'a, Message> = match dialog.tab {
            SignatureTab::Draw => column![
                signature_pad(&dialog.strokes, PAD, Message::SignatureStroke)
                    .scale(self.device_scale)
                    .pen(dialog.pen_width, dialog.ink),
                ui::aligned(
                    ui::styled(crate::fl!("signature-draw-hint"), Type::BodySmall)
                        .style(style::on_surface_variant)
                ),
                pen_controls(dialog, true),
            ]
            .spacing(8)
            .into(),
            SignatureTab::Type => column![
                component::text_field(
                    &dialog.text.your_name,
                    &dialog.typed,
                    Backdrop::ContainerHigh,
                    |input| input.on_input(Message::SignatureText)
                ),
                container(
                    text(if dialog.typed.is_empty() {
                        dialog.text.your_name.clone()
                    } else {
                        dialog.typed.clone()
                    })
                    .font(crate::pdf::signature::FONT)
                    .size(48)
                    .color(if dialog.typed.is_empty() {
                        Color::from_rgb(0.7, 0.7, 0.7)
                    } else {
                        Color::from_rgb8(dialog.ink[0], dialog.ink[1], dialog.ink[2])
                    })
                    .wrapping(text::Wrapping::None)
                )
                .center_x(Fill)
                .center_y(110)
                .clip(true)
                .style(white_card),
                pen_controls(dialog, false),
            ]
            .spacing(8)
            .width(PAD.width)
            .into(),
            SignatureTab::Image => {
                let preview: Element<'a, Message> = match &dialog.image {
                    Some((_, handle)) => image(handle.clone())
                        .content_fit(iced::ContentFit::Contain)
                        .height(120)
                        .into(),
                    None => ui::aligned(
                        ui::styled(crate::fl!("signature-image-hint"), Type::BodyMedium).style(
                            |_| iced::widget::text::Style {
                                color: Some(Color::from_rgb(0.4, 0.4, 0.4)),
                            },
                        ),
                    ),
                };
                column![
                    container(preview)
                        .center_x(PAD.width)
                        .center_y(PAD.height)
                        .style(white_card),
                    ui::with_icon(
                        ButtonKind::Tonal,
                        Icon::Upload,
                        crate::fl!("signature-choose-image"),
                    )
                    .on_press(Message::ChooseSignatureImage),
                ]
                .spacing(8)
                .into()
            }
        };
        let mut body = column![
            ui::styled(crate::fl!("signature-dialog-title"), Type::HeadlineSmall),
            component::tabs(vec![
                tab(&dialog.text.draw, SignatureTab::Draw),
                tab(&dialog.text.type_, SignatureTab::Type),
                tab(&dialog.text.image, SignatureTab::Image),
            ]),
            surface,
            component::text_field(
                &dialog.text.description,
                &dialog.description,
                Backdrop::ContainerHigh,
                |input| input.on_input(Message::SignatureDescription)
            ),
        ]
        .spacing(16)
        .width(PAD.width);
        if let Some(error) = &dialog.error {
            body = body.push(ui::aligned(
                ui::styled(error.as_str(), Type::BodyMedium).style(style::error_text),
            ));
        }
        body = body.push(
            row![
                ui::button(ButtonKind::Text, crate::fl!("signature-clear"))
                    .on_press(Message::ClearSignature),
                space::horizontal(),
                ui::button(ButtonKind::Text, crate::fl!("common-cancel"))
                    .on_press(Message::CancelSignature),
                ui::button(ButtonKind::Filled, crate::fl!("common-save"))
                    .on_press_maybe((!dialog.saving).then_some(Message::SaveSignature)),
            ]
            .spacing(8),
        );
        let card = container(body).padding(24).style(style::dialog);
        stack![
            base,
            iced::widget::opaque(container(card).center(Fill).style(style::scrim))
        ]
        .into()
    }
}

/// Ink swatches and, for drawing, a pen width slider.
fn pen_controls<'a>(dialog: &SignatureDialog, width: bool) -> Element<'a, Message> {
    let inks = row(signature::INKS.iter().map(|(ink, _)| {
        component::swatch(
            Some(Color::from_rgb8(ink[0], ink[1], ink[2])),
            dialog.ink == *ink,
            Message::SignatureInk(*ink),
        )
    }))
    .spacing(2)
    .align_y(Center);
    let mut controls = crate::line![
        ui::styled(crate::fl!("signature-ink"), Type::LabelLarge).style(style::on_surface_variant),
        inks
    ]
    .spacing(8)
    .align_y(Center);
    if width {
        let backdrop = |theme: &Theme, status| {
            style::slider(Backdrop::ContainerHigh.color(&Scheme::of(theme)))(theme, status)
        };
        controls = controls.push(space::horizontal()).push(
            row![
                ui::styled(crate::fl!("signature-thickness"), Type::LabelLarge)
                    .style(style::on_surface_variant),
                iced::widget::slider(
                    signature::PEN_WIDTHS,
                    dialog.pen_width,
                    Message::SignaturePenWidth
                )
                .step(0.5_f32)
                .width(120)
                .height(style::SLIDER_HEIGHT)
                .style(backdrop),
            ]
            .spacing(8)
            .align_y(Center),
        );
    }
    controls.width(PAD.width).into()
}

pub(super) fn load_signatures() -> Task<Message> {
    Task::perform(
        spawn(|| {
            let Some(store) = SignatureStore::default_location() else {
                return Vec::new();
            };
            store
                .list()
                .into_iter()
                .filter_map(|signature| {
                    let png = store.read(&signature).ok()?;
                    let bitmap = signature::decode(&png)?;
                    Some(LoadedSignature {
                        handle: ImageHandle::from_bytes(png),
                        bitmap: Arc::new(bitmap),
                        signature,
                    })
                })
                .collect()
        }),
        |result| Message::SignaturesLoaded(result.unwrap_or_default()),
    )
}
