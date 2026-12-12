use std::collections::VecDeque;

const FRAME_MS: u64 = 20;
const WINDOW_FRAMES: usize = 15; // 300 ms sliding window (15 * 20 ms)
const WINDOW_MS: u64 = FRAME_MS * WINDOW_FRAMES as u64;
const MIN_SEARCH_RANGE_MS: u64 = 400;

/// Scans extracted PCM audio with an O(N) sliding-window RMS detector (20 ms frame step,
/// 300 ms window) to locate the cleanest silence/pause split point within
/// `[search_start_ms, search_end_ms]` near `nominal_end_ms`.
///
/// Returns `Some(split_ms)` when a genuine quiet pause or meaningful energy dip relative to
/// slicing directly at `nominal_end_ms` is found; otherwise returns `None` so the caller
/// keeps `nominal_end_ms`.
pub fn find_optimal_silence_split_ms(
    samples: &[f32],
    sample_rate: u32,
    extract_start_ms: u64,
    nominal_end_ms: u64,
    search_start_ms: u64,
    search_end_ms: u64,
) -> Option<u64> {
    if sample_rate == 0 || samples.is_empty() {
        return None;
    }
    if search_end_ms <= search_start_ms.saturating_add(WINDOW_MS) {
        return None;
    }
    if search_start_ms < extract_start_ms {
        return None;
    }

    let audio_duration_ms = ((samples.len() as u128 * 1_000) / sample_rate as u128) as u64;
    let audio_end_ms = extract_start_ms.saturating_add(audio_duration_ms);
    let effective_search_end_ms = search_end_ms.min(audio_end_ms);
    if effective_search_end_ms < search_start_ms.saturating_add(MIN_SEARCH_RANGE_MS) {
        return None;
    }

    let frame_samples = ((sample_rate as u64 * FRAME_MS) / 1_000).max(1) as usize;
    let num_frames = samples.len() / frame_samples;
    if num_frames < WINDOW_FRAMES {
        return None;
    }

    // 1. Compute per-20ms-frame RMS across the full extracted slice.
    let mut frame_rms = Vec::with_capacity(num_frames);
    for frame_idx in 0..num_frames {
        let start = frame_idx * frame_samples;
        let slice = &samples[start..start + frame_samples];
        let sum_sq: f64 = slice.iter().map(|&s| (s as f64) * (s as f64)).sum();
        let rms = (sum_sq / slice.len() as f64).sqrt() as f32;
        frame_rms.push(rms);
    }

    // 2. Reference active-speech energy: 75th percentile of all frame RMS values, floored at 0.01.
    let mut sorted_rms = frame_rms.clone();
    sorted_rms.sort_by(|a, b| a.total_cmp(b));
    let p75_idx = ((sorted_rms.len() - 1) * 75) / 100;
    let p75_rms = sorted_rms[p75_idx].max(0.01);

    // 3. Determine frame bounds of [search_start_ms, effective_search_end_ms].
    let rel_start_ms = search_start_ms.saturating_sub(extract_start_ms);
    let rel_end_ms = effective_search_end_ms.saturating_sub(extract_start_ms);

    let first_frame = (rel_start_ms.div_ceil(FRAME_MS) as usize).min(num_frames);
    let end_frame_exclusive = ((rel_end_ms / FRAME_MS) as usize).min(num_frames);
    if end_frame_exclusive < first_frame.saturating_add(WINDOW_FRAMES) {
        return None;
    }

    // 4. O(N) sliding 300ms (15-frame) window using running sum + monotonic max deque.
    let half_span_ms = (effective_search_end_ms.saturating_sub(search_start_ms) / 2).max(1);
    let mut win_sum: f64 = 0.0;
    let mut max_deque: VecDeque<usize> = VecDeque::with_capacity(WINDOW_FRAMES);

    let mut best: Option<(f32, f32, f32, u64)> = None; // (total_score, energy_score, mean_rms, center_ms)
    let mut nominal_closest: Option<(u64, f32)> = None; // (abs_diff_ms, energy_score)

    for idx in first_frame..end_frame_exclusive {
        let val = frame_rms[idx];
        win_sum += val as f64;

        while let Some(&back) = max_deque.back() {
            if frame_rms[back] <= val {
                max_deque.pop_back();
            } else {
                break;
            }
        }
        max_deque.push_back(idx);

        if idx < first_frame + WINDOW_FRAMES - 1 {
            continue;
        }

        let win_start_frame = idx + 1 - WINDOW_FRAMES;
        if let Some(&front) = max_deque.front() {
            if front < win_start_frame {
                max_deque.pop_front();
            }
        }

        let win_mean_rms = (win_sum / WINDOW_FRAMES as f64) as f32;
        let win_max_rms = max_deque
            .front()
            .map(|&f| frame_rms[f])
            .unwrap_or(win_mean_rms);
        let energy_score = 0.65 * win_mean_rms + 0.35 * win_max_rms;

        let center_ms = extract_start_ms
            .saturating_add((win_start_frame as u64) * FRAME_MS)
            .saturating_add(WINDOW_MS / 2);

        let dist_ms = center_ms.abs_diff(nominal_end_ms);
        let dist_norm = (dist_ms as f32) / (half_span_ms as f32);
        let total_score = energy_score + 0.06 * p75_rms * dist_norm;

        if nominal_closest.is_none_or(|(best_dist, _)| dist_ms < best_dist) {
            nominal_closest = Some((dist_ms, energy_score));
        }

        if best.is_none_or(|(best_total, _, _, _)| total_score < best_total) {
            best = Some((total_score, energy_score, win_mean_rms, center_ms));
        }

        win_sum -= frame_rms[win_start_frame] as f64;
    }

    let (_, best_energy_score, best_win_mean_rms, best_center_ms) = best?;
    let (_, nominal_energy_score) = nominal_closest?;

    let is_quiet_pause = best_win_mean_rms <= p75_rms * 0.45 || best_win_mean_rms < 0.015;
    let is_meaningful_dip = best_energy_score <= nominal_energy_score * 0.72;

    if is_quiet_pause || is_meaningful_dip {
        Some(best_center_ms.clamp(search_start_ms, effective_search_end_ms))
    } else {
        None
    }
}

/// Trims any lookahead PCM tail beyond `keep_end_ms` (relative to `extract_start_ms`)
/// so audio extracted strictly for adaptive boundary search is never fed into VAD/ASR.
pub fn trim_chunk_samples_to_end_ms(
    samples: &mut Vec<f32>,
    sample_rate: u32,
    extract_start_ms: u64,
    keep_end_ms: u64,
) {
    if sample_rate == 0 {
        return;
    }
    let keep_duration_ms = keep_end_ms.saturating_sub(extract_start_ms);
    let max_samples = ((keep_duration_ms as u128 * sample_rate as u128) / 1_000) as usize;
    if samples.len() > max_samples {
        samples.truncate(max_samples);
    }
}
