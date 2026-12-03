//! A feature dashboard: waveform, spectrogram, level and pitch, with sound regions and
//! onsets marked across all panels. It shows audio as it arrives, or a finished recording.

use std::num::NonZeroU32;
use std::time::Duration;

use audio_samples::{AudioSampleResult, AudioSamples, ConvertTo, StandardSample};

use super::views::{FeatureTracks, ScrollingSpectrogram, ScrollingWaveform};
use super::{LivePlot, LivePlotBuilder};

/// A feature dashboard of three linked panels:
///
/// - the waveform,
/// - the spectrogram up to 8 kHz,
/// - RMS level and pitch (60 to 800 Hz).
///
/// Regions where the voice activity detector hears sound (above -30 dBFS, see
/// [`speech_threshold`](Self::speech_threshold)) are shaded, and onsets are marked,
/// across all three. Core computes every feature; see [`FeatureTracks`].
///
/// For live audio, make one with [`new`](Self::new), open it, and [`push`](Self::push)
/// audio as it arrives. For a finished recording, [`recording`](Self::recording) makes one
/// whose window is the whole recording, with the audio already pushed.
///
/// ```no_run
/// use audio_samples::{sample_rate, sine_wave};
/// use audio_samples_plotting::live::Dashboard;
/// use std::time::Duration;
///
/// let audio = sine_wave::<f32>(220.0, Duration::from_secs(3), sample_rate!(16000), 0.5)?;
/// let live = Dashboard::recording(&audio)?.builder().title("Take 1").open()?;
/// live.wait();
/// # Ok::<(), audio_samples::AudioSampleError>(())
/// ```
#[derive(Debug, Clone)]
pub struct Dashboard {
    waveform: ScrollingWaveform,
    spectrogram: ScrollingSpectrogram,
    tracks: FeatureTracks,
}

impl Dashboard {
    /// A dashboard of audio at `rate` showing the last `window`.
    #[must_use]
    pub fn new(rate: NonZeroU32, window: Duration) -> Self {
        let nyquist = f64::from(rate.get()) / 2.0;
        Self {
            waveform: ScrollingWaveform::new(rate, window).title("Waveform"),
            spectrogram: ScrollingSpectrogram::new(rate, window)
                .max_frequency(nyquist.min(8_000.0))
                .title("Spectrogram"),
            tracks: FeatureTracks::new(rate, window)
                .levels(true, false)
                .pitch(60.0, 800.0)
                .speech(-30.0)
                .onsets()
                .title("Level, pitch, sound and onsets"),
        }
    }

    /// A dashboard of a whole recording: the window is the recording's length and the
    /// audio is already pushed. The features are computed when the plot opens.
    ///
    /// # Errors
    ///
    /// None in practice; the result keeps the signature of [`push`](Self::push).
    pub fn recording<T>(audio: &AudioSamples<'_, T>) -> AudioSampleResult<Self>
    where
        T: StandardSample + ConvertTo<f32>,
    {
        let rate = audio.sample_rate();
        let seconds = audio.samples_per_channel().get() as f64 / f64::from(rate.get());
        let dashboard = Self::new(rate, Duration::from_secs_f64(seconds));
        dashboard.push(audio)?;
        Ok(dashboard)
    }

    /// Sets the level in dBFS above which a hop counts as sound. Default -30, which suits
    /// noisy recordings; use about -50 for quiet ones. It applies to audio analysed from
    /// now on, so for a recording set it before opening the plot.
    #[must_use]
    pub fn speech_threshold(self, threshold_db: f64) -> Self {
        self.tracks.set_speech_threshold(threshold_db);
        self
    }

    /// Adds `audio` to every panel, mixed to mono. Returns at once.
    ///
    /// # Errors
    ///
    /// A parameter error if `audio` has another sample rate than the dashboard.
    pub fn push<T>(&self, audio: &AudioSamples<'_, T>) -> AudioSampleResult<()>
    where
        T: StandardSample + ConvertTo<f32>,
    {
        self.waveform.push(audio)?;
        self.spectrogram.push(audio)?;
        self.tracks.push(audio)
    }

    /// Adds mono samples from -1 to 1 to every panel. Returns at once.
    pub fn push_samples(&self, samples: &[f32]) {
        self.waveform.push_samples(samples);
        self.spectrogram.push_samples(samples);
        self.tracks.push_samples(samples);
    }

    /// The sample rate the dashboard expects.
    #[must_use]
    pub fn sample_rate(&self) -> NonZeroU32 {
        self.waveform.sample_rate()
    }

    /// A live plot builder with the three panels added. Add controls or a title, then
    /// open it.
    #[must_use]
    pub fn builder(&self) -> LivePlotBuilder {
        LivePlot::builder()
            .add_view(&self.waveform)
            .add_view(&self.spectrogram)
            .add_view(&self.tracks)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use audio_samples::sample_rate;

    #[test]
    fn a_recording_dashboard_spans_the_recording() {
        let audio = audio_samples::sine_wave::<f32>(
            220.0,
            Duration::from_millis(6_500),
            sample_rate!(16000),
            0.5,
        )
        .unwrap();
        let dashboard = Dashboard::recording(&audio).unwrap();
        let figure = dashboard.builder().figure().unwrap();
        // Three panels on linked time axes, the first one 6.5 s wide.
        assert_eq!(figure["layout"]["xaxis"]["range"][1], 6.5);
        assert_eq!(figure["layout"]["xaxis3"]["matches"], "x");
        // The whole recording waits for the render thread, though it is longer than
        // the usual four-second buffer.
        assert_eq!(dashboard.waveform.waiting_samples(), 104_000);
    }
}
