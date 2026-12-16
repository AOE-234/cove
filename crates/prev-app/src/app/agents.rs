//! Outside control: calls over the optional MCP control channel (`--features mcp`).

#[cfg(not(feature = "mcp"))]
mod disabled {
    use iced::{Element, Task, window};
    use prev::control::Call;

    use super::super::{DocId, Message, Prev};

    #[derive(Default)]
    pub struct Agents;

    impl Prev {
        pub(in crate::app) fn control(&mut self, call: Call) -> Task<Message> {
            call.reply(Err(prev::control::Error::new(
                prev::control::code::OFF,
                "Outside control requires building with --features mcp.",
            )));
            Task::none()
        }

        pub(in crate::app) fn run_answered(&mut self, _id: DocId, _allow: bool) -> Task<Message> {
            Task::none()
        }

        pub(in crate::app) fn doc_gone(&mut self, _id: DocId) {}

        pub(in crate::app) fn agent_answered(&mut self, _allow: bool) -> Task<Message> {
            Task::none()
        }

        pub(in crate::app) fn outside_control_off(&mut self) {}

        pub(in crate::app) fn has_agent_prompt(&self, _id: window::Id) -> bool {
            false
        }

        pub(in crate::app) fn answer_prompt(
            &mut self,
            _id: window::Id,
            _allow: bool,
        ) -> Option<Task<Message>> {
            None
        }

        pub(in crate::app) fn agent_prompt(&self, _id: window::Id) -> Option<Element<'_, Message>> {
            None
        }
    }
}

#[cfg(not(feature = "mcp"))]
pub use disabled::Agents;

#[cfg(feature = "mcp")]
mod mcp_agents {
    use std::collections::BTreeSet;
    use std::time::{Duration, Instant};

    use iced::{Element, Task, window};
    use prev::control::{Call, Error, code};
    use prev::ui::button::Kind;
    use prev::ui::{self, Icon, component};
    use serde_json::{Value, json};

    use super::super::tools::{self, Answer, Tool};
    use super::super::{DocId, Message, Prev};

    pub(in crate::app) const WAITING: &str = "prev/waiting";
    const OFF_MESSAGE: &str = "Outside control is off in prev's Settings.";
    const ANSWER_DELAY: Duration = Duration::from_millis(700);

    #[derive(Default)]
    pub struct Agents {
        prompts: Vec<Prompt>,
        declined: BTreeSet<String>,
        shown_at: Option<Instant>,
        approvals: Vec<Approval>,
    }

    struct Approval {
        doc: DocId,
        agent: String,
        tool: &'static Tool,
        arguments: Value,
        answer: Answer,
        shown_at: Option<Instant>,
    }

    struct Prompt {
        name: String,
        shown: String,
        waiting: Vec<Call>,
    }

    fn agent(params: &Value) -> (String, String) {
        let name = params["name"].as_str().unwrap_or_default().trim();
        let name = if name.is_empty() { "agent" } else { name };
        let shown = params["title"]
            .as_str()
            .map(str::trim)
            .filter(|t| !t.is_empty())
            .unwrap_or(name);
        (name.to_owned(), shown.to_owned())
    }

    fn ready(shown_at: Option<Instant>) -> bool {
        shown_at.is_some_and(|shown| shown.elapsed() >= ANSWER_DELAY)
    }

    fn notice_prompt(id: window::Id) -> Task<Message> {
        Task::batch([
            Task::perform(prev::bg::delay(ANSWER_DELAY), |_| Message::AgentPromptReady),
            window::request_user_attention(id, Some(window::UserAttention::Critical)),
        ])
    }

    fn declined(agent: &str) -> Error {
        Error::new(
            code::DECLINED,
            format!("The user did not allow {agent} to control prev."),
        )
    }

