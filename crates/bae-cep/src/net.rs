//! Local TCP for CEP's Node bridge. One socket table per Node-enabled
//! WebView. Its workers hold weak references so closing the panel closes
//! its endpoints, including when the page never calls destroy().
use std::collections::HashMap;
use std::io::{self, Read, Write};
use std::net::{IpAddr, Shutdown, SocketAddr, TcpListener, TcpStream, ToSocketAddrs};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, Weak, mpsc};
use std::time::Duration;

use serde_json::{Value, json};

use crate::fs::{base64_decode, base64_encode};

pub struct Network {
    sockets: Mutex<HashMap<u64, Endpoint>>,
    emit: Box<dyn Fn(Value) + Send + Sync>,
}

enum Endpoint {
    Server(TcpListener),
    Socket(Arc<TcpStream>, mpsc::SyncSender<()>),
}

impl Drop for Endpoint {
    fn drop(&mut self) {
        if let Endpoint::Socket(socket, _) = self {
            // Also unblock the worker reading the other handle.
            let _ = socket.shutdown(Shutdown::Both);
        }
    }
}

fn address(addr: SocketAddr) -> Value {
    json!({"address":addr.ip(), "port":addr.port(), "family":if addr.is_ipv4() {"IPv4"} else {"IPv6"}})
}

fn error(code: &str) -> Value {
    json!({"err":code})
}

fn io_error(e: io::Error) -> Value {
    use io::ErrorKind::*;
    error(match e.kind() {
        AddrInUse => "EADDRINUSE",
        AddrNotAvailable => "EADDRNOTAVAIL",
        PermissionDenied => "EACCES",
        ConnectionRefused => "ECONNREFUSED",
        ConnectionReset => "ECONNRESET",
        TimedOut | WouldBlock => "ETIMEDOUT",
        BrokenPipe => "EPIPE",
        OutOfMemory => "ENOBUFS",
        _ => "EIO",
    })
}

impl Network {
    pub fn new(emit: impl Fn(Value) + Send + Sync + 'static) -> Arc<Self> {
        Arc::new(Self {
            sockets: Mutex::default(),
            emit: Box::new(emit),
        })
    }

    fn insert(&self, endpoint: Endpoint) -> io::Result<u64> {
        // A socket can own a blocking worker. Bound the number per view.
        let mut sockets = self.sockets.lock().unwrap();
        if sockets.len() >= 64 {
            return Err(io::ErrorKind::OutOfMemory.into());
        }
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        sockets.insert(id, endpoint);
        Ok(id)
    }

    fn socket(self: &Arc<Self>, stream: TcpStream) -> io::Result<Value> {
        let local = address(stream.local_addr()?);
        let peer = address(stream.peer_addr()?);
        // Winsock inherits the nonblocking listener mode on accept().
        // A worker must wait for a byte or FIN, not report WSAEWOULDBLOCK.
        stream.set_nonblocking(false)?;
        stream.set_write_timeout(Some(Duration::from_secs(5)))?;
        let stream = Arc::new(stream);
        let (next, requests) = mpsc::sync_channel(1);
        let id = self.insert(Endpoint::Socket(stream.clone(), next))?;
        let weak = Arc::downgrade(self);
        std::thread::spawn(move || read(weak, id, stream, requests));
        Ok(json!({"id":id,"local":local,"peer":peer}))
    }

    /// Called on the custom protocol worker, never on the UI thread.
    pub fn call(self: &Arc<Self>, op: &str, args: &Value) -> Value {
        if op == "lookup" {
            let Some(host) = args["host"].as_str() else {
                return error("EINVAL");
            };
            let Ok(addrs) = (host, 0).to_socket_addrs() else {
                return error("ENOTFOUND");
            };
            let addresses: Vec<_> = addrs
                .map(|a| json!({"address":a.ip(),"family":if a.is_ipv4(){4}else{6}}))
                .collect();
            return json!({"data":addresses});
        }
        if matches!(op, "listen" | "connect") {
            let Some(port) = args["port"].as_u64().and_then(|n| u16::try_from(n).ok()) else {
                return error("ERR_SOCKET_BAD_PORT");
            };
            // Panel integrations talk to companion apps on this computer.
            // Never turn an omitted address into a public listener.
            let ip = match args["host"].as_str() {
                None | Some("localhost") => IpAddr::from([127, 0, 0, 1]),
                Some(host) => match host.parse::<IpAddr>() {
                    Ok(ip) if ip.is_loopback() => ip,
                    _ => return error("EACCES"),
                },
            };
            let addr = SocketAddr::new(ip, port);
            if op == "connect" {
                return TcpStream::connect_timeout(&addr, Duration::from_secs(5))
                    .and_then(|stream| self.socket(stream))
                    .unwrap_or_else(io_error);
            }
            return self.listen(addr).unwrap_or_else(io_error);
        }
        if op == "reset" {
            self.sockets.lock().unwrap().clear();
            return json!({});
        }
        let Some(id) = args["id"].as_u64() else {
            return error("EINVAL");
        };
        if op == "close" {
            self.sockets.lock().unwrap().remove(&id);
            return json!({});
        }
        let stream = match self.sockets.lock().unwrap().get(&id) {
            Some(Endpoint::Socket(_, next)) if op == "read" => {
                return match next.try_send(()) {
                    Ok(()) => json!({}),
                    Err(mpsc::TrySendError::Full(_)) => error("EALREADY"),
                    Err(mpsc::TrySendError::Disconnected(_)) => error("ERR_SOCKET_CLOSED"),
                };
            }
            Some(Endpoint::Socket(s, _)) => s.clone(),
            _ => return error("ERR_SOCKET_CLOSED"),
        };
        let result = match op {
            "write" => {
                let Some(bytes) = args["data"].as_str().and_then(base64_decode) else {
                    return error("EINVAL");
                };
                (&*stream).write_all(&bytes)
            }
            "end" => stream.shutdown(Shutdown::Write),
            "noDelay" => stream.set_nodelay(args["value"] == true),
            _ => return error("ERR_METHOD_NOT_IMPLEMENTED"),
        };
        match result {
            Ok(()) => json!({}),
            Err(e) => io_error(e),
        }
    }

