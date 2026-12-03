//! Waveform panels for the explanation documents of [`audio_samples::educational`].
//!
//! Those documents show a card per operation. With this crate's renderer installed,
//! each card also shows the waveform before and after the operation.
//!
//! ```rust
//! use audio_samples::{AudioProcessingExt, ExplainMode, Explainable, sample_rate, sine_wave};
//! use std::time::Duration;
//!
//! audio_samples_plotting::educational::install_waveform_panels();
//!
//! let audio = sine_wave::<f32>(440.0, Duration::from_millis(50), sample_rate!(8000), 0.8);
//! let (_, explanations) = audio.explaining(ExplainMode::Both).scale(0.5).explain();
//! let html = audio_samples::educational::render_explanation_document(&explanations, "Scale");
//! assert!(html.contains("waveform-panel before"));
//! ```

use audio_samples::AudioSamples;

use crate::{AudioPlotting, WaveformPlotParams};

/// Sets [`render_waveform_panel`] as the waveform renderer of
/// [`audio_samples::educational`], for the whole process.
///
/// Only explanations recorded after this call get panels.
pub fn install_waveform_panels() {
    audio_samples::educational::set_waveform_renderer(Some(render_waveform_panel));
}

/// Draws `audio` as a waveform plot with default settings and returns it as an
/// inline HTML `<div>`, or `None` if the plot cannot be drawn.
///
/// It has the signature of [`audio_samples::educational::WaveformRenderer`].
pub fn render_waveform_panel(audio: &AudioSamples<'_, f64>) -> Option<String> {
    // `None` as the div id lets Plotly pick a unique id, so each panel of a
    // document gets its own element.
    audio
        .plot_waveform(&WaveformPlotParams::default())
        .ok()
        .map(|plot| plot.inline_html(None))
}
