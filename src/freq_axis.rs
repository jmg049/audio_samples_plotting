//! How a frequency axis places frequencies: linear in Hz or kHz, logarithmic,
//! or on the mel scale. Overlays given in Hz use this to land in the right place.

use serde_json::{Value, json};

/// The kind of frequency axis, and the conversion from Hz to axis values.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum FreqAxis {
    /// Linear; values are Hz times `scale` (1 for Hz, 0.001 for kHz).
    Linear { scale: f64 },
    /// Logarithmic, in Hz.
    Log,
    /// Slaney mel scale, labelled in Hz.
    Mel,
}

/// Slaney's mel scale: linear below 1 kHz, logarithmic above.
pub(crate) fn hz_to_mel(hz: f64) -> f64 {
    const MIN_LOG_HZ: f64 = 1000.0;
    const MIN_LOG_MEL: f64 = 15.0;
    if hz < MIN_LOG_HZ {
        3.0 * hz / 200.0
    } else {
        MIN_LOG_MEL + (hz / MIN_LOG_HZ).ln() / (6.4f64.ln() / 27.0)
    }
}

/// Tick labels for frequencies: "250", "1k", "2.5k".
fn hz_label(hz: f64) -> String {
    if hz >= 1000.0 {
        let k = hz / 1000.0;
        if (k - k.round()).abs() < 1e-9 {
            format!("{}k", k.round())
        } else {
            format!("{k}k")
        }
    } else {
        format!("{}", hz.round())
    }
}

/// Round frequencies for ticks on a log axis.
const LOG_TICKS_HZ: [f64; 10] = [
    20.0, 50.0, 100.0, 200.0, 500.0, 1000.0, 2000.0, 5000.0, 10000.0, 20000.0,
];

/// Round frequencies for ticks on a mel axis, which is linear below 1 kHz.
const MEL_TICKS_HZ: [f64; 8] = [0.0, 250.0, 500.0, 1000.0, 2000.0, 4000.0, 8000.0, 16000.0];

impl FreqAxis {
    /// The axis value of a frequency in Hz, for trace data. NaN where the
    /// axis cannot show it (0 Hz or below on a log axis).
    pub(crate) fn data(self, hz: f64) -> f64 {
        match self {
            Self::Linear { scale } => hz * scale,
            Self::Log if hz > 0.0 => hz,
            Self::Log => f64::NAN,
            Self::Mel => hz_to_mel(hz),
        }
    }

    /// The axis position of a frequency in Hz, for shapes, annotations and
    /// ranges. Plotly places those in log10 units on a log axis.
    pub(crate) fn position(self, hz: f64) -> f64 {
        match self {
            Self::Log => self.data(hz).log10(),
            _ => self.data(hz),
        }
    }

    /// The unit shown in the axis title.
    pub(crate) fn unit(self) -> &'static str {
        match self {
            Self::Linear { scale } if scale < 1.0 => "kHz",
            _ => "Hz",
        }
    }

    /// Axis settings: the axis type and, for log and mel axes, ticks at round
    /// frequencies between `low` and `high` Hz.
    pub(crate) fn layout(self, low: f64, high: f64) -> Value {
        let pick = |list: &[f64]| -> (Vec<f64>, Vec<String>) {
            let ticks: Vec<f64> = list
                .iter()
                .copied()
                .filter(|f| *f >= low && *f <= high)
                .collect();
            let text = ticks.iter().map(|f| hz_label(*f)).collect();
            (ticks, text)
        };
        match self {
            Self::Linear { .. } => json!({}),
            Self::Log => {
                let (ticks, text) = pick(&LOG_TICKS_HZ);
                json!({"type": "log", "tickvals": ticks, "ticktext": text})
            }
            Self::Mel => {
                let (ticks, text) = pick(&MEL_TICKS_HZ);
                let positions: Vec<f64> = ticks.iter().map(|f| hz_to_mel(*f)).collect();
                json!({"tickvals": positions, "ticktext": text})
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mel_scale_matches_slaney() {
        assert!((hz_to_mel(1000.0) - 15.0).abs() < 1e-12);
        assert!((hz_to_mel(500.0) - 7.5).abs() < 1e-12);
        // 6.4 kHz is 27 mel above 1 kHz.
        assert!((hz_to_mel(6400.0) - 42.0).abs() < 1e-9);
    }

    #[test]
    fn positions_on_a_log_axis_are_log10() {
        assert_eq!(FreqAxis::Log.data(1000.0), 1000.0);
        assert!((FreqAxis::Log.position(1000.0) - 3.0).abs() < 1e-12);
        assert!(FreqAxis::Log.data(0.0).is_nan());
        assert_eq!(FreqAxis::Linear { scale: 0.001 }.data(1500.0), 1.5);
    }

    #[test]
    fn labels() {
        assert_eq!(hz_label(250.0), "250");
        assert_eq!(hz_label(2000.0), "2k");
        let layout = FreqAxis::Log.layout(40.0, 3000.0);
        assert_eq!(
            layout["ticktext"],
            json!(["50", "100", "200", "500", "1k", "2k"])
        );
        let layout = FreqAxis::Mel.layout(0.0, 8000.0);
        assert_eq!(layout["ticktext"][3], "1k");
        assert_eq!(layout["tickvals"][3], 15.0);
    }
}
