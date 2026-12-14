#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

//! Amar Studio — a Final Cut Pro–inspired native Rust front end for Auto-Editor.
//!
//! Architecture:
//! - `model`: Pure domain models, validated settings, and queue state.
//! - `engine`: Hardened subprocess orchestration (`auto-editor.exe` 31.11.0).
//! - `state`: Application state, background polling, shortcuts, and reducer.
//! - `ui`: Calibrated FCP pro-studio UI (Libraries, Viewer, Inspector, Magnetic Timeline).
//! - `util`: Security sanitizers, path normalization, RAII temp guards, and formatting.

mod engine;
mod model;
mod state;
mod ui;
mod util;

#[cfg(test)]
mod tests;

use egui::IconData;

fn main() -> eframe::Result<()> {
    let mut options = eframe::NativeOptions {
        // OpenGL/glow starts in a fraction of the time of the wgpu/D3D12
        // backend and keeps a much smaller driver/runtime footprint, which
        // matters more than raw triangle throughput for this 2D editor UI.
        renderer: eframe::Renderer::Glow,
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1580.0, 980.0])
            .with_min_inner_size([1120.0, 720.0])
            .with_title("Amar Studio — Pro Auto-Editor")
            .with_icon(window_icon()),
        ..Default::default()
    };

    // Portable packages ship a `portable.txt` marker next to the executable.
    // When it is present, keep persisted UI state in `data\app.ron` beside the
    // app so the extracted folder is self-contained and can be moved or deleted
    // as a unit, instead of writing to %APPDATA%. A read-only folder (or a
    // normal development build without the marker) keeps eframe's default.
    if let Some(storage_file) = portable_storage_file() {
        options.persistence_path = Some(storage_file);
    }

    eframe::run_native(
        "Amar Studio",
        options,
        Box::new(|cc| Ok(Box::new(state::App::new(cc)))),
    )
}

/// State file used when the app is running from a portable package (indicated
/// by a `portable.txt` file beside the executable). eframe expects the full
/// path of the RON state file here, not just the folder that holds it.
fn portable_storage_file() -> Option<std::path::PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let root = exe.parent()?;
    if !root.join("portable.txt").is_file() {
        return None;
    }
    let data = root.join("data");
    std::fs::create_dir_all(&data).ok()?;
    Some(data.join("app.ron"))
}

/// Runtime-generated Cobalt Blue -> Deep Navy NLE app mark with zero external
/// asset dependencies.
fn window_icon() -> IconData {
    let size = 64u32;
    let mut rgba = vec![0u8; (size * size * 4) as usize];
    for y in 0..size {
        for x in 0..size {
            let fx = x as f32 / (size - 1) as f32;
            let fy = y as f32 / (size - 1) as f32;
            let t = (fx * 0.45 + fy * 0.55).clamp(0.0, 1.0);
            let r = lerp(56.0, 22.0, t);
            let g = lerp(136.0, 78.0, t);
            let b = lerp(248.0, 196.0, t);
            let dx = (fx - 0.5).abs() * 2.0;
            let dy = (fy - 0.5).abs() * 2.0;
            let edge = dx.max(dy);
            let alpha = if edge > 0.94 {
                0
            } else if edge > 0.86 {
                ((0.94 - edge) / 0.08 * 255.0) as u8
            } else {
                255
            };
            let idx = ((y * size + x) * 4) as usize;
            rgba[idx] = r as u8;
            rgba[idx + 1] = g as u8;
            rgba[idx + 2] = b as u8;
            rgba[idx + 3] = alpha;
        }
    }
    let center = (size / 2) as f32;
    for y in 0..size {
        for x in 0..size {
            let dx = (x as f32 - center).abs();
            let dy = (y as f32 - center).abs();
            let star =
                (1.0 - (dx / 2.0 + dy / 16.0)).max(0.0) + (1.0 - (dy / 2.0 + dx / 16.0)).max(0.0);
            if star > 0.0 {
                let idx = ((y * size + x) * 4) as usize;
                let a = (star.min(1.0) * 210.0) as u8;
                rgba[idx] = ((rgba[idx] as u16 * (255 - a as u16) + 255 * a as u16) / 255) as u8;
                rgba[idx + 1] =
                    ((rgba[idx + 1] as u16 * (255 - a as u16) + 255 * a as u16) / 255) as u8;
                rgba[idx + 2] =
                    ((rgba[idx + 2] as u16 * (255 - a as u16) + 255 * a as u16) / 255) as u8;
                rgba[idx + 3] = rgba[idx + 3].max(a);
            }
        }
    }
    IconData {
        rgba,
        width: size,
        height: size,
    }
}

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}
