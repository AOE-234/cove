//! Headless panel → live Chat → loopback → panel → actual PDF tool handler.
//! Hold an event in the delivery queue to exercise Stop after the network
//! callback, before the application has had a chance to run the tool.
use super::*;
use crate::app::save_tests::{Driver, form_in_folder, notes_on_disk};
use prev_assist::{ModelChoice, Provider};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::mpsc;
use std::time::Duration;

#[test]
fn assistant_note_only_reaches_its_pdf_and_stopped_calls_stay_stopped() {
    let (_first, a) = form_in_folder();
    let (_second, b) = form_in_folder();
    let untouched = std::fs::read(&b).unwrap();
    let mut driver = Driver::timed(15);
    let first = driver.open(&a);
    let second = driver.open(&b);
    let doc = driver.prev.doc(first);
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}/v1", listener.local_addr().unwrap());
    let server = std::thread::spawn(move || {
        for label in ["cancelled", "accepted"] {
            let (mut socket, _) = listener.accept().unwrap();
            socket
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            let mut reader = BufReader::new(&mut socket);
            let mut len = 0;
            loop {
                let mut header = String::new();
                assert_ne!(reader.read_line(&mut header).unwrap(), 0);
                if header.trim().is_empty() {
                    break;
                }
                if let Some(n) = header.to_lowercase().strip_prefix("content-length:") {
                    len = n.trim().parse().unwrap();
                }
            }
            let mut bytes = vec![0; len];
            reader.read_exact(&mut bytes).unwrap();
            let request: Value = serde_json::from_slice(&bytes).unwrap();
            assert!(
                request["tools"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|t| t["function"]["name"] == "add_note")
            );
            // Omit window and doc deliberately. The panel must supply A
            // even though the last document opened was B.
            let args = json!({"page":1,"x":40,"y":60,"text":label});
            let call = json!({"index":0,"id":label,"type":"function",
                "function":{"name":"add_note","arguments":args.to_string()}});
            let chunk =
                json!({"choices":[{"delta":{"tool_calls":[call]},"finish_reason":"tool_calls"}]});
            write!(socket,"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\ndata: {chunk}\n\ndata: [DONE]\n\n").unwrap();
        }
    });
    let (tx, rx) = mpsc::channel();
    let chat = Chat::start(
        ModelChoice {
            provider: Provider::OpenAiCompatible,
            model: "fixture".into(),
            address: Some(address),
            context: None,
            vision: None,
        },
        None,
        INSTRUCTIONS.into(),
        tools::assistant_specs(&driver.prev, doc),
        move |e| {
            let _ = tx.send(e);
        },
    )
    .unwrap();
    let mut panel = Panel::new(None);
    panel.chat = Some(chat);
    driver.prev.tab_mut(doc).unwrap().assistant = Some(panel);
    let update = |driver: &mut Driver, message| {
        let task = driver.prev.panel_update(doc, message);
        driver.add(task);
    };
    let deliver = |driver: &mut Driver, event| {
        let task = driver.prev.panel_heard(doc, Heard::Chat(0, event));
        driver.add(task);
    };
    let receive = || rx.recv_timeout(Duration::from_secs(5)).unwrap();
    update(&mut driver, PanelMessage::Input("stop this".into()));
    update(&mut driver, PanelMessage::Send);
    let queued = receive();
    assert!(matches!(queued, Event::ToolCalls(_)));
    update(&mut driver, PanelMessage::Stop);
    update(&mut driver, PanelMessage::Input("grade A".into()));
    update(&mut driver, PanelMessage::Send);
    deliver(&mut driver, queued);
    assert!(
        !driver
            .prev
            .tab_mut(doc)
            .unwrap()
            .assistant
            .as_ref()
            .unwrap()
            .running,
        "a tool queued before Stop was dispatched after Stop"
    );
    let stopped = receive();
    assert!(matches!(stopped, Event::Stopped));
    deliver(&mut driver, stopped);
    let accepted = receive();
    assert!(matches!(accepted, Event::ToolCalls(_)));
    deliver(&mut driver, accepted);
    server.join().unwrap();
    driver.quit(second);
    assert!(driver.run_until(Duration::from_secs(20), |d| d.exited));
    assert_eq!(notes_on_disk(&a), ["accepted"]);
    assert!(notes_on_disk(&b).is_empty());
    assert_eq!(std::fs::read(&b).unwrap(), untouched);
}

#[test]
fn stopped_key_lookup_cannot_consume_the_next_message() {
    let (_dir, path) = form_in_folder();
    let mut driver = Driver::new();
    let window = driver.open(&path);
    let doc = driver.prev.doc(window);
    let mut panel = Panel::new(None);
    panel.unsent = Some("cancelled".into());
    panel.busy = true;
    panel.entries.push(Entry::Reasoning {
        text: "thinking".into(),
        done: false,
        open: false,
    });
    driver.prev.tab_mut(doc).unwrap().assistant = Some(panel);
    let _ = driver.prev.panel_update(doc, PanelMessage::Stop);
    let panel = driver
        .prev
        .tab_mut(doc)
        .unwrap()
        .assistant
        .as_mut()
        .unwrap();
    assert!(matches!(
        panel.entries.last(),
        Some(Entry::Reasoning { done: true, .. })
    ));
    panel.unsent = Some("next".into());
    let _ = driver
        .prev
        .panel_update(doc, PanelMessage::Keyed(0, "old".into(), Ok(None)));
    let panel = driver
        .prev
        .tab_mut(doc)
        .unwrap()
        .assistant
        .as_ref()
        .unwrap();
    assert_eq!(panel.unsent.as_deref(), Some("next"));
    assert!(panel.chat.is_none());
}
