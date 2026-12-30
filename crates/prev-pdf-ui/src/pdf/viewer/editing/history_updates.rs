use super::*;

mod snapshot;
use crate::pdf::history::mark;
use prev_chrome::undo::Label;

struct StampPixels(Arc<Bitmap>);

impl AsRef<[u8]> for StampPixels {
    fn as_ref(&self) -> &[u8] {
        &self.0.pixels
    }
}

impl PdfViewer {
    pub(in crate::pdf::viewer) fn add(
        &mut self,
        page: usize,
        annotation: Annotation,
        content: Option<StampContent>,
    ) -> Task<PdfMessage> {
        let entry = self.edit.history.record(Change::Added {
            page,
            annotation: annotation.clone(),
            content: content.clone(),
            removed: None,
        });
        let auto_select = !matches!(
            annotation.kind,
            Kind::Ink(_) | Kind::Markup { .. } | Kind::Redact
        ) && self.edit.tool == Tool::Select;
        let sent = Sent {
            entry: Some(entry),
            select: auto_select.then(|| annotation.id.clone()),
            ..Sent::plain(self)
        };
        self.send(page, Edit::Add(annotation, content), sent)
    }

    pub(super) fn change(
        &mut self,
        page: usize,
        before: Annotation,
        after: Annotation,
        content_before: Option<StampContent>,
        content_after: Option<StampContent>,
    ) -> Task<PdfMessage> {
        if before == after && content_after.is_none() {
            return Task::none();
        }
        // A drag moves the selection in the viewer's markup before the
        // worker answers. Keep both footprints even if the reply matches.
        let moved = (before.rect != after.rect).then(|| {
            markup::expand(before.rect, lift_margin(&before))
                .union(&markup::expand(after.rect, lift_margin(&after)))
        });
        let entry = self.edit.history.record(Change::Updated {
            page,
            before: Box::new(before),
            after: Box::new(after.clone()),
            content_before,
            content_after: content_after.clone(),
        });
        let sent = Sent {
            entry: Some(entry),
            select: Some(after.id.clone()),
            moved,
            ..Sent::plain(self)
        };
        self.send(page, Edit::Update(after, content_after), sent)
    }

    pub(super) fn change_erased_geometry(
        &mut self,
        page: usize,
        before: Annotation,
        after: Annotation,
    ) -> Task<PdfMessage> {
        let entry = self.edit.history.record_as(
            Label::Step("erase"),
            Change::Updated {
                page,
                before: Box::new(before),
                after: Box::new(after.clone()),
                content_before: None,
                content_after: None,
            },
        );
        self.send(
            page,
            Edit::Update(after, None),
            Sent {
                entry: Some(entry),
                ..Sent::plain(self)
            },
        )
    }

    pub(super) fn remove(&mut self, page: usize, annotation: Annotation) -> Task<PdfMessage> {
        let label = Label::Delete(mark(&annotation));
        self.remove_id(page, annotation.id, label)
    }

    pub(super) fn remove_id(&mut self, page: usize, id: String, label: Label) -> Task<PdfMessage> {
        let removed = prev_pdf::worker::RemovalToken::default();
        let entry = self.edit.history.record_as(
            label,
            Change::Removed {
                page,
                id: id.clone(),
                removed: removed.clone(),
            },
        );
        let sent = Sent {
            entry: Some(entry),
            ..Sent::plain(self)
        };
        self.send(page, Edit::RemoveForUndo(id, removed), sent)
    }

    /// Sends an undo or redo step for the change `entry`.
    pub(super) fn send_step(
        &mut self,
        step: Step,
        entry: Entry,
        replay: Replay,
    ) -> Task<PdfMessage> {
        match step {
            Step::Annotation(page, edit) => {
                let sent = Sent {
                    entry: Some(entry),
                    replay: Some(replay),
                    ..Sent::plain(self)
                };
                self.send(page, *edit, sent)
            }
            Step::Pages(edit) => self.undo_pages(edit, entry, replay),
            Step::Figures(map) => self.set_enhancements(map),
        }
    }

