//! Play together: rooms where up to four Keyfalls hear and see each other's playing.
//!
//! Latency path: key presses, never audio. The MIDI callback hands each note to `tap`, which
//! wakes the sender thread; it sends a tiny UDP packet straight to every other player, so a
//! slow frame never delays a send. Every computer plays everyone's notes on its own synth.
//!
//! - Each note packet also repeats the player's previous 3 notes, so one lost packet is filled
//!   in by the next instead of waiting for a resend.
//! - Every 250 ms each player sends a map of the keys they hold. A key-up lost beyond what the
//!   repeats cover is released within a quarter second; a player who drops out is released.
//! - Players connect to each other directly (a mesh). The host also forwards a player's notes
//!   to anyone who reports not hearing that player directly, so a blocked link still works.
//! - Remote notes play on arrival. Each player's notes use their own synth channel (10 + slot)
//!   so two people holding the same key never cut each other off, and they take that player's
//!   color on screen.

mod transport;

use crate::audio::AudioTx;
use crate::midi::RawMidi;
use std::collections::VecDeque;
use std::net::{ToSocketAddrs, UdpSocket};
pub use transport::{invite_link, parse_invite};
use transport::{Link, Transport};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU8, Ordering};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

pub const PORT: u16 = 47820;
pub const MAX_PLAYERS: usize = 4;
/// Synth channel of the player in slot 0. Channels 10..13 are melodic (9 is drums) and
/// keyboards almost never send on them, so remote players never collide with your own notes.
pub const FIRST_CH: u8 = 10;

const MAGIC: [u8; 3] = [b'K', b'F', 1];
const T_HELLO: u8 = b'H';
const T_ROSTER: u8 = b'W';
const T_NOTE: u8 = b'N';
const T_HELD: u8 = b'K';
const T_PING: u8 = b'P';
const T_PONG: u8 = b'O';
const T_BYE: u8 = b'B';
const T_FULL: u8 = b'F';
const T_SONG_META: u8 = b'S';
const T_SONG_CHUNK: u8 = b'C';
const T_SONG_NACK: u8 = b'Q';
const T_SONG_STATE: u8 = b'T';
/// song files travel in pieces small enough for one packet
const CHUNK: usize = 1000;
const MAX_SONG: usize = 4 << 20;
const SONG_STATE_EVERY: Duration = Duration::from_millis(250);
const SONG_META_EVERY: Duration = Duration::from_millis(1500);
const NACK_EVERY: Duration = Duration::from_millis(300);
/// notes per packet: the new one plus the 3 before it
const REPEAT: usize = 4;
const HELD_EVERY: Duration = Duration::from_millis(250);
const PING_EVERY: Duration = Duration::from_millis(1000);
const ROSTER_EVERY: Duration = Duration::from_millis(2000);
const HELLO_EVERY: Duration = Duration::from_millis(500);
/// a link counts as direct while packets keep coming from that player's own address
const DIRECT_FOR: Duration = Duration::from_millis(3000);
const PEER_TIMEOUT: Duration = Duration::from_secs(6);
const JOIN_TIMEOUT: Duration = Duration::from_secs(8);
/// finding a host by key and getting through two routers can take a while
const JOIN_TIMEOUT_INTERNET: Duration = Duration::from_secs(25);

/// Player colors by synth channel, packed 0x01RRGGBB (0 = none), read lock-free by the renderer.
static COLORS: [AtomicU32; 16] = [const { AtomicU32::new(0) }; 16];
static ACTIVE: AtomicBool = AtomicBool::new(false);
/// which part you play in a shared song: 0 none, 1 left hand, 2 right hand, 3 both
static MY_HAND: AtomicU8 = AtomicU8::new(0);
static TAP: OnceLock<Mutex<Sender<[u8; 3]>>> = OnceLock::new();

/// The color of the remote player whose notes come on synth channel `ch`, if any.
#[inline]
pub fn player_color(ch: u8) -> Option<[u8; 3]> {
    let v = COLORS.get(ch as usize)?.load(Ordering::Relaxed);
    if v == 0 {
        return None;
    }
    Some([(v >> 16) as u8, (v >> 8) as u8, v as u8])
}

