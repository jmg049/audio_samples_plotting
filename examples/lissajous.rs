//! Lissajous (stereo X-Y) plots: in-phase, out-of-phase and unrelated channels.
//!
//! ```bash
//! cargo run --example lissajous
//! ```

#[path = "support/plots.rs"]
mod plots;

use std::f64::consts::PI;

use audio_samples::{AudioSamples, sample_rate};
use audio_samples_plotting::{AudioPlotting, LissajousParams};

/// One second of stereo at 8 kHz: a 200 Hz sine on the left and
/// `right(t)` on the right.
fn stereo(
    right: impl Fn(f64) -> f64,
) -> Result<AudioSamples<'static, f64>, Box<dyn std::error::Error>> {
    let n = 8000;
    let data = ndarray::Array2::from_shape_fn((2, n), |(c, i)| {
        let t = i as f64 / 8000.0;
        if c == 0 {
            0.8 * (2.0 * PI * 200.0 * t).sin()
        } else {
            right(t)
        }
    });
    Ok(AudioSamples::new_multi_channel(data, sample_rate!(8000))?)
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    // A quarter-cycle phase difference draws a circle.
    let quarter = stereo(|t| 0.8 * (2.0 * PI * 200.0 * t).cos())?;
    let params = LissajousParams::new().title("Right leads left by 90 degrees");
    plots::keep("lissajous", &quarter.plot_lissajous_with(&params)?)?;

    // Frequencies in the ratio 2:3 draw the classic Lissajous figure.
    let ratio = stereo(|t| 0.8 * (2.0 * PI * 300.0 * t).sin())?;
    let params = LissajousParams::new().title("200 Hz against 300 Hz");
    plots::keep("lissajous_ratio", &ratio.plot_lissajous_with(&params)?)?;

    // Real stereo: chords against drums fills the square.
    let params = LissajousParams::new().title("Chords (left) against drums (right)");
    plots::keep(
        "lissajous_music",
        &plots::stereo_clip()?.plot_lissajous_with(&params)?,
    )?;
    Ok(())
}
