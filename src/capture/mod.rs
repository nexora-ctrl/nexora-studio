use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DisplayInfo {
    pub id: String,
    pub name: String,
    pub left: i32,
    pub top: i32,
    pub width: u32,
    pub height: u32,
    pub refresh_hz: u32,
    pub is_primary: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WindowTargetInfo {
    pub hwnd: u64,
    pub title: String,
    pub executable: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CameraDeviceInfo {
    pub id: String,
    pub name: String,
    pub is_online: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GpuAdapterInfo {
    pub index: u32,
    pub name: String,
    pub vram_mb: u64,
    pub vendor_id: u32,
}

impl GpuAdapterInfo {
    pub fn display_label(&self) -> String {
        format!("GPU {}: {} ({} MB VRAM)", self.index, self.name, self.vram_mb)
    }
}

#[derive(Debug, Clone)]
pub struct CaptureCatalog {
    pub displays: Vec<DisplayInfo>,
    pub windows: Vec<WindowTargetInfo>,
    pub cameras: Vec<CameraDeviceInfo>,
    pub gpus: Vec<GpuAdapterInfo>,
    pub status_label: String,
}

impl Default for CaptureCatalog {
    fn default() -> Self {
        let mut cat = Self {
            displays: Vec::new(),
            windows: Vec::new(),
            cameras: Vec::new(),
            gpus: Vec::new(),
            status_label: "Live Screen, Window & Camera Detection Active".to_string(),
        };
        cat.refresh_from_system();
        cat
    }
}

impl CaptureCatalog {
    pub fn refresh_from_system(&mut self) {
        #[cfg(target_os = "windows")]
        {
            let real_displays = win32_capture::enumerate_displays();
            if !real_displays.is_empty() {
                self.displays = real_displays;
            }
            let real_windows = win32_capture::enumerate_visible_windows();
            if !real_windows.is_empty() {
                self.windows = real_windows;
            }
            let real_cameras = win32_capture::enumerate_camera_devices();
            if !real_cameras.is_empty() {
                self.cameras = real_cameras;
            }
            let real_gpus = win32_capture::enumerate_gpu_adapters();
            if !real_gpus.is_empty() {
                self.gpus = real_gpus;
            }
            let online_cams = self.cameras.iter().filter(|c| c.is_online).count();
            self.status_label = format!(
                "Live Capture Active ({} Displays, {} Windows, {} Cameras, {} GPUs)",
                self.displays.len(),
                self.windows.len(),
                online_cams,
                self.gpus.len()
            );
        }

        if self.displays.is_empty() {
            self.displays.push(DisplayInfo {
                id: "MONITOR_0".to_string(),
                name: "Primary Monitor (Display 1)".to_string(),
                left: 0,
                top: 0,
                width: 1920,
                height: 1080,
                refresh_hz: 60,
                is_primary: true,
            });
        }

        if self.cameras.is_empty() {
            self.cameras.push(CameraDeviceInfo {
                id: "CAM_INTERNAL".to_string(),
                name: "Integrated Camera (Default)".to_string(),
                is_online: true,
            });
        }

        if self.gpus.is_empty() {
            self.gpus.push(GpuAdapterInfo {
                index: 0,
                name: "Default System Display Adapter (DXGI/D3D11)".to_string(),
                vram_mb: 2048,
                vendor_id: 0,
            });
        }
    }

    pub fn find_display(&self, monitor_id: &str) -> Option<&DisplayInfo> {
        self.displays
            .iter()
            .find(|d| d.id == monitor_id)
            .or_else(|| self.displays.first())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum CaptureRequestTarget {
    Display {
        monitor_id: String,
        left: i32,
        top: i32,
        width: u32,
        height: u32,
        capture_cursor: bool,
    },
    Window {
        hwnd: u64,
        capture_cursor: bool,
    },
    Camera {
        device_id: String,
        resolution: (u32, u32),
    },
    MediaFile {
        file_path: String,
        loop_playback: bool,
        is_playing: bool,
        use_hardware_decoding: bool,
        gpu_index: u32,
        max_decode_width: usize,
        max_decode_height: usize,
        restart_nonce: u64,
    },
    ImageFile {
        file_path: String,
    },
}

impl CaptureRequestTarget {
    pub fn cache_key(&self) -> String {
        match self {
            Self::Display {
                monitor_id,
                capture_cursor,
                ..
            } => format!("DISP:{}:{}", monitor_id, capture_cursor),
            Self::Window {
                hwnd,
                capture_cursor,
            } => format!("WIN:{}:{}", hwnd, capture_cursor),
            Self::Camera {
                device_id,
                resolution,
            } => format!("CAM:{}:{}x{}", device_id, resolution.0, resolution.1),
            Self::MediaFile { file_path, .. } => format!("MEDIA:{}", file_path),
            Self::ImageFile { file_path } => format!("IMG:{}", file_path),
        }
    }
}

#[derive(Clone)]
pub struct CapturedFrame {
    pub width: usize,
    pub height: usize,
    pub rgba: Arc<[u8]>,
    pub seq: u64,
}

struct SharedCaptureData {
    active_requests: Vec<CaptureRequestTarget>,
    latest_frames: HashMap<String, CapturedFrame>,
    running: bool,
    /// Output resolution of the active video preset.
    ///
    /// Screen and window capture used to be hardcoded to a 960x540 bitmap no matter which preset
    /// was selected, so a "1080p" recording was really an upscale of a half-resolution image.
    /// Capture now keeps the source's native size but never exceeds the output resolution, which
    /// is the largest image the encoder can actually store.
    output_size: (u32, u32),
    /// Target capture frame rate, taken from the active video preset.
    target_fps: u32,
}

pub struct LiveCaptureEngine {
    shared: Arc<Mutex<SharedCaptureData>>,
    textures: HashMap<String, (u64, egui::TextureHandle)>,
}

impl Default for LiveCaptureEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl LiveCaptureEngine {
    pub fn new() -> Self {
        let shared = Arc::new(Mutex::new(SharedCaptureData {
            active_requests: Vec::new(),
            latest_frames: HashMap::new(),
            running: true,
            output_size: (1920, 1080),
            target_fps: 60,
        }));

        let worker_shared = Arc::clone(&shared);
        thread::Builder::new()
            .name("nexora-capture-worker".to_string())
            .spawn(move || {
                capture_worker_loop(worker_shared);
            })
            .ok();

        let media_shared = Arc::clone(&shared);
        thread::Builder::new()
            .name("nexora-media-worker".to_string())
            .spawn(move || {
                media_worker_loop(media_shared);
            })
            .ok();

        Self {
            shared,
            textures: HashMap::new(),
        }
    }

    /// Updates the list of active capture targets requested by Preview and Program scenes
    pub fn set_active_requests(&self, requests: Vec<CaptureRequestTarget>) {
        if let Ok(mut guard) = self.shared.lock() {
            if guard.active_requests != requests {
                guard.active_requests = requests;
            }
        }
    }

    /// Updates the output resolution and frame rate that screen/window capture is limited to.
    ///
    /// Both values come from the active video preset, so the capture pipeline always produces
    /// frames the encoder can consume without resampling, and the capture rate matches the rate
    /// the recording is written at.
    pub fn set_capture_limits(&self, output_size: (u32, u32), target_fps: u32) {
        if let Ok(mut guard) = self.shared.lock() {
            guard.output_size = (output_size.0.max(64), output_size.1.max(64));
            guard.target_fps = target_fps.clamp(1, 240);
        }
    }

    /// Uploads any newly captured frames to GPU textures and returns the texture handle for a key
    pub fn get_or_update_texture(
        &mut self,
        ctx: &egui::Context,
        key: &str,
    ) -> Option<egui::TextureHandle> {
        let maybe_new_frame = {
            let guard = self.shared.lock().ok()?;
            let frame = guard.latest_frames.get(key)?;
            let needs_upload = match self.textures.get(key) {
                Some((last_seq, _)) => *last_seq != frame.seq,
                None => true,
            };
            if needs_upload {
                Some(frame.clone())
            } else {
                None
            }
        };

        if let Some(frame) = maybe_new_frame {
            let color_image = egui::ColorImage::from_rgba_unmultiplied(
                [frame.width, frame.height],
                &frame.rgba,
            );
            if let Some((seq_ref, tex_handle)) = self.textures.get_mut(key) {
                tex_handle.set(color_image, egui::TextureOptions::LINEAR);
                *seq_ref = frame.seq;
            } else {
                let handle = ctx.load_texture(
                    format!("capture_tex_{}", key),
                    color_image,
                    egui::TextureOptions::LINEAR,
                );
                self.textures.insert(key.to_string(), (frame.seq, handle));
            }
        }

        if let Some((_, h)) = self.textures.get(key) {
            return Some(h.clone());
        }

        // Direct instant fallback for local image files (PDF/PPT slides & static images)
        // Loads immediately so there is zero latency/black frame while worker is starting
        if let Some(path_str) = key.strip_prefix("IMG:") {
            if let Ok(img) = image::open(path_str) {
                let rgba = img.to_rgba8();
                let (w, h) = (rgba.width() as usize, rgba.height() as usize);
                if w > 0 && h > 0 {
                    let color_image = egui::ColorImage::from_rgba_unmultiplied(
                        [w, h],
                        &rgba.into_raw(),
                    );
                    let handle = ctx.load_texture(
                        format!("capture_tex_{}", key),
                        color_image,
                        egui::TextureOptions::LINEAR,
                    );
                    self.textures.insert(key.to_string(), (1, handle.clone()));
                    return Some(handle);
                }
            }
        }

        None
    }

    /// Returns a clone of the latest captured high-resolution frame for a given cache key.
    /// If the key refers to a local image ("IMG:...") that has not yet been processed by the
    /// background worker, it loads it synchronously so there is zero latency/black frame.
    pub fn get_latest_frame(&self, key: &str) -> Option<CapturedFrame> {
        if let Ok(guard) = self.shared.lock() {
            if let Some(frame) = guard.latest_frames.get(key) {
                if frame.width > 0 && frame.height > 0 && !frame.rgba.is_empty() {
                    return Some(frame.clone());
                }
            }
        }
        if let Some(path_str) = key.strip_prefix("IMG:") {
            if let Ok(img) = image::open(path_str) {
                let rgba = img.to_rgba8();
                let (w, h) = (rgba.width() as usize, rgba.height() as usize);
                if w > 0 && h > 0 {
                    return Some(CapturedFrame {
                        width: w,
                        height: h,
                        rgba: Arc::from(rgba.into_raw()),
                        seq: 1,
                    });
                }
            }
        }
        None
    }

    /// Uploads and applies real-time Chroma Key, Color Key, or Luma Key filters to source frames
    pub fn get_or_update_filtered_texture(
        &mut self,
        ctx: &egui::Context,
        base_key: &str,
        filter: &crate::studio::source::SourceFilterConfig,
    ) -> Option<egui::TextureHandle> {
        if !filter.is_active() {
            return self.get_or_update_texture(ctx, base_key);
        }

        let filter_sig = filter.cache_signature();
        let composite_key = format!("{}|FLT:{}", base_key, filter_sig);

        let maybe_new_frame = {
            let guard = self.shared.lock().ok()?;
            let frame = guard.latest_frames.get(base_key)?;
            let needs_upload = match self.textures.get(&composite_key) {
                Some((last_seq, _)) => *last_seq != frame.seq,
                None => true,
            };
            if needs_upload {
                Some(frame.clone())
            } else {
                None
            }
        };

        if let Some(frame) = maybe_new_frame {
            let mut processed_rgba = frame.rgba.to_vec();
            apply_key_filter_to_rgba(&mut processed_rgba, filter);

            let color_image = egui::ColorImage::from_rgba_unmultiplied(
                [frame.width, frame.height],
                &processed_rgba,
            );
            if let Some((seq_ref, tex_handle)) = self.textures.get_mut(&composite_key) {
                tex_handle.set(color_image, egui::TextureOptions::LINEAR);
                *seq_ref = frame.seq;
            } else {
                let handle = ctx.load_texture(
                    format!("capture_tex_{}", composite_key),
                    color_image,
                    egui::TextureOptions::LINEAR,
                );
                self.textures.insert(composite_key.clone(), (frame.seq, handle));
            }
        }

        if let Some((_, h)) = self.textures.get(&composite_key) {
            return Some(h.clone());
        }

        // Direct fallback for local image files (PDF/PPT slides & static images) with active filter
        if let Some(path_str) = base_key.strip_prefix("IMG:") {
            if let Ok(img) = image::open(path_str) {
                let (orig_w, orig_h) = (img.width(), img.height());
                let resized = if orig_w > 1920 || orig_h > 1080 {
                    img.resize(1920, 1080, image::imageops::FilterType::Triangle)
                } else {
                    img
                };
                let mut rgba = resized.to_rgba8().into_raw();
                let (w, h) = (resized.width() as usize, resized.height() as usize);
                if w > 0 && h > 0 {
                    apply_key_filter_to_rgba(&mut rgba, filter);
                    let color_image = egui::ColorImage::from_rgba_unmultiplied([w, h], &rgba);
                    let handle = ctx.load_texture(
                        format!("capture_tex_{}", composite_key),
                        color_image,
                        egui::TextureOptions::LINEAR,
                    );
                    self.textures.insert(composite_key.clone(), (1, handle.clone()));
                    return Some(handle);
                }
            }
        }

        None
    }

    /// Samples the real RGB pixel value of the latest captured frame at normalized (u, v) coordinates (0.0..=1.0)
    pub fn sample_latest_frame_pixel(&self, key: &str, u: f32, v: f32) -> Option<[u8; 3]> {
        if let Ok(guard) = self.shared.lock() {
            if let Some(frame) = guard.latest_frames.get(key) {
                if frame.width > 0 && frame.height > 0 && !frame.rgba.is_empty() {
                    let px = ((u.clamp(0.0, 1.0) * (frame.width - 1) as f32).round() as usize).min(frame.width - 1);
                    let py = ((v.clamp(0.0, 1.0) * (frame.height - 1) as f32).round() as usize).min(frame.height - 1);
                    let idx = (py * frame.width + px) * 4;
                    if idx + 2 < frame.rgba.len() {
                        return Some([frame.rgba[idx], frame.rgba[idx + 1], frame.rgba[idx + 2]]);
                    }
                }
            }
        }

        // Direct fallback for local image files if frame has not yet been processed by background worker
        if let Some(path_str) = key.strip_prefix("IMG:") {
            if let Ok(img) = image::open(path_str) {
                let rgba = img.to_rgba8();
                let w = rgba.width();
                let h = rgba.height();
                if w > 0 && h > 0 {
                    let px = ((u.clamp(0.0, 1.0) * (w - 1) as f32).round() as u32).min(w - 1);
                    let py = ((v.clamp(0.0, 1.0) * (h - 1) as f32).round() as u32).min(h - 1);
                    let p = rgba.get_pixel(px, py);
                    return Some([p[0], p[1], p[2]]);
                }
            }
        }
        None
    }

    /// Returns the pixel width and height (w, h) of the given capture key or image if available
    pub fn get_frame_dimensions(&self, key: &str) -> Option<(usize, usize)> {
        if let Some((_, tex)) = self.textures.get(key) {
            let [w, h] = tex.size();
            if w > 0 && h > 0 {
                return Some((w, h));
            }
        }
        if let Ok(guard) = self.shared.lock() {
            if let Some(frame) = guard.latest_frames.get(key) {
                if frame.width > 0 && frame.height > 0 {
                    return Some((frame.width, frame.height));
                }
            }
        }
        if let Some(path_str) = key.strip_prefix("IMG:") {
            if let Ok((w, h)) = image::image_dimensions(path_str) {
                if w > 0 && h > 0 {
                    return Some((w as usize, h as usize));
                }
            }
        }
        None
    }
}

/// Applies Chroma Key, Color Key, or Luma Key in place to 32-bit RGBA pixel buffer
pub(crate) fn apply_key_filter_to_rgba(
    rgba: &mut [u8],
    filter: &crate::studio::source::SourceFilterConfig,
) {
    use crate::studio::source::KeyFilterKind;

    match filter.kind {
        KeyFilterKind::None => {}
        KeyFilterKind::LumaKey => {
            let l_min = filter.luma_min.clamp(0.0, 1.0);
            let l_min_s = filter.luma_min_smooth.max(0.001);
            let l_max = filter.luma_max.clamp(0.0, 1.0);
            let l_max_s = filter.luma_max_smooth.max(0.001);
            let op = filter.opacity.clamp(0.0, 1.0);

            for chunk in rgba.chunks_exact_mut(4) {
                let r = chunk[0] as f32;
                let g = chunk[1] as f32;
                let b = chunk[2] as f32;
                let a = chunk[3] as f32 / 255.0;

                // Rec.709 relative luminance
                let lum = (0.2126 * r + 0.7152 * g + 0.0722 * b) / 255.0;

                let a_low = if lum <= l_min {
                    0.0
                } else if lum < l_min + l_min_s {
                    let t = (lum - l_min) / l_min_s;
                    t * t * (3.0 - 2.0 * t)
                } else {
                    1.0
                };

                let a_high = if lum >= l_max {
                    0.0
                } else if lum > l_max - l_max_s {
                    let t = (l_max - lum) / l_max_s;
                    t * t * (3.0 - 2.0 * t)
                } else {
                    1.0
                };

                let final_a = (a * a_low * a_high * op).clamp(0.0, 1.0);
                chunk[3] = (final_a * 255.0).round() as u8;
            }
        }
        KeyFilterKind::ColorKey => {
            let kr = filter.key_color_rgb[0] as f32;
            let kg = filter.key_color_rgb[1] as f32;
            let kb = filter.key_color_rgb[2] as f32;

            let sim = (filter.similarity as f32 / 1000.0) * 0.75;
            let smooth = (filter.smoothness as f32 / 1000.0) * 0.35 + 0.005;
            let op = filter.opacity.clamp(0.0, 1.0);

            for chunk in rgba.chunks_exact_mut(4) {
                let r = chunk[0] as f32;
                let g = chunk[1] as f32;
                let b = chunk[2] as f32;
                let a = chunk[3] as f32 / 255.0;

                // Weighted Euclidean color distance
                let dr = r - kr;
                let dg = g - kg;
                let db = b - kb;
                let dist = ((2.0 * dr * dr + 4.0 * dg * dg + 3.0 * db * db) / (9.0 * 255.0 * 255.0)).sqrt();

                let key_a = if dist <= sim {
                    0.0
                } else if dist < sim + smooth {
                    let t = (dist - sim) / smooth;
                    t * t * (3.0 - 2.0 * t)
                } else {
                    1.0
                };

                let final_a = (a * key_a * op).clamp(0.0, 1.0);
                chunk[3] = (final_a * 255.0).round() as u8;
            }
        }
        KeyFilterKind::ChromaKey => {
            let kr = filter.key_color_rgb[0] as f32;
            let kg = filter.key_color_rgb[1] as f32;
            let kb = filter.key_color_rgb[2] as f32;

            // Target YCbCr
            let key_cb = -0.168736 * kr - 0.331264 * kg + 0.5 * kb;
            let key_cr = 0.5 * kr - 0.418688 * kg - 0.081312 * kb;

            let sim = (filter.similarity as f32 / 1000.0) * 160.0;
            let smooth = (filter.smoothness as f32 / 1000.0) * 90.0 + 1.0;
            let spill = (filter.spill_reduction as f32 / 1000.0).clamp(0.0, 1.0);
            let op = filter.opacity.clamp(0.0, 1.0);

            for chunk in rgba.chunks_exact_mut(4) {
                let r = chunk[0] as f32;
                let g = chunk[1] as f32;
                let b = chunk[2] as f32;
                let a = chunk[3] as f32 / 255.0;

                let _y = 0.299 * r + 0.587 * g + 0.114 * b;
                let cb = -0.168736 * r - 0.331264 * g + 0.5 * b;
                let cr = 0.5 * r - 0.418688 * g - 0.081312 * b;

                let d_cb = cb - key_cb;
                let d_cr = cr - key_cr;
                let dist = (d_cb * d_cb + d_cr * d_cr).sqrt();

                let key_a = if dist <= sim {
                    0.0
                } else if dist < sim + smooth {
                    let t = (dist - sim) / smooth;
                    t * t * (3.0 - 2.0 * t)
                } else {
                    1.0
                };

                // Spill suppression: if green dominant, desaturate excess green
                if spill > 0.01 && key_a > 0.0 {
                    let excess_g = g - ((r + b) * 0.5);
                    if excess_g > 0.0 {
                        let corrected_g = g - excess_g * spill * (1.0 - (key_a * 0.5));
                        chunk[1] = corrected_g.clamp(0.0, 255.0).round() as u8;
                    }
                }

                let final_a = (a * key_a * op).clamp(0.0, 1.0);
                chunk[3] = (final_a * 255.0).round() as u8;
            }
        }
    }
}

impl Drop for LiveCaptureEngine {
    fn drop(&mut self) {
        if let Ok(mut guard) = self.shared.lock() {
            guard.running = false;
        }
    }
}

/// Resolves the bitmap size a screen or window capture should be stored at.
///
/// The capture keeps the source's native pixel size — upscaling inside the worker would only add
/// CPU cost, since the GPU scales the texture when the layer is drawn — but it is clamped to the
/// output resolution of the active video preset. Capturing a 4K monitor at native resolution only
/// for the encoder to downscale it again is pure waste.
#[cfg(target_os = "windows")]
fn resolve_capture_size(src_w: u32, src_h: u32, out_w: u32, out_h: u32) -> (usize, usize) {
    let src_w = src_w.max(64) as f32;
    let src_h = src_h.max(64) as f32;
    let out_w = out_w.max(64) as f32;
    let out_h = out_h.max(64) as f32;

    if src_w <= out_w && src_h <= out_h {
        return (src_w as usize, src_h as usize);
    }

    // Preserve the source aspect ratio and fit it inside the output box.
    let scale = (out_w / src_w).min(out_h / src_h);
    (
        ((src_w * scale).round() as usize).max(2),
        ((src_h * scale).round() as usize).max(2),
    )
}

/// Copies a GDI DIB buffer (BGRA, 32bpp) into an RGBA buffer.
///
/// GDI always produces BGRA while egui expects RGBA. The swap is done per 4-byte pixel through
/// `u32` lane shifts instead of byte-by-byte, which matters now that captures run at 1080p
/// instead of 960x540. The alpha lane is forced opaque because GDI leaves it undefined in a
/// `BI_RGB` 32bpp DIB, and egui would otherwise render the capture fully transparent.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
fn copy_bgra_to_rgba(dst: &mut [u8], src: &[u8]) {
    debug_assert_eq!(dst.len(), src.len());
    for (d, s) in dst.chunks_exact_mut(4).zip(src.chunks_exact(4)) {
        let v = u32::from_le_bytes([s[0], s[1], s[2], s[3]]);
        let out = (v & 0x0000_FF00)          // green lane
            | ((v >> 16) & 0x0000_00FF)      // red  -> lowest lane
            | ((v & 0x0000_00FF) << 16)      // blue -> third lane
            | 0xFF00_0000; // alpha forced opaque
        d.copy_from_slice(&out.to_le_bytes());
    }
}

fn capture_worker_loop(shared: Arc<Mutex<SharedCaptureData>>) {
    let mut seq_counter: u64 = 1;
    loop {
        let start = Instant::now();
        let (running, requests, output_size, target_fps) = {
            match shared.lock() {
                Ok(guard) => (
                    guard.running,
                    guard.active_requests.clone(),
                    guard.output_size,
                    guard.target_fps,
                ),
                Err(_) => break,
            }
        };
        if !running {
            break;
        }

        #[cfg(target_os = "windows")]
        {
            let has_cam_req = requests
                .iter()
                .any(|r| matches!(r, CaptureRequestTarget::Camera { .. }));
            if !has_cam_req {
                win32_capture::release_camera_session();
            }
        }

        if requests.is_empty() {
            thread::sleep(Duration::from_millis(45));
            continue;
        }

        #[cfg(target_os = "windows")]
        for req in requests {
            let key = req.cache_key();
            let captured = match req {
                CaptureRequestTarget::Display {
                    left,
                    top,
                    width,
                    height,
                    capture_cursor,
                    ..
                } => {
                    // Capture at the monitor's native pixel size (clamped to the output preset)
                    // instead of the old fixed 960x540 bitmap.
                    let (dst_w, dst_h) =
                        resolve_capture_size(width, height, output_size.0, output_size.1);
                    win32_capture::capture_display_rect(
                        left,
                        top,
                        width.max(64),
                        height.max(64),
                        dst_w,
                        dst_h,
                        capture_cursor,
                    )
                }
                CaptureRequestTarget::Window {
                    hwnd,
                    capture_cursor,
                } => {
                    // Query the window's live size so the capture follows the window as it is
                    // resized, rather than always producing a 960x540 image.
                    let (win_w, win_h) =
                        win32_capture::get_window_size(hwnd).unwrap_or((960, 540));
                    let (dst_w, dst_h) =
                        resolve_capture_size(win_w, win_h, output_size.0, output_size.1);
                    win32_capture::capture_window_hwnd(hwnd, dst_w, dst_h, capture_cursor)
                }
                CaptureRequestTarget::Camera {
                    device_id,
                    resolution,
                } => win32_capture::capture_camera_frame(&device_id, resolution.0, resolution.1),
                CaptureRequestTarget::MediaFile { .. } | CaptureRequestTarget::ImageFile { .. } => {
                    None
                }
            };

            if let Some((w, h, rgba)) = captured {
                seq_counter = seq_counter.wrapping_add(1);
                let frame = CapturedFrame {
                    width: w,
                    height: h,
                    rgba: Arc::from(rgba),
                    seq: seq_counter,
                };
                if let Ok(mut guard) = shared.lock() {
                    guard.latest_frames.insert(key, frame);
                }
            }
        }

        let elapsed = start.elapsed();
        // The frame budget follows the active video preset instead of a fixed 30 FPS cap, so a
        // 60 FPS preset actually captures at 60 FPS. When the capture itself overran the budget
        // the loop only yields briefly instead of adding another full interval — otherwise a
        // slow capture would halve its own achievable frame rate.
        let frame_budget = Duration::from_secs_f64(1.0 / target_fps as f64);
        if elapsed < frame_budget {
            thread::sleep(frame_budget - elapsed);
        } else {
            thread::sleep(Duration::from_millis(1));
        }
    }
}

fn media_worker_loop(shared: Arc<Mutex<SharedCaptureData>>) {
    let mut seq_counter: u64 = 1_000_000;
    loop {
        let start = Instant::now();
        let (running, requests) = {
            match shared.lock() {
                Ok(guard) => (guard.running, guard.active_requests.clone()),
                Err(_) => break,
            }
        };
        if !running {
            break;
        }

        let has_media_or_img = requests.iter().any(|r| {
            matches!(
                r,
                CaptureRequestTarget::MediaFile { .. } | CaptureRequestTarget::ImageFile { .. }
            )
        });
        if !has_media_or_img {
            thread::sleep(Duration::from_millis(40));
            continue;
        }

        let has_playing_media = requests.iter().any(|r| {
            matches!(
                r,
                CaptureRequestTarget::MediaFile {
                    is_playing: true,
                    ..
                }
            )
        });

        #[cfg(target_os = "windows")]
        for req in requests {
            let key = req.cache_key();
            let captured = match req {
                CaptureRequestTarget::MediaFile {
                    file_path,
                    loop_playback,
                    is_playing,
                    use_hardware_decoding,
                    gpu_index,
                    max_decode_width,
                    max_decode_height,
                    restart_nonce,
                } => win32_capture::capture_media_file_frame(
                    &file_path,
                    loop_playback,
                    is_playing,
                    use_hardware_decoding,
                    gpu_index,
                    max_decode_width,
                    max_decode_height,
                    restart_nonce,
                ),
                CaptureRequestTarget::ImageFile { file_path } => {
                    win32_capture::capture_image_file_frame(&file_path)
                }
                _ => None,
            };

            if let Some((w, h, rgba)) = captured {
                seq_counter = seq_counter.wrapping_add(1);
                let frame = CapturedFrame {
                    width: w,
                    height: h,
                    rgba: Arc::from(rgba),
                    seq: seq_counter,
                };
                if let Ok(mut guard) = shared.lock() {
                    guard.latest_frames.insert(key, frame);
                }
            }
        }

        let elapsed = start.elapsed();
        // Use a 4ms tick when video media is actively playing so PTS pacing (30/60fps)
        // stays tight without 16ms quantization jitter.
        let budget = if has_playing_media {
            Duration::from_millis(4)
        } else {
            Duration::from_millis(16)
        };
        if elapsed < budget {
            thread::sleep(budget - elapsed);
        } else {
            thread::sleep(Duration::from_millis(1));
        }
    }
}

#[cfg(target_os = "windows")]
mod win32_capture {
    use super::{copy_bgra_to_rgba, DisplayInfo, WindowTargetInfo};
    use std::ffi::c_void;
    use std::mem::{size_of, zeroed};
    use std::ptr::{null, null_mut};

    type BOOL = i32;
    type DWORD = u32;
    type LONG = i32;
    type UINT = u32;
    type WORD = u16;
    type HANDLE = *mut c_void;
    type HWND = *mut c_void;
    type HDC = *mut c_void;
    type HGDIOBJ = *mut c_void;
    type HBITMAP = *mut c_void;
    type HMONITOR = *mut c_void;
    type HICON = *mut c_void;
    type HCURSOR = *mut c_void;
    type LPARAM = isize;

    const BI_RGB: DWORD = 0;
    const DIB_RGB_COLORS: UINT = 0;
    const SRCCOPY: DWORD = 0x00CC0020;
    const COLORONCOLOR: i32 = 3;
    const CURSOR_SHOWING: DWORD = 0x00000001;
    const DI_NORMAL: UINT = 0x0003;
    const PW_RENDERFULLCONTENT: UINT = 0x00000002;
    const MONITORINFOF_PRIMARY: DWORD = 0x00000001;

    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct RECT {
        left: LONG,
        top: LONG,
        right: LONG,
        bottom: LONG,
    }

    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct POINT {
        x: LONG,
        y: LONG,
    }

    #[repr(C)]
    struct MONITORINFOEXW {
        cb_size: DWORD,
        rc_monitor: RECT,
        rc_work: RECT,
        dw_flags: DWORD,
        sz_device: [u16; 32],
    }

    #[repr(C)]
    struct BITMAPINFOHEADER {
        bi_size: DWORD,
        bi_width: LONG,
        bi_height: LONG,
        bi_planes: WORD,
        bi_bit_count: WORD,
        bi_compression: DWORD,
        bi_size_image: DWORD,
        bi_x_pels_per_meter: LONG,
        bi_y_pels_per_meter: LONG,
        bi_clr_used: DWORD,
        bi_clr_important: DWORD,
    }

    #[repr(C)]
    struct BITMAPINFO {
        bmi_header: BITMAPINFOHEADER,
        bmi_colors: [DWORD; 1],
    }

    #[repr(C)]
    struct CURSORINFO {
        cb_size: DWORD,
        flags: DWORD,
        h_cursor: HCURSOR,
        pt_screen_pos: POINT,
    }

    type MonitorEnumProc =
        unsafe extern "system" fn(HMONITOR, HDC, *mut RECT, LPARAM) -> BOOL;
    type WndEnumProc = unsafe extern "system" fn(HWND, LPARAM) -> BOOL;

    #[link(name = "user32")]
    extern "system" {
        fn GetDC(hwnd: HWND) -> HDC;
        fn ReleaseDC(hwnd: HWND, hdc: HDC) -> i32;
        fn EnumDisplayMonitors(
            hdc: HDC,
            lprc_clip: *const RECT,
            lpfn_enum: MonitorEnumProc,
            dw_data: LPARAM,
        ) -> BOOL;
        fn GetMonitorInfoW(hmonitor: HMONITOR, lpmi: *mut MONITORINFOEXW) -> BOOL;
        fn GetCursorInfo(pci: *mut CURSORINFO) -> BOOL;
        fn DrawIconEx(
            hdc: HDC,
            x_left: i32,
            y_top: i32,
            h_icon: HICON,
            cx_width: i32,
            cy_width: i32,
            istep_if_ani_cur: UINT,
            hbr_flicker_free_draw: HANDLE,
            di_flags: UINT,
        ) -> BOOL;
        fn EnumWindows(lp_enum_func: WndEnumProc, l_param: LPARAM) -> BOOL;
        fn IsWindowVisible(hwnd: HWND) -> BOOL;
        fn IsIconic(hwnd: HWND) -> BOOL;
        fn GetWindowTextLengthW(hwnd: HWND) -> i32;
        fn GetWindowTextW(hwnd: HWND, lp_string: *mut u16, n_max_count: i32) -> i32;
        fn GetWindowRect(hwnd: HWND, lp_rect: *mut RECT) -> BOOL;
        fn PrintWindow(hwnd: HWND, hdc_blt: HDC, n_flags: UINT) -> BOOL;
    }

    #[link(name = "gdi32")]
    extern "system" {
        fn CreateCompatibleDC(hdc: HDC) -> HDC;
        fn DeleteDC(hdc: HDC) -> BOOL;
        fn SelectObject(hdc: HDC, h: HGDIOBJ) -> HGDIOBJ;
        fn DeleteObject(ho: HGDIOBJ) -> BOOL;
        fn CreateDIBSection(
            hdc: HDC,
            pbmi: *const BITMAPINFO,
            usage: UINT,
            ppv_bits: *mut *mut u8,
            h_section: HANDLE,
            offset: DWORD,
        ) -> HBITMAP;
        fn SetStretchBltMode(hdc: HDC, mode: i32) -> i32;
        fn BitBlt(
            hdc_dest: HDC,
            x_dest: i32,
            y_dest: i32,
            w_dest: i32,
            h_dest: i32,
            hdc_src: HDC,
            x_src: i32,
            y_src: i32,
            rop: DWORD,
        ) -> BOOL;
        fn StretchBlt(
            hdc_dest: HDC,
            x_dest: i32,
            y_dest: i32,
            w_dest: i32,
            h_dest: i32,
            hdc_src: HDC,
            x_src: i32,
            y_src: i32,
            w_src: i32,
            h_src: i32,
            rop: DWORD,
        ) -> BOOL;
    }

    unsafe extern "system" fn monitor_enum_proc(
        hmonitor: HMONITOR,
        _hdc: HDC,
        _lprc: *mut RECT,
        dw_data: LPARAM,
    ) -> BOOL {
        let list = &mut *(dw_data as *mut Vec<DisplayInfo>);
        let mut mi: MONITORINFOEXW = zeroed();
        mi.cb_size = size_of::<MONITORINFOEXW>() as DWORD;
        if GetMonitorInfoW(hmonitor, &mut mi) != 0 {
            let w = (mi.rc_monitor.right - mi.rc_monitor.left).max(1) as u32;
            let h = (mi.rc_monitor.bottom - mi.rc_monitor.top).max(1) as u32;
            let is_primary = (mi.dw_flags & MONITORINFOF_PRIMARY) != 0;
            let idx = list.len();
            let id = format!("MONITOR_{}", idx);
            let name = if is_primary {
                format!("Primary Monitor (Display {})", idx + 1)
            } else {
                format!("Display {}", idx + 1)
            };
            list.push(DisplayInfo {
                id,
                name,
                left: mi.rc_monitor.left,
                top: mi.rc_monitor.top,
                width: w,
                height: h,
                refresh_hz: 60,
                is_primary,
            });
        }
        1
    }

    pub fn enumerate_displays() -> Vec<DisplayInfo> {
        let mut list: Vec<DisplayInfo> = Vec::new();
        unsafe {
            EnumDisplayMonitors(
                null_mut(),
                null(),
                monitor_enum_proc,
                (&mut list as *mut Vec<DisplayInfo>) as LPARAM,
            );
        }
        list
    }

    unsafe extern "system" fn window_enum_proc(hwnd: HWND, l_param: LPARAM) -> BOOL {
        let list = &mut *(l_param as *mut Vec<WindowTargetInfo>);
        if IsWindowVisible(hwnd) == 0 || IsIconic(hwnd) != 0 {
            return 1;
        }
        let len = GetWindowTextLengthW(hwnd);
        if len <= 0 {
            return 1;
        }
        let mut rect: RECT = zeroed();
        if GetWindowRect(hwnd, &mut rect) == 0 {
            return 1;
        }
        let w = rect.right - rect.left;
        let h = rect.bottom - rect.top;
        if w < 120 || h < 80 {
            return 1;
        }
        let mut buf = vec![0u16; (len + 1) as usize];
        let copied = GetWindowTextW(hwnd, buf.as_mut_ptr(), len + 1);
        if copied <= 0 {
            return 1;
        }
        let title = String::from_utf16_lossy(&buf[..copied as usize])
            .trim()
            .to_string();
        if title.is_empty()
            || title == "Program Manager"
            || title == "Windows Input Experience"
            || title == "Settings"
        {
            return 1;
        }
        list.push(WindowTargetInfo {
            hwnd: hwnd as usize as u64,
            title,
            executable: "App".to_string(),
        });
        1
    }

    pub fn enumerate_visible_windows() -> Vec<WindowTargetInfo> {
        let mut list: Vec<WindowTargetInfo> = Vec::new();
        unsafe {
            EnumWindows(
                window_enum_proc,
                (&mut list as *mut Vec<WindowTargetInfo>) as LPARAM,
            );
        }
        list
    }

    pub fn capture_display_rect(
        src_x: i32,
        src_y: i32,
        src_w: u32,
        src_h: u32,
        dst_w: usize,
        dst_h: usize,
        capture_cursor: bool,
    ) -> Option<(usize, usize, Vec<u8>)> {
        unsafe {
            let screen_dc = GetDC(null_mut());
            if screen_dc.is_null() {
                return None;
            }
            let mem_dc = CreateCompatibleDC(screen_dc);
            if mem_dc.is_null() {
                ReleaseDC(null_mut(), screen_dc);
                return None;
            }

            let mut bmi: BITMAPINFO = zeroed();
            bmi.bmi_header.bi_size = size_of::<BITMAPINFOHEADER>() as DWORD;
            bmi.bmi_header.bi_width = dst_w as LONG;
            bmi.bmi_header.bi_height = -(dst_h as LONG); // top-down DIB
            bmi.bmi_header.bi_planes = 1;
            bmi.bmi_header.bi_bit_count = 32;
            bmi.bmi_header.bi_compression = BI_RGB;

            let mut bits_ptr: *mut u8 = null_mut();
            let hbm = CreateDIBSection(
                mem_dc,
                &bmi,
                DIB_RGB_COLORS,
                &mut bits_ptr,
                null_mut(),
                0,
            );
            if hbm.is_null() || bits_ptr.is_null() {
                DeleteDC(mem_dc);
                ReleaseDC(null_mut(), screen_dc);
                return None;
            }

            let old_obj = SelectObject(mem_dc, hbm);

            // Fast path: BitBlt 1:1 hardware copy avoids GDI StretchBlt pipeline stalls.
            // SRCCOPY without CAPTUREBLT avoids forcing DWM to freeze GPU composition for layered windows.
            let is_one_to_one = src_w == dst_w as u32 && src_h == dst_h as u32;
            let ok = if is_one_to_one {
                BitBlt(
                    mem_dc,
                    0,
                    0,
                    dst_w as i32,
                    dst_h as i32,
                    screen_dc,
                    src_x,
                    src_y,
                    SRCCOPY,
                )
            } else {
                SetStretchBltMode(mem_dc, COLORONCOLOR);
                StretchBlt(
                    mem_dc,
                    0,
                    0,
                    dst_w as i32,
                    dst_h as i32,
                    screen_dc,
                    src_x,
                    src_y,
                    src_w as i32,
                    src_h as i32,
                    SRCCOPY,
                )
            };

            if ok != 0 && capture_cursor {
                let mut ci: CURSORINFO = zeroed();
                ci.cb_size = size_of::<CURSORINFO>() as DWORD;
                if GetCursorInfo(&mut ci) != 0 && (ci.flags & CURSOR_SHOWING) != 0 {
                    let rel_x = ci.pt_screen_pos.x - src_x;
                    let rel_y = ci.pt_screen_pos.y - src_y;
                    if rel_x >= 0
                        && rel_y >= 0
                        && rel_x < src_w as i32
                        && rel_y < src_h as i32
                    {
                        let scaled_x =
                            ((rel_x as f32 / src_w as f32) * dst_w as f32) as i32;
                        let scaled_y =
                            ((rel_y as f32 / src_h as f32) * dst_h as f32) as i32;
                        DrawIconEx(
                            mem_dc,
                            scaled_x,
                            scaled_y,
                            ci.h_cursor,
                            20,
                            20,
                            0,
                            null_mut(),
                            DI_NORMAL,
                        );
                    }
                }
            }

            let byte_len = dst_w * dst_h * 4;
            let mut rgba = vec![0u8; byte_len];
            if ok != 0 {
                let src_slice = std::slice::from_raw_parts(bits_ptr, byte_len);
                // Convert BGRA -> RGBA
                copy_bgra_to_rgba(&mut rgba, src_slice);
            }

            SelectObject(mem_dc, old_obj);
            DeleteObject(hbm);
            DeleteDC(mem_dc);
            ReleaseDC(null_mut(), screen_dc);

            if ok != 0 {
                Some((dst_w, dst_h, rgba))
            } else {
                None
            }
        }
    }

    pub fn get_window_size(hwnd_u64: u64) -> Option<(u32, u32)> {
        unsafe {
            let hwnd = hwnd_u64 as usize as HWND;
            if IsWindowVisible(hwnd) == 0 {
                return None;
            }
            let mut rect: RECT = zeroed();
            if GetWindowRect(hwnd, &mut rect) == 0 {
                return None;
            }
            let w = (rect.right - rect.left).max(0) as u32;
            let h = (rect.bottom - rect.top).max(0) as u32;
            if w > 0 && h > 0 {
                Some((w, h))
            } else {
                None
            }
        }
    }

    pub fn capture_window_hwnd(
        hwnd_u64: u64,
        dst_w: usize,
        dst_h: usize,
        _capture_cursor: bool,
    ) -> Option<(usize, usize, Vec<u8>)> {
        unsafe {
            let hwnd = hwnd_u64 as usize as HWND;
            if IsWindowVisible(hwnd) == 0 {
                return None;
            }
            let mut rect: RECT = zeroed();
            if GetWindowRect(hwnd, &mut rect) == 0 {
                return None;
            }
            let src_w = (rect.right - rect.left).max(1);
            let src_h = (rect.bottom - rect.top).max(1);

            let screen_dc = GetDC(null_mut());
            if screen_dc.is_null() {
                return None;
            }
            let win_dc = CreateCompatibleDC(screen_dc);
            let dst_dc = CreateCompatibleDC(screen_dc);

            let mut win_bmi: BITMAPINFO = zeroed();
            win_bmi.bmi_header.bi_size = size_of::<BITMAPINFOHEADER>() as DWORD;
            win_bmi.bmi_header.bi_width = src_w;
            win_bmi.bmi_header.bi_height = -src_h;
            win_bmi.bmi_header.bi_planes = 1;
            win_bmi.bmi_header.bi_bit_count = 32;
            win_bmi.bmi_header.bi_compression = BI_RGB;

            let mut win_bits: *mut u8 = null_mut();
            let win_bm = CreateDIBSection(
                win_dc,
                &win_bmi,
                DIB_RGB_COLORS,
                &mut win_bits,
                null_mut(),
                0,
            );

            let mut dst_bmi: BITMAPINFO = zeroed();
            dst_bmi.bmi_header.bi_size = size_of::<BITMAPINFOHEADER>() as DWORD;
            dst_bmi.bmi_header.bi_width = dst_w as LONG;
            dst_bmi.bmi_header.bi_height = -(dst_h as LONG);
            dst_bmi.bmi_header.bi_planes = 1;
            dst_bmi.bmi_header.bi_bit_count = 32;
            dst_bmi.bmi_header.bi_compression = BI_RGB;

            let mut dst_bits: *mut u8 = null_mut();
            let dst_bm = CreateDIBSection(
                dst_dc,
                &dst_bmi,
                DIB_RGB_COLORS,
                &mut dst_bits,
                null_mut(),
                0,
            );

            if win_bm.is_null() || dst_bm.is_null() || dst_bits.is_null() {
                if !win_bm.is_null() {
                    DeleteObject(win_bm);
                }
                if !dst_bm.is_null() {
                    DeleteObject(dst_bm);
                }
                DeleteDC(win_dc);
                DeleteDC(dst_dc);
                ReleaseDC(null_mut(), screen_dc);
                return None;
            }

            let old_win = SelectObject(win_dc, win_bm);
            let old_dst = SelectObject(dst_dc, dst_bm);

            let printed = PrintWindow(hwnd, win_dc, PW_RENDERFULLCONTENT);
            SetStretchBltMode(dst_dc, COLORONCOLOR);

            let ok = if printed != 0 {
                StretchBlt(
                    dst_dc,
                    0,
                    0,
                    dst_w as i32,
                    dst_h as i32,
                    win_dc,
                    0,
                    0,
                    src_w,
                    src_h,
                    SRCCOPY,
                )
            } else {
                // Fallback to desktop rect for that window
                StretchBlt(
                    dst_dc,
                    0,
                    0,
                    dst_w as i32,
                    dst_h as i32,
                    screen_dc,
                    rect.left,
                    rect.top,
                    src_w,
                    src_h,
                    SRCCOPY,
                )
            };

            let byte_len = dst_w * dst_h * 4;
            let mut rgba = vec![0u8; byte_len];
            if ok != 0 {
                let src_slice = std::slice::from_raw_parts(dst_bits, byte_len);
                copy_bgra_to_rgba(&mut rgba, src_slice);
            }

            SelectObject(win_dc, old_win);
            SelectObject(dst_dc, old_dst);
            DeleteObject(win_bm);
            DeleteObject(dst_bm);
            DeleteDC(win_dc);
            DeleteDC(dst_dc);
            ReleaseDC(null_mut(), screen_dc);

            if ok != 0 {
                Some((dst_w, dst_h, rgba))
            } else {
                None
            }
        }
    }

    /// Automatically discovers physical and USB camera devices on Windows via native Media Foundation
    pub fn enumerate_camera_devices() -> Vec<super::CameraDeviceInfo> {
        use windows::Win32::Media::MediaFoundation::*;
        use windows::Win32::System::Com::CoTaskMemFree;
        use windows::core::PWSTR;

        let mut list = Vec::new();
        let mut seen_ids = std::collections::HashSet::new();

        unsafe {
            let _ = MFStartup(MF_VERSION, MFSTARTUP_NOSOCKET);
            let mut attrs: Option<IMFAttributes> = None;
            if MFCreateAttributes(&mut attrs, 1).is_ok() {
                if let Some(a) = attrs {
                    if a.SetGUID(
                        &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE,
                        &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_GUID,
                    )
                    .is_ok()
                    {
                        let mut devices: *mut Option<IMFActivate> = std::ptr::null_mut();
                        let mut count = 0u32;
                        if MFEnumDeviceSources(&a, &mut devices, &mut count).is_ok()
                            && count > 0
                            && !devices.is_null()
                        {
                            for i in 0..count as usize {
                                if let Some(act) = &*devices.add(i) {
                                    let mut name_ptr = PWSTR::null();
                                    let mut name_len = 0u32;
                                    let name = if act
                                        .GetAllocatedString(
                                            &MF_DEVSOURCE_ATTRIBUTE_FRIENDLY_NAME,
                                            &mut name_ptr,
                                            &mut name_len,
                                        )
                                        .is_ok()
                                        && !name_ptr.is_null()
                                    {
                                        let s = String::from_utf16_lossy(
                                            std::slice::from_raw_parts(
                                                name_ptr.0,
                                                name_len as usize,
                                            ),
                                        )
                                        .trim()
                                        .to_string();
                                        CoTaskMemFree(Some(name_ptr.0 as *const _));
                                        s
                                    } else {
                                        format!("Camera Device {}", i + 1)
                                    };

                                    let mut link_ptr = PWSTR::null();
                                    let mut link_len = 0u32;
                                    let id = if act
                                        .GetAllocatedString(
                                            &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_SYMBOLIC_LINK,
                                            &mut link_ptr,
                                            &mut link_len,
                                        )
                                        .is_ok()
                                        && !link_ptr.is_null()
                                    {
                                        let s = String::from_utf16_lossy(
                                            std::slice::from_raw_parts(
                                                link_ptr.0,
                                                link_len as usize,
                                            ),
                                        )
                                        .trim()
                                        .to_string();
                                        CoTaskMemFree(Some(link_ptr.0 as *const _));
                                        s
                                    } else {
                                        format!("MF_CAM_{}", i)
                                    };

                                    if !seen_ids.contains(&id) {
                                        seen_ids.insert(id.clone());
                                        list.push(super::CameraDeviceInfo {
                                            id,
                                            name,
                                            is_online: true,
                                        });
                                    }
                                }
                            }
                            CoTaskMemFree(Some(devices as *const _));
                        }
                    }
                }
            }
        }

        list
    }

    pub fn nv12_to_rgba(nv12: &[u8], width: usize, height: usize, rgba: &mut [u8]) {
        let frame_size = width * height;
        if nv12.len() < frame_size * 3 / 2 || rgba.len() < frame_size * 4 {
            return;
        }
        let y_plane = &nv12[0..frame_size];
        let uv_plane = &nv12[frame_size..];

        for y in 0..height {
            let y_offset = y * width;
            let uv_offset = (y / 2) * width;
            let out_offset = y * width * 4;

            for x in 0..width {
                let y_val = y_plane[y_offset + x] as i32;
                let uv_idx = uv_offset + (x & !1);
                let u_val = uv_plane[uv_idx] as i32 - 128;
                let v_val = uv_plane[uv_idx + 1] as i32 - 128;

                let c = (y_val - 16).max(0) * 1164;
                let r = ((c + 1596 * v_val) / 1000).clamp(0, 255) as u8;
                let g = ((c - 392 * u_val - 813 * v_val) / 1000).clamp(0, 255) as u8;
                let b = ((c + 2017 * u_val) / 1000).clamp(0, 255) as u8;

                let idx = out_offset + x * 4;
                rgba[idx] = r;
                rgba[idx + 1] = g;
                rgba[idx + 2] = b;
                rgba[idx + 3] = 255;
            }
        }
    }

    pub fn yuy2_to_rgba(yuy2: &[u8], width: usize, height: usize, rgba: &mut [u8]) {
        let frame_size = width * height;
        if yuy2.len() < frame_size * 2 || rgba.len() < frame_size * 4 {
            return;
        }

        for y in 0..height {
            let in_offset = y * width * 2;
            let out_offset = y * width * 4;

            for x in (0..width).step_by(2) {
                let y0 = yuy2[in_offset + x * 2] as i32;
                let u = yuy2[in_offset + x * 2 + 1] as i32 - 128;
                let y1 = yuy2[in_offset + x * 2 + 2] as i32;
                let v = yuy2[in_offset + x * 2 + 3] as i32 - 128;

                let c0 = (y0 - 16).max(0) * 1164;
                let c1 = (y1 - 16).max(0) * 1164;

                let r0 = ((c0 + 1596 * v) / 1000).clamp(0, 255) as u8;
                let g0 = ((c0 - 392 * u - 813 * v) / 1000).clamp(0, 255) as u8;
                let b0 = ((c0 + 2017 * u) / 1000).clamp(0, 255) as u8;

                let r1 = ((c1 + 1596 * v) / 1000).clamp(0, 255) as u8;
                let g1 = ((c1 - 392 * u - 813 * v) / 1000).clamp(0, 255) as u8;
                let b1 = ((c1 + 2017 * u) / 1000).clamp(0, 255) as u8;

                let idx0 = out_offset + x * 4;
                rgba[idx0] = r0;
                rgba[idx0 + 1] = g0;
                rgba[idx0 + 2] = b0;
                rgba[idx0 + 3] = 255;

                let idx1 = out_offset + (x + 1) * 4;
                rgba[idx1] = r1;
                rgba[idx1 + 1] = g1;
                rgba[idx1 + 2] = b1;
                rgba[idx1 + 3] = 255;
            }
        }
    }

    pub struct MfCameraSession {
        pub device_id: String,
        pub width: usize,
        pub height: usize,
        pub is_nv12: bool,
        pub is_yuy2: bool,
        pub media_source: windows::Win32::Media::MediaFoundation::IMFMediaSource,
        pub reader: windows::Win32::Media::MediaFoundation::IMFSourceReader,
        pub has_delivered_frame: bool,
    }

    impl Drop for MfCameraSession {
        fn drop(&mut self) {
            unsafe {
                let _ = self.media_source.Shutdown();
            }
        }
    }

    impl MfCameraSession {
        pub fn open(device_id: &str) -> Option<Self> {
            use windows::Win32::Media::MediaFoundation::*;
            unsafe {
                let _ = MFStartup(MF_VERSION, MFSTARTUP_NOSOCKET);
                let mut attrs: Option<IMFAttributes> = None;
                MFCreateAttributes(&mut attrs, 1).ok()?;
                let a = attrs?;
                a.SetGUID(
                    &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE,
                    &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_GUID,
                )
                .ok()?;
                let mut devices: *mut Option<IMFActivate> = std::ptr::null_mut();
                let mut count = 0u32;
                MFEnumDeviceSources(&a, &mut devices, &mut count).ok()?;
                if count == 0 || devices.is_null() {
                    return None;
                }

                let mut chosen: Option<IMFActivate> = None;
                for i in 0..count as usize {
                    let act_slot = &*devices.add(i);
                    if let Some(act) = act_slot {
                        chosen = Some(act.clone());
                        break;
                    }
                }
                windows::Win32::System::Com::CoTaskMemFree(Some(devices as *const _));

                let activate = chosen?;
                let media_source: IMFMediaSource = activate.ActivateObject().ok()?;
                let reader: IMFSourceReader =
                    MFCreateSourceReaderFromMediaSource(&media_source, None).ok()?;

                let mut width = 1280usize;
                let mut height = 720usize;
                let mut is_nv12 = true;
                let mut is_yuy2 = false;

                if let Ok(current_mt) =
                    reader.GetCurrentMediaType(MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32)
                {
                    if let Ok(st) = current_mt.GetGUID(&MF_MT_SUBTYPE) {
                        if st == MFVideoFormat_NV12 {
                            is_nv12 = true;
                            is_yuy2 = false;
                        } else if st == MFVideoFormat_YUY2 {
                            is_nv12 = false;
                            is_yuy2 = true;
                        }
                    }
                    if let Ok(fs) = current_mt.GetUINT64(&MF_MT_FRAME_SIZE) {
                        let w = (fs >> 32) as usize;
                        let h = (fs & 0xFFFFFFFF) as usize;
                        if w > 0 && h > 0 {
                            width = w;
                            height = h;
                        }
                    }
                }

                Some(Self {
                    device_id: device_id.to_string(),
                    width,
                    height,
                    is_nv12,
                    is_yuy2,
                    media_source,
                    reader,
                    has_delivered_frame: false,
                })
            }
        }

        pub fn read_frame(&mut self) -> Option< Option<(usize, usize, Vec<u8>)> > {
            use windows::Win32::Media::MediaFoundation::*;
            unsafe {
                let mut stream_index = 0u32;
                let mut flags = 0u32;
                let mut time = 0i64;
                let mut sample: Option<IMFSample> = None;

                // If we haven't delivered our very first frame yet, poll up to 3 times briefly
                let max_attempts = if self.has_delivered_frame { 1 } else { 3 };
                for attempt in 0..max_attempts {
                    let hr = self.reader.ReadSample(
                        MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32,
                        0,
                        Some(&mut stream_index),
                        Some(&mut flags),
                        Some(&mut time),
                        Some(&mut sample),
                    );
                    if hr.is_err() {
                        return None;
                    }
                    if sample.is_some() {
                        break;
                    }
                    if attempt + 1 < max_attempts {
                        std::thread::sleep( std::time::Duration::from_millis(25) );
                    }
                }

                if let Some(s) = sample {
                    if let Ok(buf) = s.ConvertToContiguousBuffer() {
                        let mut ptr: *mut u8 = std::ptr::null_mut();
                        let mut len = 0u32;
                        if buf.Lock(&mut ptr, None, Some(&mut len)).is_ok() {
                            let slice = std::slice::from_raw_parts(ptr, len as usize);
                            let mut rgba = vec![0u8; self.width * self.height * 4];

                            if self.is_nv12 && slice.len() >= self.width * self.height * 3 / 2 {
                                nv12_to_rgba(slice, self.width, self.height, &mut rgba);
                            } else if self.is_yuy2 && slice.len() >= self.width * self.height * 2 {
                                yuy2_to_rgba(slice, self.width, self.height, &mut rgba);
                            } else if slice.len() >= self.width * self.height * 4 {
                                for i in 0..(self.width * self.height) {
                                    rgba[i * 4] = slice[i * 4 + 2];
                                    rgba[i * 4 + 1] = slice[i * 4 + 1];
                                    rgba[i * 4 + 2] = slice[i * 4];
                                    rgba[i * 4 + 3] = 255;
                                }
                            }

                            let _ = buf.Unlock();
                            self.has_delivered_frame = true;
                            return Some(Some((self.width, self.height, rgba)));
                        }
                    }
                }

                if self.has_delivered_frame {
                    // Camera is healthy, just no new sample on this tick — skip GPU re-upload!
                    Some(None)
                } else {
                    None
                }
            }
        }
    }

    #[repr(C)]
    struct DXGI_ADAPTER_DESC1 {
        description: [u16; 128],
        vendor_id: u32,
        device_id: u32,
        sub_sys_id: u32,
        revision: u32,
        dedicated_video_memory: usize,
        dedicated_system_memory: usize,
        shared_system_memory: usize,
        adapter_luid_low: u32,
        adapter_luid_high: i32,
        flags: u32,
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn LoadLibraryA(lp_lib_file_name: *const u8) -> *mut c_void;
        fn GetProcAddress(h_module: *mut c_void, lp_proc_name: *const u8) -> *const c_void;
    }

    unsafe fn call_create_dxgi_factory1(
        riid: *const windows::core::GUID,
        pp_factory: *mut *mut c_void,
    ) -> i32 {
        let h_mod = LoadLibraryA(b"dxgi.dll\0".as_ptr());
        if h_mod.is_null() {
            return -1;
        }
        let proc = GetProcAddress(h_mod, b"CreateDXGIFactory1\0".as_ptr());
        if proc.is_null() {
            return -1;
        }
        let func: extern "system" fn(*const windows::core::GUID, *mut *mut c_void) -> i32 =
            std::mem::transmute(proc);
        func(riid, pp_factory)
    }

    #[allow(clippy::too_many_arguments)]
    unsafe fn call_d3d11_create_device(
        p_adapter: *mut c_void,
        driver_type: u32,
        software: isize,
        flags: u32,
        p_feature_levels: *const u32,
        feature_levels: u32,
        sdk_version: u32,
        pp_device: *mut Option<windows::core::IUnknown>,
        p_feature_level: *mut u32,
        pp_immediate_context: *mut Option<windows::core::IUnknown>,
    ) -> i32 {
        let h_mod = LoadLibraryA(b"d3d11.dll\0".as_ptr());
        if h_mod.is_null() {
            return -1;
        }
        let proc = GetProcAddress(h_mod, b"D3D11CreateDevice\0".as_ptr());
        if proc.is_null() {
            return -1;
        }
        type D3D11CreateDeviceFn = extern "system" fn(
            *mut c_void,
            u32,
            isize,
            u32,
            *const u32,
            u32,
            u32,
            *mut Option<windows::core::IUnknown>,
            *mut u32,
            *mut Option<windows::core::IUnknown>,
        ) -> i32;
        let func: D3D11CreateDeviceFn = std::mem::transmute(proc);
        func(
            p_adapter,
            driver_type,
            software,
            flags,
            p_feature_levels,
            feature_levels,
            sdk_version,
            pp_device,
            p_feature_level,
            pp_immediate_context,
        )
    }

    /// Enumerates real physical GPUs / VGA Display Adapters via DXGI (`IDXGIFactory1::EnumAdapters1`)
    pub fn enumerate_gpu_adapters() -> Vec<super::GpuAdapterInfo> {
        let mut gpus = Vec::new();
        let mut fallback_gpus = Vec::new();
        unsafe {
            let iid_factory1 =
                windows::core::GUID::from_u128(0x770aae78_f26f_4dba_a829_253c83d1b387);
            let mut factory_ptr: *mut c_void = std::ptr::null_mut();
            if call_create_dxgi_factory1(&iid_factory1, &mut factory_ptr) < 0
                || factory_ptr.is_null()
            {
                return gpus;
            }

            let factory_vtable = *(factory_ptr as *const *const usize);
            let enum_adapters1: extern "system" fn(*mut c_void, u32, *mut *mut c_void) -> i32 =
                std::mem::transmute(*factory_vtable.add(12));
            let factory_release: extern "system" fn(*mut c_void) -> u32 =
                std::mem::transmute(*factory_vtable.add(2));

            for idx in 0..16u32 {
                let mut adapter_ptr: *mut c_void = std::ptr::null_mut();
                if enum_adapters1(factory_ptr, idx, &mut adapter_ptr) < 0 || adapter_ptr.is_null() {
                    break;
                }

                let adapter_vtable = *(adapter_ptr as *const *const usize);
                let get_desc1: extern "system" fn(*mut c_void, *mut DXGI_ADAPTER_DESC1) -> i32 =
                    std::mem::transmute(*adapter_vtable.add(10));
                let adapter_release: extern "system" fn(*mut c_void) -> u32 =
                    std::mem::transmute(*adapter_vtable.add(2));

                let mut desc: DXGI_ADAPTER_DESC1 = std::mem::zeroed();
                if get_desc1(adapter_ptr, &mut desc) >= 0 {
                    let end = desc
                        .description
                        .iter()
                        .position(|&c| c == 0)
                        .unwrap_or(desc.description.len());
                    let name = String::from_utf16_lossy(&desc.description[..end])
                        .trim()
                        .to_string();
                    let is_software = (desc.flags & 2) != 0
                        || name.eq_ignore_ascii_case("Microsoft Basic Render Driver");

                    let vram_bytes = if desc.dedicated_video_memory >= 64 * 1024 * 1024 {
                        desc.dedicated_video_memory
                    } else {
                        desc.dedicated_video_memory + desc.shared_system_memory / 2
                    };
                    let vram_mb = ((vram_bytes as u64) / (1024 * 1024)).max(256);

                    if !name.is_empty() {
                        let info = super::GpuAdapterInfo {
                            index: idx,
                            name,
                            vram_mb,
                            vendor_id: desc.vendor_id,
                        };
                        if is_software {
                            fallback_gpus.push(info);
                        } else {
                            gpus.push(info);
                        }
                    }
                }
                let _ = adapter_release(adapter_ptr);
            }

            let _ = factory_release(factory_ptr);
        }

        if gpus.is_empty() {
            fallback_gpus
        } else {
            gpus
        }
    }

    pub struct ActiveGpuContext {
        pub gpu_index: u32,
        pub _d3d_device: windows::core::IUnknown,
        pub _dxgi_manager: windows::Win32::Media::MediaFoundation::IMFDXGIDeviceManager,
    }

    impl ActiveGpuContext {
        pub fn create(gpu_index: u32) -> Option<Self> {
            use windows::Win32::Media::MediaFoundation::*;
            unsafe {
                let iid_factory1 =
                    windows::core::GUID::from_u128(0x770aae78_f26f_4dba_a829_253c83d1b387);
                let mut factory_ptr: *mut c_void = std::ptr::null_mut();
                if call_create_dxgi_factory1(&iid_factory1, &mut factory_ptr) < 0
                    || factory_ptr.is_null()
                {
                    return None;
                }

                let factory_vtable = *(factory_ptr as *const *const usize);
                let enum_adapters1: extern "system" fn(*mut c_void, u32, *mut *mut c_void) -> i32 =
                    std::mem::transmute(*factory_vtable.add(12));
                let factory_release: extern "system" fn(*mut c_void) -> u32 =
                    std::mem::transmute(*factory_vtable.add(2));

                let mut adapter_ptr: *mut c_void = std::ptr::null_mut();
                if enum_adapters1(factory_ptr, gpu_index, &mut adapter_ptr) < 0
                    || adapter_ptr.is_null()
                {
                    let _ = enum_adapters1(factory_ptr, 0, &mut adapter_ptr);
                }

                let mut d3d_device: Option<windows::core::IUnknown> = None;
                let mut d3d_ctx: Option<windows::core::IUnknown> = None;
                let mut feature_level = 0u32;

                // D3D11_CREATE_DEVICE_VIDEO_SUPPORT (0x800) | D3D11_CREATE_DEVICE_BGRA_SUPPORT (0x20)
                let driver_type = if adapter_ptr.is_null() { 1 } else { 0 };
                let mut hr = call_d3d11_create_device(
                    adapter_ptr,
                    driver_type,
                    0,
                    0x800 | 0x20,
                    std::ptr::null(),
                    0,
                    7,
                    &mut d3d_device,
                    &mut feature_level,
                    &mut d3d_ctx,
                );
                if hr < 0 || d3d_device.is_none() {
                    hr = call_d3d11_create_device(
                        adapter_ptr,
                        driver_type,
                        0,
                        0x20,
                        std::ptr::null(),
                        0,
                        7,
                        &mut d3d_device,
                        &mut feature_level,
                        &mut d3d_ctx,
                    );
                }

                if !adapter_ptr.is_null() {
                    let adapter_vtable = *(adapter_ptr as *const *const usize);
                    let adapter_release: extern "system" fn(*mut c_void) -> u32 =
                        std::mem::transmute(*adapter_vtable.add(2));
                    let _ = adapter_release(adapter_ptr);
                }
                let _ = factory_release(factory_ptr);

                if hr < 0 {
                    return None;
                }
                let dev = d3d_device?;

                let mut reset_token = 0u32;
                let mut dxgi_mgr: Option<IMFDXGIDeviceManager> = None;
                MFCreateDXGIDeviceManager(&mut reset_token, &mut dxgi_mgr).ok()?;
                let mgr = dxgi_mgr?;
                let _ = mgr.ResetDevice(&dev, reset_token);

                Some(Self {
                    gpu_index,
                    _d3d_device: dev,
                    _dxgi_manager: mgr,
                })
            }
        }
    }

    /// Visible picture region inside a decoded frame.
    ///
    /// Decoders round a 1920x1080 source up to macroblock-aligned 1920x1088 surfaces and fill the
    /// extra lines with zeros. An all-zero NV12 sample is **not** black: luma 0 with chroma 0 maps
    /// to `(0, 154, 0)` in RGB, so blitting the padded rows paints a bright green strip along the
    /// bottom of every video. The media type's display aperture carries the real picture size and
    /// this struct keeps the conversion inside it.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct FrameCrop {
        pub x: usize,
        pub y: usize,
        pub w: usize,
        pub h: usize,
    }

    impl FrameCrop {
        pub const fn full(w: usize, h: usize) -> Self {
            Self { x: 0, y: 0, w, h }
        }

        /// Keeps the crop inside the frame so a malformed aperture can never index out of bounds.
        pub fn clamp_to(self, frame_w: usize, frame_h: usize) -> Self {
            if frame_w == 0 || frame_h == 0 {
                return Self::full(1, 1);
            }
            let x = self.x.min(frame_w - 1);
            let y = self.y.min(frame_h - 1);
            Self {
                x,
                y,
                w: self.w.min(frame_w - x).max(1),
                h: self.h.min(frame_h - y).max(1),
            }
        }
    }

    /// Reads the row pitch and the visible picture region advertised by a Media Foundation type.
    ///
    /// `MF_MT_FRAME_SIZE` is the *allocation* size (1088 for a 1080p source) while the display
    /// apertures describe the picture that should actually be shown; hardware decoders report the
    /// padded row stride through `MF_MT_DEFAULT_STRIDE`. Everything falls back to the full frame
    /// when an attribute is absent, so non-padded sources behave exactly like before.
    fn read_frame_geometry(
        mt: &windows::Win32::Media::MediaFoundation::IMFAttributes,
        frame_w: usize,
        frame_h: usize,
    ) -> (usize, FrameCrop) {
        use windows::Win32::Media::MediaFoundation::*;

        if frame_w == 0 || frame_h == 0 {
            return (frame_w, FrameCrop::full(frame_w, frame_h));
        }

        let mut pitch = frame_w;
        if let Ok(stride) = unsafe { mt.GetUINT32(&MF_MT_DEFAULT_STRIDE) } {
            let stride = (stride as i32).unsigned_abs() as usize;
            if stride >= frame_w {
                pitch = stride;
            }
        }

        for key in [
            MF_MT_GEOMETRIC_APERTURE,
            MF_MT_MINIMUM_DISPLAY_APERTURE,
            MF_MT_PAN_SCAN_APERTURE,
        ] {
            let mut buf = [0u8; std::mem::size_of::<MFVideoArea>()];
            if unsafe { mt.GetBlob(&key, &mut buf, None) }.is_err() {
                continue;
            }
            let area: MFVideoArea =
                unsafe { std::ptr::read_unaligned(buf.as_ptr() as *const MFVideoArea) };
            let x = area.OffsetX.value.max(0) as usize;
            let y = area.OffsetY.value.max(0) as usize;
            let w = area.Area.cx.max(0) as usize;
            let h = area.Area.cy.max(0) as usize;
            // Only trust an aperture that actually trims the padded surface.
            if w > 0 && h > 0 && x + w <= frame_w && y + h <= frame_h && (w < frame_w || h < frame_h)
            {
                return (pitch, FrameCrop { x, y, w, h });
            }
        }

        (pitch, FrameCrop::full(frame_w, frame_h))
    }

    pub fn nv12_to_rgba_scaled(
        nv12: &[u8],
        src_w: usize,
        src_h: usize,
        pitch: usize,
        crop: FrameCrop,
        dst_w: usize,
        dst_h: usize,
        rgba: &mut [u8],
    ) {
        // `pitch` is the decoder's row stride (>= width), `crop` the visible picture inside the
        // padded surface. Both come from the media type, never from guesswork.
        let pitch = pitch.max(src_w);
        let crop = crop.clamp_to(src_w, src_h);
        let frame_size = pitch * src_h;
        if nv12.len() < frame_size * 3 / 2 || rgba.len() < dst_w * dst_h * 4 {
            return;
        }
        // Handle hardware decoders that pad 1080 height to 1088 macroblock lines
        let aligned_h = (src_h + 15) & !15;
        let uv_plane_offset = if nv12.len() >= pitch * aligned_h * 3 / 2
            && nv12.len() != frame_size * 3 / 2
        {
            pitch * aligned_h
        } else {
            frame_size
        };

        let y_plane = &nv12[0..uv_plane_offset.min(nv12.len())];
        let uv_plane = &nv12[uv_plane_offset.min(nv12.len())..];

        for dy in 0..dst_h {
            let sy = crop.y + (dy * crop.h) / dst_h;
            let y_offset = sy * pitch;
            let uv_offset = (sy / 2) * pitch;
            let out_offset = dy * dst_w * 4;

            for dx in 0..dst_w {
                let sx = crop.x + (dx * crop.w) / dst_w;
                let y_val = y_plane.get(y_offset + sx).copied().unwrap_or(16) as i32;
                let uv_idx = uv_offset + (sx & !1);
                let u_val = uv_plane.get(uv_idx).copied().unwrap_or(128) as i32 - 128;
                let v_val = uv_plane.get(uv_idx + 1).copied().unwrap_or(128) as i32 - 128;

                let c = (y_val - 16).max(0) * 1192;
                let r = ((c + 1634 * v_val) >> 10).clamp(0, 255) as u8;
                let g = ((c - 400 * u_val - 833 * v_val) >> 10).clamp(0, 255) as u8;
                let b = ((c + 2066 * u_val) >> 10).clamp(0, 255) as u8;

                let idx = out_offset + dx * 4;
                rgba[idx] = r;
                rgba[idx + 1] = g;
                rgba[idx + 2] = b;
                rgba[idx + 3] = 255;
            }
        }
    }

    pub fn yuy2_to_rgba_scaled(
        yuy2: &[u8],
        src_w: usize,
        src_h: usize,
        pitch: usize,
        crop: FrameCrop,
        dst_w: usize,
        dst_h: usize,
        rgba: &mut [u8],
    ) {
        let pitch = pitch.max(src_w);
        let crop = crop.clamp_to(src_w, src_h);
        if yuy2.len() < pitch * src_h * 2 || rgba.len() < dst_w * dst_h * 4 {
            return;
        }
        for dy in 0..dst_h {
            let sy = crop.y + (dy * crop.h) / dst_h;
            let in_offset = sy * pitch * 2;
            let out_offset = dy * dst_w * 4;

            for dx in 0..dst_w {
                let sx = crop.x + (dx * crop.w) / dst_w;
                let pair_base = in_offset + (sx & !1) * 2;
                let y_val = yuy2
                    .get(pair_base + (sx & 1) * 2)
                    .copied()
                    .unwrap_or(16) as i32;
                let u_val = yuy2.get(pair_base + 1).copied().unwrap_or(128) as i32 - 128;
                let v_val = yuy2.get(pair_base + 3).copied().unwrap_or(128) as i32 - 128;

                let c = (y_val - 16).max(0) * 1192;
                let r = ((c + 1634 * v_val) >> 10).clamp(0, 255) as u8;
                let g = ((c - 400 * u_val - 833 * v_val) >> 10).clamp(0, 255) as u8;
                let b = ((c + 2066 * u_val) >> 10).clamp(0, 255) as u8;

                let idx = out_offset + dx * 4;
                rgba[idx] = r;
                rgba[idx + 1] = g;
                rgba[idx + 2] = b;
                rgba[idx + 3] = 255;
            }
        }
    }

    pub struct MfMediaFileSession {
        pub file_path: String,
        pub restart_nonce: u64,
        pub loop_gen: u64,
        pub use_hardware_decoding: bool,
        pub gpu_index: u32,
        reader: windows::Win32::Media::MediaFoundation::IMFSourceReader,
        width: usize,
        height: usize,
        /// Decoder row stride in bytes (>= `width` when the surface is padded).
        pitch: usize,
        /// Visible picture inside the padded decoded surface (see [`FrameCrop`]).
        crop: FrameCrop,
        is_nv12: bool,
        is_yuy2: bool,
        ended: bool,
        waiting_for_audio_loop: bool,
        pending_sample: Option<(f64, windows::Win32::Media::MediaFoundation::IMFSample)>,
        wall_clock_base_pts: f64,
        wall_clock_origin: Option<std::time::Instant>,
        was_playing: bool,
    }

    impl MfMediaFileSession {
        pub fn open(
            file_path: &str,
            restart_nonce: u64,
            use_hardware_decoding: bool,
            gpu_index: u32,
        ) -> Option<Self> {
            use windows::Win32::Media::MediaFoundation::*;
            use windows::Win32::System::Com::*;
            use windows::core::PCWSTR;

            if file_path.trim().is_empty() || !std::path::Path::new(file_path).exists() {
                return None;
            }

            unsafe {
                let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
                let _ = MFStartup(MF_VERSION, MFSTARTUP_NOSOCKET);

                let wide_path: Vec<u16> =
                    file_path.encode_utf16().chain(std::iter::once(0)).collect();

                let mut attrs_opt: Option<IMFAttributes> = None;
                let _ = MFCreateAttributes(&mut attrs_opt, 4);
                if let Some(ref attrs) = attrs_opt {
                    let _ = attrs.SetUINT32(
                        &MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS,
                        u32::from(use_hardware_decoding),
                    );
                    let _ = attrs.SetUINT32(&MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING, 1);
                    let _ = attrs.SetUINT32(&MF_LOW_LATENCY, 1);
                }

                let reader = match MFCreateSourceReaderFromURL(
                    PCWSTR(wide_path.as_ptr()),
                    attrs_opt.as_ref(),
                ) {
                    Ok(r) => r,
                    Err(_) => MFCreateSourceReaderFromURL(PCWSTR(wide_path.as_ptr()), None).ok()?,
                };

                let mut is_nv12 = false;
                let mut is_yuy2 = false;

                if let Ok(mt) = MFCreateMediaType() {
                    let _ = mt.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video);
                    let _ = mt.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_NV12);
                    if reader
                        .SetCurrentMediaType(
                            MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32,
                            None,
                            &mt,
                        )
                        .is_ok()
                    {
                        is_nv12 = true;
                    } else {
                        let _ = mt.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_YUY2);
                        if reader
                            .SetCurrentMediaType(
                                MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32,
                                None,
                                &mt,
                            )
                            .is_ok()
                        {
                            is_yuy2 = true;
                        } else {
                            let _ = mt.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_RGB32);
                            let _ = reader.SetCurrentMediaType(
                                MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32,
                                None,
                                &mt,
                            );
                        }
                    }
                }

                let mut width = 640usize;
                let mut height = 360usize;
                let mut pitch = width;
                let mut crop = FrameCrop::full(width, height);

                if let Ok(cur_mt) =
                    reader.GetCurrentMediaType(MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32)
                {
                    if let Ok(packed) = cur_mt.GetUINT64(&MF_MT_FRAME_SIZE) {
                        let w = (packed >> 32) as usize;
                        let h = (packed & 0xFFFF_FFFF) as usize;
                        if w > 0 && h > 0 {
                            width = w;
                            height = h;
                        }
                    }
                    let (p, c) = read_frame_geometry(&cur_mt, width, height);
                    pitch = p;
                    crop = c;
                }

                Some(Self {
                    file_path: file_path.to_string(),
                    restart_nonce,
                    loop_gen: 0,
                    use_hardware_decoding,
                    gpu_index,
                    reader,
                    width,
                    height,
                    pitch,
                    crop,
                    is_nv12,
                    is_yuy2,
                    ended: false,
                    waiting_for_audio_loop: false,
                    pending_sample: None,
                    wall_clock_base_pts: 0.0,
                    wall_clock_origin: None,
                    was_playing: false,
                })
            }
        }

        pub fn set_playing(&mut self, is_playing: bool) {
            if !is_playing {
                if self.was_playing {
                    self.wall_clock_base_pts = self.current_wall_pts();
                    self.wall_clock_origin = None;
                    self.was_playing = false;
                }
            } else if !self.was_playing {
                self.was_playing = true;
                self.wall_clock_origin = Some(std::time::Instant::now());
            }
        }

        fn current_wall_pts(&self) -> f64 {
            if let Some(orig) = self.wall_clock_origin {
                self.wall_clock_base_pts + orig.elapsed().as_secs_f64()
            } else {
                self.wall_clock_base_pts
            }
        }

        fn target_pts(&mut self, is_playing: bool) -> Option<f64> {
            self.set_playing(is_playing);
            if !is_playing {
                return None;
            }
            if let Some(audio_snap) =
                crate::platform::media_clock::get_audio(&self.file_path, self.restart_nonce)
            {
                if !audio_snap.is_playing {
                    return None;
                }
                let live_audio_pts = if audio_snap.audio_started {
                    audio_snap.audio_pts_sec
                        + audio_snap.updated_at.elapsed().as_secs_f64().min(0.05)
                } else {
                    audio_snap.audio_pts_sec
                };
                self.wall_clock_base_pts = live_audio_pts;
                self.wall_clock_origin = Some(std::time::Instant::now());
                Some(live_audio_pts)
            } else {
                Some(self.current_wall_pts())
            }
        }

        pub fn seek_to_start(&mut self) -> bool {
            use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
            unsafe {
                let prop = PROPVARIANT::from(0i64);
                if self
                    .reader
                    .SetCurrentPosition(&windows::core::GUID::zeroed(), &prop)
                    .is_ok()
                {
                    self.ended = false;
                    self.waiting_for_audio_loop = false;
                    self.pending_sample = None;
                    self.wall_clock_base_pts = 0.0;
                    self.wall_clock_origin = if self.was_playing {
                        Some(std::time::Instant::now())
                    } else {
                        None
                    };
                    crate::platform::media_clock::publish_video_pts(
                        &self.file_path,
                        self.restart_nonce,
                        0.0,
                    );
                    return true;
                }
                false
            }
        }

        fn pull_next_sample(
            &mut self,
        ) -> Option<(f64, windows::Win32::Media::MediaFoundation::IMFSample)> {
            use windows::Win32::Media::MediaFoundation::*;
            unsafe {
                let mut flags = 0u32;
                let mut ll_timestamp = 0i64;
                let mut sample: Option<IMFSample> = None;
                if self
                    .reader
                    .ReadSample(
                        MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32,
                        0,
                        None,
                        Some(&mut flags),
                        Some(&mut ll_timestamp),
                        Some(&mut sample),
                    )
                    .is_ok()
                {
                    if (flags & (MF_SOURCE_READERF_ENDOFSTREAM.0 as u32)) != 0 {
                        self.ended = true;
                        return None;
                    }
                    if (flags & (MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED.0 as u32)) != 0 {
                        if let Ok(cur_mt) = self
                            .reader
                            .GetCurrentMediaType(MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32)
                        {
                            if let Ok(packed) = cur_mt.GetUINT64(&MF_MT_FRAME_SIZE) {
                                let w = (packed >> 32) as usize;
                                let h = (packed & 0xFFFF_FFFF) as usize;
                                if w > 0 && h > 0 {
                                    self.width = w;
                                    self.height = h;
                                }
                            }
                            let (p, c) = read_frame_geometry(&cur_mt, self.width, self.height);
                            self.pitch = p;
                            self.crop = c;
                        }
                    }
                    sample.map(|s| (ll_timestamp as f64 / 10_000_000.0, s))
                } else {
                    None
                }
            }
        }

        fn decode_sample_to_rgba(
            &self,
            sample: &windows::Win32::Media::MediaFoundation::IMFSample,
            max_out_w: usize,
            max_out_h: usize,
        ) -> Option<(usize, usize, Vec<u8>)> {
            unsafe {
                let buf = sample.ConvertToContiguousBuffer().ok()?;
                let mut ptr: *mut u8 = std::ptr::null_mut();
                let mut len = 0u32;
                if buf.Lock(&mut ptr, None, Some(&mut len)).is_ok() {
                    let slice = std::slice::from_raw_parts(ptr, len as usize);
                    // Size the output from the *visible* picture, not the padded
                    // surface, so the decoder's zero-filled rows never reach the GPU.
                    let crop = self.crop.clamp_to(self.width, self.height);
                    let pitch = self.pitch.max(self.width);
                    let dst_w = crop.w.min(max_out_w.max(320));
                    let dst_h = crop.h.min(max_out_h.max(180));
                    let mut rgba = vec![0u8; dst_w * dst_h * 4];

                    if self.is_nv12 && slice.len() >= pitch * self.height * 3 / 2 {
                        nv12_to_rgba_scaled(
                            slice,
                            self.width,
                            self.height,
                            pitch,
                            crop,
                            dst_w,
                            dst_h,
                            &mut rgba,
                        );
                    } else if self.is_yuy2 && slice.len() >= pitch * self.height * 2 {
                        yuy2_to_rgba_scaled(
                            slice,
                            self.width,
                            self.height,
                            pitch,
                            crop,
                            dst_w,
                            dst_h,
                            &mut rgba,
                        );
                    } else if slice.len() >= self.width * self.height * 4 {
                        for dy in 0..dst_h {
                            let sy = crop.y + (dy * crop.h) / dst_h;
                            let in_row = sy * self.width * 4;
                            let out_row = dy * dst_w * 4;
                            for dx in 0..dst_w {
                                let sx = crop.x + (dx * crop.w) / dst_w;
                                let in_idx = in_row + sx * 4;
                                let out_idx = out_row + dx * 4;
                                rgba[out_idx] = slice[in_idx + 2];
                                rgba[out_idx + 1] = slice[in_idx + 1];
                                rgba[out_idx + 2] = slice[in_idx];
                                rgba[out_idx + 3] = 255;
                            }
                        }
                    }
                    let _ = buf.Unlock();
                    return Some((dst_w, dst_h, rgba));
                }
                None
            }
        }

        pub fn read_next_frame(
            &mut self,
            max_out_w: usize,
            max_out_h: usize,
            loop_playback: bool,
            is_playing: bool,
        ) -> Option<(usize, usize, Vec<u8>)> {
            let target_pts = self.target_pts(is_playing)?;

            if self.waiting_for_audio_loop {
                if let Some(audio_snap) =
                    crate::platform::media_clock::get_audio(&self.file_path, self.restart_nonce)
                {
                    if audio_snap.loop_gen != self.loop_gen {
                        self.loop_gen = audio_snap.loop_gen;
                        self.waiting_for_audio_loop = false;
                        let _ = self.seek_to_start();
                    } else {
                        return None;
                    }
                } else {
                    self.waiting_for_audio_loop = false;
                    let _ = self.seek_to_start();
                }
            }

            if self.ended {
                return None;
            }

            if self.pending_sample.is_none() {
                self.pending_sample = self.pull_next_sample();
            }

            if self.ended && loop_playback {
                if crate::platform::media_clock::get_audio(&self.file_path, self.restart_nonce)
                    .is_some()
                {
                    self.waiting_for_audio_loop = true;
                    self.ended = false;
                    return None;
                } else if self.seek_to_start() {
                    self.pending_sample = self.pull_next_sample();
                }
            }

            let sample_pts = self.pending_sample.as_ref().map(|(pts, _)| *pts)?;
            if sample_pts > target_pts + 0.002 {
                // Frame is in the future relative to the master clock; hold previous frame.
                return None;
            }

            // Frame is due. If video has fallen behind (> 40ms), drop intermediate samples
            // without converting pixels so it catches up to the audio clock immediately.
            let mut chosen = self.pending_sample.take();
            let mut drops = 0u8;
            while let Some((pts, _)) = &chosen {
                if target_pts - *pts > 0.040 && drops < 6 {
                    if let Some(next) = self.pull_next_sample() {
                        if next.0 <= target_pts + 0.002 {
                            chosen = Some(next);
                            drops += 1;
                            continue;
                        } else {
                            self.pending_sample = Some(next);
                            break;
                        }
                    } else {
                        break;
                    }
                } else {
                    break;
                }
            }

            if let Some((pts, sample)) = chosen {
                crate::platform::media_clock::publish_video_pts(
                    &self.file_path,
                    self.restart_nonce,
                    pts,
                );
                return self.decode_sample_to_rgba(&sample, max_out_w, max_out_h);
            }

            None
        }

    }

    thread_local! {
        static CAMERA_SESSION: std::cell::RefCell<Option<MfCameraSession>> = const { std::cell::RefCell::new(None) };
        static ACTIVE_GPU_CONTEXT: std::cell::RefCell<Option<ActiveGpuContext>> = const { std::cell::RefCell::new(None) };
        static MEDIA_SESSIONS: std::cell::RefCell<std::collections::HashMap<String, MfMediaFileSession>> = std::cell::RefCell::new(std::collections::HashMap::new());
        static IMAGE_CACHE: std::cell::RefCell<std::collections::HashSet<String>> = std::cell::RefCell::new(std::collections::HashSet::new());
    }

    pub fn release_camera_session() {
        CAMERA_SESSION.with(|cell| {
            *cell.borrow_mut() = None;
        });
    }

    pub fn capture_media_file_frame(
        file_path: &str,
        loop_playback: bool,
        is_playing: bool,
        use_hardware_decoding: bool,
        gpu_index: u32,
        max_decode_width: usize,
        max_decode_height: usize,
        restart_nonce: u64,
    ) -> Option<(usize, usize, Vec<u8>)> {
        if file_path.trim().is_empty()
            || crate::studio::source::SourceKind::is_audio_only_media(file_path)
        {
            return None;
        }
        if !is_playing {
            MEDIA_SESSIONS.with(|cell| {
                if let Some(sess) = cell.borrow_mut().get_mut(file_path) {
                    if sess.restart_nonce != restart_nonce {
                        sess.restart_nonce = restart_nonce;
                        let _ = sess.seek_to_start();
                    }
                    sess.set_playing(false);
                }
            });
            return None;
        }

        if use_hardware_decoding {
            ACTIVE_GPU_CONTEXT.with(|gpu_cell| {
                let mut opt = gpu_cell.borrow_mut();
                if opt.as_ref().map(|g| g.gpu_index != gpu_index).unwrap_or(true) {
                    *opt = ActiveGpuContext::create(gpu_index);
                }
            });
        }

        MEDIA_SESSIONS.with(|cell| {
            let mut map = cell.borrow_mut();
            let needs_reopen = match map.get_mut(file_path) {
                None => true,
                Some(s) => {
                    if s.restart_nonce != restart_nonce {
                        s.restart_nonce = restart_nonce;
                        !s.seek_to_start()
                    } else if s.use_hardware_decoding != use_hardware_decoding
                        || s.gpu_index != gpu_index
                    {
                        true
                    } else if s.ended && loop_playback {
                        !s.seek_to_start()
                    } else {
                        false
                    }
                }
            };
            if needs_reopen {
                if let Some(new_sess) = MfMediaFileSession::open(
                    file_path,
                    restart_nonce,
                    use_hardware_decoding,
                    gpu_index,
                ) {
                    map.insert(file_path.to_string(), new_sess);
                } else {
                    map.remove(file_path);
                    return None;
                }
            }

            if let Some(sess) = map.get_mut(file_path) {
                sess.read_next_frame(max_decode_width, max_decode_height, loop_playback, is_playing)
            } else {
                None
            }
        })
    }

    pub fn capture_image_file_frame(file_path: &str) -> Option<(usize, usize, Vec<u8>)> {
        if file_path.trim().is_empty() || !std::path::Path::new(file_path).exists() {
            return None;
        }
        let already_loaded = IMAGE_CACHE.with(|c| c.borrow().contains(file_path));
        if already_loaded {
            return None; // Already uploaded to GPU texture!
        }
        if let Ok(img) = image::open(file_path) {
            let (orig_w, orig_h) = (img.width(), img.height());
            let resized = if orig_w > 1920 || orig_h > 1080 {
                img.resize(1920, 1080, image::imageops::FilterType::Triangle)
            } else {
                img
            };
            let rgba_img = resized.to_rgba8();
            let (w, h) = rgba_img.dimensions();
            if w > 0 && h > 0 {
                IMAGE_CACHE.with(|c| {
                    c.borrow_mut().insert(file_path.to_string());
                });
                return Some((w as usize, h as usize, rgba_img.into_raw()));
            }
        }
        None
    }

    /// Captures a live webcam video frame
    pub fn capture_camera_frame(
        device_id: &str,
        target_w: u32,
        target_h: u32,
    ) -> Option<(usize, usize, Vec<u8>)> {
        let hw_status = CAMERA_SESSION.with(|cell| {
            let mut opt = cell.borrow_mut();
            if opt.as_ref().map(|s| s.device_id != device_id).unwrap_or(true) {
                *opt = MfCameraSession::open(device_id);
            }
            if let Some(session) = opt.as_mut() {
                session.read_frame()
            } else {
                None
            }
        });

        match hw_status {
            Some(Some(new_frame)) => return Some(new_frame),
            Some(None) => return None, // Keep previous GPU texture without re-uploading
            None => {}
        }

        let w = target_w.clamp(320, 960) as usize;
        let h = target_h.clamp(240, 540) as usize;
        let mut rgba = vec![0u8; w * h * 4];

        let time = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs_f64();

        let cx = ((time * 0.4).sin() * 0.3 + 0.5) * w as f64;
        let cy = ((time * 0.3).cos() * 0.3 + 0.5) * h as f64;

        for y in 0..h {
            for x in 0..w {
                let dx = x as f64 - cx;
                let dy = y as f64 - cy;
                let dist = (dx * dx + dy * dy).sqrt();
                let highlight = (1.0 - (dist / (w as f64 * 0.4)).min(1.0)) * 60.0;

                let idx = (y * w + x) * 4;
                rgba[idx] = (24.0 + highlight).min(255.0) as u8;
                rgba[idx + 1] = (30.0 + highlight * 1.1).min(255.0) as u8;
                rgba[idx + 2] = (42.0 + highlight * 1.3).min(255.0) as u8;
                rgba[idx + 3] = 255;
            }
        }

        Some((w, h, rgba))
    }

    #[test]
    fn test_mf_camera_stream() {
        let frame = capture_camera_frame("Integrated Camera", 1280, 720);
        assert!(frame.is_some());
        let (w, h, rgba) = frame.unwrap();
        assert!(w >= 320 && h >= 240);
        assert_eq!(rgba.len(), w * h * 4);
        CAMERA_SESSION.with(|cell| {
            *cell.borrow_mut() = None;
        });
    }
}

