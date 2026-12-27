//! Sandboxed, fuel-metered WebAssembly (`wasmi`) plugin runtime for external authoring dialects.
//!
//! Supports both:
//! 1. **Zero-Alloc Host-Import ABI (`"tacet_host"`)** — guest exports `tacet_parse_host()` and
//!    `tacet_project_host()`, ideal for compact `.wat` or `no_std` WebAssembly dialects.
//! 2. **Linear-Memory JSON ABI** — guest exports `memory`, optional `tacet_alloc(i32) -> i32`,
//!    `tacet_parse_measure(ptr, len) -> i64`, and `tacet_project_measure(ptr, len) -> i64`.
//!
//! Every invocation runs inside a fresh `wasmi::Store` capped at `MAX_PLUGIN_FUEL` so untrusted
//! third-party dialects cannot infinite-loop, crash, or access host memory/files.

use std::collections::HashMap;
use std::fs;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use num_rational::Ratio;
use serde::{Deserialize, Serialize};
use tacet_authoring_api::{
    compute_meter_diagnostic, DiagnosticKind, DiagnosticSeverity, DialectCapabilities,
    DialectContext, DialectDiagnostic, DialectParseOutput, DraftEvent, LensMask, ProjectedText,
    TextDialect,
};
use tacet_ir::{
    decompose_duration, quarter, DiatonicStep, EventId, EventKind, Measure, NoteData, Pitch,
    ScoreDocument, SlurRole,
};
use wasmi::{Caller, Config, Engine, Linker, Module, Store};

const MAX_PLUGIN_FUEL: u64 = 5_000_000;

/// Built-in real WebAssembly (`.wat`) dialect plugin: **Fixed-Do Numeric (`1=C .. 7=B`)**.
/// Executes entirely inside the sandboxed `wasmi` interpreter.
pub const BUNDLED_FIXED_DO_WAT: &str = r#"(module
  (import "tacet_host" "source_len" (func $source_len (result i32)))
  (import "tacet_host" "read_source_byte" (func $read_byte (param i32) (result i32)))
  (import "tacet_host" "emit_event" (func $emit_event (param i32 i32 i32 i32 i32 i32 i32 i32 i32)))
  (import "tacet_host" "extend_last_event_quarter" (func $extend_last (param i32)))
  (import "tacet_host" "emit_error" (func $emit_error (param i32 i32 i32)))
  (import "tacet_host" "input_event_count" (func $in_count (result i32)))
  (import "tacet_host" "input_event_is_rest" (func $in_rest (param i32) (result i32)))
  (import "tacet_host" "input_event_step" (func $in_step (param i32) (result i32)))
  (import "tacet_host" "input_event_alter" (func $in_alter (param i32) (result i32)))
  (import "tacet_host" "input_event_octave" (func $in_oct (param i32) (result i32)))
  (import "tacet_host" "input_event_denom" (func $in_denom (param i32) (result i32)))
  (import "tacet_host" "input_event_dots" (func $in_dots (param i32) (result i32)))
  (import "tacet_host" "input_event_tie" (func $in_tie (param i32) (result i32)))
  (import "tacet_host" "begin_token_anchor" (func $begin_anchor (param i32)))
  (import "tacet_host" "end_token_anchor" (func $end_anchor (param i32)))
  (import "tacet_host" "emit_output_byte" (func $emit_byte (param i32)))

  (func (export "tacet_parse_host")
    (local $len i32) (local $i i32) (local $b i32)
    (local $start i32) (local $end i32)
    (local $alter i32) (local $step i32) (local $oct i32)
    (local $denom i32) (local $dots i32) (local $numer i32) (local $tie i32)

    (local.set $len (call $source_len))
    (local.set $i (i32.const 0))

    (block $outer_done
      (loop $outer
        ;; Skip ASCII whitespace
        (block $ws_done
          (loop $ws
            (br_if $outer_done (i32.ge_u (local.get $i) (local.get $len)))
            (local.set $b (call $read_byte (local.get $i)))
            (br_if $ws_done (i32.gt_u (local.get $b) (i32.const 32)))
            (local.set $i (i32.add (local.get $i) (i32.const 1)))
            (br $ws)
          )
        )

        (local.set $start (local.get $i))
        (local.set $end (local.get $i))
        (block $tok_done
          (loop $tok
            (br_if $tok_done (i32.ge_u (local.get $end) (local.get $len)))
            (local.set $b (call $read_byte (local.get $end)))
            (br_if $tok_done (i32.le_u (local.get $b) (i32.const 32)))
            (local.set $end (i32.add (local.get $end) (i32.const 1)))
            (br $tok)
          )
        )

        ;; Sustain dash '-' extends previous note by +1 quarter beat
        (if (i32.and
              (i32.eq (i32.sub (local.get $end) (local.get $start)) (i32.const 1))
              (i32.eq (call $read_byte (local.get $start)) (i32.const 45)))
          (then
            (call $extend_last (local.get $end))
            (local.set $i (local.get $end))
            (br $outer)
          )
        )

        ;; Parse optional leading '#' / 'b' accidentals
        (local.set $alter (i32.const 0))
        (block $acc_done
          (loop $acc
            (br_if $acc_done (i32.ge_u (local.get $i) (local.get $end)))
            (local.set $b (call $read_byte (local.get $i)))
            (if (i32.eq (local.get $b) (i32.const 35)) ;; '#'
              (then
                (local.set $alter (i32.add (local.get $alter) (i32.const 1)))
                (local.set $i (i32.add (local.get $i) (i32.const 1)))
                (br $acc)
              )
            )
            (if (i32.eq (local.get $b) (i32.const 98)) ;; 'b'
              (then
                (local.set $alter (i32.sub (local.get $alter) (i32.const 1)))
                (local.set $i (i32.add (local.get $i) (i32.const 1)))
                (br $acc)
              )
            )
            (br $acc_done)
          )
        )

        ;; Parse Fixed-Do degree '0' (rest) or '1'..'7' (C..B)
        (if (i32.ge_u (local.get $i) (local.get $end))
          (then
            (call $emit_error (local.get $start) (local.get $end) (i32.const 1))
            (local.set $i (local.get $end))
            (br $outer)
          )
        )
        (local.set $b (call $read_byte (local.get $i)))
        (if (i32.or (i32.lt_u (local.get $b) (i32.const 48)) (i32.gt_u (local.get $b) (i32.const 55)))
          (then
            (call $emit_error (local.get $start) (local.get $end) (i32.const 2))
            (local.set $i (local.get $end))
            (br $outer)
          )
        )
        (local.set $step (i32.sub (local.get $b) (i32.const 49))) ;; '0' -> -1, '1' -> 0 (C) .. '7' -> 6 (B)
        (local.set $i (i32.add (local.get $i) (i32.const 1)))

        ;; Parse modifiers: '\'' (oct+1), ',' (oct-1), '_' (8th), '=' (16th), '.' (dot), '~' (tie)
        (local.set $oct (i32.const 4))
        (local.set $denom (i32.const 4))
        (local.set $dots (i32.const 0))
        (local.set $tie (i32.const 0))
        (block $mod_done
          (loop $mod
            (br_if $mod_done (i32.ge_u (local.get $i) (local.get $end)))
            (local.set $b (call $read_byte (local.get $i)))
            (if (i32.eq (local.get $b) (i32.const 39)) ;; '\''
              (then (local.set $oct (i32.add (local.get $oct) (i32.const 1)))))
            (if (i32.eq (local.get $b) (i32.const 44)) ;; ','
              (then (local.set $oct (i32.sub (local.get $oct) (i32.const 1)))))
            (if (i32.eq (local.get $b) (i32.const 95)) ;; '_'
              (then
                (if (i32.eq (local.get $denom) (i32.const 4))
                  (then (local.set $denom (i32.const 8)))
                  (else (local.set $denom (i32.const 16)))
                )
              )
            )
            (if (i32.eq (local.get $b) (i32.const 61)) ;; '='
              (then (local.set $denom (i32.const 16))))
            (if (i32.eq (local.get $b) (i32.const 46)) ;; '.'
              (then (local.set $dots (i32.add (local.get $dots) (i32.const 1)))))
            (if (i32.eq (local.get $b) (i32.const 126)) ;; '~'
              (then (local.set $tie (i32.const 1))))
            (local.set $i (i32.add (local.get $i) (i32.const 1)))
            (br $mod)
          )
        )

        ;; Compute exact rational numerator/denominator
        (local.set $numer (i32.const 1))
        (if (i32.eq (local.get $dots) (i32.const 1))
          (then
            (local.set $numer (i32.const 3))
            (local.set $denom (i32.mul (local.get $denom) (i32.const 2)))
          )
        )
        (if (i32.ge_u (local.get $dots) (i32.const 2))
          (then
            (local.set $dots (i32.const 2))
            (local.set $numer (i32.const 7))
            (local.set $denom (i32.mul (local.get $denom) (i32.const 4)))
          )
        )

        (call $emit_event
          (local.get $step) (local.get $alter) (local.get $oct)
          (local.get $numer) (local.get $denom) (local.get $dots)
          (local.get $tie) (local.get $start) (local.get $end))

        (local.set $i (local.get $end))
        (br $outer)
      )
    )
  )

  (func (export "tacet_project_host")
    (local $n i32) (local $i i32) (local $rest i32)
    (local $step i32) (local $alter i32) (local $oct i32)
    (local $denom i32) (local $dots i32) (local $k i32) (local $ext i32)
    (local.set $n (call $in_count))
    (local.set $i (i32.const 0))

    (block $done
      (loop $loop
        (br_if $done (i32.ge_u (local.get $i) (local.get $n)))
        (if (i32.gt_u (local.get $i) (i32.const 0))
          (then (call $emit_byte (i32.const 32))) ;; ' '
        )
        (call $begin_anchor (local.get $i))
        (local.set $rest (call $in_rest (local.get $i)))
        (local.set $denom (call $in_denom (local.get $i)))
        (local.set $dots (call $in_dots (local.get $i)))

        (if (i32.ne (local.get $rest) (i32.const 0))
          (then (call $emit_byte (i32.const 48))) ;; '0'
          (else
            (local.set $alter (call $in_alter (local.get $i)))
            (local.set $k (local.get $alter))
            (block $sh_done
              (loop $sh
                (br_if $sh_done (i32.le_s (local.get $k) (i32.const 0)))
                (call $emit_byte (i32.const 35)) ;; '#'
                (local.set $k (i32.sub (local.get $k) (i32.const 1)))
                (br $sh)
              )
            )
            (local.set $k (local.get $alter))
            (block $fl_done
              (loop $fl
                (br_if $fl_done (i32.ge_s (local.get $k) (i32.const 0)))
                (call $emit_byte (i32.const 98)) ;; 'b'
                (local.set $k (i32.add (local.get $k) (i32.const 1)))
                (br $fl)
              )
            )
            (local.set $step (call $in_step (local.get $i)))
            (call $emit_byte (i32.add (local.get $step) (i32.const 49))) ;; '1'..'7'
            (local.set $oct (call $in_oct (local.get $i)))
            (local.set $k (local.get $oct))
            (block $up_done
              (loop $up
                (br_if $up_done (i32.le_s (local.get $k) (i32.const 4)))
                (call $emit_byte (i32.const 39)) ;; '\''
                (local.set $k (i32.sub (local.get $k) (i32.const 1)))
                (br $up)
              )
            )
            (local.set $k (local.get $oct))
            (block $dn_done
              (loop $dn
                (br_if $dn_done (i32.ge_s (local.get $k) (i32.const 4)))
                (call $emit_byte (i32.const 44)) ;; ','
                (local.set $k (i32.add (local.get $k) (i32.const 1)))
                (br $dn)
              )
            )
          )
        )

        ;; Duration suffixes
        (if (i32.eq (local.get $denom) (i32.const 1))
          (then
            (local.set $ext (i32.const 3))
            (block $w_done
              (loop $w
                (br_if $w_done (i32.le_s (local.get $ext) (i32.const 0)))
                (call $emit_byte (i32.const 32))
                (if (i32.ne (local.get $rest) (i32.const 0))
                  (then (call $emit_byte (i32.const 48)))
                  (else (call $emit_byte (i32.const 45))))
                (local.set $ext (i32.sub (local.get $ext) (i32.const 1)))
                (br $w)
              )
            )
          )
          (else
            (if (i32.eq (local.get $denom) (i32.const 2))
              (then
                (local.set $ext (i32.add (i32.const 1) (local.get $dots)))
                (block $h_done
                  (loop $h
                    (br_if $h_done (i32.le_s (local.get $ext) (i32.const 0)))
                    (call $emit_byte (i32.const 32))
                    (if (i32.ne (local.get $rest) (i32.const 0))
                      (then (call $emit_byte (i32.const 48)))
                      (else (call $emit_byte (i32.const 45))))
                    (local.set $ext (i32.sub (local.get $ext) (i32.const 1)))
                    (br $h)
                  )
                )
              )
              (else
                (if (i32.eq (local.get $denom) (i32.const 8))
                  (then (call $emit_byte (i32.const 95)))) ;; '_'
                (if (i32.eq (local.get $denom) (i32.const 16))
                  (then (call $emit_byte (i32.const 61)))) ;; '='
                (if (i32.ge_u (local.get $denom) (i32.const 32))
                  (then
                    (call $emit_byte (i32.const 61))
                    (call $emit_byte (i32.const 61))
                  )
                )
                (local.set $k (local.get $dots))
                (block $d_done
                  (loop $d
                    (br_if $d_done (i32.le_s (local.get $k) (i32.const 0)))
                    (call $emit_byte (i32.const 46)) ;; '.'
                    (local.set $k (i32.sub (local.get $k) (i32.const 1)))
                    (br $d)
                  )
                )
              )
            )
          )
        )

        (if (i32.ne (call $in_tie (local.get $i)) (i32.const 0))
          (then (call $emit_byte (i32.const 126)))) ;; '~'

        (call $end_anchor (local.get $i))
        (local.set $i (i32.add (local.get $i) (i32.const 1)))
        (br $loop)
      )
    )
  )
)"#;

