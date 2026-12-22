//! Multiplexed request/response over the control bi-stream (ARCHITECTURE §5.3).

use crate::error::NetError;
use core_proto::control::{check_size, read_envelope, write_envelope};
use core_proto::Envelope;
use quinn::{RecvStream, SendStream};
use std::collections::HashMap;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::{broadcast, mpsc, oneshot, watch};

/// Default timeout for a control request.
pub const REQUEST_TIMEOUT: Duration = Duration::from_secs(10);

/// Capacity of the event broadcast channel.
const EVENT_CHANNEL_CAPACITY: usize = 256;

/// A live control channel.
///
/// One writer task drains an `mpsc` queue; one reader task routes replies to
/// waiting requests and forwards unsolicited events to subscribers.
#[derive(Debug)]
pub struct ControlChannel {
    outgoing: mpsc::Sender<Envelope>,
    pending: Arc<Mutex<HashMap<u32, oneshot::Sender<Envelope>>>>,
    events: broadcast::Sender<Envelope>,
    next_id: Arc<AtomicU32>,
    closed: watch::Receiver<bool>,
}

impl ControlChannel {
    /// Start the reader and writer tasks on an accepted control stream.
    #[must_use]
    pub fn start(connection: quinn::Connection, mut send: SendStream, mut recv: RecvStream) -> Self {
        let (outgoing_tx, mut outgoing_rx) = mpsc::channel::<Envelope>(64);
        let (events_tx, _) = broadcast::channel(EVENT_CHANNEL_CAPACITY);
        let (closed_tx, closed_rx) = watch::channel(false);
        let pending: Arc<Mutex<HashMap<u32, oneshot::Sender<Envelope>>>> =
            Arc::new(Mutex::new(HashMap::new()));

        tokio::spawn(async move {
            while let Some(envelope) = outgoing_rx.recv().await {
                if write_envelope(&mut send, &envelope).await.is_err() {
                    break;
                }
            }
            let _ = send.finish();
        });

        let reader_pending = Arc::clone(&pending);
        let reader_events = events_tx.clone();
        tokio::spawn(async move {
            loop {
                match read_envelope(&mut recv).await {
                    Ok(Some(envelope)) => {
                        if envelope.reply_to != 0 {
                            let waiter = reader_pending
                                .lock()
                                .ok()
                                .and_then(|mut map| map.remove(&envelope.reply_to));
                            if let Some(waiter) = waiter {
                                let _ = waiter.send(envelope);
                            }
                        } else {
                            let _ = reader_events.send(envelope);
                        }
                    }
                    Ok(None) => break,
                    Err(_) => break,
                }
            }
            let _ = closed_tx.send(true);
            connection.close(quinn::VarInt::from_u32(0), b"control channel closed");
        });

        Self {
            outgoing: outgoing_tx,
            pending,
            events: events_tx,
            next_id: Arc::new(AtomicU32::new(1)),
            closed: closed_rx,
        }
    }

    /// Send an envelope without waiting for a reply.
    ///
    /// An envelope over the size limit is refused here. The writer task could
    /// only drop it, and the caller would never know.
    pub async fn send(&self, mut envelope: Envelope) -> Result<(), NetError> {
        if envelope.reply_to == 0 && envelope.msg_id == 0 {
            envelope.msg_id = self.allocate_id();
        }
        check_size(&envelope)?;
        self.outgoing
            .send(envelope)
            .await
            .map_err(|_| NetError::ChannelClosed)
    }

    /// Send a request and wait for the matching reply.
    pub async fn request(&self, envelope: Envelope) -> Result<Envelope, NetError> {
        self.request_with_timeout(envelope, REQUEST_TIMEOUT).await
    }

    /// Send a request with an explicit timeout.
    pub async fn request_with_timeout(
        &self,
        mut envelope: Envelope,
        timeout: Duration,
    ) -> Result<Envelope, NetError> {
        if *self.closed.borrow() {
            return Err(NetError::ChannelClosed);
        }
        let msg_id = self.allocate_id();
        envelope.msg_id = msg_id;
        envelope.reply_to = 0;
        check_size(&envelope)?;

        let (reply_tx, reply_rx) = oneshot::channel();
        {
            let mut pending = self
                .pending
                .lock()
                .map_err(|_| NetError::ChannelClosed)?;
            pending.insert(msg_id, reply_tx);
        }

        if self.outgoing.send(envelope).await.is_err() {
            let _ = self.pending.lock().map(|mut map| map.remove(&msg_id));
            return Err(NetError::ChannelClosed);
        }

        let mut closed = self.closed.clone();
        tokio::select! {
            reply = reply_rx => reply.map_err(|_| NetError::ChannelClosed),
            _ = closed.changed() => Err(NetError::ChannelClosed),
            _ = tokio::time::sleep(timeout) => {
                let _ = self.pending.lock().map(|mut map| map.remove(&msg_id));
                Err(NetError::Timeout(timeout))
            }
        }
    }

    /// Subscribe to unsolicited events (notification, telemetry, call state).
    #[must_use]
    pub fn subscribe(&self) -> broadcast::Receiver<Envelope> {
        self.events.subscribe()
    }

    /// True once the read task has stopped.
    #[must_use]
    pub fn is_closed(&self) -> bool {
        *self.closed.borrow()
    }

    fn allocate_id(&self) -> u32 {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        if id == 0 {
            1
        } else {
            id
        }
    }
}
