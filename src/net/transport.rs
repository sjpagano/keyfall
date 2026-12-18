//! Where room packets travel: plain UDP on the local network, and iroh over the internet.
//!
//! Both feed one queue of incoming packets, so the room logic doesn't care which one a player
//! is on. Sending never waits: UDP is a single system call, and iroh's `send_datagram` only
//! queues the packet for its own I/O thread.

use iroh::endpoint::{presets, Connection};
use iroh::{Endpoint, EndpointId};
use std::collections::{HashMap, HashSet};
use std::fmt;
use std::net::{SocketAddr, UdpSocket};
use std::str::FromStr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub const ALPN: &[u8] = b"keyfall/together/1";

/// How to reach a player.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Link {
    /// an address on the local network (or a forwarded port)
    Udp(SocketAddr),
    /// an iroh endpoint, found and reached from anywhere by its key
    Iroh(EndpointId),
}

impl fmt::Display for Link {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Link::Udp(a) => write!(f, "u{a}"),
            Link::Iroh(id) => write!(f, "i{id}"),
        }
    }
}

impl FromStr for Link {
    type Err = ();
    fn from_str(s: &str) -> Result<Self, ()> {
        match s.split_at_checked(1) {
            Some(("u", a)) => a.parse().map(Link::Udp).map_err(|_| ()),
            Some(("i", id)) => id.parse().map(Link::Iroh).map_err(|_| ()),
            _ => Err(()),
        }
    }
}

type Incoming = (Vec<u8>, Link);

pub struct Transport {
    udp: Option<Arc<UdpSocket>>,
    iroh: Option<IrohLink>,
    rx: Mutex<Receiver<Incoming>>,
    stop: Arc<AtomicBool>,
}

impl Transport {
    /// `udp_port`: Some(port) opens UDP on that port (0 = any). `iroh`: also open an iroh endpoint.
    pub fn open(udp_port: Option<u16>, iroh: bool) -> Result<Self, String> {
        let (tx, rx) = channel();
        let stop = Arc::new(AtomicBool::new(false));
        let udp = match udp_port {
            Some(port) => {
                let s = UdpSocket::bind(("0.0.0.0", port)).map_err(|e| format!("Could not open port {port}: {e}. Is another Keyfall already hosting on this computer?"))?;
                let _ = s.set_read_timeout(Some(Duration::from_millis(200)));
                let s = Arc::new(s);
                let (s2, tx, stop) = (s.clone(), tx.clone(), stop.clone());
                std::thread::Builder::new()
                    .name("net-udp".into())
                    .spawn(move || {
                        let mut buf = [0u8; 1500];
                        while !stop.load(Ordering::Relaxed) {
                            match s2.recv_from(&mut buf) {
                                Ok((n, from)) => {
                                    if tx.send((buf[..n].to_vec(), Link::Udp(from))).is_err() {
                                        return;
                                    }
                                }
                                // timeouts, and Windows reporting an unreachable peer
                                Err(_) => {}
                            }
                        }
                    })
                    .map_err(|e| e.to_string())?;
                Some(s)
            }
            None => None,
        };
        let iroh = if iroh { Some(IrohLink::open(tx)?) } else { None };
        Ok(Self { udp, iroh, rx: Mutex::new(rx), stop })
    }

    #[inline]
    pub fn send(&self, pkt: &[u8], to: &Link) {
        match to {
            Link::Udp(a) => {
                if let Some(s) = &self.udp {
                    let _ = s.send_to(pkt, a);
                }
            }
            Link::Iroh(id) => {
                if let Some(i) = &self.iroh {
                    i.send(pkt, *id);
                }
            }
        }
    }

    pub fn recv(&self, timeout: Duration) -> Option<Incoming> {
        let rx = self.rx.lock().ok()?;
        match rx.recv_timeout(timeout) {
            Ok(m) => Some(m),
            Err(RecvTimeoutError::Timeout) | Err(RecvTimeoutError::Disconnected) => None,
        }
    }

    /// This computer's iroh key, which is the room's invite.
    pub fn iroh_id(&self) -> Option<EndpointId> {
        self.iroh.as_ref().map(|i| i.id)
    }

    /// Some(true) when the link to this player goes through a relay server.
    pub fn relayed(&self, to: &Link) -> Option<bool> {
        match to {
            Link::Udp(_) => Some(false),
            Link::Iroh(id) => self.iroh.as_ref()?.relayed(*id),
        }
    }

    /// Test helper: dial another transport by its addresses, without the key lookup service.
    #[cfg(test)]
    fn dial_direct(&self, other: &Transport, first: &[u8]) {
        let (me, them) = (self.iroh.as_ref().unwrap(), other.iroh.as_ref().unwrap());
        me.dial(them.ep.addr(), first.to_vec());
    }
}

impl Drop for Transport {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// iroh runs on its own small tokio runtime; the rest of Keyfall stays plain threads.
struct IrohLink {
    rt: tokio::runtime::Runtime,
    ep: Endpoint,
    id: EndpointId,
    conns: Arc<Mutex<HashMap<EndpointId, Connection>>>,
    dialing: Arc<Mutex<HashSet<EndpointId>>>,
    tx: Sender<Incoming>,
}

impl IrohLink {
    fn open(tx: Sender<Incoming>) -> Result<Self, String> {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .thread_name("net-iroh")
            .enable_all()
            .build()
            .map_err(|e| e.to_string())?;
        let ep = rt
            .block_on(async { Endpoint::builder(presets::N0).alpns(vec![ALPN.to_vec()]).bind().await })
            .map_err(|e| format!("Could not start internet rooms: {e}"))?;
        let id = ep.id();
        let conns: Arc<Mutex<HashMap<EndpointId, Connection>>> = Arc::default();
        {
            let (ep, conns, tx) = (ep.clone(), conns.clone(), tx.clone());
            rt.spawn(async move {
                while let Some(inc) = ep.accept().await {
                    let (conns, tx) = (conns.clone(), tx.clone());
                    tokio::spawn(async move {
                        let Ok(conn) = inc.await else { return };
                        read_loop(conn, conns, tx).await;
                    });
                }
            });
        }
        Ok(Self { rt, ep, id, conns, dialing: Arc::default(), tx })
    }

