//! Synchronous ExtendScript Socket clients for local companion applications.
use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::time::Duration;

use serde_json::{Value, json};

use super::Result;

#[derive(Default)]
pub(super) struct Clients {
    next: u64,
    streams: BTreeMap<u64, BufReader<TcpStream>>,
}

impl Clients {
    pub fn call(&mut self, op: &str, args: &Value) -> Result<Value> {
        let io = |error: std::io::Error| error.to_string();
        let millis = args["timeout"].as_u64().ok_or("invalid timeout")?;
        let timeout = Duration::from_millis(millis.clamp(1, 30000));
        if op == "socketOpen" {
            let address = args["address"].as_str().ok_or("missing address")?;
            let address: SocketAddr = address
                .replacen("localhost:", "127.0.0.1:", 1)
                .parse()
                .map_err(|_| "expected a local address and port")?;
            if !address.ip().is_loopback() {
                return Err("only loopback connections are supported".into());
            }
            if self.streams.len() >= 64 {
                return Err("too many open sockets".into());
            }
            let stream = TcpStream::connect_timeout(&address, timeout).map_err(io)?;
            self.next += 1;
            self.streams.insert(self.next, BufReader::new(stream));
            return Ok(self.next.into());
        }
        let id = args["id"].as_u64().ok_or("missing socket")?;
        if op == "socketClose" {
            return Ok(self.streams.remove(&id).is_some().into());
        }
        let client = self.streams.get_mut(&id).ok_or("socket is closed")?;
        let binary = args["binary"] == true;
        if op == "socketWrite" {
            let text = args["text"].as_str().ok_or("missing text")?;
            let data = if binary {
                text.chars().map(|c| c as u8).collect()
            } else {
                text.as_bytes().to_vec()
            };
            client
                .get_ref()
                .set_write_timeout(Some(timeout))
                .map_err(io)?;
            client.get_mut().write_all(&data).map_err(io)?;
            return Ok(true.into());
        }
        client
            .get_ref()
            .set_read_timeout(Some(timeout))
            .map_err(io)?;
        let limit = args["limit"]
            .as_u64()
            .ok_or("invalid read length")?
            .min(1024 * 1024);
        let mut data = Vec::new();
        let n = if args["line"] == true {
            client
                .take(limit)
                .read_until(b'\n', &mut data)
                .map_err(io)?
        } else {
            data.resize(limit as usize, 0);
            let n = client.read(&mut data).map_err(io)?;
            data.truncate(n);
            n
        };
        let text = if binary {
            data.into_iter().map(char::from).collect()
        } else {
            String::from_utf8(data).map_err(|e| e.to_string())?
        };
        Ok(json!({"text":text,"eof":limit>0 && n==0}))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn local_client_keeps_bytes_after_a_line_and_closes() {
        let mut clients = Clients::default();
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let mut args =
            json!({"address":listener.local_addr().unwrap().to_string(),"timeout":2000,"limit":64});
        args["id"] = clients.call("socketOpen", &args).unwrap();
        let (mut peer, _) = listener.accept().unwrap();
        peer.write_all(b"ok\r\n\x80\xff").unwrap();
        args["line"] = true.into();
        assert_eq!(clients.call("socketRead", &args).unwrap()["text"], "ok\r\n");
        args["line"] = false.into();
        args["binary"] = true.into();
        assert_eq!(
            clients.call("socketRead", &args).unwrap()["text"],
            "\u{0080}ÿ"
        );
        args["text"] = "test".into();
        clients.call("socketWrite", &args).unwrap();
        let mut bytes = [0; 4];
        peer.read_exact(&mut bytes).unwrap();
        assert_eq!(&bytes, b"test");
        assert_eq!(clients.call("socketClose", &args).unwrap(), true);
        assert!(clients.call("socketRead", &args).is_err());
        args["address"] = "192.0.2.1:80".into();
        assert!(clients.call("socketOpen", &args).is_err());
    }
}
