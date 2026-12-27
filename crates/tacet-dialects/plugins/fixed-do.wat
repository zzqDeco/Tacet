(module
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
)