pub const BUNDLED_FIXED_DO_MANIFEST: &str = r#"id = "fixed-do-wasm"
display_name = "Fixed-Do Numeric (WASM)"
short_badge = "FIXED-DO"
"#;

/// Built-in real WebAssembly (`.wat`) dialect plugin: **Guitar Tablature (`1:0`..`6:24`, standard EADGBE)**.
pub const BUNDLED_GUITAR_TAB_WAT: &str = r#"(module
  (import "tacet_host" "source_len" (func $source_len (result i32)))
  (import "tacet_host" "read_source_byte" (func $read_byte (param i32) (result i32)))
  (import "tacet_host" "emit_event" (func $emit_event (param i32 i32 i32 i32 i32 i32 i32 i32 i32)))
  (import "tacet_host" "emit_error" (func $emit_error (param i32 i32 i32)))
  (import "tacet_host" "input_event_count" (func $in_count (result i32)))
  (import "tacet_host" "input_event_is_rest" (func $in_rest (param i32) (result i32)))
  (import "tacet_host" "input_event_step" (func $in_step (param i32) (result i32)))
  (import "tacet_host" "input_event_alter" (func $in_alter (param i32) (result i32)))
  (import "tacet_host" "input_event_octave" (func $in_oct (param i32) (result i32)))
  (import "tacet_host" "input_event_denom" (func $in_denom (param i32) (result i32)))
  (import "tacet_host" "input_event_dots" (func $in_dots (param i32) (result i32)))
  (import "tacet_host" "input_event_tie" (func $in_tie (param i32) (result i32)))
  (import "tacet_host" "begin_token_anchor" (func $begin_anchor (param i32)))
  (import "tacet_host" "end_token_anchor" (func $end_anchor (param i32)))
  (import "tacet_host" "emit_output_byte" (func $emit_byte (param i32)))

  ;; Converts MIDI pitch -> (step, alter, octave) and emits event
  (func $emit_midi (param $midi i32) (param $denom i32) (param $dots i32) (param $tie i32) (param $s i32) (param $e i32)
    (local $oct i32) (local $pc i32) (local $step i32) (local $alter i32)
    (local.set $oct (i32.sub (i32.div_s (local.get $midi) (i32.const 12)) (i32.const 1)))
    (local.set $pc (i32.rem_s (local.get $midi) (i32.const 12)))
    (local.set $step (i32.const 0)) (local.set $alter (i32.const 0))
    (if (i32.eq (local.get $pc) (i32.const 1)) (then (local.set $step (i32.const 0)) (local.set $alter (i32.const 1))))
    (if (i32.eq (local.get $pc) (i32.const 2)) (then (local.set $step (i32.const 1)) (local.set $alter (i32.const 0))))
    (if (i32.eq (local.get $pc) (i32.const 3)) (then (local.set $step (i32.const 1)) (local.set $alter (i32.const 1))))
    (if (i32.eq (local.get $pc) (i32.const 4)) (then (local.set $step (i32.const 2)) (local.set $alter (i32.const 0))))
    (if (i32.eq (local.get $pc) (i32.const 5)) (then (local.set $step (i32.const 3)) (local.set $alter (i32.const 0))))
    (if (i32.eq (local.get $pc) (i32.const 6)) (then (local.set $step (i32.const 3)) (local.set $alter (i32.const 1))))
    (if (i32.eq (local.get $pc) (i32.const 7)) (then (local.set $step (i32.const 4)) (local.set $alter (i32.const 0))))
    (if (i32.eq (local.get $pc) (i32.const 8)) (then (local.set $step (i32.const 4)) (local.set $alter (i32.const 1))))
    (if (i32.eq (local.get $pc) (i32.const 9)) (then (local.set $step (i32.const 5)) (local.set $alter (i32.const 0))))
    (if (i32.eq (local.get $pc) (i32.const 10)) (then (local.set $step (i32.const 5)) (local.set $alter (i32.const 1))))
    (if (i32.eq (local.get $pc) (i32.const 11)) (then (local.set $step (i32.const 6)) (local.set $alter (i32.const 0))))
    (call $emit_event (local.get $step) (local.get $alter) (local.get $oct) (i32.const 1) (local.get $denom) (local.get $dots) (local.get $tie) (local.get $s) (local.get $e))
  )

  (func $open_midi (param $s i32) (result i32)
    (if (i32.eq (local.get $s) (i32.const 1)) (then (return (i32.const 64))))
    (if (i32.eq (local.get $s) (i32.const 2)) (then (return (i32.const 59))))
    (if (i32.eq (local.get $s) (i32.const 3)) (then (return (i32.const 55))))
    (if (i32.eq (local.get $s) (i32.const 4)) (then (return (i32.const 50))))
    (if (i32.eq (local.get $s) (i32.const 5)) (then (return (i32.const 45))))
    (i32.const 40)
  )

  (func (export "tacet_parse_host")
    (local $len i32) (local $i i32) (local $b i32) (local $start i32) (local $end i32)
    (local $str i32) (local $fret i32) (local $denom i32) (local $dots i32) (local $tie i32)
    (local.set $len (call $source_len))
    (local.set $i (i32.const 0))
    (block $done
      (loop $outer
        (block $ws_done
          (loop $ws
            (br_if $done (i32.ge_u (local.get $i) (local.get $len)))
            (local.set $b (call $read_byte (local.get $i)))
            (br_if $ws_done (i32.gt_u (local.get $b) (i32.const 32)))
            (local.set $i (i32.add (local.get $i) (i32.const 1)))
            (br $ws)
          )
        )
        (local.set $start (local.get $i))
        (local.set $end (local.get $i))
        (block $tok_done
          (loop $tok
            (br_if $tok_done (i32.ge_u (local.get $end) (local.get $len)))
            (local.set $b (call $read_byte (local.get $end)))
            (br_if $tok_done (i32.le_u (local.get $b) (i32.const 32)))
            (local.set $end (i32.add (local.get $end) (i32.const 1)))
            (br $tok)
          )
        )
        (local.set $b (call $read_byte (local.get $start)))
        ;; Rest '0'
        (if (i32.eq (local.get $b) (i32.const 48))
          (then
            (call $emit_event (i32.const -1) (i32.const 0) (i32.const 4) (i32.const 1) (i32.const 4) (i32.const 0) (i32.const 0) (local.get $start) (local.get $end))
            (local.set $i (local.get $end))
            (br $outer)
          )
        )
        ;; Map string byte: '1'..'6' or e/b/g/d/a/E
        (local.set $str (i32.const 0))
        (if (i32.and (i32.ge_u (local.get $b) (i32.const 49)) (i32.le_u (local.get $b) (i32.const 54)))
          (then (local.set $str (i32.sub (local.get $b) (i32.const 48)))))
        (if (i32.eq (local.get $b) (i32.const 101)) (then (local.set $str (i32.const 1)))) ;; e
        (if (i32.eq (local.get $b) (i32.const 98))  (then (local.set $str (i32.const 2)))) ;; b
        (if (i32.eq (local.get $b) (i32.const 103)) (then (local.set $str (i32.const 3)))) ;; g
        (if (i32.eq (local.get $b) (i32.const 100)) (then (local.set $str (i32.const 4)))) ;; d
        (if (i32.eq (local.get $b) (i32.const 97))  (then (local.set $str (i32.const 5)))) ;; a
        (if (i32.eq (local.get $b) (i32.const 69))  (then (local.set $str (i32.const 6)))) ;; E
        (if (i32.eq (local.get $str) (i32.const 0))
          (then
            (call $emit_error (local.get $start) (local.get $end) (i32.const 3))
            (local.set $i (local.get $end))
            (br $outer)
          )
        )
        (local.set $i (i32.add (local.get $start) (i32.const 1)))
        ;; Skip ':' separator
        (if (i32.and (i32.lt_u (local.get $i) (local.get $end)) (i32.eq (call $read_byte (local.get $i)) (i32.const 58)))
          (then (local.set $i (i32.add (local.get $i) (i32.const 1)))))
        ;; Parse fret digits 0..24
        (local.set $fret (i32.const 0))
        (block $f_done
          (loop $f_loop
            (br_if $f_done (i32.ge_u (local.get $i) (local.get $end)))
            (local.set $b (call $read_byte (local.get $i)))
            (br_if $f_done (i32.or (i32.lt_u (local.get $b) (i32.const 48)) (i32.gt_u (local.get $b) (i32.const 57))))
            (local.set $fret (i32.add (i32.mul (local.get $fret) (i32.const 10)) (i32.sub (local.get $b) (i32.const 48))))
            (local.set $i (i32.add (local.get $i) (i32.const 1)))
            (br $f_loop)
          )
        )
        (local.set $denom (i32.const 4)) (local.set $dots (i32.const 0)) (local.set $tie (i32.const 0))
        (block $m_done
          (loop $m_loop
            (br_if $m_done (i32.ge_u (local.get $i) (local.get $end)))
            (local.set $b (call $read_byte (local.get $i)))
            (if (i32.eq (local.get $b) (i32.const 95))
              (then (if (i32.eq (local.get $denom) (i32.const 4)) (then (local.set $denom (i32.const 8))) (else (local.set $denom (i32.const 16))))))
            (if (i32.eq (local.get $b) (i32.const 61)) (then (local.set $denom (i32.const 16))))
            (if (i32.eq (local.get $b) (i32.const 46)) (then (local.set $dots (i32.add (local.get $dots) (i32.const 1)))))
            (if (i32.eq (local.get $b) (i32.const 126)) (then (local.set $tie (i32.const 1))))
            (local.set $i (i32.add (local.get $i) (i32.const 1)))
            (br $m_loop)
          )
        )
        (call $emit_midi (i32.add (call $open_midi (local.get $str)) (local.get $fret)) (local.get $denom) (local.get $dots) (local.get $tie) (local.get $start) (local.get $end))
        (local.set $i (local.get $end))
        (br $outer)
      )
    )
  )

  (func $emit_uint (param $v i32)
    (if (i32.ge_u (local.get $v) (i32.const 10))
      (then (call $emit_byte (i32.add (i32.const 48) (i32.div_u (local.get $v) (i32.const 10))))))
    (call $emit_byte (i32.add (i32.const 48) (i32.rem_u (local.get $v) (i32.const 10))))
  )

  (func $step_semi (param $st i32) (result i32)
    (if (i32.eq (local.get $st) (i32.const 0)) (then (return (i32.const 0))))
    (if (i32.eq (local.get $st) (i32.const 1)) (then (return (i32.const 2))))
    (if (i32.eq (local.get $st) (i32.const 2)) (then (return (i32.const 4))))
    (if (i32.eq (local.get $st) (i32.const 3)) (then (return (i32.const 5))))
    (if (i32.eq (local.get $st) (i32.const 4)) (then (return (i32.const 7))))
    (if (i32.eq (local.get $st) (i32.const 5)) (then (return (i32.const 9))))
    (i32.const 11)
  )

  (func (export "tacet_project_host")
    (local $n i32) (local $i i32) (local $midi i32) (local $s i32) (local $open i32) (local $denom i32)
    (local.set $n (call $in_count))
    (local.set $i (i32.const 0))
    (block $done
      (loop $loop
        (br_if $done (i32.ge_u (local.get $i) (local.get $n)))
        (if (i32.gt_u (local.get $i) (i32.const 0)) (then (call $emit_byte (i32.const 32))))
        (call $begin_anchor (local.get $i))
        (if (call $in_rest (local.get $i))
          (then (call $emit_byte (i32.const 48)))
          (else
            (local.set $midi (i32.add
              (i32.mul (i32.add (call $in_oct (local.get $i)) (i32.const 1)) (i32.const 12))
              (i32.add (call $step_semi (call $in_step (local.get $i))) (call $in_alter (local.get $i)))))
            (local.set $s (i32.const 6))
            (if (i32.ge_s (local.get $midi) (i32.const 45)) (then (local.set $s (i32.const 5))))
            (if (i32.ge_s (local.get $midi) (i32.const 50)) (then (local.set $s (i32.const 4))))
            (if (i32.ge_s (local.get $midi) (i32.const 55)) (then (local.set $s (i32.const 3))))
            (if (i32.ge_s (local.get $midi) (i32.const 59)) (then (local.set $s (i32.const 2))))
            (if (i32.ge_s (local.get $midi) (i32.const 64)) (then (local.set $s (i32.const 1))))
            (local.set $open (call $open_midi (local.get $s)))
            (call $emit_byte (i32.add (i32.const 48) (local.get $s)))
            (call $emit_byte (i32.const 58))
            (call $emit_uint (i32.sub (local.get $midi) (local.get $open)))
            (local.set $denom (call $in_denom (local.get $i)))
            (if (i32.eq (local.get $denom) (i32.const 8)) (then (call $emit_byte (i32.const 95))))
            (if (i32.eq (local.get $denom) (i32.const 16)) (then (call $emit_byte (i32.const 61))))
            (if (i32.gt_u (call $in_dots (local.get $i)) (i32.const 0)) (then (call $emit_byte (i32.const 46))))
            (if (call $in_tie (local.get $i)) (then (call $emit_byte (i32.const 126))))
          )
        )
        (call $end_anchor (local.get $i))
        (local.set $i (i32.add (local.get $i) (i32.const 1)))
        (br $loop)
      )
    )
  )
)"#;

