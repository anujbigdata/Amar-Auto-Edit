# Amar Studio

A native Windows desktop front-end for [Auto-Editor](https://auto-editor.com), built with Rust,
egui and eframe. It wraps the real Auto-Editor CLI in a Premiere/Final Cut-style editing surface:
media bin, program monitor, inspector, cut timeline and a full export panel.

The GUI never re-implements the cut engine. Every edit and export is performed by a verified
Auto-Editor child process (the bundled `bin\auto-editor.exe` in the portable package), using
flags verified against version **31.11.0**.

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

- Windows 10 or Windows 11, 64-bit (x64), with a GPU/driver that supports OpenGL 3.3 for the
  UI and preview.
- Portable release ZIP: everything needed at runtime is included. No installer, admin rights,
  Python, or VC++ redistributable is required (the executable uses the static C runtime).
- Building or running from source: Rust stable with the MSVC toolchain (Visual Studio Build
  Tools + Windows SDK). The app also needs the official Auto-Editor 31.11.0 executable:
  - **Automatic discovery** only looks beside the application executable,
    `bin\auto-editor.exe` then `auto-editor.exe`. It requires a valid Authenticode signature
    from **Basswood-io LLC**, exact version **31.11.0**, and — for the bundled location — the
    pinned SHA-256 `2adae0f8020d23de491357f7d79215365720d67b8722204eaca2ae33876c88fa`.
  - **Locate engine** accepts only a user-selected executable signed by **Basswood-io LLC** and
    reporting exactly version **31.11.0**.
  - `PATH`, environment variables, persisted settings and compile-time developer paths are
    never used to locate or launch the engine.

Python is **not** required at runtime; the GUI talks to the verified executable directly. The
upstream binary is not committed to this repository, but release ZIPs bundle a verified copy.

## Build and run

```powershell
cargo build --release
# Put the verified Auto-Editor 31.11.0 engine beside the built executable
# (target\release\bin\auto-editor.exe or target\release\auto-editor.exe),
# or locate it with "Locate engine".
.\target\release\amar-auto-edit.exe "C:\path\to\clip.mp4"
```

For development:

```powershell
cargo run -- "C:\path\to\clip.mp4"
```

For a portable release build, compile with the static C runtime and remap absolute build paths
so they cannot leak into diagnostics or panic locations:

```powershell
$env:RUSTFLAGS = "-C target-feature=+crt-static --remap-path-prefix=$PWD=amar-studio"
cargo build --release --locked
```

Portable packages are assembled with the release script, which also verifies the engine's
SHA-256, signer and version, checks the executable's x64 format, DLL imports and embedded
paths, writes a `.sha256` file next to the ZIP, and smoke-tests a clean extraction (pass
`-SkipSmokeTest` on a headless machine).

Passing a media path is optional. You can also drag a file onto the executable, use
**Open with**, or import from the media bin. If the engine cannot be found automatically, use
**Locate engine** and pick the verified `auto-editor.exe`.

### Portable settings

Create an empty `portable.txt` beside `Amar Studio.exe` to store the window layout, presets
and preferences in `data\app.ron` inside the application folder. Without that marker, eframe
uses `%APPDATA%\Amar Studio`. The portable package ships with `portable.txt` enabled.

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
vendor GPU driver baseline for both builds; the safety changes add a small amount of code to the
executable but do not change these runtime characteristics):

| Metric | Before | After |
| --- | ---: | ---: |
| Release executable | 13.9 MB | 6.4 MB (−54%) |
| Empty-workspace private RAM | 499 MB | 97 MB (−81%) |
| Empty-workspace threads | 50 | 10 |
| Loaded-clip private RAM | 591–604 MB | 196 MB (−67%) |
| Loaded-clip threads | 66 | 30 |
| Playback peak private RAM | 298 MB* | 229 MB (−23%) |
| Empty-workspace idle CPU | 1.9% | 1.3% |

* Measured after the renderer switch but with the old 48-frame cache.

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
- Subprocesses run with a minimal system-only environment and the engine folder (or a private
  temporary directory) as their working directory; console output is sanitized and bounded.

## Safety and trust model

### Engine trust

- Only engines that pass Authenticode verification (signer **Basswood-io LLC**) and report exact
  version **31.11.0** are accepted.
