//! Feature matrix plots: any matrix with axes that know what they show, and the
//! two simplified waveform plots of the `matrix` module.
//!
//! ```bash
//! cargo run --example matrix
//! ```

#[path = "support/plots.rs"]
mod plots;

use audio_samples_plotting::matrix::{
    AxisKind, MatrixPlotParams, ValueScale, plot_matrix, plot_waveform_bars, plot_waveform_f0,
};
use ndarray::Array2;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    // A made-up chromagram: 12 pitch classes over 64 frames, with C, E and G
    // strong in the first half and A, C and E in the second.
    let chroma = Array2::from_shape_fn((12, 64), |(pc, frame)| {
        let chord: &[usize] = if frame < 32 { &[0, 4, 7] } else { &[9, 0, 4] };
        if chord.contains(&pc) { 1.0 } else { 0.1 }
    });
    let mut params = MatrixPlotParams::new(AxisKind::Time, AxisKind::Chroma);
    params.title = Some("C major, then A minor".to_owned());
    plots::keep("matrix_chroma", &plot_matrix(chroma.view(), &params)?)?;

    // A power matrix in decibels against its largest value, with a mel axis.
    let mel = Array2::from_shape_fn((64, 100), |(band, frame)| {
        let centre = 20.0 + 10.0 * (frame as f64 / 15.0).sin();
        (-((band as f64 - centre) / 4.0).powi(2)).exp()
    });
    let mut params = MatrixPlotParams::new(AxisKind::Time, AxisKind::Mel);
    params.value_scale = ValueScale::DbFullScalePower;
    params.sample_rate = 16000.0;
    params.title = Some("A gliding band, mel axis".to_owned());
    plots::keep("matrix_mel", &plot_matrix(mel.view(), &params)?)?;

    // The envelope of a waveform as bars, and a waveform riding on its pitch.
    let rate = 8000.0;
    let y = ndarray::Array1::from_shape_fn(16000, |i| {
        let t = i as f64 / rate;
        (2.0 * std::f64::consts::PI * 220.0 * t).sin() * (-3.0 * (t % 0.5)).exp()
    });
    plots::keep(
        "matrix_waveform_bars",
        &plot_waveform_bars(y.view(), rate, 80, 0.3)?,
    )?;
    let f0 = ndarray::Array1::from_shape_fn(32, |i| 220.0 * 2f64.powf(i as f64 / 32.0));
    plots::keep(
        "matrix_waveform_f0",
        &plot_waveform_f0(y.view(), f0.view(), rate, 500, 12)?,
    )?;
    Ok(())
}