/// A note you played (MIDI keyboard or computer keys): send it to the room. Called from the MIDI
/// thread, so it only queues the message for the sender thread.
#[inline]
pub fn tap(b: [u8; 3]) {
    if !ACTIVE.load(Ordering::Relaxed) {
        return;
    }
    let st = b[0] & 0xF0;
    let wanted = st == 0x80 || st == 0x90 || (st == 0xB0 && matches!(b[1], 64 | 66 | 67 | 120 | 123));
    if !wanted {
        return;
    }
    if let Some(tx) = TAP.get() {
        if let Ok(tx) = tx.lock() {
            let _ = tx.send(b);
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Role {
    #[default]
    Off,
    Connecting,
    Hosting,
    Joined,
}

#[derive(Clone, Debug)]
pub struct PlayerView {
    pub slot: u8,
    pub name: String,
    pub color: [u8; 3],
    pub me: bool,
    pub host: bool,
    /// round trip in ms
    pub ping_ms: Option<f32>,
    /// notes come straight from them (not forwarded by the host)
    pub direct: bool,
    /// the link goes through a relay server (works, a little slower)
    pub relayed: bool,
    /// when they last played a note
    pub last_note: Option<Instant>,
    /// the part they play in the shared song (0 none, 1 left, 2 right, 3 both)
    pub hand: u8,
}

/// Where the host's song is: everyone follows it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SongState {
    pub playing: bool,
    /// song position in seconds
    pub pos: f64,
    pub speed: f32,
    pub transpose: i8,
}

/// A song the host shared, as a player received it.
#[derive(Clone, Debug)]
pub struct SharedSong {
    pub id: u32,
    pub name: String,
    pub data: Arc<Vec<u8>>,
}

/// What the menu and the screen show about the room.
#[derive(Clone, Debug, Default)]
pub struct View {
    pub role: Role,
    pub shared: bool,
    pub players: Vec<PlayerView>,
    /// addresses others on this network can join at
    pub invite: Vec<String>,
    /// the link anyone on the internet can join with
    pub link: Option<String>,
    pub status: String,
    /// recent remote key presses for name tags: (slot, pitch, when)
    pub tags: Vec<(u8, u8, Instant)>,
    /// the song the host shared (players only)
    pub song: Option<SharedSong>,
    /// receiving a song: (name, 0..1)
    pub song_progress: Option<(String, f32)>,
    /// the host's song position: (song id, state, when it arrived, one-way delay in s)
    pub song_state: Option<(u32, SongState, Instant, f32)>,
}

impl View {
    /// Where the host's song is right now, allowing for the time it took to get here.
    pub fn song_now(&self) -> Option<(u32, SongState)> {
        let (id, mut st, at, owd) = self.song_state?;
        if st.playing {
            st.pos += (at.elapsed().as_secs_f64() + owd as f64) * st.speed as f64;
        }
        Some((id, st))
    }

    /// Hands other players have claimed (bit 0 left, bit 1 right).
    pub fn claimed_hands(&self) -> u8 {
        self.players.iter().filter(|p| !p.me).fold(0, |a, p| a | p.hand)
    }
}

pub enum Cmd {
    Host { name: String, color: [u8; 3], shared: bool, port: u16, internet: bool },
    Join { addr: String, name: String, color: [u8; 3] },
    Leave,
    ShareSong { name: String, data: Vec<u8> },
}

pub struct Net {
    cmd: Sender<Cmd>,
    #[cfg(test)]
    tap: Sender<[u8; 3]>,
    pub view: Arc<Mutex<View>>,
    /// the host's song position, written by the app each frame
    host_song: Arc<Mutex<Option<SongState>>>,
}

impl Net {
    pub fn start(audio: AudioTx, inject: Sender<RawMidi>) -> Self {
        let (cmd, cmd_rx) = channel();
        let (tap_tx, tap_rx) = channel();
        let _ = TAP.set(Mutex::new(tap_tx.clone()));
        #[cfg(test)]
        let tap = tap_tx;
        let view = Arc::new(Mutex::new(View::default()));
        let shared = Arc::new(Mutex::new(Shared::default()));
        let host_song: Arc<Mutex<Option<SongState>>> = Arc::default();
        {
            let shared = shared.clone();
            std::thread::Builder::new()
                .name("net-send".into())
                .spawn(move || send_loop(tap_rx, shared))
                .expect("spawn net thread");
        }
        {
            let view = view.clone();
            std::thread::Builder::new()
                .name("net-recv".into())
                .spawn({
                    let host_song = host_song.clone();
                    move || Worker { shared, view, audio, inject, cmd: cmd_rx, host_song, in_song: None, out_song: None }.run()
                })
                .expect("spawn net thread");
        }
        Self {
            cmd,
            view,
            host_song,
            #[cfg(test)]
            tap,
        }
    }

    /// Hosting: send this song file to everyone (and to anyone who joins later).
    pub fn share_song(&self, name: &str, data: Vec<u8>) {
        if data.len() <= MAX_SONG {
            let _ = self.cmd.send(Cmd::ShareSong { name: name.to_string(), data });
        }
    }

    /// Hosting: where the shared song is now (None: no song open).
    pub fn set_song_state(&self, st: Option<SongState>) {
        if let Ok(mut g) = self.host_song.lock() {
            *g = st;
        }
    }

    /// The part you play in the shared song: 0 none, 1 left hand, 2 right hand, 3 both.
    pub fn set_my_hand(&self, hand: u8) {
        MY_HAND.store(hand, Ordering::Relaxed);
    }

    pub fn host(&self, name: &str, color: [u8; 3], shared: bool) {
        self.host_on(name, color, shared, PORT, true);
    }

    fn host_on(&self, name: &str, color: [u8; 3], shared: bool, port: u16, internet: bool) {
        let _ = self.cmd.send(Cmd::Host { name: clean_name(name), color, shared, port, internet });
    }

    pub fn join(&self, addr: &str, name: &str, color: [u8; 3]) {
        let _ = self.cmd.send(Cmd::Join { addr: addr.trim().to_string(), name: clean_name(name), color });
    }

    pub fn leave(&self) {
        let _ = self.cmd.send(Cmd::Leave);
    }

    pub fn snapshot(&self) -> View {
        self.view.lock().map(|v| v.clone()).unwrap_or_default()
    }
}

fn clean_name(n: &str) -> String {
    let n: String = n.trim().chars().filter(|c| !c.is_control()).take(20).collect();
    if n.is_empty() {
        "Player".into()
    } else {
        n
    }
}

// ---------------------------------------------------------------------------------------------
// State shared by the two threads

#[derive(Clone)]
struct Peer {
    slot: u8,
    name: String,
    color: [u8; 3],
    host: bool,
    addr: Option<Link>,
    last_heard: Option<Instant>,
    /// last packet that came from their own address (not forwarded)
    last_direct: Option<Instant>,
    rtt: Option<f32>,
    /// newest note sequence number applied
    last_seq: Option<u16>,
    /// keys of theirs sounding here
    held: u128,
    sustain: bool,
    /// players they hear directly (bit per slot), as they last reported
    hears: u8,
    last_note: Option<Instant>,
    hand: u8,
}

impl Peer {
    fn new(slot: u8, name: String, color: [u8; 3], host: bool, addr: Option<Link>) -> Self {
        Self { slot, name, color, host, addr, last_heard: None, last_direct: None, rtt: None, last_seq: None, held: 0, sustain: false, hears: 0, last_note: None, hand: 0 }
    }
}

struct Session {
    host: bool,
    shared: bool,
    me: u8,
    my_name: String,
    my_color: [u8; 3],
    host_addr: Option<Link>,
    /// everyone else
    peers: Vec<Peer>,
    epoch: Instant,
    seq: u16,
    /// my newest notes, newest first: (seq, time ms, status, data1, data2)
    hist: VecDeque<(u16, u16, [u8; 3])>,
    held: u128,
    sustain: bool,
    joined: bool,
    started: Instant,
    join_timeout: Duration,
}

impl Session {
    fn ms(&self) -> u16 {
        self.epoch.elapsed().as_millis() as u16
    }

    /// where my packets go: every peer with a known address
    fn targets(&self) -> Vec<Link> {
        let mut v: Vec<Link> = self.peers.iter().filter_map(|p| p.addr).collect();
        if !self.host {
            if let Some(h) = self.host_addr {
                if !v.contains(&h) {
                    v.push(h);
                }
            }
        }
        v
    }

    fn note_packet(&self) -> Vec<u8> {
        let mut out = header(T_NOTE);
        out.push(self.me);
        let newest = self.hist.front().map_or(0, |h| h.0);
        out.extend_from_slice(&newest.to_le_bytes());
        out.push(self.hist.len() as u8);
        for (_, t, b) in &self.hist {
            out.extend_from_slice(&t.to_le_bytes());
            out.extend_from_slice(b);
        }
        out
    }

    fn held_packet(&self) -> Vec<u8> {
        let mut out = header(T_HELD);
        out.push(self.me);
        out.extend_from_slice(&self.seq.to_le_bytes());
        out.extend_from_slice(&self.held.to_le_bytes());
        out.push(self.sustain as u8);
        out
    }
}

#[derive(Default)]
struct Shared {
    sock: Option<Arc<Transport>>,
    session: Option<Session>,
}

fn header(t: u8) -> Vec<u8> {
    let mut v = Vec::with_capacity(48);
    v.extend_from_slice(&MAGIC);
    v.push(t);
    v
}

/// Sender thread: wakes on each note you play and sends it at once.
fn send_loop(rx: Receiver<[u8; 3]>, shared: Arc<Mutex<Shared>>) {
    while let Ok(b) = rx.recv() {
        let Ok(mut g) = shared.lock() else { continue };
        let Shared { sock, session } = &mut *g;
        let (Some(sock), Some(s)) = (sock.as_ref(), session.as_mut()) else { continue };
        let (st, d1) = (b[0] & 0xF0, (b[1] & 0x7F) as u32);
        match st {
            0x90 if b[2] > 0 => s.held |= 1u128 << d1,
            0x80 | 0x90 => s.held &= !(1u128 << d1),
            // a half-pressed pedal counts too, so a lost "pedal up" after it is still repaired
            0xB0 if b[1] == 64 => s.sustain = b[2] >= crate::half::LIFT,
            0xB0 if b[1] == 120 || b[1] == 123 => s.held = 0, // all notes off
            _ => {}
        }
        // channel bits are dropped: the receiver puts each player on their own channel
        let b = [st, b[1] & 0x7F, b[2] & 0x7F];
        s.seq = s.seq.wrapping_add(1);
        let t = s.ms();
        s.hist.push_front((s.seq, t, b));
        s.hist.truncate(REPEAT);
        let pkt = s.note_packet();
        for a in s.targets() {
            sock.send(&pkt, &a);
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Receiver thread: handles incoming packets, joining, timers

struct Worker {
    shared: Arc<Mutex<Shared>>,
    view: Arc<Mutex<View>>,
    audio: AudioTx,
    inject: Sender<RawMidi>,
    cmd: Receiver<Cmd>,
    host_song: Arc<Mutex<Option<SongState>>>,
    /// players: the song coming from the host
    in_song: Option<InSong>,
    /// host: the song being shared
    out_song: Option<OutSong>,
}

struct OutSong {
    id: u32,
    name: String,
    data: Arc<Vec<u8>>,
    /// last state sent and when
    sent: Option<(SongState, Instant)>,
    meta_at: Instant,
}

impl OutSong {
    fn meta(&self) -> Vec<u8> {
        let mut p = header(T_SONG_META);
        p.extend_from_slice(&self.id.to_le_bytes());
        p.extend_from_slice(&(self.data.len() as u32).to_le_bytes());
        let name = self.name.as_bytes();
        let nl = name.len().min(200);
        p.push(nl as u8);
        p.extend_from_slice(&name[..nl]);
        p
    }

    fn chunk(&self, i: usize) -> Option<Vec<u8>> {
        let a = i * CHUNK;
        if a >= self.data.len() {
            return None;
        }
        let mut p = header(T_SONG_CHUNK);
        p.extend_from_slice(&self.id.to_le_bytes());
        p.extend_from_slice(&(i as u16).to_le_bytes());
        p.extend_from_slice(&self.data[a..(a + CHUNK).min(self.data.len())]);
        Some(p)
    }

    fn chunks(&self) -> usize {
        self.data.len().div_ceil(CHUNK)
    }
}

struct InSong {
    id: u32,
    name: String,
    size: usize,
    parts: Vec<Option<Vec<u8>>>,
    done: Option<Arc<Vec<u8>>>,
    nack_at: Instant,
}

fn state_packet(id: u32, st: &SongState) -> Vec<u8> {
    let mut p = header(T_SONG_STATE);
    p.extend_from_slice(&id.to_le_bytes());
    p.push(st.playing as u8);
    p.extend_from_slice(&st.pos.to_le_bytes());
    p.extend_from_slice(&st.speed.to_le_bytes());
    p.push(st.transpose as u8);
    p
}

struct Timers {
    held: Instant,
    ping: Instant,
    roster: Instant,
    hello: Instant,
    view: Instant,
}

impl Worker {
    fn run(mut self) {
        let now = Instant::now();
        let mut tm = Timers { held: now, ping: now, roster: now, hello: now - HELLO_EVERY, view: now };
        let mut tags: Vec<(u8, u8, Instant)> = Vec::new();
        let mut status = String::new();
        loop {
            // commands
            let sock = self.shared.lock().ok().and_then(|g| g.sock.clone());
            let cmd = if sock.is_none() {
                match self.cmd.recv_timeout(Duration::from_millis(200)) {
                    Ok(c) => Some(c),
                    Err(RecvTimeoutError::Timeout) => None,
                    Err(RecvTimeoutError::Disconnected) => return,
                }
            } else {
                self.cmd.try_recv().ok()
            };
            if let Some(c) = cmd {
                status = self.command(c);
                tm.hello = Instant::now() - HELLO_EVERY;
                tm.roster = Instant::now() - ROSTER_EVERY;
                self.publish(&tags, &status);
                continue;
            }
            let Some(sock) = sock else { continue };
            if let Some((d, from)) = sock.recv(Duration::from_millis(20)) {
                self.packet(&sock, &d, from, &mut tags, &mut status);
            }
            self.timers(&sock, &mut tm, &mut status);
            let now = Instant::now();
            tags.retain(|t| now.duration_since(t.2) < Duration::from_millis(1500));
            if now.duration_since(tm.view) >= Duration::from_millis(100) {
                tm.view = now;
                self.publish(&tags, &status);
            }
        }
    }

    fn command(&mut self, c: Cmd) -> String {
        if let Cmd::ShareSong { name, data } = c {
            let id = (self.out_song.as_ref().map_or(0, |o| o.id) + 1).max(1);
            let o = OutSong { id, name, data: Arc::new(data), sent: None, meta_at: Instant::now() - SONG_META_EVERY };
            if let Ok(g) = self.shared.lock() {
                if let (Some(tr), Some(s)) = (g.sock.as_ref(), g.session.as_ref()) {
                    if s.host {
                        crate::log!("Play together: sharing {} ({} bytes)", o.name, o.data.len());
                        send_song(tr, s, &o, None);
                    }
                }
            }
            self.out_song = Some(o);
            return String::new();
        }
        self.end_session(true);
        self.in_song = None;
        match c {
            Cmd::Leave | Cmd::ShareSong { .. } => String::new(),
            Cmd::Host { name, color, shared, port, internet } => {
                let mut note = String::new();
                let sock = match Transport::open(Some(port), internet) {
                    Ok(s) => s,
                    Err(e) if internet => match Transport::open(Some(port), false) {
                        Ok(s) => {
                            crate::log!("Play together: {e}");
                            note = "Internet rooms aren't available right now, so only people on this network can join.".into();
                            s
                        }
                        Err(e) => return e,
                    },
                    Err(e) => return e,
                };
                let s = Session {
                    host: true,
                    shared,
                    me: 0,
                    my_name: name,
                    my_color: color,
                    host_addr: None,
                    peers: Vec::new(),
                    epoch: Instant::now(),
                    seq: 0,
                    hist: VecDeque::new(),
                    held: 0,
                    sustain: false,
                    joined: true,
                    started: Instant::now(),
                    join_timeout: JOIN_TIMEOUT,
                };
                if let Some(id) = sock.iroh_id() {
                    crate::log!("Play together: internet room {}", invite_link(&id));
                }
                self.begin(sock, s);
                crate::log!("Play together: hosting on port {port}");
                note
            }
            Cmd::Join { addr, name, color } => {
                let (sock, host_addr, join_timeout) = if let Some(id) = parse_invite(&addr) {
                    match Transport::open(None, true) {
                        Ok(s) => (s, Link::Iroh(id), JOIN_TIMEOUT_INTERNET),
                        Err(e) => return e,
                    }
                } else {
                    let target = if addr.contains(':') { addr.clone() } else { format!("{addr}:{PORT}") };
                    let host_addr = match target.to_socket_addrs().ok().and_then(|mut a| a.find(|a| a.is_ipv4())) {
                        Some(a) => a,
                        None => return format!("Couldn't find \"{addr}\". Paste the invite link, or the address the host sees in their Together page."),
                    };
                    match Transport::open(Some(0), false) {
                        Ok(s) => (s, Link::Udp(host_addr), JOIN_TIMEOUT),
                        Err(e) => return format!("Could not open a network port: {e}"),
                    }
                };
                let s = Session {
                    host: false,
                    shared: false,
                    me: 0,
                    my_name: name,
                    my_color: color,
                    host_addr: Some(host_addr),
                    peers: Vec::new(),
                    epoch: Instant::now(),
                    seq: 0,
                    hist: VecDeque::new(),
                    held: 0,
                    sustain: false,
                    joined: false,
                    started: Instant::now(),
                    join_timeout,
                };
                self.begin(sock, s);
                crate::log!("Play together: joining {host_addr}");
                String::new()
            }
        }
    }

    fn begin(&mut self, sock: Transport, s: Session) {
        let joined = s.joined;
        if let Ok(mut g) = self.shared.lock() {
            g.sock = Some(Arc::new(sock));
            g.session = Some(s);
        }
        ACTIVE.store(joined, Ordering::Relaxed);
        self.update_colors();
    }

    /// Leave the room: tell the others, release everyone's notes.
    fn end_session(&mut self, say_bye: bool) {
        ACTIVE.store(false, Ordering::Relaxed);
        let Ok(mut g) = self.shared.lock() else { return };
        if let (Some(sock), Some(s)) = (g.sock.as_ref(), g.session.as_ref()) {
            if say_bye {
                let mut pkt = header(T_BYE);
                pkt.push(s.me);
                for a in s.targets() {
                    sock.send(&pkt, &a);
                }
            }
        }
        if let Some(s) = g.session.take() {
            for p in &s.peers {
                self.release(p);
            }
        }
        g.sock = None;
        drop(g);
        for c in &COLORS {
            c.store(0, Ordering::Relaxed);
        }
    }

    /// Sound off and screen off for every key a player was holding.
    fn release(&self, p: &Peer) {
        let ch = FIRST_CH + p.slot;
        let mut out = Vec::new();
        for k in 0..128u8 {
            if p.held >> k & 1 == 1 {
                out.push([0x80 | ch, k, 0]);
            }
        }
        if p.sustain {
            out.push([0xB0 | ch, 64, 0]);
        }
        for b in out {
            self.deliver(b);
        }
    }

    fn deliver(&self, b: [u8; 3]) {
        self.audio.midi(b);
        let _ = self.inject.send(RawMidi { t: Instant::now(), bytes: b, len: 3, remote: true });
    }

    fn update_colors(&self) {
        for c in &COLORS {
            c.store(0, Ordering::Relaxed);
        }
        let Ok(g) = self.shared.lock() else { return };
        let Some(s) = g.session.as_ref() else { return };
        for p in &s.peers {
            let [r, gg, b] = p.color;
            COLORS[(FIRST_CH + p.slot) as usize].store(0x0100_0000 | (r as u32) << 16 | (gg as u32) << 8 | b as u32, Ordering::Relaxed);
        }
        // Jam: each player's piano sits in its own place left to right; Shared: one piano
        let n = s.peers.len() + 1;
        let mut order: Vec<u8> = s.peers.iter().map(|p| p.slot).chain(std::iter::once(s.me)).collect();
        order.sort();
        for p in &s.peers {
            let ch = FIRST_CH + p.slot;
            let pan = if s.shared || n < 2 {
                64
            } else {
                let i = order.iter().position(|&x| x == p.slot).unwrap_or(0) as f32;
                (24.0 + i / (n - 1) as f32 * 80.0).round() as u8
            };
            self.audio.midi([0xC0 | ch, 0, 0]);
            self.audio.midi([0xB0 | ch, 10, pan]);
        }
    }

    fn packet(&mut self, sock: &Transport, d: &[u8], from: Link, tags: &mut Vec<(u8, u8, Instant)>, status: &mut String) {
        if d.len() < 4 || d[..3] != MAGIC {
            return;
        }
        let now = Instant::now();
        let t = d[3];
        let d = &d[4..];
        let mut g = match self.shared.lock() {
            Ok(g) => g,
            Err(_) => return,
        };
        let Some(s) = g.session.as_mut() else { return };
        match t {
            T_HELLO if s.host => {
                let Some((name, color)) = parse_hello(d) else { return };
                let slot = match s.peers.iter().find(|p| p.addr == Some(from)) {
                    Some(p) => p.slot,
                    None => {
                        if s.peers.len() + 1 >= MAX_PLAYERS {
                            sock.send(&header(T_FULL), &from);
                            return;
                        }
                        let slot = (1..MAX_PLAYERS as u8).find(|i| !s.peers.iter().any(|p| p.slot == *i)).unwrap_or(1);
                        crate::log!("Play together: {name} joined from {from}");
                        s.peers.push(Peer::new(slot, name.clone(), color, false, Some(from)));
                        if let Some(o) = &self.out_song {
                            send_song(sock, s, o, Some(from));
                        }
                        slot
                    }
                };
                if let Some(p) = s.peers.iter_mut().find(|p| p.slot == slot) {
                    p.last_heard = Some(now);
                    p.last_direct = Some(now);
                    p.name = name;
                    p.color = color;
                }
                let s = &*s;
                send_rosters(sock, s);
                drop(g);
                self.update_colors();
            }
            T_ROSTER if !s.host && Some(from) == s.host_addr => {
                let Some((me, shared, list)) = parse_roster(d) else { return };
                let first = !s.joined;
                s.joined = true;
                s.me = me;
                s.shared = shared;
                let mut gone = Vec::new();
                s.peers.retain(|p| {
                    let keep = list.iter().any(|x| x.0 == p.slot);
                    if !keep {
                        gone.push(p.clone());
                    }
                    keep
                });
                for (slot, name, color, host, addr) in list {
                    if slot == me {
                        continue;
                    }
                    let addr = if host { Some(from) } else { addr };
                    match s.peers.iter_mut().find(|p| p.slot == slot) {
                        Some(p) => {
                            p.name = name;
                            p.color = color;
                            p.host = host;
                            if p.addr.is_none() || host {
                                p.addr = addr;
                            }
                        }
                        None => s.peers.push(Peer::new(slot, name, color, host, addr)),
                    }
                }
                if let Some(h) = s.peers.iter_mut().find(|p| p.host) {
                    h.last_heard = Some(now);
                    h.last_direct = Some(now);
                }
                ACTIVE.store(true, Ordering::Relaxed);
                drop(g);
                if first {
                    crate::log!("Play together: joined as player {}", me + 1);
                    status.clear();
                }
                for p in gone {
                    self.release(&p);
                }
                self.update_colors();
            }
            T_FULL if !s.host => {
                drop(g);
                self.end_session(false);
                *status = format!("That room is full ({MAX_PLAYERS} players).");
            }
            T_NOTE => {
                if d.len() < 4 {
                    return;
                }
                let slot = d[0];
                let newest = u16::from_le_bytes([d[1], d[2]]);
                let n = (d[3] as usize).min(REPEAT);
                if d.len() < 4 + n * 5 || slot == s.me {
                    return;
                }
                let host_addr = s.host_addr;
                let is_host = s.host;
                let Some(p) = s.peers.iter_mut().find(|p| p.slot == slot) else { return };
                heard(p, from, host_addr, is_host, now);
                // oldest first, skipping what was already applied
                let mut out = Vec::new();
                for i in (0..n).rev() {
                    let seq = newest.wrapping_sub(i as u16);
                    if let Some(last) = p.last_seq {
                        if (seq.wrapping_sub(last) as i16) <= 0 {
                            continue;
                        }
                    }
                    let o = 4 + i * 5;
                    let b = [d[o + 2], d[o + 3], d[o + 4]];
                    p.last_seq = Some(seq);
                    out.push(b);
                }
                let ch = FIRST_CH + slot;
                let mut msgs = Vec::new();
                for b in out {
                    let (st, k) = (b[0] & 0xF0, b[1] & 0x7F);
                    match st {
                        0x90 if b[2] > 0 => {
                            p.held |= 1u128 << k;
                            p.last_note = Some(now);
                            tags.push((slot, k, now));
                        }
                        0x80 | 0x90 => p.held &= !(1u128 << k),
                        0xB0 if b[1] == 64 => p.sustain = b[2] >= crate::half::LIFT,
                        0xB0 if b[1] == 120 || b[1] == 123 => p.held = 0,
                        0xB0 => {}
                        _ => continue,
                    }
                    msgs.push([st | ch, k, b[2] & 0x7F]);
                }
                // the host passes it on to anyone who can't hear this player directly
                if is_host {
                    let fwd: Vec<Link> = s.peers.iter().filter(|q| q.slot != slot && q.hears >> slot & 1 == 0).filter_map(|q| q.addr).collect();
                    if !fwd.is_empty() {
                        let mut pkt = header(T_NOTE);
                        pkt.extend_from_slice(d);
                        for a in fwd {
                            sock.send(&pkt, &a);
                        }
                    }
                }
                drop(g);
                for b in msgs {
                    self.deliver(b);
                }
            }
            T_HELD => {
                if d.len() < 20 {
                    return;
                }
                let slot = d[0];
                if slot == s.me {
                    return;
                }
                let seq = u16::from_le_bytes([d[1], d[2]]);
                let mut bits = [0u8; 16];
                bits.copy_from_slice(&d[3..19]);
                let map = u128::from_le_bytes(bits);
                let sus = d[19] != 0;
                let host_addr = s.host_addr;
                let is_host = s.host;
                if is_host {
                    let fwd: Vec<Link> = s.peers.iter().filter(|q| q.slot != slot && q.hears >> slot & 1 == 0).filter_map(|q| q.addr).collect();
                    let mut pkt = header(T_HELD);
                    pkt.extend_from_slice(d);
                    for a in fwd {
                        sock.send(&pkt, &a);
                    }
                }
                let Some(p) = s.peers.iter_mut().find(|p| p.slot == slot) else { return };
                heard(p, from, host_addr, is_host, now);
                // an older map than the notes already applied would wrongly release keys
                let behind = p.last_seq.is_some_and(|last| (seq.wrapping_sub(last) as i16) < 0);
                if behind {
                    return;
                }
                p.last_seq = Some(seq);
                let ch = FIRST_CH + slot;
                let stuck = p.held & !map;
                let mut msgs = Vec::new();
                for k in 0..128u8 {
                    if stuck >> k & 1 == 1 {
                        msgs.push([0x80 | ch, k, 0]);
                    }
                }
                p.held &= map;
                if p.sustain && !sus {
                    msgs.push([0xB0 | ch, 64, 0]);
                }
                p.sustain = sus;
                drop(g);
                for b in msgs {
                    self.deliver(b);
                }
            }
            T_PING => {
                if d.len() < 10 {
                    return;
                }
                let slot = d[0];
                let host_addr = s.host_addr;
                let is_host = s.host;
                if let Some(p) = s.peers.iter_mut().find(|p| p.slot == slot) {
                    heard(p, from, host_addr, is_host, now);
                    p.hears = d[1];
                    p.hand = d.get(10).copied().unwrap_or(0) & 3;
                }
                let mut pkt = header(T_PONG);
                pkt.push(s.me);
                pkt.extend_from_slice(&d[2..10]);
                sock.send(&pkt, &from);
            }
            T_PONG => {
                if d.len() < 9 {
                    return;
                }
                let slot = d[0];
                let mut tb = [0u8; 8];
                tb.copy_from_slice(&d[1..9]);
                let sent = u64::from_le_bytes(tb);
                let rtt = (s.epoch.elapsed().as_micros() as u64).saturating_sub(sent) as f32 / 1000.0;
                let host_addr = s.host_addr;
                let is_host = s.host;
                if let Some(p) = s.peers.iter_mut().find(|p| p.slot == slot) {
                    heard(p, from, host_addr, is_host, now);
                    if rtt < 5000.0 {
                        p.rtt = Some(p.rtt.map_or(rtt, |r| r * 0.8 + rtt * 0.2));
                    }
                }
            }
            T_SONG_NACK if s.host => {
                let Some(o) = &self.out_song else { return };
                if d.len() < 4 || u32::from_le_bytes([d[0], d[1], d[2], d[3]]) != o.id {
                    return;
                }
                for w in d[4..].chunks_exact(2).take(64) {
                    if let Some(p) = o.chunk(u16::from_le_bytes([w[0], w[1]]) as usize) {
                        sock.send(&p, &from);
                    }
                }
            }
            T_SONG_META if !s.host && Some(from) == s.host_addr => {
                if d.len() < 9 {
                    return;
                }
                let id = u32::from_le_bytes([d[0], d[1], d[2], d[3]]);
                let size = u32::from_le_bytes([d[4], d[5], d[6], d[7]]) as usize;
                let nl = d[8] as usize;
                let Some(name) = d.get(9..9 + nl) else { return };
                if size == 0 || size > MAX_SONG || self.in_song.as_ref().is_some_and(|i| i.id == id) {
                    return;
                }
                // keep only the file name: it is saved under the app's folder
                let name = String::from_utf8_lossy(name).replace(['/', '\\', ':'], "_");
                self.in_song = Some(InSong { id, name, size, parts: vec![None; size.div_ceil(CHUNK)], done: None, nack_at: now });
            }
            T_SONG_CHUNK if !s.host && Some(from) == s.host_addr => {
                if d.len() < 6 {
                    return;
                }
                let id = u32::from_le_bytes([d[0], d[1], d[2], d[3]]);
                let i = u16::from_le_bytes([d[4], d[5]]) as usize;
                let Some(inc) = self.in_song.as_mut().filter(|x| x.id == id && x.done.is_none()) else { return };
                if i < inc.parts.len() {
                    inc.parts[i] = Some(d[6..].to_vec());
                }
                if inc.parts.iter().all(|p| p.is_some()) {
                    let data: Vec<u8> = inc.parts.iter().flatten().flatten().copied().collect();
                    if data.len() == inc.size {
                        crate::log!("Play together: received {} ({} bytes)", inc.name, data.len());
                        inc.done = Some(Arc::new(data));
                    } else {
                        inc.parts.iter_mut().for_each(|p| *p = None);
                    }
                }
            }
            T_SONG_STATE if !s.host && Some(from) == s.host_addr => {
                if d.len() < 18 {
                    return;
                }
                let id = u32::from_le_bytes([d[0], d[1], d[2], d[3]]);
                let mut pb = [0u8; 8];
                pb.copy_from_slice(&d[5..13]);
                let st = SongState { playing: d[4] != 0, pos: f64::from_le_bytes(pb), speed: f32::from_le_bytes([d[13], d[14], d[15], d[16]]), transpose: d[17] as i8 };
                let owd = s.peers.iter().find(|p| p.host).and_then(|p| p.rtt).unwrap_or(0.0) / 2000.0;
                drop(g);
                if let Ok(mut v) = self.view.lock() {
                    v.song_state = Some((id, st, now, owd));
                }
            }
            T_BYE => {
                let Some(&slot) = d.first() else { return };
                let Some(i) = s.peers.iter().position(|p| p.slot == slot) else { return };
                let p = s.peers.remove(i);
                let host_left = p.host;
                let was_host = s.host;
                if was_host {
                    send_rosters(sock, s);
                }
                drop(g);
                self.release(&p);
                if host_left {
                    self.end_session(false);
                    *status = format!("{} ended the room.", p.name);
                } else {
                    self.update_colors();
                }
            }
            _ => {}
        }
    }

    fn timers(&mut self, sock: &Transport, tm: &mut Timers, status: &mut String) {
        let now = Instant::now();
        let mut g = match self.shared.lock() {
            Ok(g) => g,
            Err(_) => return,
        };
        let Some(s) = g.session.as_mut() else { return };
        if !s.joined {
            if now.duration_since(s.started) > s.join_timeout {
                let internet = matches!(s.host_addr, Some(Link::Iroh(_)));
                drop(g);
                self.end_session(false);
                *status = if internet {
                    "No answer from the host. Check that their room is still open and that the link was copied whole.".into()
                } else {
                    "No answer from the host. Check the address, that the host's Keyfall is hosting, and that Windows Firewall allows Keyfall on their computer.".into()
                };
                return;
            }
            if now.duration_since(tm.hello) >= HELLO_EVERY {
                tm.hello = now;
                let mut pkt = header(T_HELLO);
                pkt.extend_from_slice(&s.my_color);
                let name = s.my_name.as_bytes();
                pkt.push(name.len().min(60) as u8);
                pkt.extend_from_slice(&name[..name.len().min(60)]);
                if let Some(h) = s.host_addr {
                    sock.send(&pkt, &h);
                }
            }
            return;
        }
        // players who went quiet
        let mut gone = Vec::new();
        let i_host = s.host;
        s.peers.retain(|p| {
            // the host decides who is in the room; players only watch the host
            if !i_host && !p.host {
                return true;
            }
            let alive = p.last_heard.map_or(true, |t| now.duration_since(t) < PEER_TIMEOUT);
            if !alive {
                gone.push(p.clone());
            }
            alive
        });
        let host_lost = !s.host && gone.iter().any(|p| p.host);
        if s.host && !gone.is_empty() {
            send_rosters(sock, s);
        }
        if now.duration_since(tm.held) >= HELD_EVERY {
            tm.held = now;
            let pkt = s.held_packet();
            for a in s.targets() {
                sock.send(&pkt, &a);
            }
        }
        if now.duration_since(tm.ping) >= PING_EVERY {
            tm.ping = now;
            let mut hears = 0u8;
            for p in &s.peers {
                if p.last_direct.is_some_and(|t| now.duration_since(t) < DIRECT_FOR) {
                    hears |= 1 << p.slot;
                }
            }
            let mut pkt = header(T_PING);
            pkt.push(s.me);
            pkt.push(hears);
            pkt.extend_from_slice(&(s.epoch.elapsed().as_micros() as u64).to_le_bytes());
            pkt.push(MY_HAND.load(Ordering::Relaxed));
            for a in s.targets() {
                sock.send(&pkt, &a);
            }
        }
        if s.host {
            let st = self.host_song.lock().ok().and_then(|g| *g);
            if let Some(o) = self.out_song.as_mut() {
                if now.duration_since(o.meta_at) >= SONG_META_EVERY {
                    o.meta_at = now;
                    let m = o.meta();
                    for a in s.targets() {
                        sock.send(&m, &a);
                    }
                }
                if let Some(st) = st {
                    // on any change at once, else a few times a second
                    let due = match o.sent {
                        None => true,
                        Some((last, at)) => {
                            let el = now.duration_since(at).as_secs_f64();
                            let expect = if last.playing { last.pos + el * last.speed as f64 } else { last.pos };
                            last.playing != st.playing || last.speed != st.speed || last.transpose != st.transpose || (st.pos - expect).abs() > 0.15 || now.duration_since(at) >= SONG_STATE_EVERY
                        }
                    };
                    if due {
                        o.sent = Some((st, now));
                        let p = state_packet(o.id, &st);
                        for a in s.targets() {
                            sock.send(&p, &a);
                        }
                    }
                }
            }
        } else if let (Some(inc), Some(h)) = (self.in_song.as_mut(), s.host_addr) {
            if inc.done.is_none() && now.duration_since(inc.nack_at) >= NACK_EVERY {
                inc.nack_at = now;
                let mut p = header(T_SONG_NACK);
                p.extend_from_slice(&inc.id.to_le_bytes());
                for (i, _) in inc.parts.iter().enumerate().filter(|(_, x)| x.is_none()).take(64) {
                    p.extend_from_slice(&(i as u16).to_le_bytes());
                }
                sock.send(&p, &h);
            }
        }
        if s.host && now.duration_since(tm.roster) >= ROSTER_EVERY {
            tm.roster = now;
            send_rosters(sock, s);
        }
        drop(g);
        for p in &gone {
            crate::log!("Play together: lost {}", p.name);
            self.release(p);
        }
        if host_lost {
            self.end_session(false);
            *status = "Lost the connection to the host.".into();
        } else if !gone.is_empty() {
            self.update_colors();
        }
    }

    fn publish(&self, tags: &[(u8, u8, Instant)], status: &str) {
        let now = Instant::now();
        let keep_state = self.view.lock().ok().and_then(|v| v.song_state);
        let mut v = View { status: status.to_string(), tags: tags.to_vec(), song_state: keep_state, ..Default::default() };
        if let Some(inc) = &self.in_song {
            match &inc.done {
                Some(data) => v.song = Some(SharedSong { id: inc.id, name: inc.name.clone(), data: data.clone() }),
                None => v.song_progress = Some((inc.name.clone(), inc.parts.iter().filter(|p| p.is_some()).count() as f32 / inc.parts.len().max(1) as f32)),
            }
        }
        if let Ok(g) = self.shared.lock() {
            if let (Some(s), Some(tr)) = (g.session.as_ref(), g.sock.as_ref()) {
                v.role = if !s.joined {
                    Role::Connecting
                } else if s.host {
                    Role::Hosting
                } else {
                    Role::Joined
                };
                v.shared = s.shared;
                v.players.push(PlayerView { slot: s.me, name: s.my_name.clone(), color: s.my_color, me: true, host: s.host, ping_ms: None, direct: true, relayed: false, last_note: None, hand: MY_HAND.load(Ordering::Relaxed) });
                for p in &s.peers {
                    v.players.push(PlayerView {
                        slot: p.slot,
                        name: p.name.clone(),
                        color: p.color,
                        me: false,
                        host: p.host,
                        ping_ms: p.rtt,
                        direct: p.last_direct.is_some_and(|t| now.duration_since(t) < DIRECT_FOR),
                        relayed: p.addr.is_some_and(|a| tr.relayed(&a) == Some(true)),
                        last_note: p.last_note,
                        hand: p.hand,
                    });
                }
                v.players.sort_by_key(|p| p.slot);
                if s.host {
                    v.invite = local_addresses();
                    v.link = tr.iroh_id().map(|id| invite_link(&id));
                }
            }
        }
        if v.role != Role::Joined && v.role != Role::Connecting {
            v.song_state = None;
        }
        if let Ok(mut out) = self.view.lock() {
            *out = v;
        }
    }
}

/// Note that a packet came from this player, and whether it came straight from them.
fn heard(p: &mut Peer, from: Link, host_addr: Option<Link>, i_am_host: bool, now: Instant) {
    p.last_heard = Some(now);
    let forwarded = !i_am_host && !p.host && Some(from) == host_addr;
    if !forwarded {
        p.last_direct = Some(now);
        // their packets reach us from here: answer to the same place (NAT, or a LAN address)
        p.addr = Some(from);
    }
}

/// Send the whole song file: to one player who just joined, or to everyone.
fn send_song(tr: &Transport, s: &Session, o: &OutSong, only: Option<Link>) {
    let to: Vec<Link> = match only {
        Some(a) => vec![a],
        None => s.targets(),
    };
    let m = o.meta();
    for a in &to {
        tr.send(&m, a);
    }
    for i in 0..o.chunks() {
        if let Some(p) = o.chunk(i) {
            for a in &to {
                tr.send(&p, a);
            }
        }
    }
}

/// The host tells each player who is in the room and where to reach them.
fn send_rosters(sock: &Transport, s: &Session) {
    for to in &s.peers {
        let Some(addr) = to.addr else { continue };
        let mut pkt = header(T_ROSTER);
        pkt.push(to.slot);
        pkt.push(s.shared as u8);
        pkt.push(s.peers.len() as u8 + 1);
        let me = Peer::new(s.me, s.my_name.clone(), s.my_color, true, None);
        for p in std::iter::once(&me).chain(s.peers.iter()) {
            pkt.push(p.slot);
            pkt.extend_from_slice(&p.color);
            pkt.push(p.host as u8);
            let name = p.name.as_bytes();
            let nl = name.len().min(60);
            pkt.push(nl as u8);
            pkt.extend_from_slice(&name[..nl]);
            // only links this player can use (a LAN joiner can't dial an iroh key)
            let a = p.addr.filter(|a| to.addr.is_some_and(|t| std::mem::discriminant(&t) == std::mem::discriminant(a))).map(|a| a.to_string()).unwrap_or_default();
            pkt.push(a.len() as u8);
            pkt.extend_from_slice(a.as_bytes());
        }
        sock.send(&pkt, &addr);
    }
}

fn parse_hello(d: &[u8]) -> Option<(String, [u8; 3])> {
    let color = [*d.first()?, *d.get(1)?, *d.get(2)?];
    let nl = *d.get(3)? as usize;
    let name = String::from_utf8_lossy(d.get(4..4 + nl)?).to_string();
    Some((clean_name(&name), color))
}

type RosterEntry = (u8, String, [u8; 3], bool, Option<Link>);

fn parse_roster(d: &[u8]) -> Option<(u8, bool, Vec<RosterEntry>)> {
    let me = *d.first()?;
    let shared = *d.get(1)? != 0;
    let n = *d.get(2)? as usize;
    let mut i = 3;
    let mut out = Vec::new();
    for _ in 0..n.min(MAX_PLAYERS) {
        let slot = *d.get(i)?;
        let color = [*d.get(i + 1)?, *d.get(i + 2)?, *d.get(i + 3)?];
        let host = *d.get(i + 4)? != 0;
        let nl = *d.get(i + 5)? as usize;
        let name = clean_name(&String::from_utf8_lossy(d.get(i + 6..i + 6 + nl)?));
        i += 6 + nl;
        let al = *d.get(i)? as usize;
        let addr = std::str::from_utf8(d.get(i + 1..i + 1 + al)?).ok().and_then(|a| a.parse::<Link>().ok());
        i += 1 + al;
        if (slot as usize) < MAX_PLAYERS {
            out.push((slot, name, color, host, addr));
        }
    }
    Some((me, shared, out))
}

/// This computer's addresses on the local network, for the host to share.
pub fn local_addresses() -> Vec<String> {
    let mut out = Vec::new();
    // routes, never sends: finds the address used to reach the internet
    if let Ok(s) = UdpSocket::bind("0.0.0.0:0") {
        if s.connect("8.8.8.8:80").is_ok() {
            if let Ok(a) = s.local_addr() {
                if !a.ip().is_unspecified() {
                    out.push(format!("{}:{PORT}", a.ip()));
                }
            }
        }
    }
    out
}

/// "#ff8a3d" -> [255, 138, 61]
pub fn parse_color(s: &str) -> [u8; 3] {
    let h = s.trim().trim_start_matches('#');
    let v = u32::from_str_radix(h, 16).unwrap_or(0xff8a3d);
    [(v >> 16) as u8, (v >> 8) as u8, v as u8]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pair() -> (Net, Receiver<RawMidi>, Receiver<crate::audio::AudioCmd>) {
        let (atx, arx) = crate::audio::test_sender();
        let (itx, irx) = channel();
        (Net::start(atx, itx), irx, arx)
    }

    #[test]
    fn roster_roundtrip() {
        let mut s = Session {
            host: true,
            shared: true,
            me: 0,
            my_name: "Sam".into(),
            my_color: [1, 2, 3],
            host_addr: None,
            peers: vec![Peer::new(2, "Ana".into(), [9, 8, 7], false, None)],
            epoch: Instant::now(),
            seq: 0,
            hist: VecDeque::new(),
            held: 0,
            sustain: false,
            joined: true,
            started: Instant::now(),
            join_timeout: JOIN_TIMEOUT,
        };
        let sock = Transport::open(Some(0), false).unwrap();
        let rx = UdpSocket::bind("127.0.0.1:0").unwrap();
        s.peers[0].addr = Some(Link::Udp(rx.local_addr().unwrap()));
        send_rosters(&sock, &s);
        let mut buf = [0u8; 1500];
        rx.set_read_timeout(Some(Duration::from_secs(1))).unwrap();
        let (n, _) = rx.recv_from(&mut buf).unwrap();
        assert_eq!(buf[3], T_ROSTER);
        let (me, shared, list) = parse_roster(&buf[4..n]).unwrap();
        assert_eq!(me, 2);
        assert!(shared);
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].1, "Sam");
        assert!(list[0].3);
        assert_eq!(list[1].1, "Ana");
        assert_eq!(list[1].2, [9, 8, 7]);
    }

    #[test]
    fn note_packet_repeats_last_notes() {
        let mut s = Session {
            host: true,
            shared: false,
            me: 1,
            my_name: "x".into(),
            my_color: [0; 3],
            host_addr: None,
            peers: vec![],
            epoch: Instant::now(),
            seq: 0,
            hist: VecDeque::new(),
            held: 0,
            sustain: false,
            joined: true,
            started: Instant::now(),
            join_timeout: JOIN_TIMEOUT,
        };
        for k in 60..66u8 {
            s.seq += 1;
            s.hist.push_front((s.seq, 0, [0x90, k, 100]));
            s.hist.truncate(REPEAT);
        }
        let p = s.note_packet();
        assert_eq!(p[4], 1);
        assert_eq!(u16::from_le_bytes([p[5], p[6]]), 6);
        assert_eq!(p[7] as usize, REPEAT);
        // newest first
        assert_eq!(p[8 + 3], 65);
        assert_eq!(p[8 + 5 * 3 + 3], 62);
    }

    /// Two Keyfalls on this computer: one hosts, one joins, notes go both ways on the right
    /// channels, a lost key-up is fixed by the held-keys map, and leaving releases everything.
    fn pkt(t: u8, body: &[u8]) -> Vec<u8> {
        let mut v = header(t);
        v.extend_from_slice(body);
        v
    }

    fn drain(rx: &Receiver<RawMidi>, ms: u64) -> Vec<[u8; 3]> {
        let mut v = Vec::new();
        let t = Instant::now();
        while t.elapsed() < Duration::from_millis(ms) {
            if let Ok(e) = rx.recv_timeout(Duration::from_millis(20)) {
                v.push(e.bytes);
            }
        }
        v
    }

    /// A raw socket plays a guest: lost packets are filled in by the repeats, a lost key-up is
    /// released by the held-keys map, and an out-of-date map never releases a held key.
    #[test]
    fn repeats_and_held_map_fix_losses() {
        let port = 47911;
        let (host, host_in, _ha) = pair();
        host.host_on("Host", [255, 0, 0], false, port, false);
        std::thread::sleep(Duration::from_millis(300));
        let g = UdpSocket::bind("127.0.0.1:0").unwrap();
        g.set_read_timeout(Some(Duration::from_millis(500))).unwrap();
        let to = format!("127.0.0.1:{port}");
        g.send_to(&pkt(T_HELLO, &[1, 2, 3, 3, b'A', b'n', b'a']), &to).unwrap();
        let mut buf = [0u8; 1500];
        let (n, _) = g.recv_from(&mut buf).unwrap();
        assert_eq!(buf[3], T_ROSTER);
        let (me, _, _) = parse_roster(&buf[4..n]).unwrap();
        assert_eq!(me, 1);
        let ch = FIRST_CH + me;
        // seq 1: C on. (packet with seq 2, E on, is lost.) seq 3 repeats 2 and 1.
        let note = |newest: u16, notes: &[[u8; 3]]| {
            let mut b = vec![me];
            b.extend_from_slice(&newest.to_le_bytes());
            b.push(notes.len() as u8);
            for m in notes {
                b.extend_from_slice(&[0, 0]);
                b.extend_from_slice(m);
            }
            pkt(T_NOTE, &b)
        };
        g.send_to(&note(1, &[[0x90, 60, 90]]), &to).unwrap();
        g.send_to(&note(3, &[[0x90, 67, 90], [0x90, 64, 90], [0x90, 60, 90]]), &to).unwrap();
        let got = drain(&host_in, 300);
        let ons: Vec<u8> = got.iter().filter(|m| m[0] == 0x90 | ch).map(|m| m[1]).collect();
        assert_eq!(ons, vec![60, 64, 67], "{got:?}");
        // an old map (seq 1, before E and G) must not release anything
        let held = |seq: u16, keys: &[u8]| {
            let mut map = 0u128;
            for k in keys {
                map |= 1 << k;
            }
            let mut b = vec![me];
            b.extend_from_slice(&seq.to_le_bytes());
            b.extend_from_slice(&map.to_le_bytes());
            b.push(0);
            pkt(T_HELD, &b)
        };
        g.send_to(&held(1, &[60]), &to).unwrap();
        assert!(drain(&host_in, 200).is_empty());
        // key-ups for C and E (seq 4, 5) are lost; the map at seq 5 says only G is held
        g.send_to(&held(5, &[67]), &to).unwrap();
        let mut offs: Vec<u8> = drain(&host_in, 300).iter().filter(|m| m[0] == 0x80 | ch).map(|m| m[1]).collect();
        offs.sort();
        assert_eq!(offs, vec![60, 64]);
        // leaving releases G
        g.send_to(&pkt(T_BYE, &[me]), &to).unwrap();
        let offs: Vec<u8> = drain(&host_in, 300).iter().filter(|m| m[0] == 0x80 | ch).map(|m| m[1]).collect();
        assert_eq!(offs, vec![67]);
        assert_eq!(host.snapshot().players.len(), 1);
        host.leave();
    }

    /// The host shares a song file several packets long; the player gets it whole, then
    /// follows the host's play position.
    #[test]
    fn shared_song_arrives_and_follows() {
        let port = 47913;
        let (host, _hi, _ha) = pair();
        host.host_on("Host", [255, 0, 0], false, port, false);
        std::thread::sleep(Duration::from_millis(200));
        let (guest, _gi, _ga) = pair();
        guest.join(&format!("127.0.0.1:{port}"), "Guest", [0, 0, 255]);
        let t = Instant::now();
        while guest.snapshot().role != Role::Joined {
            assert!(t.elapsed() < Duration::from_secs(5));
            std::thread::sleep(Duration::from_millis(20));
        }
        let data: Vec<u8> = (0..5500u32).map(|i| (i * 7 % 251) as u8).collect();
        host.share_song("duet.mid", data.clone());
        host.set_song_state(Some(SongState { playing: true, pos: 12.5, speed: 0.75, transpose: -2 }));
        let t = Instant::now();
        loop {
            let v = guest.snapshot();
            if let (Some(song), Some((_, st))) = (&v.song, v.song_now()) {
                assert_eq!(song.name, "duet.mid");
                assert_eq!(*song.data, data);
                assert!(st.playing);
                assert_eq!(st.speed, 0.75);
                assert_eq!(st.transpose, -2);
                assert!(st.pos >= 12.5 && st.pos < 14.0, "{}", st.pos);
                break;
            }
            assert!(t.elapsed() < Duration::from_secs(5), "song never arrived: {:?}", v.song_progress);
            std::thread::sleep(Duration::from_millis(20));
        }
        // pausing reaches the player at once
        host.set_song_state(Some(SongState { playing: false, pos: 13.0, speed: 0.75, transpose: -2 }));
        std::thread::sleep(Duration::from_millis(150));
        let (_, st) = guest.snapshot().song_now().unwrap();
        assert!(!st.playing);
        assert_eq!(st.pos, 13.0);
        guest.leave();
        host.leave();
    }

    #[test]
    fn host_and_join_over_loopback() {
        // the real port may be taken on a dev machine; skip quietly then
        if UdpSocket::bind(("0.0.0.0", PORT)).is_err() {
            return;
        }
        let (host, host_in, _ha) = pair();
        host.host_on("Host", [255, 0, 0], false, PORT, false);
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(host.snapshot().role, Role::Hosting);

        let (guest, guest_in, _ga) = pair();
        guest.join("127.0.0.1", "Guest", [0, 0, 255]);
        let t = Instant::now();
        while guest.snapshot().role != Role::Joined {
            assert!(t.elapsed() < Duration::from_secs(5), "guest never joined: {:?}", guest.snapshot().status);
            std::thread::sleep(Duration::from_millis(50));
        }
        std::thread::sleep(Duration::from_millis(300));
        let hv = host.snapshot();
        assert_eq!(hv.players.len(), 2);
        assert!(hv.players.iter().any(|p| p.name == "Guest" && p.color == [0, 0, 255]));
        // the host plays middle C (straight into its own sender: the app-wide tap belongs to
        // whichever test started first)
        let _ = host.tap.send([0x90, 60, 100]);
        let got = |rx: &Receiver<RawMidi>| -> Vec<[u8; 3]> {
            let mut v = Vec::new();
            let t = Instant::now();
            while t.elapsed() < Duration::from_millis(600) {
                if let Ok(e) = rx.recv_timeout(Duration::from_millis(50)) {
                    assert!(e.remote);
                    v.push(e.bytes);
                }
            }
            v
        };
        let b = got(&guest_in);
        assert!(b.iter().any(|m| m[0] == 0x90 | FIRST_CH && m[1] == 60), "guest {b:?}");
        assert!(got(&host_in).is_empty());
        // the guest plays E; the host hears it on the guest's channel
        let _ = guest.tap.send([0x90, 64, 80]);
        let a = got(&host_in);
        assert!(a.iter().any(|m| m[0] == 0x90 | (FIRST_CH + 1) && m[1] == 64), "host {a:?}");
        // the held-keys maps say both keys are still held: no stray key-ups
        let quiet: Vec<_> = got(&host_in).into_iter().chain(got(&guest_in)).collect();
        assert!(quiet.iter().all(|m| m[0] & 0xF0 != 0x80), "{quiet:?}");
        guest.leave();
        std::thread::sleep(Duration::from_millis(400));
        assert_eq!(host.snapshot().players.len(), 1);
        // the guest's held note was released on the host when they left
        let after = got(&host_in);
        assert!(after.iter().any(|m| m[0] == 0x80 | (FIRST_CH + 1) && m[1] == 64), "{after:?}");
        host.leave();
    }
}
