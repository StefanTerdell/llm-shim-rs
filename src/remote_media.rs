use serde_json::Value;

use crate::apis::{
    chat_completion::models::api::request::common::{
        ChatCompletionRequestMessageContent, ChatCompletionRequestMessageContentPart,
        CommonChatCompletionRequestBody,
    },
    decisions::models::api::request::DecisionsRequestBody,
    embeddings::models::api::request::EmbeddingsRequestBody,
    messages::models::api::{
        common::ContentBlock,
        request::common::{CommonMessagesRequestBody, MessageContent},
    },
    rerank::models::api::request::RerankRequestBody,
    responses::models::api::request::common::{CommonResponsesRequestBody, ResponsesInput},
    systemone::models::api::request::SystemOneRequestBody,
};

const LOCATION_FIELDS: [&str; 4] = ["image_url", "video_url", "audio_url", "file_url"];
const CONTENT_FIELDS: [&str; 4] = ["image", "video", "audio", "file_data"];
const TOOL_CALL_FIELDS: [&str; 2] = ["input", "arguments"];

#[derive(Clone, Copy)]
enum Parts {
    Any,
    Typed,
}

impl Parts {
    fn remote_media_in(self, value: &Value) -> bool {
        let fields = match value {
            Value::Array(items) => return items.iter().any(|item| self.remote_media_in(item)),
            Value::Object(fields) => fields,
            _ => return false,
        };
        let can_be_media = match self {
            Parts::Any => true,
            Parts::Typed => fields.get("type").is_some_and(Value::is_string),
        };

        fields.iter().any(|(name, value)| {
            let name = name.as_str();
            let is_remote = can_be_media
                && if LOCATION_FIELDS.contains(&name) {
                    any_location(value, is_remote_location)
                } else if CONTENT_FIELDS.contains(&name) {
                    any_location(value, is_absolute_url)
                } else if name == "source" {
                    value["url"].as_str().is_some_and(is_remote_location)
                } else if name == "input_audio" {
                    value["data"].as_str().is_some_and(is_absolute_url)
                } else {
                    false
                };

            is_remote || (!TOOL_CALL_FIELDS.contains(&name) && self.remote_media_in(value))
        })
    }
}

fn any_location(value: &Value, is_remote: fn(&str) -> bool) -> bool {
    match value {
        Value::String(location) => is_remote(location),
        Value::Array(values) => values.iter().any(|value| any_location(value, is_remote)),
        Value::Object(fields) => fields
            .get("url")
            .and_then(Value::as_str)
            .is_some_and(is_remote),
        _ => false,
    }
}

fn is_remote_location(location: &str) -> bool {
    let location = location.trim_start();

    !location.is_empty()
        && !location
            .get(..5)
            .is_some_and(|scheme| scheme.eq_ignore_ascii_case("data:"))
}

fn is_absolute_url(text: &str) -> bool {
    text.trim_start()
        .split_once("://")
        .is_some_and(|(scheme, _)| {
            scheme.starts_with(|c: char| c.is_ascii_alphabetic())
                && scheme
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
        })
}

pub(crate) fn in_chat_completion(body: &CommonChatCompletionRequestBody) -> bool {
    body.messages.iter().any(|message| match &message.content {
        Some(ChatCompletionRequestMessageContent::Parts(parts)) => {
            parts.iter().any(|part| match part {
                ChatCompletionRequestMessageContentPart::Text { .. } => false,
                ChatCompletionRequestMessageContentPart::Other(part) => {
                    Parts::Any.remote_media_in(part)
                }
            })
        }
        Some(ChatCompletionRequestMessageContent::Text(_)) | None => false,
    })
}

pub(crate) fn in_messages(body: &CommonMessagesRequestBody) -> bool {
    body.messages
        .iter()
        .map(|message| &message.content)
        .chain(&body.system)
        .any(|content| match content {
            MessageContent::Text(_) => false,
            MessageContent::Blocks(blocks) => blocks.iter().any(|block| match block {
                ContentBlock::Text { .. }
                | ContentBlock::Thinking { .. }
                | ContentBlock::ToolUse { .. } => false,
                ContentBlock::Other(block) => Parts::Any.remote_media_in(block),
            }),
        })
}

pub(crate) fn in_responses(body: &CommonResponsesRequestBody) -> bool {
    match &body.input {
        ResponsesInput::Text(_) => false,
        ResponsesInput::Items(items) => items.iter().any(|item| Parts::Any.remote_media_in(item)),
    }
}

pub(crate) fn in_embeddings(body: &EmbeddingsRequestBody) -> bool {
    body.additional_properties
        .iter()
        .any(|(_, value)| Parts::Any.remote_media_in(value))
}

pub(crate) fn in_rerank(body: &RerankRequestBody) -> bool {
    body.documents
        .iter()
        .chain([&body.query])
        .any(|value| Parts::Any.remote_media_in(value))
}