    fn listen(self: &Arc<Self>, addr: SocketAddr) -> io::Result<Value> {
        let listener = TcpListener::bind(addr)?;
        let local = address(listener.local_addr()?);
        listener.set_nonblocking(true)?;
        let id = self.insert(Endpoint::Server(listener))?;
        let weak = Arc::downgrade(self);
        std::thread::spawn(move || {
            loop {
                let Some(net) = weak.upgrade() else { break };
                let result = match net.sockets.lock().unwrap().get(&id) {
                    Some(Endpoint::Server(listener)) => listener.accept(),
                    _ => break,
                };
                match result {
                    Ok((stream, _)) => match net.socket(stream) {
                        Ok(socket) => (net.emit)(json!({"id":id,"socket":socket})),
                        Err(e) => (net.emit)(json!({"id":id,"error":io_error(e)})),
                    },
                    Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                        drop(net);
                        std::thread::sleep(Duration::from_millis(40));
                    }
                    Err(e) => {
                        (net.emit)(json!({"id":id,"error":io_error(e)}));
                        break;
                    }
                }
            }
        });
        Ok(json!({"id":id,"local":local}))
    }
}

fn read(weak: Weak<Network>, id: u64, stream: Arc<TcpStream>, requests: mpsc::Receiver<()>) {
    // Only deliver another chunk when the page has consumed the last
    // one. A suspended WebView cannot fill the host outbox indefinitely.
    let mut buf = [0; 16384];
    while requests.recv().is_ok() {
        let result = loop {
            match (&*stream).read(&mut buf) {
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                result => break result,
            }
        };
        let Some(net) = weak.upgrade() else { break };
        if !net.sockets.lock().unwrap().contains_key(&id) {
            break;
        }
        match result {
            Ok(0) => {
                (net.emit)(json!({"id":id,"end":true}));
                break;
            }
            Ok(n) => (net.emit)(json!({"id":id,"data":base64_encode(&buf[..n])})),
            Err(e) => {
                (net.emit)(json!({"id":id,"error":io_error(e)}));
                break;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_owning_page_can_exchange_local_bytes() {
        let (tx, rx) = std::sync::mpsc::channel();
        let net = Network::new(move |event| tx.send(event).unwrap());
        let receive = || rx.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(
            net.call("listen", &json!({"port":0,"host":"0.0.0.0"}))["err"],
            "EACCES"
        );
        let server = net.call("listen", &json!({"port":0}));
        let client = net.call("connect", &json!({"port":server["local"]["port"]}));
        let connection = receive();
        assert_eq!(connection["id"], server["id"]);
        let socket = &connection["socket"];
        assert_eq!(
            Network::new(|_| {}).call("read", socket)["err"],
            "ERR_SOCKET_CLOSED"
        );
        assert_eq!(net.call("read", socket), json!({}));
        let bytes = base64_encode(&[0, 255, 42]);
        assert_eq!(
            net.call("write", &json!({"id":client["id"],"data":bytes})),
            json!({})
        );
        let mut received = Vec::new();
        while received.len() < 3 {
            received.extend(base64_decode(receive()["data"].as_str().unwrap()).unwrap());
            assert_eq!(net.call("read", socket), json!({}));
        }
        assert_eq!(received, [0, 255, 42]);
        assert_eq!(net.call("end", &client), json!({}));
        let event = receive();
        assert_eq!(event["end"], true, "{event}");
        net.call("reset", &Value::Null);
        assert!(net.sockets.lock().unwrap().is_empty());
        // Its port is free again. (The system may take a moment to say so, or lend
        // it to a test that runs next to this one.)
        let again = || net.call("listen", &json!({"port":server["local"]["port"]}));
        let free = (0..50).any(|_| {
            let listens = again()["id"].is_number();
            if !listens {
                std::thread::sleep(Duration::from_millis(100));
            }
            listens
        });
        assert!(free, "{}", again());
    }
}
