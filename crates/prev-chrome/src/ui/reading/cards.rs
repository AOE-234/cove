/// What a drop card is painted with: its fill and its thin edge, its fill
/// once lit, and the soft shadow under it. The split spots at the edges are
/// the same cards, with a little more of the accent once chosen,
/// as each fills half the window.
#[derive(Debug, Clone, Copy)]
pub struct CardPaint {
    pub fill: iced::Color,
    pub lit: iced::Color,
    pub chosen_spot: iced::Color,
    pub edge: iced::Color,
    pub shadow: iced::Shadow,
}

pub fn card_paint(theme: &iced::Theme) -> CardPaint {
    use iced::Color;
    let dark = crate::ui::Scheme::of(theme).dark;
    let (fill, lit, chosen_spot, edge) = if dark {
        (
            Color::from_rgb8(0x2B, 0x2D, 0x31),
            Color::from_rgb8(0x35, 0x29, 0x27),
            Color::from_rgb8(0x3E, 0x2F, 0x2B),
            Color::from_rgb8(0x45, 0x48, 0x52),
        )
    } else {
        (
            Color::WHITE,
            Color::from_rgb8(0xFD, 0xF3, 0xF0),
            Color::from_rgb8(0xFD, 0xF3, 0xF0),
            Color::from_rgb8(0xD8, 0xDC, 0xE2),
        )
    };
    CardPaint {
        fill,
        lit,
        chosen_spot,
        edge,
        shadow: iced::Shadow {
            color: Color::BLACK.scale_alpha(if dark { 0.35 } else { 0.12 }),
            offset: iced::Vector::new(0.0, 4.0),
            blur_radius: 16.0,
        },
    }
}
