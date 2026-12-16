//! A context-menu choice is a draft. It never starts a conversation.
use std::path::PathBuf;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Destination {
    #[default]
    Panel,
    App(Option<PathBuf>),
}

impl Destination {
    pub fn from_settings(settings: &prev_store::settings::Settings) -> Self {
        if settings.uses_assistant_panel() {
            Self::Panel
        } else {
            Self::App(settings.reading_assistant_app.clone())
        }
    }

    pub fn name(&self) -> &str {
        match self {
            Self::Panel => "Assistant",
            Self::App(path) => path
                .as_deref()
                .and_then(|p| p.file_stem())
                .and_then(|s| s.to_str())
                .unwrap_or("AI App"),
        }
    }

    pub fn label(&self) -> String {
        format!("Ask {}…", self.name())
    }
}

#[derive(Clone)]
pub struct Draft {
    pub text: String,
    pub image: Option<crate::paste::FigureData>,
}

impl std::fmt::Debug for Draft {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Draft")
            .field("image", &self.image.is_some())
            .finish_non_exhaustive()
    }
}

impl Draft {
    pub fn text(text: String) -> Self {
        Self { text, image: None }
    }
}

#[test]
fn ask_menu_follows_the_actual_preference() {
    use prev_store::settings::{AssistantMode, Settings};
    let mut settings = Settings {
        assistant_mode: AssistantMode::ExternalApp,
        reading_assistant_app: Some("/Applications/Example.app".into()),
        ..Settings::default()
    };
    assert_eq!(
        Destination::from_settings(&settings).label(),
        "Ask Example…"
    );
    settings.reading_assistant_app = Some("/Applications/Study Buddy.app".into());
    assert_eq!(
        Destination::from_settings(&settings).label(),
        "Ask Study Buddy…"
    );
    settings.assistant_mode = AssistantMode::SidePanel;
    assert_eq!(
        Destination::from_settings(&settings).label(),
        "Ask Assistant…"
    );
}