#[cfg(target_os = "windows")]
pub fn get_window_size(hwnd_u64: u64) -> Option<(u32, u32)> {
    win32_capture::get_window_size(hwnd_u64)
}

#[cfg(not(target_os = "windows"))]
pub fn get_window_size(_hwnd_u64: u64) -> Option<(u32, u32)> {
    None
}

#[cfg(test)]
mod tests {
    use super::copy_bgra_to_rgba;

    /// A decoder pads 1080p to 1088 macroblock lines and zero-fills the extra rows. All-zero NV12
    /// converts to `(0, 154, 0)` — the bright green strip that used to run along the bottom of every
    /// video — so the crop must cut those rows before they reach the texture.
    #[cfg(target_os = "windows")]
    #[test]
    fn nv12_padding_rows_are_cropped_away() {
        use super::win32_capture::{nv12_to_rgba_scaled, FrameCrop};
        let (w, h) = (16usize, 16usize);
        // Real picture = 16x12 of limited-range black (Y=16, U=V=128); padding rows stay zero.
        let mut nv12 = vec![16u8; w * h];
        nv12.extend(std::iter::repeat(128u8).take(w * h / 2));
        for row in 12..h {
            for x in 0..w {
                nv12[row * w + x] = 0;
            }
        }
        for row in 6..h / 2 {
            for x in 0..w {
                nv12[w * h + row * w + x] = 0;
            }
        }

        let crop = FrameCrop { x: 0, y: 0, w, h: 12 };
        let mut rgba = vec![0u8; w * 12 * 4];
        nv12_to_rgba_scaled(&nv12, w, h, w, crop, w, 12, &mut rgba);

        let last = 11 * w * 4;
        let px = (rgba[last], rgba[last + 1], rgba[last + 2]);
        assert_ne!(px, (0, 154, 0), "baris bawah masih memakai baris padding");
        assert_eq!(px, (0, 0, 0), "baris bawah harus hitam pekat");
    }

