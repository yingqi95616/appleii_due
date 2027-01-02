//! Minimal PulseAudio native-protocol playback client.
//!
//! This exists as a fallback for Linux/WSL systems where ALSA has no usable
//! PCM device (for example WSLg, which exposes its audio through a PulseAudio
//! server socket but may not ship the ALSA Pulse plugin). It only implements
//! the small subset of the native protocol needed to open a mono S16LE
//! playback stream and write PCM to it, without depending on libpulse.

use std::env;
use std::fs;
use std::io::{Read, Write};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::io::FromRawFd;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::time::Duration;

// Protocol version advertised to the server. Version 13 keeps the handshake
// and stream-creation payload simple while still being universally supported.
const PROTOCOL_VERSION: u32 = 13;

const COMMAND_ERROR: u32 = 0;
const COMMAND_REPLY: u32 = 2;
const COMMAND_CREATE_PLAYBACK_STREAM: u32 = 3;
const COMMAND_AUTH: u32 = 8;
const COMMAND_SET_CLIENT_NAME: u32 = 9;
const COMMAND_REQUEST: u32 = 61;
const COMMAND_OVERFLOW: u32 = 62;
const COMMAND_UNDERFLOW: u32 = 63;
const COMMAND_PLAYBACK_STREAM_KILLED: u32 = 64;

const PA_INVALID_INDEX: u32 = 0xFFFF_FFFF;
const PA_VOLUME_NORM: u32 = 0x10000;

// Tag bytes from pulsecore/tagstruct.h.
const TAG_U32: u8 = b'L';
const TAG_SAMPLE_SPEC: u8 = b'a';
const TAG_ARBITRARY: u8 = b'x';
const TAG_BOOLEAN_TRUE: u8 = b'1';
const TAG_BOOLEAN_FALSE: u8 = b'0';
const TAG_STRING: u8 = b't';
const TAG_STRING_NULL: u8 = b'N';
const TAG_CHANNEL_MAP: u8 = b'm';
const TAG_CVOLUME: u8 = b'v';
const TAG_PROPLIST: u8 = b'P';

pub struct Pulse {
    stream: UnixStream,
    channel: u32,
    sample_rate: u32,
    // Bytes the server has asked us to send (PulseAudio flow control).
    requested_bytes: usize,
    // PCM waiting to be sent once the server requests room for it.
    pending: Vec<u8>,
    // Incremental incoming-packet buffer for reading server control messages.
    incoming: Vec<u8>,
    // After an underflow, place the next packet at the server's current read
    // position instead of the stale write index (which is behind the silence
    // the server inserted while underrunning).
    needs_resync: bool,
    dead: bool,
}

impl Pulse {
    pub fn open(sample_rate: u32) -> Result<Self, String> {
        let candidates = find_server_sockets();
        if candidates.is_empty() {
            return Err("no PulseAudio socket".to_string());
        }
        let mut last_err = String::new();
        let mut connected = None;
        for path in candidates {
            match connect_unix_timeout(&path, Duration::from_millis(150)) {
                Ok(stream) => {
                    connected = Some(stream);
                    break;
                }
                Err(e) => last_err = format!("connect {}: {e}", path.display()),
            }
        }
        let stream = connected.ok_or(last_err)?;
        stream
            .set_read_timeout(Some(Duration::from_millis(300)))
            .map_err(|e| e.to_string())?;
        stream
            .set_write_timeout(Some(Duration::from_millis(300)))
            .map_err(|e| e.to_string())?;

        let mut pulse = Self {
            stream,
            channel: PA_INVALID_INDEX,
            sample_rate,
            requested_bytes: 0,
            pending: Vec::new(),
            incoming: Vec::new(),
            needs_resync: false,
            dead: false,
        };
        pulse.handshake()?;
        Ok(pulse)
    }

