//! Native in-process video frame & filmstrip decoder powered by Windows
//! Media Foundation (`IMFSourceReader`), with zero external binary dependencies.
//!
//! Uses a coalesced latest-wins request queue so rapid timeline skimming and
//! scrubbing never builds a decoder backlog, and skips keyframe re-seeks during
//! forward sequential playback.

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::mpsc::{sync_channel, Receiver, SyncSender};
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::Duration;

use crate::util;

/// Filmstrip requests are capped so a single media item can never queue an
/// unbounded number of thumbnail decodes/textures.
const MAX_FILMSTRIP_THUMBS: usize = 24;
const FRAME_CHANNEL_CAP: usize = 8;
const STRIP_CHANNEL_CAP: usize = MAX_FILMSTRIP_THUMBS + 4;
const WORKER_JOIN_TIMEOUT: Duration = Duration::from_millis(750);
const MAX_FAILED_MEDIA_IDS: usize = 256;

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

fn sanitize_filmstrip_request(duration: f64, count: usize) -> Option<usize> {
    if !duration.is_finite() || duration <= 0.0 || count == 0 {
        return None;
    }
    Some(count.min(MAX_FILMSTRIP_THUMBS))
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
    seek_tx: Option<SyncSender<VideoMsg>>,
    strip_tx: Option<SyncSender<FilmstripMsg>>,
    seek_handle: Option<thread::JoinHandle<()>>,
    strip_handle: Option<thread::JoinHandle<()>>,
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
        let (frame_tx, frame_rx) = sync_channel(FRAME_CHANNEL_CAP);
        let (strip_tx, strip_rx) = sync_channel(STRIP_CHANNEL_CAP);

        // Media Foundation and the two decoder threads are only started when
        // a frame or filmstrip is actually requested. An empty workspace keeps
        // zero decoder threads and never pays the MF/WASAPI startup cost.
        Self {
            seek_shared,
            strip_shared,
            seek_tx: Some(frame_tx),
            strip_tx: Some(strip_tx),
            seek_handle: None,
            strip_handle: None,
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
            self.seek_handle = Some(thread::spawn(move || seek_worker_loop(shared, tx)));
        }
        if let Some(tx) = self.strip_tx.take() {
            let shared = Arc::clone(&self.strip_shared);
            self.strip_handle = Some(thread::spawn(move || strip_worker_loop(shared, tx)));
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
        let Some(count) = sanitize_filmstrip_request(duration, count) else {
            return;
        };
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
        util::join_thread_bounded(self.seek_handle.take(), WORKER_JOIN_TIMEOUT);
        util::join_thread_bounded(self.strip_handle.take(), WORKER_JOIN_TIMEOUT);
    }
}

#[cfg(windows)]
fn seek_worker_loop(shared: Arc<(Mutex<SharedSeekState>, Condvar)>, tx: SyncSender<VideoMsg>) {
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
                    if failed_media.len() < MAX_FAILED_MEDIA_IDS {
                        failed_media.insert(req.media_id);
                    }
                    if tx
                        .try_send(VideoMsg::Unavailable {
                            media_id: req.media_id,
                            reason,
                        })
                        .is_err()
                    {
                        // Receiver gone or UI is behind; never block the worker.
                    }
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
                // Latest-wins bounded queue: if the UI has not drained older
                // frames, drop this frame instead of buffering without bound.
                let _ = tx.try_send(VideoMsg::Frame(DecodedFrame {
                    media_id: req.media_id,
                    time_secs: frame.time_secs,
                    width: frame.width,
                    height: frame.height,
                    rgba: frame.rgba,
                }));
            }
            Ok(None) => {}
            Err(reason) => {
                if failed_media.len() < MAX_FAILED_MEDIA_IDS {
                    failed_media.insert(req.media_id);
                }
                active = None;
                let _ = tx.try_send(VideoMsg::Unavailable {
                    media_id: req.media_id,
                    reason,
                });
            }
        }
    }
}

#[cfg(windows)]
fn strip_worker_loop(shared: Arc<(Mutex<SharedStripState>, Condvar)>, tx: SyncSender<FilmstripMsg>) {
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
            let _ = tx.try_send(FilmstripMsg::Finished);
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
                let _ = tx.try_send(FilmstripMsg::Thumb {
                    media_id: req.media_id,
                    time_secs: t,
                    width: frame.width,
                    height: frame.height,
                    rgba: frame.rgba,
                });
            }
        }

        let _ = tx.try_send(FilmstripMsg::Finished);
    }
}

