use crate::types::{AgUiMessage, RunEvent, RunRequest};
use anyhow::Result;

pub async fn run_session(
    base_url: String,
    token: Option<String>,
    thread_id: String,
    messages: Vec<AgUiMessage>,
    event_cb: impl Fn(RunEvent) + 'static,
) -> Result<()> {
    let url = format!("{}/ag-ui/run", base_url);
    let run_id = uuid::Uuid::new_v4().to_string();
    let body = RunRequest {
        thread_id: thread_id.clone(),
        run_id: Some(run_id),
        messages,
        state: None,
    };

    let body_str = serde_json::to_string(&body)?;

    let mut req = gloo_net::http::Request::post(&url)
        .header("Content-Type", "application/json");
    if let Some(ref t) = token {
        req = req.header("Authorization", &format!("Bearer {}", t));
    }

    let resp = req
        .body(body_str)
        .map_err(|e| anyhow::anyhow!("{}", e))?
        .send()
        .await
        .map_err(|e| anyhow::anyhow!("{}", e))?;

    // Parse SSE data lines from response text
    let text = resp
        .text()
        .await
        .map_err(|e| anyhow::anyhow!("{}", e))?;

    for line in text.lines() {
        if let Some(data) = line.strip_prefix("data: ") {
            if data == "[DONE]" {
                break;
            }
            if let Ok(event) = serde_json::from_str::<RunEvent>(data) {
                event_cb(event);
            }
        }
    }
    Ok(())
}
