//! Real-time synchronized audio preview powered by Windows Media Foundation
//! (`IMFSourceReader`) and WASAPI (`IAudioClient` / `IAudioRenderClient`).
//!
//! Decodes audio on a dedicated thread into the exact WASAPI shared-mode mix
//! format, supporting seeking, volume/mute, speed preview, and graceful
//! silent fallback when no audio output device is present.

use std::path::PathBuf;
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::Duration;

use crate::util;

/// Ceilings for audio preview buffers: at most ~1 MiB per decoded chunk and
/// a bounded carry queue, independent of what the container/MF reports.
const MAX_AUDIO_CHUNK_BYTES: usize = 1024 * 1024;
const MAX_AUDIO_CHUNK_SAMPLES: usize = MAX_AUDIO_CHUNK_BYTES / 4;
const MAX_AUDIO_CARRY_SAMPLES: usize = MAX_AUDIO_CHUNK_SAMPLES * 2;
const MAX_AUDIO_WRITE_FRAMES: usize = 16_384;
const MAX_WASAPI_BUFFER_FRAMES: u32 = 1_000_000;
const WORKER_JOIN_TIMEOUT: Duration = Duration::from_millis(750);

fn time_to_100ns(time_secs: f64) -> i64 {
    if !time_secs.is_finite() {
        return 0;
    }
    (time_secs.clamp(0.0, 100.0 * 365.0 * 86_400.0) * 10_000_000.0).round() as i64
}

#[derive(Clone)]
struct AudioCommand {
    playing: bool,
    media_id: u64,
    path: Option<PathBuf>,
    target_time: f64,
    seek_seq: u64,
    volume: f32,
    muted: bool,
    speed: f64,
    shutdown: bool,
}

pub struct AudioEngine {
    shared: Arc<(Mutex<AudioCommand>, Condvar)>,
    handle: Option<thread::JoinHandle<()>>,
    last_media: Option<u64>,
    last_playing: bool,
    last_sent_time: f64,
    seek_seq: u64,
    started: bool,
}

impl AudioEngine {
    pub fn start() -> Self {
        let shared = Arc::new((
            Mutex::new(AudioCommand {
                playing: false,
                media_id: 0,
                path: None,
                target_time: 0.0,
                seek_seq: 0,
                volume: 1.0,
                muted: false,
                speed: 1.0,
                shutdown: false,
            }),
            Condvar::new(),
        ));

        Self {
            shared,
            handle: None,
            last_media: None,
            last_playing: false,
            last_sent_time: 0.0,
            seek_seq: 0,
            started: false,
        }
    }

    /// Start the WASAPI/MF worker on the first actual playback. Importing or
    /// simply opening the app no longer opens an audio device.
    fn ensure_started(&mut self) {
        if self.started {
            return;
        }
        self.started = true;
        let clone = Arc::clone(&self.shared);
        self.handle = Some(thread::spawn(move || audio_worker_loop(clone)));
    }

    pub fn update(
        &mut self,
        source: Option<(u64, PathBuf)>,
        playhead: f64,
        playing: bool,
        volume: f32,
        muted: bool,
        speed: f64,
    ) {
        let safe_playhead = if playhead.is_finite() {
            playhead.max(0.0)
        } else {
            0.0
        };
        let safe_volume = if volume.is_finite() {
            volume.clamp(0.0, 1.0)
        } else {
            1.0
        };
        let safe_speed = if speed.is_finite() {
            speed.clamp(0.25, 4.0)
        } else {
            1.0
        };
        let jump_threshold = (0.18 * safe_speed).max(0.18);
        let media_id = source.as_ref().map(|(id, _)| *id);
        let path = source.map(|(_, p)| p);
        let jumped = self.last_media != media_id
            || (!self.last_playing && playing)
            || (playing && (safe_playhead - self.last_sent_time).abs() > jump_threshold);

        self.last_media = media_id;
        self.last_playing = playing;
        if playing || jumped {
            self.last_sent_time = safe_playhead;
        }
        if playing && media_id.is_some() {
            self.ensure_started();
        }

        let (lock, cvar) = &*self.shared;
        if let Ok(mut guard) = lock.lock() {
            if jumped {
                self.seek_seq = self.seek_seq.wrapping_add(1);
                guard.seek_seq = self.seek_seq;
                guard.target_time = safe_playhead;
            }
            guard.playing = playing && media_id.is_some();
            guard.media_id = media_id.unwrap_or(0);
            guard.path = path;
            guard.volume = safe_volume;
            guard.muted = muted;
            guard.speed = safe_speed;
            cvar.notify_one();
        }
    }

