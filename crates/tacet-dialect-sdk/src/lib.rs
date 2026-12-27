//! Official zero-dependency SDK for writing sandboxed WebAssembly authoring dialects for Tacet.
//!
//! Targets both `wasm32-unknown-unknown` (calling Tacet's `"tacet_host"` host imports directly)
//! and native host builds (using an in-memory stub harness so dialect authors can run `cargo test`
//! without needing a browser or running Tacet instance).

#![allow(clippy::too_many_arguments)]

/// Snapshot of a single canonical measure event provided by Tacet during projection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HostEvent {
    pub is_rest: bool,
    /// Diatonic step `0..=6` (`C..=B`), or `-1` for rest.
    pub step: i32,
    /// Chromatic alteration (`-2..=2`).
    pub alter: i32,
    /// Scientific pitch octave (`0..=8`).
    pub octave: i32,
    /// Base rhythmic denominator (`1`, `2`, `4`, `8`, `16`, `32`).
    pub denom: i32,
    /// Augmentation dots (`0..=2`).
    pub dots: i32,
    /// Whether the note ties to the next event.
    pub tie: bool,
}

#[cfg(target_arch = "wasm32")]
#[link(wasm_import_module = "tacet_host")]
extern "C" {
    fn source_len() -> i32;
    fn read_source_byte(idx: i32) -> i32;
    fn key_fifths() -> i32;
    fn time_num() -> i32;
    fn time_den() -> i32;
    fn emit_event(
        step: i32,
        alter: i32,
        octave: i32,
        numer: i32,
        denom: i32,
        dots: i32,
        tie: i32,
        span_start: i32,
        span_end: i32,
    );
    fn extend_last_event_quarter(span_end: i32);
    fn emit_error(span_start: i32, span_end: i32, code: i32);
    fn input_event_count() -> i32;
    fn input_event_is_rest(idx: i32) -> i32;
    fn input_event_step(idx: i32) -> i32;
    fn input_event_alter(idx: i32) -> i32;
    fn input_event_octave(idx: i32) -> i32;
    fn input_event_denom(idx: i32) -> i32;
    fn input_event_dots(idx: i32) -> i32;
    fn input_event_tie(idx: i32) -> i32;
    fn begin_token_anchor(idx: i32);
    fn end_token_anchor(idx: i32);
    fn emit_output_byte(byte: i32);
}

#[cfg(not(target_arch = "wasm32"))]
pub mod stub {
    use super::HostEvent;
    use std::cell::RefCell;

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub struct StubEvent {
        pub step: i32,
        pub alter: i32,
        pub octave: i32,
        pub numer: i32,
        pub denom: i32,
        pub dots: i32,
        pub tie: i32,
        pub span_start: i32,
        pub span_end: i32,
    }

    #[derive(Default)]
    pub struct StubHost {
        pub source: Vec<u8>,
        pub key_fifths: i32,
        pub time_num: i32,
        pub time_den: i32,
        pub input_events: Vec<HostEvent>,
        pub emitted: Vec<StubEvent>,
        pub errors: Vec<(i32, i32, i32)>,
        pub output: Vec<u8>,
    }

    thread_local! {
        pub static HOST: RefCell<StubHost> = RefCell::new(StubHost {
            time_num: 4,
            time_den: 4,
            ..Default::default()
        });
    }

    pub fn reset(source: &str, input_events: Vec<HostEvent>) {
        HOST.with(|h| {
            let mut st = h.borrow_mut();
            st.source = source.as_bytes().to_vec();
            st.key_fifths = 0;
            st.time_num = 4;
            st.time_den = 4;
            st.input_events = input_events;
            st.emitted.clear();
            st.errors.clear();
            st.output.clear();
        });
    }

    pub fn emitted_count() -> usize {
        HOST.with(|h| h.borrow().emitted.len())
    }

    pub fn output_string() -> String {
        HOST.with(|h| String::from_utf8_lossy(&h.borrow().output).into_owned())
    }

