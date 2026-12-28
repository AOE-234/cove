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

#[test]
fn models_another_app_changed_are_there_when_a_window_comes_to_the_front() {
    use iced::futures::{StreamExt, executor::block_on};
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("assistant.toml");
    let mut app = Prev::with_settings(Default::default(), None, None);
    app.models_path = Some(path.clone());
    let _ = app.load_models();
    let names = |app: &mut Prev| {
        let task = app.update(Message::WindowFocused(iced::window::Id::unique()));
        let mut heard = 0;
        if let Some(mut stream) = iced_runtime::task::into_stream(task) {
            while let Some(action) = block_on(stream.next()) {
                let iced_runtime::Action::Output(message) = action else {
                    continue;
                };
                heard += usize::from(matches!(message, Message::Models(_)));
                let _ = app.update(message);
            }
        }
        let names: Vec<_> = app
            .assistant_models
            .iter()
            .map(|m| m.model.clone())
            .collect();
        (heard, names.join(" "))
    };
    assert_eq!(names(&mut app), (0, String::new()));
    for (model, all) in [("one", "one"), ("another", "one another")] {
        prev::ui::assistant::change(&path, |models| {
            models.push(AssistantModel {
                id: format!("ollama-{model}"),
                provider: "ollama".into(),
                model: model.into(),
                address: None,
                context: None,
                name: None,
                vision: None,
                other: toml::Table::new(),
            });
        })
        .unwrap();
        assert_eq!(names(&mut app), (1, all.to_owned()));
        assert_eq!(names(&mut app), (0, all.to_owned()));
    }
}
