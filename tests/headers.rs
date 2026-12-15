mod support;

use llm_shim::{
    apis::{
        chat_completion::{
            models::lib::options::ChatCompletionOptions, streaming::streaming_chat_completion,
        },
        embeddings::{
            embeddings,
            models::{api::request::EmbeddingsRequestBody, lib::options::EmbeddingsOptions},
        },
    },
    credentials::Credentials,
};
use reqwest::header::{HeaderMap, HeaderName, HeaderValue};
use serde_json::json;
use support::*;
use tokio_stream::StreamExt;

fn request() -> EmbeddingsRequestBody {
    serde_json::from_value(json!({"model": "m", "input": "hi"})).unwrap()
}

fn header_map(pairs: &[(&'static str, &'static str)]) -> HeaderMap {
    pairs
        .iter()
        .map(|(name, value)| {
            (
                HeaderName::from_static(name),
                HeaderValue::from_static(value),
            )
        })
        .collect()
}

#[tokio::test]
async fn headers_are_sent() {
    let server = MockSse::start(Script::json(json!({"data": []}))).await;
    embeddings(
        &server.embeddings_url,
        request(),
        EmbeddingsOptions::default()
            .with_headers(header_map(&[("x-tenant", "acme"), ("x-a", "1")])),
    )
    .await
    .unwrap();

    let headers = server.single_request_headers();
    assert_eq!(headers["x-tenant"], "acme");
    assert_eq!(headers["x-a"], "1");
}

#[tokio::test]
async fn headers_replace_credentials_of_the_same_name() {
    let server = MockSse::start(Script::json(json!({"data": []}))).await;
    embeddings(
        &server.embeddings_url,
        request(),
        EmbeddingsOptions::default()
            .with_credentials(Credentials::x_api_key("from-credentials"))
            .with_headers(header_map(&[("x-api-key", "from-headers")])),
    )
    .await
    .unwrap();

    let headers = server.single_request_headers();
    assert_eq!(
        headers.get_all("x-api-key").iter().collect::<Vec<_>>(),
        ["from-headers"]
    );
}

#[tokio::test]
async fn credentials_are_kept_alongside_headers() {
    let server = MockSse::start(Script::json(json!({"data": []}))).await;
    embeddings(
        &server.embeddings_url,
        request(),
        EmbeddingsOptions::default()
            .with_credentials(Credentials::bearer("tok"))
            .with_headers(header_map(&[("x-tenant", "acme")])),
    )
    .await
    .unwrap();

    let headers = server.single_request_headers();
    assert_eq!(headers["authorization"], "Bearer tok");
    assert_eq!(headers["x-tenant"], "acme");
}

#[tokio::test]
async fn streaming_chat_completion_sends_headers() {
    let server = MockSse::start(Script::sse([data(delta(0, "hi")), done()])).await;
    let mut stream = streaming_chat_completion(
        &server.url,
        streaming_request(json!({})),
        ChatCompletionOptions::default().with_headers(header_map(&[("x-tenant", "acme")])),
    )
    .await
    .unwrap();
    while let Some(event) = stream.next().await {
        event.unwrap();
    }

    assert_eq!(server.single_request_headers()["x-tenant"], "acme");
}
