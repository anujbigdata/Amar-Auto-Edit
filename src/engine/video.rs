//! Native in-process video frame & filmstrip decoder powered by Windows
//! Media Foundation (`IMFSourceReader`), with zero external binary dependencies.
//!
//! Uses a coalesced latest-wins request queue so rapid timeline skimming and
//! scrubbing never builds a decoder backlog, and skips keyframe re-seeks during
//! forward sequential playback.

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Condvar, Mutex};
use std::thread;

#[derive(Clone, Debug)]
pub struct DecodedFrame {
    pub media_id: u64,
    pub time_secs: f64,
    pub width: usize,
    pub height: usize,
    pub rgba: Vec<u8>,
}

#[derive(Debug)]
pub enum VideoMsg {
    Frame(DecodedFrame),
    Unavailable { media_id: u64, reason: String },
}

#[derive(Debug)]
pub enum FilmstripMsg {
    Thumb {
        media_id: u64,
        time_secs: f64,
        width: usize,
        height: usize,
        rgba: Vec<u8>,
    },
    Finished,
}

#[derive(Clone)]
struct SeekRequest {
    media_id: u64,
    path: PathBuf,
    time_secs: f64,
    generation: u64,
}

#[derive(Clone)]
struct StripRequest {
    media_id: u64,
    path: PathBuf,
    duration: f64,
    count: usize,
}

struct SharedSeekState {
    pending: Option<SeekRequest>,
    generation: u64,
    shutdown: bool,
}

struct SharedStripState {
    pending: Option<StripRequest>,
    active_media: u64,
    shutdown: bool,
}

/// Background video decoder + thumbnail filmstrip extractor.
pub struct VideoEngine {
    seek_shared: Arc<(Mutex<SharedSeekState>, Condvar)>,
    strip_shared: Arc<(Mutex<SharedStripState>, Condvar)>,
    seek_tx: Option<Sender<VideoMsg>>,
    strip_tx: Option<Sender<FilmstripMsg>>,
    pub frame_rx: Receiver<VideoMsg>,
    pub strip_rx: Receiver<FilmstripMsg>,
    started: bool,
    last_requested: Option<(u64, i64)>,
}

impl VideoEngine {
    pub fn start() -> Self {
        let seek_shared = Arc::new((
            Mutex::new(SharedSeekState {
                pending: None,
                generation: 0,
                shutdown: false,
            }),
            Condvar::new(),
        ));
        let strip_shared = Arc::new((
            Mutex::new(SharedStripState {
                pending: None,
                active_media: 0,
                shutdown: false,
            }),
            Condvar::new(),
        ));
        let (frame_tx, frame_rx) = channel();
        let (strip_tx, strip_rx) = channel();

        // Media Foundation and the two decoder threads are only started when
        // a frame or filmstrip is actually requested. An empty workspace keeps
        // zero decoder threads and never pays the MF/WASAPI startup cost.
        Self {
            seek_shared,
            strip_shared,
            seek_tx: Some(frame_tx),
            strip_tx: Some(strip_tx),
            frame_rx,
            strip_rx,
            started: false,
            last_requested: None,
        }
    }

    fn ensure_started(&mut self) {
        if self.started {
            return;
        }
        self.started = true;
        if let Some(tx) = self.seek_tx.take() {
            let shared = Arc::clone(&self.seek_shared);
            thread::spawn(move || seek_worker_loop(shared, tx));
        }
        if let Some(tx) = self.strip_tx.take() {
            let shared = Arc::clone(&self.strip_shared);
            thread::spawn(move || strip_worker_loop(shared, tx));
        }
    }

    /// Request a decoded frame for `media_id` at `time_secs`. Rapid repeated
    /// calls overwrite any unstarted seek so skimming stays responsive.
    pub fn request_frame(&mut self, media_id: u64, path: PathBuf, time_secs: f64) {
        let clamped = if time_secs.is_finite() {
            time_secs.max(0.0)
        } else {
            0.0
        };
        // Quantize to ~12ms buckets to avoid redundant decodes on static hovers.
        let bucket = (clamped * 80.0).round() as i64;
        if self.last_requested == Some((media_id, bucket)) {
            return;
        }
        self.last_requested = Some((media_id, bucket));
        self.ensure_started();

        let (lock, cvar) = &*self.seek_shared;
        if let Ok(mut guard) = lock.lock() {
            guard.generation = guard.generation.wrapping_add(1);
            let generation = guard.generation;
            guard.pending = Some(SeekRequest {
                media_id,
                path,
                time_secs: clamped,
                generation,
            });
            cvar.notify_one();
        }
    }