    pub fn error_count() -> usize {
        HOST.with(|h| h.borrow().errors.len())
    }
}

/// Reads the full UTF-8 measure text buffer sent by Tacet.
pub fn source_bytes() -> Vec<u8> {
    // SAFETY: Tacet's `"tacet_host"` WASM runtime provides `source_len` and bounds-checked
    // `read_source_byte` imports for the active measure buffer.
    #[cfg(target_arch = "wasm32")]
    unsafe {
        let len = source_len().max(0) as usize;
        (0..len).map(|i| read_source_byte(i as i32) as u8).collect()
    }
    #[cfg(not(target_arch = "wasm32"))]
    stub::HOST.with(|h| h.borrow().source.clone())
}

/// Returns active key signature fifths (`-7..=7`).
pub fn active_key_fifths() -> i32 {
    // SAFETY: `tacet_host::key_fifths` is a pure scalar host import provided by Tacet's runtime.
    #[cfg(target_arch = "wasm32")]
    unsafe {
        key_fifths()
    }
    #[cfg(not(target_arch = "wasm32"))]
    stub::HOST.with(|h| h.borrow().key_fifths)
}

/// Returns active time signature `(numerator, denominator)`.
pub fn active_time_signature() -> (i32, i32) {
    // SAFETY: `tacet_host::time_num` and `time_den` are pure scalar host imports provided by Tacet.
    #[cfg(target_arch = "wasm32")]
    unsafe {
        (time_num(), time_den())
    }
    #[cfg(not(target_arch = "wasm32"))]
    stub::HOST.with(|h| {
        let st = h.borrow();
        (st.time_num, st.time_den)
    })
}

/// Emits a pitched note event anchored to byte span `span_start..span_end`.
pub fn emit_note(
    step: i32,
    alter: i32,
    octave: i32,
    numer: i32,
    denom: i32,
    dots: i32,
    tie: bool,
    span_start: usize,
    span_end: usize,
) {
    let tie_i = if tie { 1 } else { 0 };
    // SAFETY: `tacet_host::emit_event` accepts plain `i32` scalars with no pointer dereferencing.
    #[cfg(target_arch = "wasm32")]
    unsafe {
        emit_event(
            step,
            alter,
            octave,
            numer,
            denom,
            dots,
            tie_i,
            span_start as i32,
            span_end as i32,
        );
    }
    #[cfg(not(target_arch = "wasm32"))]
    stub::HOST.with(|h| {
        h.borrow_mut().emitted.push(stub::StubEvent {
            step,
            alter,
            octave,
            numer,
            denom,
            dots,
            tie: tie_i,
            span_start: span_start as i32,
            span_end: span_end as i32,
        });
    });
}

/// Emits a rest event anchored to byte span `span_start..span_end`.
pub fn emit_rest(numer: i32, denom: i32, dots: i32, span_start: usize, span_end: usize) {
    emit_note(-1, 0, 4, numer, denom, dots, false, span_start, span_end);
}

/// Extends the previously emitted note by one quarter beat (e.g. Jianpu sustain `-`).
pub fn extend_last_quarter(span_end: usize) {
    // SAFETY: `tacet_host::extend_last_event_quarter` takes a plain `i32` byte offset scalar.
    #[cfg(target_arch = "wasm32")]
    unsafe {
        extend_last_event_quarter(span_end as i32);
    }
    #[cfg(not(target_arch = "wasm32"))]
    let _ = span_end;
}

/// Reports a syntax diagnostic anchored to byte span `span_start..span_end`.
pub fn report_error(span_start: usize, span_end: usize, code: i32) {
    // SAFETY: `tacet_host::emit_error` takes plain `i32` span and diagnostic code scalars.
    #[cfg(target_arch = "wasm32")]
    unsafe {
        emit_error(span_start as i32, span_end as i32, code);
    }
    #[cfg(not(target_arch = "wasm32"))]
    stub::HOST.with(|h| {
        h.borrow_mut()
            .errors
            .push((span_start as i32, span_end as i32, code));
    });
}

