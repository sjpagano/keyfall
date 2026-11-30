//! Bluetooth MIDI keyboards on Windows. WinMM (what the rest of the app uses, for its low
//! latency) can't see Bluetooth LE MIDI devices on older Windows builds; the WinRT MIDI API can.
//! Pair the keyboard in Windows Bluetooth settings first, then it shows up here.
//! Devices WinMM already sees (USB keyboards, and Bluetooth ones on the newer Windows MIDI
//! Services) are skipped, and `Dedup` drops a message that arrives twice through both APIs.

use std::collections::VecDeque;
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// Drops a message that a second input delivers within a few milliseconds of the first (the same
/// keyboard seen through two APIs). A real repeat of the same key needs a note-off in between, so
/// nothing a person plays is lost.
#[derive(Default)]
pub struct Dedup {
    recent: Mutex<VecDeque<(Instant, [u8; 3], u8)>>,
}

impl Dedup {
    /// true = deliver it
    pub fn first(&self, t: Instant, bytes: [u8; 3], source: u8) -> bool {
        let Ok(mut q) = self.recent.lock() else { return true };
        while q.front().is_some_and(|e| t.saturating_duration_since(e.0) > Duration::from_millis(6)) {
            q.pop_front();
        }
        if q.iter().any(|e| e.1 == bytes && e.2 != source) {
            return false;
        }
        q.push_back((t, bytes, source));
        if q.len() > 64 {
            q.pop_front();
        }
        true
    }
}

#[cfg_attr(not(windows), allow(dead_code))]
pub fn norm(name: &str) -> String {
    name.to_lowercase().chars().filter(|c| c.is_alphanumeric()).collect()
}

#[cfg(windows)]
pub use imp::Ble;

#[cfg(windows)]
mod imp {
    use super::norm;
    use windows::core::HSTRING;
    use windows::Devices::Enumeration::DeviceInformation;
    use windows::Devices::Midi::{MidiInPort, MidiMessageReceivedEventArgs};
    use windows::Foundation::TypedEventHandler;
    use windows::Storage::Streams::DataReader;

    struct Conn {
        id: String,
        name: String,
        port: MidiInPort,
        token: i64,
    }

    impl Drop for Conn {
        fn drop(&mut self) {
            let _ = self.port.RemoveMessageReceived(self.token);
            let _ = self.port.Close();
        }
    }

    /// Open WinRT MIDI inputs that WinMM doesn't already provide.
    pub struct Ble {
        conns: Vec<Conn>,
        inited: bool,
        failed: bool,
    }

    impl Ble {
        pub fn new() -> Self {
            Self { conns: Vec::new(), inited: false, failed: false }
        }

        /// Names of the connected Bluetooth inputs.
        pub fn names(&self) -> Vec<String> {
            self.conns.iter().map(|c| format!("{} (Bluetooth)", c.name)).collect()
        }

        /// Look for new devices and drop gone ones. `skip` = names WinMM already has.
        /// `make` builds the message callback for a new input; it runs on a WinRT thread.
        pub fn scan(&mut self, skip: &[String], filter: &str, make: &dyn Fn() -> Box<dyn Fn(&[u8]) + Send + Sync>) {
            if self.failed {
                return;
            }
            if !self.inited {
                // the scan thread is ours alone, so join the multithreaded apartment
                unsafe {
                    let _ = windows::Win32::System::WinRT::RoInitialize(windows::Win32::System::WinRT::RO_INIT_MULTITHREADED);
                }
                self.inited = true;
            }
            let found = match list() {
                Ok(v) => v,
                Err(e) => {
                    crate::log!("Bluetooth MIDI unavailable: {e}");
                    self.failed = true;
                    return;
                }
            };
            let skip: Vec<String> = skip.iter().map(|s| norm(s)).collect();
            let wanted: Vec<(String, String)> = found
                .into_iter()
                .filter(|(_, name)| {
                    let n = norm(name);
                    !n.is_empty() && !skip.iter().any(|s| s == &n || s.contains(&n) || n.contains(s.as_str()))
                })
                .filter(|(_, name)| filter.is_empty() || name.to_lowercase().contains(filter))
                .collect();
            self.conns.retain(|c| wanted.iter().any(|w| w.0 == c.id));
            for (id, name) in wanted {
                if self.conns.iter().any(|c| c.id == id) {
                    continue;
                }
                match open(&id, make()) {
                    Ok((port, token)) => {
                        crate::log!("MIDI: Bluetooth input '{name}'");
                        self.conns.push(Conn { id, name, port, token });
                    }
                    Err(e) => crate::log!("MIDI: could not open Bluetooth input '{name}': {e}"),
                }
            }
        }
    }

    fn list() -> windows::core::Result<Vec<(String, String)>> {
        let sel = MidiInPort::GetDeviceSelector()?;
        let all = DeviceInformation::FindAllAsyncAqsFilter(&sel)?.join()?;
        let mut out = Vec::new();
        for d in all {
            if d.IsEnabled().unwrap_or(true) {
                out.push((d.Id()?.to_string(), d.Name()?.to_string()));
            }
        }
        Ok(out)
    }

    fn open(id: &str, on_msg: Box<dyn Fn(&[u8]) + Send + Sync>) -> windows::core::Result<(MidiInPort, i64)> {
        let port = MidiInPort::FromIdAsync(&HSTRING::from(id))?.join()?;
        let handler = TypedEventHandler::<MidiInPort, MidiMessageReceivedEventArgs>::new(move |_, args| {
            if let Some(args) = args.as_ref() {
                let buf = args.Message()?.RawData()?;
                let n = buf.Length()? as usize;
                if (1..=3).contains(&n) {
                    let mut b = [0u8; 3];
                    DataReader::FromBuffer(&buf)?.ReadBytes(&mut b[..n])?;
                    on_msg(&b[..n]);
                }
            }
            Ok(())
        });
        let token = port.MessageReceived(&handler)?;
        Ok((port, token))
    }
}

#[cfg(test)]
mod tests {
    use super::Dedup;
    use std::time::{Duration, Instant};
    #[test]
    fn drops_only_cross_source_repeats() {
        let d = Dedup::default();
        let t = Instant::now();
        assert!(d.first(t, [0x90, 60, 100], 0));
        assert!(!d.first(t + Duration::from_millis(2), [0x90, 60, 100], 1));
        assert!(d.first(t + Duration::from_millis(3), [0x90, 62, 100], 1));
        assert!(d.first(t + Duration::from_millis(20), [0x90, 60, 100], 1));
        // the same source may repeat (pedal messages, for example)
        assert!(d.first(t + Duration::from_millis(21), [0xB0, 64, 0], 0));
        assert!(d.first(t + Duration::from_millis(22), [0xB0, 64, 0], 0));
    }
}