    pub(super) fn send(&mut self, page: usize, edit: Edit, mut sent: Sent) -> Task<PdfMessage> {
        if !self.has_edits_in_flight() && !self.edit.history.shared() {
            sent.from_generation = Some(self.generation(page));
        }
        self.edits_sent = self.edit.history.number_edit();
        self.edits_in_flight += 1;
        sent.order = self.edits_sent;
        let id = match &edit {
            Edit::Add(annotation, _) | Edit::Update(annotation, _) => Some(&annotation.id),
            Edit::Remove(id) | Edit::RemoveForUndo(id, _) => Some(id),
            _ => None,
        };
        if let Some(id) = id {
            self.edit
                .sent_marks
                .retain(|sent| sent.page != page || sent.id != *id);
            self.edit.sent_marks.push(SentMark {
                page,
                order: sent.order,
                id: id.clone(),
                mark: match &edit {
                    Edit::Add(mark, _) | Edit::Update(mark, _) => Some(mark.clone()),
                    _ => None,
                },
            });
            self.edit
                .pending_annotations
                .insert(sent.order, (page, id.clone()));
        }
        if let Edit::SetField { id, value } = &edit {
            let owner = self
                .markup
                .get(&page)
                .and_then(|markup| markup.fields.iter().find(|f| f.id == *id))
                .map_or(*id, |f| f.owner);
            self.edit
                .pending_fields
                .insert(owner, (sent.order, value.clone()));
            sent.field = Some(owner);
        }
        self.preview_change(page, &edit, &sent);
        #[cfg(test)]
        crate::pdf::window::tests::trace_step(|| {
            crate::pdf::history::Step::Annotation(page, Box::new(edit.clone()))
        });
        let receiver = self.handle.edit(page, edit);
        Task::perform(receiver, move |result| {
            let result = match result {
                Ok(Ok(edited)) => Ok(edited),
                Ok(Err(error)) => Err(error.describe()),
                Err(_) => Err(crate::fl!("markup-document-closed")),
            };
            PdfMessage::Edited(sent.clone(), result)
        })
    }

    fn preview_change(&mut self, page: usize, edit: &Edit, sent: &Sent) {
        // Undo, Redo or erasing a just-drawn mark: show the actual pixels
        // underneath it. Never paint white over the student's writing.
        let recent = self
            .edit
            .last_paint
            .as_ref()
            .filter(|last| last.page == page && sent.from_generation == Some(last.generation));
        let undo = recent.is_some_and(|last| sent.entry == Some(last.entry));
        let replaces_added = recent.is_some_and(|last| match edit {
            Edit::RemoveForUndo(id, _) => Some(id) == last.added.as_ref(),
            Edit::Update(a, _) => Some(&a.id) == last.added.as_ref(),
            _ => false,
        });
        self.edit.preview_tiles =
            recent
                .filter(|_| undo || replaces_added)
                .map(|last| TilePreview {
                    page,
                    source: last.generation - 1,
                    order: sent.order,
                });
        if let Edit::Remove(id) | Edit::RemoveForUndo(id, _) = edit {
            self.edit
                .pending_overlays
                .retain(|o| o.page != page || o.annotation.id != *id);
        }
        if undo {
            return;
        }
        let (a, content) = match edit {
            Edit::Add(a, content) | Edit::Update(a, content) => (a, content),
            _ => return,
        };
        // Moving and trimming already have their own background and draft,
        // except for a mark the page does not show yet.
        let waiting = |o: &PendingOverlay| o.page == page && o.annotation.id == a.id;
        if self
            .placed_lift(page, &a.id)
            .is_some_and(|l| l.images.is_some() || l.circle.is_some())
            && !self.edit.pending_overlays.iter().any(waiting)
        {
            return;
        }
        let image = match (&a.kind, content) {
            (
                Kind::Stamp,
                Some(StampContent::Image {
                    image,
                    round: false,
                    ..
                }),
            ) => {
                let pixels =
                    iced::advanced::graphics::core::Bytes::from_owner(StampPixels(image.clone()));
                Some(ImageHandle::from_rgba(image.width, image.height, pixels))
            }
            (Kind::Stamp, None) if replaces_added => match recent.and_then(|l| l.stamp.clone()) {
                None => return,
                image => image,
            },
            (Kind::Stamp | Kind::Other(_), _) => return,
            _ => None,
        };
        self.edit
            .pending_overlays
            .retain(|o| o.page != page || o.annotation.id != a.id);
        self.edit.pending_overlays.push(PendingOverlay {
            geometry: Default::default(),
            page,
            order: sent.order,
            min_generation: None,
            annotation: a.clone(),
            image,
        });
    }

