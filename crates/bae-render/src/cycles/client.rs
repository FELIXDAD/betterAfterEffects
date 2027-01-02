//! Host for the optional native component. Only the render worker waits for
//! IPC. Acknowledging a frame hands the mapping back to the component.
use super::{Image, Notice, Scene, Settings, status};
use bae_ipc::shm::Shm;
use std::io::{self, BufRead, BufReader, Write};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

#[cfg(unix)]
type Input = std::os::unix::net::UnixStream;
#[cfg(windows)]
type Input = std::process::ChildStdin;

const PING: u32 = u32::MAX;
const ACK: u32 = u32::MAX - 1;

fn top_down(data: &[u8], width: u32) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(data.len());
    for line in data.rchunks_exact(width as usize * 8) {
        bytes.extend_from_slice(line);
    }
    bytes
}

struct Process {
    child: Child,
    input: Input,
    rx: mpsc::Receiver<String>,
    buffer: Shm,
    last: Option<Arc<Scene>>,
    serial: u32,
    device: String,
}

impl Drop for Process {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Process {
    fn start(capacity: usize, device: &str) -> io::Result<Self> {
        let exe = super::program().ok_or_else(|| io::Error::other("rimcycles missing"))?;
        #[cfg(windows)]
        status::check_windows_files(exe.parent().unwrap())?;
        let buffer = Shm::create(capacity)?;
        let mut cmd = Command::new(&exe);
        cmd.current_dir(exe.parent().unwrap())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .arg("--serve")
            .arg(capacity.to_string());
        #[cfg(unix)]
        let input = {
            use std::os::fd::OwnedFd;
            let (host, child) = Input::pair()?;
            cmd.stdin(Stdio::from(OwnedFd::from(child))).arg("-");
            host.set_write_timeout(Some(Duration::from_secs(10)))?;
            host
        };
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.stdin(Stdio::piped())
                .creation_flags(0x0800_0000)
                .arg(buffer.name());
        }
        let mut child = cmd.arg(device).spawn()?;
        #[cfg(windows)]
        let input = child.stdin.take().unwrap();
        let stdout = child.stdout.take().unwrap();
        let (tx, rx) = mpsc::channel();
        let mut process = Self {
            child,
            input,
            rx,
            buffer,
            last: None,
            serial: 0,
            device: String::new(),
        };
        std::thread::Builder::new()
            .name("rimcycles-output".into())
            .spawn(move || {
                for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                    if line.starts_with("RIM") && tx.send(line).is_err() {
                        break;
                    }
                }
            })?;
        #[cfg(unix)]
        process.buffer.send_fd(&process.input)?;
        let ready = process
            .rx
            .recv_timeout(Duration::from_secs(30))
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
        process.device = status::handshake(&ready)?.to_owned();
        status::started(&process.device);
        Ok(process)
    }

    fn command(&mut self, code: u32) -> io::Result<()> {
        self.input.write_all(&code.to_le_bytes())?;
        self.input.flush()
    }

    fn render(
        &mut self,
        scene: &Arc<Scene>,
        s: Settings,
        cancel: &impl Fn() -> bool,
        receive: &mut impl FnMut(Image),
    ) -> io::Result<()> {
        self.serial = self.serial.wrapping_add(1).max(1);
        let packet = scene.packet(self.last.as_deref(), self.serial, s);
        if packet.len() > (512 << 20) + 4 {
            return Err(io::Error::other("scene message too large"));
        }
        self.input.write_all(&packet)?;
        self.input.flush()?;
        self.last = Some(scene.clone());
        let start = Instant::now();
        let mut last_seen = start;
        let mut ping = start;
        loop {
            if cancel() {
                return self.command(0);
            }
            if last_seen.elapsed() > Duration::from_secs(15)
                || start.elapsed() > Duration::from_secs(600)
            {
                return Err(io::Error::new(io::ErrorKind::TimedOut, "rimcycles timeout"));
            }
            if ping.elapsed() >= Duration::from_secs(2) {
                self.command(PING)?;
                ping = Instant::now();
            }
            let msg = match self.rx.recv_timeout(Duration::from_millis(12)) {
                Ok(msg) => msg,
                Err(mpsc::RecvTimeoutError::Timeout) => continue,
                Err(e) => return Err(io::Error::other(e)),
            };
            last_seen = Instant::now();
            if msg == "RIM1 PONG" {
                continue;
            }
            let mut fields = msg.split_whitespace();
            if fields.next() != Some("RIM1") || fields.next() != Some("FRAME") {
                return Err(io::Error::other(msg));
            }
            let mut number = || {
                fields
                    .next()
                    .and_then(|v| v.parse::<u32>().ok())
                    .ok_or_else(|| io::Error::other("invalid frame"))
            };
            let serial = number()?;
            let samples = number()?;
            let done = number()? == 1;
            if serial != self.serial {
                self.command(ACK)?;
                continue;
            }
            let (pixels, half) = if s.moving {
                (
                    Vec::new(),
                    top_down(&self.buffer.map[..s.bytes() / 2], s.width),
                )
            } else {
                (
                    bytemuck::cast_slice::<u8, [f32; 4]>(&self.buffer.map[..s.bytes()]).to_vec(),
                    Vec::new(),
                )
            };
            self.command(ACK)?;
            receive(Image {
                size: [s.width, s.height],
                samples,
                done,
                device: self.device.clone(),
                pixels,
                half,
            });
            if done {
                return Ok(());
            }
        }
    }
}

