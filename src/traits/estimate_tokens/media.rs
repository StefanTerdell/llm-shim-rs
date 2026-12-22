use base64::{Engine, prelude::BASE64_STANDARD};
use serde_json::Value;

const PIXELS_PER_TOKEN: f64 = 750.0;
const MIN_IMAGE_TOKENS: f64 = 100.0;
const MAX_IMAGE_TOKENS: f64 = 8_000.0;
const UNSIZED_IMAGE_TOKENS: f64 = 1_500.0;
const LOW_DETAIL_IMAGE_TOKENS: f64 = 300.0;

const AUDIO_TOKENS_PER_SECOND: f64 = 25.0;
const COMPRESSED_AUDIO_BYTES_PER_SECOND: f64 = 16_000.0;
const UNSIZED_AUDIO_TOKENS: f64 = 1_500.0;

const VIDEO_TOKENS: f64 = 5_000.0;

const DOCUMENT_TOKENS_PER_PAGE: f64 = 3_000.0;
const DOCUMENT_BYTES_PER_PAGE: f64 = 75_000.0;

const IMAGE_HEADER_CHARS: usize = 256 * 1024;
const WAV_HEADER_CHARS: usize = 64;

pub(super) fn data_uri(text: &str) -> Option<f64> {
    let (mime, data) = text.strip_prefix("data:")?.split_once(";base64,")?;
    Some(file(mime, data))
}

pub(super) fn image(part: &Value) -> f64 {
    let image_url = &part["image_url"];
    let source = &part["source"];

    let tokens = image_url
        .as_str()
        .or_else(|| image_url["url"].as_str())
        .and_then(data_uri)
        .or_else(|| source["data"].as_str().map(base64_image))
        .unwrap_or(UNSIZED_IMAGE_TOKENS);

    let detail = image_url["detail"].as_str().or(part["detail"].as_str());

    if detail == Some("low") {
        tokens.min(LOW_DETAIL_IMAGE_TOKENS)
    } else {
        tokens
    }
}

pub(super) fn audio(part: &Value) -> f64 {
    part["input_audio"]["data"]
        .as_str()
        .map_or(UNSIZED_AUDIO_TOKENS, base64_audio)
}

pub(super) fn video() -> f64 {
    VIDEO_TOKENS
}

pub(super) fn document(part: &Value) -> f64 {
    let source = &part["source"];
    let data = part["file"]["file_data"]
        .as_str()
        .or_else(|| part["file_data"].as_str())
        .or_else(|| source["data"].as_str());

    match data {
        Some(data) => data_uri(data).unwrap_or_else(|| base64_document(data)),
        None => DOCUMENT_TOKENS_PER_PAGE,
    }
}

fn file(mime: &str, data: &str) -> f64 {
    match mime.split('/').next() {
        Some("image") => base64_image(data),
        Some("audio") => base64_audio(data),
        Some("video") => VIDEO_TOKENS,
        _ => base64_document(data),
    }
}

fn base64_image(data: &str) -> f64 {
    match imagesize::blob_size(&decode_start(data, IMAGE_HEADER_CHARS)) {
        Ok(size) => (size.width as f64 * size.height as f64 / PIXELS_PER_TOKEN)
            .clamp(MIN_IMAGE_TOKENS, MAX_IMAGE_TOKENS),
        Err(_) => UNSIZED_IMAGE_TOKENS,
    }
}

fn base64_audio(data: &str) -> f64 {
    let bytes_per_second = wav_bytes_per_second(&decode_start(data, WAV_HEADER_CHARS))
        .unwrap_or(COMPRESSED_AUDIO_BYTES_PER_SECOND);

    decoded_len(data) / bytes_per_second * AUDIO_TOKENS_PER_SECOND
}

fn base64_document(data: &str) -> f64 {
    (decoded_len(data) / DOCUMENT_BYTES_PER_PAGE)
        .ceil()
        .max(1.0)
        * DOCUMENT_TOKENS_PER_PAGE
}

fn wav_bytes_per_second(header: &[u8]) -> Option<f64> {
    if !header.starts_with(b"RIFF") || header.get(8..16)? != b"WAVEfmt " {
        return None;
    }

    let rate = u32::from_le_bytes(header.get(28..32)?.try_into().ok()?);

    (rate > 0).then_some(rate as f64)
}

fn decoded_len(data: &str) -> f64 {
    data.len() as f64 * 0.75
}

fn decode_start(data: &str, max_chars: usize) -> Vec<u8> {
    let data = data.as_bytes();
    let start = &data[..data.len().min(max_chars)];

    BASE64_STANDARD.decode(start).unwrap_or_default()
}
