//! Reads sound files and mixes everything that plays.
use crate::scene::{AudioSource, Id};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use glam::Vec3;
use std::cell::RefCell;
use std::sync::{Arc, Mutex};

/// A decoded sound.
pub struct Clip {
    pub rate: u32,
    /// 1 or 2.
    pub channels: usize,
    pub data: Vec<i16>,
}
impl Clip {
    fn frames(&self) -> usize {
        self.data.len() / self.channels
    }
    pub fn seconds(&self) -> f32 {
        self.frames() as f32 / self.rate as f32
    }
    /// Loudness from 0 to 1 in `n` steps, for drawing.
    pub fn wave(&self, n: usize) -> Vec<f32> {
        let step = (self.data.len() / n.max(1)).max(1);
        self.data.chunks(step).take(n).map(|c| c.iter().step_by((step / 200).max(1)).map(|v| v.unsigned_abs()).max().unwrap_or(0) as f32 / 32768.0).collect()
    }
}

/// Longer sounds would fill a phone's memory.
const MAX_SECONDS: usize = 15 * 60;

pub fn decode(bytes: &[u8], name: &str) -> Result<Clip, String> {
    use symphonia::core::{errors::Error, formats::TrackType, formats::probe::Hint, io::MediaSourceStream};
    let bad = || "This sound could not be read. MP3, WAV, OGG, FLAC, M4A and AIFF files work.".to_string();
    let mut hint = Hint::new();
    if let Some((_, e)) = name.rsplit_once('.') {
        hint.with_extension(&e.to_lowercase());
    }
    let src = MediaSourceStream::new(Box::new(std::io::Cursor::new(bytes.to_vec())), Default::default());
    let mut f = symphonia::default::get_probe().probe(&hint, src, Default::default(), Default::default()).map_err(|_| bad())?;
    let t = f.default_track(TrackType::Audio).ok_or_else(bad)?;
    let id = t.id;
    let p = t.codec_params.as_ref().and_then(|p| p.audio()).ok_or_else(bad)?;
    let mut dec = symphonia::default::get_codecs().make_audio_decoder(p, &Default::default()).map_err(|_| bad())?;
    let mut out = Clip { rate: 0, channels: 1, data: vec![] };
    let mut buf: Vec<i16> = vec![];
    // A damaged end does not spoil what came before it.
    while let Ok(Some(k)) = f.next_packet() {
        if k.track_id != id {
            continue;
        }
        let b = match dec.decode(&k) {
            Ok(b) => b,
            Err(Error::DecodeError(_)) => continue,
            Err(_) => break,
        };
        let n = b.spec().channels().count().max(1);
        if out.rate == 0 {
            (out.rate, out.channels) = (b.spec().rate().max(1), n.min(2));
        }
        buf.resize(b.samples_interleaved(), 0);
        b.copy_to_slice_interleaved(&mut buf);
        for c in buf.chunks_exact(n) {
            out.data.push(c[0]);
            if out.channels == 2 {
                out.data.push(c[1.min(n - 1)]);
            }
        }
        if out.frames() > MAX_SECONDS * out.rate as usize {
            return Err("This sound is longer than 15 minutes.".into());
        }
    }
    if out.data.is_empty() { Err(bad()) } else { Ok(out) }
}

struct Voice {
    owner: Option<Id>,
    clip: Arc<Clip>,
    at: f64,
    volume: f32,
    pitch: f32,
    looped: bool,
    place: Option<(Vec3, f32)>,
    /// Loudness left and right, moving smoothly to where they should be.
    now: Option<[f32; 2]>,
}
#[derive(Default)]
struct Mixer {
    voices: Vec<Voice>,
    ear: Vec3,
    right: Vec3,
    paused: bool,
    /// Frames played since the app last showed a sign of life.
    alone: u32,
}