    pub fn clear_last_request(&mut self) {
        self.last_requested = None;
    }

    pub fn request_filmstrip(&mut self, media_id: u64, path: PathBuf, duration: f64, count: usize) {
        if !duration.is_finite() || duration <= 0.0 || count == 0 {
            return;
        }
        self.ensure_started();
        let (lock, cvar) = &*self.strip_shared;
        if let Ok(mut guard) = lock.lock() {
            guard.active_media = media_id;
            guard.pending = Some(StripRequest {
                media_id,
                path,
                duration,
                count,
            });
            cvar.notify_one();
        }
    }
}

impl Drop for VideoEngine {
    fn drop(&mut self) {
        {
            let (lock, cvar) = &*self.seek_shared;
            if let Ok(mut guard) = lock.lock() {
                guard.shutdown = true;
                cvar.notify_all();
            }
        }
        {
            let (lock, cvar) = &*self.strip_shared;
            if let Ok(mut guard) = lock.lock() {
                guard.shutdown = true;
                cvar.notify_all();
            }
        }
    }
}

#[cfg(windows)]
fn seek_worker_loop(shared: Arc<(Mutex<SharedSeekState>, Condvar)>, tx: Sender<VideoMsg>) {
    let _mf = match imp::MfSession::init() {
        Ok(s) => s,
        Err(_) => return,
    };

    let mut active: Option<(u64, PathBuf, imp::VideoReader)> = None;
    let mut failed_media: HashSet<u64> = HashSet::new();

    loop {
        let req = {
            let (lock, cvar) = &*shared;
            let Ok(mut guard) = lock.lock() else {
                return;
            };
            while guard.pending.is_none() && !guard.shutdown {
                guard = match cvar.wait(guard) {
                    Ok(g) => g,
                    Err(_) => return,
                };
            }
            if guard.shutdown {
                return;
            }
            guard.pending.take()
        };

        let Some(req) = req else {
            continue;
        };

        if failed_media.contains(&req.media_id) {
            continue;
        }

        let need_open = match &active {
            Some((id, path, _)) => *id != req.media_id || path != &req.path,
            None => true,
        };
        if need_open {
            active = None;
            match imp::VideoReader::open(&req.path, 960, 540) {
                Ok(reader) => {
                    active = Some((req.media_id, req.path.clone(), reader));
                }
                Err(reason) => {
                    failed_media.insert(req.media_id);
                    let _ = tx.send(VideoMsg::Unavailable {
                        media_id: req.media_id,
                        reason,
                    });
                    continue;
                }
            }
        }

        let Some((_, _, reader)) = active.as_mut() else {
            continue;
        };

        let is_stale = || {
            let (lock, _) = &*shared;
            lock.lock()
                .map(|g| g.shutdown || g.generation != req.generation)
                .unwrap_or(true)
        };

        match reader.decode_at(req.time_secs, &is_stale) {
            Ok(Some(frame)) => {
                let _ = tx.send(VideoMsg::Frame(DecodedFrame {
                    media_id: req.media_id,
                    time_secs: frame.time_secs,
                    width: frame.width,
                    height: frame.height,
                    rgba: frame.rgba,
                }));
            }
            Ok(None) => {}
            Err(reason) => {
                failed_media.insert(req.media_id);
                active = None;
                let _ = tx.send(VideoMsg::Unavailable {
                    media_id: req.media_id,
                    reason,
                });
            }
        }
    }
}

