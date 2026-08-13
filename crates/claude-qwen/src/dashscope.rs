//! DashScope Web Search Provider (Alibaba Cloud).
//!
//! Reference: JS qwen-code/packages/core/src/tools/web-search/providers/dashscope-provider.ts

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

/// DashScope search result item
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DashScopeSearchItem {
    #[serde(alias = "_id")]
    pub id: String,
    #[serde(alias = "snippet")]
    pub snippet: String,
    #[serde(alias = "title")]
    pub title: String,
    #[serde(alias = "url")]
    pub url: String,
    #[serde(alias = "hostname")]
    pub hostname: String,
    #[serde(alias = "_score", default)]
    pub score: Option<f64>,
}

/// DashScope search response
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DashScopeSearchResponse {
    pub status: i64,
    pub message: Option<String>,
    pub data: DashScopeData,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DashScopeData {
    pub total: i64,
    pub docs: Vec<DashScopeSearchItem>,
}

/// Web search result
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WebSearchResult {
    pub query: String,
    pub results: Vec<WebSearchResultItem>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WebSearchResultItem {
    pub title: String,
    pub url: String,
    pub content: String,
    pub score: Option<f64>,
}

/// Perform DashScope web search
pub async fn dashscope_search(
    query: &str,
    access_token: &str,
    resource_url: &str,
    max_results: i64,
) -> Result<WebSearchResult> {
    let api_endpoint = format!("{}/api/v1/indices/plugin/web_search", resource_url);

    let request_body = serde_json::json!({
        "uq": query,
        "page": 1,
        "rows": max_results,
    });

    let client = reqwest::Client::new();
    let response = client
        .post(&api_endpoint)
        .header("Content-Type", "application/json")
        .header("Authorization", format!("Bearer {}", access_token))
        .json(&request_body)
        .send()
        .await
        .context("Failed to send DashScope search request")?;

    if !response.status().is_success() {
        let status = response.status();
        let text = response.text().await.unwrap_or_default();
        anyhow::bail!("DashScope API error: {} - {}", status, text);
    }

    let data: DashScopeSearchResponse = response
        .json()
        .await
        .context("Failed to parse DashScope response")?;

    if data.status != 0 {
        anyhow::bail!(
            "DashScope API error: {}",
            data.message.unwrap_or_else(|| "Unknown error".to_string())
        );
    }

    let results: Vec<WebSearchResultItem> = data
        .data
        .docs
        .into_iter()
        .map(|item| WebSearchResultItem {
            title: item.title,
            url: item.url,
            content: item.snippet,
            score: item.score,
        })
        .collect();

    Ok(WebSearchResult {
        query: query.to_string(),
        results,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_dashscope_response_parsing() {
        let json = r#"{
            "status": 0,
            "message": null,
            "data": {
                "total": 1,
                "docs": [
                    {
                        "_id": "123",
                        "snippet": "Test snippet",
                        "title": "Test Title",
                        "url": "https://example.com",
                        "hostname": "example.com",
                        "_score": 0.95
                    }
                ]
            }
        }"#;

        let response: DashScopeSearchResponse = serde_json::from_str(json).unwrap();
        assert_eq!(response.status, 0);
        assert_eq!(response.data.docs.len(), 1);
        assert_eq!(response.data.docs[0].title, "Test Title");
    }
}