pub const BUNDLED_GUITAR_TAB_MANIFEST: &str = r#"id = "guitar-tab-wasm"
display_name = "Guitar Tablature EADGBE (WASM)"
short_badge = "TAB"
"#;

/// Built-in real WebAssembly (`.wat`) dialect plugin: **Drum Kit Shorthand (`bd`, `sn`, `hh`, `oh`, `lt`, `mt`, `ht`, `cr`, `rd`)**.
pub const BUNDLED_DRUM_GRID_WAT: &str = r#"(module
  (import "tacet_host" "source_len" (func $source_len (result i32)))
  (import "tacet_host" "read_source_byte" (func $read_byte (param i32) (result i32)))
  (import "tacet_host" "emit_event" (func $emit_event (param i32 i32 i32 i32 i32 i32 i32 i32 i32)))
  (import "tacet_host" "emit_error" (func $emit_error (param i32 i32 i32)))
  (import "tacet_host" "input_event_count" (func $in_count (result i32)))
  (import "tacet_host" "input_event_is_rest" (func $in_rest (param i32) (result i32)))
  (import "tacet_host" "input_event_step" (func $in_step (param i32) (result i32)))
  (import "tacet_host" "input_event_alter" (func $in_alter (param i32) (result i32)))
  (import "tacet_host" "input_event_octave" (func $in_oct (param i32) (result i32)))
  (import "tacet_host" "input_event_denom" (func $in_denom (param i32) (result i32)))
  (import "tacet_host" "begin_token_anchor" (func $begin_anchor (param i32)))
  (import "tacet_host" "end_token_anchor" (func $end_anchor (param i32)))
  (import "tacet_host" "emit_output_byte" (func $emit_byte (param i32)))

  (func (export "tacet_parse_host")
    (local $len i32) (local $i i32) (local $b i32) (local $b2 i32)
    (local $start i32) (local $end i32) (local $denom i32) (local $ok i32)
    (local.set $len (call $source_len))
    (local.set $i (i32.const 0))
    (block $done
      (loop $outer
        (block $ws_done
          (loop $ws
            (br_if $done (i32.ge_u (local.get $i) (local.get $len)))
            (local.set $b (call $read_byte (local.get $i)))
            (br_if $ws_done (i32.gt_u (local.get $b) (i32.const 32)))
            (local.set $i (i32.add (local.get $i) (i32.const 1)))
            (br $ws)
          )
        )
        (local.set $start (local.get $i))
        (local.set $end (local.get $i))
        (block $tok_done
          (loop $tok
            (br_if $tok_done (i32.ge_u (local.get $end) (local.get $len)))
            (local.set $b (call $read_byte (local.get $end)))
            (br_if $tok_done (i32.le_u (local.get $b) (i32.const 32)))
            (local.set $end (i32.add (local.get $end) (i32.const 1)))
            (br $tok)
          )
        )
        (local.set $b (call $read_byte (local.get $start)))
        ;; Rest '0' or '.'
        (if (i32.or (i32.eq (local.get $b) (i32.const 48)) (i32.eq (local.get $b) (i32.const 46)))
          (then
            (call $emit_event (i32.const -1) (i32.const 0) (i32.const 4) (i32.const 1) (i32.const 4) (i32.const 0) (i32.const 0) (local.get $start) (local.get $end))
            (local.set $i (local.get $end))
            (br $outer)
          )
        )
        (local.set $denom (i32.const 4))
        (if (i32.gt_u (i32.sub (local.get $end) (local.get $start)) (i32.const 2))
          (then
            (local.set $b2 (call $read_byte (i32.add (local.get $start) (i32.const 2))))
            (if (i32.eq (local.get $b2) (i32.const 95)) (then (local.set $denom (i32.const 8))))
            (if (i32.eq (local.get $b2) (i32.const 61)) (then (local.set $denom (i32.const 16))))
          )
        )
        (local.set $b2 (i32.const 0))
        (if (i32.gt_u (i32.sub (local.get $end) (local.get $start)) (i32.const 1))
          (then (local.set $b2 (call $read_byte (i32.add (local.get $start) (i32.const 1))))))
        (local.set $ok (i32.const 0))
        ;; bd -> C2 (36)
        (if (i32.and (i32.eq (local.get $b) (i32.const 98)) (i32.eq (local.get $b2) (i32.const 100)))
          (then (call $emit_event (i32.const 0) (i32.const 0) (i32.const 2) (i32.const 1) (local.get $denom) (i32.const 0) (i32.const 0) (local.get $start) (local.get $end)) (local.set $ok (i32.const 1))))
        ;; sn -> D2 (38)
        (if (i32.and (i32.eq (local.get $b) (i32.const 115)) (i32.eq (local.get $b2) (i32.const 110)))
          (then (call $emit_event (i32.const 1) (i32.const 0) (i32.const 2) (i32.const 1) (local.get $denom) (i32.const 0) (i32.const 0) (local.get $start) (local.get $end)) (local.set $ok (i32.const 1))))
        ;; hh -> F#2 (42)
        (if (i32.and (i32.eq (local.get $b) (i32.const 104)) (i32.eq (local.get $b2) (i32.const 104)))
          (then (call $emit_event (i32.const 3) (i32.const 1) (i32.const 2) (i32.const 1) (local.get $denom) (i32.const 0) (i32.const 0) (local.get $start) (local.get $end)) (local.set $ok (i32.const 1))))
        ;; oh -> Bb2 (46)
        (if (i32.and (i32.eq (local.get $b) (i32.const 111)) (i32.eq (local.get $b2) (i32.const 104)))
          (then (call $emit_event (i32.const 6) (i32.const -1) (i32.const 2) (i32.const 1) (local.get $denom) (i32.const 0) (i32.const 0) (local.get $start) (local.get $end)) (local.set $ok (i32.const 1))))
        ;; lt -> F2 (41)
        (if (i32.and (i32.eq (local.get $b) (i32.const 108)) (i32.eq (local.get $b2) (i32.const 116)))
          (then (call $emit_event (i32.const 3) (i32.const 0) (i32.const 2) (i32.const 1) (local.get $denom) (i32.const 0) (i32.const 0) (local.get $start) (local.get $end)) (local.set $ok (i32.const 1))))
        ;; mt -> A2 (45)
        (if (i32.and (i32.eq (local.get $b) (i32.const 109)) (i32.eq (local.get $b2) (i32.const 116)))
          (then (call $emit_event (i32.const 5) (i32.const 0) (i32.const 2) (i32.const 1) (local.get $denom) (i32.const 0) (i32.const 0) (local.get $start) (local.get $end)) (local.set $ok (i32.const 1))))
        ;; ht -> C3 (48)
        (if (i32.and (i32.eq (local.get $b) (i32.const 104)) (i32.eq (local.get $b2) (i32.const 116)))
          (then (call $emit_event (i32.const 0) (i32.const 0) (i32.const 3) (i32.const 1) (local.get $denom) (i32.const 0) (i32.const 0) (local.get $start) (local.get $end)) (local.set $ok (i32.const 1))))
        ;; cr -> C#3 (49)
        (if (i32.and (i32.eq (local.get $b) (i32.const 99)) (i32.eq (local.get $b2) (i32.const 114)))
          (then (call $emit_event (i32.const 0) (i32.const 1) (i32.const 3) (i32.const 1) (local.get $denom) (i32.const 0) (i32.const 0) (local.get $start) (local.get $end)) (local.set $ok (i32.const 1))))
        ;; rd -> D#3 (51)
        (if (i32.and (i32.eq (local.get $b) (i32.const 114)) (i32.eq (local.get $b2) (i32.const 100)))
          (then (call $emit_event (i32.const 1) (i32.const 1) (i32.const 3) (i32.const 1) (local.get $denom) (i32.const 0) (i32.const 0) (local.get $start) (local.get $end)) (local.set $ok (i32.const 1))))
        (if (i32.eqz (local.get $ok))
          (then (call $emit_error (local.get $start) (local.get $end) (i32.const 4))))
        (local.set $i (local.get $end))
        (br $outer)
      )
    )
  )

  (func (export "tacet_project_host")
    (local $n i32) (local $i i32) (local $st i32) (local $al i32) (local $oc i32) (local $denom i32)
    (local.set $n (call $in_count))
    (local.set $i (i32.const 0))
    (block $done
      (loop $loop
        (br_if $done (i32.ge_u (local.get $i) (local.get $n)))
        (if (i32.gt_u (local.get $i) (i32.const 0)) (then (call $emit_byte (i32.const 32))))
        (call $begin_anchor (local.get $i))
        (if (call $in_rest (local.get $i))
          (then (call $emit_byte (i32.const 48)))
          (else
            (local.set $st (call $in_step (local.get $i)))
            (local.set $al (call $in_alter (local.get $i)))
            (local.set $oc (call $in_oct (local.get $i)))
            (if (i32.and (i32.eq (local.get $oc) (i32.const 2)) (i32.eq (local.get $st) (i32.const 0)))
              (then (call $emit_byte (i32.const 98)) (call $emit_byte (i32.const 100)))
              (else
                (if (i32.and (i32.eq (local.get $oc) (i32.const 2)) (i32.eq (local.get $st) (i32.const 1)))
                  (then (call $emit_byte (i32.const 115)) (call $emit_byte (i32.const 110)))
                  (else
                    (if (i32.and (i32.eq (local.get $oc) (i32.const 2)) (i32.eq (local.get $st) (i32.const 6)))
                      (then (call $emit_byte (i32.const 111)) (call $emit_byte (i32.const 104)))
                      (else
                        (if (i32.and (i32.eq (local.get $oc) (i32.const 2)) (i32.eq (local.get $st) (i32.const 5)))
                          (then (call $emit_byte (i32.const 109)) (call $emit_byte (i32.const 116)))
                          (else
                            (if (i32.and (i32.eq (local.get $oc) (i32.const 3)) (i32.eq (local.get $st) (i32.const 1)))
                              (then (call $emit_byte (i32.const 114)) (call $emit_byte (i32.const 100)))
                              (else
                                (if (i32.and (i32.eq (local.get $oc) (i32.const 3)) (i32.eq (local.get $al) (i32.const 1)))
                                  (then (call $emit_byte (i32.const 99)) (call $emit_byte (i32.const 114)))
                                  (else
                                    (if (i32.eq (local.get $oc) (i32.const 3))
                                      (then (call $emit_byte (i32.const 104)) (call $emit_byte (i32.const 116)))
                                      (else
                                        (if (i32.and (i32.eq (local.get $st) (i32.const 3)) (i32.eq (local.get $al) (i32.const 1)))
                                          (then (call $emit_byte (i32.const 104)) (call $emit_byte (i32.const 104)))
                                          (else (call $emit_byte (i32.const 108)) (call $emit_byte (i32.const 116)))
                                        )
                                      )
                                    )
                                  )
                                )
                              )
                            )
                          )
                        )
                      )
                    )
                  )
                )
              )
            )
            (local.set $denom (call $in_denom (local.get $i)))
            (if (i32.eq (local.get $denom) (i32.const 8)) (then (call $emit_byte (i32.const 95))))
            (if (i32.eq (local.get $denom) (i32.const 16)) (then (call $emit_byte (i32.const 61))))
          )
        )
        (call $end_anchor (local.get $i))
        (local.set $i (i32.add (local.get $i) (i32.const 1)))
        (br $loop)
      )
    )
  )
)"#;

