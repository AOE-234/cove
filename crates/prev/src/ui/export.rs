//! The toolbar's export button, a menu to export or print, in every
//! window; and the export dialog of the image and Markdown windows: the
//! format, the JPEG quality and, where it applies, the size, before the
//! save dialog. It looks like the PDF window's export dialog.

use crate::{column, row};
use iced::widget::{container, space, text_input};
use iced::{Center, Element, Fill};

use super::button::{Kind, Size as ButtonSize};
use super::dropdown::{self, Entry};
use super::{Icon, Type, component, style};
use crate::image::editor::{self, SvgBackground};

/// The export button: a menu of `export` and `print`, lit in the tonal
/// button's colors as the window's main action, open while `open` and
/// asking to open or close with `on_toggle`. While neither can be done,
/// the button is dimmed.
pub fn menu<'a, Message: Clone + 'a>(
    tip: String,
    export: Option<Message>,
    print: Option<Message>,
    open: bool,
    on_toggle: impl Fn(bool) -> Message + Send + Sync + 'static,
) -> Element<'a, Message> {
    let mut items = Vec::new();
    if let Some(export) = export {
        items.push(Entry::item(crate::fl!("export-menu-export"), export).icon(Icon::FileExport));
    }
    if let Some(print) = print {
        items.push(Entry::item(crate::fl!("export-menu-print"), print).icon(Icon::Print));
    }
    if items.is_empty() {
        return component::tip(super::icon_button(Icon::FileExport).kind(Kind::Tonal), tip);
    }
    dropdown::icon_menu(Icon::FileExport, items)
        .size(ButtonSize::Small)
        .selected(true)
        .tip(tip)
        .open(open, on_toggle)
        .into()
}

/// Sizes to pick from: (choice id, scale), the one chosen, and a note
/// under them, such as the size in pixels.
pub struct Sizes<'a> {
    pub options: &'static [(&'static str, f32)],
    pub chosen: &'a str,
    pub note: String,
}

/// Extra controls shown in the Export dialog for SVG drawings: custom W×H
/// pixel dimensions, aspect-ratio lock, and background fill selection.
pub struct SvgOptions<'a, Message> {
    pub custom_width: &'a str,
    pub custom_height: &'a str,
    pub lock_aspect: bool,
    pub background: SvgBackground,
    pub auto_black_note: bool,
    pub limit_warning: Option<&'a str>,
    pub can_choose: bool,
    pub on_custom_width: fn(String) -> Message,
    pub on_custom_height: fn(String) -> Message,
    pub on_toggle_lock: Message,
    pub on_background: fn(&'static str) -> Message,
}

