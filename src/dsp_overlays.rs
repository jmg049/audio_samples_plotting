//! Feature tracks computed over sliding windows (RMS, peak, zero-crossing rate,
//! energy, spectral centroid and rolloff), in the form the plot overlays take.

use std::num::NonZeroUsize;

use audio_samples::operations::traits::AudioStatistics;
use audio_samples::operations::types::ChannelReduction;
use audio_samples::{AudioSamples, PaddingMode, StandardSample};

/// Applies `value` to every window that lies fully inside the signal and returns
/// the window centre times in seconds with the values. Windows whose `value` is
/// `None` are left out. Audio shorter than one window gives one value for the
/// whole signal, at its centre.
fn windowed<T, F>(
    audio: &AudioSamples<'_, T>,
    window_size: NonZeroUsize,
    hop_size: NonZeroUsize,
    mut value: F,
) -> (Vec<f64>, Vec<f64>)
where
    T: StandardSample,
    F: FnMut(&AudioSamples<'_, T>) -> Option<f64>,
{
    let sample_rate = audio.sample_rate_hz();
    let n = audio.samples_per_channel().get();
    let mut times = Vec::new();
    let mut values = Vec::new();
    if window_size.get() > n {
        if let Some(v) = value(audio) {
            times.push(n as f64 / 2.0 / sample_rate);
            values.push(v);
        }
        return (times, values);
    }
    let windows = audio
        .windows(window_size, hop_size)
        .with_padding_mode(PaddingMode::Skip);
    for (idx, window) in windows.enumerate() {
        if let Some(v) = value(&window) {
            let centre = idx * hop_size.get() + window_size.get() / 2;
            times.push(centre as f64 / sample_rate);
            values.push(v);
        }
    }
    (times, values)
}

/// Computes RMS (Root Mean Square) amplitude over sliding windows.
///
/// Divides the input signal into overlapping frames and computes the RMS value for each frame.
/// RMS is a measure of signal power and correlates with perceived loudness. Useful for
/// visualising amplitude envelopes on waveform plots.
///
/// # Arguments
/// * `audio` - Input audio signal (mono or multi-channel)
/// * `window_size` - Window size in samples. Typical values: 2048-8192 for music, 512-2048
///   for speech.
/// * `hop_size` - Hop size (stride) in samples between successive windows. Smaller hop sizes
///   produce smoother curves at the cost of more computation.
///
/// # Returns
/// A tuple `(time_points, rms_values)` where:
/// - `time_points` are the center times of each window in seconds
/// - `rms_values` are the RMS amplitudes (same scale as input samples, typically 0.0-1.0 for
///   normalised audio)
///
/// # Example
/// ```rust
/// use audio_samples_plotting::dsp_overlays;
/// use audio_samples::{AudioSamples, nzu, sample_rate};
/// use std::f64::consts::PI;
///
/// // One second of a 440 Hz sine at amplitude 0.8.
/// let x = ndarray::Array1::from_shape_fn(44_100, |n| {
///     0.8 * (2.0 * PI * 440.0 * n as f64 / 44_100.0).sin()
/// });
/// let audio = AudioSamples::new_mono(x, sample_rate!(44100))?;
/// let (times, rms) = dsp_overlays::compute_windowed_rms(&audio, nzu!(2048), nzu!(512));
/// assert_eq!(times.len(), rms.len());
/// assert!((rms[0] - 0.8 / 2f64.sqrt()).abs() < 0.01);
/// # Ok::<(), audio_samples::AudioSampleError>(())
/// ```
#[inline]
#[must_use]
pub fn compute_windowed_rms<T>(
    audio: &AudioSamples<'_, T>,
    window_size: NonZeroUsize,
    hop_size: NonZeroUsize,
) -> (Vec<f64>, Vec<f64>)
where
    T: StandardSample,
{
    windowed(audio, window_size, hop_size, |window| Some(window.rms()))
}

/// Computes peak (maximum absolute amplitude) over sliding windows.
///
/// Divides the input signal into overlapping frames and finds the maximum absolute sample
/// value in each frame. Peak values indicate the loudest instantaneous amplitude and are
/// useful for visualising dynamic range and clipping risk.
///
/// # Arguments
/// * `audio` - Input audio signal (mono or multi-channel)
/// * `window_size` - Window size in samples. Typical values: 2048-8192 for music, 512-2048
///   for speech.
/// * `hop_size` - Hop size (stride) in samples between successive windows. Smaller hop sizes
///   produce smoother curves at the cost of more computation.
///
/// # Returns
/// A tuple `(time_points, peak_values)` where:
/// - `time_points` are the center times of each window in seconds
/// - `peak_values` are the maximum absolute amplitudes (same scale as input samples, typically
///   0.0-1.0 for normalised audio)
///
/// # Example
/// ```rust
/// use audio_samples_plotting::dsp_overlays;
/// use audio_samples::{AudioSamples, nzu, sample_rate};
/// use std::f64::consts::PI;
///
/// // One second of a 440 Hz sine at amplitude 0.8.
/// let x = ndarray::Array1::from_shape_fn(44_100, |n| {
///     0.8 * (2.0 * PI * 440.0 * n as f64 / 44_100.0).sin()
/// });
/// let audio = AudioSamples::new_mono(x, sample_rate!(44100))?;
/// let (times, peaks) = dsp_overlays::compute_windowed_peak(&audio, nzu!(2048), nzu!(512));
/// assert_eq!(times.len(), peaks.len());
/// assert!((peaks[0] - 0.8).abs() < 0.01);
/// # Ok::<(), audio_samples::AudioSampleError>(())
/// ```
#[inline]
#[must_use]
pub fn compute_windowed_peak<T>(
    audio: &AudioSamples<'_, T>,
    window_size: NonZeroUsize,
    hop_size: NonZeroUsize,
) -> (Vec<f64>, Vec<f64>)
where
    T: StandardSample,
{
    windowed(audio, window_size, hop_size, |window| {
        window.peak().to_f64()
    })
}

/// Computes zero-crossing rate (ZCR) over sliding windows.
///
/// Divides the input signal into overlapping frames and counts how many times the signal
/// crosses the zero amplitude line in each frame. ZCR is a simple measure of signal noisiness
/// and spectral content: higher ZCR correlates with noisier, more broadband signals (e.g.,
/// fricatives in speech), while lower ZCR indicates tonal, pitched content.
///
/// # Arguments
/// * `audio` - Input audio signal (mono or multi-channel)
/// * `window_size` - Window size in samples. Typical values: 2048-8192 for music, 512-2048
///   for speech.
/// * `hop_size` - Hop size (stride) in samples between successive windows. Smaller hop sizes
///   produce smoother curves at the cost of more computation.
///
/// # Returns
/// A tuple `(time_points, zcr_values)` where:
/// - `time_points` are the center times of each window in seconds
/// - `zcr_values` are the zero-crossing rates in crossings per second
///
/// # Example
/// ```rust
/// use audio_samples_plotting::dsp_overlays;
/// use audio_samples::{AudioSamples, nzu, sample_rate};
/// use std::f64::consts::PI;
///
/// // One second of a 440 Hz sine at amplitude 0.8.
/// let x = ndarray::Array1::from_shape_fn(44_100, |n| {
///     0.8 * (2.0 * PI * 440.0 * n as f64 / 44_100.0).sin()
/// });
/// let audio = AudioSamples::new_mono(x, sample_rate!(44100))?;
/// let (times, zcr) = dsp_overlays::compute_windowed_zcr(&audio, nzu!(2048), nzu!(512));
/// // Two zero crossings per cycle: about 880 per second.
/// assert_eq!(times.len(), zcr.len());
/// assert!((zcr[0] - 880.0).abs() < 30.0);
/// # Ok::<(), audio_samples::AudioSampleError>(())
/// ```
#[inline]
#[must_use]
pub fn compute_windowed_zcr<T>(
    audio: &AudioSamples<'_, T>,
    window_size: NonZeroUsize,
    hop_size: NonZeroUsize,
) -> (Vec<f64>, Vec<f64>)
where
    T: StandardSample,
{
    windowed(audio, window_size, hop_size, |window| {
        Some(window.zero_crossing_rate())
    })
}

/// Computes signal energy over sliding windows.
///
/// Divides the input signal into overlapping frames and computes the energy (RMS squared,
/// proportional to power) for each frame. Energy is a measure of signal intensity and is
/// useful for detecting voiced vs. unvoiced segments, onset detection, and dynamic analysis.
///
/// # Arguments
/// * `audio` - Input audio signal (mono or multi-channel)
/// * `window_size` - Window size in samples. Typical values: 2048-8192 for music, 512-2048
///   for speech.
/// * `hop_size` - Hop size (stride) in samples between successive windows. Smaller hop sizes
///   produce smoother curves at the cost of more computation.
///
/// # Returns
/// A tuple `(time_points, energy_values)` where:
/// - `time_points` are the center times of each window in seconds
/// - `energy_values` are the squared RMS values (power, typically 0.0-1.0 for normalised audio)
///
/// # Example
/// ```rust
/// use audio_samples_plotting::dsp_overlays;
/// use audio_samples::{AudioSamples, nzu, sample_rate};
/// use std::f64::consts::PI;
///
/// // One second of a 440 Hz sine at amplitude 0.8.
/// let x = ndarray::Array1::from_shape_fn(44_100, |n| {
///     0.8 * (2.0 * PI * 440.0 * n as f64 / 44_100.0).sin()
/// });
/// let audio = AudioSamples::new_mono(x, sample_rate!(44100))?;
/// let (times, energy) = dsp_overlays::compute_windowed_energy(&audio, nzu!(2048), nzu!(512));
/// assert_eq!(times.len(), energy.len());
/// assert!((energy[0] - 0.32).abs() < 0.01);
/// # Ok::<(), audio_samples::AudioSampleError>(())
/// ```
#[inline]
#[must_use]
pub fn compute_windowed_energy<T>(
    audio: &AudioSamples<'_, T>,
    window_size: NonZeroUsize,
    hop_size: NonZeroUsize,
) -> (Vec<f64>, Vec<f64>)
where
    T: StandardSample,
{
    windowed(audio, window_size, hop_size, |window| {
        Some(window.rms().powi(2))
    })
}

/// Computes spectral centroid over sliding windows.
///
/// Divides the input signal into overlapping frames, computes the FFT for each frame, and
/// calculates the spectral centroid (the "center of mass" of the spectrum). The centroid
/// correlates with perceived brightness: higher centroid values indicate more high-frequency
/// content, while lower values indicate more bass-heavy signals.
///
/// # Arguments
/// * `audio` - Input audio signal (mono or multi-channel)
/// * `window_size` - Window size in samples. Must be a power of 2 for FFT efficiency.
///   Typical values: 2048-8192.
/// * `hop_size` - Hop size (stride) in samples between successive windows. Smaller hop sizes
///   produce smoother curves at the cost of more computation.
///
/// # Returns
/// A tuple `(time_points, centroid_values)` where:
/// - `time_points` are the center times of each window in seconds
/// - `centroid_values` are the spectral centroid frequencies in Hz
///
/// Each window is analysed with [`AudioStatistics::spectral_centroid`](audio_samples::operations::traits::AudioStatistics::spectral_centroid)
/// (a single rectangular-window FFT per frame, power-weighted). Silent (zero-energy)
/// frames yield 0 Hz and are plotted, not skipped; only frames for which the call returns
/// an error are skipped.
///
/// # Example
/// ```rust
/// use audio_samples_plotting::dsp_overlays;
/// use audio_samples::{AudioSamples, nzu, sample_rate};
/// use std::f64::consts::PI;
///
/// // One second of a 440 Hz sine at amplitude 0.8.
/// let x = ndarray::Array1::from_shape_fn(44_100, |n| {
///     0.8 * (2.0 * PI * 440.0 * n as f64 / 44_100.0).sin()
/// });
/// let audio = AudioSamples::new_mono(x, sample_rate!(44100))?;
/// let (times, centroids) =
///     dsp_overlays::compute_windowed_spectral_centroid(&audio, nzu!(2048), nzu!(512));
/// assert_eq!(times.len(), centroids.len());
/// assert!((centroids[0] - 440.0).abs() < 50.0);
/// # Ok::<(), audio_samples::AudioSampleError>(())
/// ```
#[inline]
#[must_use]
pub fn compute_windowed_spectral_centroid<T>(
    audio: &AudioSamples<'_, T>,
    window_size: NonZeroUsize,
    hop_size: NonZeroUsize,
) -> (Vec<f64>, Vec<f64>)
where
    T: StandardSample,
{
    windowed(audio, window_size, hop_size, |window| {
        window.spectral_centroid(ChannelReduction::First).ok()
    })
}

/// Computes spectral rolloff frequency over sliding windows.
///
/// Divides the input signal into overlapping frames, computes the FFT for each frame, and
/// calculates the rolloff frequency: the frequency below which a specified percentage (e.g., 85%)
/// of the spectral energy is contained. Rolloff is useful for distinguishing tonal vs. noisy
/// content and for detecting the high-frequency "cutoff" of the signal.
///
/// # Arguments
/// * `audio` - Input audio signal (mono or multi-channel)
/// * `window_size` - Window size in samples. Must be a power of 2 for FFT efficiency.
///   Typical values: 2048-8192.
/// * `hop_size` - Hop size (stride) in samples between successive windows. Smaller hop sizes
///   produce smoother curves at the cost of more computation.
/// * `rolloff_percent` - Rolloff threshold as a fraction (e.g., 0.85 for 85%). Typical values:
///   0.85-0.95.
///
/// # Returns
/// A tuple `(time_points, rolloff_values)` where:
/// - `time_points` are the center times of each window in seconds
/// - `rolloff_values` are the rolloff frequencies in Hz
///
/// Each window is analysed with [`AudioStatistics::spectral_rolloff`](audio_samples::operations::traits::AudioStatistics::spectral_rolloff)
/// (a single rectangular-window FFT per frame, power-weighted). Silent (zero-energy)
/// frames yield 0 Hz and are plotted, not skipped; only frames for which the call returns
/// an error are skipped.
///
/// # Example
/// ```rust
/// use audio_samples_plotting::dsp_overlays;
/// use audio_samples::{AudioSamples, nzu, sample_rate};
/// use std::f64::consts::PI;
///
/// // One second of a 440 Hz sine at amplitude 0.8.
/// let x = ndarray::Array1::from_shape_fn(44_100, |n| {
///     0.8 * (2.0 * PI * 440.0 * n as f64 / 44_100.0).sin()
/// });
/// let audio = AudioSamples::new_mono(x, sample_rate!(44100))?;
/// let (times, rolloff) =
///     dsp_overlays::compute_windowed_spectral_rolloff(&audio, nzu!(2048), nzu!(512), 0.85);
/// assert_eq!(times.len(), rolloff.len());
/// assert!((rolloff[0] - 440.0).abs() < 50.0);
/// # Ok::<(), audio_samples::AudioSampleError>(())
/// ```
#[inline]
#[must_use]
pub fn compute_windowed_spectral_rolloff<T>(
    audio: &AudioSamples<'_, T>,
    window_size: NonZeroUsize,
    hop_size: NonZeroUsize,
    rolloff_percent: f64,
) -> (Vec<f64>, Vec<f64>)
where
    T: StandardSample,
{
    windowed(audio, window_size, hop_size, |window| {
        window
            .spectral_rolloff(rolloff_percent, ChannelReduction::First)
            .ok()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use audio_samples::{nzu, sample_rate};

    fn ramp_then_constant() -> AudioSamples<'static, f64> {
        // 2 s at 8 kHz, constant 0.5 so every full window has RMS and peak 0.5.
        AudioSamples::new_mono(ndarray::Array1::from_elem(16_000, 0.5), sample_rate!(8000)).unwrap()
    }

    /// Every window lies inside the signal: its centre time is within the audio and
    /// a constant signal gives the same value in every window, also the last ones.
    #[test]
    fn windows_stay_inside_the_signal() {
        let audio = ramp_then_constant();
        let duration = 2.0;
        let (w, h) = (nzu!(1024), nzu!(256));
        let tracks = [
            compute_windowed_rms(&audio, w, h),
            compute_windowed_peak(&audio, w, h),
        ];
        for (times, values) in tracks {
            assert!(!times.is_empty());
            let half = 512.0 / 8000.0;
            assert!(
                times
                    .iter()
                    .all(|&t| t >= half - 1e-9 && t <= duration - half + 1e-9)
            );
            assert!(values.iter().all(|&v| (v - 0.5).abs() < 1e-9), "{values:?}");
        }
    }

    /// Audio shorter than one window gives one value for the whole signal.
    #[test]
    fn short_audio_gives_one_window() {
        let audio =
            AudioSamples::new_mono(ndarray::Array1::from_elem(100, 0.5), sample_rate!(8000))
                .unwrap();
        let (times, rms) = compute_windowed_rms(&audio, nzu!(1024), nzu!(256));
        assert_eq!(times.len(), 1);
        assert!((times[0] - 50.0 / 8000.0).abs() < 1e-12);
        assert!((rms[0] - 0.5).abs() < 1e-12);
    }
}