pub const BUNDLED_DRUM_GRID_MANIFEST: &str = r#"id = "drum-grid-wasm"
display_name = "Drum Kit Grid (WASM)"
short_badge = "DRUMS"
"#;

fn intern_static(s: String) -> &'static str {
    static POOL: OnceLock<Mutex<HashMap<String, &'static str>>> = OnceLock::new();
    let mut map = POOL
        .get_or_init(|| Mutex::new(HashMap::new()))
        .lock()
        .unwrap();
    if let Some(&existing) = map.get(&s) {
        return existing;
    }
    let leaked: &'static str = Box::leak(s.clone().into_boxed_str());
    map.insert(s, leaked);
    leaked
}

#[derive(Debug, Clone, Deserialize)]
pub struct WasmPluginManifest {
    pub id: String,
    pub display_name: String,
    pub short_badge: String,
    #[serde(default)]
    pub chords: bool,
}

#[derive(Debug, Clone)]
struct InputEventSnapshot {
    id: EventId,
    is_rest: bool,
    step: i32,
    alter: i32,
    octave: i32,
    denom: i32,
    dots: i32,
    tie: bool,
}

#[derive(Default)]
struct HostState {
    source_bytes: Vec<u8>,
    key_fifths: i32,
    time_num: i32,
    time_den: i32,
    input_events: Vec<InputEventSnapshot>,
    emitted_events: Vec<DraftEvent>,
    span_map: Vec<(Range<usize>, usize)>,
    diagnostics: Vec<DialectDiagnostic>,
    output_bytes: Vec<u8>,
    open_anchor_start: HashMap<i32, usize>,
    token_anchors: Vec<(Range<usize>, EventId)>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct JsonParseRequest {
    source: String,
    key_fifths: i8,
    time_num: u8,
    time_den: u8,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct JsonDraftEvent {
    step: i32,
    alter: i8,
    octave: i8,
    numer: u32,
    denom: u32,
    #[serde(default)]
    dots: u8,
    #[serde(default)]
    tie: bool,
    span_start: usize,
    span_end: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct JsonParseResponse {
    events: Vec<JsonDraftEvent>,
    #[serde(default)]
    errors: Vec<String>,
}

/// Returns the default user directory scanned for third-party `.wasm` / `.wat` authoring plugins.
pub fn default_plugin_dir() -> Option<PathBuf> {
    #[cfg(target_os = "macos")]
    {
        let home = std::env::var_os("HOME").map(PathBuf::from)?;
        Some(
            home.join("Library")
                .join("Application Support")
                .join("Tacet")
                .join("dialects"),
        )
    }
    #[cfg(target_os = "windows")]
    {
        if let Some(appdata) = std::env::var_os("APPDATA").map(PathBuf::from) {
            return Some(appdata.join("Tacet").join("dialects"));
        }
        let home = std::env::var_os("USERPROFILE").map(PathBuf::from)?;
        Some(home.join(".tacet").join("dialects"))
    }
    #[cfg(all(not(target_os = "macos"), not(target_os = "windows")))]
    {
        if let Some(xdg) = std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from) {
            return Some(xdg.join("tacet").join("dialects"));
        }
        let home = std::env::var_os("HOME").map(PathBuf::from)?;
        Some(home.join(".config").join("tacet").join("dialects"))
    }
}

/// Seeds all bundled reference `.wat` dialect plugins into `dir` if missing.
pub fn seed_default_plugins_in_dir(dir: &Path) -> std::io::Result<()> {
    fs::create_dir_all(dir)?;
    for (stem, wat, manifest) in [
        ("fixed-do", BUNDLED_FIXED_DO_WAT, BUNDLED_FIXED_DO_MANIFEST),
        (
            "guitar-tab",
            BUNDLED_GUITAR_TAB_WAT,
            BUNDLED_GUITAR_TAB_MANIFEST,
        ),
        (
            "drum-grid",
            BUNDLED_DRUM_GRID_WAT,
            BUNDLED_DRUM_GRID_MANIFEST,
        ),
    ] {
        let wat_path = dir.join(format!("{stem}.wat"));
        let toml_path = dir.join(format!("{stem}.toml"));
        if !wat_path.exists() {
            fs::write(wat_path, wat)?;
        }
        if !toml_path.exists() {
            fs::write(toml_path, manifest)?;
        }
    }
    Ok(())
}

/// Sandboxed `wasmi` WebAssembly plugin implementing `TextDialect`.
pub struct WasmDialectPlugin {
    engine: Engine,
    module: Module,
    caps: DialectCapabilities,
}

impl WasmDialectPlugin {
    /// Compiles a `.wasm` binary or `.wat` text buffer into a sandboxed dialect plugin.
    pub fn from_bytes(bytes: &[u8], manifest: WasmPluginManifest) -> Result<Self, String> {
        let mut cfg = Config::default();
        cfg.consume_fuel(true);
        let engine = Engine::new(&cfg);
        let module = Module::new(&engine, bytes)
            .map_err(|e| format!("failed to compile WASM dialect '{}': {e}", manifest.id))?;

        let mut target_lens = LensMask::PITCH_AND_RHYTHM | LensMask::TIES_AND_SLURS;
        if manifest.chords {
            target_lens |= LensMask::CHORD_SYMBOLS;
        }
        let caps = DialectCapabilities {
            id: intern_static(manifest.id),
            display_name: intern_static(manifest.display_name),
            short_badge: intern_static(manifest.short_badge),
            target_lens,
            supports_downstream_compensation: false,
        };
        Ok(Self {
            engine,
            module,
            caps,
        })
    }

    /// Instantiates the bundled real WebAssembly `fixed-do-wasm` plugin.
    pub fn bundled_fixed_do() -> Result<Self, String> {
        let manifest: WasmPluginManifest =
            toml::from_str(BUNDLED_FIXED_DO_MANIFEST).map_err(|e| e.to_string())?;
        Self::from_bytes(BUNDLED_FIXED_DO_WAT.as_bytes(), manifest)
    }

    /// Instantiates the bundled real WebAssembly `guitar-tab-wasm` plugin.
    pub fn bundled_guitar_tab() -> Result<Self, String> {
        let manifest: WasmPluginManifest =
            toml::from_str(BUNDLED_GUITAR_TAB_MANIFEST).map_err(|e| e.to_string())?;
        Self::from_bytes(BUNDLED_GUITAR_TAB_WAT.as_bytes(), manifest)
    }

    /// Instantiates the bundled real WebAssembly `drum-grid-wasm` plugin.
    pub fn bundled_drum_grid() -> Result<Self, String> {
        let manifest: WasmPluginManifest =
            toml::from_str(BUNDLED_DRUM_GRID_MANIFEST).map_err(|e| e.to_string())?;
        Self::from_bytes(BUNDLED_DRUM_GRID_WAT.as_bytes(), manifest)
    }

    /// Loads a plugin from disk (reading companion `<stem>.toml` manifest if present).
    pub fn from_path(path: &Path) -> Result<Self, String> {
        let bytes = fs::read(path)
            .map_err(|e| format!("failed to read WASM plugin {}: {e}", path.display()))?;
        let manifest_path = path.with_extension("toml");
        let manifest = if let Ok(raw) = fs::read_to_string(&manifest_path) {
            toml::from_str::<WasmPluginManifest>(&raw)
                .map_err(|e| format!("invalid manifest {}: {e}", manifest_path.display()))?
        } else {
            let stem = path
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("wasm-dialect");
            WasmPluginManifest {
                id: format!("wasm-{stem}"),
                display_name: format!("{stem} (WASM)"),
                short_badge: "WASM".to_owned(),
                chords: false,
            }
        };
        Self::from_bytes(&bytes, manifest)
    }

    fn build_linker(&self) -> Result<Linker<HostState>, String> {
        let mut linker = Linker::<HostState>::new(&self.engine);
        linker
            .func_wrap(
                "tacet_host",
                "source_len",
                |caller: Caller<'_, HostState>| caller.data().source_bytes.len() as i32,
            )
            .map_err(|e| e.to_string())?;
        linker
            .func_wrap(
                "tacet_host",
                "read_source_byte",
                |caller: Caller<'_, HostState>, idx: i32| -> i32 {
                    caller
                        .data()
                        .source_bytes
                        .get(idx as usize)
                        .copied()
                        .map(i32::from)
                        .unwrap_or(-1)
                },
            )
            .map_err(|e| e.to_string())?;
        linker
            .func_wrap(
                "tacet_host",
                "active_key_fifths",
                |caller: Caller<'_, HostState>| caller.data().key_fifths,
            )
            .map_err(|e| e.to_string())?;
        linker
            .func_wrap("tacet_host", "time_num", |caller: Caller<'_, HostState>| {
                caller.data().time_num
            })
            .map_err(|e| e.to_string())?;
        linker
            .func_wrap("tacet_host", "time_den", |caller: Caller<'_, HostState>| {
                caller.data().time_den
            })
            .map_err(|e| e.to_string())?;
        linker
            .func_wrap(
                "tacet_host",
                "emit_event",
                |mut caller: Caller<'_, HostState>,
                 step: i32,
                 alter: i32,
                 octave: i32,
                 numer: i32,
                 denom: i32,
                 dots: i32,
                 tie: i32,
                 span_start: i32,
                 span_end: i32| {
                    let st = caller.data_mut();
                    let kind = if step < 0 {
                        EventKind::Rest
                    } else {
                        let dstep = DiatonicStep::from_euclid(step);
                        let pitch =
                            Pitch::new(dstep, alter.clamp(-2, 2) as i8, octave.clamp(0, 8) as i8);
                        EventKind::Note(NoteData::new(pitch))
                    };
                    let dur = Ratio::new(numer.max(1) as u32, denom.max(1) as u32);
                    let s0 = (span_start.max(0) as usize).min(st.source_bytes.len());
                    let s1 = (span_end.max(span_start) as usize).min(st.source_bytes.len());
                    let idx = st.emitted_events.len();
                    st.span_map.push((s0..s1, idx));
                    st.emitted_events.push(DraftEvent {
                        duration: dur,
                        dots: dots.clamp(0, 2) as u8,
                        kind,
                        tie_to_next: tie != 0,
                        slur: SlurRole::None,
                        articulations: None,
                        ornaments: None,
                        grace_notes: None,
                        dynamic: None,
                        source_span: s0..s1,
                    });
                },
            )
            .map_err(|e| e.to_string())?;
        linker
            .func_wrap(
                "tacet_host",
                "extend_last_event_quarter",
                |mut caller: Caller<'_, HostState>, span_end: i32| {
                    let st = caller.data_mut();
                    let max_len = st.source_bytes.len();
                    if let Some(last) = st.emitted_events.last_mut() {
                        last.duration += quarter();
                        last.dots = decompose_duration(last.duration)
                            .map(|(_, d)| d)
                            .unwrap_or(0);
                        let clamped = (span_end.max(0) as usize).min(max_len);
                        last.source_span.end = clamped;
                        if let Some((sp, _)) = st.span_map.last_mut() {
                            sp.end = clamped;
                        }
                    } else {
                        let clamped = (span_end.max(0) as usize).min(max_len);
                        st.diagnostics.push(DialectDiagnostic::new(
                            0..clamped,
                            DiagnosticSeverity::Error,
                            DiagnosticKind::SustainDashWithoutNote,
                        ));
                    }
                },
            )
            .map_err(|e| e.to_string())?;
        linker
            .func_wrap(
                "tacet_host",
                "emit_error",
                |mut caller: Caller<'_, HostState>, span_start: i32, span_end: i32, code: i32| {
                    let st = caller.data_mut();
                    let s0 = (span_start.max(0) as usize).min(st.source_bytes.len());
                    let s1 = (span_end.max(span_start) as usize).min(st.source_bytes.len());
                    let tok = String::from_utf8_lossy(&st.source_bytes[s0..s1]).into_owned();
                    let kind = match code {
                        1 => DiagnosticKind::ExpectedJianpuDegree { token: tok },
                        2 => DiagnosticKind::InvalidJianpuDegree {
                            ch: tok.chars().next().unwrap_or('?'),
                        },
                        _ => DiagnosticKind::Custom(format!("plugin error #{code}: '{tok}'")),
                    };
                    st.diagnostics.push(DialectDiagnostic::new(
                        s0..s1,
                        DiagnosticSeverity::Error,
                        kind,
                    ));
                },
            )
            .map_err(|e| e.to_string())?;
        linker
            .func_wrap(
                "tacet_host",
                "input_event_count",
                |caller: Caller<'_, HostState>| caller.data().input_events.len() as i32,
            )
            .map_err(|e| e.to_string())?;
        linker
            .func_wrap(
                "tacet_host",
                "input_event_is_rest",
                |caller: Caller<'_, HostState>, idx: i32| {
                    caller
                        .data()
                        .input_events
                        .get(idx as usize)
                        .map(|e| i32::from(e.is_rest))
                        .unwrap_or(1)
                },
            )
            .map_err(|e| e.to_string())?;
        linker
            .func_wrap(
                "tacet_host",
                "input_event_step",
                |caller: Caller<'_, HostState>, idx: i32| {
                    caller
                        .data()
                        .input_events
                        .get(idx as usize)
                        .map(|e| e.step)
                        .unwrap_or(0)
                },
            )
            .map_err(|e| e.to_string())?;
        linker
            .func_wrap(
                "tacet_host",
                "input_event_alter",
                |caller: Caller<'_, HostState>, idx: i32| {
                    caller
                        .data()
                        .input_events
                        .get(idx as usize)
                        .map(|e| e.alter)
                        .unwrap_or(0)
                },
            )
            .map_err(|e| e.to_string())?;
        linker
            .func_wrap(
                "tacet_host",
                "input_event_octave",
                |caller: Caller<'_, HostState>, idx: i32| {
                    caller
                        .data()
                        .input_events
                        .get(idx as usize)
                        .map(|e| e.octave)
                        .unwrap_or(4)
                },
            )
            .map_err(|e| e.to_string())?;
        linker
            .func_wrap(
                "tacet_host",
                "input_event_denom",
                |caller: Caller<'_, HostState>, idx: i32| {
                    caller
                        .data()
                        .input_events
                        .get(idx as usize)
                        .map(|e| e.denom)
                        .unwrap_or(4)
                },
            )
            .map_err(|e| e.to_string())?;
        linker
            .func_wrap(
                "tacet_host",
                "input_event_dots",
                |caller: Caller<'_, HostState>, idx: i32| {
                    caller
                        .data()
                        .input_events
                        .get(idx as usize)
                        .map(|e| e.dots)
                        .unwrap_or(0)
                },
            )
            .map_err(|e| e.to_string())?;
        linker
            .func_wrap(
                "tacet_host",
                "input_event_tie",
                |caller: Caller<'_, HostState>, idx: i32| {
                    caller
                        .data()
                        .input_events
                        .get(idx as usize)
                        .map(|e| i32::from(e.tie))
                        .unwrap_or(0)
                },
            )
            .map_err(|e| e.to_string())?;
        linker
            .func_wrap(
                "tacet_host",
                "begin_token_anchor",
                |mut caller: Caller<'_, HostState>, event_idx: i32| {
                    let st = caller.data_mut();
                    let pos = st.output_bytes.len();
                    st.open_anchor_start.insert(event_idx, pos);
                },
            )
            .map_err(|e| e.to_string())?;
        linker
            .func_wrap(
                "tacet_host",
                "end_token_anchor",
                |mut caller: Caller<'_, HostState>, event_idx: i32| {
                    let st = caller.data_mut();
                    let end = st.output_bytes.len();
                    if let Some(start) = st.open_anchor_start.remove(&event_idx) {
                        if let Some(ev) = st.input_events.get(event_idx as usize) {
                            st.token_anchors.push((start..end, ev.id));
                        }
                    }
                },
            )
            .map_err(|e| e.to_string())?;
        linker
            .func_wrap(
                "tacet_host",
                "emit_output_byte",
                |mut caller: Caller<'_, HostState>, byte: i32| {
                    let st = caller.data_mut();
                    if st.output_bytes.len() < 4096 {
                        st.output_bytes.push(byte as u8);
                    }
                },
            )
            .map_err(|e| e.to_string())?;
        Ok(linker)
    }

    fn trap_diagnostic(&self, source_len: usize, err: wasmi::Error) -> DialectDiagnostic {
        let msg = err.to_string();
        let kind = if msg.to_ascii_lowercase().contains("fuel") {
            DiagnosticKind::WasmPluginFuelExhausted {
                plugin: self.caps.id.to_owned(),
            }
        } else {
            DiagnosticKind::WasmPluginTrap {
                plugin: self.caps.id.to_owned(),
                reason: msg,
            }
        };
        DialectDiagnostic::new(0..source_len, DiagnosticSeverity::Error, kind)
    }
}

