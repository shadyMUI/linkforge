//! Minimal ADB host client for Pro Mode.
//!
//! The client speaks the ADB wire protocol directly: it opens the phone's USB
//! ADB interface (or TCP after `tcpip:`), authenticates with RSA, and exposes
//! streams, shell v2, sync and the shell-server bootstrap.
//!
//! ```no_run
//! # async fn run() -> Result<(), adb_client::AdbError> {
//! use adb_client::{AdbConnection, AdbKey, UsbTransport};
//! let key = AdbKey::generate()?;
//! let transport = Box::new(UsbTransport::open().await?);
//! let mut connection = AdbConnection::connect(transport, &key, "linkforge@desktop").await?;
//! let output = adb_client::shell::exec(&mut connection, "getprop ro.product.model").await?;
//! println!("{}", String::from_utf8_lossy(&output.stdout));
//! # Ok(())
//! # }
//! ```

pub mod auth;
pub mod bootstrap;
pub mod error;
pub mod packet;
pub mod shell;
pub mod sync;
pub mod transport;

use std::collections::VecDeque;
use std::time::Duration;

pub use auth::AdbKey;
pub use error::AdbError;
pub use transport::{TcpTransport, Transport, UsbTransport};

use packet::{
    Message, A_AUTH, A_CLSE, A_CNXN, A_OKAY, A_OPEN, A_WRTE, A_VERSION, MAX_PAYLOAD,
};

/// One open ADB stream.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stream {
    /// Host-side id.
    pub local: u32,
    /// Phone-side id.
    pub remote: u32,
}

/// An authenticated ADB connection.
pub struct AdbConnection {
    transport: Box<dyn Transport>,
    max_payload: usize,
    next_id: u32,
    banner: String,
    /// Data that arrived while a write waited for its `OKAY`, with the local
    /// stream id. `read_stream` returns it first.
    inbox: VecDeque<(u32, Vec<u8>)>,
}

impl std::fmt::Debug for AdbConnection {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AdbConnection")
            .field("banner", &self.banner)
            .field("max_payload", &self.max_payload)
            .finish_non_exhaustive()
    }
}

impl AdbConnection {
    /// Run the CNXN/AUTH handshake.
    pub async fn connect(
        transport: Box<dyn Transport>,
        key: &AdbKey,
        name: &str,
    ) -> Result<Self, AdbError> {
        let mut connection = Self {
            transport,
            max_payload: MAX_PAYLOAD,
            next_id: 1,
            banner: String::new(),
            inbox: VecDeque::new(),
        };
        connection.handshake(key, name).await?;
        Ok(connection)
    }

    /// Connect to an ADB server over TCP.
    pub async fn connect_tcp(
        address: &str,
        key: &AdbKey,
        name: &str,
    ) -> Result<Self, AdbError> {
        let transport = Box::new(TcpTransport::connect(address).await?);
        Self::connect(transport, key, name).await
    }

    /// Phone banner from the CNXN reply.
    pub fn banner(&self) -> &str {
        &self.banner
    }

    async fn handshake(&mut self, key: &AdbKey, name: &str) -> Result<(), AdbError> {
        let payload = b"host::\0".to_vec();
        self.send(Message::new(
            A_CNXN,
            A_VERSION,
            self.max_payload as u32,
            payload,
        ))
        .await?;

        let deadline = tokio::time::Instant::now() + Duration::from_secs(60);
        let mut attempts = 0u8;
        let mut sent_key = false;

        loop {
            let message = match tokio::time::timeout_at(deadline, self.recv()).await {
                Ok(result) => result?,
                Err(_) => return Err(AdbError::Timeout),
            };
            tracing::debug!(
                command = format_args!("{:#010x}", message.command),
                arg0 = message.arg0,
                bytes = message.payload.len(),
                "ADB handshake reply"
            );
            match message.command {
                A_CNXN => {
                    self.banner = String::from_utf8_lossy(&message.payload)
                        .trim_end_matches('\0')
                        .to_string();
                    return Ok(());
                }
                A_AUTH if message.arg0 == 1 => {
                    if sent_key {
                        return Err(AdbError::Unauthorized);
                    }
                    attempts += 1;
                    if attempts == 1 {
                        let signature = key.sign_token(&message.payload)?;
                        tracing::debug!(
                            token = message.payload.len(),
                            signature = signature.len(),
                            "sending the AUTH signature"
                        );
                        self.send(Message::new(A_AUTH, 2, 0, signature)).await?;
                    } else {
                        let public = key.android_public_key(name);
                        tracing::debug!(bytes = public.len(), "sending the AUTH public key");
                        self.send(Message::new(A_AUTH, 3, 0, public.into_bytes()))
                            .await?;
                        sent_key = true;
                    }
                }
                other => {
                    return Err(AdbError::Protocol(format!(
                        "unexpected command {other:#010x} during handshake"
                    )))
                }
            }
        }
    }

    async fn send(&mut self, message: Message) -> Result<(), AdbError> {
        packet::write_message(self.transport.as_mut(), &message).await
    }

    async fn recv(&mut self) -> Result<Message, AdbError> {
        packet::read_message(self.transport.as_mut()).await
    }

    /// Open a service stream and wait for `OKAY`.
    pub async fn open_stream(&mut self, service: &str) -> Result<Stream, AdbError> {
        let local = self.next_id;
        self.next_id = self.next_id.wrapping_add(1).max(1);
        let mut payload = service.as_bytes().to_vec();
        payload.push(0);
        self.send(Message::new(A_OPEN, local, 0, payload)).await?;

        loop {
            let message = self.recv().await?;
            if message.arg1 != local {
                continue;
            }
            match message.command {
                A_OKAY => {
                    return Ok(Stream {
                        local,
                        remote: message.arg0,
                    })
                }
                A_CLSE => {
                    return Err(AdbError::Rejected(format!(
                        "phone closed the {service} stream"
                    )))
                }
                _ => {}
            }
        }
    }

