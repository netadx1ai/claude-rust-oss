//! Retry logic for Anthropic API requests.
//!
//! Handles:
//! - Exponential backoff with jitter for retryable errors (429, 500, 503, 529).
//! - Model fallback on persistent failures (e.g., switch from opus to sonnet).
//! - Non-streaming fallback when SSE streams fail repeatedly.
//! - Abort signal respect for cancellation.
//!
//! The retry wrapper sits between the API client and the caller, transparently
//! retrying failed requests according to the configured policy.

use std::sync::atomic::{AtomicU32, Ordering as AtomicOrdering};
use std::sync::Arc;
use std::time::Duration;

use futures::stream::StreamExt;
use tokio::sync::watch;
use tracing::{info, warn};

use claude_config::TokenManager;

use crate::any_client::AnyClient;
use crate::client::AnthropicClient;
use crate::error::Error;
use crate::request::MessagesRequest;
use crate::streaming::SseStream;
use crate::types::Message;

// ---------------------------------------------------------------------------
// Global consecutive 529 counter
// ---------------------------------------------------------------------------

/// Global counter tracking consecutive 529 (overloaded) errors across API calls.
///
/// This counter is incremented each time a 529 is encountered and reset to 0
/// whenever a successful response is received. It is used to apply progressive
/// backoff multipliers when the API is persistently overloaded.
static CONSECUTIVE_529_COUNT: AtomicU32 = AtomicU32::new(0);

/// Increment the consecutive 529 error counter.
pub fn increment_529_count() {
    CONSECUTIVE_529_COUNT.fetch_add(1, AtomicOrdering::Relaxed);
}

/// Reset the consecutive 529 counter to 0 (call on successful response).
pub fn reset_529_count() {
    CONSECUTIVE_529_COUNT.store(0, AtomicOrdering::Relaxed);
}

/// Get the current consecutive 529 count.
pub fn get_529_count() -> u32 {
    CONSECUTIVE_529_COUNT.load(AtomicOrdering::Relaxed)
}

/// Compute an extra backoff multiplier based on consecutive 529 errors.
///
/// - 0–1 consecutive: 1× (normal)
/// - 2–3 consecutive: 2×
/// - 4+  consecutive: 4×
pub(crate) fn backoff_multiplier_for_529_count(count: u32) -> f64 {
    if count >= 4 {
        4.0
    } else if count >= 2 {
        2.0
    } else {
        1.0
    }
}

// ---------------------------------------------------------------------------
// RetryConfig
// ---------------------------------------------------------------------------

/// Configuration for the retry policy.
#[derive(Debug, Clone)]
pub struct RetryConfig {
    /// Maximum number of retry attempts (not counting the initial request).
    pub max_retries: u32,
    /// Initial backoff duration before the first retry.
    pub initial_backoff: Duration,
    /// Maximum backoff duration (backoff is capped at this value).
    pub max_backoff: Duration,
    /// Backoff multiplier for exponential growth.
    pub backoff_multiplier: f64,
    /// Optional fallback model to try when the primary model keeps failing.
    ///
    /// For example, if the primary model is `claude-opus-4-20250514`, the
    /// fallback might be `claude-sonnet-4-20250514`.
    pub model_fallback: Option<String>,
    /// Number of consecutive failures before switching to the fallback model.
    pub fallback_after_failures: u32,
    /// Whether to fall back to non-streaming on stream errors.
    pub non_streaming_fallback: bool,
}

impl Default for RetryConfig {
    fn default() -> Self {
        Self {
            max_retries: 3,
            initial_backoff: Duration::from_secs(1),
            max_backoff: Duration::from_secs(30),
            backoff_multiplier: 2.0,
            model_fallback: None,
            fallback_after_failures: 2,
            non_streaming_fallback: true,
        }
    }
}