    pub fn force_seek(&mut self, playhead: f64) {
        self.last_sent_time = playhead;
        let (lock, cvar) = &*self.shared;
        if let Ok(mut guard) = lock.lock() {
            self.seek_seq = self.seek_seq.wrapping_add(1);
            guard.seek_seq = self.seek_seq;
            guard.target_time = playhead.max(0.0);
            cvar.notify_one();
        }
    }
}

impl Drop for AudioEngine {
    fn drop(&mut self) {
        let (lock, cvar) = &*self.shared;
        if let Ok(mut guard) = lock.lock() {
            guard.shutdown = true;
            guard.playing = false;
            cvar.notify_all();
        }
        util::join_thread_bounded(self.handle.take(), WORKER_JOIN_TIMEOUT);
    }
}

#[cfg(windows)]
fn audio_worker_loop(shared: Arc<(Mutex<AudioCommand>, Condvar)>) {
    let _mf = match imp::ComMfGuard::init() {
        Ok(g) => g,
        Err(_) => return,
    };

    let mut sink: Option<imp::WasapiSink> = imp::WasapiSink::open().ok();
    let mut reader: Option<(u64, PathBuf, imp::AudioReader)> = None;
    let mut active_seek_seq = 0u64;
    let mut pcm_carry: Vec<f32> = Vec::new();
    let mut carry_offset = 0usize;
    let mut resample_pos = 0.0f64;

    loop {
        let cmd = {
            let (lock, cvar) = &*shared;
            let Ok(mut guard) = lock.lock() else {
                return;
            };
            while !guard.playing && !guard.shutdown {
                if let Some(s) = sink.as_mut() {
                    s.stop_and_reset();
                }
                guard = match cvar.wait(guard) {
                    Ok(g) => g,
                    Err(_) => return,
                };
            }
            if guard.shutdown {
                return;
            }
            guard.clone()
        };

        if cmd.shutdown {
            return;
        }

        if sink.is_none() {
            match imp::WasapiSink::open() {
                Ok(s) => {
                    sink = Some(s);
                    reader = None;
                }
                Err(_) => {
                    thread::sleep(std::time::Duration::from_millis(250));
                    continue;
                }
            }
        }
        let Some(sink) = sink.as_mut() else {
            continue;
        };

        let Some(path) = cmd.path.as_ref() else {
            thread::sleep(std::time::Duration::from_millis(15));
            continue;
        };

        let need_open = match &reader {
            Some((id, p, _)) => *id != cmd.media_id || p != path,
            None => true,
        };
        if need_open {
            reader = None;
            pcm_carry.clear();
            carry_offset = 0;
            resample_pos = 0.0;
            if let Ok(r) = imp::AudioReader::open(path, sink.sample_rate, sink.channels) {
                reader = Some((cmd.media_id, path.clone(), r));
                active_seek_seq = cmd.seek_seq.wrapping_sub(1);
            } else {
                // Clip has no audio or unsupported audio codec; sleep quietly until paused or changed.
                thread::sleep(std::time::Duration::from_millis(40));
                continue;
            }
        }

        let Some((_, _, r)) = reader.as_mut() else {
            continue;
        };

        if active_seek_seq != cmd.seek_seq {
            active_seek_seq = cmd.seek_seq;
            pcm_carry.clear();
            carry_offset = 0;
            resample_pos = 0.0;
            sink.stop_and_reset();
            let _ = r.seek(cmd.target_time);
        }

        sink.ensure_started();

        let available_frames = sink.available_frames().min(MAX_AUDIO_WRITE_FRAMES);
        if available_frames == 0 {
            thread::sleep(std::time::Duration::from_millis(8));
            continue;
        }

        let channels = (sink.channels as usize).max(1);
        let speed = cmd.speed.clamp(0.25, 4.0);
        let gain = if cmd.muted { 0.0 } else { cmd.volume };

        // Refill decoded carry buffer until enough source frames for this WASAPI write,
        // but never let the carry buffer grow beyond a fixed sample budget.
        let needed_src_frames = ((available_frames as f64 * speed).ceil() as usize)
            .saturating_add(2)
            .min(MAX_AUDIO_CARRY_SAMPLES / channels);
        let mut read_failed = false;
        let mut hit_eof = false;
        let mut chunks_read = 0usize;
        while (pcm_carry.len().saturating_sub(carry_offset)) / channels < needed_src_frames
            && chunks_read < 4
        {
            chunks_read += 1;
            match r.read_chunk() {
                Ok(Some(chunk)) => {
                    if carry_offset > 0 {
                        pcm_carry.drain(..carry_offset);
                        carry_offset = 0;
                    }
                    if chunk.is_empty() {
                        break;
                    }
                    let remaining = MAX_AUDIO_CARRY_SAMPLES.saturating_sub(pcm_carry.len());
                    let keep = (chunk.len().min(remaining) / channels) * channels;
                    if keep == 0 {
                        break;
                    }
                    pcm_carry.extend_from_slice(&chunk[..keep]);
                    if keep < chunk.len() {
                        break;
                    }
                }
                Ok(None) => {
                    hit_eof = true;
                    break;
                }
                Err(_) => {
                    read_failed = true;
                    break;
                }
            }
        }
        if read_failed {
            reader = None;
        }

        let avail_src_frames = (pcm_carry.len().saturating_sub(carry_offset)) / channels;
        if avail_src_frames == 0 {
            thread::sleep(std::time::Duration::from_millis(12));
            continue;
        }

        let writable = if (speed - 1.0).abs() < 0.01 {
            available_frames.min(avail_src_frames)
        } else {
            available_frames
                .min(((avail_src_frames.saturating_sub(1)) as f64 / speed).floor() as usize)
        };

        if writable == 0 {
            if hit_eof {
                pcm_carry.clear();
                carry_offset = 0;
                resample_pos = 0.0;
                thread::sleep(std::time::Duration::from_millis(12));
            } else {
                thread::sleep(std::time::Duration::from_millis(8));
            }
            continue;
        }

        let mut out = vec![0.0f32; writable * channels];
        if (speed - 1.0).abs() < 0.01 {
            let src = &pcm_carry[carry_offset..carry_offset + writable * channels];
            for (dst, &s) in out.iter_mut().zip(src.iter()) {
                *dst = (s * gain).clamp(-1.0, 1.0);
            }
            carry_offset += writable * channels;
        } else {
            for f in 0..writable {
                let idx0 = (resample_pos.floor() as usize).min(avail_src_frames.saturating_sub(1));
                let idx1 = (idx0 + 1).min(avail_src_frames.saturating_sub(1));
                let frac = (resample_pos - idx0 as f64) as f32;
                for c in 0..channels {
                    let s0 = pcm_carry[carry_offset + idx0 * channels + c];
                    let s1 = pcm_carry[carry_offset + idx1 * channels + c];
                    let sample = s0 + (s1 - s0) * frac;
                    out[f * channels + c] = (sample * gain).clamp(-1.0, 1.0);
                }
                resample_pos += speed;
            }
            let consumed = resample_pos.floor() as usize;
            resample_pos -= consumed as f64;
            carry_offset = (carry_offset + consumed * channels).min(pcm_carry.len());
        }

        sink.write_frames(&out, writable);
    }
}

