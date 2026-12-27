use std::f64::consts::PI;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use av_core_types::{AvError, AvResult};
use tracing::{debug, info, warn};

/// Native sample rate expected by UVR MDX-Net (`Kim_Vocal_2.onnx`) models.
pub const MDX_SAMPLE_RATE: u32 = 44_100;

/// Common ONNX vocal-separation model filenames searched in priority order.
const MDX_VOCAL_MODEL_FILENAMES: &[&str] = &[
    "Kim_Vocal_2.onnx",
    "UVR-MDX-NET-Voc_FT.onnx",
    "UVR-MDX-NET-Inst_HQ_3.onnx",
];

/// Parameters governing STFT / iSTFT framing and tensor layout for UVR MDX-Net ONNX models.
#[derive(Debug, Clone, Copy)]
pub struct MdxNetParams {
    pub sample_rate: u32,
    pub n_fft: usize,
    pub hop_length: usize,
    pub dim_f: usize,
    pub dim_t: usize,
    pub compensate: f32,
}

impl MdxNetParams {
    /// Exact UVR parameters for `Kim_Vocal_2.onnx` (primary stem = Vocals).
    pub const fn kim_vocal_2() -> Self {
        Self {
            sample_rate: MDX_SAMPLE_RATE,
            n_fft: 7680,
            hop_length: 1024,
            dim_f: 3072,
            dim_t: 256,
            compensate: 1.009,
        }
    }

    /// Number of stereo time samples per single MDX-Net inference window (~5.92s at 44.1kHz).
    pub const fn chunk_samples(&self) -> usize {
        (self.dim_t - 1) * self.hop_length
    }
}