impl RetryConfig {
    /// Calculate the backoff duration for the given attempt number.
    ///
    /// Uses exponential backoff with jitter: `base * multiplier^attempt + jitter`.
    /// An additional multiplier is applied based on consecutive 529 errors:
    /// - 0–1: 1× (normal), 2–3: 2×, 4+: 4×.
    pub(crate) fn backoff_for(&self, attempt: u32) -> Duration {
        let base = self.initial_backoff.as_secs_f64()
            * self.backoff_multiplier.powi(attempt as i32);
        let capped = base.min(self.max_backoff.as_secs_f64());

        // Add up to 25% jitter to avoid thundering herd.
        let jitter = capped * 0.25 * rand_f64();
        let extra_multiplier = backoff_multiplier_for_529_count(get_529_count());
        Duration::from_secs_f64((capped + jitter) * extra_multiplier)
            .min(self.max_backoff * 4) // hard cap at 4× max_backoff
    }
}

/// Simple pseudo-random f64 in [0, 1) using the current time as a seed.
/// This avoids pulling in the `rand` crate for a single use.
fn rand_f64() -> f64 {
    use std::time::SystemTime;
    let nanos = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .unwrap_or_default()
        .subsec_nanos();
    // Mix bits to get a pseudo-random value.
    let mixed = nanos.wrapping_mul(2654435761); // Knuth multiplicative hash
    (mixed as f64) / (u32::MAX as f64)
}

// ---------------------------------------------------------------------------
// RetryStatus
// ---------------------------------------------------------------------------

/// Status updates yielded during retry attempts so the UI can display progress.
#[derive(Debug, Clone)]
pub enum RetryStatus {
    /// A retryable error occurred; waiting before retrying.
    Retrying {
        /// The attempt number (1-based).
        attempt: u32,
        /// The error that triggered the retry.
        error_message: String,
        /// How long we will wait before the next attempt.
        backoff: Duration,
    },
    /// Switching to the fallback model.
    FallingBackToModel {
        /// The model we are switching to.
        model: String,
    },
    /// Switching to non-streaming mode.
    FallingBackToNonStreaming,
}

// ---------------------------------------------------------------------------
// RetryWrapper
// ---------------------------------------------------------------------------

/// Wraps an [`AnyClient`] with retry logic.
///
/// Use [`create_message_stream`](Self::create_message_stream) for streaming
/// requests and [`create_message`](Self::create_message) for non-streaming
/// requests. Both methods transparently retry on retryable errors according
/// to the configured [`RetryConfig`].
pub struct RetryWrapper {
    /// The underlying API client.
    client: Arc<AnyClient>,
    /// The retry configuration.
    config: RetryConfig,
    /// Abort signal receiver. When this receives `true`, in-flight requests
    /// are abandoned.
    abort_rx: watch::Receiver<bool>,
    /// Optional token manager for OAuth token refresh on 401.
    token_manager: Option<Arc<TokenManager>>,
}

impl RetryWrapper {
    /// Create a new retry wrapper.
    ///
    /// # Arguments
    /// - `client` — The API client to wrap.
    /// - `config` — The retry policy configuration.
    /// - `abort_rx` — A watch channel receiver; send `true` to abort.
    pub fn new(
        client: Arc<AnyClient>,
        config: RetryConfig,
        abort_rx: watch::Receiver<bool>,
    ) -> Self {
        Self {
            client,
            config,
            abort_rx,
            token_manager: None,
        }
    }

    /// Create a new retry wrapper with a default abort channel (never aborts).
    pub fn new_simple(client: Arc<AnyClient>, config: RetryConfig) -> Self {
        let (_tx, rx) = watch::channel(false);
        Self::new(client, config, rx)
    }

    /// Convenience constructor that wraps an `AnthropicClient` directly.
    pub fn new_anthropic(
        client: Arc<AnthropicClient>,
        config: RetryConfig,
        abort_rx: watch::Receiver<bool>,
    ) -> Self {
        Self::new(Arc::new(AnyClient::Anthropic((*client).clone())), config, abort_rx)
    }

    /// Attach a token manager for automatic OAuth token refresh on 401 errors.
    pub fn with_token_manager(mut self, tm: Arc<TokenManager>) -> Self {
        self.token_manager = Some(tm);
        self
    }

    /// Try to refresh the token on a 401 error. Returns Ok(true) if refreshed.
    async fn try_token_refresh(&self) -> bool {
        if let Some(ref tm) = self.token_manager {
            match tm.handle_401().await {
                Ok(new_token) => {
                    self.client.update_token(new_token);
                    info!("token refreshed after 401 — retrying request");
                    true
                }
                Err(e) => {
                    warn!("token refresh failed: {e}");
                    false
                }
            }
        } else {
            false
        }
    }

