use super::*;

/// Use the same fitted button slots for layout and hit testing. A new
/// group earns a place only if the name, search field and zoom pair fit
/// with it. The customization tray always edits the saved layout itself.
pub(super) fn progressive_fit<const WIDE: bool>(
    layout: &mut BarLayout<WIDE>,
    standard: bool,
    fit: impl Fn(&BarLayout<WIDE>) -> OrdinaryBar,
) -> OrdinaryBar {
    let mut selected = fit(layout);
    if !standard || selected.zoom == 0. {
        return selected;
    }
    for group in [
        &[Item::Bookmark][..],
        &[Item::AddNote],
        &[Item::Undo, Item::Redo],
        &[Item::RotateLeft],
    ] {
        let mut trial = layout.clone();
        for &item in group {
            if trial.location(item).is_some() {
                continue;
            }
            if item == Item::RotateLeft {
                let pos = trial
                    .right
                    .iter()
                    .position(|&i| i == Item::RotateRight)
                    .unwrap();
                trial.right.insert(pos, item);
            } else if item == Item::Bookmark
                && let Some(pos) = trial.left.iter().position(|&i| i == Item::AddNote)
            {
                // An armed note can already be present below its usual threshold.
                trial.left.insert(pos, item);
            } else {
                trial.left.push(item);
            }
        }
        let candidate = fit(&trial);
        if candidate.zoom == 0. {
            break;
        }
        *layout = trial;
        selected = candidate;
    }
    selected
}

impl OrdinaryBar {
    /// The bar as drawn for a name whose ink fills its box.
    #[cfg(test)]
    pub(super) fn fit(
        width: f32,
        fullscreen: bool,
        scale: BarScale,
        natural: f32,
        title_floor: f32,
        layout: &Layout,
    ) -> Self {
        Self::fit_zoom(
            width,
            fullscreen,
            scale,
            natural,
            title_floor,
            layout,
            false,
        )
    }

    /// As [`Self::fit`], with the zoom pair allowed.
    #[cfg(test)]
    pub(super) fn fit_zoom(
        width: f32,
        fullscreen: bool,
        scale: BarScale,
        natural: f32,
        title_floor: f32,
        layout: &Layout,
        zoom: bool,
    ) -> Self {
        Self::fit_search(
            width,
            fullscreen,
            scale,
            natural,
            title_floor,
            layout,
            zoom,
            None,
        )
    }

