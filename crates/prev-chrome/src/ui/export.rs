//! The toolbar's export button, a menu to export or print, in every
//! window; and the export dialog of the image and Markdown windows: the
//! format, the JPEG quality and, where it applies, the size, before the
//! save dialog. It looks like the PDF window's export dialog.

use crate::{column, row};
use iced::widget::{container, space, text_input};
use iced::{Center, Element, Fill, Shrink};

use super::button::{Kind, Size as ButtonSize};
use super::dropdown::{self, Entry};
use super::reading::switch::{self, choice};
use super::{Icon, Type, component, style};
use crate::picture_export::{self, SvgBackground};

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
#[derive(Clone)]
pub struct Sizes<'a> {
    pub options: &'static [(&'static str, f32)],
    pub chosen: &'a str,
    pub note: String,
}

/// Extra controls shown in the Export dialog for SVG drawings: custom W×H
/// pixel dimensions, aspect-ratio lock, and background fill selection.
#[derive(Clone)]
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
#[derive(Clone)]
pub struct Dialog<'a, Message> {
    pub format: &'a str,
    pub quality: &'a str,
    pub warning: Option<String>,
    pub sizes: Option<Sizes<'a>>,
    pub svg: Option<SvgOptions<'a, Message>>,
    pub on_format: fn(&'static str) -> Message,
    pub on_quality: fn(&'static str) -> Message,
    pub on_size: fn(&'static str) -> Message,
    pub on_cancel: Message,
    pub on_choose: Message,
}

/// `page` with the export dialog over it. Like the PDF's, the
/// card stays below the 54 pt bar and the window buttons, fits Cove's
/// smallest window (420 × 320) and scrolls its choices when they do not
/// fit, keeping the title and the full-height buttons in view.
pub fn dialog<'a, Message: Clone + 'a>(
    page: Element<'a, Message>,
    dialog: Dialog<'a, Message>,
) -> Element<'a, Message> {
    let can_choose = dialog.svg.as_ref().is_none_or(|svg| svg.can_choose);
    let overlay = iced::widget::responsive(move |bounds| {
        card(
            bounds,
            crate::fl!("export-title"),
            |compact| options(dialog.clone(), compact),
            dialog.on_cancel.clone(),
            (
                crate::fl!("export-choose"),
                can_choose.then(|| dialog.on_choose.clone()),
            ),
        )
    });
    iced::widget::stack![page, iced::widget::opaque(overlay)].into()
}

/// The card of every export dialog: its title, the `options` made for it
/// (told whether the window is short or narrow), and Cancel beside `choose`.
/// It keeps clear of the 54 pt bar, so neither is cut. The title
/// and the buttons keep their room; the options scroll in the rest.
pub fn card<'a, Message: Clone + 'a>(
    bounds: iced::Size,
    title: String,
    options: impl FnOnce(bool) -> iced::widget::Column<'a, Message>,
    on_cancel: Message,
    choose: (String, Option<Message>),
) -> Element<'a, Message> {
    let compact = bounds.height < 480.0 || bounds.width < 520.0;
    let (top, bottom, side) = if compact {
        (54.0 + 8.0, 10.0, 12.0)
    } else {
        (54.0 + 16.0, 24.0, 24.0)
    };
    let (pad_v, pad_h, gap) = if compact {
        (12.0, 14.0, 8.0)
    } else {
        (24.0, 24.0, 12.0)
    };
    let (title_style, title_h, action_size) = if compact {
        (Type::TitleMedium, 24.0, ButtonSize::ExtraSmall)
    } else {
        (Type::HeadlineSmall, 34.0, ButtonSize::Small)
    };
    let width = (bounds.width - 2.0 * side - 2.0 * pad_h).clamp(240.0, 440.0);
    let height = (bounds.height - top - bottom).max(160.0);
    let options_h = (height - (pad_v * 2.0 + gap * 2.0 + title_h + action_size.height())).max(60.0);
    let mut choose_btn = super::button(Kind::Filled, choose.0).size(action_size);
    if let Some(message) = choose.1 {
        choose_btn = choose_btn.on_press(message);
    }
    let actions = row![
        space::horizontal(),
        super::button(Kind::Text, crate::fl!("common-cancel"))
            .size(action_size)
            .on_press(on_cancel),
        choose_btn,
    ]
    .spacing(8)
    .align_y(Center);
    let options = container(
        component::scroll(options(compact))
            .width(Fill)
            .height(Shrink),
    )
    .max_height(options_h)
    .width(Fill);
    let body = column![super::styled(title, title_style), options, actions]
        .spacing(gap)
        .width(width);
    let card = container(body).padding([pad_v, pad_h]).style(style::dialog);
    container(card)
        .center(Fill)
        .padding(iced::Padding {
            top,
            right: side,
            bottom,
            left: side,
        })
        .style(style::scrim)
        .into()
}

fn options<'a, Message: Clone + 'a>(
    dialog: Dialog<'a, Message>,
    compact: bool,
) -> iced::widget::Column<'a, Message> {
    let choices =
        |options: &[(&'static str, String)], chosen: &str, message: fn(&'static str) -> Message| {
            options
                .iter()
                .map(|(id, label)| choice(label, chosen == *id, message(id)))
                .collect::<Vec<_>>()
        };
    let is_svg = dialog.svg.is_some();
    let mut body = column![component::section(crate::fl!("export-format"))]
        .spacing(if compact { 8 } else { 12 })
        .width(Fill);
    let formats: Vec<(&'static str, String)> = picture_export::EXPORT_FORMATS
        .iter()
        .filter(|(id, ..)| !is_svg || matches!(*id, "png" | "jpeg" | "webp"))
        .map(|(id, name, _)| (*id, (*name).to_owned()))
        .collect();
    body = body.push(switch::switch(choices(
        &formats,
        dialog.format,
        dialog.on_format,
    )));
    if dialog.format == "jpeg" {
        body = body.push(component::section(crate::fl!("export-quality")));
        let qualities: Vec<_> = picture_export::JPEG_QUALITIES
            .iter()
            .map(|(id, _)| (*id, picture_export::quality_label(id)))
            .collect();
        body = body.push(switch::switch(choices(
            &qualities,
            dialog.quality,
            dialog.on_quality,
        )));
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
                    picture_export::size_label(*scale)
                };
                (*id, label)
            })
            .collect();
        if is_svg {
            size_buttons.push(("custom", "Custom".to_owned()));
        }
        body = body.push(switch::switch(choices(
            &size_buttons,
            sizes.chosen,
            dialog.on_size,
        )));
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
    if let Some(svg) = dialog.svg {
        let is_jpeg = dialog.format == "jpeg";
        body = body.push(component::section("Background"));
        body = body.push(switch::switch(SvgBackground::ALL.map(|bg| {
            choice(
                bg.label(),
                svg.background == bg,
                (svg.on_background)(bg.id()),
            )
            .unavailable(is_jpeg && bg == SvgBackground::Transparent)
        })));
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
    if let Some(warning) = dialog.warning {
        body = body.push(super::styled(warning, Type::BodyMedium));
    }
    body
}