/// What the dialog shows and the messages its choices send.
pub struct Dialog<'a, Message> {
    pub format: &'a str,
    pub quality: &'a str,
    pub sizes: Option<Sizes<'a>>,
    pub svg: Option<SvgOptions<'a, Message>>,
    pub on_format: fn(&'static str) -> Message,
    pub on_quality: fn(&'static str) -> Message,
    pub on_size: fn(&'static str) -> Message,
    pub on_cancel: Message,
    pub on_choose: Message,
}

/// `page` with the export dialog over it.
pub fn dialog<'a, Message: Clone + 'a>(
    page: Element<'a, Message>,
    dialog: Dialog<'a, Message>,
) -> Element<'a, Message> {
    let options = |options: Vec<(&'static str, String)>,
                   chosen: &str,
                   message: fn(&'static str) -> Message| {
        component::connected(
            options
                .into_iter()
                .map(|(id, label)| {
                    super::button(Kind::Tonal, label)
                        .size(ButtonSize::ExtraSmall)
                        .selected(chosen == id)
                        .on_press(message(id))
                })
                .collect(),
        )
    };
    let is_svg = dialog.svg.is_some();
    let mut body = column![
        super::styled(crate::fl!("export-title"), Type::HeadlineSmall),
        component::section(crate::fl!("export-format")),
    ]
    .spacing(12)
    .width(440);
    if is_svg {
        let svg_formats: Vec<(&'static str, String)> = editor::EXPORT_FORMATS
            .iter()
            .filter(|(id, ..)| matches!(*id, "png" | "jpeg" | "webp"))
            .map(|(id, name, _)| (*id, (*name).to_owned()))
            .collect();
        body = body.push(options(svg_formats, dialog.format, dialog.on_format));
    } else {
        // The formats in two rows, the common ones first.
        let formats: Vec<(&'static str, String)> = editor::EXPORT_FORMATS
            .iter()
            .map(|(id, name, _)| (*id, (*name).to_owned()))
            .collect();
        let (common, other) = formats.split_at(formats.len().min(5));
        body = body
            .push(options(common.to_vec(), dialog.format, dialog.on_format))
            .push(options(other.to_vec(), dialog.format, dialog.on_format));
    }
    if dialog.format == "jpeg" {
        body = body.push(component::section(crate::fl!("export-quality")));
        body = body.push(options(
            editor::JPEG_QUALITIES
                .iter()
                .map(|(id, _)| (*id, editor::quality_label(id)))
                .collect(),
            dialog.quality,
            dialog.on_quality,
        ));
    }
    if let Some(sizes) = dialog.sizes {
        body = body.push(component::section(crate::fl!("export-size")));
        let mut size_buttons: Vec<(&'static str, String)> = sizes
            .options
            .iter()
            .map(|(id, scale)| {
                let label = if is_svg {
                    format!("@{scale}x")
                } else {
                    editor::size_label(*scale)
                };
                (*id, label)
            })
            .collect();
        if is_svg {
            size_buttons.push(("custom", "Custom".to_owned()));
        }
        body = body.push(options(size_buttons, sizes.chosen, dialog.on_size));
        if let Some(svg) = &dialog.svg
            && sizes.chosen == "custom"
        {
            let lock_icon = if svg.lock_aspect {
                Icon::Link
            } else {
                Icon::LinkOff
            };
            let dims_row = row![
                text_input("Width", svg.custom_width)
                    .on_input(svg.on_custom_width)
                    .width(96)
                    .size(13),
                super::styled("×", Type::BodyMedium).style(style::on_surface_variant),
                text_input("Height", svg.custom_height)
                    .on_input(svg.on_custom_height)
                    .width(96)
                    .size(13),
                super::styled("px", Type::BodySmall).style(style::on_surface_variant),
                component::tip(
                    super::icon_button(lock_icon)
                        .kind(Kind::Tonal)
                        .size(ButtonSize::ExtraSmall)
                        .selected(svg.lock_aspect)
                        .on_press(svg.on_toggle_lock.clone()),
                    if svg.lock_aspect {
                        "Aspect ratio locked"
                    } else {
                        "Aspect ratio unlocked (fits centred)"
                    },
                ),
            ]
            .spacing(8)
            .align_y(Center);
            body = body.push(dims_row);
        }
        body = body.push(super::aligned(
            super::styled(sizes.note, Type::BodySmall).style(style::on_surface_variant),
        ));
        if let Some(warning) = dialog.svg.as_ref().and_then(|s| s.limit_warning) {
            body = body.push(super::aligned(
                super::styled(warning, Type::BodySmall).style(|theme| iced::widget::text::Style {
                    color: Some(crate::ui::reading::accent(theme)),
                }),
            ));
        }
    }
    let mut can_choose = true;
    if let Some(svg) = dialog.svg {
        can_choose = svg.can_choose;
        let is_jpeg = dialog.format == "jpeg";
        body = body.push(component::section("Background"));
        let bg_buttons = component::connected(
            SvgBackground::ALL
                .into_iter()
                .map(|bg| {
                    let disabled = is_jpeg && bg == SvgBackground::Transparent;
                    let btn = super::button(Kind::Tonal, bg.label())
                        .size(ButtonSize::ExtraSmall)
                        .selected(svg.background == bg);
                    if disabled {
                        btn
                    } else {
                        btn.on_press((svg.on_background)(bg.id()))
                    }
                })
                .collect(),
        );
        body = body.push(bg_buttons);
        if is_jpeg && svg.auto_black_note {
            body = body.push(super::aligned(
                super::styled(
                    "Black chosen so the light drawing stays visible in JPEG.",
                    Type::BodySmall,
                )
                .style(style::on_surface_variant),
            ));
        }
    }
    let choose_btn = super::button(Kind::Filled, crate::fl!("export-choose"));
    let choose_btn = if can_choose {
        choose_btn.on_press(dialog.on_choose)
    } else {
        choose_btn
    };
    body = body.push(
        row![
            space::horizontal(),
            super::button(Kind::Text, crate::fl!("common-cancel")).on_press(dialog.on_cancel),
            choose_btn,
        ]
        .spacing(8)
        .align_y(Center),
    );
    let card = container(body).padding(24).style(style::dialog);
    iced::widget::stack![
        page,
        iced::widget::opaque(
            container(super::enter::grow(card))
                .center(Fill)
                .style(style::scrim)
        )
    ]
    .into()
}