    /// Proactively ensure the token is valid before making an API call.
    async fn ensure_valid_token(&self) {
        if let Some(ref tm) = self.token_manager {
            match tm.get_valid_token().await {
                Ok(token) => self.client.update_token(token),
                Err(e) => warn!("proactive token refresh failed: {e}"),
            }
        }
    }

    /// Check if the abort signal has been sent.
    fn is_aborted(&self) -> bool {
        *self.abort_rx.borrow()
    }

    /// Send a streaming request with retries.
    ///
    /// Returns a stream of events and a channel that will receive retry status
    /// updates. The caller can use the status updates to show progress in the UI.
    pub async fn create_message_stream(
        &self,
        mut request: MessagesRequest,
        status_tx: Option<tokio::sync::mpsc::UnboundedSender<RetryStatus>>,
    ) -> Result<SseStream, Error> {
        let _original_model = request.model.clone();
        let mut consecutive_failures: u32 = 0;
        let mut switched_model = false;

        // Proactively refresh token if near expiry.
        self.ensure_valid_token().await;
        let mut auth_refreshed = false;

        for attempt in 0..=self.config.max_retries {
            if self.is_aborted() {
                return Err(Error::Aborted);
            }

            match self.client.messages_stream(&request).await {
                Ok(stream) => {
                    // Successful response: reset the consecutive 529 counter.
                    reset_529_count();
                    return Ok(stream);
                }
                Err(e) => {
                    // On 401: try token refresh once before giving up.
                    if !auth_refreshed {
                        if let Error::Api(ref api_err) = e {
                            if api_err.is_auth_error() && self.try_token_refresh().await {
                                auth_refreshed = true;
                                continue; // retry immediately with refreshed token
                            }
                        }
                    }

                    consecutive_failures += 1;

                    // Track consecutive 529 (overloaded) errors.
                    if let Error::Api(ref api_err) = e {
                        if api_err.is_overloaded() {
                            increment_529_count();
                        }
                    }

                    // Check if the error is retryable.
                    if !e.is_retryable() || attempt == self.config.max_retries {
                        return Err(e);
                    }

                    // Check if we should switch to the fallback model.
                    if !switched_model
                        && consecutive_failures >= self.config.fallback_after_failures
                    {
                        if let Some(ref fallback) = self.config.model_fallback {
                            info!(
                                "Switching to fallback model {} after {} failures",
                                fallback, consecutive_failures
                            );
                            request.model = fallback.clone();
                            switched_model = true;

                            if let Some(ref tx) = status_tx {
                                let _ = tx.send(RetryStatus::FallingBackToModel {
                                    model: fallback.clone(),
                                });
                            }
                        }
                    }

                    // Calculate backoff and wait.
                    let backoff = self.config.backoff_for(attempt);
                    let err_msg = e.to_string();
                    warn!(
                        "Retryable error on attempt {}/{}: {}. Retrying in {:?}",
                        attempt + 1,
                        self.config.max_retries + 1,
                        err_msg,
                        backoff
                    );

                    if let Some(ref tx) = status_tx {
                        let _ = tx.send(RetryStatus::Retrying {
                            attempt: attempt + 1,
                            error_message: err_msg,
                            backoff,
                        });
                    }

                    // Wait with abort check.
                    {
                        let mut abort_rx = self.abort_rx.clone();
                        tokio::select! {
                            _ = tokio::time::sleep(backoff) => {}
                            _ = abort_rx.changed() => {
                                if self.is_aborted() {
                                    return Err(Error::Aborted);
                                }
                            }
                        }
                    }
                }
            }
        }

        // Should not reach here, but just in case.
        Err(Error::Stream("Max retries exceeded".into()))
    }

