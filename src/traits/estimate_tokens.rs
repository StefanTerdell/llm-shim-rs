mod media;
mod text;

use indexmap::IndexMap;
use serde_json::Value;

use crate::{
    apis::chat_completion::models::api::{
        common::CommonChatCompletionMessage,
        request::common::{
            ChatCompletionRequestMessage, ChatCompletionRequestMessageContent,
            ChatCompletionRequestMessageContentPart, CommonChatCompletionRequestBody,
        },
        response::common::ChatCompletionResponseMessage,
    },
    apis::completions::models::api::request::{CommonCompletionRequestBody, CompletionPrompt},
    apis::decisions::models::api::request::DecisionsRequestBody,
    apis::embeddings::models::api::request::{EmbeddingsInput, EmbeddingsRequestBody},
    apis::messages::models::api::{
        common::{ContentBlock, ContentBlockDelta},
        request::common::{CommonMessagesRequestBody, MessageContent, MessageParam},
    },
    apis::rerank::models::api::request::RerankRequestBody,
    apis::responses::models::api::{
        common::{ContentPart, OutputItem, ReasoningPart},
        request::common::{CommonResponsesRequestBody, ResponsesInput},
    },
    apis::systemone::models::api::request::SystemOneRequestBody,
};

use text::TextCounter;

const PRIMING_OVERHEAD: f64 = 8.0;
const MESSAGE_OVERHEAD: f64 = 4.0;
const TOOL_CALL_OVERHEAD: f64 = 8.0;
const TOOLS_OVERHEAD: f64 = 120.0;
const TOOL_DEFINITION_RATIO: f64 = 0.85;

pub trait EstimateTokens {
    fn estimate_tokens_unrounded(&self) -> f64;

