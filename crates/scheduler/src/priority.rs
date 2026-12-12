use av_core_types::{CoverageMap, CoverageState};

/// Leading window before the playback anchor included in `P0Immediate` (3 seconds).
pub const P0_LOOKBEHIND_MS: u64 = 3_000;
/// Trailing window after the playback anchor included in `P0Immediate` (45 seconds).
pub const P0_LOOKAHEAD_MS: u64 = 45_000;
/// Lookahead horizon for `P1Lookahead` after the playback anchor (5 minutes).
pub const P1_LOOKAHEAD_MS: u64 = 5 * 60 * 1_000;

/// Seek-First scheduling priority band.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum ChunkPriority {
    /// Immediate playback horizon: `[anchor - 3s, anchor + 45s]`.
    P0Immediate = 0,
    /// Near-future lookahead horizon: `[anchor + 45s, anchor + 5min]`.
    P1Lookahead = 1,
    /// Background full-file backfill from `00:00`.
    P2Backfill = 2,
}

/// Selects the earliest `Pending` chunk in the highest non-empty priority band
/// (`P0Immediate` > `P1Lookahead` > `P2Backfill`) relative to `anchor_ms`.
pub fn select_next_chunk(coverage: &CoverageMap, anchor_ms: u64) -> Option<(u32, ChunkPriority)> {
    let p0_start = anchor_ms.saturating_sub(P0_LOOKBEHIND_MS);
    let p0_end = anchor_ms.saturating_add(P0_LOOKAHEAD_MS);

    let p1_start = p0_end;
    let p1_end = anchor_ms.saturating_add(P1_LOOKAHEAD_MS);

    // P0: earliest Pending chunk overlapping [anchor - 3s, anchor + 45s]
    if let Some(chunk) = coverage.chunks.iter().find(|c| {
        c.state == CoverageState::Pending && overlaps_band(c.start_ms, c.end_ms, p0_start, p0_end)
    }) {
        return Some((chunk.chunk_index, ChunkPriority::P0Immediate));
    }

    // P1: earliest Pending chunk overlapping [anchor + 45s, anchor + 5min]
    if let Some(chunk) = coverage.chunks.iter().find(|c| {
        c.state == CoverageState::Pending && overlaps_band(c.start_ms, c.end_ms, p1_start, p1_end)
    }) {
        return Some((chunk.chunk_index, ChunkPriority::P1Lookahead));
    }

    // P2: earliest remaining Pending chunk starting from 00:00
    coverage
        .chunks
        .iter()
        .find(|c| c.state == CoverageState::Pending)
        .map(|c| (c.chunk_index, ChunkPriority::P2Backfill))
}

#[inline]
fn overlaps_band(chunk_start: u64, chunk_end: u64, band_start: u64, band_end: u64) -> bool {
    chunk_end > band_start && chunk_start < band_end
}