    /// Send a non-streaming request with retries.
    pub async fn create_message(
        &self,
        mut request: MessagesRequest,
        status_tx: Option<tokio::sync::mpsc::UnboundedSender<RetryStatus>>,
    ) -> Result<Message, Error> {
        let mut consecutive_failures: u32 = 0;
        let mut switched_model = false;

        // Proactively refresh token if near expiry.
        self.ensure_valid_token().await;
        let mut auth_refreshed = false;

        for attempt in 0..=self.config.max_retries {
            if self.is_aborted() {
                return Err(Error::Aborted);
            }

            match self.client.messages(&request).await {
                Ok(message) => {
                    // Successful response: reset the consecutive 529 counter.
                    reset_529_count();
                    return Ok(message);
                }
                Err(e) => {
                    // On 401: try token refresh once before giving up.
                    if !auth_refreshed {
                        if let Error::Api(ref api_err) = e {
                            if api_err.is_auth_error() && self.try_token_refresh().await {
                                auth_refreshed = true;
                                continue; // retry immediately with refreshed token
                            }
                        }
                    }

                    consecutive_failures += 1;

                    // Track consecutive 529 (overloaded) errors.
                    if let Error::Api(ref api_err) = e {
                        if api_err.is_overloaded() {
                            increment_529_count();
                        }
                    }

                    if !e.is_retryable() || attempt == self.config.max_retries {
                        return Err(e);
                    }

                    // Model fallback logic.
                    if !switched_model
                        && consecutive_failures >= self.config.fallback_after_failures
                    {
                        if let Some(ref fallback) = self.config.model_fallback {
                            info!(
                                "Switching to fallback model {} after {} failures",
                                fallback, consecutive_failures
                            );
                            request.model = fallback.clone();
                            switched_model = true;

                            if let Some(ref tx) = status_tx {
                                let _ = tx.send(RetryStatus::FallingBackToModel {
                                    model: fallback.clone(),
                                });
                            }
                        }
                    }

                    let backoff = self.config.backoff_for(attempt);
                    let err_msg = e.to_string();
                    warn!(
                        "Retryable error on attempt {}/{}: {}. Retrying in {:?}",
                        attempt + 1,
                        self.config.max_retries + 1,
                        err_msg,
                        backoff
                    );

                    if let Some(ref tx) = status_tx {
                        let _ = tx.send(RetryStatus::Retrying {
                            attempt: attempt + 1,
                            error_message: err_msg,
                            backoff,
                        });
                    }

                    {
                        let mut abort_rx = self.abort_rx.clone();
                        tokio::select! {
                            _ = tokio::time::sleep(backoff) => {}
                            _ = abort_rx.changed() => {
                                if self.is_aborted() {
                                    return Err(Error::Aborted);
                                }
                            }
                        }
                    }
                }
            }
        }

        Err(Error::Stream("Max retries exceeded".into()))
    }

    /// Send a streaming request, falling back to non-streaming on stream errors.
    ///
    /// First tries streaming. If the stream fails (but the initial connection
    /// succeeded), retries as a non-streaming request.
    pub async fn create_message_with_fallback(
        &self,
        request: MessagesRequest,
        status_tx: Option<tokio::sync::mpsc::UnboundedSender<RetryStatus>>,
    ) -> Result<Message, Error> {
        // Try streaming first.
        match self.create_message_stream(request.clone(), status_tx.clone()).await {
            Ok(mut stream) => {
                let mut accumulator = crate::streaming::ContentBlockAccumulator::new();
                while let Some(event_result) = stream.next().await {
                    match event_result {
                        Ok(event) => {
                            accumulator.apply(&event);
                        }
                        Err(e) if self.config.non_streaming_fallback => {
                            warn!("Stream error, falling back to non-streaming: {}", e);
                            if let Some(ref tx) = status_tx {
                                let _ = tx.send(RetryStatus::FallingBackToNonStreaming);
                            }
                            return self.create_message(request, status_tx).await;
                        }
                        Err(e) => return Err(e),
                    }
                }
                Ok(accumulator.into_message())
            }
            Err(e) if self.config.non_streaming_fallback && e.is_retryable() => {
                warn!("Streaming request failed, falling back to non-streaming: {}", e);
                if let Some(ref tx) = status_tx {
                    let _ = tx.send(RetryStatus::FallingBackToNonStreaming);
                }
                self.create_message(request, status_tx).await
            }
            Err(e) => Err(e),
        }
    }

    /// Returns a reference to the retry configuration.
    pub fn config(&self) -> &RetryConfig {
        &self.config
    }
}