    fn handshake(&mut self) -> Result<(), String> {
        // AUTH(version, 256-byte cookie). Local Unix-socket connections are
        // authenticated by uid credentials by the server; the cookie is only
        // needed for non-local/cookie-protected servers, so send ours if a
        // cookie file exists and zeroes otherwise.
        let mut auth = TagBuf::new();
        auth.u32(PROTOCOL_VERSION);
        let cookie = load_cookie();
        auth.arbitrary(&cookie);
        self.send_command(COMMAND_AUTH, 1, auth.as_bytes())?;
        let reply = self.read_reply(1)?;
        // Ignore the version/flags; we advertised v13 and the server accepted.
        first_u32(&reply).ok_or_else(|| "short AUTH reply".to_string())?;

        let mut name = TagBuf::new();
        name.proplist(&[("application.name", "apple2-rs")]);
        self.send_command(COMMAND_SET_CLIENT_NAME, 2, name.as_bytes())?;
        let reply = self.read_reply(2)?;
        first_u32(&reply).ok_or_else(|| "short SET_CLIENT_NAME reply".to_string())?;

        let mut create = TagBuf::new();
        // PA_SAMPLE_S16LE = 3, mono = 1 channel, MONO channel position = 0.
        create.sample_spec(3, 1, self.sample_rate);
        create.channel_map(1, &[0]);
        create.u32(PA_INVALID_INDEX); // default sink
        create.string_null(); // default sink name
        create.u32(PA_INVALID_INDEX); // maxlength: server default
        create.boolean(false); // start uncorked
        // ~50 ms maximum queued audio at 44.1 kHz mono S16LE. Actual latency
        // stays low because the stream starts prebuffering-free and we only
        // send samples when the emulated speaker is producing sound.
        let bytes_per_sec = self.sample_rate * 2;
        create.u32(bytes_per_sec / 20); // tlength
        create.u32(0); // prebuf: start immediately
        create.u32(bytes_per_sec / 100); // minreq
        create.u32(0); // syncid
        create.cvolume(1, PA_VOLUME_NORM);
        // Protocol >= 12 flags.
        for _ in 0..7 {
            create.boolean(false);
        }
        // Protocol >= 13 fields.
        create.boolean(false); // start muted
        create.boolean(false); // adjust latency
        create.proplist(&[("media.name", "Apple II speaker")]);

        self.send_command(COMMAND_CREATE_PLAYBACK_STREAM, 3, create.as_bytes())?;
        let reply = self.read_reply(3)?;
        self.channel = u32_field(&reply, 0)
            .ok_or_else(|| "short CREATE_PLAYBACK_STREAM reply".to_string())?;
        if self.channel == PA_INVALID_INDEX {
            return Err("invalid stream channel".into());
        }
        let stream_index = u32_field(&reply, 1)
            .ok_or_else(|| "short CREATE_PLAYBACK_STREAM reply".to_string())?;
        if stream_index == PA_INVALID_INDEX {
            return Err("invalid sink input".into());
        }
        self.requested_bytes = u32_field(&reply, 2).unwrap_or(0) as usize;
        Ok(())
    }

    fn send_command(&mut self, command: u32, tag: u32, body: &[u8]) -> Result<(), String> {
        let mut payload = TagBuf::new();
        payload.u32(command);
        payload.u32(tag);
        payload.data.extend_from_slice(body);
        let payload = payload.data;

        let mut packet = Vec::with_capacity(20 + payload.len());
        packet.extend_from_slice(&(payload.len() as u32).to_be_bytes());
        packet.extend_from_slice(&0xFFFF_FFFFu32.to_be_bytes()); // control channel
        packet.extend_from_slice(&0u32.to_be_bytes()); // offset hi
        packet.extend_from_slice(&0u32.to_be_bytes()); // offset lo
        packet.extend_from_slice(&0u32.to_be_bytes()); // flags
        packet.extend_from_slice(&payload);
        self.stream
            .write_all(&packet)
            .map_err(|e| format!("pulse write: {e}"))
    }

    fn read_packet(&mut self) -> Result<Vec<u8>, String> {
        let mut header = [0u8; 20];
        self.stream
            .read_exact(&mut header)
            .map_err(|e| format!("pulse read header: {e}"))?;
        let length = u32::from_be_bytes([header[0], header[1], header[2], header[3]]) as usize;
        if length > 16 * 1024 * 1024 {
            return Err("oversized pulse packet".into());
        }
        let mut payload = vec![0u8; length];
        self.stream
            .read_exact(&mut payload)
            .map_err(|e| format!("pulse read payload: {e}"))?;
        Ok(payload)
    }

