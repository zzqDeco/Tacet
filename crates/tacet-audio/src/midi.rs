use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

use midir::{MidiInput, MidiInputConnection};

/// Non-blocking bridge capturing `NoteOn` messages from a selectable hardware/virtual MIDI keyboard.
/// Deprioritizes idle virtual `IAC Driver` buses during auto-selection and supports hot-plug reconnection.
pub struct MidiInputBridge {
    _connection: Option<MidiInputConnection<()>>,
    rx: Receiver<(u8, u8)>,
    pub port_name: Option<String>,
    pub preferred_port: Option<String>,
    last_port_scan: Instant,
    cached_ports: Vec<String>,
}

impl MidiInputBridge {
    /// Creates a disconnected bridge (safe on headless CI runners without MIDI hardware).
    pub fn new_disconnected() -> Self {
        let (_, rx) = mpsc::channel();
        Self {
            _connection: None,
            rx,
            port_name: None,
            preferred_port: None,
            last_port_scan: Instant::now(),
            cached_ports: Vec::new(),
        }
    }

    /// Lists all currently available MIDI input port names.
    pub fn list_ports() -> Vec<String> {
        let Ok(midi_in) = MidiInput::new("Tacet MIDI Input Enumerator") else {
            return Vec::new();
        };
        midi_in
            .ports()
            .into_iter()
            .enumerate()
            .map(|(i, p)| {
                midi_in
                    .port_name(&p)
                    .unwrap_or_else(|_| format!("MIDI Port {i}"))
            })
            .collect()
    }

    /// Picks the best auto-connect port, deprioritizing idle macOS `IAC Driver` virtual buses.
    fn pick_auto_port(ports: &[String]) -> Option<&str> {
        ports
            .iter()
            .find(|name| {
                let lower = name.to_ascii_lowercase();
                !lower.contains("iac driver") && !lower.contains("midi through")
            })
            .or_else(|| ports.first())
            .map(String::as_str)
    }

    pub fn try_connect_first() -> Self {
        Self::connect_preferred_or_auto(None)
    }

    pub fn connect_preferred_or_auto(preferred: Option<&str>) -> Self {
        let mut bridge = Self::new_disconnected();
        bridge.preferred_port = preferred.map(str::to_owned);
        bridge.refresh_and_connect(preferred);
        bridge
    }

    /// Refreshes the cached port list and connects to `target` (or best hardware port if `None`).
    pub fn refresh_and_connect(&mut self, target: Option<&str>) {
        let ports = Self::list_ports();
        self.cached_ports = ports.clone();
        self.last_port_scan = Instant::now();
        let chosen = target
            .filter(|name| ports.iter().any(|p| p == name))
            .or_else(|| {
                if target.is_some() {
                    None
                } else {
                    Self::pick_auto_port(&ports)
                }
            });
        if let Some(name) = chosen {
            let _ = self.connect_by_name(name);
        } else {
            self.disconnect();
        }
    }

    /// Explicitly connects to the named MIDI input port.
    pub fn connect_by_name(&mut self, target_name: &str) -> Result<String, String> {
        let (tx, rx) = mpsc::channel();
        let midi_in = MidiInput::new("Tacet MIDI Input").map_err(|e| e.to_string())?;
        let ports = midi_in.ports();
        let mut found = None;
        for (i, port) in ports.iter().enumerate() {
            let name = midi_in
                .port_name(port)
                .unwrap_or_else(|_| format!("MIDI Port {i}"));
            if name == target_name {
                found = Some((port, name));
                break;
            }
        }
        let Some((port, name)) = found else {
            return Err(format!("MIDI input port not found: {target_name}"));
        };
        let conn = midi_in
            .connect(
                port,
                "tacet-midi-in",
                move |_stamp, message, _| {
                    if message.len() >= 3 {
                        let status = message[0] & 0xF0;
                        let pitch = message[1];
                        let velocity = message[2];
                        if status == 0x90 && velocity > 0 {
                            let _ = tx.send((pitch, velocity));
                        }
                    }
                },
                (),
            )
            .map_err(|e| e.to_string())?;
        self._connection = Some(conn);
        self.rx = rx;
        self.port_name = Some(name.clone());
        Ok(name)
    }

    /// Disconnects any active MIDI input connection.
    pub fn disconnect(&mut self) {
        self._connection = None;
        self.port_name = None;
        let (_, rx) = mpsc::channel();
        self.rx = rx;
    }

    pub fn available_ports(&self) -> &[String] {
        &self.cached_ports
    }

    pub fn refresh_ports(&mut self) -> Vec<String> {
        let ports = Self::list_ports();
        self.cached_ports = ports.clone();
        self.last_port_scan = Instant::now();
        ports
    }

    /// Periodically checks for hot-plugged devices if disconnected or preferred device vanished.
    /// Returns `true` when connection state changed so menus can refresh.
    pub fn poll_hotplug(&mut self) -> bool {
        if self.last_port_scan.elapsed() < Duration::from_secs(3) {
            return false;
        }
        let old_port = self.port_name.clone();
        let old_ports = self.cached_ports.clone();
        let ports = self.refresh_ports();

        // Drop stale connection if device was unplugged.
        if let Some(active) = &self.port_name {
            if !ports.iter().any(|p| p == active) {
                self.disconnect();
            }
        }
        // Reconnect preferred port (or auto-select) if it appeared.
        if self.port_name.is_none() {
            if let Some(pref) = self.preferred_port.clone() {
                if ports.iter().any(|p| p == &pref) {
                    let _ = self.connect_by_name(&pref);
                }
            } else if let Some(auto) = Self::pick_auto_port(&ports).map(str::to_owned) {
                let _ = self.connect_by_name(&auto);
            }
        }
        self.port_name != old_port || self.cached_ports != old_ports
    }

    /// Drains any pending `(midi_pitch, velocity)` note-on events received since last poll.
    pub fn poll_note_ons(&self) -> Vec<(u8, u8)> {
        let mut out = Vec::new();
        while let Ok(ev) = self.rx.try_recv() {
            out.push(ev);
        }
        out
    }
}
