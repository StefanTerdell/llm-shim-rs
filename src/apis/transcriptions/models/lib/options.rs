use reqwest::{Client, header::HeaderMap};
use std::time::Duration;
use stefans_utils::prelude::AsClone;

use crate::credentials::Credentials;

use crate::{tps_throttler::DEFAULT_MAX_TPS_SAMPLE_INTERVAL, traits::max_tps::MaxTps};

pub struct TranscriptionsOptions<'a> {
    pub client: Option<Client>,
    pub credentials: Option<Credentials>,
    pub headers: HeaderMap,
    pub max_tps: Option<&'a dyn MaxTps>,
    pub max_tps_sample_interval: Option<Duration>,
    pub normalize_events: bool,
    pub upstream_verbose_json: bool,
}

impl Default for TranscriptionsOptions<'_> {
    fn default() -> Self {
        Self {
            client: None,
            credentials: None,
            headers: HeaderMap::new(),
            max_tps: None,
            max_tps_sample_interval: Some(DEFAULT_MAX_TPS_SAMPLE_INTERVAL),
            normalize_events: false,
            upstream_verbose_json: false,
        }
    }
}

impl TranscriptionsOptions<'_> {
    pub fn with_client(mut self, client: impl AsClone<Client>) -> Self {
        self.client = Some(client.as_clone());
        self
    }

    pub fn with_default_client(mut self) -> Self {
        self.client = None;
        self
    }

    pub fn with_credentials(mut self, credentials: impl Into<Credentials>) -> Self {
        self.credentials = Some(credentials.into());
        self
    }

    pub fn without_credentials(mut self) -> Self {
        self.credentials = None;
        self
    }

    /// Headers sent with every request. Each replaces any header of the same
    /// name the shim would otherwise send, credentials included.
    pub fn with_headers(mut self, headers: HeaderMap) -> Self {
        self.headers = headers;
        self
    }

    pub fn without_headers(mut self) -> Self {
        self.headers = HeaderMap::new();
        self
    }

    pub fn with_max_tps<'a>(self, max_tps: &'a dyn MaxTps) -> TranscriptionsOptions<'a> {
        TranscriptionsOptions {
            max_tps: Some(max_tps),
            ..self
        }
    }

    pub fn without_max_tps(mut self) -> Self {
        self.max_tps = None;
        self
    }

    pub fn with_max_tps_sample_interval(mut self, interval: Duration) -> Self {
        self.max_tps_sample_interval = Some(interval);
        self
    }

    pub fn without_max_tps_sample_interval(mut self) -> Self {
        self.max_tps_sample_interval = None;
        self
    }

    pub fn with_normalized_events(mut self) -> Self {
        self.normalize_events = true;
        self
    }

    pub fn without_normalized_events(mut self) -> Self {
        self.normalize_events = false;
        self
    }

    pub fn with_upstream_verbose_json(mut self) -> Self {
        self.upstream_verbose_json = true;
        self
    }

    pub fn without_upstream_verbose_json(mut self) -> Self {
        self.upstream_verbose_json = false;
        self
    }
}