impl TextDialect for WasmDialectPlugin {
    fn capabilities(&self) -> DialectCapabilities {
        self.caps
    }

    fn project_measure(
        &self,
        _ctx: &DialectContext,
        measure: &Measure,
        doc: &ScoreDocument,
        voice_idx: usize,
    ) -> ProjectedText {
        let mut input_events = Vec::new();
        if let Some(voice) = measure.voices.get(voice_idx) {
            for &ev_id in &voice.events {
                if let Some(ev) = doc.events.get(ev_id) {
                    let (denom, dots) = decompose_duration(ev.duration).unwrap_or((4, ev.dots));
                    match ev.kind.primary_pitch() {
                        Some(p) => input_events.push(InputEventSnapshot {
                            id: ev_id,
                            is_rest: false,
                            step: p.step as i32,
                            alter: i32::from(p.alter),
                            octave: i32::from(p.octave),
                            denom: denom as i32,
                            dots: i32::from(dots),
                            tie: ev.tie_to_next,
                        }),
                        None => input_events.push(InputEventSnapshot {
                            id: ev_id,
                            is_rest: true,
                            step: -1,
                            alter: 0,
                            octave: 4,
                            denom: denom as i32,
                            dots: i32::from(dots),
                            tie: false,
                        }),
                    }
                }
            }
        }

        let state = HostState {
            input_events,
            ..Default::default()
        };
        let mut store = Store::new(&self.engine, state);
        if store.set_fuel(MAX_PLUGIN_FUEL).is_err() {
            return ProjectedText {
                text: String::new(),
                token_anchors: Vec::new(),
            };
        }
        let Ok(linker) = self.build_linker() else {
            return ProjectedText {
                text: String::new(),
                token_anchors: Vec::new(),
            };
        };
        let Ok(instance) = linker.instantiate_and_start(&mut store, &self.module) else {
            return ProjectedText {
                text: String::new(),
                token_anchors: Vec::new(),
            };
        };

        if let Ok(func) = instance.get_typed_func::<(), ()>(&store, "tacet_project_host") {
            let _ = func.call(&mut store, ());
            let st = store.data();
            return ProjectedText {
                text: String::from_utf8_lossy(&st.output_bytes).into_owned(),
                token_anchors: st.token_anchors.clone(),
            };
        }

        ProjectedText {
            text: String::new(),
            token_anchors: Vec::new(),
        }
    }

