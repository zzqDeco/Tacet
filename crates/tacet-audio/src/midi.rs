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

/// Real-time MIDI Output bridge driving external DAWs or hardware synths via hardware ports
/// or a virtual MIDI source (`"Tacet Virtual MIDI"`) on macOS/Linux.
/// Gracefully degrades to a silent no-op on headless CI runners without MIDI subsystems.
pub struct MidiOutputBridge {
    connection: Option<midir::MidiOutputConnection>,
    pub port_name: Option<String>,
    pub is_virtual: bool,
    cached_ports: Vec<String>,
}

impl MidiOutputBridge {
    pub const VIRTUAL_PORT_KEY: &'static str = "__virtual__";
    pub const VIRTUAL_PORT_NAME: &'static str = "Tacet Virtual MIDI";

    /// Creates a disconnected bridge (safe no-op on headless CI runners).
    pub fn new_disconnected() -> Self {
        Self {
            connection: None,
            port_name: None,
            is_virtual: false,
            cached_ports: Vec::new(),
        }
    }

    /// Lists all currently available MIDI output port names.
    pub fn list_ports() -> Vec<String> {
        let Ok(midi_out) = midir::MidiOutput::new("Tacet MIDI Output Enumerator") else {
            return Vec::new();
        };
        midi_out
            .ports()
            .into_iter()
            .enumerate()
            .map(|(i, p)| {
                midi_out
                    .port_name(&p)
                    .unwrap_or_else(|_| format!("MIDI Out {i}"))
            })
            .collect()
    }

    pub fn available_ports(&self) -> &[String] {
        &self.cached_ports
    }

    pub fn refresh_ports(&mut self) -> Vec<String> {
        let ports = Self::list_ports();
        self.cached_ports = ports.clone();
        ports
    }

    pub fn is_connected(&self) -> bool {
        self.connection.is_some()
    }

    pub fn disconnect(&mut self) {
        self.all_notes_off();
        self.connection = None;
        self.port_name = None;
        self.is_virtual = false;
    }

    /// Connects to a named hardware/IAC MIDI output port.
    pub fn connect_by_name(&mut self, target_name: &str) -> Result<String, String> {
        self.disconnect();
        let midi_out = midir::MidiOutput::new("Tacet MIDI Output").map_err(|e| e.to_string())?;
        let ports = midi_out.ports();
        let mut found = None;
        for (i, port) in ports.iter().enumerate() {
            let name = midi_out
                .port_name(port)
                .unwrap_or_else(|_| format!("MIDI Out {i}"));
            if name == target_name {
                found = Some((port, name));
                break;
            }
        }
        let Some((port, name)) = found else {
            return Err(format!("MIDI output port not found: {target_name}"));
        };
        let conn = midi_out
            .connect(port, "tacet-midi-out")
            .map_err(|e| e.to_string())?;
        self.connection = Some(conn);
        self.port_name = Some(name.clone());
        self.is_virtual = false;
        Ok(name)
    }

    /// Creates a virtual MIDI output source visible to DAWs (Logic Pro, FL Studio, Ableton Live).
    #[cfg(not(target_os = "windows"))]
    pub fn create_virtual_source(&mut self, name: &str) -> Result<String, String> {
        use midir::os::unix::VirtualOutput;
        self.disconnect();
        let midi_out = midir::MidiOutput::new("Tacet Virtual MIDI").map_err(|e| e.to_string())?;
        let conn = midi_out.create_virtual(name).map_err(|e| e.to_string())?;
        self.connection = Some(conn);
        self.port_name = Some(name.to_owned());
        self.is_virtual = true;
        Ok(name.to_owned())
    }

    #[cfg(target_os = "windows")]
    pub fn create_virtual_source(&mut self, _name: &str) -> Result<String, String> {
        Err("Virtual MIDI sources are not natively supported on Windows; select a hardware or loopMIDI port".to_owned())
    }

    pub fn send_note_on(&mut self, channel: u8, midi: u8, velocity: u8) {
        if let Some(conn) = self.connection.as_mut() {
            let _ = conn.send(&[0x90 | (channel & 0x0F), midi & 0x7F, velocity & 0x7F]);
        }
    }

    pub fn send_note_off(&mut self, channel: u8, midi: u8) {
        if let Some(conn) = self.connection.as_mut() {
            let _ = conn.send(&[0x80 | (channel & 0x0F), midi & 0x7F, 0]);
        }
    }

    pub fn send_program_change(&mut self, channel: u8, program: u8) {
        if let Some(conn) = self.connection.as_mut() {
            let _ = conn.send(&[0xC0 | (channel & 0x0F), program & 0x7F]);
        }
    }

    pub fn send_cc(&mut self, channel: u8, controller: u8, value: u8) {
        if let Some(conn) = self.connection.as_mut() {
            let _ = conn.send(&[0xB0 | (channel & 0x0F), controller & 0x7F, value & 0x7F]);
        }
    }

    pub fn send_pitch_bend(&mut self, channel: u8, value_14bit: u16) {
        if let Some(conn) = self.connection.as_mut() {
            let clamped = value_14bit.min(0x3FFF);
            let lsb = (clamped & 0x7F) as u8;
            let msb = ((clamped >> 7) & 0x7F) as u8;
            let _ = conn.send(&[0xE0 | (channel & 0x0F), lsb, msb]);
        }
    }

    pub fn all_notes_off(&mut self) {
        if let Some(conn) = self.connection.as_mut() {
            for ch in 0u8..16 {
                let _ = conn.send(&[0xB0 | ch, 123, 0]);
                let _ = conn.send(&[0xB0 | ch, 64, 0]);
                let _ = conn.send(&[0xE0 | ch, 0, 64]);
            }
        }
    }
}