    fn read_reply(&mut self, expected_tag: u32) -> Result<Vec<u8>, String> {
        loop {
            let payload = self.read_packet()?;
            if payload.len() < 10 || payload[0] != TAG_U32 || payload[5] != TAG_U32 {
                continue;
            }
            let command = u32::from_be_bytes([payload[1], payload[2], payload[3], payload[4]]);
            let tag = u32::from_be_bytes([payload[6], payload[7], payload[8], payload[9]]);
            if tag != expected_tag {
                // Asynchronous server message (e.g. REQUEST for more data).
                continue;
            }
            let body = &payload[10..];
            if command == COMMAND_ERROR {
                let err = first_u32(body).unwrap_or(0);
                return Err(format!("pulse error {err}"));
            }
            if command != COMMAND_REPLY {
                return Err(format!("unexpected pulse reply {command}"));
            }
            return Ok(body.to_vec());
        }
    }

    fn drain_incoming(&mut self) {
        let fd = std::os::unix::io::AsRawFd::as_raw_fd(&self.stream);
        let mut buf = [0u8; 4096];
        loop {
            let n = unsafe {
                libc::recv(
                    fd,
                    buf.as_mut_ptr() as *mut libc::c_void,
                    buf.len(),
                    libc::MSG_DONTWAIT,
                )
            };
            if n > 0 {
                self.incoming.extend_from_slice(&buf[..n as usize]);
                continue;
            }
            if n == 0 {
                self.dead = true;
                break;
            }
            let err = std::io::Error::last_os_error();
            if err.kind() == std::io::ErrorKind::WouldBlock {
                break;
            }
            if err.kind() == std::io::ErrorKind::Interrupted {
                continue;
            }
            self.dead = true;
            break;
        }

        let mut offset = 0usize;
        while self.incoming.len() - offset >= 20 {
            let len = u32::from_be_bytes([
                self.incoming[offset],
                self.incoming[offset + 1],
                self.incoming[offset + 2],
                self.incoming[offset + 3],
            ]) as usize;
            let channel = u32::from_be_bytes([
                self.incoming[offset + 4],
                self.incoming[offset + 5],
                self.incoming[offset + 6],
                self.incoming[offset + 7],
            ]);
            if len > 16 * 1024 * 1024 {
                self.dead = true;
                return;
            }
            let total = 20 + len;
            if self.incoming.len() - offset < total {
                break;
            }
            if channel == 0xFFFF_FFFF {
                let payload = self.incoming[offset + 20..offset + total].to_vec();
                self.handle_command(&payload);
            }
            offset += total;
        }
        if offset > 0 {
            self.incoming.drain(..offset);
        }
    }

    fn handle_command(&mut self, payload: &[u8]) {
        let command = first_u32(payload).unwrap_or(u32::MAX);
        let body = if payload.len() >= 10 { &payload[10..] } else { &[] };
        match command {
            COMMAND_REQUEST => {
                // u32 stream_index, u32 requested byte count
                if let Some(bytes) = u32_field(body, 1) {
                    self.requested_bytes =
                        self.requested_bytes.saturating_add(bytes as usize);
                }
            }
            COMMAND_ERROR | COMMAND_PLAYBACK_STREAM_KILLED => {
                self.dead = true;
            }
            COMMAND_UNDERFLOW => {
                self.needs_resync = true;
            }
            COMMAND_OVERFLOW => {}
            _ => {}
        }
    }

    fn flush_pending(&mut self) {
        loop {
            if self.pending.is_empty() || self.requested_bytes < 2 || self.dead {
                return;
            }
            let n = self.pending.len().min(self.requested_bytes) & !1;
            if n == 0 {
                return;
            }
            let seek = if self.needs_resync {
                2u32 // PA_SEEK_RELATIVE_ON_READ: align to current server read index
            } else {
                0u32 // PA_SEEK_RELATIVE with offset 0: normal append
            };
            let mut packet = Vec::with_capacity(20 + n);
            packet.extend_from_slice(&(n as u32).to_be_bytes());
            packet.extend_from_slice(&self.channel.to_be_bytes());
            packet.extend_from_slice(&0u32.to_be_bytes()); // offset hi
            packet.extend_from_slice(&0u32.to_be_bytes()); // offset lo
            packet.extend_from_slice(&seek.to_be_bytes());
            packet.extend_from_slice(&self.pending[..n]);
            if self.stream.write_all(&packet).is_err() {
                self.dead = true;
                return;
            }
            self.needs_resync = false;
            self.pending.drain(..n);
            self.requested_bytes -= n;
        }
    }