/// Returns the canonical IR events of the measure being projected back to text.
pub fn input_events() -> Vec<HostEvent> {
    // SAFETY: All `input_event_*` functions are bounds-checked scalar host imports in `tacet_host`.
    #[cfg(target_arch = "wasm32")]
    unsafe {
        let count = input_event_count().max(0);
        (0..count)
            .map(|i| HostEvent {
                is_rest: input_event_is_rest(i) != 0,
                step: input_event_step(i),
                alter: input_event_alter(i),
                octave: input_event_octave(i),
                denom: input_event_denom(i),
                dots: input_event_dots(i),
                tie: input_event_tie(i) != 0,
            })
            .collect()
    }
    #[cfg(not(target_arch = "wasm32"))]
    stub::HOST.with(|h| h.borrow().input_events.clone())
}

/// Emits a UTF-8 string into the projected measure text output buffer.
pub fn emit_str(s: &str) {
    // SAFETY: `tacet_host::emit_output_byte` appends a single byte scalar to the host buffer.
    #[cfg(target_arch = "wasm32")]
    unsafe {
        for &b in s.as_bytes() {
            emit_output_byte(b as i32);
        }
    }
    #[cfg(not(target_arch = "wasm32"))]
    stub::HOST.with(|h| h.borrow_mut().output.extend_from_slice(s.as_bytes()));
}

/// Wraps a projected token emitter with Tacet `EventId` byte-span anchoring.
pub fn with_token_anchor<F: FnOnce()>(event_idx: usize, f: F) {
    // SAFETY: `begin_token_anchor` and `end_token_anchor` take plain `i32` event indices.
    #[cfg(target_arch = "wasm32")]
    unsafe {
        begin_token_anchor(event_idx as i32);
        f();
        end_token_anchor(event_idx as i32);
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let _ = event_idx;
        f();
    }
}

/// Exports `tacet_parse_host` and `tacet_project_host` entrypoints expected by Tacet's `wasmi` runtime.
#[macro_export]
macro_rules! export_tacet_dialect {
    (parse = $parse_fn:path, project = $project_fn:path $(,)?) => {
        #[no_mangle]
        pub extern "C" fn tacet_parse_host() {
            $parse_fn();
        }

        #[no_mangle]
        pub extern "C" fn tacet_project_host() {
            $project_fn();
        }
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_parse() {
        let src = source_bytes();
        let text = String::from_utf8_lossy(&src);
        let mut off = 0usize;
        for tok in text.split_whitespace() {
            let start = text[off..].find(tok).map(|p| off + p).unwrap_or(off);
            let end = start + tok.len();
            off = end;
            match tok {
                "0" => emit_rest(1, 4, 0, start, end),
                "1" => emit_note(0, 0, 4, 1, 4, 0, false, start, end),
                _ => report_error(start, end, 2),
            }
        }
    }

    fn sample_project() {
        for (idx, ev) in input_events().into_iter().enumerate() {
            if idx > 0 {
                emit_str(" ");
            }
            with_token_anchor(idx, || {
                if ev.is_rest {
                    emit_str("0");
                } else {
                    emit_str("1");
                }
            });
        }
    }

    export_tacet_dialect!(parse = sample_parse, project = sample_project);

    #[test]
    fn sdk_stub_roundtrips_parse_project_and_errors() {
        stub::reset(
            "1 0 bad",
            vec![
                HostEvent {
                    is_rest: false,
                    step: 0,
                    alter: 0,
                    octave: 4,
                    denom: 4,
                    dots: 0,
                    tie: false,
                },
                HostEvent {
                    is_rest: true,
                    step: -1,
                    alter: 0,
                    octave: 4,
                    denom: 4,
                    dots: 0,
                    tie: false,
                },
            ],
        );
        tacet_parse_host();
        assert_eq!(stub::emitted_count(), 2);
        assert_eq!(stub::error_count(), 1);
        tacet_project_host();
        assert_eq!(stub::output_string(), "1 0");
    }
}
