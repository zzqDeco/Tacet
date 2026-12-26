use num_rational::Ratio;

/// Exact rational musical duration where a whole note equals `1/1` (`Ratio::new(1, 1)`).
pub type MusicalDuration = Ratio<u32>;

pub fn whole() -> MusicalDuration {
    Ratio::new(1, 1)
}

pub fn half() -> MusicalDuration {
    Ratio::new(1, 2)
}

pub fn quarter() -> MusicalDuration {
    Ratio::new(1, 4)
}

pub fn eighth() -> MusicalDuration {
    Ratio::new(1, 8)
}

pub fn sixteenth() -> MusicalDuration {
    Ratio::new(1, 16)
}

pub fn thirty_second() -> MusicalDuration {
    Ratio::new(1, 32)
}

/// Computes exact duration from a rhythmic denominator (`1, 2, 4, 8, 16, 32`) and dot count (`0..=2`).
pub fn duration_from_denom_and_dots(denom: u32, dots: u8) -> MusicalDuration {
    let safe_denom = denom.max(1);
    let base = Ratio::new(1, safe_denom);
    match dots {
        0 => base,
        1 => base * Ratio::new(3, 2),
        _ => base * Ratio::new(7, 4),
    }
}

/// Recovers `(base_denominator, dots)` for standard binary durations with up to 2 dots.
pub fn decompose_duration(dur: MusicalDuration) -> Option<(u32, u8)> {
    for denom in [1u32, 2, 4, 8, 16, 32, 64] {
        for dots in 0u8..=2 {
            if duration_from_denom_and_dots(denom, dots) == dur {
                return Some((denom, dots));
            }
        }
    }
    None
}

/// Converts a rational `MusicalDuration` to quarter-note beat count (quarter = `1.0`).
pub fn duration_to_quarters(dur: MusicalDuration) -> f64 {
    4.0 * (*dur.numer() as f64) / (*dur.denom() as f64)
}

/// Formats a canonical duration suffix such as `"4"`, `"8."`, `"2"`, `"16"`, or fallback `"1/12"`.
pub fn format_duration_token(dur: MusicalDuration, dots_hint: u8) -> String {
    if let Some((denom, dots)) = decompose_duration(dur) {
        let dot_str = ".".repeat(dots as usize);
        return format!("{denom}{dot_str}");
    }
    if dots_hint > 0 {
        return format!("{}/{}", dur.numer(), dur.denom());
    }
    format!("{}/{}", dur.numer(), dur.denom())
}

/// Parses a duration token like `"4"`, `"8."`, `"2.."`, or explicit ratio `"1/12"`.
pub fn parse_duration_token(token: &str) -> Option<(MusicalDuration, u8)> {
    let token = token.trim();
    if let Some((num_s, den_s)) = token.split_once('/') {
        let n: u32 = num_s.parse().ok()?;
        let d: u32 = den_s.parse().ok()?;
        if n == 0 || d == 0 {
            return None;
        }
        let dur = Ratio::new(n, d);
        let dots = decompose_duration(dur).map(|(_, d)| d).unwrap_or(0);
        return Some((dur, dots));
    }
    let dots = token.chars().rev().take_while(|&c| c == '.').count() as u8;
    let base_str = &token[..token.len() - dots as usize];
    let denom: u32 = base_str.parse().ok()?;
    if denom == 0 {
        return None;
    }
    Some((
        duration_from_denom_and_dots(denom, dots.min(2)),
        dots.min(2),
    ))
}
