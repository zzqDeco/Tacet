(module
  (import "tacet_host" "source_len" (func $source_len (result i32)))
  (import "tacet_host" "read_source_byte" (func $read_byte (param i32) (result i32)))
  (import "tacet_host" "emit_event" (func $emit_event (param i32 i32 i32 i32 i32 i32 i32 i32 i32)))
  (import "tacet_host" "emit_fretted_event" (func $emit_fretted (param i32 i32 i32 i32 i32 i32 i32 i32)))
  (import "tacet_host" "append_chord_note" (func $append_chord (param i32 i32 i32 i32 i32 i32)))
  (import "tacet_host" "set_last_note_technique" (func $set_tech (param i32 i32)))
  (import "tacet_host" "emit_error" (func $emit_error (param i32 i32 i32)))
  (import "tacet_host" "input_event_count" (func $in_count (result i32)))
  (import "tacet_host" "input_event_is_rest" (func $in_rest (param i32) (result i32)))
  (import "tacet_host" "input_event_denom" (func $in_denom (param i32) (result i32)))
  (import "tacet_host" "input_event_dots" (func $in_dots (param i32) (result i32)))
  (import "tacet_host" "input_event_tie" (func $in_tie (param i32) (result i32)))
  (import "tacet_host" "input_event_note_count" (func $in_note_count (param i32) (result i32)))
  (import "tacet_host" "input_note_step" (func $in_n_step (param i32 i32) (result i32)))
  (import "tacet_host" "input_note_alter" (func $in_n_alter (param i32 i32) (result i32)))
  (import "tacet_host" "input_note_octave" (func $in_n_oct (param i32 i32) (result i32)))
  (import "tacet_host" "input_note_string" (func $in_n_str (param i32 i32) (result i32)))
  (import "tacet_host" "input_note_fret" (func $in_n_fret (param i32 i32) (result i32)))
  (import "tacet_host" "input_note_tech_bits" (func $in_n_tech (param i32 i32) (result i32)))
  (import "tacet_host" "input_note_bend_q" (func $in_n_bend (param i32 i32) (result i32)))
  (import "tacet_host" "begin_token_anchor" (func $begin_anchor (param i32)))
  (import "tacet_host" "end_token_anchor" (func $end_anchor (param i32)))
  (import "tacet_host" "emit_output_byte" (func $emit_byte (param i32)))

  (func $open_midi (param $s i32) (result i32)
    (if (i32.eq (local.get $s) (i32.const 1)) (then (return (i32.const 64))))
    (if (i32.eq (local.get $s) (i32.const 2)) (then (return (i32.const 59))))
    (if (i32.eq (local.get $s) (i32.const 3)) (then (return (i32.const 55))))
    (if (i32.eq (local.get $s) (i32.const 4)) (then (return (i32.const 50))))
    (if (i32.eq (local.get $s) (i32.const 5)) (then (return (i32.const 45))))
    (i32.const 40)
  )

  (func $map_string (param $b i32) (result i32)
    ;; '1'..'8' (49..56)
    (if (i32.and (i32.ge_u (local.get $b) (i32.const 49)) (i32.le_u (local.get $b) (i32.const 56)))
      (then (return (i32.sub (local.get $b) (i32.const 48)))))
    (if (i32.eq (local.get $b) (i32.const 101)) (then (return (i32.const 1)))) ;; e
    (if (i32.eq (local.get $b) (i32.const 98))  (then (return (i32.const 2)))) ;; b
    (if (i32.eq (local.get $b) (i32.const 103)) (then (return (i32.const 3)))) ;; g
    (if (i32.eq (local.get $b) (i32.const 100)) (then (return (i32.const 4)))) ;; d
    (if (i32.eq (local.get $b) (i32.const 97))  (then (return (i32.const 5)))) ;; a
    (if (i32.eq (local.get $b) (i32.const 69))  (then (return (i32.const 6)))) ;; E
    (i32.const 0)
  )

  ;; Emits a rest with exact rational duration accounting for dots.
  (func $emit_rest (param $denom i32) (param $dots i32) (param $s i32) (param $e i32)
    (local $num i32) (local $den i32)
    (local.set $num (i32.const 1))
    (local.set $den (local.get $denom))
    (if (i32.eq (local.get $dots) (i32.const 1))
      (then (local.set $num (i32.const 3)) (local.set $den (i32.mul (local.get $denom) (i32.const 2)))))
    (if (i32.ge_u (local.get $dots) (i32.const 2))
      (then (local.set $num (i32.const 7)) (local.set $den (i32.mul (local.get $denom) (i32.const 4)))))
    (call $emit_event (i32.const -1) (i32.const 0) (i32.const 4) (local.get $num) (local.get $den) (local.get $dots) (i32.const 0) (local.get $s) (local.get $e))
  )

  ;; Scans trailing rhythm modifiers from [pos..end) and returns packed (denom | dots<<8 | tie<<16).
  (func $scan_modifiers (param $pos i32) (param $end i32) (result i32)
    (local $i i32) (local $b i32) (local $b2 i32) (local $denom i32) (local $dots i32) (local $tie i32)
    (local.set $i (local.get $pos))
    (local.set $denom (i32.const 4))
    (local.set $dots (i32.const 0))
    (local.set $tie (i32.const 0))
    (block $m_done
      (loop $m_loop
        (br_if $m_done (i32.ge_u (local.get $i) (local.get $end)))
        (local.set $b (call $read_byte (local.get $i)))
        ;; '_' -> 8th, '__' -> 16th
        (if (i32.eq (local.get $b) (i32.const 95))
          (then
            (if (i32.eq (local.get $denom) (i32.const 4))
              (then (local.set $denom (i32.const 8)))
              (else (local.set $denom (i32.const 16))))))
        ;; '=' -> 16th
        (if (i32.eq (local.get $b) (i32.const 61)) (then (local.set $denom (i32.const 16))))
        ;; '/1', '/2', '/4', '/8', '/16'
        (if (i32.eq (local.get $b) (i32.const 47))
          (then
            (local.set $i (i32.add (local.get $i) (i32.const 1)))
            (if (i32.lt_u (local.get $i) (local.get $end))
              (then
                (local.set $b2 (call $read_byte (local.get $i)))
                (if (i32.eq (local.get $b2) (i32.const 49))
                  (then
                    (if (i32.and (i32.lt_u (i32.add (local.get $i) (i32.const 1)) (local.get $end))
                                 (i32.eq (call $read_byte (i32.add (local.get $i) (i32.const 1))) (i32.const 54)))
                      (then (local.set $denom (i32.const 16)) (local.set $i (i32.add (local.get $i) (i32.const 1))))
                      (else (local.set $denom (i32.const 1))))))
                (if (i32.eq (local.get $b2) (i32.const 50)) (then (local.set $denom (i32.const 2))))
                (if (i32.eq (local.get $b2) (i32.const 52)) (then (local.set $denom (i32.const 4))))
                (if (i32.eq (local.get $b2) (i32.const 56)) (then (local.set $denom (i32.const 8))))
              ))))
        ;; '.' -> dot
        (if (i32.eq (local.get $b) (i32.const 46)) (then (local.set $dots (i32.add (local.get $dots) (i32.const 1)))))
        ;; '~' -> tie
        (if (i32.eq (local.get $b) (i32.const 126)) (then (local.set $tie (i32.const 1))))
        (local.set $i (i32.add (local.get $i) (i32.const 1)))
        (br $m_loop)
      )
    )
    (i32.or (local.get $denom)
      (i32.or (i32.shl (local.get $dots) (i32.const 8))
              (i32.shl (local.get $tie) (i32.const 16))))
  )

  ;; Finds the byte index where trailing rhythm modifiers begin inside [start..end).
  (func $find_mod_start (param $start i32) (param $end i32) (result i32)
    (local $i i32) (local $b i32)
    (local.set $i (local.get $start))
    (block $done
      (loop $scan
        (br_if $done (i32.ge_u (local.get $i) (local.get $end)))
        (local.set $b (call $read_byte (local.get $i)))
        (if (i32.or (i32.eq (local.get $b) (i32.const 95))
            (i32.or (i32.eq (local.get $b) (i32.const 61))
            (i32.or (i32.eq (local.get $b) (i32.const 47))
            (i32.or (i32.eq (local.get $b) (i32.const 46))
                    (i32.eq (local.get $b) (i32.const 126))))))
          (then (return (local.get $i))))
        (local.set $i (i32.add (local.get $i) (i32.const 1)))
        (br $scan)
      )
    )
    (local.get $end)
  )

  (func (export "tacet_parse_host")
    (local $len i32) (local $i i32) (local $b i32) (local $start i32) (local $end i32)
    (local $mod_pos i32) (local $packed i32) (local $denom i32) (local $dots i32) (local $tie i32)
    (local $cur i32) (local $str i32) (local $fret i32) (local $emitted i32)
    (local $tech i32) (local $bend_q i32) (local $nb i32)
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
        (local.set $mod_pos (call $find_mod_start (local.get $start) (local.get $end)))
        (local.set $packed (call $scan_modifiers (local.get $mod_pos) (local.get $end)))
        (local.set $denom (i32.and (local.get $packed) (i32.const 255)))
        (local.set $dots (i32.and (i32.shr_u (local.get $packed) (i32.const 8)) (i32.const 255)))
        (local.set $tie (i32.and (i32.shr_u (local.get $packed) (i32.const 16)) (i32.const 255)))

        (local.set $b (call $read_byte (local.get $start)))
        ;; Rest '0'
        (if (i32.eq (local.get $b) (i32.const 48))
          (then
            (call $emit_rest (local.get $denom) (local.get $dots) (local.get $start) (local.get $end))
            (local.set $i (local.get $end))
            (br $outer)
          )
        )

        ;; Parse one or more '+'-separated `string:fret[tech]` entries in [start..mod_pos)
        (local.set $cur (local.get $start))
        (local.set $emitted (i32.const 0))
        (block $chord_done
          (loop $chord_loop
            (br_if $chord_done (i32.ge_u (local.get $cur) (local.get $mod_pos)))
            (local.set $str (call $map_string (call $read_byte (local.get $cur))))
            (if (i32.eq (local.get $str) (i32.const 0))
              (then
                (call $emit_error (local.get $start) (local.get $end) (i32.const 3))
                (br $chord_done)
              )
            )
            (local.set $cur (i32.add (local.get $cur) (i32.const 1)))
            ;; Skip optional ':' separator
            (if (i32.and (i32.lt_u (local.get $cur) (local.get $mod_pos))
                         (i32.eq (call $read_byte (local.get $cur)) (i32.const 58)))
              (then (local.set $cur (i32.add (local.get $cur) (i32.const 1)))))

            (local.set $fret (i32.const 0))
            (local.set $tech (i32.const 0))
            (local.set $bend_q (i32.const 0))

            ;; Optional harmonic '<' (60), ghost note '(' (40), or dead note 'x'/'X' (120/88)
            (if (i32.lt_u (local.get $cur) (local.get $mod_pos))
              (then
                (local.set $b (call $read_byte (local.get $cur)))
                (if (i32.eq (local.get $b) (i32.const 60))
                  (then
                    (local.set $tech (i32.or (local.get $tech) (i32.const 2)))
                    (local.set $cur (i32.add (local.get $cur) (i32.const 1)))
                  )
                )
                (if (i32.eq (local.get $b) (i32.const 40))
                  (then
                    (local.set $tech (i32.or (local.get $tech) (i32.const 1024)))
                    (local.set $cur (i32.add (local.get $cur) (i32.const 1)))
                  )
                )
                (if (i32.or (i32.eq (local.get $b) (i32.const 120)) (i32.eq (local.get $b) (i32.const 88)))
                  (then
                    (local.set $tech (i32.or (local.get $tech) (i32.const 1)))
                    (local.set $cur (i32.add (local.get $cur) (i32.const 1)))
                  )
                )
              )
            )

            ;; Parse fret digits 0..29
            (block $f_done
              (loop $f_loop
                (br_if $f_done (i32.ge_u (local.get $cur) (local.get $mod_pos)))
                (local.set $b (call $read_byte (local.get $cur)))
                (br_if $f_done (i32.or (i32.lt_u (local.get $b) (i32.const 48)) (i32.gt_u (local.get $b) (i32.const 57))))
                (local.set $fret (i32.add (i32.mul (local.get $fret) (i32.const 10)) (i32.sub (local.get $b) (i32.const 48))))
                (local.set $cur (i32.add (local.get $cur) (i32.const 1)))
                (br $f_loop)
              )
            )

            ;; Skip closing harmonic '>' (62) or ghost ')' (41)
            (if (i32.and (i32.lt_u (local.get $cur) (local.get $mod_pos))
                         (i32.or (i32.eq (call $read_byte (local.get $cur)) (i32.const 62))
                                 (i32.eq (call $read_byte (local.get $cur)) (i32.const 41))))
              (then (local.set $cur (i32.add (local.get $cur) (i32.const 1)))))

            ;; Parse optional note technique suffixes before '+' or rhythm mods:
            ;; b[r]<q> (bend), s/su (slide up), \/sd (slide down), h (hammer/pull), m (palm mute), x (dead)
            (block $t_done
              (loop $t_loop
                (br_if $t_done (i32.ge_u (local.get $cur) (local.get $mod_pos)))
                (local.set $b (call $read_byte (local.get $cur)))
                (br_if $t_done (i32.eq (local.get $b) (i32.const 43))) ;; '+'
                ;; 'b' (98) -> bend
                (if (i32.eq (local.get $b) (i32.const 98))
                  (then
                    (local.set $cur (i32.add (local.get $cur) (i32.const 1)))
                    (if (i32.and (i32.lt_u (local.get $cur) (local.get $mod_pos))
                                 (i32.eq (call $read_byte (local.get $cur)) (i32.const 114))) ;; 'r'
                      (then
                        (local.set $tech (i32.or (local.get $tech) (i32.const 64)))
                        (local.set $cur (i32.add (local.get $cur) (i32.const 1)))
                      )
                    )
                    (local.set $bend_q (i32.const 0))
                    (block $bq_done
                      (loop $bq_loop
                        (br_if $bq_done (i32.ge_u (local.get $cur) (local.get $mod_pos)))
                        (local.set $nb (call $read_byte (local.get $cur)))
                        (br_if $bq_done (i32.or (i32.lt_u (local.get $nb) (i32.const 48)) (i32.gt_u (local.get $nb) (i32.const 57))))
                        (local.set $bend_q (i32.add (i32.mul (local.get $bend_q) (i32.const 10)) (i32.sub (local.get $nb) (i32.const 48))))
                        (local.set $cur (i32.add (local.get $cur) (i32.const 1)))
                        (br $bq_loop)
                      )
                    )
                    (if (i32.eqz (local.get $bend_q)) (then (local.set $bend_q (i32.const 4))))
                    (br $t_loop)
                  )
                )
                ;; 's' (115) -> slide up (or 'sd' slide down)
                (if (i32.eq (local.get $b) (i32.const 115))
                  (then
                    (local.set $cur (i32.add (local.get $cur) (i32.const 1)))
                    (if (i32.and (i32.lt_u (local.get $cur) (local.get $mod_pos))
                                 (i32.eq (call $read_byte (local.get $cur)) (i32.const 100))) ;; 'd'
                      (then
                        (local.set $tech (i32.or (local.get $tech) (i32.const 8)))
                        (local.set $cur (i32.add (local.get $cur) (i32.const 1)))
                      )
                      (else
                        (local.set $tech (i32.or (local.get $tech) (i32.const 4)))
                        (if (i32.and (i32.lt_u (local.get $cur) (local.get $mod_pos))
                                     (i32.eq (call $read_byte (local.get $cur)) (i32.const 117))) ;; 'u'
                          (then (local.set $cur (i32.add (local.get $cur) (i32.const 1)))))
                      )
                    )
                    (br $t_loop)
                  )
                )
                ;; '\' (92) -> slide down
                (if (i32.eq (local.get $b) (i32.const 92))
                  (then
                    (local.set $tech (i32.or (local.get $tech) (i32.const 8)))
                    (local.set $cur (i32.add (local.get $cur) (i32.const 1)))
                    (br $t_loop)
                  )
                )
                ;; 'h' (104) or 'p' (112) -> hammer-on / pull-off
                (if (i32.or (i32.eq (local.get $b) (i32.const 104)) (i32.eq (local.get $b) (i32.const 112)))
                  (then
                    (local.set $tech (i32.or (local.get $tech) (i32.const 16)))
                    (local.set $cur (i32.add (local.get $cur) (i32.const 1)))
                    (br $t_loop)
                  )
                )
                ;; 'm' (109) -> palm mute
                (if (i32.eq (local.get $b) (i32.const 109))
                  (then
                    (local.set $tech (i32.or (local.get $tech) (i32.const 32)))
                    (local.set $cur (i32.add (local.get $cur) (i32.const 1)))
                    (br $t_loop)
                  )
                )
                ;; 'x' (120) -> dead note
                (if (i32.eq (local.get $b) (i32.const 120))
                  (then
                    (local.set $tech (i32.or (local.get $tech) (i32.const 1)))
                    (local.set $cur (i32.add (local.get $cur) (i32.const 1)))
                    (br $t_loop)
                  )
                )
                ;; 'v' (118) -> vibrato
                (if (i32.eq (local.get $b) (i32.const 118))
                  (then
                    (local.set $tech (i32.or (local.get $tech) (i32.const 128)))
                    (local.set $cur (i32.add (local.get $cur) (i32.const 1)))
                    (br $t_loop)
                  )
                )
                ;; 't' (116) -> tap
                (if (i32.eq (local.get $b) (i32.const 116))
                  (then
                    (local.set $tech (i32.or (local.get $tech) (i32.const 256)))
                    (local.set $cur (i32.add (local.get $cur) (i32.const 1)))
                    (br $t_loop)
                  )
                )
                ;; 'r' (114) -> let ring
                (if (i32.eq (local.get $b) (i32.const 114))
                  (then
                    (local.set $tech (i32.or (local.get $tech) (i32.const 512)))
                    (local.set $cur (i32.add (local.get $cur) (i32.const 1)))
                    (br $t_loop)
                  )
                )
                ;; 'd' (100) -> brush downstroke
                (if (i32.eq (local.get $b) (i32.const 100))
                  (then
                    (local.set $tech (i32.or (local.get $tech) (i32.const 2048)))
                    (local.set $cur (i32.add (local.get $cur) (i32.const 1)))
                    (br $t_loop)
                  )
                )
                ;; 'u' (117) -> brush upstroke
                (if (i32.eq (local.get $b) (i32.const 117))
                  (then
                    (local.set $tech (i32.or (local.get $tech) (i32.const 4096)))
                    (local.set $cur (i32.add (local.get $cur) (i32.const 1)))
                    (br $t_loop)
                  )
                )
                (br $t_done)
              )
            )

            (if (i32.eqz (local.get $emitted))
              (then
                (call $emit_fretted (local.get $str) (local.get $fret) (i32.const 1) (local.get $denom) (local.get $dots) (local.get $tie) (local.get $start) (local.get $end))
                (local.set $emitted (i32.const 1))
              )
              (else
                (call $append_chord (i32.const 0) (i32.const 0) (i32.const 4) (local.get $str) (local.get $fret) (local.get $tie))
              )
            )
            (if (i32.or (i32.ne (local.get $tech) (i32.const 0)) (i32.gt_s (local.get $bend_q) (i32.const 0)))
              (then (call $set_tech (local.get $tech) (local.get $bend_q))))

            ;; Consume '+' chord joiner if present
            (if (i32.and (i32.lt_u (local.get $cur) (local.get $mod_pos))
                         (i32.eq (call $read_byte (local.get $cur)) (i32.const 43)))
              (then (local.set $cur (i32.add (local.get $cur) (i32.const 1))) (br $chord_loop)))
            (br $chord_done)
          )
        )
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

  (func $emit_rhythm_suffix (param $denom i32) (param $dots i32) (param $tie i32)
    (if (i32.eq (local.get $denom) (i32.const 1)) (then (call $emit_byte (i32.const 47)) (call $emit_byte (i32.const 49))))
    (if (i32.eq (local.get $denom) (i32.const 2)) (then (call $emit_byte (i32.const 47)) (call $emit_byte (i32.const 50))))
    (if (i32.eq (local.get $denom) (i32.const 8)) (then (call $emit_byte (i32.const 95))))
    (if (i32.eq (local.get $denom) (i32.const 16)) (then (call $emit_byte (i32.const 61))))
    (if (i32.gt_u (local.get $dots) (i32.const 0)) (then (call $emit_byte (i32.const 46))))
    (if (local.get $tie) (then (call $emit_byte (i32.const 126))))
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
    (local $n i32) (local $i i32) (local $nc i32) (local $k i32)
    (local $midi i32) (local $s i32) (local $f i32) (local $open i32)
    (local $tb i32) (local $bq i32)
    (local.set $n (call $in_count))
    (local.set $i (i32.const 0))
    (block $done
      (loop $loop
        (br_if $done (i32.ge_u (local.get $i) (local.get $n)))
        (if (i32.gt_u (local.get $i) (i32.const 0)) (then (call $emit_byte (i32.const 32))))
        (call $begin_anchor (local.get $i))
        (if (call $in_rest (local.get $i))
          (then
            (call $emit_byte (i32.const 48))
            (call $emit_rhythm_suffix (call $in_denom (local.get $i)) (call $in_dots (local.get $i)) (i32.const 0))
          )
          (else
            (local.set $nc (call $in_note_count (local.get $i)))
            (local.set $k (i32.const 0))
            (block $ndone
              (loop $nloop
                (br_if $ndone (i32.ge_u (local.get $k) (local.get $nc)))
                (if (i32.gt_u (local.get $k) (i32.const 0)) (then (call $emit_byte (i32.const 43)))) ;; '+'
                (local.set $s (call $in_n_str (local.get $i) (local.get $k)))
                (local.set $f (call $in_n_fret (local.get $i) (local.get $k)))
                (local.set $tb (call $in_n_tech (local.get $i) (local.get $k)))
                (local.set $bq (call $in_n_bend (local.get $i) (local.get $k)))
                (if (i32.or (i32.lt_s (local.get $s) (i32.const 1)) (i32.lt_s (local.get $f) (i32.const 0)))
                  (then
                    (local.set $midi (i32.add
                      (i32.mul (i32.add (call $in_n_oct (local.get $i) (local.get $k)) (i32.const 1)) (i32.const 12))
                      (i32.add (call $step_semi (call $in_n_step (local.get $i) (local.get $k))) (call $in_n_alter (local.get $i) (local.get $k)))))
                    (local.set $s (i32.const 6))
                    (if (i32.ge_s (local.get $midi) (i32.const 45)) (then (local.set $s (i32.const 5))))
                    (if (i32.ge_s (local.get $midi) (i32.const 50)) (then (local.set $s (i32.const 4))))
                    (if (i32.ge_s (local.get $midi) (i32.const 55)) (then (local.set $s (i32.const 3))))
                    (if (i32.ge_s (local.get $midi) (i32.const 59)) (then (local.set $s (i32.const 2))))
                    (if (i32.ge_s (local.get $midi) (i32.const 64)) (then (local.set $s (i32.const 1))))
                    (local.set $open (call $open_midi (local.get $s)))
                    (local.set $f (i32.sub (local.get $midi) (local.get $open)))
                    (if (i32.lt_s (local.get $f) (i32.const 0)) (then (local.set $f (i32.const 0))))
                  )
                )
                (call $emit_byte (i32.add (i32.const 48) (local.get $s)))
                (call $emit_byte (i32.const 58))
                (if (i32.ne (i32.and (local.get $tb) (i32.const 1)) (i32.const 0))
                  (then (call $emit_byte (i32.const 120))) ;; 'x'
                  (else
                    (if (i32.ne (i32.and (local.get $tb) (i32.const 2)) (i32.const 0))
                      (then
                        (call $emit_byte (i32.const 60)) ;; '<'
                        (call $emit_uint (local.get $f))
                        (call $emit_byte (i32.const 62)) ;; '>'
                      )
                      (else
                        (if (i32.ne (i32.and (local.get $tb) (i32.const 1024)) (i32.const 0))
                          (then
                            (call $emit_byte (i32.const 40)) ;; '('
                            (call $emit_uint (local.get $f))
                            (call $emit_byte (i32.const 41)) ;; ')'
                          )
                          (else (call $emit_uint (local.get $f)))
                        )
                      )
                    )
                  )
                )
                (if (i32.gt_s (local.get $bq) (i32.const 0))
                  (then
                    (call $emit_byte (i32.const 98)) ;; 'b'
                    (if (i32.ne (i32.and (local.get $tb) (i32.const 64)) (i32.const 0))
                      (then (call $emit_byte (i32.const 114)))) ;; 'r'
                    (call $emit_uint (local.get $bq))
                  )
                )
                (if (i32.ne (i32.and (local.get $tb) (i32.const 4)) (i32.const 0))
                  (then (call $emit_byte (i32.const 115)))) ;; 's'
                (if (i32.ne (i32.and (local.get $tb) (i32.const 8)) (i32.const 0))
                  (then (call $emit_byte (i32.const 92)))) ;; '\'
                (if (i32.ne (i32.and (local.get $tb) (i32.const 16)) (i32.const 0))
                  (then (call $emit_byte (i32.const 104)))) ;; 'h'
                (if (i32.ne (i32.and (local.get $tb) (i32.const 32)) (i32.const 0))
                  (then (call $emit_byte (i32.const 109)))) ;; 'm'
                (if (i32.ne (i32.and (local.get $tb) (i32.const 128)) (i32.const 0))
                  (then (call $emit_byte (i32.const 118)))) ;; 'v'
                (if (i32.ne (i32.and (local.get $tb) (i32.const 256)) (i32.const 0))
                  (then (call $emit_byte (i32.const 116)))) ;; 't'
                (if (i32.ne (i32.and (local.get $tb) (i32.const 512)) (i32.const 0))
                  (then (call $emit_byte (i32.const 114)))) ;; 'r'
                (if (i32.ne (i32.and (local.get $tb) (i32.const 2048)) (i32.const 0))
                  (then (call $emit_byte (i32.const 100)))) ;; 'd'
                (if (i32.ne (i32.and (local.get $tb) (i32.const 4096)) (i32.const 0))
                  (then (call $emit_byte (i32.const 117)))) ;; 'u'
                (local.set $k (i32.add (local.get $k) (i32.const 1)))
                (br $nloop)
              )
            )
            (call $emit_rhythm_suffix (call $in_denom (local.get $i)) (call $in_dots (local.get $i)) (call $in_tie (local.get $i)))
          )
        )
        (call $end_anchor (local.get $i))
        (local.set $i (i32.add (local.get $i) (i32.const 1)))
        (br $loop)
      )
    )
  )
)