impl Mixer {
    fn mix(&mut self, out: &mut [f32], channels: usize, rate: u32) {
        out.fill(0.0);
        let n = out.len() / channels.max(1);
        self.alone = self.alone.saturating_add(n as u32);
        // Be silent when paused, and when the app is in the background and no longer asks for sound.
        if self.paused || self.alone > rate {
            return;
        }
        let (ear, right) = (self.ear, self.right);
        self.voices.retain_mut(|v| {
            let want = match v.place {
                None => [v.volume; 2],
                Some((p, range)) => {
                    let d = p - ear;
                    let near = (1.0 - d.length() / range.max(0.1)).clamp(0.0, 1.0);
                    let side = d.normalize_or_zero().dot(right) * 0.7;
                    [v.volume * near * near * (1.0 - side).min(1.0), v.volume * near * near * (1.0 + side).min(1.0)]
                }
            };
            let mut g = v.now.unwrap_or(want);
            let slide = [(want[0] - g[0]) / n.max(1) as f32, (want[1] - g[1]) / n.max(1) as f32];
            let (len, c) = (v.clip.frames(), v.clip.channels);
            let step = v.clip.rate as f64 / rate as f64 * v.pitch.clamp(0.05, 8.0) as f64;
            for f in out.chunks_exact_mut(channels) {
                if v.at >= len as f64 {
                    if !v.looped {
                        return false;
                    }
                    v.at %= len as f64;
                }
                let (i, t) = (v.at as usize, v.at.fract() as f32);
                let j = if i + 1 < len { i + 1 } else if v.looped { 0 } else { i };
                let s = |k: usize| {
                    let (a, b) = (v.clip.data[i * c + k] as f32, v.clip.data[j * c + k] as f32);
                    (a + (b - a) * t) / 32768.0
                };
                let (l, r) = (s(0) * g[0], s(c - 1) * g[1]);
                if channels == 1 {
                    f[0] += (l + r) * 0.5;
                } else {
                    f[0] += l;
                    f[1] += r;
                }
                g = [g[0] + slide[0], g[1] + slide[1]];
                v.at += step;
            }
            v.now = Some(want);
            true
        });
        // Many loud sounds together bend instead of crackling.
        out.iter_mut().filter(|s| s.abs() > 0.8).for_each(|s| *s = s.signum() * (0.8 + 0.2 * ((s.abs() - 0.8) * 5.0).tanh()));
    }
}

#[cfg(not(test))]
static MIX: std::sync::LazyLock<Mutex<Mixer>> = std::sync::LazyLock::new(Default::default);
fn mix() -> std::sync::MutexGuard<'static, Mixer> {
    // Tests run side by side, so each gets its own mixer.
    #[cfg(test)]
    let m = {
        thread_local!(static MINE: &'static Mutex<Mixer> = Box::leak(Default::default()));
        MINE.with(|m| *m)
    };
    #[cfg(not(test))]
    let m = &MIX;
    m.lock().unwrap_or_else(|e| e.into_inner())
}

#[derive(Default)]
struct Out {
    stream: Option<cpal::Stream>,
    /// Frames to wait before trying again after the phone refused.
    wait: u32,
    idle: u32,
}
thread_local!(static OUT: RefCell<Out> = RefCell::default());

fn open() -> Result<cpal::Stream, cpal::Error> {
    fn go<T: cpal::SizedSample + cpal::FromSample<f32>>(d: &cpal::Device, c: cpal::StreamConfig) -> Result<cpal::Stream, cpal::Error> {
        let (n, rate) = (c.channels as usize, c.sample_rate);
        let mut buf = vec![];
        d.build_output_stream(
            c,
            move |out: &mut [T], _: &cpal::OutputCallbackInfo| {
                buf.resize(out.len(), 0.0);
                mix().mix(&mut buf, n, rate);
                out.iter_mut().zip(&buf).for_each(|(o, s)| *o = T::from_sample(*s));
            },
            |e| log::warn!("sound: {e}"),
            None,
        )
    }
    let d = cpal::default_host().default_output_device().ok_or(cpal::ErrorKind::DeviceNotAvailable)?;
    let c = d.default_output_config()?;
    let s = match c.sample_format() {
        cpal::SampleFormat::I16 => go::<i16>(&d, c.into()),
        cpal::SampleFormat::I32 => go::<i32>(&d, c.into()),
        cpal::SampleFormat::U8 => go::<u8>(&d, c.into()),
        _ => go::<f32>(&d, c.into()),
    }?;
    s.play()?;
    Ok(s)
}

