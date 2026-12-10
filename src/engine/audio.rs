//! Real-time synchronized audio preview powered by Windows Media Foundation
//! (`IMFSourceReader`) and WASAPI (`IAudioClient` / `IAudioRenderClient`).
//!
//! Decodes audio on a dedicated thread into the exact WASAPI shared-mode mix
//! format, supporting seeking, volume/mute, speed preview, and graceful
//! silent fallback when no audio output device is present.

use std::path::PathBuf;
use std::sync::{Arc, Condvar, Mutex};
use std::thread;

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
        thread::spawn(move || audio_worker_loop(clone));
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
        let media_id = source.as_ref().map(|(id, _)| *id);
        let path = source.map(|(_, p)| p);
        let jumped = self.last_media != media_id
            || (!self.last_playing && playing)
            || (playing && (playhead - self.last_sent_time).abs() > 0.18);

        self.last_media = media_id;
        self.last_playing = playing;
        if playing || jumped {
            self.last_sent_time = playhead;
        }
        if playing && media_id.is_some() {
            self.ensure_started();
        }

        let (lock, cvar) = &*self.shared;
        if let Ok(mut guard) = lock.lock() {
            if jumped {
                self.seek_seq = self.seek_seq.wrapping_add(1);
                guard.seek_seq = self.seek_seq;
                guard.target_time = playhead.max(0.0);
            }
            guard.playing = playing && media_id.is_some();
            guard.media_id = media_id.unwrap_or(0);
            guard.path = path;
            guard.volume = volume.clamp(0.0, 1.0);
            guard.muted = muted;
            guard.speed = speed.clamp(0.25, 4.0);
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
    }
}

#[cfg(windows)]
fn audio_worker_loop(shared: Arc<(Mutex<AudioCommand>, Condvar)>) {
    let _mf = match imp::ComMfGuard::init() {
        Ok(g) => g,
        Err(_) => return,
    };

    let mut sink = match imp::WasapiSink::open() {
        Ok(s) => s,
        Err(_) => return,
    };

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
                sink.stop_and_reset();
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

        let available_frames = sink.available_frames();
        if available_frames == 0 {
            thread::sleep(std::time::Duration::from_millis(8));
            continue;
        }

        let channels = sink.channels as usize;
        let speed = cmd.speed.clamp(0.25, 4.0);
        let gain = if cmd.muted { 0.0 } else { cmd.volume };

        // Refill decoded carry buffer until enough source frames for this WASAPI write.
        let needed_src_frames = ((available_frames as f64 * speed).ceil() as usize) + 2;
        while (pcm_carry.len().saturating_sub(carry_offset)) / channels < needed_src_frames {
            match r.read_chunk() {
                Ok(Some(mut chunk)) => {
                    if carry_offset > 0 {
                        pcm_carry.drain(..carry_offset);
                        carry_offset = 0;
                    }
                    pcm_carry.append(&mut chunk);
                }
                Ok(None) | Err(_) => break,
            }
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
            thread::sleep(std::time::Duration::from_millis(8));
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

    use windows::core::HSTRING;
    use windows::Win32::Foundation::{RPC_E_CHANGED_MODE, S_FALSE, S_OK};
    use windows::Win32::Media::Audio::{
        eConsole, eRender, IAudioClient, IAudioRenderClient, IMMDeviceEnumerator,
        MMDeviceEnumerator, AUDCLNT_SHAREMODE_SHARED, WAVEFORMATEX,
    };
    use windows::Win32::Media::MediaFoundation::{
        IMFMediaBuffer, IMFMediaType, IMFSample, IMFSourceReader, MFAudioFormat_Float,
        MFCreateMediaType, MFCreateSourceReaderFromURL, MFMediaType_Audio, MFShutdown, MFStartup,
        MFSTARTUP_NOSOCKET, MF_MT_AUDIO_BITS_PER_SAMPLE, MF_MT_AUDIO_NUM_CHANNELS,
        MF_MT_AUDIO_SAMPLES_PER_SECOND, MF_MT_MAJOR_TYPE, MF_MT_SUBTYPE,
        MF_SOURCE_READERF_ENDOFSTREAM, MF_SOURCE_READER_ALL_STREAMS,
        MF_SOURCE_READER_FIRST_AUDIO_STREAM, MF_VERSION,
    };
    use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_ALL,
        COINIT_MULTITHREADED,
    };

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
        bits_per_sample: u16,
        is_float: bool,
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
            let fmt = unsafe { &*fmt_ptr };
            let sample_rate = fmt.nSamplesPerSec;
            let channels = fmt.nChannels.max(1);
            let bits_per_sample = fmt.wBitsPerSample;
            // Shared mode on modern Windows is almost always 32-bit float (tag 3 or 0xFFFE).
            let is_float = bits_per_sample == 32;

            // 100ms shared buffer (in 100ns units).
            unsafe {
                client
                    .Initialize(AUDCLNT_SHAREMODE_SHARED, 0, 1_000_000, 0, fmt_ptr, None)
                    .map_err(|e| format!("IAudioClient::Initialize: {e}"))?;
            }
            let buffer_frames =
                unsafe { client.GetBufferSize() }.map_err(|e| format!("GetBufferSize: {e}"))?;
            let render: IAudioRenderClient = unsafe { client.GetService() }
                .map_err(|e| format!("GetService IAudioRenderClient: {e}"))?;

            Ok(Self {
                client,
                render,
                buffer_frames,
                sample_rate,
                channels,
                bits_per_sample,
                is_float,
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
            self.buffer_frames.saturating_sub(padding) as usize
        }

        pub fn write_frames(&self, interleaved_f32: &[f32], frame_count: usize) {
            if frame_count == 0 {
                return;
            }
            let Ok(ptr) = (unsafe { self.render.GetBuffer(frame_count as u32) }) else {
                return;
            };
            let ch = self.channels as usize;
            let total_samples = frame_count * ch;
            if self.is_float {
                let dst =
                    unsafe { std::slice::from_raw_parts_mut(ptr.cast::<f32>(), total_samples) };
                dst.copy_from_slice(&interleaved_f32[..total_samples]);
            } else if self.bits_per_sample == 16 {
                let dst =
                    unsafe { std::slice::from_raw_parts_mut(ptr.cast::<i16>(), total_samples) };
                for (d, &s) in dst.iter_mut().zip(interleaved_f32[..total_samples].iter()) {
                    *d = (s.clamp(-1.0, 1.0) * 32767.0) as i16;
                }
            }
            let _ = unsafe { self.render.ReleaseBuffer(frame_count as u32, 0) };
        }
    }

    pub struct AudioReader {
        reader: IMFSourceReader,
    }

    impl AudioReader {
        pub fn open(path: &Path, sample_rate: u32, channels: u16) -> Result<Self, String> {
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

            Ok(Self { reader })
        }

        pub fn seek(&self, time_secs: f64) -> Result<(), String> {
            let target_ns = (time_secs.max(0.0) * 10_000_000.0).round() as i64;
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
                if (flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32) != 0 {
                    return Ok(None);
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
                    let float_count = (cur_len as usize) / 4;
                    if data.is_null() || float_count == 0 {
                        return Ok(Some(Vec::new()));
                    }
                    let slice =
                        unsafe { std::slice::from_raw_parts(data.cast::<f32>(), float_count) };
                    return Ok(Some(slice.to_vec()));
                }
            }
            Ok(None)
        }
    }
}
