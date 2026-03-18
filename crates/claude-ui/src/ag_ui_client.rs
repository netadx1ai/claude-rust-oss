use crate::types::{AgUiMessage, RunEvent, RunRequest};
use anyhow::Result;
use wasm_bindgen::JsCast;
use wasm_bindgen_futures::JsFuture;

/// Extension trait to convert `Result<T, JsValue>` to `anyhow::Result<T>`.
trait JsResultExt<T> {
    fn map_js_err(self) -> Result<T>;
}

impl<T> JsResultExt<T> for std::result::Result<T, wasm_bindgen::JsValue> {
    fn map_js_err(self) -> Result<T> {
        self.map_err(|e| anyhow::anyhow!("{:?}", e))
    }
}

/// RAII guard that cancels a ReadableStreamDefaultReader on drop.
struct ReaderGuard(web_sys::ReadableStreamDefaultReader);

impl Drop for ReaderGuard {
    fn drop(&mut self) {
        let _ = self.0.cancel();
    }
}

/// Run an AG-UI session with incremental SSE parsing.
///
/// Uses the Fetch API + ReadableStream to process SSE chunks as they arrive,
/// rather than waiting for the entire response (which never completes for SSE).
pub async fn run_session(
    base_url: String,
    token: Option<String>,
    thread_id: String,
    messages: Vec<AgUiMessage>,
    mut event_cb: impl FnMut(RunEvent) + 'static,
) -> Result<()> {
    let url = format!("{}/ag-ui/run", base_url);
    let run_id = uuid::Uuid::new_v4().to_string();
    let body = RunRequest {
        thread_id,
        run_id: Some(run_id),
        messages,
        state: None,
    };
    let body_str = serde_json::to_string(&body)?;

    let opts = web_sys::RequestInit::new();
    opts.set_method("POST");
    opts.set_body(&wasm_bindgen::JsValue::from_str(&body_str));

    let headers = web_sys::Headers::new().map_js_err()?;
    headers.set("Content-Type", "application/json").map_js_err()?;
    if let Some(ref t) = token {
        headers.set("Authorization", &format!("Bearer {}", t)).map_js_err()?;
    }
    opts.set_headers(&headers);

    let window = web_sys::window().ok_or_else(|| anyhow::anyhow!("no window"))?;
    let request = web_sys::Request::new_with_str_and_init(&url, &opts).map_js_err()?;

    let resp_value = JsFuture::from(window.fetch_with_request(&request))
        .await
        .map_err(|e| anyhow::anyhow!("fetch failed: {:?}", e))?;

    let resp: web_sys::Response = resp_value.dyn_into()
        .map_err(|_| anyhow::anyhow!("response cast failed"))?;

    if !resp.ok() {
        return Err(anyhow::anyhow!("HTTP {}", resp.status()));
    }

    let body_stream = resp.body()
        .ok_or_else(|| anyhow::anyhow!("no response body"))?;

    let reader: web_sys::ReadableStreamDefaultReader = body_stream.get_reader().dyn_into()
        .map_err(|_| anyhow::anyhow!("reader cast failed"))?;
    let guard = ReaderGuard(reader);

    let mut buffer = String::new();

    loop {
        let chunk = JsFuture::from(guard.0.read())
            .await
            .map_err(|e| anyhow::anyhow!("read failed: {:?}", e))?;

        let done = js_sys::Reflect::get(&chunk, &"done".into())
            .unwrap_or(wasm_bindgen::JsValue::TRUE)
            .as_bool()
            .unwrap_or(true);

        if done {
            break;
        }

        let value = js_sys::Reflect::get(&chunk, &"value".into())
            .map_err(|_| anyhow::anyhow!("no value in chunk"))?;

        if let Some(uint8_array) = value.dyn_ref::<js_sys::Uint8Array>() {
            let bytes = uint8_array.to_vec();
            if let Ok(text) = String::from_utf8(bytes) {
                buffer.push_str(&text);

                // Process complete lines — single drain instead of per-line reallocation.
                let mut consumed = 0;
                while let Some(pos) = buffer[consumed..].find('\n') {
                    let line_end = consumed + pos;
                    let line = buffer[consumed..line_end].trim();

                    if !line.is_empty() && !line.starts_with(':') {
                        if let Some(data) = line.strip_prefix("data: ") {
                            if data == "[DONE]" {
                                return Ok(());
                            }
                            if let Ok(event) = serde_json::from_str::<RunEvent>(data) {
                                event_cb(event);
                            }
                        }
                    }
                    consumed = line_end + 1;
                }
                if consumed > 0 {
                    buffer.drain(..consumed);
                }
            }
        }
    }

    Ok(())
}