    pub(in crate::pdf::viewer) fn edited(
        &mut self,
        sent: Sent,
        result: Result<Edited, String>,
    ) -> Task<PdfMessage> {
        if !self.alive.is(&sent.viewer) {
            return Task::none();
        }
        self.edits_in_flight = self.edits_in_flight.saturating_sub(1);
        self.edit
            .pending_fields
            .retain(|_, (order, _)| *order != sent.order);
        let removed_pending = self.edit.pending_annotations.remove(&sent.order);
        let typed = self.edit.typed.remove(&sent.order);
        if result.is_err() {
            self.edit.sent_marks.retain(|mark| mark.order != sent.order);
        }
        let edited = match result {
            Ok(edited) => edited,
            Err(error) => {
                self.cancel_tile_preview(sent.order);
                self.edit
                    .pending_overlays
                    .retain(|overlay| overlay.order != sent.order);
                if self
                    .edit
                    .lift
                    .as_ref()
                    .and_then(|lift| lift.circle.as_ref())
                    .and_then(|paint| paint.order)
                    == Some(sent.order)
                {
                    self.edit.lift = None;
                }
                // The page goes on showing what it has.
                self.edit.lift.take_if(|lift| {
                    lift.placed.is_some()
                        && removed_pending
                            .as_ref()
                            .is_some_and(|(page, id)| (lift.page, &lift.id) == (*page, id))
                });
                for entry in sent.box_entries {
                    self.edit.history.discard(entry);
                }
                if let Some(entry) = sent.entry {
                    // A drag's handles went ahead to the new place. Bring
                    // them back to the mark, unless a later drag moved it.
                    if sent.replay.is_none()
                        && let Some((page, before, after)) = self.edit.history.updated(entry)
                        && let Some(markup) = self.markup.get_mut(&page)
                        && let Some(shown) = markup.annotations.iter_mut().find(|a| **a == after)
                    {
                        *shown = before;
                    }
                    self.edit.history.failed(entry, sent.replay);
                }
                if let Some(owner) = sent.field {
                    self.reread_field(owner);
                }
                self.requests.push(Request::Notice(crate::fl!(
                    "markup-change-failed",
                    error = error
                )));
                if let Some(typed) = typed {
                    self.give_back(typed, sent.epoch);
                }
                if let Some((page, _)) = removed_pending {
                    return self.flush_deferred_refresh(page);
                }
                return Task::none();
            }
        };
        let mut edited = edited;
        if let (Some(token), Some(entry)) = (edited.removed.take(), sent.entry) {
            self.edit.history.removed(entry, token);
        }
        // The mutation belongs to this document even if the page has moved
        // or a later edit is already shown. Only its snapshot can be stale.
        self.requests.push(Request::Changed);
        if self.edit.history.shared() {
            self.shared_changes.push(super::super::SharedChange::Markup(
                sent.epoch,
                sent.order,
                edited.clone(),
            ));
        }
        self.apply_snapshot(sent, edited)
    }

    pub(in crate::pdf::viewer) fn show_sibling_edit(
        &mut self,
        epoch: u64,
        order: u64,
        edited: Edited,
    ) -> Task<PdfMessage> {
        let sent = Sent {
            epoch,
            order,
            ..Sent::plain(self)
        };
        self.apply_snapshot(sent, edited)
    }

    // Compare the complete snapshots. Replies can come out of order, even
    // across tabs. Include a moved mark's old and new rectangles.
    fn markup_damage(
        &self,
        page: usize,
        new: &prev_pdf::worker::PageMarkup,
        moved: Option<Rect>,
    ) -> Option<(Rect, bool)> {
        let old = self.markup.get(&page)?;
        if old.fields != new.fields {
            return None;
        }
        let (a, b) = (&old.annotations, &new.annotations);
        let prefix = a.iter().zip(b).take_while(|(l, r)| l == r).count();
        let (a, b) = (&a[prefix..], &b[prefix..]);
        let suffix = a
            .iter()
            .rev()
            .zip(b.iter().rev())
            .take_while(|(l, r)| l == r)
            .count();
        let mut bounds = moved;
        // Imported stamps can have text in their appearance, also one that Undo
        // brings back. Only a new image stamp is known to have none of its own.
        let placed = |mark: &Annotation| {
            let mut placed = self.edit.pending_overlays.iter();
            placed.any(|o| o.image.is_some() && o.page == page && o.annotation.id == mark.id)
        };
        let old_stamps = a[..a.len() - suffix].iter();
        let new_stamps = b[..b.len() - suffix].iter().filter(|mark| !placed(mark));
        let mut keep_words = moved.is_none()
            && !self.ocr_in_flight.contains_key(&page)
            && !old_stamps.chain(new_stamps).any(|m| m.kind == Kind::Stamp);
        for mark in a[..a.len() - suffix].iter().chain(&b[..b.len() - suffix]) {
            let r = mark.rect;
            if !mark.named || !mark.kind.is_editable() || !(r.width() > 0. && r.height() > 0.) {
                return None;
            }
            let margin = lift_margin(mark).max(3.);
            let padded = markup::expand(r, margin);
            bounds = Some(bounds.map_or(padded, |old| old.union(&padded)));
            // Text boxes and note edits can change what the reader copies.
            keep_words &= !matches!(mark.kind, Kind::FreeText | Kind::Note);
        }
        bounds.map(|rect| (rect, keep_words))
    }

    fn cancel_tile_preview(&mut self, order: u64) {
        self.edit.preview_tiles.take_if(|p| p.order == order);
    }