    /// As [`Self::fit_zoom`], with a search typed in the field.
    #[cfg(test)]
    #[expect(
        clippy::too_many_arguments,
        reason = "Compare search fit with the title and visible control widths"
    )]
    pub(super) fn fit_search(
        width: f32,
        fullscreen: bool,
        scale: BarScale,
        natural: f32,
        title_floor: f32,
        layout: &Layout,
        zoom: bool,
        searching: Option<SearchSizes>,
    ) -> Self {
        let fit = Self::fit_with_priority(
            BarRoom::new(width, fullscreen, scale, natural, title_floor),
            layout,
            &[],
            zoom,
            searching,
        );
        let start = fit.name_start(layout, scale);
        let ink = (0., fit.title_width);
        fit.even(ink, start)
    }

    pub(super) fn fit_with_priority<const WIDE: bool>(
        room: BarRoom,
        layout: &BarLayout<WIDE>,
        keep_visible: &[Item],
        zoom_allowed: bool,
        searching: Option<SearchSizes>,
    ) -> Self {
        let fit =
            |sizes, first| Self::fit_sized(room, layout, keep_visible, zoom_allowed, sizes, first);
        let idle = fit(SearchSizes::IDLE, false);
        // A typed query takes priority over tools, but never replaces an
        // existing search button or moves the field under the keyboard.
        if let Some(sizes) = searching
            && idle.search_width > 0.
        {
            let active = fit(sizes, true);
            if active.search_width > 0. {
                return active;
            }
        }
        idle
    }

    pub(super) fn fit_sized<const WIDE: bool>(
        room: BarRoom,
        layout: &BarLayout<WIDE>,
        keep_visible: &[Item],
        zoom_allowed: bool,
        sizes: SearchSizes,
        search_first: bool,
    ) -> Self {
        let BarRoom {
            width,
            fullscreen,
            scale,
            natural,
            title_floor,
        } = room;
        // Spend the first extra space on controls. A gentle ramp after
        // 1300 keeps enough room for the next tool as the window grows.
        let wide = ((width - 1300.) / 300.).clamp(0., 1.);
        let (small_gap, large_gap) = match scale {
            BarScale::Standard => (17., 23.),
            BarScale::Windowed => (23., 29.),
        };
        let raw_gap = small_gap + wide * (large_gap - small_gap);
        let gap = (raw_gap * 2.).round() / 2.;
        let margin: f32 = if width < 320. { 2. } else { 8. };
        let chrome = |gap: f32| {
            let more_with_gap = Glyph::More.width_at(scale) + gap;
            let more_width = more_with_gap.max(scale.points(component::TOOL_WIDTH));
            let tail = more_width - more_with_gap;
            let trailing = (margin - tail).max(if width < 320. { 2. } else { 5. });
            let leading = if fullscreen {
                if width < 320. {
                    margin
                } else {
                    bar::document::END
                }
            } else {
                (GREEN_BUTTON_EDGE + gap / 2.)
                    .min(width - trailing - more_width)
                    .max(bar::NATIVE_BUTTON_ROOM)
            };
            (leading, trailing, more_width, tail)
        };
        let (leading, trailing, more_width, tail) = chrome(gap);

        // Use a smooth budget so rounding the drawn gap cannot hide a tool
        // or take space from the name as the window widens.
        let (l, t, m, _) = chrome(raw_gap);
        let budget = width - l - t - m - 12. + raw_gap / 2.;
        let cost = |item: Item| item.width_at(scale) + raw_gap;
        let find = Glyph::SearchTool.width_at(scale) + raw_gap;
        let space = NAME_SPACE.max(raw_gap / 2.);
        let rise_limit = natural.min(NAME_READS).max(title_floor) - title_floor;
        let hide_order = layout.hide_order(keep_visible);
        let mut keep = hide_order.iter().rev().peekable();
        let mut left = budget;
        let take = |left: &mut f32, cost: f32| {
            if *left < cost {
                return false;
            }
            *left -= cost;
            true
        };
        let icon = take(&mut left, find);
        let name = icon && take(&mut left, title_floor + space);
        let mut taken = 0;
        let mut rise = 0.;
        let mut pill = false;
        let mut search_taken = sizes.min;
        let pill_cost = sizes.min + 32. - space - find;
        // A typed query gets its minimum field and arrows first. Otherwise
        // the sidebar, a readable name, then Back and Forward come first.
        if name && search_first {
            pill = take(&mut left, pill_cost);
            if pill {
                let extra = left.min((sizes.basis - sizes.min).max(0.));
                left -= extra;
                search_taken += extra;
            }
        }
        if name && (!search_first || pill) {
            let kept = KEPT.min(hide_order.len());
            let mut hold = |count: usize, left: &mut f32| {
                while taken < count && take(left, cost(**keep.peek().unwrap())) {
                    keep.next();
                    taken += 1;
                }
                taken == count
            };
            if hold(kept.min(1), &mut left) {
                rise = left.min(rise_limit);
                left -= rise;
                if rise == rise_limit
                    && hold(kept, &mut left)
                    && (pill || take(&mut left, pill_cost))
                {
                    pill = true;
                    for item in keep {
                        if !take(&mut left, cost(*item)) {
                            break;
                        }
                        taken += 1;
                    }
                }
            }
        }
        // Back and Forward move as a pair: once Back has gone into ⋯,
        // Forward follows it rather than standing alone on the bar.
        let shown_from = hide_order.len() - taken;
        if taken > 0
            && hide_order[shown_from] == Item::Forward
            && shown_from > 0
            && hide_order[shown_from - 1] == Item::Back
        {
            taken -= 1;
        }
        let hidden = &hide_order[..hide_order.len() - taken];
        let compact = icon && !pill;
        let optical = budget - hide_order.iter().map(|item| cost(*item)).sum::<f32>();
        let (title_width, search_width) = if !name {
            (0., 0.)
        } else if !pill {
            (title_floor + rise, 0.)
        } else if !hidden.is_empty() {
            (title_floor + rise, search_taken)
        } else {
            Self::split(optical, natural, title_floor, sizes)
        };
        // Zoom Out and Zoom In before the name once every tool is
        // on the bar, the name and Search keep their full widths, and the
        // spaces stay generous. Narrower, they are the first to go.
        // Decided on the smooth gap, so the pair never flickers as the drawn
        // gap steps by half points while the window widens.
        let zoom_pair = Glyph::ZoomOut.width_at(scale) + Glyph::ZoomIn.width_at(scale);
        let zoom_room = optical - zoom_pair - 2. * raw_gap;
        let full_name = natural.min(NAME_CAP.max(title_floor));
        // Each of the four equal spaces, ink to ink, for a name whose ink
        // fills its box (the margins tools and the name already carry).
        let zoom_space = |title: f32| (zoom_room - title - sizes.cap + 12. + 1.5 * raw_gap) / 4.;
        let zoomed = (zoom_allowed
            && name
            && pill
            && hidden.is_empty()
            && zoom_space(full_name) >= ZOOM_SPACE)
            .then(|| {
                let (title, search) = Self::split(zoom_room, natural, title_floor, sizes);
                // A long name grows past its usual width only while the
                // spaces keep their room.
                let rounding = (gap - raw_gap).max(0.) * (layout.tools().count() as f32 + 3.);
                let most = zoom_room - sizes.cap + 12. + 1.5 * raw_gap - 4. * ZOOM_SPACE - rounding;
                (title.min(most).max(full_name), search.max(sizes.cap))
            });
        let zoom = if zoomed.is_some() {
            zoom_pair + 2. * gap
        } else {
            0.
        };
        let (title_width, search_width) = zoomed.unwrap_or((title_width, search_width));

        let tools: f32 = layout
            .tools()
            .filter(|item| !hidden.contains(item))
            .map(|item| item.width_at(scale) + gap)
            .sum();
        let icon_slot = if compact {
            Glyph::SearchTool.width_at(scale) + gap
        } else {
            0.
        };
        let left_to_title = if name { 12. } else { 0. };
        let available =
            (width - leading - trailing - more_width - tools - zoom - icon_slot - left_to_title)
                .max(0.);
        let remaining = (available - title_width - search_width).max(0.);
        let between = if search_width == 0. {
            remaining
        } else if !hidden.is_empty() {
            NAME_SPACE.min(remaining)
        } else {
            (remaining / 2. + gap / 4.).min(remaining)
        };
        Self {
            leading,
            trailing,
            gap,
            tail,
            hidden: hidden.to_vec(),
            before_zoom: 0.,
            zoom,
            left_to_title,
            title_width,
            search_width,
            between,
            remaining,
            after_search: remaining - between,
            compact,
        }
    }

    /// The clear space from the last tool before the name
    /// to the name, from the name to Search (or its icon), and from Search to
    /// the first control after it are equal, ink to ink. `ink` is where the
    /// heading's ink starts and ends in its box. Tools count their symbols,
    /// not an active tool's tile, so nothing moves when a tool turns on.
    /// Only the free room moves; what fits is decided first. The name and
    /// Search start on whole Retina pixels, measured from `start`, where the
    /// space before the name begins.
    ///
    /// With the zoom pair before the name, the space from the
    /// last left-hand tool to Zoom Out joins them as a fourth equal space;
    /// Zoom Out and Zoom In sit at the ordinary tool pitch.
    pub(super) fn even(mut self, ink: (f32, f32), start: f32) -> Self {
        if self.title_width <= 0. {
            return self;
        }
        let pixel = |x: f32| (x * 2.).round() / 2.;
        let half = self.gap / 2.;
        let free = self.left_to_title + self.remaining;
        // Margins between each space and the ink beside it.
        let before = half + ink.0;
        let icon = if self.compact { half } else { 0. };
        let to_search = self.title_width - ink.1 + icon;
        let after = icon + half;
        let (zoom_space, zoom_margin) = if self.zoom > 0. {
            (1., self.gap)
        } else {
            (0., 0.)
        };
        let each = (free + zoom_margin + before + to_search + after) / (3. + zoom_space);
        let before_zoom = if self.zoom > 0. {
            (pixel(start + each - zoom_margin) - start).clamp(0., free)
        } else {
            0.
        };
        let name_space_start = start + before_zoom + self.zoom;
        let free_after_zoom = free - before_zoom;
        // With four spaces, each place is rounded from where it ideally
        // falls, so the half-pixel roundings never add up on the last space.
        let drift = if self.zoom > 0. {
            before_zoom - (each - zoom_margin)
        } else {
            0.
        };
        let left = (pixel(name_space_start - drift + each - before) - name_space_start)
            .clamp(0., free_after_zoom);
        let name_end = name_space_start + left + self.title_width;
        let drift = if self.zoom > 0. {
            drift + left - (each - before)
        } else {
            0.
        };
        let between = (pixel(name_end - drift + each - to_search) - name_end)
            .clamp(0., free_after_zoom - left);
        self.before_zoom = before_zoom;
        self.left_to_title = left;
        self.between = between;
        self.remaining = free_after_zoom - left;
        self.after_search = self.remaining - self.between;
        self
    }

    /// Where the space before the name begins: after the window buttons'
    /// room and the visible left-hand tools.
    pub(super) fn name_start<const WIDE: bool>(
        &self,
        layout: &BarLayout<WIDE>,
        scale: BarScale,
    ) -> f32 {
        self.leading
            + layout
                .left
                .iter()
                .filter(|item| !self.hidden.contains(item))
                .map(|item| item.width_at(scale) + self.gap)
                .sum::<f32>()
    }

    /// Once every tool is visible, keep the established name and Search split.
    pub(super) fn split(optical: f32, natural: f32, floor: f32, sizes: SearchSizes) -> (f32, f32) {
        let title_first = natural.min(NAME_READS).max(floor);
        let min_gap = ((optical - title_first - sizes.basis) / 2.).clamp(16., 28.);
        let text_room = optical - 2. * min_gap;
        let search = (text_room - title_first).clamp(sizes.min, sizes.basis);
        let title = natural
            .min(NAME_CAP.max(floor))
            .min(text_room - search)
            .max(floor);
        let search = (text_room - title).clamp(search, sizes.cap);
        // After Search has reached its cap, use the remaining room for
        // the name even just below the expanded toolbar threshold.
        let title = natural
            .min(WIDE_NAME_CAP)
            .min(text_room - search)
            .max(title);
        (title, search)
    }
}
