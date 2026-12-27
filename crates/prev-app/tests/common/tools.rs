use crate::app::{Content, Prev};
use iced::window;
use prev::control::Call;
use prev::filetype::FileKind;
pub(crate) use prev_app::app::tools::*;
use prev_store::settings;
use serde_json::{Value, json};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn schemas_leave_out_what_only_a_validator_needs() {
        for tool in TOOLS.iter() {
            let schema = (tool.schema)();
            let text = schema.to_string();
            for left_out in [
                "\"$defs\"",
                "\"$ref\"",
                "\"anyOf\"",
                "\"format\"",
                "\"null\"",
                "\\n",
            ] {
                assert!(
                    !text.contains(left_out),
                    "{}: {left_out} in {text}",
                    tool.name
                );
            }
        }
        let highlight = (find("highlight").expect("highlight").schema)();
        assert_eq!(highlight["properties"]["style"]["enum"][0], "highlight");
        assert_eq!(highlight["properties"]["page"]["type"], "integer");
    }

    #[test]
    fn each_window_gets_the_tools_for_its_file() {
        use read::Shows;
        let names: Vec<String> = specs(&settings::AskBefore::default())
            .into_iter()
            .map(|tool| tool.name)
            .collect();
        assert_eq!(names.len(), 13);
        let kept = |shows, several| -> Vec<&str> {
            names
                .iter()
                .filter(|name| fits(name, shows, several))
                .map(String::as_str)
                .collect()
        };
        let pdf = kept(Shows::Pdf, false);
        assert!(
            pdf.contains(&"page_text") && pdf.contains(&"highlight") && pdf.contains(&"add_note")
        );
        assert!(!pdf.contains(&"render_image") && !pdf.contains(&"list_windows"));
        let image = kept(Shows::Image, false);
        assert!(
            image.contains(&"render_image")
                && image.contains(&"go_to_page")
                && image.contains(&"add_note")
        );
        assert!(!image.contains(&"page_text") && !image.contains(&"highlight"));
        let markdown = kept(Shows::Markdown, false);
        assert!(markdown.contains(&"search") && markdown.contains(&"page_text"));
        assert!(!markdown.contains(&"highlight") && !markdown.contains(&"render_image"));
        // More windows bring list_windows to choose between them.
        assert!(kept(Shows::Pdf, true).contains(&"list_windows"));
        // A window without a file yet keeps all but list_windows.
        assert_eq!(kept(Shows::Start, false).len(), names.len() - 1);
    }

    #[test]
    fn window_and_document_inputs_keep_their_targets() {
        use super::super::{Document, MarkdownWindow, Size, Window};
        use std::path::PathBuf;

        let mut app = Prev::with_settings(settings::Settings::default(), None, None);
        let tab = |app: &mut Prev, name: &str| {
            let path = PathBuf::from(name);
            let (markdown, _) = MarkdownWindow::open(path.clone());
            app.new_tab(Content::Document(Document {
                path,
                kind: Ok(Some(FileKind::Markdown)),
                pdf: None,
                images: None,
                markdown: Some(Box::new(markdown)),
            }))
        };
        let first = tab(&mut app, "/nested/private/active.md");
        let second = tab(&mut app, "/nested/other/background.md");
        let background = second.id;
        let id = window::Id::unique();
        let mut window = Window::new(first, Size::new(600.0, 600.0));
        window.tabs.push(second);
        app.windows.insert(id, window);
        let original = app.settings.ask_before.reading;
        for required in [true, false] {
            app.settings.ask_before.reading = required;
            let info = assistant_specs(&app, background)
                .into_iter()
                .find(|tool| tool.name == "document_info")
                .unwrap();
            assert_eq!(info.description.contains("asks the user"), required);
        }
        app.settings.ask_before.reading = original;

        let ask = |app: &mut Prev, name: &str, arguments: Value| {
            let (send, receive) = std::sync::mpsc::channel();
            let call = Call::local(
                "tools/call",
                json!({"name": name, "arguments": arguments}),
                move |result| {
                    send.send(result).unwrap();
                },
            );
            let _ = app.run_tool_for_user(call, "test".into());
            receive
                .recv_timeout(std::time::Duration::from_secs(5))
                .expect("tool answered")
        };
        let active = ask(&mut app, "document_info", json!({"window": number(id)})).unwrap();
        assert_eq!(active["structuredContent"]["file"], "active.md");
        let read = ask(&mut app, "document_info", json!({"doc": background.0})).unwrap();
        assert_eq!(read["structuredContent"]["file"], "background.md");
        let view = ask(&mut app, "current_view", json!({"window": number(id)})).unwrap();
        assert_eq!(view["structuredContent"]["file"], "active.md");
        let listed = ask(&mut app, "list_windows", json!({})).unwrap();
        let files: Vec<&str> = listed["structuredContent"]["windows"]
            .as_array()
            .unwrap()
            .iter()
            .map(|w| w["file"].as_str().unwrap())
            .collect();
        assert_eq!(files, vec!["active.md", "background.md"]);
        let refused = ask(
            &mut app,
            "go_to_page",
            json!({"doc": background.0, "page": 1}),
        )
        .unwrap_err();
        assert_eq!(refused.message, "Select this document first.");
    }

    #[test]
    fn names_are_unique_and_snake_case() {
        let mut names: Vec<_> = TOOLS.iter().map(|tool| tool.name).collect();
        assert!(names.iter().all(|name| {
            !name.is_empty() && name.chars().all(|c| c.is_ascii_lowercase() || c == '_')
        }));
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), TOOLS.len());
    }

    #[test]
    fn every_schema_is_an_object() {
        for tool in TOOLS.iter() {
            let schema = (tool.schema)();
            assert_eq!(schema["type"], "object", "{}: {schema}", tool.name);
            assert!(schema["properties"].is_object(), "{}: {schema}", tool.name);
            assert!(schema.get("$schema").is_none(), "{}", tool.name);
        }
    }

    #[test]
    fn list_has_what_mcp_needs() {
        let ask = settings::AskBefore {
            marking_up: true,
            ..settings::AskBefore::default()
        };
        let list = list(&ask);
        for tool in list.as_array().unwrap() {
            for field in ["name", "title", "description", "inputSchema", "annotations"] {
                assert!(tool.get(field).is_some(), "{field} in {tool}");
            }
        }
        assert_eq!(list[0]["annotations"]["readOnlyHint"], true);
        let described = |name: &str| {
            list.as_array()
                .unwrap()
                .iter()
                .find(|tool| tool["name"] == name)
                .unwrap()["description"]
                .as_str()
                .unwrap()
                .to_owned()
        };
        assert!(described("highlight").contains("asks the user"));
        assert!(!described("list_windows").contains("asks the user"));
    }

    #[test]
    fn outputs_become_mcp_results() {
        let json = Output::Json(json!({ "a": 1 })).into_result();
        assert_eq!(json["structuredContent"]["a"], 1);
        assert_eq!(json["content"][0]["text"], r#"{"a":1}"#);
        let png = Output::Png(vec![1, 2, 3], "note".to_owned()).into_result();
        assert_eq!(png["content"][0]["type"], "image");
        assert_eq!(png["content"][0]["data"], "AQID");
        assert_eq!(png["content"][0]["mimeType"], "image/png");
        assert_eq!(png["content"][1]["text"], "note");
    }
}

mod markup;
mod read;
