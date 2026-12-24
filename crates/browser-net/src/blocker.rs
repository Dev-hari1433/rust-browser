//! Placeholder with the agreed interface; the implementation replaces this file.

use url::Url;

use crate::policy::{Decision, RequestPolicy};
use crate::request::RequestInfo;

#[derive(Clone, Debug, Default)]
pub struct ContentBlocker;

impl ContentBlocker {
    pub fn new() -> Self {
        Self
    }
    pub fn stylesheet(&self, _page: &Url) -> Option<String> {
        None
    }
    pub fn generic_selectors(&self, _: &Url, _: &[String], _: &[String]) -> Vec<String> {
        Vec::new()
    }
}

#[derive(Debug)]
pub struct AdblockPolicy(pub ContentBlocker);

impl RequestPolicy for AdblockPolicy {
    fn name(&self) -> &'static str {
        "adblock"
    }
    fn evaluate(&self, _: &RequestInfo) -> Option<Decision> {
        None
    }
}
