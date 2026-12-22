use base64::{Engine, prelude::BASE64_STANDARD};
use llm_shim::prelude::*;
use serde_json::{Value, json};

fn chat(mut body: Value) -> f64 {
    body["model"] = json!("m");
    serde_json::from_value::<CommonChatCompletionRequestBody>(body)
        .unwrap()
        .estimate_tokens_unrounded()
}

fn messages(mut body: Value) -> f64 {
    body["model"] = json!("m");
    serde_json::from_value::<CommonMessagesRequestBody>(body)
        .unwrap()
        .estimate_tokens_unrounded()
}

fn responses(mut body: Value) -> f64 {
    body["model"] = json!("m");
    serde_json::from_value::<CommonResponsesRequestBody>(body)
        .unwrap()
        .estimate_tokens_unrounded()
}

fn png(width: u32, height: u32) -> String {
    let mut bytes = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR".to_vec();
    bytes.extend(width.to_be_bytes());
    bytes.extend(height.to_be_bytes());
    bytes.extend([8, 2, 0, 0, 0]);
    bytes.extend([7; 30_000]);
    BASE64_STANDARD.encode(bytes)
}

fn wav(seconds: usize) -> String {
    let mut bytes = b"RIFF\0\0\0\0WAVEfmt \x10\0\0\0\x01\0\x01\0".to_vec();
    bytes.extend(16_000u32.to_le_bytes());
    bytes.extend(32_000u32.to_le_bytes());
    bytes.extend(vec![0; 32_000 * seconds]);
    BASE64_STANDARD.encode(bytes)
}

fn assert_between(tokens: f64, low: f64, high: f64) {
    assert!(
        (low..=high).contains(&tokens),
        "{tokens} is not in {low}..={high}"
    );
}

#[test]
fn text_is_within_what_models_report() {
    for (text, low, high) in [
        (
            "The harbour was quiet when the last ferry came in, and nobody spoke.",
            0.20,
            0.32,
        ),
        (
            "最后一班渡轮进港时，港口十分安静，寥寥几名乘客默默地上了岸。",
            0.61,
            1.15,
        ),
        (
            "В гавани было тихо, когда причалил последний паром.",
            0.28,
            0.41,
        ),
        (
            r#"{"id":3,"sku":"AB-48213","price":512.75,"in_stock":true}"#,
            0.40,
            0.64,
        ),
        (
            "2026-11-14 12:41:07.318 WARN [worker-4] request finished status=200 duration_ms=1893 path=/api/v2/items/5120",
            0.36,
            0.57,
        ),
    ] {
        let chars = text.chars().count() as f64;
        assert_between(text.estimate_tokens_unrounded() / chars, low, high);
    }
}

#[test]
fn tool_definitions_count_in_every_api() {
    let parameters = json!({"type": "object", "properties": {"city": {"type": "string"}}});
    let function = json!({"name": "get_weather", "parameters": parameters});
    let plain = json!({"messages": [{"role": "user", "content": "x"}]});
    let with = |body: &Value, key: &str, tools: Value| {
        let mut body = body.clone();
        body[key] = tools;
        body
    };

    let tools = json!([{"type": "function", "function": function}]);
    assert!(chat(with(&plain, "tools", tools)) > chat(plain.clone()) + 100.0);
    assert!(chat(with(&plain, "functions", json!([function]))) > chat(plain.clone()) + 100.0);
    assert_eq!(chat(with(&plain, "tools", json!([]))), chat(plain.clone()));

    let tools = json!([{"name": "get_weather", "input_schema": parameters}]);
    assert!(messages(with(&plain, "tools", tools)) > messages(plain) + 100.0);

    let plain = json!({"input": "x"});
    assert!(responses(with(&plain, "tools", json!([function]))) > responses(plain) + 100.0);
}

#[test]
fn images_count_by_size_in_every_api() {
    for (width, height, low, high) in [
        (64, 64, 50.0, 150.0),
        (1024, 1024, 1_300.0, 1_500.0),
        (20_000, 20_000, 7_000.0, 9_000.0),
    ] {
        let data = png(width, height);
        let url = format!("data:image/png;base64,{data}");
        let source = json!({"type": "base64", "media_type": "image/png", "data": data});
        let image = json!({"type": "image", "source": source});
        let user = |content: Value| json!({"messages": [{"role": "user", "content": content}]});

        for tokens in [
            chat(user(
                json!([{"type": "image_url", "image_url": {"url": url}}]),
            )),
            messages(user(json!([image]))),
            messages(user(json!([
                {"type": "tool_result", "tool_use_id": "t", "content": [image]}
            ]))),
            responses(json!({"input": [
                {"role": "user", "content": [{"type": "input_image", "image_url": url}]}
            ]})),
            responses(json!({"input": [
                {"type": "function_call_output", "call_id": "c", "output": [
                    {"type": "input_image", "image_url": url}
                ]}
            ]})),
        ] {
            assert_between(tokens, low, high + 50.0);
        }
    }
}

#[test]
fn low_detail_caps_an_image() {
    let image = |detail: &str| {
        let url = format!("data:image/png;base64,{}", png(1024, 1024));
        chat(json!({"messages": [{"role": "user", "content": [
            {"type": "image_url", "image_url": {"url": url, "detail": detail}}
        ]}]}))
    };

    assert!(image("low") < 400.0);
    assert!(image("high") > 1_300.0);
}

#[test]
fn unreadable_and_remote_images_count_as_an_average_one() {
    for url in [
        "https://example.com/a.png",
        "data:image/png;base64,bm90IGFuIGltYWdl",
        "data:image/png;base64,***",
    ] {
        let part = json!({"type": "image_url", "image_url": {"url": url}});
        assert_eq!(part.estimate_tokens(), 1_500);
    }
}

#[test]
fn audio_counts_by_duration_and_documents_by_size() {
    let audio = json!({"type": "input_audio", "input_audio": {"data": wav(10), "format": "wav"}});
    assert_between(audio.estimate_tokens_unrounded(), 240.0, 260.0);

    let pdf = BASE64_STANDARD.encode(vec![0; 200_000]);
    let file = json!({"type": "file", "file": {
        "file_data": format!("data:application/pdf;base64,{pdf}")
    }});
    assert_eq!(file.estimate_tokens(), 9_000);
}

#[test]
fn ids_signatures_and_encrypted_reasoning_are_free() {
    let long = "a1B2".repeat(500);

    let item = json!({"type": "reasoning", "id": long, "encrypted_content": long, "summary": []});
    assert_eq!(item.estimate_tokens(), 0);

    let call = |id: &str| {
        json!({"type": "function_call", "call_id": id, "name": "f", "arguments": "{}"})
            .estimate_tokens()
    };
    assert_eq!(call(&long), call("c"));
}
