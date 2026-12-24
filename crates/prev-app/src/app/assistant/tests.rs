use super::*;

#[test]
fn a_late_model_check_cannot_change_a_new_form_or_announce_an_unsaved_model() {
    let mut app = Prev::with_settings(Default::default(), None, None);
    let folder = tempfile::tempdir().unwrap();
    app.models_path = Some(folder.path().to_owned());
    let model = AssistantModel {
        id: "ollama-paper".into(),
        provider: "ollama".into(),
        model: "paper".into(),
        address: None,
        context: None,
        name: None,
        vision: None,
        other: toml::Table::new(),
    };
    let current = iced::widget::Id::unique();
    app.model_form.typed = "paper".into();
    app.model_form.attempt = Some(current.clone());
    app.model_form.adding = Some("paper".into());
    let _ = app.model_settings(ModelMessage::Tried(
        iced::widget::Id::unique(),
        model.clone(),
        Err(Problem::Key),
    ));
    assert!(app.model_form.status.is_none());
    assert_eq!(app.model_form.adding.as_deref(), Some("paper"));
    let _ = app.model_settings(ModelMessage::Tried(current, model, Ok(())));
    assert!(matches!(app.model_form.status, Some(Err(_))));
    assert!(app.assistant_models.is_empty());
    assert_eq!(app.model_form.typed, "paper");
}