/// Called every frame. Opens the speaker when something plays and closes it again later.
pub fn tick(paused: bool) {
    let busy = {
        let mut m = mix();
        (m.paused, m.alone) = (paused, 0);
        !m.voices.is_empty()
    };
    if cfg!(test) {
        return;
    }
    OUT.with_borrow_mut(|o| {
        o.idle = if busy { 0 } else { o.idle.saturating_add(1) };
        o.wait = o.wait.saturating_sub(1);
        if o.idle > 600 {
            o.stream = None;
        } else if busy && o.stream.is_none() && o.wait == 0 {
            o.wait = 300;
            o.stream = open().inspect_err(|e| log::warn!("no sound: {e}")).ok();
        }
    });
}
/// Lets go of the speaker while the app is in the background.
pub fn sleep() {
    OUT.with_borrow_mut(|o| o.stream = None);
}
pub fn busy() -> bool {
    !mix().voices.is_empty()
}
/// Where the listener is and which way is right.
pub fn listen(ear: Vec3, right: Vec3) {
    let mut m = mix();
    (m.ear, m.right) = (ear, right);
}
pub fn play(clip: Arc<Clip>, volume: f32, pitch: f32, looped: bool, place: Option<(Vec3, f32)>, owner: Option<Id>) {
    let mut m = mix();
    if m.voices.len() >= 48 {
        // Make room by ending the oldest sound that would end anyway.
        match m.voices.iter().position(|v| !v.looped) {
            Some(i) => drop(m.voices.remove(i)),
            None => return,
        }
    }
    m.voices.push(Voice { owner, clip, at: 0.0, volume, pitch, looped, place, now: None });
}
/// Starts an object's Audio Source from the beginning.
pub fn start(id: Id, a: &AudioSource, pos: Vec3) -> bool {
    stop(id);
    let Some(c) = crate::assets::sound(&a.sound) else { return false };
    play(c, a.volume, a.pitch, a.looped, a.in_world.then_some((pos, a.range)), Some(id));
    true
}
/// Follows the settings and place of an Audio Source that plays.
pub fn follow(id: Id, a: &AudioSource, pos: Vec3) {
    for v in mix().voices.iter_mut().filter(|v| v.owner == Some(id)) {
        (v.volume, v.pitch, v.looped, v.place) = (a.volume, a.pitch, a.looped, a.in_world.then_some((pos, a.range)));
    }
}
pub fn playing(id: Id) -> bool {
    mix().voices.iter().any(|v| v.owner == Some(id))
}
pub fn stop(id: Id) {
    mix().voices.retain(|v| v.owner != Some(id));
}
/// Ends the sounds of objects that are gone or switched off.
pub fn keep(alive: impl Fn(Id) -> bool) {
    mix().voices.retain(|v| v.owner.is_none_or(&alive));
}
pub fn stop_all() {
    mix().voices.clear();
}

#[cfg(test)]
pub mod tests {
    use super::*;

    fn tone(rate: u32, n: usize) -> Clip {
        Clip { rate, channels: 1, data: vec![16384; n] }
    }
    /// A WAV file with the given samples.
    pub fn wav(rate: u32, s: &[i16]) -> Vec<u8> {
        let n = s.len() as u32 * 2;
        let mut v = [b"RIFF".as_slice(), &(36 + n).to_le_bytes(), b"WAVEfmt ", &16u32.to_le_bytes(), &1u16.to_le_bytes(), &1u16.to_le_bytes(), &rate.to_le_bytes(), &(rate * 2).to_le_bytes(), &2u16.to_le_bytes(), &16u16.to_le_bytes(), b"data", &n.to_le_bytes()].concat();
        v.extend(s.iter().flat_map(|x| x.to_le_bytes()));
        v
    }

    #[test]
    fn wav_files_are_read() {
        let s: Vec<i16> = (0..8000).map(|i| (i % 100) * 100).collect();
        let c = decode(&wav(8000, &s), "a.wav").unwrap();
        assert_eq!((c.rate, c.channels, c.seconds()), (8000, 1, 1.0));
        assert!(c.data == s);
        assert!(decode(b"not a sound at all", "a.mp3").is_err());
    }
    #[test]
    fn sounds_mix_end_and_fade_with_distance() {
        let mut m = Mixer { right: Vec3::X, ..Default::default() };
        let v = |place, looped| Voice { owner: None, clip: Arc::new(tone(100, 100)), at: 0.0, volume: 1.0, pitch: 1.0, looped, place, now: None };
        let mut out = [0.0; 100];
        // Half speed output: 50 stereo frames cover half the clip.
        m.voices.push(v(None, false));
        m.mix(&mut out, 2, 100);
        assert!((out[0] - 0.5).abs() < 0.01 && (out[99] - 0.5).abs() < 0.01);
        m.mix(&mut out, 2, 100);
        m.alone = 0;
        m.mix(&mut out, 2, 100);
        assert!(m.voices.is_empty() && out[0] == 0.0);
        m.alone = 0;
        m.voices.push(v(Some((Vec3::X * 5.0, 10.0)), true));
        m.mix(&mut out, 2, 100);
        assert!(out[1] > out[0] * 2.0 && out[1] < 0.2, "from the right and quieter: {out:?}");
        // No sign of life for over a second: silence, but nothing is lost.
        m.mix(&mut out, 2, 100);
        m.mix(&mut out, 2, 100);
        assert!(out[0] == 0.0 && m.voices.len() == 1);
    }
}