#[cfg(windows)]
fn strip_worker_loop(shared: Arc<(Mutex<SharedStripState>, Condvar)>, tx: Sender<FilmstripMsg>) {
    let _mf = match imp::MfSession::init() {
        Ok(s) => s,
        Err(_) => return,
    };

    loop {
        let req = {
            let (lock, cvar) = &*shared;
            let Ok(mut guard) = lock.lock() else {
                return;
            };
            while guard.pending.is_none() && !guard.shutdown {
                guard = match cvar.wait(guard) {
                    Ok(g) => g,
                    Err(_) => return,
                };
            }
            if guard.shutdown {
                return;
            }
            guard.pending.take()
        };

        let Some(req) = req else {
            continue;
        };

        let Ok(mut reader) = imp::VideoReader::open(&req.path, 160, 90) else {
            let _ = tx.send(FilmstripMsg::Finished);
            continue;
        };

        for i in 0..req.count {
            let cancelled = {
                let (lock, _) = &*shared;
                lock.lock()
                    .map(|g| g.shutdown || g.active_media != req.media_id)
                    .unwrap_or(true)
            };
            if cancelled {
                break;
            }

            let frac = (i as f64 + 0.35) / req.count as f64;
            let t = (req.duration * frac).clamp(0.0, (req.duration - 0.05).max(0.0));
            // For filmstrips, decoding the nearest sync frame after seek is super fast!
            if let Ok(Some(frame)) = reader.decode_keyframe_near(t) {
                if tx
                    .send(FilmstripMsg::Thumb {
                        media_id: req.media_id,
                        time_secs: t,
                        width: frame.width,
                        height: frame.height,
                        rgba: frame.rgba,
                    })
                    .is_err()
                {
                    return;
                }
            }
        }

        let _ = tx.send(FilmstripMsg::Finished);
    }
}

#[cfg(not(windows))]
fn seek_worker_loop(_shared: Arc<(Mutex<SharedSeekState>, Condvar)>, _tx: Sender<VideoMsg>) {}

#[cfg(not(windows))]
fn strip_worker_loop(_shared: Arc<(Mutex<SharedStripState>, Condvar)>, _tx: Sender<FilmstripMsg>) {}

#[cfg(windows)]
mod imp {
    use std::path::Path;

