//! Feeding live views from an `audio_samples_streaming` source as it is read.
//!
//! Needs the `live-streaming` feature.
//!
//! ```rust
//! use audio_samples::nzu;
//! use audio_samples_plotting::live::{ScrollingWaveform, TapExt};
//! use audio_samples_streaming::{AudioFormat, AudioStream, Generator};
//! use std::time::Duration;
//!
//! let format = AudioFormat::new(16_000, 1)?;
//! let waveform = ScrollingWaveform::new(format.sample_rate, Duration::from_secs(2));
//!
//! // Every chunk the tapped source gives is also pushed to the waveform.
//! let source = Generator::<f32, _>::sine(format, 440.0, 0.5).tap(&waveform)?;
//! let mut source = source.take(Duration::from_millis(100));
//! let mut chunk = source.buffer(nzu!(160));
//! while source.fill_chunk(&mut chunk)?.is_some() {}
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```

use std::num::NonZeroU32;

use audio_samples::{AudioSampleResult, AudioSamples, ConvertTo, ParameterError, StandardSample};
use audio_samples_streaming::{AudioFormat, AudioStream, StopHandle};

use super::views::{
    FeatureTracks, LevelMeter, LiveSpectrum, ScrollingSpectrogram, ScrollingWaveform,
};

/// A live view a [`Tap`] can feed with samples of type `T`.
pub trait TapTarget<T: StandardSample>: Send {
    /// The sample rate the view expects.
    fn sample_rate(&self) -> NonZeroU32;
    /// Adds a chunk of audio.
    ///
    /// # Errors
    ///
    /// A parameter error if the audio has another sample rate than the view.
    fn push_chunk(&self, audio: &AudioSamples<'_, T>) -> AudioSampleResult<()>;
}

macro_rules! tap_target {
    ($($view:ty),+ $(,)?) => {$(
        impl<T: StandardSample + ConvertTo<f32>> TapTarget<T> for $view {
            fn sample_rate(&self) -> NonZeroU32 {
                <$view>::sample_rate(self)
            }

            fn push_chunk(&self, audio: &AudioSamples<'_, T>) -> AudioSampleResult<()> {
                self.push(audio)
            }
        }
    )+};
}

tap_target!(
    ScrollingWaveform,
    ScrollingSpectrogram,
    LiveSpectrum,
    FeatureTracks,
    LevelMeter,
);

/// A source whose chunks are also pushed to a live view. Made by [`TapExt::tap`].
///
/// Pushing copies the chunk into the view's buffer and returns, so a tap adds little to
/// the time a chunk takes.
pub struct Tap<S: AudioStream> {
    inner: S,
    view: Box<dyn TapTarget<S::Sample>>,
}

impl<S: AudioStream> std::fmt::Debug for Tap<S> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Tap")
            .field("format", &self.inner.format())
            .finish_non_exhaustive()
    }
}

impl<S: AudioStream> Tap<S> {
    /// The tapped source.
    pub fn into_inner(self) -> S {
        self.inner
    }
}

impl<S> AudioStream for Tap<S>
where
    S: AudioStream,
    S::Sample: 'static,
{
    type Sample = S::Sample;
    type Error = S::Error;

    fn format(&self) -> AudioFormat {
        self.inner.format()
    }

    fn stop_handle(&self) -> Option<StopHandle> {
        self.inner.stop_handle()
    }

    fn fill_chunk(
        &mut self,
        buffer: &mut AudioSamples<'static, Self::Sample>,
    ) -> Result<Option<usize>, Self::Error> {
        let filled = self.inner.fill_chunk(buffer)?;
        if let Some(frames) = filled {
            // The sample rate was checked when the tap was made, so pushing cannot fail;
            // a short chunk is pushed without the stale frames after it.
            if frames >= buffer.samples_per_channel().get() {
                let _ = self.view.push_chunk(buffer);
            } else if let Ok(part) = buffer.slice_samples(0..frames) {
                let _ = self.view.push_chunk(&part);
            }
        }
        Ok(filled)
    }
}

/// Adds [`tap`](Self::tap) to every `audio_samples_streaming` source.
pub trait TapExt: AudioStream + Sized {
    /// Pushes every chunk this source gives to `view` as well. Tap again to feed more
    /// views: `source.tap(&waveform)?.tap(&spectrogram)?`.
    ///
    /// # Errors
    ///
    /// A parameter error if the view is for another sample rate than the source.
    fn tap<V>(self, view: &V) -> AudioSampleResult<Tap<Self>>
    where
        V: TapTarget<Self::Sample> + Clone + 'static,
    {
        let source_rate = self.format().sample_rate;
        if view.sample_rate() != source_rate {
            return Err(ParameterError::invalid_value(
                "view",
                format!(
                    "the view is for {} Hz audio and the source gives {} Hz",
                    view.sample_rate(),
                    source_rate
                ),
            )
            .into());
        }
        Ok(Tap {
            inner: self,
            view: Box::new(view.clone()),
        })
    }
}

impl<S: AudioStream> TapExt for S {}

#[cfg(test)]
mod tests {
    use super::*;
    use audio_samples::nzu;
    use audio_samples_streaming::Generator;
    use std::time::Duration;

    #[test]
    fn a_tap_pushes_every_chunk_to_its_views() {
        let format = AudioFormat::new(8_000, 1).unwrap();
        let wave = ScrollingWaveform::new(format.sample_rate, Duration::from_secs(1)).title("In");
        let spec = ScrollingSpectrogram::new(format.sample_rate, Duration::from_secs(1));
        let mut source = Generator::<f32, _>::sine(format, 440.0, 0.5)
            .tap(&wave)
            .unwrap()
            .tap(&spec)
            .unwrap();
        let mut chunk = source.buffer(nzu!(256));
        for _ in 0..4 {
            source.fill_chunk(&mut chunk).unwrap();
        }
        assert_eq!(wave.waiting_samples(), 1024);
        assert_eq!(spec.waiting_samples(), 1024);
    }

    #[test]
    fn a_view_for_another_rate_cannot_tap() {
        let format = AudioFormat::new(8_000, 1).unwrap();
        let wave =
            ScrollingWaveform::new(audio_samples::sample_rate!(16000), Duration::from_secs(1));
        assert!(
            Generator::<f32, _>::sine(format, 440.0, 0.5)
                .tap(&wave)
                .is_err()
        );
    }
}
