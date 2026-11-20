use bytes::Bytes;
use indexmap::IndexMap;
use reqwest::{
    Body,
    multipart::{Form, Part},
};
use serde::Deserialize;
use serde_json::Value;
use std::fmt::Display;
use std::path::Path;
use std::str::FromStr;
use tokio::fs::File;

use crate::error::Error;

#[derive(Debug)]
pub struct TranscriptionsRequest {
    pub file: AudioFile,
    pub fields: TranscriptionsFields,
}

impl TranscriptionsRequest {
    pub fn new(file: AudioFile, fields: impl Into<TranscriptionsFields>) -> Self {
        Self {
            file,
            fields: fields.into(),
        }
    }

    pub fn with_model(mut self, model: Option<impl Display>) -> Self {
        self.fields = self.fields.with_model(model);
        self
    }

    pub fn into_form(
        self,
        stream: Option<bool>,
        response_format: Option<TranscriptionsResponseFormat>,
    ) -> Result<Form, Error> {
        let file = self.file.into_part()?;
        let mut form = Form::new();

        if let Some(model) = self.fields.model {
            form = form.text("model", model);
        }

        if let Some(stream) = stream.or(self.fields.stream) {
            form = form.text("stream", stream.to_string());
        }

        if let Some(response_format) = response_format.or(self.fields.response_format) {
            form = form.text("response_format", response_format.as_str());
        }

        for (key, value) in self.fields.additional_properties {
            form = add_field(form, key, value);
        }

        Ok(form.part("file", file))
    }
}

fn add_field(form: Form, key: String, value: Value) -> Form {
    match value {
        Value::Null => form,
        Value::Array(items) => items.into_iter().fold(form, |form, item| {
            form.text(format!("{key}[]"), scalar(item))
        }),
        value => form.text(key, scalar(value)),
    }
}

fn scalar(value: Value) -> String {
    match value {
        Value::String(text) => text,
        other => other.to_string(),
    }
}

#[serde_with::skip_serializing_none]
#[derive(..ApiModel, Default)]
pub struct TranscriptionsFields {
    pub model: Option<String>,
    pub stream: Option<bool>,
    pub response_format: Option<TranscriptionsResponseFormat>,
    #[serde(flatten)]
    pub additional_properties: IndexMap<String, Value>,
}

impl TranscriptionsFields {
    pub fn with_model(mut self, model: Option<impl Display>) -> Self {
        self.model = model.map(|t| t.to_string());
        self
    }
}

#[derive(..ApiModel, Copy, Eq)]
#[serde(rename_all = "snake_case")]
pub enum TranscriptionsResponseFormat {
    Json,
    Text,
    Srt,
    VerboseJson,
    Vtt,
    DiarizedJson,
}

impl TranscriptionsResponseFormat {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Json => "json",
            Self::Text => "text",
            Self::Srt => "srt",
            Self::VerboseJson => "verbose_json",
            Self::Vtt => "vtt",
            Self::DiarizedJson => "diarized_json",
        }
    }

    pub fn renders_from_verbose_json(self) -> bool {
        match self {
            Self::Json | Self::Text | Self::Srt | Self::VerboseJson | Self::Vtt => true,
            Self::DiarizedJson => false,
        }
    }
}

impl FromStr for TranscriptionsResponseFormat {
    type Err = serde::de::value::Error;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        Self::deserialize(serde::de::value::StrDeserializer::new(value))
    }
}

#[derive(Debug)]
pub struct AudioFile {
    pub filename: String,
    pub mime: Option<String>,
    source: AudioSource,
}

#[derive(Debug)]
enum AudioSource {
    Bytes(Bytes),
    File { file: File, length: u64 },
    Stream { body: Body, length: Option<u64> },
}

impl AudioFile {
    pub fn bytes(filename: impl Into<String>, bytes: impl Into<Bytes>) -> Self {
        Self {
            filename: filename.into(),
            mime: None,
            source: AudioSource::Bytes(bytes.into()),
        }
    }

    pub async fn path(path: impl AsRef<Path>) -> Result<Self, Error> {
        let path = path.as_ref();
        let file = File::open(path).await?;
        let length = file.metadata().await?.len();
        let filename = path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| "audio".to_string());

        Ok(Self {
            filename,
            mime: None,
            source: AudioSource::File { file, length },
        })
    }

    pub fn stream(filename: impl Into<String>, body: impl Into<Body>, length: Option<u64>) -> Self {
        Self {
            filename: filename.into(),
            mime: None,
            source: AudioSource::Stream {
                body: body.into(),
                length,
            },
        }
    }

    pub fn with_mime(mut self, mime: impl Into<String>) -> Self {
        self.mime = Some(mime.into());
        self
    }

    fn into_part(self) -> Result<Part, Error> {
        let mut part = match self.source {
            AudioSource::Bytes(bytes) => {
                let length = bytes.len() as u64;
                Part::stream_with_length(Body::from(bytes), length)
            }
            AudioSource::File { file, length } => {
                Part::stream_with_length(Body::from(file), length)
            }
            AudioSource::Stream {
                body,
                length: Some(length),
            } => Part::stream_with_length(body, length),
            AudioSource::Stream { body, length: None } => Part::stream(body),
        }
        .file_name(self.filename);

        if let Some(mime) = self.mime {
            part = part.mime_str(&mime)?;
        }

        Ok(part)
    }
}
