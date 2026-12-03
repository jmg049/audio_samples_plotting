//! Phase spectrum plots: the phase angle of each frequency over the whole signal.
//!
//! The signal (the average of its channels) is transformed with one FFT, with
//! no window. The phase of each bin is shown in radians, in `(-π, π]`, or
//! unwrapped so that neighbouring bins never differ by more than π. Unwrapped
//! phase shows group delay and whether a filter has linear phase.
//!
//! ```rust
//! use audio_samples::{sample_rate, sine_wave};
//! use audio_samples_plotting::{AudioPlotting, PhaseSpectrumParams, PlotUtils};
//! use std::time::Duration;
//!
//! let audio = sine_wave::<f64>(440.0, Duration::from_millis(50), sample_rate!(8000), 0.5)?;
//! let params = PhaseSpectrumParams::new().unwrap(true).freq_range(0.0, 2000.0);
//! let plot = audio.plot_phase_spectrum_with(&params)?;
//! assert_eq!(plot.figure()["layout"]["yaxis"]["title"]["text"], "Unwrapped phase (rad)");
//! # Ok::<(), audio_samples::AudioSampleError>(())
//! ```

use std::num::NonZeroUsize;

use audio_samples::{AudioSampleResult, AudioSamples, StandardSample};
use serde_json::json;
use spectrograms::WindowType;

use crate::figure::{Figure, impl_plot_utils};
use crate::spectrum::{select_bins, whole_signal_fft};
use crate::{PALETTE, PlotParams, plot_params_setters};

/// Parameters of a phase spectrum plot.
#[derive(Debug, Clone, Default, PartialEq)]
#[non_exhaustive]
pub struct PhaseSpectrumParams {
    /// Title, axis labels, fonts, legend and grid.
    pub plot_params: PlotParams,
    /// Unwrap the phase along the frequency axis. Default `false`.
    pub unwrap: bool,
    /// Frequency range to show, `(low, high)` in Hz. Default: 0 Hz to Nyquist.
    pub freq_range: Option<(f64, f64)>,
    /// FFT size. Default: the next power of two at or above the signal length.
    /// A size below the signal length is raised to it.
    pub n_fft: Option<NonZeroUsize>,
}

plot_params_setters!(PhaseSpectrumParams);

impl PhaseSpectrumParams {
    /// The default parameters: wrapped phase over the whole frequency range.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Unwraps the phase along the frequency axis, or not.
    #[must_use]
    pub const fn unwrap(mut self, unwrap: bool) -> Self {
        self.unwrap = unwrap;
        self
    }

    /// Shows only frequencies from `low` to `high` Hz.
    #[must_use]
    pub const fn freq_range(mut self, low: f64, high: f64) -> Self {
        self.freq_range = Some((low, high));
        self
    }

    /// Sets the FFT size.
    #[must_use]
    pub const fn n_fft(mut self, n_fft: NonZeroUsize) -> Self {
        self.n_fft = Some(n_fft);
        self
    }
}

/// A phase spectrum plot. Made by
/// [`AudioPlotting::plot_phase_spectrum`](crate::AudioPlotting::plot_phase_spectrum).
#[derive(Debug, Clone)]
pub struct PhaseSpectrumPlot {
    figure: Figure,
}

impl_plot_utils!(PhaseSpectrumPlot);

pub(crate) fn create<T: StandardSample>(
    audio: &AudioSamples<'_, T>,
    params: &PhaseSpectrumParams,
) -> AudioSampleResult<PhaseSpectrumPlot> {
    let (freqs, bins, _) = whole_signal_fft(audio, params.n_fft, WindowType::Rectangular)?;
    let mut phases: Vec<f64> = bins.iter().map(|c| c.arg()).collect();
    if params.unwrap {
        unwrap_phase(&mut phases);
    }
    let (freqs, phases) = select_bins(freqs, phases, params.freq_range, false)?;

    let mut figure = Figure::new();
    figure.add_trace(json!({
        "type": "scatter",
        "mode": "lines",
        "name": "Phase",
        "x": freqs,
        "y": phases,
        "line": {"color": PALETTE[0], "width": 1.2},
        "hovertemplate": "%{x:.1f} Hz<br>%{y:.3f} rad<extra></extra>",
        "meta": {"role": "plot"},
    }));
    let x_title = params
        .plot_params
        .x_label
        .clone()
        .unwrap_or_else(|| "Frequency (Hz)".to_owned());
    let y_title = params.plot_params.y_label.clone().unwrap_or_else(|| {
        if params.unwrap {
            "Unwrapped phase (rad)".to_owned()
        } else {
            "Phase (rad)".to_owned()
        }
    });
    figure.set_axis("x", json!({"title": {"text": x_title}}));
    let mut y_axis = json!({"title": {"text": y_title}});
    if !params.unwrap {
        // Ticks at multiples of π/2 for wrapped phase.
        let pi = std::f64::consts::PI;
        y_axis["tickvals"] = json!([-pi, -pi / 2.0, 0.0, pi / 2.0, pi]);
        y_axis["ticktext"] = json!(["-π", "-π/2", "0", "π/2", "π"]);
        y_axis["range"] = json!([-pi * 1.05, pi * 1.05]);
    }
    figure.set_axis("y", y_axis);
    figure.apply_params(&params.plot_params);
    Ok(PhaseSpectrumPlot { figure })
}

/// Unwraps a phase sequence in place so successive values never jump by more
/// than π: whenever the step between neighbours leaves `(-π, π]`, a multiple of
/// 2π is added to every later value.
fn unwrap_phase(phases: &mut [f64]) {
    use std::f64::consts::PI;
    let two_pi = 2.0 * PI;
    let mut correction = 0.0;
    for i in 1..phases.len() {
        let mut delta = (phases[i] + correction) - phases[i - 1];
        while delta > PI {
            correction -= two_pi;
            delta -= two_pi;
        }
        while delta <= -PI {
            correction += two_pi;
            delta += two_pi;
        }
        phases[i] += correction;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{AudioPlotting, PlotUtils};
    use audio_samples::sample_rate;
    use audio_samples::utils::generation::sine_wave;
    use std::time::Duration;

    #[test]
    fn phase_range_and_labels() {
        let audio =
            sine_wave::<f32>(440.0, Duration::from_millis(50), sample_rate!(44100), 0.8).unwrap();
        let plot = audio.plot_phase_spectrum().unwrap();
        let fig = plot.figure();
        assert_eq!(fig["data"][0]["name"], "Phase");
        let pi = std::f64::consts::PI;
        assert!(
            fig["data"][0]["y"]
                .as_array()
                .unwrap()
                .iter()
                .all(|v| v.as_f64().unwrap().abs() <= pi + 1e-12)
        );
        let params = PhaseSpectrumParams::new()
            .unwrap(true)
            .n_fft(audio_samples::nzu!(4096))
            .freq_range(0.0, 5000.0);
        let plot = audio.plot_phase_spectrum_with(&params).unwrap();
        let xs = plot.figure()["data"][0]["x"].as_array().unwrap();
        assert!(xs.last().unwrap().as_f64().unwrap() <= 5000.0);
    }

    #[test]
    fn unwrap_removes_the_jump() {
        use std::f64::consts::PI;
        let mut phases = vec![0.0, PI / 2.0, PI, -PI / 2.0];
        unwrap_phase(&mut phases);
        assert!((phases[3] - 1.5 * PI).abs() < 1e-9, "got {}", phases[3]);
    }
}
