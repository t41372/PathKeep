//! Observe actual transport outcomes before extraction. Local rejections and
//! token waits are not requests. No URLs, errors or deadlines go to storage.
use super::content_fetch::{FetchOutcome, Fetcher};
use crate::utils::url_domain;
use std::sync::Mutex;

#[derive(Default)]
pub(crate) struct Silence {
    sites: Vec<String>,
    pub until: i64,
}

/// Wrap both HTML and API transports, including the optional second request.
pub(super) struct Observe<'a>(pub &'a dyn Fetcher, pub &'a Mutex<Silence>);

impl Observe<'_> {
    fn record(&self, url: &str, result: FetchOutcome) -> FetchOutcome {
        let mut row = self.1.lock().unwrap();
        match &result {
            FetchOutcome::Body { .. } | FetchOutcome::Failed { http_status: Some(_), .. } => {
                *row = Silence::default()
            }
            FetchOutcome::Failed { status, .. } if status == "fetch-error" => {
                // Keep the longest suffix of distinct sites. Once ten are
                // silent, only an HTTP response ends the sequence.
                if row.sites.len() < 10 {
                    let site = url_domain(url).to_ascii_lowercase();
                    if let Some(i) = row.sites.iter().position(|s| s == &site) {
                        row.sites.drain(..=i);
                    }
                    row.sites.push(site);
                }
                if row.sites.len() == 10 {
                    row.until = chrono::Utc::now().timestamp_millis() + 600_000;
                }
            }
            _ => {}
        }
        result
    }
}
impl Fetcher for Observe<'_> {
    fn networked(&self) -> bool {
        self.0.networked()
    }
    fn fetch_html(&self, url: &str) -> FetchOutcome {
        self.record(url, self.0.fetch_html(url))
    }
    fn fetch_json(&self, url: &str, cap: usize) -> FetchOutcome {
        self.record(url, self.0.fetch_json(url, cap))
    }
}