    /// Another widget (or pane) shows this edit. Keep its old tiles and
    /// preview drawable while the worker reparses just this page.
    pub(in crate::pdf::viewer) fn invalidate_page(&mut self, page: usize, order: u64) {
        if self.edits_shown.get(&page).is_some_and(|&old| old >= order) {
            return;
        }
        self.show_edits(page, order);
        if self.displays_requested.contains(&page) || self.thumbnail_pages.contains(&page) {
            self.thumbnails_waiting.insert(page);
        }
        self.displays.remove(&page);
        self.markup.remove(&page);
        self.advance_page(page, false);
    }

    fn apply_snapshot(&mut self, sent: Sent, edited: Edited) -> Task<PdfMessage> {
        let page = edited.page;
        if sent.epoch == self.epoch && !edited.other_pages.is_empty() {
            for other in edited.other_pages {
                self.invalidate_page(other, sent.order);
            }
            // Even a superseded snapshot can change another page.
            self.edit.deferred_refresh_pages.insert(page);
        }
        let shown = self.edits_shown.get(&page).copied().unwrap_or_default();
        if sent.epoch != self.epoch || (sent.order != 0 && sent.order < shown) {
            self.cancel_tile_preview(sent.order);
            return self.flush_deferred_refresh(page);
        }
        let snapshot = match edited.snapshot {
            Some(Ok(snapshot)) => snapshot,
            None => {
                // A later edit's reply brings the page, with this mark on it.
                self.select_answered(page, &sent);
                return self.flush_deferred_refresh(page);
            }
            Some(Err(error)) => {
                self.cancel_tile_preview(sent.order);
                // Older replies will now be stale. An earlier mark
                // with no accepted snapshot could otherwise stay forever.
                self.edit.pending_overlays.retain(|o| {
                    let superseded =
                        o.page == page && o.order < sent.order && o.min_generation.is_none();
                    o.order != sent.order && !superseded
                });
                self.requests.push(Request::Notice(crate::fl!(
                    "markup-change-failed",
                    error = error.describe()
                )));
                self.invalidate_page(page, sent.order);
                return self.schedule();
            }
        };
        self.show_edits(page, sent.order);
        let damage = self.markup_damage(page, &snapshot.markup, sent.moved);
        let display = snapshot.display;
        let single = sent.from_generation == Some(self.generation(page));
        if single
            && let Some((bounds, _)) = damage
            && let Some(old) = self.displays.get(&page)
            && let Some(group) = old.page_transparency()
            && display.page_transparency() == Some(group)
            && old.size() == display.size()
            && self.paper_mode.tones().is_none()
            && self.image_edits(page).is_empty()
        {
            self.reuse_outside(page, bounds);
        }
        self.thumbnails_waiting.remove(&page);
        self.displays.insert(page, display);
        self.touch_display(page);
        self.trim_page_caches();
        let next_gen = self.advance_page(page, damage.is_some_and(|(_, keep)| keep));
        self.edit.last_paint = sent
            .entry
            .filter(|_| single && damage.is_some() && sent.order == self.edits_sent)
            .map(|entry| {
                let old = &self.markup[&page].annotations;
                let new = &snapshot.markup.annotations;
                let added = (new.len() == old.len() + 1 && new.starts_with(old))
                    .then(|| new[old.len()].id.clone());
                LastPaint {
                    page,
                    generation: next_gen,
                    entry,
                    stamp: self
                        .edit
                        .pending_overlays
                        .iter()
                        .find(|o| o.order == sent.order)
                        .and_then(|o| o.image.clone()),
                    added,
                }
            });
        // A later reply can cover several edits. Don't keep an erased mark
        // waiting for an older reply that will now be ignored.
        self.edit.pending_overlays.retain_mut(|overlay| {
            if overlay.page == page && overlay.order <= sent.order {
                if !snapshot
                    .markup
                    .annotations
                    .iter()
                    .any(|a| a.id == overlay.annotation.id)
                {
                    return false;
                }
                overlay.min_generation.get_or_insert(next_gen);
            }
            true
        });
        self.markup.insert(page, snapshot.markup.into());
        self.select_answered(page, &sent);
        // Forget a selection whose annotation is gone.
        if let Some((selected_page, id)) = self.edit.selected.clone()
            && self.annotation(selected_page, &id).is_none()
        {
            self.edit.selected = None;
        }
        // A burst of strokes needs one redraw, even if its last edit fails.
        self.edit.deferred_refresh_pages.insert(page);
        self.flush_deferred_refresh(page)
    }

    fn flush_deferred_refresh(&mut self, page: usize) -> Task<PdfMessage> {
        if self
            .edit
            .pending_annotations
            .values()
            .any(|(p, _)| *p == page)
            || !self.edit.deferred_refresh_pages.remove(&page)
        {
            return Task::none();
        }
        self.settle_lift();
        let Some(display) = self.displays.get(&page).cloned() else {
            return self.schedule();
        };
        Task::batch([self.request_preview(page, &display, 2), self.schedule()])
    }
}