#[derive(Default)]
pub(super) struct Client(Option<Process>);

impl Client {
    /// Retry device initialization on CPU, but leave exhausted devices and
    /// incomplete installations on the editor's default renderer.
    pub fn render(
        &mut self,
        device: &str,
        scene: &Arc<Scene>,
        s: Settings,
        cancel: impl Fn() -> bool,
        mut receive: impl FnMut(Image),
    ) -> io::Result<()> {
        if s.width == 0
            || s.height == 0
            || s.width > 16384
            || s.height > 16384
            || s.bytes() > 1 << 30
        {
            return Err(io::Error::other("invalid image dimensions"));
        }
        for attempt in 0..=1 {
            if cancel() {
                return Ok(());
            }
            if status::blocked() {
                return Err(io::Error::other("Cycles suspended"));
            }
            if self
                .0
                .as_ref()
                .is_some_and(|p| p.buffer.map.len() < s.bytes())
            {
                self.0 = None;
            }
            let result = (|| {
                if self.0.is_none() {
                    self.0 = Some(Process::start(
                        s.bytes().max(1920 * 1080 * 16),
                        if attempt == 0 { device } else { "CPU" },
                    )?);
                }
                self.0
                    .as_mut()
                    .unwrap()
                    .render(scene, s, &cancel, &mut receive)
            })();
            if let Err(e) = result {
                self.0 = None;
                tracing::warn!("rimcycles: {e}");
                let issue = match e.kind() {
                    io::ErrorKind::OutOfMemory => Some(Notice::Memory),
                    io::ErrorKind::NotFound | io::ErrorKind::InvalidData => Some(Notice::Reinstall),
                    _ => status::failure(&e.to_string()),
                };
                if let Some(issue) = issue {
                    status::record(issue);
                    return Err(e);
                }
                if attempt == 1 {
                    return Err(e);
                }
            } else {
                return Ok(());
            }
        }
        unreachable!()
    }
}

#[cfg(test)]
#[test]
fn half_readback_preserves_columns_and_premultiplication() {
    let pixel = |r: f32, a: f32| [r, 0., 0., a].map(|v| half::f16::from_f32(v).to_bits());
    let data = [
        pixel(0., 0.),
        pixel(1., 1.),
        pixel(0.125, 0.5),
        pixel(0., 1.),
    ];
    let image = Image {
        size: [2, 2],
        samples: 1,
        done: true,
        device: String::new(),
        pixels: vec![],
        half: top_down(bytemuck::cast_slice(&data), 2),
    };
    let display = image.display();
    assert_eq!(&display[..8], &[137, 0, 0, 128, 0, 0, 0, 255]);
    assert_eq!(&display[8..12], &[0, 0, 0, 0]);
    assert!(display[12] > 220);
}