#[cfg(not(windows))]
fn audio_worker_loop(_shared: Arc<(Mutex<AudioCommand>, Condvar)>) {}

#[cfg(windows)]
mod imp {
    use std::path::Path;

    use windows::core::{GUID, HSTRING};
    use windows::Win32::Foundation::{RPC_E_CHANGED_MODE, S_FALSE, S_OK};
    use windows::Win32::Media::Audio::{
        eConsole, eRender, IAudioClient, IAudioRenderClient, IMMDeviceEnumerator,
        MMDeviceEnumerator, AUDCLNT_SHAREMODE_SHARED, WAVEFORMATEX, WAVEFORMATEXTENSIBLE,
    };
    use windows::Win32::Media::MediaFoundation::{
        IMFMediaBuffer, IMFMediaType, IMFSample, IMFSourceReader, MFAudioFormat_Float,
        MFCreateMediaType, MFCreateSourceReaderFromURL, MFMediaType_Audio, MFShutdown, MFStartup,
        MFSTARTUP_NOSOCKET, MF_MT_AUDIO_BITS_PER_SAMPLE, MF_MT_AUDIO_NUM_CHANNELS,
        MF_MT_AUDIO_SAMPLES_PER_SECOND, MF_MT_MAJOR_TYPE, MF_MT_SUBTYPE,
        MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED, MF_SOURCE_READERF_ENDOFSTREAM,
        MF_SOURCE_READERF_ERROR, MF_SOURCE_READER_ALL_STREAMS, MF_SOURCE_READER_FIRST_AUDIO_STREAM, MF_VERSION,
    };
    use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_ALL,
        COINIT_MULTITHREADED,
    };

    const WAVE_FORMAT_PCM: u16 = 1;
    const WAVE_FORMAT_IEEE_FLOAT: u16 = 3;
    const WAVE_FORMAT_EXTENSIBLE: u16 = 0xFFFE;
    const SUBTYPE_PCM: GUID = GUID::from_u128(0x0000_0001_0000_0010_8000_00aa_0038_9b71);
    const SUBTYPE_IEEE_FLOAT: GUID = GUID::from_u128(0x0000_0003_0000_0010_8000_00aa_0038_9b71);

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum MixFormat {
        Float32,
        Pcm16,
        Pcm32,
    }

    impl MixFormat {
        fn block_align(self, channels: usize) -> Option<usize> {
            let bytes_per_sample = match self {
                Self::Float32 | Self::Pcm32 => 4usize,
                Self::Pcm16 => 2usize,
            };
            channels.checked_mul(bytes_per_sample)
        }
    }

    fn classify_mix_format(
        tag: u16,
        bits: u16,
        subformat: Option<GUID>,
    ) -> Result<MixFormat, String> {
        match tag {
            WAVE_FORMAT_IEEE_FLOAT if bits == 32 => Ok(MixFormat::Float32),
            WAVE_FORMAT_PCM if bits == 16 => Ok(MixFormat::Pcm16),
            WAVE_FORMAT_PCM if bits == 32 => Ok(MixFormat::Pcm32),
            WAVE_FORMAT_EXTENSIBLE => match subformat {
                Some(sub) if sub == SUBTYPE_IEEE_FLOAT && bits == 32 => Ok(MixFormat::Float32),
                Some(sub) if sub == SUBTYPE_PCM && bits == 16 => Ok(MixFormat::Pcm16),
                Some(sub) if sub == SUBTYPE_PCM && bits == 32 => Ok(MixFormat::Pcm32),
                _ => Err(format!(
                    "Unsupported extensible audio mix format ({bits}-bit)."
                )),
            },
            _ => Err(format!("Unsupported audio mix format (tag {tag}, {bits}-bit).")),
        }
    }

    fn mix_format_from_waveformat(fmt_ptr: *const WAVEFORMATEX) -> Result<MixFormat, String> {
        if fmt_ptr.is_null() {
            return Err("Audio mix format pointer is null.".to_owned());
        }
        // SAFETY: fmt_ptr is non-null and points to a valid WAVEFORMATEX
        // returned by IAudioClient::GetMixFormat.
        let fmt = unsafe { &*fmt_ptr };
        let tag = fmt.wFormatTag;
        let bits = fmt.wBitsPerSample;
        if tag == WAVE_FORMAT_EXTENSIBLE {
            if fmt.cbSize < 22 {
                return Err("Extensible audio mix format is truncated.".to_owned());
            }
            // SAFETY: cbSize >= 22 guarantees a complete WAVEFORMATEXTENSIBLE
            // (18-byte WAVEFORMATEX + 22 extension bytes) at this pointer.
            let ext = unsafe { std::ptr::read_unaligned(fmt_ptr.cast::<WAVEFORMATEXTENSIBLE>()) };
            // SAFETY: reading a packed field via pointer without creating
            // an unaligned reference.
            let sub = unsafe { std::ptr::addr_of!(ext.SubFormat).read_unaligned() };
            classify_mix_format(tag, bits, Some(sub))
        } else {
            classify_mix_format(tag, bits, None)
        }
    }

    fn checked_frame_span(
        frame_count: usize,
        channels: u16,
        buffer_frames: u32,
        input_len: usize,
    ) -> Option<usize> {
        if frame_count == 0
            || channels == 0
            || frame_count > buffer_frames as usize
            || frame_count > u32::MAX as usize
        {
            return None;
        }
        let total_samples = frame_count.checked_mul(usize::from(channels))?;
        if input_len < total_samples {
            return None;
        }
        Some(total_samples)
    }

    fn decode_float_chunk(bytes: &[u8]) -> Result<Vec<f32>, String> {
        if !bytes.len().is_multiple_of(4) || bytes.len() > super::MAX_AUDIO_CHUNK_BYTES {
            return Err("Audio chunk size is outside the supported range.".to_owned());
        }
        Ok(bytes
            .as_chunks::<4>()
            .0
            .iter()
            .map(|b| f32::from_le_bytes(*b))
            .collect())
    }

    pub struct ComMfGuard {
        com: bool,
        mf: bool,
    }

    impl ComMfGuard {
        pub fn init() -> Result<Self, String> {
            let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
            let com = if hr == S_OK || hr == S_FALSE {
                true
            } else if hr == RPC_E_CHANGED_MODE {
                false
            } else {
                return Err(format!("COM failed: {hr:?}"));
            };
            if let Err(e) = unsafe { MFStartup(MF_VERSION, MFSTARTUP_NOSOCKET) } {
                if com {
                    unsafe { CoUninitialize() };
                }
                return Err(format!("MFStartup failed: {e}"));
            }
            Ok(Self { com, mf: true })
        }
    }

    impl Drop for ComMfGuard {
        fn drop(&mut self) {
            if self.mf {
                let _ = unsafe { MFShutdown() };
            }
            if self.com {
                unsafe { CoUninitialize() };
            }
        }
    }

    pub struct WasapiSink {
        client: IAudioClient,
        render: IAudioRenderClient,
        buffer_frames: u32,
        pub sample_rate: u32,
        pub channels: u16,
        format: MixFormat,
        started: bool,
    }

    impl WasapiSink {
        pub fn open() -> Result<Self, String> {
            let enumerator: IMMDeviceEnumerator =
                unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }
                    .map_err(|e| format!("MMDeviceEnumerator: {e}"))?;
            let device = unsafe { enumerator.GetDefaultAudioEndpoint(eRender, eConsole) }
                .map_err(|e| format!("GetDefaultAudioEndpoint: {e}"))?;
            let client: IAudioClient = unsafe { device.Activate(CLSCTX_ALL, None) }
                .map_err(|e| format!("Activate IAudioClient: {e}"))?;

            let fmt_ptr =
                unsafe { client.GetMixFormat() }.map_err(|e| format!("GetMixFormat: {e}"))?;
            struct MixFmtGuard(*mut WAVEFORMATEX);
            impl Drop for MixFmtGuard {
                fn drop(&mut self) {
                    if !self.0.is_null() {
                        unsafe { CoTaskMemFree(Some(self.0.cast())) };
                    }
                }
            }
            let _fmt_guard = MixFmtGuard(fmt_ptr);
            if fmt_ptr.is_null() {
                return Err("GetMixFormat returned a null format.".to_owned());
            }
            let fmt = unsafe { &*fmt_ptr };
            let sample_rate = fmt.nSamplesPerSec;
            let channels = fmt.nChannels;
            if !(8_000..=768_000).contains(&sample_rate)
                || channels == 0
                || channels > 32
            {
                return Err("Audio mix format has invalid rate or channel count.".to_owned());
            }
            let format = mix_format_from_waveformat(fmt_ptr)?;
            let expected_block = format
                .block_align(channels as usize)
                .ok_or_else(|| "Audio mix format block alignment overflowed.".to_owned())?;
            if fmt.nBlockAlign as usize != expected_block {
                return Err("Audio mix format has inconsistent block alignment.".to_owned());
            }

            // 100ms shared buffer (in 100ns units).
            unsafe {
                client
                    .Initialize(AUDCLNT_SHAREMODE_SHARED, 0, 1_000_000, 0, fmt_ptr, None)
                    .map_err(|e| format!("IAudioClient::Initialize: {e}"))?;
            }
            let buffer_frames =
                unsafe { client.GetBufferSize() }.map_err(|e| format!("GetBufferSize: {e}"))?;
            let max_buffer_frames = sample_rate
                .saturating_mul(2)
                .min(super::MAX_WASAPI_BUFFER_FRAMES);
            if buffer_frames == 0 || buffer_frames > max_buffer_frames {
                return Err("Audio mix buffer size is out of range.".to_owned());
            }
            let render: IAudioRenderClient = unsafe { client.GetService() }
                .map_err(|e| format!("GetService IAudioRenderClient: {e}"))?;

            Ok(Self {
                client,
                render,
                buffer_frames,
                sample_rate,
                channels,
                format,
                started: false,
            })
        }

        pub fn ensure_started(&mut self) {
            if !self.started && unsafe { self.client.Start() }.is_ok() {
                self.started = true;
            }
        }

        pub fn stop_and_reset(&mut self) {
            if self.started {
                let _ = unsafe { self.client.Stop() };
                let _ = unsafe { self.client.Reset() };
                self.started = false;
            }
        }

        pub fn available_frames(&self) -> usize {
            let padding = unsafe { self.client.GetCurrentPadding() }.unwrap_or(self.buffer_frames);
            if padding > self.buffer_frames {
                return 0;
            }
            self.buffer_frames.saturating_sub(padding) as usize
        }

        pub fn write_frames(&self, interleaved_f32: &[f32], frame_count: usize) {
            let Some(total_samples) = checked_frame_span(
                frame_count,
                self.channels,
                self.buffer_frames,
                interleaved_f32.len(),
            ) else {
                return;
            };
            let Ok(ptr) = (unsafe { self.render.GetBuffer(frame_count as u32) }) else {
                return;
            };
            if ptr.is_null() {
                let _ = unsafe { self.render.ReleaseBuffer(frame_count as u32, 0) };
                return;
            }
            unsafe {
                match self.format {
                    MixFormat::Float32 => {
                        std::ptr::copy_nonoverlapping(
                            interleaved_f32.as_ptr().cast::<u8>(),
                            ptr.cast::<u8>(),
                            total_samples * std::mem::size_of::<f32>(),
                        );
                    }
                    MixFormat::Pcm16 => {
                        for (i, &sample) in interleaved_f32[..total_samples].iter().enumerate() {
                            let value = (sample.clamp(-1.0, 1.0) * 32767.0) as i16;
                            ptr.cast::<i16>().add(i).write_unaligned(value);
                        }
                    }
                    MixFormat::Pcm32 => {
                        for (i, &sample) in interleaved_f32[..total_samples].iter().enumerate() {
                            let value =
                                (f64::from(sample.clamp(-1.0, 1.0)) * 2_147_483_647.0) as i32;
                            ptr.cast::<i32>().add(i).write_unaligned(value);
                        }
                    }
                }
                let _ = self.render.ReleaseBuffer(frame_count as u32, 0);
            }
        }
    }

    pub struct AudioReader {
        reader: IMFSourceReader,
    }

    impl AudioReader {
        pub fn open(path: &Path, sample_rate: u32, channels: u16) -> Result<Self, String> {
            if !(8_000..=768_000).contains(&sample_rate) || channels == 0 || channels > 32 {
                return Err("Requested audio preview format is out of range.".to_owned());
            }
            let url = HSTRING::from(path.as_os_str());
            let reader: IMFSourceReader = unsafe { MFCreateSourceReaderFromURL(&url, None) }
                .map_err(|e| format!("Audio reader open failed: {e}"))?;
            let all = MF_SOURCE_READER_ALL_STREAMS.0 as u32;
            let first_audio = MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32;
            unsafe {
                reader
                    .SetStreamSelection(all, false)
                    .map_err(|e| format!("Audio stream deselect: {e}"))?;
                reader
                    .SetStreamSelection(first_audio, true)
                    .map_err(|e| format!("Audio stream select: {e}"))?;
            }

            let media_type: IMFMediaType =
                unsafe { MFCreateMediaType() }.map_err(|e| format!("MFCreateMediaType: {e}"))?;
            unsafe {
                media_type
                    .SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)
                    .map_err(|e| format!("SetGUID audio: {e}"))?;
                media_type
                    .SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_Float)
                    .map_err(|e| format!("SetGUID float: {e}"))?;
                media_type
                    .SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, sample_rate)
                    .map_err(|e| format!("Set sample rate: {e}"))?;
                media_type
                    .SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, channels as u32)
                    .map_err(|e| format!("Set channels: {e}"))?;
                media_type
                    .SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 32)
                    .map_err(|e| format!("Set bps: {e}"))?;
                reader
                    .SetCurrentMediaType(first_audio, None, &media_type)
                    .map_err(|e| format!("Audio SetCurrentMediaType: {e}"))?;
            }

            let out = Self { reader };
            out.verify_output_format(sample_rate, channels)?;
            Ok(out)
        }

        fn verify_output_format(&self, sample_rate: u32, channels: u16) -> Result<(), String> {
            let first_audio = MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32;
            let actual: IMFMediaType = unsafe { self.reader.GetCurrentMediaType(first_audio) }
                .map_err(|e| format!("Audio GetCurrentMediaType failed: {e}"))?;
            let subtype = unsafe { actual.GetGUID(&MF_MT_SUBTYPE) }
                .map_err(|e| format!("Audio subtype unavailable: {e}"))?;
            let bits = unsafe { actual.GetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE) }
                .map_err(|e| format!("Audio bit depth unavailable: {e}"))?;
            let actual_channels = unsafe { actual.GetUINT32(&MF_MT_AUDIO_NUM_CHANNELS) }
                .map_err(|e| format!("Audio channel count unavailable: {e}"))?;
            let actual_rate = unsafe { actual.GetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND) }
                .map_err(|e| format!("Audio sample rate unavailable: {e}"))?;
            if subtype != MFAudioFormat_Float
                || bits != 32
                || actual_channels != u32::from(channels)
                || actual_rate != sample_rate
            {
                return Err("Audio decoder did not produce the requested float format.".to_owned());
            }
            Ok(())
        }

        pub fn seek(&self, time_secs: f64) -> Result<(), String> {
            let target_ns = super::time_to_100ns(time_secs);
            let pos = PROPVARIANT::from(target_ns);
            unsafe {
                self.reader
                    .SetCurrentPosition(&windows::core::GUID::zeroed(), &pos)
                    .map_err(|e| format!("Audio seek failed: {e}"))?;
            }
            Ok(())
        }

        pub fn read_chunk(&self) -> Result<Option<Vec<f32>>, String> {
            let first_audio = MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32;
            for _ in 0..4 {
                let mut flags = 0u32;
                let mut ts = 0i64;
                let mut sample: Option<IMFSample> = None;
                unsafe {
                    self.reader
                        .ReadSample(
                            first_audio,
                            0,
                            None,
                            Some(&mut flags),
                            Some(&mut ts),
                            Some(&mut sample),
                        )
                        .map_err(|e| format!("Audio ReadSample: {e}"))?;
                }
                if (flags & MF_SOURCE_READERF_ERROR.0 as u32) != 0 {
                    return Err("Media Foundation reported an audio decoding error.".to_owned());
                }
                if (flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32) != 0 {
                    return Ok(None);
                }
                if (flags & MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED.0 as u32) != 0 {
                    return Err("Audio stream format changed during preview.".to_owned());
                }
                if let Some(sample) = sample {
                    let buffer: IMFMediaBuffer = unsafe { sample.ConvertToContiguousBuffer() }
                        .map_err(|e| format!("Audio buffer: {e}"))?;
                    let mut data: *mut u8 = std::ptr::null_mut();
                    let mut cur_len = 0u32;
                    unsafe { buffer.Lock(&mut data, None, Some(&mut cur_len)) }
                        .map_err(|e| format!("Audio lock: {e}"))?;
                    struct Unlock<'a>(&'a IMFMediaBuffer);
                    impl Drop for Unlock<'_> {
                        fn drop(&mut self) {
                            let _ = unsafe { self.0.Unlock() };
                        }
                    }
                    let _g = Unlock(&buffer);
                    let len = cur_len as usize;
                    if data.is_null() {
                        return Err("Audio decoder returned a null buffer.".to_owned());
                    }
                    if !len.is_multiple_of(4) || len > super::MAX_AUDIO_CHUNK_BYTES {
                        return Err("Audio chunk size is outside the supported range.".to_owned());
                    }
                    if len == 0 {
                        return Ok(Some(Vec::new()));
                    }
                    let slice = unsafe { std::slice::from_raw_parts(data.cast::<u8>(), len) };
                    return decode_float_chunk(slice).map(Some);
                }
            }
            Ok(None)
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use crate::engine::audio::time_to_100ns;

        fn wave_format(tag: u16, bits: u16, channels: u16, cb_size: u16) -> WAVEFORMATEX {
            let mut fmt: WAVEFORMATEX = unsafe { std::mem::zeroed() };
            fmt.wFormatTag = tag;
            fmt.nChannels = channels;
            fmt.nSamplesPerSec = 48_000;
            fmt.nAvgBytesPerSec = 48_000 * u32::from(channels) * u32::from(bits) / 8;
            fmt.nBlockAlign = channels * (bits / 8);
            fmt.wBitsPerSample = bits;
            fmt.cbSize = cb_size;
            fmt
        }

        fn extensible_format(bits: u16, sub: GUID) -> WAVEFORMATEXTENSIBLE {
            WAVEFORMATEXTENSIBLE {
                Format: wave_format(WAVE_FORMAT_EXTENSIBLE, bits, 2, 22),
                dwChannelMask: 3,
                SubFormat: sub,
                ..Default::default()
            }
        }

        #[test]
        fn mix_format_validation_accepts_only_supported_pcm_and_float() {
            assert_eq!(
                classify_mix_format(WAVE_FORMAT_IEEE_FLOAT, 32, None).expect("float32"),
                MixFormat::Float32
            );
            assert_eq!(
                classify_mix_format(WAVE_FORMAT_PCM, 16, None).expect("pcm16"),
                MixFormat::Pcm16
            );
            assert_eq!(
                classify_mix_format(WAVE_FORMAT_PCM, 32, None).expect("pcm32"),
                MixFormat::Pcm32
            );
            assert_eq!(
                classify_mix_format(WAVE_FORMAT_EXTENSIBLE, 16, Some(SUBTYPE_PCM))
                    .expect("extensible pcm16"),
                MixFormat::Pcm16
            );
            assert_eq!(
                classify_mix_format(WAVE_FORMAT_EXTENSIBLE, 32, Some(SUBTYPE_IEEE_FLOAT))
                    .expect("extensible float32"),
                MixFormat::Float32
            );
            assert!(classify_mix_format(WAVE_FORMAT_PCM, 24, None).is_err());
            assert!(classify_mix_format(WAVE_FORMAT_IEEE_FLOAT, 64, None).is_err());
            assert!(classify_mix_format(WAVE_FORMAT_EXTENSIBLE, 16, None).is_err());
            assert!(
                classify_mix_format(WAVE_FORMAT_EXTENSIBLE, 24, Some(SUBTYPE_PCM)).is_err()
            );
            assert!(classify_mix_format(0x0161, 16, None).is_err());

            let plain = wave_format(WAVE_FORMAT_PCM, 16, 2, 0);
            assert_eq!(
                mix_format_from_waveformat(std::ptr::addr_of!(plain)).expect("pcm16 pointer"),
                MixFormat::Pcm16
            );
            let ext = extensible_format(32, SUBTYPE_IEEE_FLOAT);
            let ext_ptr = std::ptr::addr_of!(ext).cast::<WAVEFORMATEX>();
            assert_eq!(
                mix_format_from_waveformat(ext_ptr).expect("extensible pointer"),
                MixFormat::Float32
            );

            let mut truncated = extensible_format(16, SUBTYPE_PCM);
            truncated.Format.cbSize = 0;
            assert!(
                mix_format_from_waveformat(std::ptr::addr_of!(truncated).cast::<WAVEFORMATEX>())
                    .is_err()
            );
            assert!(mix_format_from_waveformat(std::ptr::null()).is_err());
        }

        #[test]
        fn frame_span_and_float_chunk_validation_bounds_sizes() {
            assert_eq!(checked_frame_span(10, 2, 100, 20), Some(20));
            assert_eq!(checked_frame_span(0, 2, 100, 20), None);
            assert_eq!(checked_frame_span(10, 0, 100, 20), None);
            assert_eq!(checked_frame_span(101, 2, 100, 220), None);
            assert_eq!(checked_frame_span(10, 2, 100, 19), None);
            assert_eq!(checked_frame_span(usize::MAX, 4, u32::MAX, usize::MAX), None);

            let mut bytes = Vec::new();
            bytes.extend_from_slice(&1.0f32.to_le_bytes());
            bytes.extend_from_slice(&(-0.5f32).to_le_bytes());
            assert_eq!(decode_float_chunk(&bytes).expect("valid chunk").len(), 2);
            assert!(decode_float_chunk(&bytes[..3]).is_err());
            assert!(
                decode_float_chunk(&vec![0u8; super::super::MAX_AUDIO_CHUNK_BYTES + 4]).is_err()
            );
        }

        #[test]
        fn preview_timestamps_clamp_non_finite_and_negative_values() {
            assert_eq!(time_to_100ns(f64::NAN), 0);
            assert_eq!(time_to_100ns(f64::INFINITY), 0);
            assert_eq!(time_to_100ns(-5.0), 0);
            assert_eq!(time_to_100ns(1.0), 10_000_000);
            assert!(time_to_100ns(1e30) > 0);
        }
    }
}
