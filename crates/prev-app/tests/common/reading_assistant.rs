use super::*;
pub(crate) use prev_app::app::reading_assistant::*;

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn the_launcher_has_only_the_chosen_application_as_an_argument() {
        let app = Path::new("/Applications/An app with spaces.app");
        let cmd = launch_command(app);
        assert_eq!(cmd.get_program(), "/usr/bin/open");
        assert_eq!(
            cmd.get_args().collect::<Vec<_>>(),
            ["-a", app.to_str().unwrap()]
        );
        assert_eq!(cmd.get_current_dir(), Some(Path::new("/")));
    }
    #[test]
    fn app_choice_rejects_a_document_or_an_empty_bundle() {
        let tmp = crate::app::test_folder();
        let fake = tmp.path().join("notes.app");
        std::fs::create_dir(&fake).unwrap();
        assert!(!application(&fake));
        assert!(!application(Path::new("/System/Applications")));
        assert!(application(Path::new("/System/Applications/TextEdit.app")));
    }
}

#[cfg(test)]
mod preference_tests {
    use super::*;
    #[test]
    fn changing_the_preference_only_remembers_the_application() {
        let scratch = crate::app::test_folder();
        let prefs = scratch.path().join("prefs.toml");
        let mut app = Prev::with_settings(prev_test_kit::settings(), Some(prefs.clone()), None);
        let id = window::Id::unique();
        let tab = app.new_tab(Content::Start(Default::default()));
        let doc = tab.id;
        app.windows
            .insert(id, Window::new(tab, Size::new(640., 900.)));
        let chosen = PathBuf::from("/System/Applications/TextEdit.app");
        let work = app.reading_app_chosen(doc, true, Some(chosen.clone()));
        assert!(
            iced_runtime::task::into_stream(work).is_none(),
            "Settings started a task"
        );
        assert_eq!(
            Settings::load_from(&prefs).unwrap().reading_assistant_app,
            Some(chosen.clone())
        );
        let work = app.reading_app_chosen(doc, false, None);
        assert!(iced_runtime::task::into_stream(work).is_none());
        assert_eq!(app.settings.reading_assistant_app, Some(chosen.clone()));
        app.settings_path = Some(prefs.join("not-a-folder"));
        let _ = app.update(Message::ClearReadingApp);
        assert!(app.settings_error.is_some());
        assert_eq!(app.settings.reading_assistant_app, Some(chosen));
    }
}

#[test]
fn ask_external_copy_is_explicit_and_never_launches_with_content() {
    let destination = prev::ask::Destination::App(Some("/Applications/Test.app".into()));
    let draft = prev::ask::Draft::text("心 \nΔ 🧪".into());
    let mut copied = Vec::new();
    let (path, notice) = external_transfer(
        &destination,
        &draft,
        |_| true,
        |data| {
            copied.push(data.text.clone());
            Ok(())
        },
    )
    .unwrap();
    assert_eq!(copied.as_slice(), std::slice::from_ref(&draft.text));
    assert_eq!(notice, "Copied for Test — press ⌘V to paste");
    assert_eq!(launch_command(&path).get_args().count(), 2);
    assert!(external_transfer(&destination, &draft, |_| false, |_| panic!("invalid app")).is_err());
}