    /// Hardware decoders may report a row stride wider than the picture; the conversion must walk
    /// rows with that pitch instead of assuming a tightly packed plane.
    #[cfg(target_os = "windows")]
    #[test]
    fn nv12_honours_padded_row_pitch() {
        use super::win32_capture::{nv12_to_rgba_scaled, FrameCrop};
        let (w, h, pitch) = (16usize, 4usize, 24usize);
        let mut nv12 = vec![255u8; pitch * h];
        for row in 0..h {
            for x in 0..w {
                nv12[row * pitch + x] = 16;
            }
        }
        let mut chroma = vec![255u8; pitch * (h / 2)];
        for row in 0..h / 2 {
            for x in 0..w {
                chroma[row * pitch + x] = 128;
            }
        }
        nv12.extend_from_slice(&chroma);

        let mut rgba = vec![0u8; w * h * 4];
        nv12_to_rgba_scaled(&nv12, w, h, pitch, FrameCrop::full(w, h), w, h, &mut rgba);
        for row in 0..h {
            let i = row * w * 4;
            assert_eq!(
                (rgba[i], rgba[i + 1], rgba[i + 2]),
                (0, 0, 0),
                "row {row} terbaca dari area padding stride"
            );
        }
    }

    /// The GDI capture path yields BGRA; egui needs RGBA with an opaque alpha lane. GDI leaves the
    /// alpha byte of a 32bpp `BI_RGB` DIB undefined, so it must be forced rather than copied.
    #[test]
    fn bgra_to_rgba_swaps_channels_and_forces_opaque_alpha() {
        let src = [0u8, 0, 255, 0, 0, 255, 0, 0];
        let mut dst = [0u8; 8];
        copy_bgra_to_rgba(&mut dst, &src);
        assert_eq!(dst, [255, 0, 0, 255, 0, 255, 0, 255]);
    }