    /// Read the next chunk of a stream, or `None` when it closes.
    pub async fn read_stream(&mut self, stream: &Stream) -> Result<Option<Vec<u8>>, AdbError> {
        if let Some(index) = self.inbox.iter().position(|(id, _)| *id == stream.local) {
            return Ok(self.inbox.remove(index).map(|(_, payload)| payload));
        }
        loop {
            let message = self.recv().await?;
            if message.arg1 != stream.local {
                continue;
            }
            match message.command {
                A_WRTE => {
                    self.send(Message::new(
                        A_OKAY,
                        stream.local,
                        stream.remote,
                        Vec::new(),
                    ))
                    .await?;
                    return Ok(Some(message.payload));
                }
                A_CLSE => return Ok(None),
                A_OKAY => {}
                other => {
                    tracing::debug!(
                        command = format_args!("{other:#010x}"),
                        arg0 = message.arg0,
                        arg1 = message.arg1,
                        payload = %String::from_utf8_lossy(&message.payload),
                        "unexpected message on a stream"
                    );
                }
            }
        }
    }

    /// True when the phone already sent data that nobody read yet.
    pub fn has_unread(&self, stream: &Stream) -> bool {
        self.inbox.iter().any(|(id, _)| *id == stream.local)
    }

    /// Write bytes to a stream, waiting for flow control after each chunk.
    pub async fn write_stream(&mut self, stream: &Stream, data: &[u8]) -> Result<(), AdbError> {
        for chunk in data.chunks(self.max_payload) {
            self.send(Message::new(
                A_WRTE,
                stream.local,
                stream.remote,
                chunk.to_vec(),
            ))
            .await?;
            loop {
                let message = self.recv().await?;
                if message.arg1 != stream.local {
                    continue;
                }
                match message.command {
                    A_OKAY => break,
                    A_WRTE => {
                        self.send(Message::new(
                            A_OKAY,
                            stream.local,
                            stream.remote,
                            Vec::new(),
                        ))
                        .await?;
                        self.inbox.push_back((stream.local, message.payload));
                    }
                    A_CLSE => {
                        return Err(AdbError::Rejected(
                            "phone closed the stream during a write".into(),
                        ))
                    }
                    other => {
                        tracing::debug!(
                            command = format_args!("{other:#010x}"),
                            arg0 = message.arg0,
                            arg1 = message.arg1,
                            payload = %String::from_utf8_lossy(&message.payload),
                            "unexpected message during a write"
                        );
                    }
                }
            }
        }
        Ok(())
    }

    /// Close a stream.
    pub async fn close_stream(&mut self, stream: &Stream) -> Result<(), AdbError> {
        self.send(Message::new(
            A_CLSE,
            stream.local,
            stream.remote,
            Vec::new(),
        ))
        .await
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn stream_ids_are_stable() {
        let stream = Stream {
            local: 3,
            remote: 9,
        };
        assert_eq!(stream.local, 3);
        assert_eq!(stream.remote, 9);
    }

    /// A phone that answers with prepared messages.
    struct Script {
        incoming: VecDeque<u8>,
        sent: std::sync::Arc<std::sync::Mutex<Vec<u8>>>,
    }

    #[async_trait::async_trait]
    impl Transport for Script {
        async fn read_exact(&mut self, buf: &mut [u8]) -> Result<(), AdbError> {
            if self.incoming.len() < buf.len() {
                return Err(AdbError::Timeout);
            }
            for byte in buf {
                *byte = self.incoming.pop_front().unwrap();
            }
            Ok(())
        }

        async fn write_all(&mut self, data: &[u8]) -> Result<(), AdbError> {
            self.sent.lock().unwrap().extend_from_slice(data);
            Ok(())
        }

        async fn shutdown(&mut self) -> Result<(), AdbError> {
            Ok(())
        }
    }

    #[tokio::test]
    async fn a_push_that_fails_early_reports_the_reason_and_stops() {
        let mut fail = Vec::from(*b"FAIL");
        fail.extend_from_slice(&23u32.to_le_bytes());
        fail.extend_from_slice(b"No space left on device");
        let sent = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let mut incoming = VecDeque::new();
        for message in [
            Message::new(A_CNXN, A_VERSION, 4096, b"device::".to_vec()),
            Message::new(A_OKAY, 9, 1, Vec::new()),
            // SEND is accepted, then the reason arrives before the OKAY of the
            // first DATA chunk.
            Message::new(A_OKAY, 9, 1, Vec::new()),
            Message::new(A_WRTE, 9, 1, fail),
            Message::new(A_OKAY, 9, 1, Vec::new()),
        ] {
            incoming.extend(message.encode().unwrap());
        }
        let transport = Box::new(Script {
            incoming,
            sent: std::sync::Arc::clone(&sent),
        });
        let key = AdbKey::generate().unwrap();
        let mut connection = AdbConnection::connect(transport, &key, "test").await.unwrap();
        let data = vec![0u8; 3 * sync::SYNC_DATA_MAX];
        let error = sync::push(&mut connection, "/data/local/tmp/x", &data, 0)
            .await
            .unwrap_err();
        assert!(
            matches!(&error, AdbError::Rejected(message) if message == "No space left on device"),
            "{error}"
        );
        assert!(
            sent.lock().unwrap().len() < 2 * sync::SYNC_DATA_MAX,
            "the rest of the file must not be sent"
        );
    }
}
