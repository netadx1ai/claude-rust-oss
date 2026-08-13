use crate::types::{InfoResponse, InputRequest, PermRequest, SessionInfo};
use anyhow::Result;

/// Build a gloo-net POST request with JSON body and optional Bearer auth.
pub async fn post_json(
    url: &str,
    token: &Option<String>,
    body_str: String,
) -> Result<gloo_net::http::Response> {
    let mut req = gloo_net::http::Request::post(url)
        .header("Content-Type", "application/json");
    if let Some(t) = token {
        req = req.header("Authorization", &format!("Bearer {}", t));
    }
    req.body(body_str)
        .map_err(|e| anyhow::anyhow!("{}", e))?
        .send()
        .await
        .map_err(|e| anyhow::anyhow!("{}", e))
}

#[allow(dead_code)]
pub async fn get_info(base_url: &str, _token: &Option<String>) -> Result<InfoResponse> {
    let url = format!("{}/ag-ui/info", base_url);
    let resp = gloo_net::http::Request::get(&url)
        .send()
        .await
        .map_err(|e| anyhow::anyhow!("{}", e))?
        .json::<InfoResponse>()
        .await
        .map_err(|e| anyhow::anyhow!("{}", e))?;
    Ok(resp)
}

pub async fn list_sessions(base_url: &str, token: &Option<String>) -> Result<Vec<SessionInfo>> {
    let url = format!("{}/ag-ui/sessions", base_url);
    let mut req = gloo_net::http::Request::get(&url);
    if let Some(t) = token {
        req = req.header("Authorization", &format!("Bearer {}", t));
    }
    let resp = req
        .send()
        .await
        .map_err(|e| anyhow::anyhow!("{}", e))?
        .json::<Vec<SessionInfo>>()
        .await
        .map_err(|e| anyhow::anyhow!("{}", e))?;
    Ok(resp)
}

#[allow(dead_code)]
pub async fn send_input(
    base_url: &str,
    token: &Option<String>,
    thread_id: &str,
    text: &str,
) -> Result<()> {
    let url = format!("{}/ag-ui/session/{}/input", base_url, thread_id);
    let body_str = serde_json::to_string(&InputRequest { text: text.to_string() })?;
    post_json(&url, token, body_str).await?;
    Ok(())
}

pub async fn send_perm(
    base_url: &str,
    token: &Option<String>,
    thread_id: &str,
    tool_call_id: &str,
    approved: bool,
) -> Result<()> {
    let url = format!("{}/ag-ui/session/{}/perm", base_url, thread_id);
    let body_str = serde_json::to_string(&PermRequest {
        approved,
        tool_call_id: tool_call_id.to_string(),
    })?;
    post_json(&url, token, body_str).await?;
    Ok(())
}

pub async fn abort_session(
    base_url: &str,
    token: &Option<String>,
    thread_id: &str,
) -> Result<()> {
    let url = format!("{}/ag-ui/session/{}/abort", base_url, thread_id);
    let mut req = gloo_net::http::Request::post(&url);
    if let Some(t) = token {
        req = req.header("Authorization", &format!("Bearer {}", t));
    }
    req.send()
        .await
        .map_err(|e| anyhow::anyhow!("{}", e))?;
    Ok(())
}

pub async fn delete_session(
    base_url: &str,
    token: &Option<String>,
    thread_id: &str,
) -> Result<()> {
    let url = format!("{}/ag-ui/session/{}", base_url, thread_id);
    let mut req = gloo_net::http::Request::delete(&url);
    if let Some(t) = token {
        req = req.header("Authorization", &format!("Bearer {}", t));
    }
    req.send()
        .await
        .map_err(|e| anyhow::anyhow!("{}", e))?;
    Ok(())
}
