//! Search suggestions from the servers of a search engine. Sends every letter that is
//! typed to them, so callers ask only if the user turned this on, and never for
//! private tabs.

use std::time::Duration;

use http::StatusCode;
use url::Url;

use crate::client::{HttpClient, HttpError, read_body};

const MAX_ANSWER: usize = 256 * 1024;
const MAX_SUGGESTION: usize = 200;
const TIMEOUT: Duration = Duration::from_secs(4);

/// Asks an address that answers as OpenSearch describes it: `["typed", ["one", "two"]]`.
pub async fn search_suggestions(
    client: &HttpClient,
    url: &Url,
    limit: usize,
) -> Result<Vec<String>, HttpError> {
    let answer = async {
        let response = client.get(url, []).await?;
        match response.status() {
            StatusCode::OK => read_body(response, MAX_ANSWER).await,
            status => Err(HttpError::Status(status)),
        }
    };
    let body = tokio::time::timeout(TIMEOUT, answer)
        .await
        .map_err(|_| HttpError::Connection("the server took too long".to_owned()))??;
    Ok(parse(&body, limit))
}

/// Anything unexpected counts as no suggestions.
fn parse(body: &[u8], limit: usize) -> Vec<String> {
    let text = String::from_utf8_lossy(body);
    let Ok(answer) = serde_json::from_str::<serde_json::Value>(&text) else { return Vec::new() };
    let Some(items) = answer.get(1).and_then(|items| items.as_array()) else { return Vec::new() };
    let mut suggestions: Vec<String> = Vec::new();
    for item in items.iter().filter_map(|item| item.as_str()) {
        let clean: String = item.chars().filter(|c| !c.is_control()).take(MAX_SUGGESTION).collect();
        let clean = clean.trim();
        if !clean.is_empty() && !suggestions.iter().any(|known| known == clean) {
            suggestions.push(clean.to_owned());
        }
        if suggestions.len() == limit {
            break;
        }
    }
    suggestions
}

#[cfg(test)]
mod tests {
    use bytes::Bytes;
    use http::Response;
    use http_body_util::Full;

    use super::*;
    use crate::testing::{client, http_server};

    #[test]
    fn reads_opensearch_answers_and_ignores_everything_else() {
        let body = r#"["ru",["rust"," rust ","","ruby\u0007",7,"rum"],[],{"x":[1]}]"#;
        assert_eq!(parse(body.as_bytes(), 3), ["rust", "ruby", "rum"]);
        assert_eq!(parse(body.as_bytes(), 1), ["rust"]);
        for body in ["", "<html>", "{}", "[]", r#"["ru"]"#, r#"["ru",{"a":1}]"#] {
            assert!(parse(body.as_bytes(), 5).is_empty(), "{body}");
        }
    }

    #[tokio::test]
    async fn asks_the_server() {
        let server = http_server(|request| async move {
            let (status, body) = match request.uri().query() {
                Some("q=ru") => (200, r#"["ru",["rust"]]"#),
                _ => (500, ""),
            };
            Response::builder().status(status).body(Full::new(Bytes::from(body))).unwrap()
        })
        .await;
        let url = server.join("ac?q=ru").unwrap();
        assert_eq!(search_suggestions(&client(), &url, 5).await.unwrap(), ["rust"]);
        let url = server.join("ac?q=fail").unwrap();
        assert!(search_suggestions(&client(), &url, 5).await.is_err());
    }
}