    fn parse_measure(&self, ctx: &DialectContext, source: &str) -> DialectParseOutput {
        let state = HostState {
            source_bytes: source.as_bytes().to_vec(),
            key_fifths: i32::from(ctx.active_key.fifths),
            time_num: i32::from(ctx.active_time.num),
            time_den: i32::from(ctx.active_time.den),
            ..Default::default()
        };
        let mut store = Store::new(&self.engine, state);
        if let Err(err) = store.set_fuel(MAX_PLUGIN_FUEL) {
            return DialectParseOutput {
                diagnostics: vec![self.trap_diagnostic(source.len(), err)],
                ..Default::default()
            };
        }
        let linker = match self.build_linker() {
            Ok(l) => l,
            Err(e) => {
                return DialectParseOutput {
                    diagnostics: vec![DialectDiagnostic::new(
                        0..source.len(),
                        DiagnosticSeverity::Error,
                        DiagnosticKind::WasmPluginTrap {
                            plugin: self.caps.id.to_owned(),
                            reason: e,
                        },
                    )],
                    ..Default::default()
                };
            }
        };
        let instance = match linker.instantiate_and_start(&mut store, &self.module) {
            Ok(i) => i,
            Err(err) => {
                return DialectParseOutput {
                    diagnostics: vec![self.trap_diagnostic(source.len(), err)],
                    ..Default::default()
                };
            }
        };

        // ABI 1: Zero-alloc host-import ABI
        if let Ok(func) = instance.get_typed_func::<(), ()>(&store, "tacet_parse_host") {
            if let Err(err) = func.call(&mut store, ()) {
                return DialectParseOutput {
                    diagnostics: vec![self.trap_diagnostic(source.len(), err)],
                    ..Default::default()
                };
            }
            let st = store.data();
            let events = st.emitted_events.clone();
            let total_duration = events.iter().map(|e| e.duration).sum();
            let mut diagnostics = st.diagnostics.clone();
            if let Some(m_diag) =
                compute_meter_diagnostic(total_duration, ctx.active_time, source.len())
            {
                diagnostics.push(m_diag);
            }
            return DialectParseOutput {
                events,
                chords: None,
                repeat: None,
                attributes_change: None,
                is_pickup: None,
                navigation: None,
                span_map: st.span_map.clone(),
                total_duration,
                diagnostics,
            };
        }

        // ABI 2: Linear-memory JSON ABI
        if let (Some(mem), Ok(alloc_fn), Ok(parse_fn)) = (
            instance.get_memory(&store, "memory"),
            instance.get_typed_func::<i32, i32>(&store, "tacet_alloc"),
            instance.get_typed_func::<(i32, i32), i64>(&store, "tacet_parse_measure"),
        ) {
            let req = serde_json::to_vec(&JsonParseRequest {
                source: source.to_owned(),
                key_fifths: ctx.active_key.fifths,
                time_num: ctx.active_time.num,
                time_den: ctx.active_time.den,
            })
            .unwrap_or_default();
            if let Ok(ptr) = alloc_fn.call(&mut store, req.len() as i32) {
                if mem.write(&mut store, ptr as usize, &req).is_ok() {
                    match parse_fn.call(&mut store, (ptr, req.len() as i32)) {
                        Ok(packed) => {
                            let r_ptr = ((packed as u64) >> 32) as usize;
                            let r_len = ((packed as u64) & 0xFFFF_FFFF) as usize;
                            let mut buf = vec![0u8; r_len.min(64 * 1024)];
                            if mem.read(&store, r_ptr, &mut buf).is_ok() {
                                if let Ok(resp) = serde_json::from_slice::<JsonParseResponse>(&buf)
                                {
                                    let mut events = Vec::with_capacity(resp.events.len());
                                    let mut span_map = Vec::with_capacity(resp.events.len());
                                    for je in resp.events {
                                        let kind = if je.step < 0 {
                                            EventKind::Rest
                                        } else {
                                            EventKind::Note(NoteData::new(Pitch::new(
                                                DiatonicStep::from_euclid(je.step),
                                                je.alter.clamp(-2, 2),
                                                je.octave.clamp(0, 8),
                                            )))
                                        };
                                        let span = je.span_start.min(source.len())
                                            ..je.span_end.min(source.len());
                                        let idx = events.len();
                                        span_map.push((span.clone(), idx));
                                        events.push(DraftEvent {
                                            duration: Ratio::new(je.numer.max(1), je.denom.max(1)),
                                            dots: je.dots.min(2),
                                            kind,
                                            tie_to_next: je.tie,
                                            slur: SlurRole::None,
                                            articulations: None,
                                            ornaments: None,
                                            grace_notes: None,
                                            dynamic: None,
                                            source_span: span,
                                        });
                                    }
                                    let total_duration = events.iter().map(|e| e.duration).sum();
                                    let mut diagnostics: Vec<DialectDiagnostic> = resp
                                        .errors
                                        .into_iter()
                                        .map(|m| {
                                            DialectDiagnostic::new(
                                                0..source.len(),
                                                DiagnosticSeverity::Error,
                                                DiagnosticKind::Custom(m),
                                            )
                                        })
                                        .collect();
                                    if let Some(m_diag) = compute_meter_diagnostic(
                                        total_duration,
                                        ctx.active_time,
                                        source.len(),
                                    ) {
                                        diagnostics.push(m_diag);
                                    }
                                    return DialectParseOutput {
                                        events,
                                        chords: None,
                                        repeat: None,
                                        attributes_change: None,
                                        is_pickup: None,
                                        navigation: None,
                                        span_map,
                                        total_duration,
                                        diagnostics,
                                    };
                                }
                            }
                        }
                        Err(err) => {
                            return DialectParseOutput {
                                diagnostics: vec![self.trap_diagnostic(source.len(), err)],
                                ..Default::default()
                            };
                        }
                    }
                }
            }
        }

        DialectParseOutput {
            diagnostics: vec![DialectDiagnostic::new(
                0..source.len(),
                DiagnosticSeverity::Error,
                DiagnosticKind::WasmPluginTrap {
                    plugin: self.caps.id.to_owned(),
                    reason: "missing supported parse export".to_owned(),
                },
            )],
            ..Default::default()
        }
    }
}
