//! Split a long recording at pauses, so most of it is decoded while the user
//! is still speaking and only the last stretch is left after the key is released.

/// Length of the stretch that must be quiet to count as a pause.
const WINDOW_S: f32 = 0.35;
const STEP_S: f32 = 0.05;
/// Speech kept before a cut, so a segment is never a word or two.
const MIN_HEAD_S: f32 = 2.0;
/// Audio kept after a cut: the user may be starting the next word.
const MIN_TAIL_S: f32 = 0.6;
/// Pauses are looked for only in this much unsettled audio or more.
const MIN_SEGMENT_S: f32 = 4.0;
/// A pause is at most this loud relative to the segment as a whole.
const PAUSE_RATIO: f64 = 0.2;

/// Where to cut `samples` (mono at `rate` Hz): inside the latest pause that is
/// clearly quieter than the speech around it, or `None` when there is none yet.
pub fn find_pause(samples: &[f32], rate: u32) -> Option<usize> {
    let rate = rate as f32;
    if (samples.len() as f32) < MIN_SEGMENT_S * rate {
        return None;
    }
    let window = (WINDOW_S * rate) as usize;
    let step = ((STEP_S * rate) as usize).max(1);
    let first = (MIN_HEAD_S * rate) as usize;
    let last = samples.len().checked_sub((MIN_TAIL_S * rate) as usize + window)?;
    // Prefix sums of squares make every window's level one subtraction.
    let mut energy = Vec::with_capacity(samples.len() + 1);
    energy.push(0.0f64);
    for s in samples {
        energy.push(energy.last().unwrap() + (*s as f64) * (*s as f64));
    }
    let level = |from: usize, len: usize| ((energy[from + len] - energy[from]) / len as f64).sqrt();
    let speech = level(0, samples.len());
    if speech <= 0.0 {
        return None;
    }
    let mut at = last - (last.saturating_sub(first)) % step;
    while at >= first {
        if level(at, window) < speech * PAUSE_RATIO {
            return Some(at + window / 2);
        }
        at = at.checked_sub(step)?;
    }
    None
}

/// Join decoded segments into one transcript.
pub fn join<'a>(parts: impl IntoIterator<Item = &'a str>) -> String {
    parts.into_iter().map(str::trim).filter(|p| !p.is_empty()).collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: u32 = 16_000;

    fn tone(seconds: f32) -> Vec<f32> {
        (0..(seconds * RATE as f32) as usize).map(|i| 0.3 * (i as f32 * 0.07).sin()).collect()
    }

    fn quiet(seconds: f32) -> Vec<f32> {
        (0..(seconds * RATE as f32) as usize).map(|i| 0.002 * (i as f32 * 1.3).sin()).collect()
    }

    #[test]
    fn short_audio_is_left_whole() {
        let mut audio = tone(1.5);
        audio.extend(quiet(0.6));
        audio.extend(tone(1.0));
        assert_eq!(find_pause(&audio, RATE), None);
    }

    #[test]
    fn continuous_speech_has_no_cut() {
        assert_eq!(find_pause(&tone(8.0), RATE), None);
    }

    #[test]
    fn cuts_inside_the_latest_pause() {
        let mut audio = tone(2.5);
        audio.extend(quiet(0.6)); // 2.5–3.1 s
        audio.extend(tone(2.0));
        audio.extend(quiet(0.5)); // 5.1–5.6 s
        audio.extend(tone(1.5));
        let cut = find_pause(&audio, RATE).expect("a pause") as f32 / RATE as f32;
        assert!((5.1..5.6).contains(&cut), "cut at {cut} s");
    }

    #[test]
    fn a_pause_too_close_to_the_end_waits() {
        let mut audio = tone(4.0);
        audio.extend(quiet(0.5)); // the user may just be breathing
        assert_eq!(find_pause(&audio, RATE), None);
    }

    #[test]
    fn a_pause_too_close_to_the_start_is_skipped() {
        let mut audio = tone(1.0);
        audio.extend(quiet(0.6));
        audio.extend(tone(3.0));
        assert_eq!(find_pause(&audio, RATE), None);
    }

    #[test]
    fn joins_non_empty_parts() {
        assert_eq!(join([" Check the logs.", "", "Then deploy. "]), "Check the logs. Then deploy.");
    }
}
