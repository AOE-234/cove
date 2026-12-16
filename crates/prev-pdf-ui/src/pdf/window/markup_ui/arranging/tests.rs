use super::*;

#[test]
fn drops_labels_then_compacts_right_to_left_then_overflows_settings() {
    let layout = MarkupBar {
        items: vec![
            Item::Pen,
            Item::PenColor,
            Item::PenThickness,
            Item::Eraser,
            Item::NoteColor,
            Item::Note,
        ],
    };
    let wide = Fit::new(&layout, 1000.0);
    assert!(wide.named);
    assert!(wide.slots[1].docked && wide.slots[2].docked);
    assert!(!wide.slots[4].docked);
    let narrow = Fit::new(&layout, 500.0);
    assert!(!narrow.named);
    assert!(!narrow.slots[1].compact);
    assert!(narrow.slots[4].compact);
    let tiny = Fit::new(&layout, 230.0);
    assert!(tiny.hidden.contains(&Item::NoteColor));
    assert!(tiny.slots.iter().any(|slot| slot.item == Item::Note));
}

#[test]
fn adding_a_setting_docks_it_but_dragging_can_undock_it() {
    let layout = MarkupBar::default();
    let item = Item::PenColor;
    let docked = dropped(&layout, item, Some(click_destination(&layout, item)));
    assert_eq!(docked.items[1], item);
    let undocked = dropped(&docked, item, Some(docked.items.len()));
    assert_eq!(undocked.items.last(), Some(&item));
    assert_eq!(dropped(&undocked, item, None), layout);
}

#[test]
fn sheet_flow_keeps_every_tool_and_setting_inside_bounds_and_hittable() {
    for width in [420.0, 640.0, 950.0, 1400.0] {
        let sheet = SheetLayout::compute(Size::new(width, 900.0), 0.0, TargetBar::Window, &[]);
        assert_eq!(
            sheet.cards.len(),
            Item::TOOLS.len() + Item::SETTINGS.len() + Action::ALL.len()
        );
        for card in &sheet.cards {
            let r = sheet.screen_rect(card.rect);
            assert!(
                r.x >= sheet.sheet_rect.x + PAD_X - 0.5
                    && r.x + r.width
                        <= sheet.sheet_rect.x + sheet.sheet_rect.width - PAD_X + 0.5,
                "card {:?} overflowed sheet at width {width}: {r:?} vs {:?}",
                card.item,
                sheet.sheet_rect
            );
            if sheet.body_rect.contains(r.center()) {
                let hit = sheet.hit_card(r.center());
                assert_eq!(
                    hit.map(|(item, _)| item),
                    Some(card.item),
                    "center hit mismatch for {:?} at width {width}",
                    card.item
                );
            }
        }
        // No two cards overlap
        for i in 0..sheet.cards.len() {
            for j in (i + 1)..sheet.cards.len() {
                let a = sheet.cards[i].rect;
                let b = sheet.cards[j].rect;
                let overlap_x = a.x < b.x + b.width - 0.5 && b.x < a.x + a.width - 0.5;
                let overlap_y = a.y < b.y + b.height - 0.5 && b.y < a.y + a.height - 0.5;
                assert!(
                    !(overlap_x && overlap_y),
                    "cards {:?} and {:?} overlap at width {width}: {a:?} vs {b:?}",
                    sheet.cards[i].item,
                    sheet.cards[j].item
                );
            }
        }
    }
}