- Automatic discovery is limited to the two app-adjacent paths and also pins the bundled engine's
  SHA-256; no `PATH`, environment, registry or persisted backend path is trusted.
- The backend selection is not persisted in settings.

### Process handling

- Every child process is assigned to a Windows Job Object with
  `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`; cancelling, timing out, or dropping the app terminates
  the whole process tree.
- Renders have a 12-hour total timeout and a 10-minute stall timeout. Probe/analysis workers are
  cancellable and joined with bounded deadlines, including on clip removal and app shutdown.
- Auxiliary engine subprocess concurrency is capped. stdout/stderr are consumed through bounded
  non-blocking channels (256 events, 32 KiB pending line, 4 KiB emitted line, 256-character
  progress titles) so a chatty or hostile child cannot exhaust memory.
- Child environments are reduced to an allowlist of system variables (`SystemRoot`, `WINDIR`,
  `SystemDrive`, `TEMP`, `TMP`, `ComSpec`, `OS`, `PATHEXT`, processor variables, and a
  system-only `PATH`); user profile, AppData and ProgramFiles variables are omitted.

### File and output safety

- The path resolver rejects empty, NUL-containing, flag-like, device/verbatim namespace paths,
  lexically normalizes `.`/`..`, and canonicalizes existing parent folders.
- Exports render to a randomized sibling temporary file in the destination folder. Reparse
  points, junctions and symlinks are refused for destination folders, temp files and staged
  outputs. Only a validated regular temporary file is committed atomically — via
  `ReplaceFileW` with backup/rollback, or `MoveFileExW` — so a failed render never leaves a
  half-written file under the final name and an existing output is preserved on failure.
- Multi-file exports (for example `clip-sequence`) render into a private same-volume temporary
  directory, re-validate every staged item, and commit with per-file backups and rollback on
  error. Commit and cleanup failures are reported explicitly instead of being hidden.
- Temporary workspaces use RAII cleanup that refuses to recursively delete a directory if it was
  swapped for a junction or reparse point.
- Persisted state is capped at 2 MiB; saved folders are re-validated as existing local
  non-network/non-device directories; custom presets are capped at 24 entries and 36-character
  names, and saved output paths are cleared from presets.
- Engine parsing is bounded: `info` JSON (1 MiB, 96-char text fields), timeline v3 JSON (8 MiB,
  64 tracks, 50k clips, 20k segments, 32 effects per clip), level samples (4096 entries), and
  persisted geometry/RGBA buffers are all size-checked before use.

### Display and Shell safety

- Terminal output strips ANSI CSI/OSC/DCS sequences, C1 controls, ASCII control characters and
  Unicode bidi/invisible format characters. Status text, toasts, console logs, progress titles,
  queue labels/errors and path tooltips pass through the display sanitizer; displayed filenames
  are sanitized on import.
- **Open** and **Reveal in folder** use Win32 Shell APIs (`ShellExecuteW`,
  `SHOpenFolderAndSelectItems`) on validated local regular files or directories. They never build
  an `explorer.exe /select,...` command line, and reject network, device, symlink and reparse
  targets.
- Source media is never modified.

## Known limitations

- Live video frame decoding and synchronized audio playback use Windows Media Foundation (`IMFSourceReader`) and WASAPI, supporting standard Windows codecs natively (MP4/MOV/H.264/HEVC/WMV/AAC/MP3/WAV); unsupported exotic codecs still probe, analyze, and export normally via Auto-Editor.
- The timeline is driven by the cut analysis. Enable **Auto** re-analysis or click **Refresh Cuts** after editing detection settings; without analysis the timeline shows the full source.
- Auto-Editor performs the actual rendering. This GUI is not a frame-level destructive trimmer and never modifies the source.
- The engine is trusted only after signature/version/hash verification; the app does not sandbox the engine from the rest of the user's filesystem.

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

Auto-Editor is a separate program and remains under its own license. Release ZIPs bundle the
official Auto-Editor 31.11.0 executable (Unlicense); it links FFmpeg and other third-party
components, which carry their own license terms. Review the Auto-Editor and FFmpeg licenses
before redistributing this application or its installer. This git repository does not include
the upstream binary.