    /// Queue PCM; the caller pumps to send whatever the server has room for.
    pub fn play(&mut self, samples: &[i16]) -> bool {
        if self.dead {
            return false;
        }
        self.pending.reserve(samples.len() * 2);
        for &sample in samples {
            let bytes = sample.to_le_bytes();
            self.pending.extend_from_slice(&bytes);
        }
        true
    }

    /// Drain server flow-control messages and send queued PCM as requested.
    pub fn pump(&mut self) -> bool {
        if self.dead {
            return false;
        }
        self.drain_incoming();
        if self.dead {
            return false;
        }
        self.flush_pending();
        !self.dead
    }

    /// Cork or uncork the stream. Corking stops the server feeding silence to
    /// the sink while idle. Cork preserves the stream's playback timeline, so
    /// no resync is needed when uncorking.
    pub fn set_corked(&mut self, corked: bool) -> bool {
        if self.dead {
            return false;
        }
        let mut body = TagBuf::new();
        body.u32(self.channel);
        body.boolean(corked);
        if self.send_command(41, 0, body.as_bytes()).is_err() {
            self.dead = true;
            return false;
        }
        true
    }

    pub fn pending_empty(&self) -> bool {
        self.pending.is_empty()
    }

    pub fn finish(&mut self) {
        let _ = self.stream.flush();
    }
}

fn first_u32(body: &[u8]) -> Option<u32> {
    u32_field(body, 0)
}

fn u32_field(body: &[u8], index: usize) -> Option<u32> {
    let start = index.checked_mul(5)?;
    if body.len() < start + 5 || body[start] != TAG_U32 {
        return None;
    }
    Some(u32::from_be_bytes([
        body[start + 1],
        body[start + 2],
        body[start + 3],
        body[start + 4],
    ]))
}

fn find_server_sockets() -> Vec<PathBuf> {
    let mut candidates = Vec::new();
    let mut push_unique = |p: PathBuf| {
        if p.exists() && !candidates.contains(&p) {
            candidates.push(p);
        }
    };

    if let Ok(server) = env::var("PULSE_SERVER") {
        for entry in server.split_whitespace() {
            if let Some(path) = entry.strip_prefix("unix:") {
                if !path.is_empty() {
                    push_unique(PathBuf::from(path));
                }
            } else if entry.starts_with('/') {
                push_unique(PathBuf::from(entry));
            }
        }
    }

    if let Ok(runtime) = env::var("XDG_RUNTIME_DIR") {
        push_unique(PathBuf::from(runtime).join("pulse/native"));
    }

    let uid = unsafe { libc::getuid() };
    push_unique(PathBuf::from(format!("/run/user/{uid}/pulse/native")));
    candidates
}

/// Connect to a Unix socket without ever blocking indefinitely. A wedged
/// audio server with a full listen backlog can otherwise make a normal
/// blocking `connect()` hang the whole emulator at startup.
fn connect_unix_timeout(path: &Path, timeout: Duration) -> Result<UnixStream, String> {
    let bytes = path.as_os_str().as_bytes();
    if bytes.len() >= 108 {
        return Err("socket path too long".into());
    }
    unsafe {
        let fd = libc::socket(
            libc::AF_UNIX,
            libc::SOCK_STREAM | libc::SOCK_NONBLOCK | libc::SOCK_CLOEXEC,
            0,
        );
        if fd < 0 {
            return Err(std::io::Error::last_os_error().to_string());
        }

        let mut addr: libc::sockaddr_un = std::mem::zeroed();
        addr.sun_family = libc::AF_UNIX as _;
        for (i, &b) in bytes.iter().enumerate() {
            addr.sun_path[i] = b as libc::c_char;
        }
        let addr_len = (std::mem::size_of::<libc::sa_family_t>() + bytes.len() + 1)
            as libc::socklen_t;
        let rc = libc::connect(
            fd,
            &addr as *const _ as *const libc::sockaddr,
            addr_len,
        );
        if rc < 0 {
            let err = std::io::Error::last_os_error();
            if err.kind() != std::io::ErrorKind::WouldBlock
                && err.raw_os_error() != Some(libc::EINPROGRESS)
            {
                libc::close(fd);
                return Err(err.to_string());
            }
            let mut pfd = libc::pollfd {
                fd,
                events: libc::POLLOUT,
                revents: 0,
            };
            let ms = timeout.as_millis().min(i32::MAX as u128) as libc::c_int;
            let pr = libc::poll(&mut pfd, 1, ms);
            if pr <= 0 {
                libc::close(fd);
                return Err("connect timed out".into());
            }
            let mut so_err: libc::c_int = 0;
            let mut len = std::mem::size_of::<libc::c_int>() as libc::socklen_t;
            let cr = libc::getsockopt(
                fd,
                libc::SOL_SOCKET,
                libc::SO_ERROR,
                &mut so_err as *mut _ as *mut libc::c_void,
                &mut len,
            );
            if cr < 0 || so_err != 0 {
                let msg = if cr < 0 {
                    std::io::Error::last_os_error().to_string()
                } else {
                    std::io::Error::from_raw_os_error(so_err).to_string()
                };
                libc::close(fd);
                return Err(msg);
            }
        }

        let flags = libc::fcntl(fd, libc::F_GETFL);
        if flags >= 0 {
            libc::fcntl(fd, libc::F_SETFL, flags & !libc::O_NONBLOCK);
        }
        Ok(UnixStream::from_raw_fd(fd))
    }
}