    fn prompt_dialog<'a>(
        title: String,
        body: String,
        ready: bool,
        deny: Message,
        allow: Message,
    ) -> Element<'a, Message> {
        component::dialog(
            iced::widget::space().width(iced::Fill).height(iced::Fill),
            Some(Icon::Lock),
            title,
            body,
            vec![
                ui::button(Kind::Text, prev::fl!("agent-prompt-deny"))
                    .on_press_maybe(ready.then_some(deny))
                    .into(),
                ui::button(Kind::Filled, prev::fl!("agent-prompt-allow"))
                    .on_press_maybe(ready.then_some(allow))
                    .into(),
            ],
        )
    }

    impl Prev {
        pub(in crate::app) fn control(&mut self, call: Call) -> Task<Message> {
            let answer = match call.method.as_str() {
                "ping" => Ok(json!({
                    "protocol": prev::control::PROTOCOL,
                    "version": env!("CARGO_PKG_VERSION"),
                    "build": env!("PREV_COMMIT"),
                    "development": !prev_store::paths::PRODUCTION,
                })),
                "tools/list" => Ok(json!({ "tools": tools::list(&self.settings.ask_before) })),
                _ if !self.settings.outside_control => Err(Error::new(code::OFF, OFF_MESSAGE)),
                "agent/hello" => {
                    let (name, shown) = agent(&call.params);
                    call.reply(Ok(Value::Null));
                    return self.ask_about(name, shown, None);
                }
                "tools/call" => {
                    let (name, shown) = agent(&call.params["agent"]);
                    if self.settings.allowed_agents.contains(&name) {
                        return self.run_tool(call, shown);
                    } else if self.agents.declined.contains(&name) {
                        Err(declined(&shown))
                    } else {
                        return self.ask_about(name, shown, Some(call));
                    }
                }
                method => Err(Error::new(
                    code::METHOD_NOT_FOUND,
                    format!("prev has no method {method}"),
                )),
            };
            call.reply(answer);
            Task::none()
        }

        fn ask_about(&mut self, name: String, shown: String, call: Option<Call>) -> Task<Message> {
            if self.settings.allowed_agents.contains(&name) || self.agents.declined.contains(&name)
            {
                return call.map_or_else(Task::none, |call| self.control(call));
            }
            if let Some(call) = &call {
                call.note(
                    WAITING,
                    json!({
                        "message": format!(
                            "Waiting for the user to allow {shown} to control prev; prev asks in its window."
                        ),
                    }),
                );
            }
            if let Some(prompt) = self.agents.prompts.iter_mut().find(|p| p.name == name) {
                prompt.waiting.extend(call);
                return Task::none();
            }
            self.agents.prompts.push(Prompt {
                name,
                shown,
                waiting: call.into_iter().collect(),
            });
            if self.agents.prompts.len() == 1 {
                self.prompt_shown()
            } else {
                Task::none()
            }
        }

        fn prompt_shown(&mut self) -> Task<Message> {
            self.agents.shown_at = Some(Instant::now());
            self.prompt_window().map_or_else(Task::none, notice_prompt)
        }

        pub(in crate::app) fn ask_to_run(
            &mut self,
            id: DocId,
            agent: String,
            tool: &'static Tool,
            arguments: Value,
            answer: Answer,
        ) -> Task<Message> {
            let Some((window, _)) = self.locate(id) else {
                return Task::none();
            };
            let first = !self.agents.approvals.iter().any(|asked| asked.doc == id);
            answer.note(&format!(
                "Waiting for the user to allow {} in prev's window {}, \"{}\". Tell them prev is asking.",
                tool.name,
                tools::number(window),
                self.tab(id).unwrap().content.title(),
            ));
            self.agents.approvals.push(Approval {
                doc: id,
                agent,
                tool,
                arguments,
                answer,
                shown_at: first.then(Instant::now),
            });
            if first {
                notice_prompt(window)
            } else {
                Task::none()
            }
        }

        pub(in crate::app) fn run_answered(&mut self, id: DocId, allow: bool) -> Task<Message> {
            let Some((window, _)) = self.locate(id) else {
                return Task::none();
            };
            let Some(index) = self.agents.approvals.iter().position(|a| a.doc == id) else {
                return Task::none();
            };
            if !ready(self.agents.approvals[index].shown_at) {
                return Task::none();
            }
            let asked = self.agents.approvals.remove(index);
            let mut tasks = Vec::new();
            if allow {
                tasks.push(asked.tool.start(self, asked.arguments, asked.answer));
            } else {
                asked.answer.send(Err(Error::new(
                    code::DECLINED,
                    format!("The user did not allow {}.", asked.tool.name),
                )));
            }
            if let Some(next) = self.agents.approvals.iter_mut().find(|a| a.doc == id) {
                next.shown_at = Some(Instant::now());
                tasks.push(notice_prompt(window));
            }
            Task::batch(tasks)
        }

        pub(in crate::app) fn doc_gone(&mut self, id: DocId) {
            self.agents.approvals.retain(|asked| {
                if asked.doc == id {
                    asked.answer.send(Err(Error::new(
                        code::DECLINED,
                        format!(
                            "The window closed before the user allowed {}.",
                            asked.tool.name
                        ),
                    )));
                }
                asked.doc != id
            });
        }

        pub(in crate::app) fn agent_answered(&mut self, allow: bool) -> Task<Message> {
            if self.agents.prompts.is_empty() || !ready(self.agents.shown_at) {
                return Task::none();
            }
            let prompt = self.agents.prompts.remove(0);
            if allow {
                self.settings.allowed_agents.push(prompt.name);
                self.save_settings();
            } else {
                self.agents.declined.insert(prompt.name);
            }
            let mut tasks = Vec::new();
            for call in prompt.waiting {
                if allow {
                    tasks.push(self.run_tool(call, prompt.shown.clone()));
                } else {
                    call.reply(Err(declined(&prompt.shown)));
                }
            }
            if self.agents.prompts.is_empty() {
                self.agents.shown_at = None;
            } else {
                tasks.push(self.prompt_shown());
            }
            Task::batch(tasks)
        }

        pub(in crate::app) fn outside_control_off(&mut self) {
            for prompt in self.agents.prompts.drain(..) {
                for call in prompt.waiting {
                    call.reply(Err(Error::new(code::OFF, OFF_MESSAGE)));
                }
            }
            for asked in self.agents.approvals.drain(..) {
                asked.answer.send(Err(Error::new(code::OFF, OFF_MESSAGE)));
            }
            self.agents.shown_at = None;
        }

        fn prompt_window(&self) -> Option<window::Id> {
            self.focused
                .filter(|id| self.windows.contains_key(id))
                .or_else(|| self.windows.keys().next().copied())
        }

        fn shows_connect_prompt(&self, id: window::Id) -> bool {
            !self.agents.prompts.is_empty() && self.prompt_window() == Some(id)
        }

        pub(in crate::app) fn has_agent_prompt(&self, id: window::Id) -> bool {
            self.shows_connect_prompt(id)
                || self
                    .active(id)
                    .is_some_and(|doc| self.agents.approvals.iter().any(|a| a.doc == doc))
        }

        pub(in crate::app) fn answer_prompt(
            &mut self,
            id: window::Id,
            allow: bool,
        ) -> Option<Task<Message>> {
            if self.shows_connect_prompt(id) {
                Some(self.agent_answered(allow))
            } else if let Some(doc) = self.active(id)
                && self.agents.approvals.iter().any(|a| a.doc == doc)
            {
                Some(self.run_answered(doc, allow))
            } else {
                None
            }
        }

        pub(in crate::app) fn agent_prompt(&self, id: window::Id) -> Option<Element<'_, Message>> {
            if self.shows_connect_prompt(id) {
                let agent = self.agents.prompts[0].shown.as_str();
                return Some(prompt_dialog(
                    prev::fl!("agent-prompt-title", agent = agent),
                    prev::fl!("agent-prompt-body", agent = agent),
                    ready(self.agents.shown_at),
                    Message::AgentAnswered(false),
                    Message::AgentAnswered(true),
                ));
            }
            let doc = self.active(id)?;
            let asked = self.agents.approvals.iter().find(|a| a.doc == doc)?;
            let agent = asked.agent.as_str();
            let title = match asked.tool.kind {
                tools::Kind::Read => prev::fl!("agent-ask-read", agent = agent),
                tools::Kind::View => prev::fl!("agent-ask-view", agent = agent),
                tools::Kind::Markup => prev::fl!("agent-ask-markup", agent = agent),
                tools::Kind::Edit => prev::fl!("agent-ask-edit", agent = agent),
                tools::Kind::Sign => prev::fl!("agent-ask-sign", agent = agent),
                tools::Kind::Redact => prev::fl!("agent-ask-redact", agent = agent),
                tools::Kind::Export => prev::fl!("agent-ask-export", agent = agent),
                tools::Kind::Print => prev::fl!("agent-ask-print", agent = agent),
            };
            let mut body = prev::fl!("agent-ask-body", agent = agent, tool = asked.tool.title);
            if asked.tool.kind.is_final() {
                body = format!("{body} {}", prev::fl!("agent-ask-final"));
            }
            Some(prompt_dialog(
                title,
                body,
                ready(asked.shown_at),
                Message::RunAnswered(doc, false),
                Message::RunAnswered(doc, true),
            ))
        }
    }
}

#[cfg(feature = "mcp")]
pub use mcp_agents::Agents;
#[cfg(feature = "mcp")]
pub(super) use mcp_agents::WAITING;
