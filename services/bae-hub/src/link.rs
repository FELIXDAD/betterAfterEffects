//! [`PeerLink`]: one client connection as the relay sees it.

use std::time::Duration;

use bae_sync::{HubTransport, Message, SyncError, Transport};

use crate::config::Access;

/// Wraps the WebSocket ([`HubTransport`], non-blocking after the handshake):
///
/// - read-only connections may say hello, ask for snapshots and publish presence;
///   their `Updates` and `Snapshot`s are dropped;
/// - a connection that sent nothing for `timeout` is closed (clients say `Hello`
///   every few seconds; silence means a dead link that TCP has not noticed).
///   Counted in bytes ([`HubTransport::set_idle_timeout`]): a large message
///   that takes longer to upload is not cut off while its bytes arrive.
///
/// Link errors are returned as they happen: `SyncSession::pump` imports what it
/// received earlier in the same pump before reporting them, so a client that
/// sends its last edits and closes at once does not lose them.
///
/// A document that does not fit in one message to the client is skipped and
/// the link goes on (the relay's session, spec 2.4 step 3): the client shows
/// what is missing (`Connection::behind`). A client that did not say what it
/// takes ([`HubTransport::peer_max_incoming`], `x-bae-max-incoming`) is older
/// than that and would show nothing: the layer would just never update while
/// the link looks fine. Its link is dropped instead, as hubs did before
/// (spec 3.1): the client shows it failing and connecting again.
pub(crate) struct PeerLink {
    inner: HubTransport,
    access: Access,
    dropped_writes: u64,
}

impl PeerLink {
    pub fn new(mut inner: HubTransport, access: Access, timeout: Duration) -> Self {
        inner.set_idle_timeout(Some(timeout));
        PeerLink {
            inner,
            access,
            dropped_writes: 0,
        }
    }
}

/// Messages that change documents (refused from read-only connections).
fn is_write(msg: &Message) -> bool {
    matches!(msg, Message::Updates { .. } | Message::Snapshot { .. })
}

impl Transport for PeerLink {
    fn send(&mut self, msg: Message) -> Result<(), SyncError> {
        match self.inner.send(msg) {
            Err(SyncError::MessageTooLarge {
                doc: Some(doc),
                size,
                max,
            }) if self.inner.peer_max_incoming().is_none() => Err(SyncError::Hub(format!(
                "{doc} ({} KiB) does not fit in one message ({} KiB) to a client too old to \
                 show what it lacks: dropping its link",
                size >> 10,
                max >> 10
            ))),
            r => r,
        }
    }

    fn recv(&mut self) -> Result<Option<Message>, SyncError> {
        loop {
            match self.inner.recv()? {
                Some(msg) => {
                    if self.access == Access::Read && is_write(&msg) {
                        if self.dropped_writes == 0 {
                            tracing::info!("read-only client sent edits; dropping them");
                        }
                        self.dropped_writes += 1;
                        continue;
                    }
                    return Ok(Some(msg));
                }
                None => return Ok(None),
            }
        }
    }

    fn close(&mut self) -> Result<(), SyncError> {
        self.inner.close()
    }

    /// The WebSocket's: the hub is going away, and reads what the client
    /// sent until the client closes too.
    fn start_closing(&mut self) -> bool {
        self.inner.start_closing()
    }

    /// The WebSocket's: the relay's session holds document data back while it
    /// is over the connection's `max_backlog`.
    fn backlog(&self) -> usize {
        self.inner.backlog()
    }

    /// The WebSocket's: a document whose update is larger is skipped for
    /// this client (`SyncError::MessageTooLarge`), the link stays.
    fn max_message_size(&self) -> Option<usize> {
        self.inner.max_message_size()
    }
}

#[cfg(test)]
mod tests {
    use std::net::TcpListener;

    use bae_sync::DocKey;

    use super::*;

    /// The relay's flow control sees what waits in the WebSocket: without it, a
    /// slow client would be sent everything it lacks again on every `Hello`.
    #[test]
    fn the_backlog_is_the_websockets() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            HubTransport::accept(stream, None).unwrap()
        });
        // Never reads.
        let _client = HubTransport::connect(
            &format!("ws://{addr}/projects/x"),
            None,
            Duration::from_secs(5),
        )
        .unwrap();
        let mut link = PeerLink::new(server.join().unwrap(), Access::Write, Duration::MAX);
        assert_eq!(link.backlog(), 0);
        // Send until something waits in the WebSocket. One send is not enough
        // everywhere: Windows takes a non-blocking send of any size into the
        // kernel as long as less than SO_SNDBUF is outstanding, so only a later
        // send backs up in our own buffer.
        let mut sent = 0;
        while link.backlog() == 0 {
            assert!(sent < 16, "nothing waits after {sent} sends of 8 MiB");
            link.send(Message::Updates {
                doc: DocKey::parse("root").unwrap(),
                version: Default::default(),
                data: vec![1; 8 << 20],
            })
            .unwrap();
            sent += 1;
        }
        assert!(link.backlog() > 0);
    }

    /// A WebSocket handshake written by hand, as a client older than the
    /// message limits in the handshake does it (no `x-bae-max-incoming`).
    fn old_client(addr: std::net::SocketAddr) -> std::net::TcpStream {
        use std::io::{Read, Write};
        let mut tcp = std::net::TcpStream::connect(addr).unwrap();
        tcp.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
        write!(
            tcp,
            "GET /projects/x HTTP/1.1\r\nHost: hub\r\nUpgrade: websocket\r\n\
             Connection: Upgrade\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n\
             Sec-WebSocket-Version: 13\r\n\r\n"
        )
        .unwrap();
        let mut response = Vec::new();
        while !response.ends_with(b"\r\n\r\n") {
            let mut byte = [0];
            tcp.read_exact(&mut byte).unwrap();
            response.push(byte[0]);
        }
        tcp
    }

    /// A document that does not fit in one message to a client is skipped
    /// for a client that said what it takes (it shows what it lacks), and
    /// fails the link of one that did not (older than that: it would show
    /// nothing, so it is dropped as before and shows its link failing).
    /// Presence that does not fit is skipped for both.
    #[test]
    fn a_document_too_large_drops_only_a_client_too_old_to_show_it() {
        use bae_sync::HubLimits;
        let limits = HubLimits {
            max_message: 64 << 10,
            ..HubLimits::default()
        };
        let big = Message::Updates {
            doc: DocKey::parse("root").unwrap(),
            version: Default::default(),
            data: vec![1; 128 << 10],
        };
        for old in [false, true] {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let addr = listener.local_addr().unwrap();
            let server = std::thread::spawn(move || {
                let (stream, _) = listener.accept().unwrap();
                HubTransport::accept_with(stream, None, limits).unwrap()
            });
            let _client: Box<dyn std::any::Any> = if old {
                Box::new(old_client(addr))
            } else {
                Box::new(
                    HubTransport::connect(
                        &format!("ws://{addr}/projects/x"),
                        None,
                        Duration::from_secs(5),
                    )
                    .unwrap(),
                )
            };
            let mut link = PeerLink::new(server.join().unwrap(), Access::Write, Duration::MAX);
            assert_eq!(link.inner.peer_max_incoming().is_none(), old);
            match link.send(big.clone()) {
                Err(SyncError::MessageTooLarge { .. }) => assert!(!old, "skipped for a new client"),
                Err(SyncError::Hub(why)) => {
                    assert!(old, "dropped: {why}");
                    assert!(why.contains("too old"), "{why}");
                }
                other => panic!("old: {old}: {other:?}"),
            }
        }
    }
}
