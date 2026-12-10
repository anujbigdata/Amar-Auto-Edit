# Amar Studio

A native Windows desktop front-end for [Auto-Editor](https://auto-editor.com), built with Rust,
egui and eframe. It wraps the real Auto-Editor CLI in a Premiere/Final Cut-style editing surface:
media bin, program monitor, inspector, cut timeline and a full export panel.

The GUI never re-implements the cut engine. Every edit and export is performed by the bundled
`bin\auto-editor.exe` child process, using flags verified against version **31.11.0**.

## Features

- **Media bin** with file picker, drag and drop, drag-to-exe / "Open with" support, metadata probe
  and a source card (codec, resolution, frame rate, audio layout, bitrate, size).
- **Cut analysis** using the audio-silence or visual-motion detector, with presets, thresholds,
  margins, minimum cut/clip smoothing, inactive/active actions and an analysis cache toggle.
- **Timeline** with a time ruler, video/audio tracks, live threshold guide line on `A1`, kept clips, dimmed removed ranges, a real `levels` waveform, In/Out markers, right-click cut/speed/marker menu, draggable playhead, scrubbing, and zoom.
- **Interactive Preview & Real-Time Audio** powered by Windows Media Foundation (`IMFSourceReader`) + WASAPI (`IAudioClient`), supporting click-to-play, `Preview Cuts` mode (gap-skipping + speed scaling), J/K/L shuttle (`-4×` to `4×`), and volume/mute controls.
- **Batch Queue, Custom Presets & CLI Copy** supporting single-click queuing of all loaded clips with optional shared output folders, saved user Edit+Export presets, and full CLI command copy.
- **Export panel** for video, audio and NLE timelines:

  | Family | Options |
  | --- | --- |
  | Video | MP4, MOV, MKV; H.264 or HEVC; CRF; fast/balanced/slow preset |
  | Audio | M4A, MP3, WAV |
  | Timeline | Premiere Pro XML, DaVinci Resolve FCPXML, Final Cut Pro FCPXML, Shotcut MLT, Kdenlive, EDL, Auto-Editor JSON v3 |

- **Sequential render queue** with per-job status, progress, cancellation, console logs and
  a last-output shortcut.
- **Final Cut Pro–inspired interface** with calibrated pro-dark and light studio palettes,
  Magnetic Timeline + collapsible Timeline Index, Gold playhead, Silver skimmer, custom vector
  icons, and a generated app icon. No external image assets are required at runtime.

## Requirements

- Windows 10/11 (the current build targets native Win32; it is not a web app).
- The Auto-Editor 31.11.0 binary at `bin\auto-editor.exe` next to the executable. The binary is
  intentionally not committed to this repository; download it from the Auto-Editor project.
- Rust stable with the MSVC toolchain to build from source.

Python is **not** required at runtime. The GUI talks to the bundled executable directly.

## Build and run

```powershell
cargo build --release
.\target\release\amar-auto-edit.exe "C:\path\to\clip.mp4"
```

For development:

```powershell
cargo run -- "C:\path\to\clip.mp4"
```

Passing a media path is optional. You can also drag a file onto the executable, use
**Open with**, or import from the media bin. If the engine cannot be found automatically,
use **Locate engine** and pick `auto-editor.exe`.

## Performance

The release build is tuned for fast startup and low memory on Windows:

- **OpenGL (glow) renderer** instead of the default wgpu/D3D12 path, removing the whole
  wgpu/naga stack from the binary and runtime.
- eframe is built with only `persistence`, `glow` and `clipboard`; accessibility hooks,
  the system-font indexer, bundled fonts and Linux-only windowing backends are excluded.
- Fat LTO, a single codegen unit, `panic = "abort"` and symbol stripping keep the executable small.
- Decoded preview frames are cached under a **24 MB byte budget** rather than a fixed 48-frame
  cache, so scrubbing and playback cannot grow memory without bound.
- Media Foundation decoder threads and WASAPI audio start lazily on first use; an empty workspace
  opens no media threads and no audio device.
- Fonts come from Windows (Segoe UI/Consolas); no fallback fonts are embedded. Preview frames are
  passed to egui by `Arc` without a per-frame pixel copy.

Measured on the development machine (Windows 11, a 42 s 1280×720 / 30 fps H.264 clip, same
vendor GPU driver baseline for both builds):

| Metric | Before | After |
| --- | ---: | ---: |
| Release executable | 13.9 MB | 6.4 MB (−54%) |
| Empty-workspace private RAM | 499 MB | 97 MB (−81%) |
| Empty-workspace threads | 50 | 10 |
| Loaded-clip private RAM | 591–604 MB | 196 MB (−67%) |
| Loaded-clip threads | 66 | 30 |
| Playback peak private RAM | 298 MB* | 229 MB (−23%) |
| Empty-workspace idle CPU | 1.9% | 1.3% |

\* Measured after the renderer switch but with the old 48-frame cache.

Absolute numbers include roughly 95 MB of OpenGL driver/runtime baseline on this machine, so the
application's own idle footprint is very small. Actual values vary with GPU driver, codec and clip
resolution.

## Backend contract

These invocations were verified against Auto-Editor 31.11.0:

```text
auto-editor info FILE --json
auto-editor FILE --export v3 -o OUTPUT_BASE [edit flags]
auto-editor levels FILE --display d16
auto-editor FILE ... --progress machine --no-open
```

- `info --json` supplies duration, video/audio streams, frame rate and resolution.
- `levels --display d16` supplies the waveform drawn in the audio track.
- `--export v3` is used to build the timeline preview. In v3 data, `start` is the destination
  frame position, `offset` is the source start frame and `dur` is the duration in frames.
- Render progress is parsed from stderr machine lines (`\r` or `\n` terminated). ANSI escapes are
  stripped and negative ETAs are tolerated.
- Analysis uses `--edit audio` or `--edit motion`; threshold parameters belong on the edit
  expression, not on the `levels` subcommand.

## File safety

An export renders to a hidden sibling temporary file and is renamed to the chosen destination
only after Auto-Editor exits successfully. Cancelling a job terminates and reaps the child
process and removes the temporary file, so a failed render cannot leave a half-written result
under the final name. Source media is never modified.

## Known limitations

- Live video frame decoding and synchronized audio playback use Windows Media Foundation (`IMFSourceReader`) and WASAPI, supporting standard Windows codecs natively (MP4/MOV/H.264/HEVC/WMV/AAC/MP3/WAV); unsupported exotic codecs still probe, analyze, and export normally via Auto-Editor.
- The timeline is driven by the cut analysis. Enable **Auto** re-analysis or click **Refresh Cuts** after editing detection settings; without analysis the timeline shows the full source.
- Auto-Editor performs the actual rendering. This GUI is not a frame-level destructive trimmer and never modifies the source.

## Project layout

```text
src/
  main.rs              entry point, native viewport & runtime app mark
  state.rs             application state, shortcuts, async polling & actions
  util.rs              sanitizers, path normalization, RAII temp guards & timecode
  model/
    settings.rs        validated edit/export settings & CLI flag builders
    media.rs           media metadata, segments, effects & timeline slices
    queue.rs           render queue, active progress, user presets & persisted state
  engine/
    locate.rs          safe auto-editor binary discovery & verification
    probe.rs           bounded background media probe (`info --json`)
    analysis.rs        cancellable cut-map (`--export v3`) & `levels` analyzer
    job.rs             render job runner, ANSI sanitization & atomic replacement
    video.rs           Windows Media Foundation frame & filmstrip decoder
    audio.rs           Windows Media Foundation + WASAPI real-time audio player
  ui/
    mod.rs             root FCP-inspired NLE layout, resizable splitters & status rail
    theme.rs           calibrated FCP dark/light color system & font registration
    icons.rs           crisp vector icons
    widgets.rs         reusable pro-app controls, sliders, LCD timecode & toasts
    top_bar.rs         command toolbar & workspace pane toggles
    media_bin.rs       media libraries browser & drag-drop target
    viewer.rs          program monitor, Preview Cuts toggle, volume & transport row
    inspector/         Edit & Export inspector tabs, user presets & batch queue
    timeline/          Magnetic Timeline, Index, overlays, markers & console
```

## Licensing

This GUI source is a personal project and is provided as-is; no license is granted for
redistribution of the compiled application unless you add one.

Auto-Editor is a separate program and remains under its own license. The bundled
`bin\auto-editor.exe` links FFmpeg and other third-party components, which carry their own
license terms. Review the Auto-Editor and FFmpeg licenses before distributing this application
or its installer. This repository does not include the upstream binary.