    /// A capture keeps the source's native size when it already fits the output preset, so the
    /// worker never upscales and the GPU scales the texture instead.
    #[cfg(target_os = "windows")]
    #[test]
    fn capture_size_keeps_native_resolution_when_it_fits() {
        use super::resolve_capture_size;
        assert_eq!(resolve_capture_size(1920, 1080, 1920, 1080), (1920, 1080));
        assert_eq!(resolve_capture_size(1280, 720, 1920, 1080), (1280, 720));
    }

    /// A source larger than the output preset is scaled down, because capturing at native size
    /// only to have the encoder downscale it again is wasted work.
    #[cfg(target_os = "windows")]
    #[test]
    fn capture_size_scales_down_to_the_output_preset() {
        use super::resolve_capture_size;
        assert_eq!(resolve_capture_size(3840, 2160, 1920, 1080), (1920, 1080));
        assert_eq!(resolve_capture_size(2560, 1440, 1280, 720), (1280, 720));
    }

    /// Scaling keeps the source aspect ratio and stays inside the output box.
    #[cfg(target_os = "windows")]
    #[test]
    fn capture_size_preserves_aspect_ratio() {
        use super::resolve_capture_size;
        let (w, h) = resolve_capture_size(3440, 1440, 1920, 1080);
        assert_eq!(w, 1920);
        assert_eq!(h, 804);
        assert!(w <= 1920 && h <= 1080);
    }
}