    fn estimate_tokens(&self) -> u32 {
        self.estimate_tokens_unrounded().ceil() as u32
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct TokenCounter {
    exact: f64,
}

impl TokenCounter {
    pub(crate) fn add(&mut self, part: &(impl EstimateTokens + ?Sized)) -> u32 {
        let before = self.exact.ceil();
        self.exact += part.estimate_tokens_unrounded();
        (self.exact.ceil() - before) as u32
    }
}

fn json(value: &Value) -> f64 {
    let mut counter = TextCounter::default();
    counter.push_json(value);
    counter.tokens()
}

fn tools(additional_properties: &IndexMap<String, Value>) -> f64 {
    ["tools", "functions"]
        .iter()
        .filter_map(|key| additional_properties.get(*key))
        .filter(|tools| tools.as_array().is_some_and(|tools| !tools.is_empty()))
        .map(|tools| TOOLS_OVERHEAD + TOOL_DEFINITION_RATIO * json(tools))
        .sum()
}

fn sum<'a, T: EstimateTokens + ?Sized + 'a>(items: impl IntoIterator<Item = &'a T>) -> f64 {
    items
        .into_iter()
        .map(EstimateTokens::estimate_tokens_unrounded)
        .sum()
}

impl EstimateTokens for str {
    fn estimate_tokens_unrounded(&self) -> f64 {
        let mut counter = TextCounter::default();
        counter.push(self);
        counter.tokens()
    }
}

impl EstimateTokens for String {
    fn estimate_tokens_unrounded(&self) -> f64 {
        self.as_str().estimate_tokens_unrounded()
    }
}

impl<T: EstimateTokens> EstimateTokens for Option<T> {
    fn estimate_tokens_unrounded(&self) -> f64 {
        sum(self)
    }
}

impl EstimateTokens for Value {
    fn estimate_tokens_unrounded(&self) -> f64 {
        let object = match self {
            Value::Null => return 0.0,
            Value::String(text) => {
                return media::data_uri(text).unwrap_or_else(|| text.estimate_tokens_unrounded());
            }
            Value::Array(parts) => return sum(parts),
            Value::Object(object) => object,
            Value::Bool(_) | Value::Number(_) => return json(self),
        };

        let field = |name: &str| object.get(name).map_or(0.0, |value| sum([value]));

        match object.get("type").and_then(Value::as_str) {
            Some("image" | "image_url" | "input_image") => media::image(self),
            Some("input_audio" | "audio") => media::audio(self),
            Some("video" | "video_url" | "input_video") => media::video(),
            Some("file" | "input_file") => media::document(self),
            Some("document") => match self["source"]["type"].as_str() {
                Some("text") => self["source"]["data"].estimate_tokens_unrounded(),
                Some("content") => self["source"]["content"].estimate_tokens_unrounded(),
                _ => media::document(self),
            },
            Some("message") => MESSAGE_OVERHEAD + field("content"),
            Some("reasoning") => field("summary") + field("content"),
            Some("function_call") => TOOL_CALL_OVERHEAD + field("name") + field("arguments"),
            Some("function_call_output") => MESSAGE_OVERHEAD + field("output"),
            Some("tool_result") => MESSAGE_OVERHEAD + field("content"),
            Some("refusal") => field("refusal"),
            None if object.contains_key("role") => MESSAGE_OVERHEAD + field("content"),
            _ if object.get("text").is_some_and(Value::is_string) => field("text"),
            _ => json(self),
        }
    }
}

impl EstimateTokens for CommonChatCompletionRequestBody {
    fn estimate_tokens_unrounded(&self) -> f64 {
        PRIMING_OVERHEAD + sum(&self.messages) + tools(&self.additional_properties)
    }
}

impl EstimateTokens for ChatCompletionRequestMessage {
    fn estimate_tokens_unrounded(&self) -> f64 {
        MESSAGE_OVERHEAD
            + self.common.estimate_tokens_unrounded()
            + match &self.content {
                Some(ChatCompletionRequestMessageContent::Text(text)) => {
                    text.estimate_tokens_unrounded()
                }
                Some(ChatCompletionRequestMessageContent::Parts(parts)) => sum(parts),
                None => 0.0,
            }
    }
}

impl EstimateTokens for ChatCompletionRequestMessageContentPart {
    fn estimate_tokens_unrounded(&self) -> f64 {
        match self {
            Self::Text { text, .. } => text.estimate_tokens_unrounded(),
            Self::Other(part) => part.estimate_tokens_unrounded(),
        }
    }
}

impl EstimateTokens for CommonChatCompletionMessage {
    fn estimate_tokens_unrounded(&self) -> f64 {
        let reasoning = sum(self.reasoning_content()) + sum(self.reasoning());

        let tool_calls: f64 = self
            .tool_calls
            .iter()
            .flatten()
            .map(|call| {
                let overhead = match call.function.name {
                    Some(_) => TOOL_CALL_OVERHEAD,
                    None => 0.0,
                };

                overhead + sum(&call.function.name) + sum(&call.function.arguments)
            })
            .sum();

        reasoning + tool_calls
    }
}

impl EstimateTokens for ChatCompletionResponseMessage {
    fn estimate_tokens_unrounded(&self) -> f64 {
        self.common.estimate_tokens_unrounded() + sum(self.content())
    }
}

impl EstimateTokens for CommonMessagesRequestBody {
    fn estimate_tokens_unrounded(&self) -> f64 {
        PRIMING_OVERHEAD
            + self.system.estimate_tokens_unrounded()
            + sum(&self.messages)
            + tools(&self.additional_properties)
    }
}

impl EstimateTokens for MessageParam {
    fn estimate_tokens_unrounded(&self) -> f64 {
        MESSAGE_OVERHEAD + self.content.estimate_tokens_unrounded()
    }
}

impl EstimateTokens for MessageContent {
    fn estimate_tokens_unrounded(&self) -> f64 {
        match self {
            MessageContent::Text(text) => text.estimate_tokens_unrounded(),
            MessageContent::Blocks(blocks) => sum(blocks),
        }
    }
}

impl EstimateTokens for ContentBlock {
    fn estimate_tokens_unrounded(&self) -> f64 {
        match self {
            ContentBlock::Text { text, .. } => text.estimate_tokens_unrounded(),
            ContentBlock::Thinking { thinking, .. } => thinking.estimate_tokens_unrounded(),
            ContentBlock::ToolUse { name, input, .. } => {
                let input = match input.as_object() {
                    Some(input) if input.is_empty() => 0.0,
                    _ => json(input),
                };

                TOOL_CALL_OVERHEAD + name.estimate_tokens_unrounded() + input
            }
            ContentBlock::Other(block) => block.estimate_tokens_unrounded(),
        }
    }
}

impl EstimateTokens for ContentBlockDelta {
    fn estimate_tokens_unrounded(&self) -> f64 {
        match self {
            ContentBlockDelta::TextDelta { text, .. } => text.estimate_tokens_unrounded(),
            ContentBlockDelta::ThinkingDelta { thinking, .. } => {
                thinking.estimate_tokens_unrounded()
            }
            ContentBlockDelta::InputJsonDelta { partial_json, .. } => {
                partial_json.estimate_tokens_unrounded()
            }
            ContentBlockDelta::SignatureDelta { .. } | ContentBlockDelta::Other(_) => 0.0,
        }
    }
}

impl EstimateTokens for CommonResponsesRequestBody {
    fn estimate_tokens_unrounded(&self) -> f64 {
        let instructions = match &self.instructions {
            Some(instructions) => MESSAGE_OVERHEAD + instructions.estimate_tokens_unrounded(),
            None => 0.0,
        };

        let input = match &self.input {
            ResponsesInput::Text(text) => MESSAGE_OVERHEAD + text.estimate_tokens_unrounded(),
            ResponsesInput::Items(items) => sum(items),
        };

        PRIMING_OVERHEAD + instructions + input + tools(&self.additional_properties)
    }
}

impl EstimateTokens for OutputItem {
    fn estimate_tokens_unrounded(&self) -> f64 {
        match self {
            OutputItem::Message { content, .. } => sum(content),
            OutputItem::Reasoning {
                summary, content, ..
            } => sum(summary) + sum(content.iter().flatten()),
            OutputItem::FunctionCall {
                name, arguments, ..
            } => {
                TOOL_CALL_OVERHEAD
                    + name.estimate_tokens_unrounded()
                    + arguments.estimate_tokens_unrounded()
            }
            OutputItem::Other(_) => 0.0,
        }
    }
}

impl EstimateTokens for ContentPart {
    fn estimate_tokens_unrounded(&self) -> f64 {
        match self {
            ContentPart::OutputText { text, .. } | ContentPart::ReasoningText { text, .. } => {
                text.estimate_tokens_unrounded()
            }
            ContentPart::Refusal { refusal, .. } => refusal.estimate_tokens_unrounded(),
            ContentPart::Other(_) => 0.0,
        }
    }
}

impl EstimateTokens for ReasoningPart {
    fn estimate_tokens_unrounded(&self) -> f64 {
        sum(self.text())
    }
}

impl EstimateTokens for EmbeddingsRequestBody {
    fn estimate_tokens_unrounded(&self) -> f64 {
        match &self.input {
            EmbeddingsInput::Text(text) => text.estimate_tokens_unrounded(),
            EmbeddingsInput::Texts(texts) => sum(texts),
            EmbeddingsInput::Tokens(tokens) => tokens.len() as f64,
            EmbeddingsInput::TokenBatches(batches) => token_batches(batches),
        }
    }
}

impl EstimateTokens for CommonCompletionRequestBody {
    fn estimate_tokens_unrounded(&self) -> f64 {
        match &self.prompt {
            CompletionPrompt::Text(text) => text.estimate_tokens_unrounded(),
            CompletionPrompt::Texts(texts) => sum(texts),
            CompletionPrompt::Tokens(tokens) => tokens.len() as f64,
            CompletionPrompt::TokenBatches(batches) => token_batches(batches),
        }
    }
}

fn token_batches(batches: &[Vec<u32>]) -> f64 {
    batches.iter().map(|batch| batch.len() as f64).sum()
}

impl EstimateTokens for RerankRequestBody {
    fn estimate_tokens_unrounded(&self) -> f64 {
        self.query.estimate_tokens_unrounded() + sum(&self.documents)
    }
}

impl EstimateTokens for SystemOneRequestBody {
    /// Every question reads the state once, so the state is counted per question.
    fn estimate_tokens_unrounded(&self) -> f64 {
        questions(&self.state, self.questions.values())
    }
}

impl EstimateTokens for DecisionsRequestBody {
    /// Every question reads the shared input once, so the input is counted per question.
    fn estimate_tokens_unrounded(&self) -> f64 {
        questions(&self.input, &self.questions)
    }
}

fn questions<Q: serde::Serialize>(
    shared: &impl EstimateTokens,
    questions: impl IntoIterator<Item = Q>,
) -> f64 {
    let shared = shared.estimate_tokens_unrounded();

    questions
        .into_iter()
        .map(|question| shared + serde_json::to_value(question).map_or(0.0, |q| json(&q)))
        .sum()
}
