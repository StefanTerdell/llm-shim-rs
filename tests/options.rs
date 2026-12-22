mod support;

use async_trait::async_trait;
use llm_shim::{
    apis::chat_completion::{
        chat_completion,
        models::{
            api::response::ChatCompletionResponse,
            lib::options::{ChatCompletionOptions, OutputTokenCounting},
        },
        streaming::streaming_chat_completion,
    },
    error::Error,
    traits::max_tps::MaxTps,
};
use serde_json::json;
use support::*;
use tokio_stream::StreamExt;

struct FixedTps(f32);

#[async_trait]
impl MaxTps for FixedTps {
    async fn get(&self) -> Option<f32> {
        Some(self.0)
    }
}

#[tokio::test]
async fn top_level_chat_completion_accepts_a_borrowed_throttler() {
    let server = MockSse::start(Script::sse([data(delta(0, "hi")), done()])).await;
    let throttler = FixedTps(1000.0);
    let options = ChatCompletionOptions::default().with_max_tps(&throttler);

    let response = chat_completion(&server.url, streaming_request(json!({})), options)
        .await
        .unwrap();

    let ChatCompletionResponse::Streaming(mut stream) = response else {
        panic!("expected a streaming response");
    };
    let mut count = 0;
    while let Some(event) = stream.next().await {
        event.unwrap();
        count += 1;
    }
    assert_eq!(count, 2);
}

#[tokio::test]
async fn logprobs_token_counting_is_on_by_default() {
    let server = MockSse::start(Script::sse([done()])).await;

    let options = ChatCompletionOptions::default();
    assert_eq!(options.output_token_counting, OutputTokenCounting::Logprobs);

    let mut stream = streaming_chat_completion(&server.url, streaming_request(json!({})), options)
        .await
        .unwrap();
    while stream.next().await.is_some() {}

    assert_eq!(server.single_request()["logprobs"], json!(true));
}

#[tokio::test]
async fn estimate_counting_leaves_logprobs_untouched_in_the_request() {
    let server = MockSse::start(Script::sse([data(delta(0, "hello there")), done()])).await;

    let options =
        ChatCompletionOptions::default().with_output_token_counting(OutputTokenCounting::Estimate);

    let mut stream = streaming_chat_completion(&server.url, streaming_request(json!({})), options)
        .await
        .unwrap();
    let mut events = vec![];
    while let Some(event) = stream.next().await {
        events.push(event.unwrap());
    }

    let sent = server.single_request();
    assert!(sent.get("logprobs").is_none(), "sent: {sent}");
    assert_eq!(sent["stream_options"]["include_usage"], json!(true));

    let llm_shim::apis::chat_completion::models::lib::streaming::response::StreamingChatCompletionEvent::Done { stats } =
        events.last().unwrap()
    else {
        panic!("expected Done");
    };
    assert!(stats.output_tokens_is_estimate);
    assert!(stats.output_tokens > 0);
}

#[tokio::test]
async fn estimate_counting_still_forwards_logprobs_the_caller_asked_for() {
    let server = MockSse::start(Script::sse([done()])).await;

    let options =
        ChatCompletionOptions::default().with_output_token_counting(OutputTokenCounting::Estimate);

    let mut stream = streaming_chat_completion(
        &server.url,
        streaming_request(json!({"logprobs": true})),
        options,
    )
    .await
    .unwrap();
    while stream.next().await.is_some() {}

    assert_eq!(server.single_request()["logprobs"], json!(true));
}

mod non_streaming_mode {
    use super::*;
    use llm_shim::{
        apis::chat_completion::models::api::request::non_streaming::NonStreamingChatCompletionRequestBody,
        non_streaming_mode::NonStreamingMode,
    };

    fn request() -> NonStreamingChatCompletionRequestBody {
        serde_json::from_value(json!({
            "model": "test-model",
            "messages": [{"role": "user", "content": "hello"}],
        }))
        .unwrap()
    }

    #[test]
    fn defaults_to_virtual() {
        assert_eq!(
            ChatCompletionOptions::default().non_streaming_mode,
            NonStreamingMode::Virtual
        );
    }

    #[tokio::test]
    async fn real_mode_sends_a_plain_request_and_parses_a_json_body() {
        let server = MockSse::start(Script::json(json!({
            "object": "chat.completion",
            "choices": [{"index": 0, "message": {"role": "assistant", "content": "hi"}}],
            "usage": {"prompt_tokens": 1, "completion_tokens": 1, "total_tokens": 2}
        })))
        .await;

        let options =
            ChatCompletionOptions::default().with_non_streaming_mode(NonStreamingMode::Real);
        let response = chat_completion(&server.url, request(), options)
            .await
            .unwrap();

        let ChatCompletionResponse::NonStreaming(response) = response else {
            panic!("expected non-streaming");
        };
        assert_eq!(response.body.choices[0].message.content(), Some("hi"));
        assert!(
            server
                .single_request()
                .get("stream")
                .is_none_or(|s| s == &json!(false))
        );
    }

    #[tokio::test]
    async fn virtual_mode_streams_and_folds_by_default() {
        let server = MockSse::start(Script::sse([data(delta(0, "hi")), done()])).await;

        let response = chat_completion(&server.url, request(), None).await.unwrap();

        let ChatCompletionResponse::NonStreaming(response) = response else {
            panic!("expected non-streaming");
        };
        assert_eq!(response.body.choices[0].message.content(), Some("hi"));
        assert_eq!(server.single_request()["stream"], json!(true));
    }
}

#[tokio::test]
async fn rejects_remote_media_only_when_asked_and_before_sending() {
    let server = MockSse::start(Script::sse([data(delta(0, "hi")), done()])).await;
    let body = |url: &str| {
        streaming_request(json!({"messages": [{"role": "user", "content": [
            {"type": "image_url", "image_url": {"url": url}}
        ]}]}))
    };
    let (remote, embedded) = ("https://example.com/a.png", "data:image/png;base64,aGk=");
    let reject = || ChatCompletionOptions::default().with_reject_remote_media(true);

    let refused = streaming_chat_completion(&server.url, body(remote), reject()).await;
    assert!(matches!(refused, Err(Error::RemoteMedia)));
    assert!(server.requests().is_empty());

    for (body, options) in [
        (body(embedded), reject()),
        (body(remote), ChatCompletionOptions::default()),
    ] {
        assert!(
            streaming_chat_completion(&server.url, body, options)
                .await
                .is_ok()
        );
    }
    assert_eq!(server.requests().len(), 2);
}