fn load_cookie() -> [u8; 256] {
    let mut cookie = [0u8; 256];
    let mut candidates = Vec::new();
    if let Ok(config) = env::var("XDG_CONFIG_HOME") {
        candidates.push(PathBuf::from(config).join("pulse/cookie"));
    }
    if let Ok(home) = env::var("HOME") {
        candidates.push(PathBuf::from(&home).join(".config/pulse/cookie"));
        candidates.push(PathBuf::from(&home).join(".pulse-cookie"));
    }
    for path in candidates {
        if let Ok(data) = fs::read(&path) {
            let n = data.len().min(cookie.len());
            cookie[..n].copy_from_slice(&data[..n]);
            break;
        }
    }
    cookie
}

/// Builds a PulseAudio protocol tagstruct.
struct TagBuf {
    data: Vec<u8>,
}

impl TagBuf {
    fn new() -> Self {
        Self { data: Vec::new() }
    }

    fn as_bytes(&self) -> &[u8] {
        &self.data
    }

    fn u32(&mut self, value: u32) {
        self.data.push(TAG_U32);
        self.data.extend_from_slice(&value.to_be_bytes());
    }

    fn arbitrary(&mut self, bytes: &[u8]) {
        self.data.push(TAG_ARBITRARY);
        self.data.extend_from_slice(&(bytes.len() as u32).to_be_bytes());
        self.data.extend_from_slice(bytes);
    }

    fn boolean(&mut self, value: bool) {
        self.data
            .push(if value { TAG_BOOLEAN_TRUE } else { TAG_BOOLEAN_FALSE });
    }

    fn string(&mut self, value: &str) {
        self.data.push(TAG_STRING);
        self.data.extend_from_slice(value.as_bytes());
        self.data.push(0);
    }

    fn string_null(&mut self) {
        self.data.push(TAG_STRING_NULL);
    }

    fn sample_spec(&mut self, format: u8, channels: u8, rate: u32) {
        self.data.push(TAG_SAMPLE_SPEC);
        self.data.push(format);
        self.data.push(channels);
        self.data.extend_from_slice(&rate.to_be_bytes());
    }

    fn channel_map(&mut self, channels: u8, positions: &[u8]) {
        self.data.push(TAG_CHANNEL_MAP);
        self.data.push(channels);
        self.data.extend_from_slice(positions);
    }

    fn cvolume(&mut self, channels: u8, volume: u32) {
        self.data.push(TAG_CVOLUME);
        self.data.push(channels);
        for _ in 0..channels {
            self.data.extend_from_slice(&volume.to_be_bytes());
        }
    }

    fn proplist(&mut self, props: &[(&str, &str)]) {
        self.data.push(TAG_PROPLIST);
        for &(key, value) in props {
            self.string(key);
            let mut bytes = value.as_bytes().to_vec();
            bytes.push(0); // PulseAudio string proplist values include the NUL.
            self.u32(bytes.len() as u32);
            self.arbitrary(&bytes);
        }
        self.string_null();
    }
}
