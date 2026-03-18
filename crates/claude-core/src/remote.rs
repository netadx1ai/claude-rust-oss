//! Host-side relay bridge.
//!
//! `RelayBridge` reads `AgentEvent`s from the agent loop's mpsc channel,
//! assigns monotonic sequence numbers, pushes into the ring buffer, broadcasts
//! to all viewers, and optionally records to disk.
//!
//! `start_remote_host` starts the relay server and wires everything together.

use std::sync::atomic::Ordering;
use std::sync::Arc;

use anyhow::Result;
use chrono::Utc;
use tokio::sync::mpsc;

use crate::events::{AgentEvent, AgentEventReceiver, RelayEnvelope, RelayEvent};
use crate::relay::{PermissionResponse, RelayServer, SessionState};
use crate::relay_config::RelayConfig;

/// Bridges the agent-loop mpsc channel to the relay broadcast channel.
///
/// Optionally also forwards events to a second mpsc sender so the local TUI
/// can still display them when `--remote` is active.
pub struct RelayBridge {
    session: Arc<SessionState>,
    event_rx: AgentEventReceiver,
    /// When Some, events are also forwarded here (for the local TUI).
    tui_tx: Option<mpsc::UnboundedSender<AgentEvent>>,
}

impl RelayBridge {
    pub fn new(
        session: Arc<SessionState>,
        event_rx: AgentEventReceiver,
        tui_tx: Option<mpsc::UnboundedSender<AgentEvent>>,
    ) -> Self {
        Self {
            session,
            event_rx,
            tui_tx,
        }
    }

    /// Run the bridge loop. Returns when the event channel closes.
    pub async fn run(mut self) {
        while let Some(event) = self.event_rx.recv().await {
            // Forward to local TUI if present.
            if let Some(ref tx) = self.tui_tx {
                let _ = tx.send(event.clone());
            }

            // Assign sequence number.
            let seq = self.session.next_seq.fetch_add(1, Ordering::Relaxed);

            let envelope = RelayEnvelope {
                seq,
                ts: Utc::now(),
                event: RelayEvent::Agent { inner: event },
            };

            // Push to ring buffer.
            {
                let mut buf = self.session.ring_buf.lock().await;
                if buf.len() >= self.session.buf_size {
                    buf.pop_front();
                }
                buf.push_back(envelope.clone());
            }

            // Update last_event_at.
            *self.session.last_event_at.lock().await = Utc::now();

            // Update event counter.
            self.session.event_count.fetch_add(1, Ordering::Relaxed);

            // Broadcast (ignore SendError — no viewers is fine).
            let _ = self.session.event_tx.send(envelope.clone());

            // Record.
            if let Some(ref tx) = self.session.record_tx {
                let _ = tx.send(envelope);
            }
        }

        // Host disconnected — mark session as host_disconnected.
        self.session.host_connected.store(false, Ordering::Relaxed);
    }
}

/// Start the embedded relay server for `--remote` mode.
///
/// Returns a tuple of `(Arc<RelayServer>, AgentEventReceiver)` where the
/// receiver is a new channel connected to the TUI (the original `event_rx`
/// is consumed by the relay bridge).
///
/// If `tui_tx` is provided, the bridge will also forward events to it so
/// the local TUI renders them in parallel with the relay broadcast.
pub async fn start_remote_host(
    session_id: String,
    session_name: Option<String>,
    config: RelayConfig,
    event_rx: AgentEventReceiver,
    tui_tx: Option<mpsc::UnboundedSender<AgentEvent>>,
    input_tx: mpsc::UnboundedSender<String>,
    perm_tx: mpsc::UnboundedSender<(String, PermissionResponse)>,
    cwd: String,
) -> Result<Arc<RelayServer>> {
    let server = Arc::new(RelayServer::new(config));
    let bound_addr = server.start().await?;

    let session = server
        .register_session(
            session_id.clone(),
            session_name,
            cwd,
            input_tx,
            perm_tx,
        )
        .await;

    let bridge = RelayBridge::new(session, event_rx, tui_tx);
    tokio::spawn(async move {
        bridge.run().await;
    });

    eprintln!(
        "Remote session: ws://{}/v1/session/{}/stream",
        bound_addr, session_id
    );
    eprintln!(
        "Connect with: clauderust --teleport ws://{}/v1/session/{}/stream",
        bound_addr, session_id
    );

    Ok(server)
}
