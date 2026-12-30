use super::*;
use prev_assist::{ModelChoice, Provider};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::mpsc;
use std::time::Duration;

const DOC: DocId = DocId(0);

fn model(id: &str, provider: &str, address: &str) -> AssistantModel {
    AssistantModel {
        id: id.into(),
        provider: provider.into(),
        model: id.into(),
        address: Some(address.into()),
        context: None,
        name: None,
        vision: None,
        other: Default::default(),
    }
}

fn server() -> (String, mpsc::Receiver<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}/v1", listener.local_addr().unwrap());
    let (sender, asked) = mpsc::channel();
    std::thread::spawn(move || {
        let (mut socket, _) = listener.accept().unwrap();
        socket
            .set_read_timeout(Some(Duration::from_secs(30)))
            .unwrap();
        let mut reader = BufReader::new(&mut socket);
        let mut length = 0;
        loop {
            let mut header = String::new();
            assert_ne!(reader.read_line(&mut header).unwrap(), 0);
            if header.trim().is_empty() {
                break;
            }
            if let Some(n) = header.to_lowercase().strip_prefix("content-length:") {
                length = n.trim().parse().unwrap();
            }
        }
        let mut body = vec![0; length];
        reader.read_exact(&mut body).unwrap();
        write!(
            socket,
            "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\ndata: [DONE]\n\n"
        )
        .unwrap();
        let _ = sender.send(String::from_utf8(body).unwrap());
    });
    (address, asked)
}

fn asked(server: &mpsc::Receiver<String>) -> String {
    server.recv_timeout(Duration::from_secs(30)).unwrap()
}

fn app(models: Vec<AssistantModel>) -> (tempfile::TempDir, Prev) {
    let folder = tempfile::tempdir().unwrap();
    let settings = folder.path().join("settings.toml");
    let mut app = Prev::with_settings(Default::default(), Some(settings), None);
    app.assistant_models = models;
    (folder, app)
}

fn chatting_with(id: &str, address: &str) -> Panel {
    let choice = ModelChoice {
        provider: Provider::OpenAiCompatible,
        model: id.into(),
        address: Some(address.into()),
        context: None,
        vision: None,
    };
    let mut panel = Panel::new(Some(id.into()));
    panel.chat = Some(Chat::start(choice, None, String::new(), vec![], |_| {}).unwrap());
    panel
}

fn shown<'a>(app: &'a Prev, panel: &Panel) -> Option<&'a str> {
    app.panel_model(panel).map(|m| m.id.as_str())
}

fn questions(panel: &Panel) -> usize {
    let asked = |entry: &&Entry| matches!(entry, Entry::User(_));
    panel.entries.iter().filter(asked).count()
}

#[test]
fn a_chat_stays_with_its_model_until_the_key_of_the_next_one_is_there() {
    let (old, old_asked) = server();
    let (_folder, mut app) = app(vec![
        model("old", "open-ai-compatible", &old),
        model("cloud", "anthropic", "http://127.0.0.1:9"),
        model("local", "open-ai-compatible", "http://127.0.0.1:9/v1"),
    ]);
    let mut panel = chatting_with("old", &old);
    panel.input = "What is on this page?".into();
    let choose = |id: &str| PanelMessage::Model(id.into());

    for key in [Err("The keychain is locked.".to_owned()), Ok(None)] {
        let task = app.panel_message(DOC, &mut panel, choose("cloud"));
        assert!(task.units() > 0, "its key is asked for");
        assert_eq!(shown(&app, &panel), Some("old"));
        let _ = app.panel_message(DOC, &mut panel, PanelMessage::Send);
        assert_eq!((questions(&panel), panel.busy), (0, false));
        assert_eq!(panel.input, "What is on this page?");
        let switched = PanelMessage::Switched(0, "cloud".into(), key);
        let _ = app.panel_message(DOC, &mut panel, switched);
        assert_eq!(shown(&app, &panel), Some("old"));
        assert!(matches!(panel.entries.last(), Some(Entry::Problem(_))));
    }
    assert!(old_asked.try_recv().is_err());
    let _ = app.panel_message(DOC, &mut panel, PanelMessage::Send);
    assert!(asked(&old_asked).contains("What is on this page?"));
    panel.busy = false;

    let _ = app.panel_message(DOC, &mut panel, choose("local"));
    let _ = app.panel_message(DOC, &mut panel, choose("cloud"));
    let late = PanelMessage::Switched(0, "local".into(), Ok(None));
    let _ = app.panel_message(DOC, &mut panel, late);
    assert_eq!(shown(&app, &panel), Some("old"));
    let last = PanelMessage::Switched(0, "cloud".into(), Ok(Some("made-up".into())));
    let _ = app.panel_message(DOC, &mut panel, last);
    assert_eq!(shown(&app, &panel), Some("cloud"));
    assert!(matches!(panel.entries.last(), Some(Entry::Note(_))));

    let _ = app.panel_message(DOC, &mut panel, choose("local"));
    let _ = app.panel_message(DOC, &mut panel, choose("cloud"));
    let late = PanelMessage::Switched(0, "local".into(), Ok(None));
    let _ = app.panel_message(DOC, &mut panel, late);
    assert_eq!(shown(&app, &panel), Some("cloud"));
    assert_eq!(app.settings.assistant_model.as_deref(), Some("cloud"));
}

