use super::*;

fn fetch_key(
    id: DocId,
    number: u64,
    model: AssistantModel,
    wrap: fn(u64, String, Result<Option<String>, String>) -> PanelMessage,
) -> Task<Message> {
    let model_id = model.id.clone();
    Task::perform(prev::bg::spawn(move || key_of(&model)), move |result| {
        let key =
            result.unwrap_or_else(|_| Err("Could not reach macOS Keychain. Try again.".to_owned()));
        Message::Assistant(id, wrap(number, model_id, key))
    })
}

const NEEDS_VISION: &str = "Choose a model that can read images before sending this selection.";

/// Whether `text` still has the picture `label`, and not only `label (2)`.
fn names(text: &str, label: &str) -> bool {
    text.match_indices(label).any(|(at, _)| {
        let number = text[at + label.len()..].strip_prefix(" (");
        let number = number.and_then(|rest| rest.split_once(')'));
        !number.is_some_and(|(n, _)| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
    })
}

impl Prev {
    pub fn compose_ask(&mut self, id: DocId, draft: prev::ask::Draft) -> Task<Message> {
        let open = self
            .tab(id)
            .and_then(|t| t.assistant.as_ref())
            .is_some_and(|p| p.open);
        let show = if open {
            Task::none()
        } else {
            self.toggle_assistant(id)
        };
        let Some(panel) = self.tab_mut(id).and_then(|t| t.assistant.as_mut()) else {
            return Task::none();
        };
        panel.insert_draft(draft);
        let input = panel.input_id.clone();
        let focus = operation::focus(input.clone());
        let focus = if panel.editor.is_some() {
            focus
        } else {
            focus.chain(operation::move_cursor_to_end(input))
        };
        show.chain(focus)
    }

    pub(crate) fn toggle_assistant(&mut self, id: DocId) -> Task<Message> {
        let model = self.settings.assistant_model.clone();
        let Some(window) = self.tab_mut(id) else {
            return Task::none();
        };
        let panel = window.assistant.get_or_insert_with(|| {
            let mut panel = Panel::new(model);
            panel.open = false;
            panel
        });
        panel.open = !panel.open;
        let (open, input) = (panel.open, panel.input_id.clone());
        if let super::super::super::Content::Document(doc) = &mut window.content {
            doc.set_assistant_shown(open);
        }
        if open {
            operation::focus(input)
        } else {
            Task::none()
        }
    }

    pub(crate) fn model_changed(&mut self, id: &str) {
        let Some(choice) = self
            .assistant_models
            .iter()
            .find(|m| m.id == id)
            .and_then(choice_of)
        else {
            return;
        };
        for tab in self.windows.values().flat_map(|w| &w.tabs) {
            if let Some(panel) = &tab.assistant
                && panel.model.as_deref() == Some(id)
                && let Some(chat) = &panel.chat
            {
                chat.set_model(choice.clone(), None);
            }
        }
    }

    fn window_context(&self, id: DocId) -> String {
        use prev::filetype::FileKind;
        let Some((window, _)) = self.locate(id) else {
            return String::new();
        };
        let number = tools::number(window);
        let file = self.tab(id).and_then(|tab| match &tab.content {
            super::super::super::Content::Document(doc) => {
                let path = doc
                    .images
                    .as_ref()
                    .map_or(doc.path.as_path(), |images| images.current_path());
                let name = path.file_name()?.to_string_lossy().into_owned();
                let kind = match &doc.kind {
                    Ok(Some(FileKind::Pdf)) => "a PDF",
                    Ok(Some(FileKind::Image(_) | FileKind::Svg)) => "an image",
                    Ok(Some(FileKind::Markdown)) => "a Markdown document",
                    _ => "a file",
                };
                Some(format!("{name}, {kind}"))
            }
            super::super::super::Content::Start(_) => None,
        });
        let summary = tools::summary(self, id)
            .map(|s| format!(" {s}"))
            .unwrap_or_default();
        match file {
            Some(file) => format!(
                "The user's window is number {number} and shows {file}; the user means it unless \
                 they say otherwise.{summary} A message from the user may start with what they see, in \
                 brackets."
            ),
            None => format!("The user's window is number {number}, with no file open yet."),
        }
    }

    pub(super) fn panel_model(&self, panel: &Panel) -> Option<&AssistantModel> {
        let models = &self.assistant_models;
        panel
            .model
            .as_deref()
            .and_then(|id| models.iter().find(|m| m.id == id))
            .or_else(|| {
                let id = self.settings.assistant_model.as_deref()?;
                models.iter().find(|m| m.id == id)
            })
            .or_else(|| models.first())
    }

    fn with_panel(
        &mut self,
        id: DocId,
        f: impl FnOnce(&mut Self, &mut Panel) -> Task<Message>,
    ) -> Task<Message> {
        let Some(mut panel) = self.tab_mut(id).and_then(|w| w.assistant.take()) else {
            return Task::none();
        };
        let task = f(self, &mut panel);
        if let Some(window) = self.tab_mut(id) {
            window.assistant = Some(panel);
        }
        task
    }

    pub fn panel_update(&mut self, id: DocId, message: PanelMessage) -> Task<Message> {
        self.with_panel(id, |app, panel| app.panel_message(id, panel, message))
    }

    pub fn panel_heard(&mut self, id: DocId, heard: Heard) -> Task<Message> {
        self.with_panel(id, |app, panel| match heard {
            Heard::Chat(number, event) if number == panel.chat_number => {
                app.chat_event(id, panel, event)
            }
            Heard::Tool(number, turn, call, outcome)
                if number == panel.chat_number && turn == panel.turn =>
            {
                app.tool_answered(id, panel, call, outcome)
            }
            Heard::Chat(..) | Heard::Tool(..) => Task::none(),
        })
    }

    pub fn panel_message(
        &mut self,
        id: DocId,
        panel: &mut Panel,
        message: PanelMessage,
    ) -> Task<Message> {
        match message {
            PanelMessage::DraftEdit(action) => {
                if let Some(editor) = &mut panel.editor {
                    let edited = action.is_edit();
                    editor.perform(action);
                    if edited {
                        panel.input = editor.text();
                        if panel.input.is_empty() {
                            panel.editor = None;
                            panel.captured = false;
                            panel.attachments.clear();
                            return operation::focus(panel.input_id.clone());
                        }
                        panel
                            .attachments
                            .retain(|(label, _)| names(&panel.input, label));
                    }
                }
            }
            PanelMessage::Input(text) => {
                if panel.editor.is_some() {
                    return Task::none();
                }
                panel.attachments.retain(|(label, _)| names(&text, label));
                if text.is_empty() {
                    panel.captured = false;
                }
                panel.input = text;
            }
            PanelMessage::Resized(drag) => panel.width.drag_left_edge(drag),
            PanelMessage::Send => {
                let said = panel.input.clone();
                if said.trim().is_empty() || panel.busy || panel.switching.is_some() {
                    return Task::none();
                }
                // Its model was removed in Settings.
                let removed = panel.chat.is_some()
                    && panel
                        .model
                        .as_ref()
                        .is_some_and(|id| self.assistant_models.iter().all(|m| m.id != *id));
                match self.panel_model(panel).map(|m| m.id.clone()) {
                    None if removed || panel.chat.is_none() => {
                        panel
                            .entries
                            .push(Entry::Problem(prev::fl!("assistant-no-model")));
                        return Task::none();
                    }
                    Some(shown) if removed => {
                        return self.panel_message(id, panel, PanelMessage::Model(shown));
                    }
                    _ => {}
                }
                if !panel.attachments.is_empty()
                    && self
                        .panel_model(panel)
                        .and_then(choice_of)
                        .is_some_and(|m| m.vision == Some(false))
                {
                    panel.entries.push(Entry::Problem(NEEDS_VISION.into()));
                    return Task::none();
                }
                panel.unsent_images = panel.attachments.drain(..).map(|(_, png)| png).collect();
                let captured = std::mem::take(&mut panel.captured);
                panel.input.clear();
                panel.editor = None;
                panel.entries.push(Entry::User(said.clone()));
                panel.busy = true;
                let said = match (!captured).then(|| tools::view_note(self, id)).flatten() {
                    Some(note) => format!("[{note}]\n\n{said}"),
                    None => said,
                };
                if let Some(chat) = panel.chat.take() {
                    panel.send_to(&chat, said);
                    panel.chat = Some(chat);
                    return Task::none();
                }
                let Some(model) = self.panel_model(panel).cloned() else {
                    panel.busy = false;
                    panel
                        .entries
                        .push(Entry::Problem(prev::fl!("assistant-no-model")));
                    return Task::none();
                };
                panel.unsent = Some(said);
                panel.model = Some(model.id.clone());
                return fetch_key(id, panel.chat_number, model, PanelMessage::Keyed);
            }
            PanelMessage::Keyed(number, model_id, key)
                if number == panel.chat_number
                    && panel.unsent.is_some()
                    && panel.model.as_ref() == Some(&model_id) =>
            {
                let said = panel.unsent.take().unwrap_or_default();
                let started = key.and_then(|key| {
                    let model = self
                        .assistant_models
                        .iter()
                        .find(|m| m.id == model_id)
                        .and_then(choice_of)
                        .ok_or_else(|| prev::fl!("assistant-no-model"))?;
                    // It may have been chosen after the question was sent.
                    if !panel.unsent_images.is_empty() && model.vision == Some(false) {
                        return Err(NEEDS_VISION.into());
                    }
                    Chat::start(
                        model,
                        key,
                        format!("{INSTRUCTIONS} {}", self.window_context(id)),
                        tools::assistant_specs(self, id),
                        move |event| {
                            crate::post(External::Assistant(id, Heard::Chat(number, event)));
                        },
                    )
                });
                match started {
                    Ok(chat) => {
                        panel.send_to(&chat, said);
                        panel.chat = Some(chat);
                    }
                    Err(error) => {
                        // Or the next question would take them along unseen.
                        panel.unsent_images.clear();
                        panel.busy = false;
                        panel.entries.push(Entry::Problem(error));
                    }
                }
            }
            PanelMessage::Stop => {
                if let Some(chat) = &panel.chat {
                    panel.pending_stops += 1;
                    chat.stop();
                } else if panel.unsent.is_some() {
                    panel.chat_number += 1;
                }
                panel.turn += 1;
                panel.calls.clear();
                panel.results.clear();
                panel.running = false;
                panel.unsent = None;
                panel.unsent_images.clear();
                panel.busy = false;
                for entry in &mut panel.entries {
                    match entry {
                        Entry::Tool { state, .. }
                            if matches!(state, ToolState::Waiting | ToolState::Running) =>
                        {
                            *state = ToolState::Failed(prev::fl!("assistant-stopped"));
                        }
                        Entry::Reasoning { done, .. } => *done = true,
                        _ => {}
                    }
                }
            }
            PanelMessage::NewChat => {
                let model = panel.switching.take().or(panel.model.take());
                *panel = Panel {
                    chat_number: panel.chat_number + 1,
                    input_id: panel.input_id.clone(),
                    width: panel.width,
                    // An attached picture is found by its label in the words.
                    input: std::mem::take(&mut panel.input),
                    editor: panel.editor.take(),
                    attachments: std::mem::take(&mut panel.attachments),
                    captured: panel.captured,
                    ..Panel::new(model)
                };
                return operation::focus(panel.input_id.clone());
            }
            PanelMessage::Menu(open) => panel.menu_open = open,
            PanelMessage::Model(chosen) => {
                panel.menu_open = false;
                let Some(model) = self
                    .assistant_models
                    .iter()
                    .find(|m| m.id == chosen)
                    .cloned()
                else {
                    return Task::none();
                };
                if panel.switching.as_ref() == Some(&chosen) {
                    return Task::none();
                }
                let called_off = panel.switching.take().is_some();
                let same = match &panel.model {
                    Some(id) if panel.chat.is_some() => *id == chosen,
                    _ => self.panel_model(panel).is_some_and(|m| m.id == chosen),
                };
                if same && !called_off {
                    panel.model = Some(chosen);
                    return Task::none();
                }
                self.settings.assistant_model = Some(chosen.clone());
                self.save_settings();
                if same {
                    return Task::none();
                }
                if panel.chat.is_some() {
                    panel.switching = Some(chosen);
                    return fetch_key(id, panel.chat_number, model, PanelMessage::Switched);
                }
                panel.model = Some(chosen);
                if panel.unsent.is_some() {
                    return fetch_key(id, panel.chat_number, model, PanelMessage::Keyed);
                }
            }
            PanelMessage::Switched(number, model_id, key)
                if number == panel.chat_number && panel.switching.as_ref() == Some(&model_id) =>
            {
                panel.switching = None;
                let ready = key.and_then(|key| {
                    let (model, choice) = self
                        .assistant_models
                        .iter()
                        .find(|m| m.id == model_id)
                        .and_then(|m| Some((m, choice_of(m)?)))
                        .ok_or_else(|| prev::fl!("assistant-no-model"))?;
                    let no_key = key.as_deref().is_none_or(|key| key.trim().is_empty());
                    if choice.provider.needs_key() && no_key {
                        return Err(prev::fl!("settings-assistant-key-needed"));
                    }
                    Ok((shown_name(model), choice, key))
                });
                match (ready, &panel.chat) {
                    (Ok((name, choice, key)), Some(chat)) => {
                        chat.set_model(choice, key);
                        panel.model = Some(model_id);
                        panel
                            .entries
                            .push(Entry::Note(prev::fl!("assistant-switched", model = name)));
                    }
                    (Err(error), _) => panel.entries.push(Entry::Problem(error)),
                    _ => {}
                }
            }
            PanelMessage::ToggleReasoning(index) => {
                if let Some(Entry::Reasoning { open, .. }) = panel.entries.get_mut(index) {
                    *open = !*open;
                }
            }
            PanelMessage::Link(uri) => {
                return Task::perform(prev::portal::open_uri(uri), |_| Message::Nothing);
            }
            PanelMessage::OpenSettings => {
                self.settings_tab = super::super::super::settings_view::SettingsTab::Assistant;
                return self.perform(id, super::super::super::Action::Settings);
            }
            PanelMessage::Keyed(..) | PanelMessage::Switched(..) => {}
        }
        Task::none()
    }

    pub(super) fn chat_event(
        &mut self,
        id: DocId,
        panel: &mut Panel,
        event: Event,
    ) -> Task<Message> {
        if panel.pending_stops > 0 {
            if matches!(event, Event::Stopped) {
                panel.pending_stops -= 1;
            }
            return Task::none();
        }
        if let Event::Reasoning(more) = &event {
            match panel.entries.last_mut() {
                Some(Entry::Reasoning {
                    text, done: false, ..
                }) => text.push_str(more),
                _ => panel.entries.push(Entry::Reasoning {
                    text: more.trim_start().to_owned(),
                    done: false,
                    open: false,
                }),
            }
            return Task::none();
        }
        if let Some(Entry::Reasoning { done, .. }) = panel.entries.last_mut() {
            *done = true;
        }
        // No summary came, and there was nothing to leave out instead.
        if matches!(event, Event::Done | Event::Failed(_))
            && let Some((state, _)) = panel.tool_entry_mut(COMPACTING)
            && matches!(state, ToolState::Running)
        {
            *state = ToolState::Failed(prev::fl!("assistant-stopped"));
        }
        match event {
            Event::Reasoning(_) => {}
            Event::Text(more) => match panel.entries.last_mut() {
                Some(Entry::Reply(reply)) => reply.push_str(&more),
                _ => panel
                    .entries
                    .push(Entry::Reply(Box::new(markdown::Content::parse(&more)))),
            },
            Event::ToolCalls(calls) => {
                for call in &calls {
                    panel.entries.push(Entry::Tool {
                        id: call.id.clone(),
                        title: tools::find(&call.name)
                            .map_or_else(|| call.name.clone(), |t| t.title.to_owned()),
                        state: ToolState::Waiting,
                        picture: None,
                    });
                }
                panel.calls.extend(calls);
                return self.next_call(id, panel);
            }
            Event::Done | Event::Stopped => panel.busy = false,
            Event::Compacting => panel.entries.push(Entry::Tool {
                id: COMPACTING.to_owned(),
                title: prev::fl!("assistant-compacting"),
                state: ToolState::Running,
                picture: None,
            }),
            Event::Compacted | Event::Shortened => {
                for entry in &mut panel.entries {
                    if let Entry::Tool { id, state, .. } = entry
                        && id == COMPACTING
                        && matches!(state, ToolState::Running)
                    {
                        *state = ToolState::Done;
                    }
                }
                let model = self
                    .panel_model(panel)
                    .map(super::super::shown_name)
                    .unwrap_or_default();
                panel
                    .entries
                    .push(Entry::Note(if matches!(event, Event::Compacted) {
                        prev::fl!("assistant-compacted", model = model)
                    } else {
                        prev::fl!("assistant-shortened", model = model)
                    }));
            }
            Event::Failed(problem) => {
                panel.busy = false;
                let text = match self.panel_model(panel).map(|m| (choice_of(m), m)) {
                    Some((Some(choice), model)) => {
                        super::super::problem_text(&problem, choice.provider, &model.model)
                    }
                    _ => format!("{problem:?}"),
                };
                panel.entries.push(Entry::Problem(text));
            }
        }
        Task::none()
    }

    fn next_call(&mut self, id: DocId, panel: &mut Panel) -> Task<Message> {
        if panel.running {
            return Task::none();
        }
        let Some(call) = panel.calls.pop_front() else {
            if let Some(chat) = &panel.chat
                && !panel.results.is_empty()
            {
                chat.results(std::mem::take(&mut panel.results));
            }
            return Task::none();
        };
        panel.running = true;
        if let Some((state, _)) = panel.tool_entry_mut(&call.id) {
            *state = ToolState::Running;
        }
        let mut arguments = match call.arguments {
            Value::Object(arguments) => arguments,
            _ => serde_json::Map::new(),
        };
        if tools::takes_window(&call.name)
            && arguments.get("window").is_none_or(Value::is_null)
            && arguments.get("doc").is_none_or(Value::is_null)
        {
            arguments.insert("doc".to_owned(), json!(id.0));
        }
        let (number, turn, call_id) = (panel.chat_number, panel.turn, call.id);
        let local = Call::local(
            "tools/call",
            json!({ "name": call.name, "arguments": arguments }),
            move |outcome| {
                crate::post(External::Assistant(
                    id,
                    Heard::Tool(number, turn, call_id, outcome),
                ));
            },
        );
        let agent = self
            .panel_model(panel)
            .map_or_else(|| prev::fl!("assistant-title"), shown_name);
        self.run_tool_for_user(local, agent)
    }

    fn tool_answered(
        &mut self,
        id: DocId,
        panel: &mut Panel,
        call: String,
        outcome: Result<Value, Error>,
    ) -> Task<Message> {
        panel.running = false;
        let result = tool_result(call.clone(), outcome);
        let picture = result.content.iter().find_map(|part| match part {
            Content::Png(png) => picture(png),
            Content::Text(_) => None,
        });
        let new_state = if result.failed {
            let text = result
                .content
                .iter()
                .find_map(|part| match part {
                    Content::Text(t) => Some(t.clone()),
                    Content::Png(_) => None,
                })
                .unwrap_or_default();
            ToolState::Failed(text)
        } else {
            ToolState::Done
        };
        if let Some((state, shown)) = panel.tool_entry_mut(&call) {
            *state = new_state;
            if let Some(handle) = &picture {
                prev::memory_budget::incoming(prev::memory_budget::size(handle));
            }
            *shown = picture;
        }
        panel.results.push(result);
        self.next_call(id, panel)
    }
}
