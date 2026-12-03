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
//! let audio = sine_wave::<f32>(440.0, Duration::from_millis(50), sample_rate!(8000), 0.8)?;
//! let (_, explanations) = audio.explaining(ExplainMode::Both).scale(0.5).explain();
//! let html = audio_samples::educational::render_explanation_document(&explanations, "Scale");
//! assert!(html.contains("waveform-panel before"));
//! # Ok::<(), audio_samples::AudioSampleError>(())
//! ```

use std::sync::atomic::{AtomicUsize, Ordering};

use audio_samples::AudioSamples;

use crate::AudioPlotting;

/// Numbers the panels so each gets its own element id.
static NEXT_PANEL: AtomicUsize = AtomicUsize::new(0);

/// Sets [`render_waveform_panel`] as the waveform renderer of
/// [`audio_samples::educational`], for the whole process.
///
/// Only explanations recorded after this call get panels.
pub fn install_waveform_panels() {
    audio_samples::educational::set_waveform_renderer(Some(render_waveform_panel));
}

/// Draws `audio` as a waveform plot with default settings and returns it as an
/// HTML fragment (a `<div>` and a `<script>`), or `None` if the plot cannot be
/// drawn. The page around it must load Plotly.js.
///
/// It has the signature of [`audio_samples::educational::WaveformRenderer`].
pub fn render_waveform_panel(audio: &AudioSamples<'_, f64>) -> Option<String> {
    let id = format!(
        "waveform-panel-{}",
        NEXT_PANEL.fetch_add(1, Ordering::Relaxed)
    );
    audio.plot_waveform().ok().map(|plot| plot.panel_html(&id))
}