    fn send(&self, pkt: &[u8], to: EndpointId) {
        let conn = self.conns.lock().ok().and_then(|m| m.get(&to).cloned());
        match conn {
            Some(c) => {
                let _ = c.send_datagram(pkt.to_vec().into());
            }
            None => self.dial(to, pkt.to_vec()),
        }
    }

    /// Connect in the background; the packet that asked for it goes out once connected.
    fn dial(&self, to: impl Into<iroh::EndpointAddr>, first: Vec<u8>) {
        let to: iroh::EndpointAddr = to.into();
        let addr = to.clone();
        let to = to.id;
        if !self.dialing.lock().map(|mut d| d.insert(to)).unwrap_or(false) {
            return;
        }
        let (ep, conns, dialing, tx) = (self.ep.clone(), self.conns.clone(), self.dialing.clone(), self.tx.clone());
        self.rt.spawn(async move {
            let res = tokio::time::timeout(Duration::from_secs(15), ep.connect(addr, ALPN)).await;
            if let Ok(d) = dialing.lock().as_mut() {
                d.remove(&to);
            }
            match res {
                Ok(Ok(conn)) => {
                    let _ = conn.send_datagram(first.into());
                    read_loop(conn, conns, tx).await;
                }
                Ok(Err(e)) => crate::log!("Play together: could not reach {}: {e}", to.fmt_short()),
                Err(_) => crate::log!("Play together: timed out reaching {}", to.fmt_short()),
            }
        });
    }

    fn relayed(&self, to: EndpointId) -> Option<bool> {
        let conn = self.conns.lock().ok()?.get(&to).cloned()?;
        let paths = conn.paths();
        let sel = paths.iter().find(|p| p.is_selected())?;
        Some(sel.is_relay())
    }
}

impl Drop for IrohLink {
    fn drop(&mut self) {
        let ep = self.ep.clone();
        // let goodbyes go out, but never hang the app on a dead network
        self.rt.block_on(async move {
            let _ = tokio::time::timeout(Duration::from_millis(500), ep.close()).await;
        });
    }
}

async fn read_loop(conn: Connection, conns: Arc<Mutex<HashMap<EndpointId, Connection>>>, tx: Sender<Incoming>) {
    let id = conn.remote_id();
    if let Ok(mut m) = conns.lock() {
        m.insert(id, conn.clone());
    }
    while let Ok(d) = conn.read_datagram().await {
        if tx.send((d.to_vec(), Link::Iroh(id))).is_err() {
            break;
        }
    }
    if let Ok(mut m) = conns.lock() {
        // only forget it if it is still this connection (the other side may have redialed)
        if m.get(&id).is_some_and(|c| c.stable_id() == conn.stable_id()) {
            m.remove(&id);
        }
    }
}

/// Pull a room key out of whatever was pasted: a keyfall:// link, a web link or the bare key.
pub fn parse_invite(s: &str) -> Option<EndpointId> {
    let s = s.trim().trim_end_matches('/');
    let key = s.rsplit(['/', '=', ' ']).next()?;
    key.parse().ok()
}

pub fn invite_link(id: &EndpointId) -> String {
    format!("keyfall://join/{id}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_roundtrip() {
        let a: Link = Link::Udp("10.1.2.3:4000".parse().unwrap());
        assert_eq!(a.to_string().parse::<Link>(), Ok(a));
        let key = iroh::SecretKey::from_bytes(&[7u8; 32]).public();
        let b = Link::Iroh(key);
        assert_eq!(b.to_string().parse::<Link>(), Ok(b));
        assert_eq!(parse_invite(&invite_link(&key)), Some(key));
        assert_eq!(parse_invite(&format!("  {key}  ")), Some(key));
        assert_eq!(parse_invite("192.168.1.20"), None);
    }

    /// Two iroh endpoints on this computer: a packet goes out on a new connection, and the
    /// answer comes back over the connection the other side accepted.
    #[test]
    fn iroh_datagrams_both_ways() {
        let a = Transport::open(None, true).unwrap();
        let b = Transport::open(None, true).unwrap();
        a.dial_direct(&b, b"hello");
        let (d, from) = b.recv(Duration::from_secs(10)).expect("b got nothing");
        assert_eq!(d, b"hello");
        assert_eq!(from, Link::Iroh(a.iroh_id().unwrap()));
        b.send(b"back", &from);
        let (d, from) = a.recv(Duration::from_secs(5)).expect("a got nothing");
        assert_eq!(d, b"back");
        assert_eq!(from, Link::Iroh(b.iroh_id().unwrap()));
        assert_eq!(a.relayed(&from), Some(false));
        // the next packets ride the open connection
        let t = std::time::Instant::now();
        a.send(b"again", &from);
        assert_eq!(b.recv(Duration::from_secs(2)).unwrap().0, b"again");
        assert!(t.elapsed() < Duration::from_millis(100), "{:?}", t.elapsed());
    }
}