/// Discovers an installed ONNX vocal-separation model by checking `AV_MDX_VOCAL_MODEL`
/// and then scanning `search_dirs` for known UVR MDX-Net model filenames.
pub fn discover_mdx_vocal_model(search_dirs: &[&Path]) -> Option<PathBuf> {
    if let Ok(env_path) = std::env::var("AV_MDX_VOCAL_MODEL") {
        let trimmed = env_path.trim();
        if !trimmed.is_empty() {
            let candidate = PathBuf::from(trimmed);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }

    for dir in search_dirs {
        for filename in MDX_VOCAL_MODEL_FILENAMES {
            let candidate = dir.join(filename);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }

    None
}

/// Resolves the dynamic `libonnxruntime` shared library path across macOS, Windows, and Linux.
pub fn resolve_onnxruntime_dylib() -> Option<PathBuf> {
    if let Ok(env_path) = std::env::var("ORT_DYLIB_PATH") {
        let trimmed = env_path.trim();
        if !trimmed.is_empty() {
            let candidate = PathBuf::from(trimmed);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }

    #[cfg(target_os = "macos")]
    let lib_names: &[&str] = &["libonnxruntime.dylib"];
    #[cfg(target_os = "windows")]
    let lib_names: &[&str] = &["onnxruntime.dll"];
    #[cfg(all(unix, not(target_os = "macos")))]
    let lib_names: &[&str] = &["libonnxruntime.so", "libonnxruntime.so.1"];

    let mut search_dirs: Vec<PathBuf> = Vec::new();
    if let Ok(exe_path) = std::env::current_exe() {
        if let Some(exe_dir) = exe_path.parent() {
            search_dirs.push(exe_dir.to_path_buf());
            search_dirs.push(exe_dir.join("lib"));
            if let Some(parent) = exe_dir.parent() {
                search_dirs.push(parent.join("Frameworks"));
                search_dirs.push(parent.join("Resources"));
                search_dirs.push(parent.join("lib"));
            }
        }
    }

    #[cfg(target_os = "macos")]
    {
        search_dirs.push(PathBuf::from("/opt/homebrew/lib"));
        search_dirs.push(PathBuf::from("/opt/homebrew/opt/onnxruntime/lib"));
        search_dirs.push(PathBuf::from("/usr/local/lib"));
        search_dirs.push(PathBuf::from("/usr/local/opt/onnxruntime/lib"));
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    {
        search_dirs.push(PathBuf::from("/usr/local/lib"));
        search_dirs.push(PathBuf::from("/usr/lib"));
        search_dirs.push(PathBuf::from("/usr/lib/x86_64-linux-gnu"));
        search_dirs.push(PathBuf::from("/usr/lib/aarch64-linux-gnu"));
    }

    #[cfg(target_os = "windows")]
    {
        if let Ok(sys_root) = std::env::var("SystemRoot") {
            search_dirs.push(PathBuf::from(sys_root).join("System32"));
        }
    }

    for dir in &search_dirs {
        for name in lib_names {
            let candidate = dir.join(name);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }

    None
}

/// Returns a platform-specific installation hint when `libonnxruntime` cannot be found.
pub fn missing_onnxruntime_hint() -> &'static str {
    #[cfg(target_os = "macos")]
    {
        "未检测到 ONNX Runtime 动态库，请运行 `brew install onnxruntime` 后重试；当前暂用标准语音降噪"
    }
    #[cfg(target_os = "windows")]
    {
        "未检测到 onnxruntime.dll，请将其放入程序目录或设置 ORT_DYLIB_PATH；当前暂用标准语音降噪"
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        "未检测到 libonnxruntime.so，请安装 onnxruntime 或设置 ORT_DYLIB_PATH；当前暂用标准语音降噪"
    }
}

/// Complex number in double precision for exact mixed-radix FFT / IFFT.
#[derive(Debug, Clone, Copy, Default)]
pub struct Complex64 {
    pub re: f64,
    pub im: f64,
}

impl Complex64 {
    #[inline]
    pub const fn new(re: f64, im: f64) -> Self {
        Self { re, im }
    }

    #[inline]
    pub const fn conj(self) -> Self {
        Self {
            re: self.re,
            im: -self.im,
        }
    }

    #[inline]
    pub fn add(self, rhs: Self) -> Self {
        Self {
            re: self.re + rhs.re,
            im: self.im + rhs.im,
        }
    }

    #[inline]
    pub fn sub(self, rhs: Self) -> Self {
        Self {
            re: self.re - rhs.re,
            im: self.im - rhs.im,
        }
    }

    #[inline]
    pub fn mul(self, rhs: Self) -> Self {
        Self {
            re: self.re * rhs.re - self.im * rhs.im,
            im: self.re * rhs.im + self.im * rhs.re,
        }
    }
}

/// Computes an in-place forward mixed-radix FFT (supports powers of 2, 3, and 5 — including `N = 7680`).
pub fn fft_mixed_radix(buf: &mut [Complex64]) {
    let mut scratch = vec![Complex64::default(); buf.len()];
    fft_recursive(buf, &mut scratch, false);
}

/// Computes an in-place inverse mixed-radix FFT (scaled by `1 / N`).
pub fn ifft_mixed_radix(buf: &mut [Complex64]) {
    let n = buf.len();
    if n <= 1 {
        return;
    }
    let mut scratch = vec![Complex64::default(); n];
    fft_recursive(buf, &mut scratch, true);
    let inv_n = 1.0 / (n as f64);
    for c in buf.iter_mut() {
        c.re *= inv_n;
        c.im *= inv_n;
    }
}

fn fft_recursive(buf: &mut [Complex64], scratch: &mut [Complex64], inverse: bool) {
    let n = buf.len();
    if n <= 1 {
        return;
    }
    if n.is_power_of_two() {
        fft_radix2_iterative(buf, inverse);
        return;
    }

    let radix = if n % 5 == 0 {
        5
    } else if n % 3 == 0 {
        3
    } else if n % 2 == 0 {
        2
    } else {
        // General DFT fallback for arbitrary small prime factors.
        dft_direct(buf, scratch, inverse);
        return;
    };

    let m = n / radix;
    // De-interleave into `radix` contiguous sub-arrays of length `m` inside `scratch`.
    for r in 0..radix {
        let dst = &mut scratch[r * m..(r + 1) * m];
        for j in 0..m {
            dst[j] = buf[j * radix + r];
        }
    }
    buf.copy_from_slice(scratch);

    for r in 0..radix {
        fft_recursive(&mut buf[r * m..(r + 1) * m], &mut scratch[r * m..(r + 1) * m], inverse);
    }

    let sign = if inverse { 1.0 } else { -1.0 };
    let angle_n = sign * 2.0 * PI / (n as f64);
    let angle_r = sign * 2.0 * PI / (radix as f64);

    // Precompute radix-p twiddle matrix W_p^(q * r).
    let mut w_radix = [[Complex64::default(); 5]; 5];
    for q in 0..radix {
        for r in 0..radix {
            let theta = angle_r * ((q * r) as f64);
            w_radix[q][r] = Complex64::new(theta.cos(), theta.sin());
        }
    }

    for k in 0..m {
        let mut t = [Complex64::default(); 5];
        t[0] = buf[k];
        for r in 1..radix {
            let theta = angle_n * ((r * k) as f64);
            let tw = Complex64::new(theta.cos(), theta.sin());
            t[r] = buf[r * m + k].mul(tw);
        }

        for q in 0..radix {
            let mut sum = t[0];
            for r in 1..radix {
                sum = sum.add(t[r].mul(w_radix[q][r]));
            }
            scratch[k + q * m] = sum;
        }
    }

    buf.copy_from_slice(scratch);
}

fn fft_radix2_iterative(buf: &mut [Complex64], inverse: bool) {
    let n = buf.len();
    let mut j = 0usize;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j ^= bit;
        if i < j {
            buf.swap(i, j);
        }
    }

    let sign = if inverse { 1.0 } else { -1.0 };
    let mut len = 2usize;
    while len <= n {
        let half = len >> 1;
        let ang = sign * 2.0 * PI / (len as f64);
        let wlen = Complex64::new(ang.cos(), ang.sin());

        let mut i = 0usize;
        while i < n {
            let mut w = Complex64::new(1.0, 0.0);
            for k in 0..half {
                let u = buf[i + k];
                let v = buf[i + k + half].mul(w);
                buf[i + k] = u.add(v);
                buf[i + k + half] = u.sub(v);
                w = w.mul(wlen);
            }
            i += len;
        }
        len <<= 1;
    }
}

fn dft_direct(buf: &mut [Complex64], scratch: &mut [Complex64], inverse: bool) {
    let n = buf.len();
    let sign = if inverse { 1.0 } else { -1.0 };
    let base = sign * 2.0 * PI / (n as f64);
    for k in 0..n {
        let mut sum = Complex64::default();
        for (j, &x) in buf.iter().enumerate() {
            let theta = base * ((k * j) as f64);
            sum = sum.add(x.mul(Complex64::new(theta.cos(), theta.sin())));
        }
        scratch[k] = sum;
    }
    buf.copy_from_slice(scratch);
}

/// Periodic Hann window matching `torch.hann_window(n_fft, periodic=True)`.
pub fn periodic_hann_window(n_fft: usize) -> Vec<f64> {
    (0..n_fft)
        .map(|i| 0.5 * (1.0 - (2.0 * PI * (i as f64) / (n_fft as f64)).cos()))
        .collect()
}

fn reflect_pad(signal: &[f32], pad: usize) -> Vec<f64> {
    let len = signal.len();
    let mut out = vec![0.0_f64; len + 2 * pad];
    if len == 0 {
        return out;
    }
    if len == 1 {
        let v = signal[0] as f64;
        out.fill(v);
        return out;
    }

    for i in 0..pad {
        let src = (pad - i).min(len - 1);
        out[i] = signal[src] as f64;
    }
    for (i, &s) in signal.iter().enumerate() {
        out[pad + i] = if s.is_finite() { s as f64 } else { 0.0 };
    }
    for i in 0..pad {
        let src = len.saturating_sub(2 + i.min(len - 2));
        out[pad + len + i] = signal[src] as f64;
    }
    out
}

/// Packs a single stereo audio window (`left`, `right` of length `params.chunk_samples()`) into the
/// flat `[1, 4, dim_f, dim_t]` float32 tensor expected by `Kim_Vocal_2.onnx` in exact
/// `[Left_Real, Left_Imag, Right_Real, Right_Imag]` plane order.
pub fn pack_mdx_stft_tensor(left: &[f32], right: &[f32], params: &MdxNetParams) -> Vec<f32> {
    let chunk_len = params.chunk_samples();
    let pad = params.n_fft / 2;
    let window = periodic_hann_window(params.n_fft);

    let mut l_fixed = vec![0.0_f32; chunk_len];
    let mut r_fixed = vec![0.0_f32; chunk_len];
    let copy_l = left.len().min(chunk_len);
    let copy_r = right.len().min(chunk_len);
    l_fixed[..copy_l].copy_from_slice(&left[..copy_l]);
    r_fixed[..copy_r].copy_from_slice(&right[..copy_r]);

    let l_pad = reflect_pad(&l_fixed, pad);
    let r_pad = reflect_pad(&r_fixed, pad);

    let plane_stride = params.dim_f * params.dim_t;
    let mut tensor = vec![0.0_f32; 4 * plane_stride];
    let mut fft_buf = vec![Complex64::default(); params.n_fft];
    let mut scratch = vec![Complex64::default(); params.n_fft];

    for (ch_idx, padded) in [l_pad, r_pad].iter().enumerate() {
        let re_plane = ch_idx * 2;
        let im_plane = ch_idx * 2 + 1;
        for t in 0..params.dim_t {
            let offset = t * params.hop_length;
            for n in 0..params.n_fft {
                let sample = padded.get(offset + n).copied().unwrap_or(0.0);
                fft_buf[n] = Complex64::new(sample * window[n], 0.0);
            }
            fft_recursive(&mut fft_buf, &mut scratch, false);
            for f in 0..params.dim_f {
                let c = fft_buf[f];
                tensor[re_plane * plane_stride + f * params.dim_t + t] = c.re as f32;
                tensor[im_plane * plane_stride + f * params.dim_t + t] = c.im as f32;
            }
        }
    }

    tensor
}

/// Reconstructs stereo time-domain vocals from the `[1, 4, dim_f, dim_t]` MDX-Net output tensor
/// via periodic Hann iSTFT + squared-window COLA normalization + `params.compensate` scaling.
pub fn unpack_mdx_istft_tensor(
    spec: &[f32],
    out_len: usize,
    params: &MdxNetParams,
) -> (Vec<f32>, Vec<f32>) {
    let chunk_len = params.chunk_samples();
    let pad = params.n_fft / 2;
    let padded_len = chunk_len + 2 * pad;
    let half = params.n_fft / 2;
    let plane_stride = params.dim_f * params.dim_t;
    let window = periodic_hann_window(params.n_fft);

    let mut fft_buf = vec![Complex64::default(); params.n_fft];
    let mut scratch = vec![Complex64::default(); params.n_fft];
    let inv_n = 1.0 / (params.n_fft as f64);

    let mut channels = [vec![0.0_f32; out_len], vec![0.0_f32; out_len]];
    for ch_idx in 0..2 {
        let re_plane = ch_idx * 2;
        let im_plane = ch_idx * 2 + 1;
        let mut accum = vec![0.0_f64; padded_len];
        let mut win_sq = vec![0.0_f64; padded_len];

        for t in 0..params.dim_t {
            fft_buf.fill(Complex64::default());
            for f in 0..params.dim_f {
                let re_idx = re_plane * plane_stride + f * params.dim_t + t;
                let im_idx = im_plane * plane_stride + f * params.dim_t + t;
                let re = spec.get(re_idx).copied().unwrap_or(0.0) as f64;
                let im = spec.get(im_idx).copied().unwrap_or(0.0) as f64;
                fft_buf[f] = Complex64::new(re, im);
            }
            fft_buf[0].im = 0.0;
            if half < params.n_fft {
                fft_buf[half].im = 0.0;
            }
            for k in 1..half {
                fft_buf[params.n_fft - k] = fft_buf[k].conj();
            }

            fft_recursive(&mut fft_buf, &mut scratch, true);

            let offset = t * params.hop_length;
            for n in 0..params.n_fft {
                let idx = offset + n;
                if idx < padded_len {
                    let w = window[n];
                    accum[idx] += (fft_buf[n].re * inv_n) * w;
                    win_sq[idx] += w * w;
                }
            }
        }

        let gain = params.compensate as f64;
        for i in 0..out_len {
            let p_idx = pad + i;
            if p_idx < padded_len {
                let denom = win_sq[p_idx].max(1e-8);
                channels[ch_idx][i] = ((accum[p_idx] / denom) * gain) as f32;
            }
        }
    }

    let [left, right] = channels;
    (left, right)
}

/// Downmixes stereo 44.1kHz PCM (`left`, `right`) to mono and resamples to `target_rate` (e.g. 16kHz)
/// using a 16-tap Hann-windowed low-pass sinc filter to prevent aliasing artifacts.
pub fn stereo_44k_to_mono_16k(left: &[f32], right: &[f32], target_rate: u32) -> Vec<f32> {
    let src_len = left.len().min(right.len());
    if src_len == 0 || target_rate == 0 {
        return Vec::new();
    }

    let mut mono = Vec::with_capacity(src_len);
    for i in 0..src_len {
        mono.push(0.5 * (left[i] + right[i]));
    }

    if target_rate == MDX_SAMPLE_RATE {
        return mono;
    }

    let ratio = (target_rate as f64) / (MDX_SAMPLE_RATE as f64);
    let out_len = ((src_len as f64) * ratio).round().max(1.0) as usize;
    let cutoff = (0.92 * ratio).min(1.0);
    let half_taps: isize = 8; // 16-tap windowed sinc kernel
    let mut out = Vec::with_capacity(out_len);

    for i in 0..out_len {
        let src_pos = (i as f64) / ratio;
        let center = src_pos.floor() as isize;
        let mut sum = 0.0_f64;
        let mut weight_sum = 0.0_f64;

        for tap in -half_taps..=half_taps {
            let idx = center + tap;
            if idx < 0 || idx >= src_len as isize {
                continue;
            }
            let x = src_pos - (idx as f64);
            let sinc = if x.abs() < 1e-8 {
                cutoff
            } else {
                let px = PI * x * cutoff;
                px.sin() / (PI * x)
            };
            let norm = (x / (half_taps as f64 + 1.0)).clamp(-1.0, 1.0);
            let hann = 0.5 * (1.0 + (PI * norm).cos());
            let w = sinc * hann;
            sum += (mono[idx as usize] as f64) * w;
            weight_sum += w;
        }

        let sample = if weight_sum.abs() > 1e-8 {
            (sum / weight_sum) as f32
        } else {
            0.0
        };
        out.push(sample.clamp(-1.0, 1.0));
    }

    out
}

/// Runs overlapping MDX-Net windows with linear crossfading across a stereo 44.1kHz clip,
/// calling `infer_window` for each `[1, 4, dim_f, dim_t]` tensor.
pub fn run_windowed_mdx_separation<F>(
    left: &[f32],
    right: &[f32],
    params: &MdxNetParams,
    mut infer_window: F,
) -> AvResult<(Vec<f32>, Vec<f32>)>
where
    F: FnMut(Vec<f32>) -> AvResult<Vec<f32>>,
{
    let total_len = left.len().min(right.len());
    if total_len == 0 {
        return Ok((Vec::new(), Vec::new()));
    }

    let chunk_samples = params.chunk_samples();
    let margin = (params.sample_rate as usize / 2).min(chunk_samples / 4); // ~0.5s overlap
    let step = chunk_samples.saturating_sub(margin).max(1);

    let mut out_l = vec![0.0_f32; total_len];
    let mut out_r = vec![0.0_f32; total_len];
    let mut weight = vec![0.0_f32; total_len];

    let mut pos = 0usize;
    loop {
        let end = (pos + chunk_samples).min(total_len);
        let valid_len = end - pos;

        let input_tensor = pack_mdx_stft_tensor(&left[pos..end], &right[pos..end], params);
        let output_tensor = infer_window(input_tensor)?;
        let (win_l, win_r) = unpack_mdx_istft_tensor(&output_tensor, valid_len, params);

        let has_prev = pos > 0;
        let has_next = end < total_len;
        let fade_in_len = if has_prev { margin.min(valid_len) } else { 0 };
        let fade_out_len = if has_next { margin.min(valid_len) } else { 0 };

        for i in 0..valid_len {
            let mut w = 1.0_f32;
            if fade_in_len > 0 && i < fade_in_len {
                w = w.min((i as f32 + 1.0) / (fade_in_len as f32));
            }
            if fade_out_len > 0 && i + fade_out_len >= valid_len {
                let rem = valid_len - i;
                w = w.min(rem as f32 / (fade_out_len as f32));
            }
            out_l[pos + i] += win_l[i] * w;
            out_r[pos + i] += win_r[i] * w;
            weight[pos + i] += w;
        }

        if end >= total_len {
            break;
        }
        pos = pos.saturating_add(step);
    }

    for i in 0..total_len {
        let w = weight[i].max(1e-6);
        out_l[i] /= w;
        out_r[i] /= w;
    }

    Ok((out_l, out_r))
}

#[cfg(feature = "onnx-vocal-sep")]
static ORT_INIT_RESULT: OnceLock<Result<PathBuf, String>> = OnceLock::new();

#[cfg(feature = "onnx-vocal-sep")]
fn ensure_ort_initialized() -> AvResult<()> {
    let res = ORT_INIT_RESULT.get_or_init(|| {
        let dylib = resolve_onnxruntime_dylib()
            .ok_or_else(|| missing_onnxruntime_hint().to_string())?;
        info!(dylib = %dylib.display(), "Initializing ONNX Runtime dynamically for vocal separation");
        let builder = ort::init_from(&dylib)
            .map_err(|e| format!("Failed loading ONNX Runtime from {}: {e}", dylib.display()))?;
        let _ = builder.commit();
        Ok(dylib)
    });

    match res {
        Ok(_) => Ok(()),
        Err(msg) => Err(AvError::MediaExtraction(msg.clone())),
    }
}

#[cfg(feature = "onnx-vocal-sep")]
struct LoadedMdxSession {
    model_path: PathBuf,
    session: ort::session::Session,
}

/// Lazy-loaded, thread-safe ONNX Runtime `UVR-MDX-NET (Kim_Vocal_2)` neural vocal separator.
pub struct OnnxMdxVocalSeparator {
    params: MdxNetParams,
    #[cfg(feature = "onnx-vocal-sep")]
    loaded: Mutex<Option<LoadedMdxSession>>,
}

impl std::fmt::Debug for OnnxMdxVocalSeparator {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OnnxMdxVocalSeparator")
            .field("params", &self.params)
            .finish()
    }
}

impl Default for OnnxMdxVocalSeparator {
    fn default() -> Self {
        Self::new()
    }
}

impl OnnxMdxVocalSeparator {
    pub fn new() -> Self {
        Self {
            params: MdxNetParams::kim_vocal_2(),
            #[cfg(feature = "onnx-vocal-sep")]
            loaded: Mutex::new(None),
        }
    }

    pub fn params(&self) -> MdxNetParams {
        self.params
    }

    /// Releases the loaded ONNX vocal separation session from memory.
    pub fn unload(&self) {
        #[cfg(feature = "onnx-vocal-sep")]
        if let Ok(mut guard) = self.loaded.lock() {
            if guard.take().is_some() {
                info!("Unloaded ONNX UVR-MDX-NET vocal separation session");
            }
        }
    }

    /// Separates clean vocals from interleaved stereo 44.1kHz f32 PCM and returns mono
    /// `target_sample_rate` (e.g. 16kHz) PCM ready for Silero VAD & Whisper ASR.
    #[cfg(feature = "onnx-vocal-sep")]
    pub fn separate_interleaved_44k_to_mono(
        &self,
        model_path: &Path,
        interleaved_stereo: &[f32],
        target_sample_rate: u32,
    ) -> AvResult<Vec<f32>> {
        if interleaved_stereo.len() < 2 {
            return Ok(Vec::new());
        }
        if !model_path.is_file() {
            return Err(AvError::MediaExtraction(format!(
                "ONNX vocal separation model not found: {}",
                model_path.display()
            )));
        }

        ensure_ort_initialized()?;

        let frame_count = interleaved_stereo.len() / 2;
        let mut left = Vec::with_capacity(frame_count);
        let mut right = Vec::with_capacity(frame_count);
        for pair in interleaved_stereo.chunks_exact(2) {
            left.push(if pair[0].is_finite() { pair[0] } else { 0.0 });
            right.push(if pair[1].is_finite() { pair[1] } else { 0.0 });
        }

        let mut guard = self.loaded.lock().map_err(|_| {
            AvError::MediaExtraction("ONNX vocal separator mutex poisoned".to_string())
        })?;

        let needs_load = guard
            .as_ref()
            .map(|s| s.model_path != model_path)
            .unwrap_or(true);
        if needs_load {
            let session = create_mdx_session(model_path)?;
            *guard = Some(LoadedMdxSession {
                model_path: model_path.to_path_buf(),
                session,
            });
        }

        let loaded = guard.as_mut().expect("session just loaded");
        let params = self.params;
        let shape = [1usize, 4usize, params.dim_f, params.dim_t];

        let (voc_l, voc_r) = run_windowed_mdx_separation(&left, &right, &params, |input_vec| {
            let tensor = ort::value::Tensor::from_array((shape, input_vec)).map_err(|e| {
                AvError::MediaExtraction(format!("Failed creating MDX input tensor: {e}"))
            })?;
            let outputs = loaded
                .session
                .run(ort::inputs![tensor])
                .map_err(|e| AvError::MediaExtraction(format!("MDX ONNX inference failed: {e}")))?;
            let (_, data) = outputs[0].try_extract_tensor::<f32>().map_err(|e| {
                AvError::MediaExtraction(format!("Failed extracting MDX output tensor: {e}"))
            })?;
            Ok(data.to_vec())
        })?;

        Ok(stereo_44k_to_mono_16k(&voc_l, &voc_r, target_sample_rate))
    }

    #[cfg(not(feature = "onnx-vocal-sep"))]
    pub fn separate_interleaved_44k_to_mono(
        &self,
        _model_path: &Path,
        _interleaved_stereo: &[f32],
        _target_sample_rate: u32,
    ) -> AvResult<Vec<f32>> {
        Err(AvError::MediaExtraction(
            "ONNX vocal separation feature is not enabled in this build".to_string(),
        ))
    }
}

#[cfg(feature = "onnx-vocal-sep")]
fn create_mdx_session(model_path: &Path) -> AvResult<ort::session::Session> {
    let threads = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(4)
        .clamp(2, 6);

    info!(
        model = %model_path.display(),
        threads,
        "Loading ONNX UVR-MDX-NET vocal separation model"
    );

    let mut builder = ort::session::Session::builder()
        .map_err(|e| AvError::MediaExtraction(format!("Failed creating ONNX SessionBuilder: {e}")))?
        .with_optimization_level(ort::session::builder::GraphOptimizationLevel::Level3)
        .map_err(|e| AvError::MediaExtraction(format!("Failed setting ONNX optimization: {e}")))?
        .with_intra_threads(threads)
        .map_err(|e| AvError::MediaExtraction(format!("Failed setting ONNX threads: {e}")))?;

    // Best-effort hardware execution provider registration (falls back cleanly to CPU EP).
    #[cfg(target_os = "macos")]
    {
        match builder.with_execution_providers([ort::ep::CoreML::default().build()]) {
            Ok(b) => {
                builder = b;
                debug!("Registered CoreML execution provider for ONNX vocal separation");
            }
            Err(err) => {
                warn!("CoreML EP unavailable, using CPU EP for ONNX vocal separation: {err}");
                builder = ort::session::Session::builder()
                    .map_err(|e| AvError::MediaExtraction(format!("SessionBuilder retry failed: {e}")))?
                    .with_optimization_level(ort::session::builder::GraphOptimizationLevel::Level3)
                    .map_err(|e| AvError::MediaExtraction(format!("Optimization retry failed: {e}")))?
                    .with_intra_threads(threads)
                    .map_err(|e| AvError::MediaExtraction(format!("Threads retry failed: {e}")))?;
            }
        }
    }

    #[cfg(target_os = "windows")]
    {
        match builder.with_execution_providers([
            ort::ep::DirectML::default().build(),
            ort::ep::CUDA::default().build(),
        ]) {
            Ok(b) => {
                builder = b;
                debug!("Registered DirectML/CUDA execution provider for ONNX vocal separation");
            }
            Err(err) => {
                warn!("DirectML/CUDA EP unavailable, using CPU EP for ONNX vocal separation: {err}");
                builder = ort::session::Session::builder()
                    .map_err(|e| AvError::MediaExtraction(format!("SessionBuilder retry failed: {e}")))?
                    .with_optimization_level(ort::session::builder::GraphOptimizationLevel::Level3)
                    .map_err(|e| AvError::MediaExtraction(format!("Optimization retry failed: {e}")))?
                    .with_intra_threads(threads)
                    .map_err(|e| AvError::MediaExtraction(format!("Threads retry failed: {e}")))?;
            }
        }
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    {
        match builder.with_execution_providers([ort::ep::CUDA::default().build()]) {
            Ok(b) => {
                builder = b;
                debug!("Registered CUDA execution provider for ONNX vocal separation");
            }
            Err(err) => {
                warn!("CUDA EP unavailable, using CPU EP for ONNX vocal separation: {err}");
                builder = ort::session::Session::builder()
                    .map_err(|e| AvError::MediaExtraction(format!("SessionBuilder retry failed: {e}")))?
                    .with_optimization_level(ort::session::builder::GraphOptimizationLevel::Level3)
                    .map_err(|e| AvError::MediaExtraction(format!("Optimization retry failed: {e}")))?
                    .with_intra_threads(threads)
                    .map_err(|e| AvError::MediaExtraction(format!("Threads retry failed: {e}")))?;
            }
        }
    }

    builder.commit_from_file(model_path).map_err(|e| {
        AvError::MediaExtraction(format!(
            "Failed loading ONNX vocal separation model {}: {e}",
            model_path.display()
        ))
    })
}