pub(crate) fn in_decisions(body: &DecisionsRequestBody) -> bool {
    Parts::Typed.remote_media_in(&body.input)
}

pub(crate) fn in_systemone(body: &SystemOneRequestBody) -> bool {
    Parts::Typed.remote_media_in(&body.state)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde::de::DeserializeOwned;
    use serde_json::json;

    const REMOTE: &str = "https://example.com/a.png";
    const EMBEDDED: &str = "data:image/png;base64,aGk=";

    fn parse<T: DeserializeOwned>(mut body: Value) -> T {
        body["model"] = json!("m");
        serde_json::from_value(body).unwrap()
    }

    fn chat(part: Value) -> bool {
        let messages = json!([{"role": "user", "content": [{"type": "text", "text": "x"}, part]}]);
        in_chat_completion(&parse(json!({"messages": messages})))
    }

    fn messages(block: Value) -> bool {
        let messages = json!([{"role": "user", "content": [block]}]);
        in_messages(&parse(json!({"messages": messages})))
    }

    fn responses(item: Value) -> bool {
        in_responses(&parse(json!({"input": [item]})))
    }

    #[test]
    fn finds_remote_media_and_accepts_embedded_media_in_every_api() {
        for (url, remote) in [
            (REMOTE, true),
            (" HTTP://10.0.0.1/", true),
            ("file:///etc/passwd", true),
            ("//10.0.0.1/a.png", true),
            (EMBEDDED, false),
            ("DATA:image/png;base64,aGk=", false),
        ] {
            for found in [
                chat(json!({"type": "image_url", "image_url": {"url": url}})),
                chat(json!({"type": "video_url", "video_url": {"url": url}})),
                chat(json!({"type": "audio_url", "audio_url": {"url": url}})),
                chat(json!({"image_url": url})),
                messages(json!({"type": "image", "source": {"type": "url", "url": url}})),
                messages(
                    json!({"type": "tool_result", "tool_use_id": "t", "content": [
                        {"type": "image", "source": {"type": "url", "url": url}}
                    ]}),
                ),
                responses(json!({"role": "user", "content": [
                    {"type": "input_image", "image_url": url}
                ]})),
                responses(json!({"role": "user", "content": [
                    {"type": "input_file", "file_url": url}
                ]})),
                responses(
                    json!({"type": "function_call_output", "call_id": "c", "output": [
                        {"type": "input_image", "image_url": url}
                    ]}),
                ),
                in_rerank(&parse(json!({"query": "q", "documents": [
                    {"content": [{"type": "image_url", "image_url": {"url": url}}]}
                ]}))),
                in_embeddings(&parse(json!({"input": "x", "messages": [
                    {"role": "user", "content": [{"type": "image_url", "image_url": {"url": url}}]}
                ]}))),
                in_decisions(&parse(json!({"questions": [], "input": [
                    {"role": "user", "content": [{"type": "input_image", "image_url": url}]}
                ]}))),
            ] {
                assert_eq!(found, remote, "{url}");
            }
        }
    }

    #[test]
    fn finds_urls_in_place_of_a_files_content() {
        assert!(chat(json!({"type": "image", "image": REMOTE})));
        assert!(chat(json!({"type": "video", "video": ["aGk=", REMOTE]})));
        assert!(chat(json!({"type": "file", "file": {"file_data": REMOTE}})));
        assert!(chat(
            json!({"type": "input_audio", "input_audio": {"data": REMOTE}})
        ));
        assert!(!chat(json!({"type": "image", "image": "aGk="})));
        assert!(!chat(
            json!({"type": "file", "file": {"file_data": "data:application/pdf;base64,aGk="}})
        ));
    }

    #[test]
    fn links_that_are_not_media_are_accepted() {
        assert!(!chat(json!({"type": "text", "text": REMOTE})));
        assert!(!messages(
            json!({"type": "tool_use", "id": "t", "name": "f", "input": {"image_url": REMOTE}})
        ));
        assert!(!messages(
            json!({"type": "server_tool_use", "id": "t", "name": "f", "input": {"image_url": REMOTE}})
        ));
        assert!(!messages(
            json!({"type": "document", "source": {"type": "text", "data": REMOTE}})
        ));
        assert!(!messages(
            json!({"type": "search_result", "source": REMOTE, "content": []})
        ));
        assert!(!responses(
            json!({"type": "function_call", "name": "f", "arguments": REMOTE})
        ));

        let tool = json!({"name": "edit", "parameters": {"properties": {"image_url": {"type": "string"}}}});
        let body = json!({"messages": [], "tools": [{"type": "function", "function": tool}]});
        assert!(!in_chat_completion(&parse(body)));

        let state = json!({"questions": {}, "state": {"ticket": {"image_url": REMOTE}}});
        assert!(!in_systemone(&parse(state)));
    }
}