#[test]
fn a_first_question_goes_only_to_the_model_chosen_last() {
    let (first, first_asked) = server();
    let (second, second_asked) = server();
    let (_folder, mut app) = app(vec![
        model("first", "open-ai-compatible", &first),
        model("second", "open-ai-compatible", &second),
    ]);
    let mut panel = Panel::new(Some("first".into()));
    panel.input = "What is on this page?".into();
    let _ = app.panel_message(DOC, &mut panel, PanelMessage::Send);
    let _ = app.panel_message(DOC, &mut panel, PanelMessage::Model("second".into()));
    for id in ["first", "second"] {
        let keyed = PanelMessage::Keyed(0, id.into(), Ok(None));
        let _ = app.panel_message(DOC, &mut panel, keyed);
    }
    assert_eq!(shown(&app, &panel), Some("second"));
    assert!(asked(&second_asked).contains("What is on this page?"));
    assert!(first_asked.try_recv().is_err());
}

#[test]
fn a_question_does_not_go_to_a_model_that_was_removed() {
    let (removed, removed_asked) = server();
    let (kept, kept_asked) = server();
    for left in [
        vec![],
        vec![model("kept", "open-ai-compatible", kept.as_str())],
    ] {
        let any = !left.is_empty();
        let (_folder, mut app) = app(left);
        let mut panel = chatting_with("removed", &removed);
        panel.input = "What is on this page?".into();
        let _ = app.panel_message(DOC, &mut panel, PanelMessage::Send);
        assert_eq!((questions(&panel), panel.busy), (0, false));
        assert_eq!(panel.input, "What is on this page?");
        if any {
            let switched = PanelMessage::Switched(0, "kept".into(), Ok(None));
            let _ = app.panel_message(DOC, &mut panel, switched);
            let _ = app.panel_message(DOC, &mut panel, PanelMessage::Send);
            assert!(asked(&kept_asked).contains("What is on this page?"));
        } else {
            assert!(matches!(panel.entries.last(), Some(Entry::Problem(_))));
        }
    }
    assert!(removed_asked.try_recv().is_err());
}

#[test]
fn a_new_chat_keeps_the_width_and_the_words_not_yet_sent() {
    let (_folder, mut app) = app(vec![]);
    let mut panel = Panel::new(None);
    panel.width.value = 520.;
    panel.entries.push(Entry::User("earlier".into()));
    let image = prev::paste::FigureData::encode(prev_pdf::engine::Bitmap {
        width: 1,
        height: 1,
        pixels: vec![0, 5, 10, 255],
    })
    .unwrap();
    panel.insert_draft(prev::ask::Draft {
        text: "[Figure]".into(),
        image: Some(image),
    });
    panel.insert_draft(prev::ask::Draft::text("What does it show?".into()));
    let words = panel.input.clone();
    let _ = app.panel_message(DOC, &mut panel, PanelMessage::NewChat);
    assert!(panel.entries.is_empty() && panel.chat.is_none());
    assert_eq!((panel.width.value, &panel.input), (520., &words));
    assert_eq!(panel.editor.as_ref().unwrap().text(), words);
    assert_eq!((panel.attachments.len(), panel.captured), (1, true));
}

#[test]
fn a_summary_that_did_not_come_does_not_run_on_for_ever() {
    let (_folder, mut app) = app(vec![]);
    let mut panel = Panel::new(None);
    for event in [Event::Compacting, Event::Text("fine".into()), Event::Done] {
        let _ = app.chat_event(DOC, &mut panel, event);
    }
    let running = |entry: &Entry| {
        matches!(
            entry,
            Entry::Tool {
                state: ToolState::Running,
                ..
            }
        )
    };
    assert_eq!(panel.entries.len(), 2);
    assert!(!panel.entries.iter().any(running));
}

fn figure() -> prev::ask::Draft {
    let image = prev::paste::FigureData::encode(prev_pdf::engine::Bitmap {
        width: 1,
        height: 1,
        pixels: vec![0, 5, 10, 255],
    });
    prev::ask::Draft {
        text: "[Figure]".into(),
        image: Some(image.unwrap()),
    }
}

#[test]
fn a_picture_whose_question_failed_does_not_go_with_the_next_one() {
    let (address, asked_for) = server();
    let mut blind = model("blind", "open-ai-compatible", &address);
    blind.vision = Some(false);
    let sees = model("sees", "open-ai-compatible", &address);
    let (_folder, mut app) = app(vec![sees, blind]);
    let mut panel = Panel::new(Some("sees".into()));
    let mut ask = |panel: &mut Panel, message| drop(app.panel_message(DOC, panel, message));
    for blind in [false, true] {
        panel.insert_draft(figure());
        ask(&mut panel, PanelMessage::Send);
        if blind {
            ask(&mut panel, PanelMessage::Model("blind".into()));
            let keyed = PanelMessage::Keyed(0, "blind".into(), Ok(None));
            ask(&mut panel, keyed);
        } else {
            let failed = PanelMessage::Keyed(0, "sees".into(), Err("no key".into()));
            ask(&mut panel, failed);
        }
        assert!(matches!(panel.entries.last(), Some(Entry::Problem(_))));
        assert!(panel.unsent_images.is_empty() && panel.chat.is_none() && !panel.busy);
    }
    assert!(asked_for.try_recv().is_err());
}

#[test]
fn a_picture_goes_when_its_own_label_is_taken_out() {
    let (_folder, mut app) = app(vec![]);
    let mut panel = Panel::new(None);
    panel.insert_draft(figure());
    panel.insert_draft(figure());
    assert_eq!(panel.input, "[Figure]\n\n[Figure] (2)");
    panel.editor = None;
    let _ = app.panel_message(
        DOC,
        &mut panel,
        PanelMessage::Input("See [Figure] (2)".into()),
    );
    let left: Vec<_> = panel
        .attachments
        .iter()
        .map(|(label, _)| &**label)
        .collect();
    assert_eq!(left, ["[Figure] (2)"]);
    let _ = app.panel_message(DOC, &mut panel, PanelMessage::Input("[Figure".into()));
    assert!(panel.attachments.is_empty());
}