#[cfg(not(windows))]
fn seek_worker_loop(_shared: Arc<(Mutex<SharedSeekState>, Condvar)>, _tx: SyncSender<VideoMsg>) {}

#[cfg(not(windows))]
fn strip_worker_loop(_shared: Arc<(Mutex<SharedStripState>, Condvar)>, _tx: SyncSender<FilmstripMsg>) {}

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
        MF_SOURCE_READERF_ERROR, MF_SOURCE_READER_ALL_STREAMS, MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING,
        MF_SOURCE_READER_FIRST_VIDEO_STREAM, MF_VERSION,
    };
    use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
    use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED};

    /// Hard limits before trusting sizes reported by Media Foundation or a
    /// malformed media container. 7680x4320 (~33M pixels) is the largest
    /// practical source we preview; output frames are downscaled well below
    /// this but the ceiling also protects custom callers.
    const MAX_DECODE_DIMENSION: u32 = 16_384;
    const MAX_SOURCE_PIXELS: u64 = 40_000_000;
    const MAX_OUTPUT_DIMENSION: usize = 4096;
    const MAX_OUTPUT_PIXELS: usize = 16_777_216;
    const MAX_STRIDE: usize = 256 * 1024;
    const MAX_SOURCE_BUFFER_BYTES: usize = 512 * 1024 * 1024;

    fn time_to_100ns(time_secs: f64) -> i64 {
        if !time_secs.is_finite() {
            return 0;
        }
        (time_secs.clamp(0.0, 100.0 * 365.0 * 86_400.0) * 10_000_000.0).round() as i64
    }

    fn validate_source_dimensions(width: u32, height: u32) -> Result<(usize, usize), String> {
        if width == 0
            || height == 0
            || width > MAX_DECODE_DIMENSION
            || height > MAX_DECODE_DIMENSION
        {
            return Err("Invalid video frame dimensions.".to_owned());
        }
        let pixels = u64::from(width)
            .checked_mul(u64::from(height))
            .ok_or_else(|| "Invalid video frame dimensions.".to_owned())?;
        if pixels > MAX_SOURCE_PIXELS {
            return Err("Video frame dimensions are too large to preview.".to_owned());
        }
        Ok((width as usize, height as usize))
    }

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
            if max_w == 0 || max_h == 0 {
                return Err("Preview output dimensions must be non-zero.".to_owned());
            }
            let max_w = max_w.min(MAX_OUTPUT_DIMENSION);
            let max_h = max_h.min(MAX_OUTPUT_DIMENSION);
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
            let width = (packed >> 32) as u32;
            let height = (packed & 0xFFFF_FFFF) as u32;
            let (w, _h) = validate_source_dimensions(width, height)?;
            let row_bytes = w
                .checked_mul(4)
                .filter(|b| *b <= MAX_STRIDE)
                .ok_or_else(|| "Video row size is too large.".to_owned())?;
            let raw_stride = unsafe { actual.GetUINT32(&MF_MT_DEFAULT_STRIDE) }
                .map(|v| v as i32)
                .unwrap_or(row_bytes as i32);
            // A zero stride means "tightly packed" for some decoders.
            let stride = if raw_stride == 0 {
                row_bytes as i32
            } else {
                raw_stride
            };
            let abs_stride = stride.unsigned_abs() as usize;
            if abs_stride < row_bytes || abs_stride > MAX_STRIDE {
                return Err("Invalid video frame stride.".to_owned());
            }
            self.src_width = width;
            self.src_height = height;
            self.stride = stride;
            Ok(())
        }

        pub fn decode_keyframe_near(&mut self, time_secs: f64) -> Result<Option<RawFrame>, String> {
            let target_ns = time_to_100ns(time_secs);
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
            let target_ns = time_to_100ns(time_secs);

            // Skip redundant work if the requested timestamp is essentially the
            // frame we already decoded (within 4 ms).
            if let Some(last) = self.last_ts_100ns {
                if (target_ns - last).abs() <= 40_000 {
                    return Ok(None);
                }
            }

            // Keep decoding sequentially during forward playback or tiny forward scrubs
            // instead of resetting the H.264 decoder back to a keyframe. Any backward
            // step (including single-frame Left Arrow) must seek.
            let can_step_forward = match self.last_ts_100ns {
                Some(last) => target_ns > last && target_ns.saturating_sub(last) <= 2_500_000,
                None => false,
            };

            if !can_step_forward {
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
                if (flags & MF_SOURCE_READERF_ERROR.0 as u32) != 0 {
                    return Err("Media Foundation reported a decoding error.".to_owned());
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

            let (w, h) = validate_source_dimensions(self.src_width, self.src_height)?;
            let row_bytes = w
                .checked_mul(4)
                .filter(|b| *b <= MAX_STRIDE)
                .ok_or_else(|| "Video row size is too large.".to_owned())?;
            let abs_stride = self.stride.unsigned_abs() as usize;
            if abs_stride < row_bytes || abs_stride > MAX_STRIDE {
                return Err("Invalid video frame stride.".to_owned());
            }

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

                // Lock2D computes its own pitch; validate it against the
                // requested dimensions before touching the pointer.
                let (out_w, out_h, rgba) = unsafe {
                    downsample_bgra_2d(scanline0, pitch, w, h, self.max_w, self.max_h)
                }?;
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

            let needed = h
                .checked_mul(abs_stride)
                .ok_or_else(|| "Decoded frame size overflowed.".to_owned())?;
            let len = cur_len as usize;
            if data.is_null() || len < needed || len > MAX_SOURCE_BUFFER_BYTES {
                return Err("Decoded frame buffer shorter than expected.".to_owned());
            }
            let slice = unsafe { std::slice::from_raw_parts(data, len) };
            let (out_w, out_h, rgba) =
                downsample_bgra_slice(slice, self.stride, w, h, self.max_w, self.max_h)?;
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

    fn target_dimensions(
        src_w: usize,
        src_h: usize,
        max_w: usize,
        max_h: usize,
    ) -> Result<(usize, usize), String> {
        let src_w_u32 = u32::try_from(src_w)
            .map_err(|_| "Video frame dimensions are too large to preview.".to_owned())?;
        let src_h_u32 = u32::try_from(src_h)
            .map_err(|_| "Video frame dimensions are too large to preview.".to_owned())?;
        validate_source_dimensions(src_w_u32, src_h_u32)?;
        if max_w == 0 || max_h == 0 {
            return Err("Preview output dimensions must be non-zero.".to_owned());
        }
        let max_w = max_w.min(MAX_OUTPUT_DIMENSION);
        let max_h = max_h.min(MAX_OUTPUT_DIMENSION);
        let (out_w, out_h) = if src_w <= max_w && src_h <= max_h {
            (src_w, src_h)
        } else {
            let scale = (max_w as f64 / src_w as f64).min(max_h as f64 / src_h as f64);
            (
                ((src_w as f64 * scale).round() as usize)
                    .max(1)
                    .min(max_w),
                ((src_h as f64 * scale).round() as usize)
                    .max(1)
                    .min(max_h),
            )
        };
        let pixels = out_w
            .checked_mul(out_h)
            .filter(|p| *p <= MAX_OUTPUT_PIXELS)
            .ok_or_else(|| "Preview output dimensions are too large.".to_owned())?;
        if pixels == 0 || out_w == 0 || out_h == 0 {
            return Err("Invalid preview output dimensions.".to_owned());
        }
        Ok((out_w, out_h))
    }

    fn allocate_rgba(out_w: usize, out_h: usize) -> Result<Vec<u8>, String> {
        let len = out_w
            .checked_mul(out_h)
            .and_then(|p| p.checked_mul(4))
            .filter(|len| *len <= MAX_OUTPUT_PIXELS * 4)
            .ok_or_else(|| "Preview frame size overflowed.".to_owned())?;
        Ok(vec![0u8; len])
    }

    /// Downsample a locked 2D Media Foundation scanline pointer.
    ///
    /// # Safety
    /// `scanline0` must point to a valid BGRA/RGB32 buffer described by
    /// `pitch` and `src_h` rows of at least `src_w * 4` bytes per row, and the
    /// buffer must remain locked for the duration of this call. Pitch and
    /// dimensions are validated before any pointer arithmetic.
    unsafe fn downsample_bgra_2d(
        scanline0: *mut u8,
        pitch: i32,
        src_w: usize,
        src_h: usize,
        max_w: usize,
        max_h: usize,
    ) -> Result<(usize, usize, Vec<u8>), String> {
        if scanline0.is_null() {
            return Err("Decoded frame buffer is null.".to_owned());
        }
        let (out_w, out_h) = target_dimensions(src_w, src_h, max_w, max_h)?;
        let row_bytes = src_w
            .checked_mul(4)
            .filter(|b| *b <= MAX_STRIDE)
            .ok_or_else(|| "Video row size is too large.".to_owned())?;
        let abs_pitch = pitch.unsigned_abs() as usize;
        if pitch == 0 || abs_pitch < row_bytes || abs_pitch > MAX_STRIDE {
            return Err("Invalid 2D video frame stride.".to_owned());
        }
        let mut rgba = allocate_rgba(out_w, out_h)?;
        let pitch_isize = isize::try_from(pitch)
            .map_err(|_| "Invalid 2D video frame stride.".to_owned())?;

        for oy in 0..out_h {
            let sy = oy
                .checked_mul(src_h)
                .map(|v| v / out_h)
                .ok_or_else(|| "Video frame index overflowed.".to_owned())?;
            if sy >= src_h {
                return Err("Video frame row out of range.".to_owned());
            }
            let offset = isize::try_from(sy)
                .ok()
                .and_then(|row| row.checked_mul(pitch_isize))
                .ok_or_else(|| "Video frame offset overflowed.".to_owned())?;
            let row_ptr = unsafe { scanline0.offset(offset) };
            // SAFETY: caller guarantees the locked buffer covers every row
            // span for the validated source dimensions and pitch.
            let row = unsafe { std::slice::from_raw_parts(row_ptr, row_bytes) };
            let dst_start = oy * out_w * 4;
            let dst_row = &mut rgba[dst_start..dst_start + out_w * 4];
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
        Ok((out_w, out_h, rgba))
    }

    fn downsample_bgra_slice(
        slice: &[u8],
        stride: i32,
        src_w: usize,
        src_h: usize,
        max_w: usize,
        max_h: usize,
    ) -> Result<(usize, usize, Vec<u8>), String> {
        let (out_w, out_h) = target_dimensions(src_w, src_h, max_w, max_h)?;
        let row_bytes = src_w
            .checked_mul(4)
            .filter(|b| *b <= MAX_STRIDE)
            .ok_or_else(|| "Video row size is too large.".to_owned())?;
        let abs_stride = stride.unsigned_abs() as usize;
        if stride == 0 || abs_stride < row_bytes || abs_stride > MAX_STRIDE {
            return Err("Invalid video frame stride.".to_owned());
        }
        let needed = src_h
            .checked_mul(abs_stride)
            .ok_or_else(|| "Decoded frame size overflowed.".to_owned())?;
        if slice.len() < needed {
            return Err("Decoded frame buffer shorter than expected.".to_owned());
        }
        let mut rgba = allocate_rgba(out_w, out_h)?;
        let bottom_up = stride < 0;

        for oy in 0..out_h {
            let sy_raw = oy
                .checked_mul(src_h)
                .map(|v| v / out_h)
                .ok_or_else(|| "Video frame index overflowed.".to_owned())?;
            if sy_raw >= src_h {
                return Err("Video frame row out of range.".to_owned());
            }
            let sy = if bottom_up { src_h - 1 - sy_raw } else { sy_raw };
            let row_start = sy
                .checked_mul(abs_stride)
                .filter(|start| {
                    start
                        .checked_add(row_bytes)
                        .map(|end| end <= slice.len())
                        .unwrap_or(false)
                })
                .ok_or_else(|| "Decoded frame row out of range.".to_owned())?;
            let row = &slice[row_start..row_start + row_bytes];
            let dst_start = oy * out_w * 4;
            let dst_row = &mut rgba[dst_start..dst_start + out_w * 4];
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
        Ok((out_w, out_h, rgba))
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        fn two_by_two_bgra(top_first: bool) -> Vec<u8> {
            // Pixel order: red, green / blue, white. Stored as BGRA.
            let red = [0u8, 0, 255, 255];
            let green = [0u8, 255, 0, 255];
            let blue = [255u8, 0, 0, 255];
            let white = [255u8, 255, 255, 255];
            let mut out = Vec::with_capacity(16);
            if top_first {
                for pixel in [red, green, blue, white] {
                    out.extend_from_slice(&pixel);
                }
            } else {
                for pixel in [blue, white, red, green] {
                    out.extend_from_slice(&pixel);
                }
            }
            out
        }

        fn expected_rgba() -> Vec<u8> {
            vec![
                255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 255, 255, 255, 255,
            ]
        }

        #[test]
        fn dimensions_and_strides_are_validated() {
            assert!(validate_source_dimensions(0, 10).is_err());
            assert!(validate_source_dimensions(10, 0).is_err());
            assert!(validate_source_dimensions(16_385, 10).is_err());
            assert!(validate_source_dimensions(16_384, 16_384).is_err());
            assert_eq!(
                validate_source_dimensions(1920, 1080).expect("valid dims"),
                (1920, 1080)
            );
            assert!(target_dimensions(0, 10, 100, 100).is_err());
            assert!(target_dimensions(4000, 4000, 0, 100).is_err());
            let (w, h) = target_dimensions(8000, 4000, 4096, 4096).expect("scaled dims");
            assert!(w <= 4096 && h <= 4096);
            let (w, h) = target_dimensions(10, 10, 4096, 4096).expect("small dims");
            assert_eq!((w, h), (10, 10));
        }

        #[test]
        fn downsample_slice_checks_bounds_and_handles_negative_stride() {
            let top_down = two_by_two_bgra(true);
            let (w, h, rgba) =
                downsample_bgra_slice(&top_down, 8, 2, 2, 10, 10).expect("top-down slice");
            assert_eq!((w, h), (2, 2));
            assert_eq!(rgba, expected_rgba());

            let bottom_up = two_by_two_bgra(false);
            let (w, h, rgba) =
                downsample_bgra_slice(&bottom_up, -8, 2, 2, 10, 10).expect("bottom-up slice");
            assert_eq!((w, h), (2, 2));
            assert_eq!(rgba, expected_rgba());

            assert!(downsample_bgra_slice(&top_down, 0, 2, 2, 10, 10).is_err());
            assert!(downsample_bgra_slice(&top_down, 4, 2, 2, 10, 10).is_err());
            assert!(downsample_bgra_slice(&top_down[..12], 8, 2, 2, 10, 10).is_err());
            assert!(downsample_bgra_slice(&top_down, 8, 2, 2, 0, 10).is_err());
        }

        #[test]
        fn downsample_2d_checks_null_pitch_and_handles_negative_pitch() {
            let top_down = two_by_two_bgra(true);
            // Top-down memory with positive pitch.
            let (w, h, rgba) = unsafe {
                downsample_bgra_2d(top_down.as_ptr() as *mut u8, 8, 2, 2, 10, 10)
            }
            .expect("positive pitch");
            assert_eq!((w, h), (2, 2));
            assert_eq!(rgba, expected_rgba());

            // Bottom-up memory: scanline0 points at the top row (last row in
            // memory) and negative pitch walks toward earlier memory rows.
            let bottom_up = two_by_two_bgra(false);
            let top_row_ptr = unsafe { bottom_up.as_ptr().add(8) as *mut u8 };
            let (_, _, rgba) =
                unsafe { downsample_bgra_2d(top_row_ptr, -8, 2, 2, 10, 10) }
                    .expect("negative pitch");
            assert_eq!(rgba, expected_rgba());

            assert!(unsafe {
                downsample_bgra_2d(std::ptr::null_mut(), 8, 2, 2, 10, 10)
            }
            .is_err());
            assert!(unsafe {
                downsample_bgra_2d(top_down.as_ptr() as *mut u8, 0, 2, 2, 10, 10)
            }
            .is_err());
            assert!(unsafe {
                downsample_bgra_2d(top_down.as_ptr() as *mut u8, 4, 2, 2, 10, 10)
            }
            .is_err());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filmstrip_request_count_and_duration_are_bounded() {
        assert_eq!(sanitize_filmstrip_request(10.0, 5), Some(5));
        assert_eq!(
            sanitize_filmstrip_request(10.0, usize::MAX),
            Some(MAX_FILMSTRIP_THUMBS)
        );
        assert_eq!(sanitize_filmstrip_request(10.0, 0), None);
        assert_eq!(sanitize_filmstrip_request(0.0, 5), None);
        assert_eq!(sanitize_filmstrip_request(-1.0, 5), None);
        assert_eq!(sanitize_filmstrip_request(f64::NAN, 5), None);
        assert_eq!(sanitize_filmstrip_request(f64::INFINITY, 5), None);
    }
}
