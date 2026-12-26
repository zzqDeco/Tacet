use std::sync::mpsc::{self, Receiver};

use midir::{MidiInput, MidiInputConnection};

/// Non-blocking bridge capturing `NoteOn` messages from the first available hardware/virtual MIDI keyboard.
/// Gracefully reports `port_name = None` when no MIDI hardware is attached.
pub struct MidiInputBridge {
    _connection: Option<MidiInputConnection<()>>,
    rx: Receiver<(u8, u8)>,
    pub port_name: Option<String>,
}

impl MidiInputBridge {
    pub fn try_connect_first() -> Self {
        let (tx, rx) = mpsc::channel();
        let Ok(midi_in) = MidiInput::new("Tacet MIDI Input") else {
            return Self {
                _connection: None,
                rx,
                port_name: None,
            };
        };
        let ports = midi_in.ports();
        let Some(first_port) = ports.first() else {
            return Self {
                _connection: None,
                rx,
                port_name: None,
            };
        };
        let name = midi_in
            .port_name(first_port)
            .unwrap_or_else(|_| "MIDI Port 0".to_owned());

        match midi_in.connect(
            first_port,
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
        ) {
            Ok(conn) => Self {
                _connection: Some(conn),
                rx,
                port_name: Some(name),
            },
            Err(_) => Self {
                _connection: None,
                rx,
                port_name: None,
            },
        }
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