    use windows::core::{Interface, HSTRING};
    use windows::Win32::Foundation::{RPC_E_CHANGED_MODE, S_FALSE, S_OK};
    use windows::Win32::Media::MediaFoundation::{
        IMF2DBuffer, IMFAttributes, IMFMediaBuffer, IMFMediaType, IMFSample, IMFSourceReader,
        MFCreateAttributes, MFCreateMediaType, MFCreateSourceReaderFromURL, MFMediaType_Video,
        MFShutdown, MFStartup, MFVideoFormat_RGB32, MFSTARTUP_NOSOCKET, MF_MT_DEFAULT_STRIDE,
        MF_MT_FRAME_SIZE, MF_MT_MAJOR_TYPE, MF_MT_SUBTYPE,
        MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED, MF_SOURCE_READERF_ENDOFSTREAM,
        MF_SOURCE_READER_ALL_STREAMS, MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING,
        MF_SOURCE_READER_FIRST_VIDEO_STREAM, MF_VERSION,
    };
    use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
    use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED};

    pub struct RawFrame {
        pub time_secs: f64,
        pub width: usize,
        pub height: usize,
        pub rgba: Vec<u8>,
    }

    pub struct MfSession {
        com_initialized: bool,
        mf_started: bool,
    }

    impl MfSession {
        pub fn init() -> Result<Self, String> {
            let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
            let com_initialized = if hr == S_OK || hr == S_FALSE {
                true
            } else if hr == RPC_E_CHANGED_MODE {
                false
            } else {
                return Err(format!("COM initialization failed: {hr:?}"));
            };

            if let Err(e) = unsafe { MFStartup(MF_VERSION, MFSTARTUP_NOSOCKET) } {
                if com_initialized {
                    unsafe { CoUninitialize() };
                }
                return Err(format!("Media Foundation startup failed: {e}"));
            }

            Ok(Self {
                com_initialized,
                mf_started: true,
            })
        }
    }

    impl Drop for MfSession {
        fn drop(&mut self) {
            if self.mf_started {
                let _ = unsafe { MFShutdown() };
            }
            if self.com_initialized {
                unsafe { CoUninitialize() };
            }
        }
    }

    pub struct VideoReader {
        reader: IMFSourceReader,
        src_width: u32,
        src_height: u32,
        stride: i32,
        max_w: usize,
        max_h: usize,
        last_ts_100ns: Option<i64>,
    }

    impl VideoReader {
        pub fn open(path: &Path, max_w: usize, max_h: usize) -> Result<Self, String> {
            let mut attrs: Option<IMFAttributes> = None;
            unsafe { MFCreateAttributes(&mut attrs, 1) }
                .map_err(|e| format!("MFCreateAttributes failed: {e}"))?;
            let attrs = attrs.ok_or_else(|| "Missing MF attributes".to_owned())?;
            unsafe { attrs.SetUINT32(&MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING, 1) }
                .map_err(|e| format!("Failed enabling video processing: {e}"))?;

            let url = HSTRING::from(path.as_os_str());
            let reader: IMFSourceReader = unsafe { MFCreateSourceReaderFromURL(&url, &attrs) }
                .map_err(|e| friendly_mf_error(&e.to_string()))?;

            let all_streams = MF_SOURCE_READER_ALL_STREAMS.0 as u32;
            let first_video = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
            unsafe {
                reader
                    .SetStreamSelection(all_streams, false)
                    .map_err(|e| format!("Stream deselect failed: {e}"))?;
                reader
                    .SetStreamSelection(first_video, true)
                    .map_err(|e| format!("Video stream not available: {e}"))?;
            }

            let media_type: IMFMediaType =
                unsafe { MFCreateMediaType() }.map_err(|e| format!("MFCreateMediaType: {e}"))?;
            unsafe {
                media_type
                    .SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)
                    .map_err(|e| format!("SetGUID major: {e}"))?;
                media_type
                    .SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_RGB32)
                    .map_err(|e| format!("SetGUID RGB32: {e}"))?;
                reader
                    .SetCurrentMediaType(first_video, None, &media_type)
                    .map_err(|e| friendly_mf_error(&e.to_string()))?;
            }

            let mut out = Self {
                reader,
                src_width: 0,
                src_height: 0,
                stride: 0,
                max_w,
                max_h,
                last_ts_100ns: None,
            };
            out.refresh_format()?;
            Ok(out)
        }

        fn refresh_format(&mut self) -> Result<(), String> {
            let first_video = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
            let actual = unsafe { self.reader.GetCurrentMediaType(first_video) }
                .map_err(|e| format!("GetCurrentMediaType failed: {e}"))?;
            let packed = unsafe { actual.GetUINT64(&MF_MT_FRAME_SIZE) }
                .map_err(|e| format!("Missing frame size: {e}"))?;
            self.src_width = (packed >> 32) as u32;
            self.src_height = (packed & 0xFFFF_FFFF) as u32;
            if self.src_width == 0 || self.src_height == 0 {
                return Err("Invalid video frame dimensions.".to_owned());
            }
            self.stride = unsafe { actual.GetUINT32(&MF_MT_DEFAULT_STRIDE) }
                .map(|v| v as i32)
                .unwrap_or_else(|_| (self.src_width * 4) as i32);
            Ok(())
        }

        pub fn decode_keyframe_near(&mut self, time_secs: f64) -> Result<Option<RawFrame>, String> {
            let target_ns = (time_secs.max(0.0) * 10_000_000.0).round() as i64;
            let pos = PROPVARIANT::from(target_ns);
            unsafe {
                self.reader
                    .SetCurrentPosition(&windows::core::GUID::zeroed(), &pos)
                    .map_err(|e| format!("Seek failed: {e}"))?;
            }
            self.last_ts_100ns = None;
            let (sample, ts) = match self.read_next_sample()? {
                Some(pair) => pair,
                None => return Ok(None),
            };
            self.last_ts_100ns = Some(ts);
            self.convert_sample(&sample, ts).map(Some)
        }

        pub fn decode_at(
            &mut self,
            time_secs: f64,
            is_stale: &dyn Fn() -> bool,
        ) -> Result<Option<RawFrame>, String> {
            let target_ns = (time_secs.max(0.0) * 10_000_000.0).round() as i64;

            // Keep decoding sequentially during forward playback or tiny scrubs
            // instead of resetting the H.264 decoder back to a keyframe.
            let can_step_forward = match self.last_ts_100ns {
                Some(last) => target_ns >= last - 600_000 && (target_ns - last) <= 2_500_000,
                None => false,
            };

            if can_step_forward {
                if let Some(last) = self.last_ts_100ns {
                    if target_ns <= last + 150_000 {
                        return Ok(None);
                    }
                }
            } else {
                let pos = PROPVARIANT::from(target_ns);
                unsafe {
                    self.reader
                        .SetCurrentPosition(&windows::core::GUID::zeroed(), &pos)
                        .map_err(|e| format!("Seek failed: {e}"))?;
                }
                self.last_ts_100ns = None;
            }

            let mut best_sample: Option<(IMFSample, i64)> = None;
            for step in 0..90 {
                if step > 0 && is_stale() {
                    // Rapid scrubbing: immediately return the latest frame we decoded so
                    // the Viewer updates visually instead of showing nothing!
                    break;
                }
                let Some((sample, ts)) = self.read_next_sample()? else {
                    break;
                };
                self.last_ts_100ns = Some(ts);
                best_sample = Some((sample, ts));
                if ts >= target_ns - 160_000 {
                    break;
                }
            }

            let Some((sample, ts)) = best_sample else {
                return Ok(None);
            };
            self.convert_sample(&sample, ts).map(Some)
        }

        fn read_next_sample(&mut self) -> Result<Option<(IMFSample, i64)>, String> {
            let first_video = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
            for _ in 0..6 {
                let mut flags = 0u32;
                let mut timestamp = 0i64;
                let mut sample: Option<IMFSample> = None;
                unsafe {
                    self.reader
                        .ReadSample(
                            first_video,
                            0,
                            None,
                            Some(&mut flags),
                            Some(&mut timestamp),
                            Some(&mut sample),
                        )
                        .map_err(|e| format!("ReadSample failed: {e}"))?;
                }
                if (flags & MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED.0 as u32) != 0 {
                    self.refresh_format()?;
                }
                if (flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32) != 0 {
                    return Ok(None);
                }
                if let Some(s) = sample {
                    return Ok(Some((s, timestamp)));
                }
            }
            Ok(None)
        }

        fn convert_sample(&self, sample: &IMFSample, ts_100ns: i64) -> Result<RawFrame, String> {
            let buffer: IMFMediaBuffer = unsafe { sample.ConvertToContiguousBuffer() }
                .map_err(|e| format!("ConvertToContiguousBuffer failed: {e}"))?;

            let w = self.src_width as usize;
            let h = self.src_height as usize;

            if let Ok(buf2d) = buffer.cast::<IMF2DBuffer>() {
                let mut scanline0: *mut u8 = std::ptr::null_mut();
                let mut pitch = 0i32;
                unsafe { buf2d.Lock2D(&mut scanline0, &mut pitch) }
                    .map_err(|e| format!("Lock2D failed: {e}"))?;

                struct Unlock2D<'a>(&'a IMF2DBuffer);
                impl Drop for Unlock2D<'_> {
                    fn drop(&mut self) {
                        let _ = unsafe { self.0.Unlock2D() };
                    }
                }
                let _guard = Unlock2D(&buf2d);

                let (out_w, out_h, rgba) =
                    unsafe { downsample_bgra_2d(scanline0, pitch, w, h, self.max_w, self.max_h) };
                return Ok(RawFrame {
                    time_secs: (ts_100ns as f64 / 10_000_000.0).max(0.0),
                    width: out_w,
                    height: out_h,
                    rgba,
                });
            }

            let mut data: *mut u8 = std::ptr::null_mut();
            let mut cur_len = 0u32;
            unsafe { buffer.Lock(&mut data, None, Some(&mut cur_len)) }
                .map_err(|e| format!("Buffer Lock failed: {e}"))?;

            struct Unlock1D<'a>(&'a IMFMediaBuffer);
            impl Drop for Unlock1D<'_> {
                fn drop(&mut self) {
                    let _ = unsafe { self.0.Unlock() };
                }
            }
            let _guard = Unlock1D(&buffer);

            let abs_stride = self.stride.unsigned_abs() as usize;
            let needed = h.saturating_mul(abs_stride);
            if data.is_null() || (cur_len as usize) < needed {
                return Err("Decoded frame buffer shorter than expected.".to_owned());
            }
            let slice = unsafe { std::slice::from_raw_parts(data, cur_len as usize) };
            let (out_w, out_h, rgba) =
                downsample_bgra_slice(slice, self.stride, w, h, self.max_w, self.max_h);
            Ok(RawFrame {
                time_secs: (ts_100ns as f64 / 10_000_000.0).max(0.0),
                width: out_w,
                height: out_h,
                rgba,
            })
        }
    }

    fn friendly_mf_error(raw: &str) -> String {
        let upper = raw.to_ascii_uppercase();
        if upper.contains("C00D36C4") || upper.contains("C00D5212") {
            "Preview codec not supported by Windows Media Foundation (cut & export via Auto-Editor still work).".to_owned()
        } else if upper.contains("C00D36B2") || upper.contains("C00D36E6") {
            "Container format unavailable in Windows preview (cut & export via Auto-Editor still work).".to_owned()
        } else {
            format!("Preview unavailable ({raw}); Auto-Editor export still works.")
        }
    }

    fn target_dimensions(src_w: usize, src_h: usize, max_w: usize, max_h: usize) -> (usize, usize) {
        if src_w <= max_w && src_h <= max_h {
            return (src_w, src_h);
        }
        let scale = (max_w as f64 / src_w as f64).min(max_h as f64 / src_h as f64);
        let out_w = ((src_w as f64 * scale).round() as usize).max(1);
        let out_h = ((src_h as f64 * scale).round() as usize).max(1);
        (out_w, out_h)
    }

    unsafe fn downsample_bgra_2d(
        scanline0: *mut u8,
        pitch: i32,
        src_w: usize,
        src_h: usize,
        max_w: usize,
        max_h: usize,
    ) -> (usize, usize, Vec<u8>) {
        let (out_w, out_h) = target_dimensions(src_w, src_h, max_w, max_h);
        let mut rgba = vec![0u8; out_w * out_h * 4];
        let pitch_isize = pitch as isize;
        let row_bytes = src_w * 4;

        for oy in 0..out_h {
            let sy = (oy * src_h) / out_h;
            let row_ptr = scanline0.offset(sy as isize * pitch_isize);
            let row = std::slice::from_raw_parts(row_ptr, row_bytes);
            let dst_row = &mut rgba[oy * out_w * 4..(oy + 1) * out_w * 4];
            for ox in 0..out_w {
                let sx = (ox * src_w) / out_w;
                let si = sx * 4;
                let di = ox * 4;
                dst_row[di] = row[si + 2];
                dst_row[di + 1] = row[si + 1];
                dst_row[di + 2] = row[si];
                dst_row[di + 3] = 255;
            }
        }
        (out_w, out_h, rgba)
    }

    fn downsample_bgra_slice(
        slice: &[u8],
        stride: i32,
        src_w: usize,
        src_h: usize,
        max_w: usize,
        max_h: usize,
    ) -> (usize, usize, Vec<u8>) {
        let (out_w, out_h) = target_dimensions(src_w, src_h, max_w, max_h);
        let mut rgba = vec![0u8; out_w * out_h * 4];
        let abs_stride = stride.unsigned_abs() as usize;
        let bottom_up = stride < 0;

        for oy in 0..out_h {
            let sy_raw = (oy * src_h) / out_h;
            let sy = if bottom_up {
                src_h - 1 - sy_raw
            } else {
                sy_raw
            };
            let row_start = sy * abs_stride;
            let row = &slice[row_start..row_start + src_w * 4];
            let dst_row = &mut rgba[oy * out_w * 4..(oy + 1) * out_w * 4];
            for ox in 0..out_w {
                let sx = (ox * src_w) / out_w;
                let si = sx * 4;
                let di = ox * 4;
                dst_row[di] = row[si + 2];
                dst_row[di + 1] = row[si + 1];
                dst_row[di + 2] = row[si];
                dst_row[di + 3] = 255;
            }
        }
        (out_w, out_h, rgba)
    }
}
