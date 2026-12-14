use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::thread;

pub mod perf;
pub mod subtitle;
pub mod updater;

pub fn open_folder_in_explorer(path: &Path) -> anyhow::Result<()> {
    if !path.exists() {
        std::fs::create_dir_all(path)?;
    }
    #[cfg(target_os = "windows")]
    {
        Command::new("explorer").arg(path).spawn()?;
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = path;
    }
    Ok(())
}

pub fn open_file_with_system_player(path: &Path) -> anyhow::Result<()> {
    #[cfg(target_os = "windows")]
    {
        Command::new("cmd")
            .args(["/C", "start", "", &path.to_string_lossy()])
            .spawn()?;
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = path;
    }
    Ok(())
}

/// Opens a native Windows File Open Dialog (`GetOpenFileNameW`) for Media files (Video & Audio: .mp4, .mp3, .wav, .mkv, etc.)
pub fn pick_media_file_dialog() -> Option<PathBuf> {
    #[cfg(target_os = "windows")]
    {
        let filter = "Media Files (*.mp4;*.mkv;*.mov;*.avi;*.webm;*.mp3;*.wav;*.flac;*.ogg;*.m4a;*.aac)\0*.mp4;*.mkv;*.mov;*.avi;*.webm;*.wmv;*.mp3;*.wav;*.flac;*.ogg;*.m4a;*.aac\0Video Files (*.mp4;*.mkv;*.mov;*.avi;*.webm;*.wmv)\0*.mp4;*.mkv;*.mov;*.avi;*.webm;*.wmv\0Audio Files (*.mp3;*.wav;*.flac;*.ogg;*.m4a;*.aac)\0*.mp3;*.wav;*.flac;*.ogg;*.m4a;*.aac\0All Files (*.*)\0*.*\0\0";
        win32_file_dialog::open_file_dialog("Select Media File (Video / Audio / MP3)", filter)
    }
    #[cfg(not(target_os = "windows"))]
    {
        None
    }
}

/// Opens a native Windows File Open Dialog (`GetOpenFileNameW`) for Image files (.png, .jpg, .bmp, .webp)
pub fn pick_image_file_dialog() -> Option<PathBuf> {
    #[cfg(target_os = "windows")]
    {
        let filter = "Image Files (*.png;*.jpg;*.jpeg;*.bmp;*.webp;*.gif)\0*.png;*.jpg;*.jpeg;*.bmp;*.webp;*.gif\0All Files (*.*)\0*.*\0\0";
        win32_file_dialog::open_file_dialog("Select Image File", filter)
    }
    #[cfg(not(target_os = "windows"))]
    {
        None
    }
}

/// Opens a native Windows Multi-Select File Open Dialog (`OFN_ALLOWMULTISELECT`) so the user can Ctrl+Click or Shift+Click multiple photos at once
pub fn pick_multiple_image_files_dialog() -> Vec<PathBuf> {
    #[cfg(target_os = "windows")]
    {
        let filter = "Image Files (*.png;*.jpg;*.jpeg;*.bmp;*.webp;*.gif)\0*.png;*.jpg;*.jpeg;*.bmp;*.webp;*.gif\0All Files (*.*)\0*.*\0\0";
        win32_file_dialog::open_multi_file_dialog(
            "Select Slide Show Images (Hold Ctrl or Shift to select multiple photos)",
            filter,
        )
    }
    #[cfg(not(target_os = "windows"))]
    {
        Vec::new()
    }
}

/// Opens a native Windows File Open Dialog (`GetOpenFileNameW`) for PowerPoint presentation files (.pptx, .ppt)
pub fn pick_powerpoint_file_dialog() -> Option<PathBuf> {
    #[cfg(target_os = "windows")]
    {
        let filter = "PowerPoint Files (*.pptx;*.ppt)\0*.pptx;*.ppt\0All Files (*.*)\0*.*\0\0";
        win32_file_dialog::open_file_dialog("Select PowerPoint Presentation", filter)
    }
    #[cfg(not(target_os = "windows"))]
    {
        None
    }
}

/// Opens a native Windows File Open Dialog (`GetOpenFileNameW`) for PDF documents (.pdf)
pub fn pick_pdf_file_dialog() -> Option<PathBuf> {
    #[cfg(target_os = "windows")]
    {
        let filter = "PDF Documents (*.pdf)\0*.pdf\0All Files (*.*)\0*.*\0\0";
        win32_file_dialog::open_file_dialog("Select PDF Document", filter)
    }
    #[cfg(not(target_os = "windows"))]
    {
        None
    }
}

static ACTIVE_PDF_EXPORTS: std::sync::LazyLock<Mutex<std::collections::HashSet<String>>> =
    std::sync::LazyLock::new(|| Mutex::new(std::collections::HashSet::new()));
static IS_APP_SHUTTING_DOWN: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

pub fn signal_app_shutting_down() {
    IS_APP_SHUTTING_DOWN.store(true, std::sync::atomic::Ordering::SeqCst);
}

pub fn is_app_shutting_down() -> bool {
    IS_APP_SHUTTING_DOWN.load(std::sync::atomic::Ordering::Relaxed)
}

/// Computes a 100% deterministic, process-stable 64-bit hash (FNV-1a)
/// for cache directory naming across all app sessions without seed randomization.
fn compute_stable_file_hash(file_path: &str, p: &Path) -> u64 {
    let mut hash: u64 = 0xcbf29ce484222325;
    for &b in file_path.as_bytes() {
        hash ^= b as u64;
        hash = hash.wrapping_mul(0x100000001b3);
    }
    if let Ok(meta) = p.metadata() {
        if let Ok(modified) = meta.modified() {
            if let Ok(duration) = modified.duration_since(std::time::UNIX_EPOCH) {
                let secs = duration.as_secs();
                for &b in &secs.to_le_bytes() {
                    hash ^= b as u64;
                    hash = hash.wrapping_mul(0x100000001b3);
                }
            }
        }
        let len = meta.len();
        for &b in &len.to_le_bytes() {
            hash ^= b as u64;
            hash = hash.wrapping_mul(0x100000001b3);
        }
    }
    hash
}

/// Exports or retrieves cached high-resolution slide PNGs from a PowerPoint presentation (.pptx or .ppt).
/// Uses native PowerPoint COM Automation (hidden window, zero dependencies) to export all slides to 1920x1080 PNG images.
pub fn get_or_export_ppt_slides(file_path: &str) -> Vec<String> {
    if file_path.trim().is_empty() {
        return Vec::new();
    }
    let p = std::path::Path::new(file_path);
    if !p.exists() {
        return Vec::new();
    }

    // Determine cache folder in AppData or Temp
    let cache_root = if let Some(app_data) = std::env::var_os("APPDATA") {
        PathBuf::from(app_data).join("Nexora").join("NexoraStudio").join("ppt_cache")
    } else {
        std::env::temp_dir().join("nexora_ppt_cache")
    };

    // Create unique hash/subfolder based on file path and file modification time (process-stable)
    let hash_val = compute_stable_file_hash(file_path, p);
    let sanitized_stem = p.file_stem().and_then(|s| s.to_str()).unwrap_or("presentation")
        .chars().filter(|c| c.is_alphanumeric() || *c == '_' || *c == '-').take(24).collect::<String>();
    let out_dir = cache_root.join(format!("{}_{:016x}", sanitized_stem, hash_val));

    // If cache directory exists and contains Slide*.PNG files, collect and return them
    let mut existing_slides = collect_sorted_slide_files(&out_dir);
    if !existing_slides.is_empty() {
        return existing_slides;
    }

    let _ = std::fs::create_dir_all(&out_dir);

    // Run PowerPoint COM export via PowerShell (background, no window)
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x08000000;

        let script = format!(
            "$filePath = '{}'; $outDir = '{}'; \
             $ppt = New-Object -ComObject PowerPoint.Application; \
             $pres = $ppt.Presentations.Open($filePath, 1, 0, 0); \
             $pres.Export($outDir, 'PNG', 1920, 1080); \
             $pres.Close(); \
             $ppt.Quit(); \
             [System.Runtime.InteropServices.Marshal]::ReleaseComObject($ppt) | Out-Null;",
            file_path.replace('\'', "''"),
            out_dir.to_string_lossy().replace('\'', "''")
        );

        let status = std::process::Command::new("powershell")
            .arg("-NoProfile")
            .arg("-NonInteractive")
            .arg("-Command")
            .arg(&script)
            .creation_flags(CREATE_NO_WINDOW)
            .status();

        if let Ok(s) = status {
            if s.success() {
                existing_slides = collect_sorted_slide_files(&out_dir);
            }
        }
    }

    existing_slides
}

fn resolve_pdf_cache_dir(cache_root: &std::path::Path, sanitized_stem: &str, hash_val: u64) -> PathBuf {
    // 1. Check if an existing directory with the exact hash exists and has files
    let exact_dir = cache_root.join(format!("{}_{:016x}", sanitized_stem, hash_val));
    if exact_dir.exists() {
        let has_files = std::fs::read_dir(&exact_dir)
            .map(|mut r| r.next().is_some())
            .unwrap_or(false);
        if has_files {
            return exact_dir;
        }
    }

    // 2. Check if any existing directory matching sanitized_stem_* has rendered pages
    let prefix = format!("{}_", sanitized_stem);
    if let Ok(entries) = std::fs::read_dir(cache_root) {
        let mut best_dir = None;
        let mut best_count = 0;
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                if let Some(folder_name) = path.file_name().and_then(|s| s.to_str()) {
                    if folder_name.starts_with(&prefix) {
                        let count = std::fs::read_dir(&path)
                            .map(|r| r.count())
                            .unwrap_or(0);
                        if count > best_count {
                            best_count = count;
                            best_dir = Some(path);
                        }
                    }
                }
            }
        }
        if let Some(dir) = best_dir {
            if best_count > 0 {
                return dir;
            }
        }
    }

    // 3. Fallback to exact_dir
    let _ = std::fs::create_dir_all(&exact_dir);
    exact_dir
}

/// Exports or retrieves cached high-resolution slide PNGs from a PDF document (.pdf).
/// Uses native Windows Runtime `Windows.Data.Pdf.PdfDocument` (100% offline, zero dependencies).
/// Renders Page 1 immediately (~0.2s) so UI stays light and responsive, while rendering remaining
/// pages in a background worker thread.
pub fn get_or_export_pdf_pages(file_path: &str) -> Vec<String> {
    if file_path.trim().is_empty() {
        return Vec::new();
    }
    let p = std::path::Path::new(file_path);
    if !p.exists() {
        return Vec::new();
    }

    let cache_root = if let Some(app_data) = std::env::var_os("APPDATA") {
        PathBuf::from(app_data).join("Nexora").join("NexoraStudio").join("pdf_cache")
    } else {
        std::env::temp_dir().join("nexora_pdf_cache")
    };

    let hash_val = compute_stable_file_hash(file_path, p);
    let sanitized_stem = p.file_stem().and_then(|s| s.to_str()).unwrap_or("document")
        .chars().filter(|c| c.is_alphanumeric() || *c == '_' || *c == '-').take(24).collect::<String>();
    let out_dir = resolve_pdf_cache_dir(&cache_root, &sanitized_stem, hash_val);
    let _ = std::fs::create_dir_all(&out_dir);

    #[cfg(target_os = "windows")]
    {
        use windows::core::HSTRING;
        use windows::Data::Pdf::PdfDocument;
        use windows::Storage::{StorageFile, StorageFolder};

        let abs_path = std::fs::canonicalize(file_path).unwrap_or_else(|_| PathBuf::from(file_path));
        let mut abs_str = abs_path.to_string_lossy().to_string();
        if abs_str.starts_with(r"\\?\") {
            abs_str = abs_str[4..].to_string();
        }

        if let Ok(storage_file) = StorageFile::GetFileFromPathAsync(&HSTRING::from(abs_str)).and_then(|op| op.join()) {
            if let Ok(doc) = PdfDocument::LoadFromFileAsync(&storage_file).and_then(|op| op.join()) {
                if let Ok(count) = doc.PageCount() {
                    if count > 0 {
                        let abs_out = std::fs::canonicalize(&out_dir).unwrap_or_else(|_| out_dir.clone());
                        let mut abs_out_str = abs_out.to_string_lossy().to_string();
                        if abs_out_str.starts_with(r"\\?\") {
                            abs_out_str = abs_out_str[4..].to_string();
                        }
                        if let Ok(folder) = StorageFolder::GetFolderFromPathAsync(&HSTRING::from(abs_out_str)).and_then(|op| op.join()) {
                            // Render page 1 immediately so first frame is instantly ready
                            let _ = render_pdf_page_index(&doc, &folder, &out_dir, 0);

                            // Build full list of expected page file paths
                            let mut all_pages = Vec::with_capacity(count as usize);
                            let mut missing_any = false;
                            for i in 0..count {
                                let f_name = format!("page_{:04}.png", i + 1);
                                let p = out_dir.join(f_name);
                                if !p.exists() {
                                    missing_any = true;
                                }
                                all_pages.push(p.to_string_lossy().to_string());
                            }

                            // If subsequent pages are not rendered yet, spawn background thread (deduplicated)
                            if missing_any && count > 1 && !is_app_shutting_down() {
                                let already_running = if let Ok(mut guard) = ACTIVE_PDF_EXPORTS.lock() {
                                    !guard.insert(file_path.to_string())
                                } else {
                                    false
                                };

                                if !already_running {
                                    let f_str = file_path.to_string();
                                    let o_dir = out_dir.clone();
                                    std::thread::Builder::new()
                                        .name("nexora_pdf_bg_worker".into())
                                        .spawn(move || {
                                            render_pdf_remaining_pages(&f_str, &o_dir, 1, count);
                                            if let Ok(mut guard) = ACTIVE_PDF_EXPORTS.lock() {
                                                guard.remove(&f_str);
                                            }
                                        })
                                        .ok();
                                }
                            }

                            return all_pages;
                        }
                    }
                }
            }
        }
    }

    collect_sorted_slide_files(&out_dir)
}

/// Ensures a specific PDF page index (0-based) is rendered to PNG on-demand if not already cached.
/// Returns the absolute path of the rendered PNG image.
pub fn ensure_pdf_page_rendered(file_path: &str, page_index: usize) -> Option<String> {
    if file_path.trim().is_empty() {
        return None;
    }
    let p = std::path::Path::new(file_path);
    if !p.exists() {
        return None;
    }

    let cache_root = if let Some(app_data) = std::env::var_os("APPDATA") {
        PathBuf::from(app_data).join("Nexora").join("NexoraStudio").join("pdf_cache")
    } else {
        std::env::temp_dir().join("nexora_pdf_cache")
    };

    let hash_val = compute_stable_file_hash(file_path, p);
    let sanitized_stem = p.file_stem().and_then(|s| s.to_str()).unwrap_or("document")
        .chars().filter(|c| c.is_alphanumeric() || *c == '_' || *c == '-').take(24).collect::<String>();
    let out_dir = resolve_pdf_cache_dir(&cache_root, &sanitized_stem, hash_val);
    let target_file = out_dir.join(format!("page_{:04}.png", page_index + 1));
    if target_file.exists() {
        return Some(target_file.to_string_lossy().to_string());
    }

    let _ = std::fs::create_dir_all(&out_dir);

    #[cfg(target_os = "windows")]
    {
        use windows::core::HSTRING;
        use windows::Data::Pdf::PdfDocument;
        use windows::Storage::{StorageFile, StorageFolder};

        let abs_path = std::fs::canonicalize(file_path).unwrap_or_else(|_| PathBuf::from(file_path));
        let mut abs_str = abs_path.to_string_lossy().to_string();
        if abs_str.starts_with(r"\\?\") {
            abs_str = abs_str[4..].to_string();
        }
        let storage_file_res = StorageFile::GetFileFromPathAsync(&HSTRING::from(abs_str)).and_then(|op| op.join());
        let storage_file = match storage_file_res {
            Ok(sf) => sf,
            Err(e) => {
                println!("StorageFile::GetFileFromPathAsync error: {:?}", e);
                return None;
            }
        };
        let doc_res = PdfDocument::LoadFromFileAsync(&storage_file).and_then(|op| op.join());
        let doc = match doc_res {
            Ok(d) => d,
            Err(e) => {
                println!("PdfDocument::LoadFromFileAsync error: {:?}", e);
                return None;
            }
        };

        let abs_out = std::fs::canonicalize(&out_dir).unwrap_or_else(|_| out_dir.clone());
        let mut abs_out_str = abs_out.to_string_lossy().to_string();
        if abs_out_str.starts_with(r"\\?\") {
            abs_out_str = abs_out_str[4..].to_string();
        }
        let folder_res = StorageFolder::GetFolderFromPathAsync(&HSTRING::from(abs_out_str)).and_then(|op| op.join());
        let folder = match folder_res {
            Ok(f) => f,
            Err(e) => {
                println!("StorageFolder::GetFolderFromPathAsync error: {:?}", e);
                return None;
            }
        };

        let render_res = render_pdf_page_index(&doc, &folder, &out_dir, page_index as u32);
        match render_res {
            Ok(path) => Some(path),
            Err(e) => {
                println!("render_pdf_page_index error: {:?}", e);
                None
            }
        }
    }

    #[cfg(not(target_os = "windows"))]
    {
        None
    }
}

#[cfg(target_os = "windows")]
fn render_pdf_page_index(
    doc: &windows::Data::Pdf::PdfDocument,
    folder: &windows::Storage::StorageFolder,
    out_dir: &std::path::Path,
    index: u32,
) -> windows::core::Result<String> {
    use windows::core::HSTRING;
    use windows::Data::Pdf::PdfPageRenderOptions;
    use windows::Storage::{CreationCollisionOption, FileAccessMode};

    let file_name = format!("page_{:04}.png", index + 1);
    let full_out_path = out_dir.join(&file_name);

    if full_out_path.exists() {
        return Ok(full_out_path.to_string_lossy().to_string());
    }

    let page = doc.GetPage(index)?;
    let out_file = folder
        .CreateFileAsync(
            &HSTRING::from(&file_name),
            CreationCollisionOption::ReplaceExisting,
        )?
        .join()?;
    let stream = out_file.OpenAsync(FileAccessMode::ReadWrite)?.join()?;

    let options = PdfPageRenderOptions::new()?;
    options.SetDestinationWidth(1920)?;

    page.RenderWithOptionsToStreamAsync(&stream, &options)?
        .join()?;
    let _ = stream.Close();

    Ok(full_out_path.to_string_lossy().to_string())
}

#[cfg(target_os = "windows")]
fn render_pdf_remaining_pages(file_path: &str, out_dir: &std::path::Path, start_idx: u32, total: u32) {
    if is_app_shutting_down() {
        return;
    }

    unsafe {
        let _ = windows::Win32::System::Com::CoInitializeEx(
            None,
            windows::Win32::System::Com::COINIT_MULTITHREADED,
        );
    }

    struct ComGuard;
    impl Drop for ComGuard {
        fn drop(&mut self) {
            unsafe {
                windows::Win32::System::Com::CoUninitialize();
            }
        }
    }
    let _com_guard = ComGuard;

    use windows::core::HSTRING;
    use windows::Data::Pdf::PdfDocument;
    use windows::Storage::{StorageFile, StorageFolder};

    let abs_path = std::fs::canonicalize(file_path).unwrap_or_else(|_| PathBuf::from(file_path));
    let mut abs_str = abs_path.to_string_lossy().to_string();
    if abs_str.starts_with(r"\\?\") {
        abs_str = abs_str[4..].to_string();
    }
    let storage_file = match StorageFile::GetFileFromPathAsync(&HSTRING::from(&abs_str)).and_then(|op| op.join()) {
        Ok(sf) => sf,
        Err(e) => {
            println!("[render_pdf_remaining_pages] StorageFile error: {:?}", e);
            return;
        }
    };
    let doc = match PdfDocument::LoadFromFileAsync(&storage_file).and_then(|op| op.join()) {
        Ok(d) => d,
        Err(e) => {
            println!("[render_pdf_remaining_pages] PdfDocument error: {:?}", e);
            return;
        }
    };

    let abs_out = std::fs::canonicalize(out_dir).unwrap_or_else(|_| out_dir.to_path_buf());
    let mut abs_out_str = abs_out.to_string_lossy().to_string();
    if abs_out_str.starts_with(r"\\?\") {
        abs_out_str = abs_out_str[4..].to_string();
    }
    let folder = match StorageFolder::GetFolderFromPathAsync(&HSTRING::from(&abs_out_str)).and_then(|op| op.join()) {
        Ok(f) => f,
        Err(e) => {
            println!("[render_pdf_remaining_pages] StorageFolder error: {:?}", e);
            return;
        }
    };

    for i in start_idx..total {
        if is_app_shutting_down() {
            break;
        }
        let res = render_pdf_page_index(&doc, &folder, out_dir, i);
        if let Err(e) = res {
            println!("[render_pdf_remaining_pages] render page {} error: {:?}", i, e);
        }
    }
}

#[cfg(test)]
mod pdf_tests {
    use super::*;

    #[test]
    fn test_pdf_export_sample() {
        let sample = r"C:\Users\JUNIOR-JR\Desktop\Pelatihan Sosialisasi Anti Fraud dan Direksi Mendengar\Pelatihan Anti Fraud Bank Nusamba Jabar 2026.pdf";
        if std::path::Path::new(sample).exists() {
            let pages = get_or_export_pdf_pages(sample);
            println!("Exported pages count: {}", pages.len());
            assert!(!pages.is_empty(), "Expected at least 1 page");
            assert!(std::path::Path::new(&pages[0]).exists(), "Page 1 must exist immediately");

            // Test render page 2
            let p2 = ensure_pdf_page_rendered(sample, 1);
            println!("Page 2 rendered path: {:?}", p2);
            assert!(p2.is_some(), "Page 2 must be rendered on demand");

            // Sleep a moment to see if background worker finishes pages
            std::thread::sleep(std::time::Duration::from_millis(500));
            let p3 = ensure_pdf_page_rendered(sample, 2);
            println!("Page 3 rendered path: {:?}", p3);
        }
    }
}

fn collect_sorted_slide_files(dir: &std::path::Path) -> Vec<String> {
    if !dir.exists() {
        return Vec::new();
    }
    let mut files = Vec::new();
    if let Ok(entries) = std::fs::read_dir(dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
                if ext.eq_ignore_ascii_case("png") || ext.eq_ignore_ascii_case("jpg") {
                    files.push(path);
                }
            }
        }
    }

    // Sort naturally: Slide1, Slide2, ... Slide10
    files.sort_by_key(|p| {
        let name = p.file_stem().and_then(|s| s.to_str()).unwrap_or("");
        let num: usize = name.chars().filter(|c| c.is_ascii_digit()).collect::<String>().parse().unwrap_or(0);
        num
    });

    files.into_iter().map(|p| p.to_string_lossy().to_string()).collect()
}

/// Shared A/V synchronization clock registry for media file playback.
///
/// When a media file is live in Program, WASAPI audio acts as the master clock so video
/// frames stay locked to what the listener actually hears. When no audio is active (e.g.
/// Preview-only or video-only files), video falls back to its own monotonic wall-clock.
pub mod media_clock {
    use std::collections::HashMap;
    use std::sync::{Mutex, OnceLock};
    use std::time::Instant;

    #[derive(Debug, Clone, Copy)]
    pub struct MediaClockSnapshot {
        pub restart_nonce: u64,
        pub loop_gen: u64,
        pub audio_pts_sec: f64,
        pub updated_at: Instant,
        pub is_playing: bool,
        pub audio_started: bool,
    }

    #[derive(Debug, Clone, Copy)]
    struct MediaClockEntry {
        audio: Option<MediaClockSnapshot>,
        video_pts_sec: f64,
        video_restart_nonce: u64,
    }

    fn registry() -> &'static Mutex<HashMap<String, MediaClockEntry>> {
        static REGISTRY: OnceLock<Mutex<HashMap<String, MediaClockEntry>>> = OnceLock::new();
        REGISTRY.get_or_init(|| Mutex::new(HashMap::new()))
    }

    pub fn publish_audio(file_path: &str, snap: MediaClockSnapshot) {
        if let Ok(mut map) = registry().lock() {
            let entry = map.entry(file_path.to_string()).or_insert(MediaClockEntry {
                audio: None,
                video_pts_sec: 0.0,
                video_restart_nonce: snap.restart_nonce,
            });
            entry.audio = Some(snap);
        }
    }

    pub fn clear_audio(file_path: &str) {
        if let Ok(mut map) = registry().lock() {
            if let Some(entry) = map.get_mut(file_path) {
                entry.audio = None;
            }
        }
    }

    pub fn get_audio(file_path: &str, restart_nonce: u64) -> Option<MediaClockSnapshot> {
        let map = registry().lock().ok()?;
        let snap = map.get(file_path)?.audio?;
        if snap.restart_nonce == restart_nonce {
            Some(snap)
        } else {
            None
        }
    }

    pub fn publish_video_pts(file_path: &str, restart_nonce: u64, pts_sec: f64) {
        if let Ok(mut map) = registry().lock() {
            let entry = map.entry(file_path.to_string()).or_insert(MediaClockEntry {
                audio: None,
                video_pts_sec: pts_sec,
                video_restart_nonce: restart_nonce,
            });
            entry.video_pts_sec = pts_sec;
            entry.video_restart_nonce = restart_nonce;
        }
    }

    pub fn get_video_pts(file_path: &str, restart_nonce: u64) -> Option<f64> {
        let map = registry().lock().ok()?;
        let entry = map.get(file_path)?;
        if entry.video_restart_nonce == restart_nonce {
            Some(entry.video_pts_sec)
        } else {
            None
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ActiveMediaAudioSpec {
    pub id_key: String,
    pub file_path: String,
    pub loop_playback: bool,
    pub is_playing: bool,
    pub volume: f32,
    pub muted: bool,
    pub restart_nonce: u64,
}

struct SharedMediaAudioState {
    desired: Vec<ActiveMediaAudioSpec>,
    running: bool,
}

pub struct MediaAudioEngine {
    shared: Arc<Mutex<SharedMediaAudioState>>,
}

impl Default for MediaAudioEngine {
    fn default() -> Self {
        let shared = Arc::new(Mutex::new(SharedMediaAudioState {
            desired: Vec::new(),
            running: true,
        }));
        #[cfg(target_os = "windows")]
        {
            let worker_shared = Arc::clone(&shared);
            thread::Builder::new()
                .name("nexora-media-audio-worker".to_string())
                .spawn(move || {
                    win32_media_audio::media_audio_worker_loop(worker_shared);
                })
                .ok();
        }
        Self { shared }
    }
}

impl MediaAudioEngine {
    pub fn sync_active_media(&mut self, desired: &[ActiveMediaAudioSpec]) {
        if let Ok(mut guard) = self.shared.lock() {
            if guard.desired != desired {
                guard.desired = desired.to_vec();
            }
        }
    }

    pub fn shutdown_all(&mut self) {
        if let Ok(mut guard) = self.shared.lock() {
            guard.desired.clear();
            guard.running = false;
        }
    }
}

#[cfg(target_os = "windows")]
mod win32_media_audio {
    use super::{media_clock, ActiveMediaAudioSpec, SharedMediaAudioState};
    use std::collections::{HashMap, VecDeque};
    use std::path::Path;
    use std::sync::{Arc, Mutex};
    use std::thread;
    use std::time::{Duration, Instant};
    use windows::Win32::Media::Audio::*;
    use windows::Win32::Media::MediaFoundation::*;
    use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
    use windows::Win32::System::Com::*;
    use windows::core::PCWSTR;

    struct WasapiMediaAudioSession {
        file_path: String,
        restart_nonce: u64,
        loop_gen: u64,
        reader: IMFSourceReader,
        audio_client: IAudioClient,
        render_client: IAudioRenderClient,
        buffer_frame_count: u32,
        src_channels: usize,
        src_sample_rate: u32,
        src_bits: u16,
        dst_channels: usize,
        dst_sample_rate: u32,
        dst_bits: u16,
        pending_frames: VecDeque<(f32, f32)>,
        resample_accum: f64,
        first_audio_pts_sec: Option<f64>,
        total_frames_written: u64,
        played_any_audio: bool,
        eof_reached: bool,
        ended: bool,
        is_started: bool,
    }

    impl WasapiMediaAudioSession {
        fn open(file_path: &str, restart_nonce: u64) -> Option<Self> {
            if file_path.trim().is_empty() || !Path::new(file_path).exists() {
                return None;
            }
            unsafe {
                let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
                let _ = MFStartup(MF_VERSION, MFSTARTUP_NOSOCKET);

                let enumerator: IMMDeviceEnumerator =
                    CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).ok()?;
                let render_dev = enumerator
                    .GetDefaultAudioEndpoint(eRender, eMultimedia)
                    .or_else(|_| enumerator.GetDefaultAudioEndpoint(eRender, eConsole))
                    .ok()?;

                let audio_client: IAudioClient =
                    render_dev.Activate::<IAudioClient>(CLSCTX_ALL, None).ok()?;
                let mix_fmt_ptr = audio_client.GetMixFormat().ok()?;
                if mix_fmt_ptr.is_null() {
                    return None;
                }
                let fmt = *mix_fmt_ptr;
                let dst_channels = (fmt.nChannels as usize).max(1);
                let dst_sample_rate = fmt.nSamplesPerSec.max(8000);
                let dst_bits = fmt.wBitsPerSample;

                let init_res = audio_client.Initialize(
                    AUDCLNT_SHAREMODE_SHARED,
                    0,
                    1_000_000, // 100ms buffer for tight A/V sync without underruns
                    0,
                    mix_fmt_ptr,
                    None,
                );
                CoTaskMemFree(Some(mix_fmt_ptr as *const _));
                init_res.ok()?;

                let buffer_frame_count = audio_client.GetBufferSize().ok()?;
                let render_client = audio_client.GetService::<IAudioRenderClient>().ok()?;

                let wide_path: Vec<u16> =
                    file_path.encode_utf16().chain(std::iter::once(0)).collect();
                let reader =
                    MFCreateSourceReaderFromURL(PCWSTR(wide_path.as_ptr()), None).ok()?;

                let _ = reader.SetStreamSelection(MF_SOURCE_READER_ALL_STREAMS.0 as u32, false);
                if reader
                    .SetStreamSelection(MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32, true)
                    .is_err()
                {
                    return None;
                }

                if let Ok(mt) = MFCreateMediaType() {
                    let _ = mt.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio);
                    let _ = mt.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_PCM);
                    if reader
                        .SetCurrentMediaType(
                            MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32,
                            None,
                            &mt,
                        )
                        .is_err()
                    {
                        let _ = mt.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_Float);
                        reader
                            .SetCurrentMediaType(
                                MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32,
                                None,
                                &mt,
                            )
                            .ok()?;
                    }
                }

                let mut src_channels = 2usize;
                let mut src_sample_rate = dst_sample_rate;
                let mut src_bits = 16u16;

                if let Ok(cur_mt) =
                    reader.GetCurrentMediaType(MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32)
                {
                    if let Ok(ch) = cur_mt.GetUINT32(&MF_MT_AUDIO_NUM_CHANNELS) {
                        src_channels = (ch as usize).max(1);
                    }
                    if let Ok(sr) = cur_mt.GetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND) {
                        src_sample_rate = sr.max(8000);
                    }
                    if let Ok(bits) = cur_mt.GetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE) {
                        src_bits = bits as u16;
                    }
                }

                // If the video was already playing in Preview without restart_on_activate,
                // seek the audio reader to match the video's current position.
                if let Some(v_pts) = media_clock::get_video_pts(file_path, restart_nonce) {
                    if v_pts > 0.15 {
                        let pts_100ns = (v_pts * 10_000_000.0) as i64;
                        let prop = PROPVARIANT::from(pts_100ns);
                        let _ = reader.SetCurrentPosition(&windows::core::GUID::zeroed(), &prop);
                    }
                }

                Some(Self {
                    file_path: file_path.to_string(),
                    restart_nonce,
                    loop_gen: 0,
                    reader,
                    audio_client,
                    render_client,
                    buffer_frame_count,
                    src_channels,
                    src_sample_rate,
                    src_bits,
                    dst_channels,
                    dst_sample_rate,
                    dst_bits,
                    pending_frames: VecDeque::with_capacity(16384),
                    resample_accum: 0.0,
                    first_audio_pts_sec: None,
                    total_frames_written: 0,
                    played_any_audio: false,
                    eof_reached: false,
                    ended: false,
                    is_started: false,
                })
            }
        }

        fn current_audio_pts(&mut self) -> f64 {
            unsafe {
                let padding = self.audio_client.GetCurrentPadding().unwrap_or(0) as u64;
                let played_frames = self.total_frames_written.saturating_sub(padding);
                if played_frames > 0 {
                    self.played_any_audio = true;
                }
                let base_pts = self.first_audio_pts_sec.unwrap_or(0.0);
                base_pts + (played_frames as f64 / self.dst_sample_rate as f64)
            }
        }

        fn publish_clock(&mut self, is_playing: bool) {
            let pts = self.current_audio_pts();
            media_clock::publish_audio(
                &self.file_path,
                media_clock::MediaClockSnapshot {
                    restart_nonce: self.restart_nonce,
                    loop_gen: self.loop_gen,
                    audio_pts_sec: pts,
                    updated_at: Instant::now(),
                    is_playing,
                    audio_started: self.played_any_audio,
                },
            );
        }

        fn seek_to_start(&mut self) -> bool {
            unsafe {
                if self.is_started {
                    let _ = self.audio_client.Stop();
                    self.is_started = false;
                }
                let _ = self.audio_client.Reset();
                let prop = PROPVARIANT::from(0i64);
                if self
                    .reader
                    .SetCurrentPosition(&windows::core::GUID::zeroed(), &prop)
                    .is_ok()
                {
                    self.eof_reached = false;
                    self.ended = false;
                    self.pending_frames.clear();
                    self.resample_accum = 0.0;
                    self.first_audio_pts_sec = None;
                    self.total_frames_written = 0;
                    self.played_any_audio = false;
                    return true;
                }
                false
            }
        }

        fn pump(&mut self, spec: &ActiveMediaAudioSpec) {
            unsafe {
                if self.restart_nonce != spec.restart_nonce {
                    self.restart_nonce = spec.restart_nonce;
                    self.loop_gen = 0;
                    let _ = self.seek_to_start();
                }

                if !spec.is_playing {
                    if self.is_started {
                        let _ = self.audio_client.Stop();
                        self.is_started = false;
                    }
                    self.publish_clock(false);
                    return;
                }

                let padding = self.audio_client.GetCurrentPadding().unwrap_or(0);
                if self.eof_reached {
                    if spec.loop_playback {
                        // Wait until the tail of the current loop has finished playing before seeking.
                        let tail_threshold = (self.dst_sample_rate / 100).max(128);
                        if self.pending_frames.is_empty() && padding <= tail_threshold {
                            if self.seek_to_start() {
                                self.loop_gen = self.loop_gen.wrapping_add(1);
                            }
                        }
                    } else if self.pending_frames.is_empty() && padding == 0 {
                        self.ended = true;
                    }
                }

                let avail_frames = self.buffer_frame_count.saturating_sub(padding) as usize;
                let mut safety = 0;
                while avail_frames > 0
                    && self.pending_frames.len() < avail_frames
                    && !self.eof_reached
                    && !self.ended
                    && safety < 12
                {
                    safety += 1;
                    let mut flags = 0u32;
                    let mut ll_timestamp = 0i64;
                    let mut sample: Option<IMFSample> = None;
                    if self
                        .reader
                        .ReadSample(
                            MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32,
                            0,
                            None,
                            Some(&mut flags),
                            Some(&mut ll_timestamp),
                            Some(&mut sample),
                        )
                        .is_ok()
                    {
                        if (flags & (MF_SOURCE_READERF_ENDOFSTREAM.0 as u32)) != 0 {
                            self.eof_reached = true;
                            if !spec.loop_playback && self.pending_frames.is_empty() {
                                self.ended = true;
                            }
                            break;
                        }
                        if (flags & (MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED.0 as u32)) != 0 {
                            if let Ok(cur_mt) = self
                                .reader
                                .GetCurrentMediaType(MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32)
                            {
                                if let Ok(ch) = cur_mt.GetUINT32(&MF_MT_AUDIO_NUM_CHANNELS) {
                                    self.src_channels = (ch as usize).max(1);
                                }
                                if let Ok(sr) = cur_mt.GetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND) {
                                    self.src_sample_rate = sr.max(8000);
                                }
                                if let Ok(bits) = cur_mt.GetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE) {
                                    self.src_bits = bits as u16;
                                }
                            }
                        }

                        if let Some(s) = sample {
                            if self.first_audio_pts_sec.is_none() {
                                self.first_audio_pts_sec = Some(ll_timestamp as f64 / 10_000_000.0);
                            }
                            if let Ok(buf) = s.ConvertToContiguousBuffer() {
                                let mut ptr: *mut u8 = std::ptr::null_mut();
                                let mut len = 0u32;
                                if buf.Lock(&mut ptr, None, Some(&mut len)).is_ok() {
                                    if !ptr.is_null() && len > 0 {
                                        let ratio = self.src_sample_rate as f64
                                            / self.dst_sample_rate as f64;
                                        if self.src_bits == 16 {
                                            let total_i16 = (len as usize) / 2;
                                            let pcm = std::slice::from_raw_parts(
                                                ptr as *const i16,
                                                total_i16,
                                            );
                                            let src_frames = total_i16 / self.src_channels;
                                            while (self.resample_accum as usize) < src_frames {
                                                let i0 = self.resample_accum as usize;
                                                let frac = (self.resample_accum - i0 as f64) as f32;
                                                let i1 = (i0 + 1).min(src_frames - 1);
                                                let base0 = i0 * self.src_channels;
                                                let base1 = i1 * self.src_channels;
                                                let l0 = pcm[base0] as f32 / 32768.0;
                                                let l1 = pcm[base1] as f32 / 32768.0;
                                                let l = l0 + (l1 - l0) * frac;
                                                let r = if self.src_channels > 1 {
                                                    let r0 = pcm[base0 + 1] as f32 / 32768.0;
                                                    let r1 = pcm[base1 + 1] as f32 / 32768.0;
                                                    r0 + (r1 - r0) * frac
                                                } else {
                                                    l
                                                };
                                                self.pending_frames.push_back((l, r));
                                                self.resample_accum += ratio;
                                            }
                                            self.resample_accum -= src_frames as f64;
                                            if self.resample_accum < 0.0 {
                                                self.resample_accum = 0.0;
                                            }
                                        } else if self.src_bits == 32 {
                                            let total_f32 = (len as usize) / 4;
                                            let flt = std::slice::from_raw_parts(
                                                ptr as *const f32,
                                                total_f32,
                                            );
                                            let src_frames = total_f32 / self.src_channels;
                                            while (self.resample_accum as usize) < src_frames {
                                                let i0 = self.resample_accum as usize;
                                                let frac = (self.resample_accum - i0 as f64) as f32;
                                                let i1 = (i0 + 1).min(src_frames - 1);
                                                let base0 = i0 * self.src_channels;
                                                let base1 = i1 * self.src_channels;
                                                let l = flt[base0] + (flt[base1] - flt[base0]) * frac;
                                                let r = if self.src_channels > 1 {
                                                    flt[base0 + 1]
                                                        + (flt[base1 + 1] - flt[base0 + 1]) * frac
                                                } else {
                                                    l
                                                };
                                                self.pending_frames.push_back((l, r));
                                                self.resample_accum += ratio;
                                            }
                                            self.resample_accum -= src_frames as f64;
                                            if self.resample_accum < 0.0 {
                                                self.resample_accum = 0.0;
                                            }
                                        }
                                    }
                                    let _ = buf.Unlock();
                                }
                            }
                        }
                    } else {
                        break;
                    }
                }

                let frames_to_write = avail_frames.min(self.pending_frames.len());
                if frames_to_write > 0 {
                    if let Ok(out_ptr) = self.render_client.GetBuffer(frames_to_write as u32) {
                        if !out_ptr.is_null() {
                            let gain = if spec.muted {
                                0.0
                            } else {
                                spec.volume.clamp(0.0, 1.0)
                            };
                            if self.dst_bits == 32 {
                                let out_slice = std::slice::from_raw_parts_mut(
                                    out_ptr as *mut f32,
                                    frames_to_write * self.dst_channels,
                                );
                                for f in 0..frames_to_write {
                                    let (l, r) =
                                        self.pending_frames.pop_front().unwrap_or((0.0, 0.0));
                                    let base = f * self.dst_channels;
                                    out_slice[base] = (l * gain).clamp(-1.0, 1.0);
                                    if self.dst_channels > 1 {
                                        out_slice[base + 1] = (r * gain).clamp(-1.0, 1.0);
                                        for c in 2..self.dst_channels {
                                            out_slice[base + c] = 0.0;
                                        }
                                    }
                                }
                            } else if self.dst_bits == 16 {
                                let out_slice = std::slice::from_raw_parts_mut(
                                    out_ptr as *mut i16,
                                    frames_to_write * self.dst_channels,
                                );
                                for f in 0..frames_to_write {
                                    let (l, r) =
                                        self.pending_frames.pop_front().unwrap_or((0.0, 0.0));
                                    let base = f * self.dst_channels;
                                    out_slice[base] =
                                        ((l * gain).clamp(-1.0, 1.0) * 32767.0) as i16;
                                    if self.dst_channels > 1 {
                                        out_slice[base + 1] =
                                            ((r * gain).clamp(-1.0, 1.0) * 32767.0) as i16;
                                        for c in 2..self.dst_channels {
                                            out_slice[base + c] = 0;
                                        }
                                    }
                                }
                            }
                        }
                        if self.render_client.ReleaseBuffer(frames_to_write as u32, 0).is_ok() {
                            self.total_frames_written += frames_to_write as u64;
                        }
                    }
                }

                // Start WASAPI only after pre-filling the first audio buffer so video and audio
                // begin advancing from the exact same instant.
                if !self.is_started && self.total_frames_written > 0 {
                    if self.audio_client.Start().is_ok() {
                        self.is_started = true;
                    }
                }

                self.publish_clock(true);
            }
        }
    }

    impl Drop for WasapiMediaAudioSession {
        fn drop(&mut self) {
            media_clock::clear_audio(&self.file_path);
            unsafe {
                if self.is_started {
                    let _ = self.audio_client.Stop();
                }
            }
        }
    }

    pub fn media_audio_worker_loop(shared: Arc<Mutex<SharedMediaAudioState>>) {
        let mut sessions: HashMap<String, WasapiMediaAudioSession> = HashMap::new();
        loop {
            let (running, desired) = {
                match shared.lock() {
                    Ok(g) => (g.running, g.desired.clone()),
                    Err(_) => break,
                }
            };
            if !running {
                break;
            }

            let desired_map: HashMap<String, ActiveMediaAudioSpec> = desired
                .into_iter()
                .filter(|s| !s.file_path.trim().is_empty() && Path::new(&s.file_path).exists())
                .map(|s| (s.id_key.clone(), s))
                .collect();

            sessions.retain(|k, _| desired_map.contains_key(k));

            if desired_map.is_empty() {
                thread::sleep(Duration::from_millis(35));
                continue;
            }

            for (key, spec) in &desired_map {
                let needs_open = match sessions.get(key) {
                    None => true,
                    Some(sess) => {
                        sess.file_path != spec.file_path
                            || (sess.ended && spec.loop_playback)
                    }
                };
                if needs_open {
                    if let Some(new_sess) =
                        WasapiMediaAudioSession::open(&spec.file_path, spec.restart_nonce)
                    {
                        sessions.insert(key.clone(), new_sess);
                    } else {
                        sessions.remove(key);
                        continue;
                    }
                }
                if let Some(sess) = sessions.get_mut(key) {
                    sess.pump(spec);
                }
            }

            thread::sleep(Duration::from_millis(8));
        }
    }
}

#[cfg(target_os = "windows")]
mod win32_file_dialog {
    use std::path::PathBuf;

    #[repr(C)]
    struct OPENFILENAMEW {
        l_struct_size: u32,
        hwnd_owner: isize,
        h_instance: isize,
        lpstr_filter: *const u16,
        lpstr_custom_filter: *mut u16,
        n_max_cust_filter: u32,
        n_filter_index: u32,
        lpstr_file: *mut u16,
        n_max_file: u32,
        lpstr_file_title: *mut u16,
        n_max_file_title: u32,
        lpstr_initial_dir: *const u16,
        lpstr_title: *const u16,
        flags: u32,
        n_file_offset: u16,
        n_file_extension: u16,
        lpstr_def_ext: *const u16,
        l_cust_data: isize,
        lpfn_hook: isize,
        lp_template_name: *const u16,
        pv_reserved: *mut core::ffi::c_void,
        dw_reserved: u32,
        flags_ex: u32,
    }

    #[repr(C)]
    struct POINT {
        x: i32,
        y: i32,
    }

    #[link(name = "comdlg32")]
    extern "system" {
        fn GetOpenFileNameW(lpofn: *mut OPENFILENAMEW) -> i32;
    }

    #[link(name = "user32")]
    extern "system" {
        fn FindWindowW(lp_class_name: *const u16, lp_window_name: *const u16) -> isize;
        fn SetWindowPos(
            hwnd: isize,
            hwnd_insert_after: isize,
            x: i32,
            y: i32,
            cx: i32,
            cy: i32,
            u_flags: u32,
        ) -> i32;
        fn SetForegroundWindow(hwnd: isize) -> i32;
        fn GetAsyncKeyState(v_key: i32) -> i16;
        fn GetCursorPos(lp_point: *mut POINT) -> i32;
        fn GetDC(hwnd: *mut core::ffi::c_void) -> *mut core::ffi::c_void;
        fn ReleaseDC(hwnd: *mut core::ffi::c_void, hdc: *mut core::ffi::c_void) -> i32;
    }

    #[link(name = "gdi32")]
    extern "system" {
        fn GetPixel(hdc: *mut core::ffi::c_void, x: i32, y: i32) -> u32;
    }

    pub fn open_file_dialog(title: &str, filter_with_nulls: &str) -> Option<PathBuf> {
        unsafe {
            let filter_utf16: Vec<u16> = filter_with_nulls.encode_utf16().collect();
            let title_utf16: Vec<u16> = title.encode_utf16().chain(std::iter::once(0)).collect();
            let mut file_buf = vec![0u16; 1024];

            const OFN_PATHMUSTEXIST: u32 = 0x0000_0800;
            const OFN_FILEMUSTEXIST: u32 = 0x0000_1000;
            const OFN_NOCHANGEDIR: u32 = 0x0000_0008;
            const OFN_EXPLORER: u32 = 0x0008_0000;

            let mut ofn: OPENFILENAMEW = std::mem::zeroed();
            ofn.l_struct_size = std::mem::size_of::<OPENFILENAMEW>() as u32;
            ofn.lpstr_filter = filter_utf16.as_ptr();
            ofn.n_filter_index = 1;
            ofn.lpstr_file = file_buf.as_mut_ptr();
            ofn.n_max_file = file_buf.len() as u32;
            ofn.lpstr_title = title_utf16.as_ptr();
            ofn.flags = OFN_PATHMUSTEXIST | OFN_FILEMUSTEXIST | OFN_NOCHANGEDIR | OFN_EXPLORER;

            if GetOpenFileNameW(&mut ofn) != 0 {
                let end = file_buf
                    .iter()
                    .position(|&c| c == 0)
                    .unwrap_or(file_buf.len());
                if end > 0 {
                    let path_str = String::from_utf16_lossy(&file_buf[..end]);
                    return Some(PathBuf::from(path_str));
                }
            }
            None
        }
    }

    pub fn open_multi_file_dialog(title: &str, filter_with_nulls: &str) -> Vec<PathBuf> {
        unsafe {
            let filter_utf16: Vec<u16> = filter_with_nulls.encode_utf16().collect();
            let title_utf16: Vec<u16> = title.encode_utf16().chain(std::iter::once(0)).collect();
            let mut file_buf = vec![0u16; 32768];

            const OFN_ALLOWMULTISELECT: u32 = 0x0000_0200;
            const OFN_PATHMUSTEXIST: u32 = 0x0000_0800;
            const OFN_FILEMUSTEXIST: u32 = 0x0000_1000;
            const OFN_NOCHANGEDIR: u32 = 0x0000_0008;
            const OFN_EXPLORER: u32 = 0x0008_0000;

            let mut ofn: OPENFILENAMEW = std::mem::zeroed();
            ofn.l_struct_size = std::mem::size_of::<OPENFILENAMEW>() as u32;
            ofn.lpstr_filter = filter_utf16.as_ptr();
            ofn.n_filter_index = 1;
            ofn.lpstr_file = file_buf.as_mut_ptr();
            ofn.n_max_file = file_buf.len() as u32;
            ofn.lpstr_title = title_utf16.as_ptr();
            ofn.flags = OFN_ALLOWMULTISELECT
                | OFN_PATHMUSTEXIST
                | OFN_FILEMUSTEXIST
                | OFN_NOCHANGEDIR
                | OFN_EXPLORER;

            let mut results = Vec::new();
            if GetOpenFileNameW(&mut ofn) != 0 {
                // Parse double-null-terminated UTF-16 string list
                let mut parts: Vec<String> = Vec::new();
                let mut start = 0usize;
                while start < file_buf.len() {
                    let rel_end = file_buf[start..]
                        .iter()
                        .position(|&c| c == 0)
                        .unwrap_or(0);
                    if rel_end == 0 {
                        break;
                    }
                    let s = String::from_utf16_lossy(&file_buf[start..start + rel_end]);
                    parts.push(s);
                    start += rel_end + 1;
                }

                if parts.len() == 1 {
                    results.push(PathBuf::from(&parts[0]));
                } else if parts.len() > 1 {
                    let base_dir = PathBuf::from(&parts[0]);
                    for file_name in &parts[1..] {
                        results.push(base_dir.join(file_name));
                    }
                }
            }
            results
        }
    }

    pub fn snap_window_to_monitor_rect(
        window_title: &str,
        left: i32,
        top: i32,
        width: i32,
        height: i32,
        bring_to_front: bool,
    ) -> bool {
        unsafe {
            let title_utf16: Vec<u16> = window_title
                .encode_utf16()
                .chain(std::iter::once(0))
                .collect();
            let hwnd = FindWindowW(std::ptr::null(), title_utf16.as_ptr());
            if hwnd != 0 {
                const HWND_TOPMOST: isize = -1;
                const SWP_SHOWWINDOW: u32 = 0x0040;
                const SWP_FRAMECHANGED: u32 = 0x0020;
                let _ = SetWindowPos(
                    hwnd,
                    HWND_TOPMOST,
                    left,
                    top,
                    width,
                    height,
                    SWP_SHOWWINDOW | SWP_FRAMECHANGED,
                );
                if bring_to_front {
                    let _ = SetForegroundWindow(hwnd);
                }
                return true;
            }
            false
        }
    }

    pub fn is_escape_pressed_global() -> bool {
        unsafe {
            const VK_ESCAPE: i32 = 0x1B;
            (GetAsyncKeyState(VK_ESCAPE) as u16 & 0x8000) != 0
        }
    }

    pub fn sample_screen_pixel_at_cursor() -> Option<[u8; 3]> {
        unsafe {
            let mut pt = POINT { x: 0, y: 0 };
            if GetCursorPos(&mut pt) == 0 {
                return None;
            }
            let hdc = GetDC(core::ptr::null_mut());
            if hdc.is_null() {
                return None;
            }
            let cr = GetPixel(hdc, pt.x, pt.y);
            ReleaseDC(core::ptr::null_mut(), hdc);

            if cr == 0xFFFF_FFFF {
                // CLR_INVALID
                return None;
            }

            // COLORREF is 0x00bbggrr
            let r = (cr & 0xFF) as u8;
            let g = ((cr >> 8) & 0xFF) as u8;
            let b = ((cr >> 16) & 0xFF) as u8;
            Some([r, g, b])
        }
    }
}

/// Samples the exact RGB pixel color under the mouse cursor across any monitor or window
pub fn sample_screen_pixel_at_cursor() -> Option<[u8; 3]> {
    #[cfg(target_os = "windows")]
    {
        win32_file_dialog::sample_screen_pixel_at_cursor()
    }
    #[cfg(not(target_os = "windows"))]
    {
        None
    }
}

/// Snaps a native window (by title) onto the exact physical pixel bounds of a monitor
pub fn snap_window_to_monitor_rect(
    window_title: &str,
    left: i32,
    top: i32,
    width: i32,
    height: i32,
    bring_to_front: bool,
) -> bool {
    #[cfg(target_os = "windows")]
    {
        win32_file_dialog::snap_window_to_monitor_rect(window_title, left, top, width, height, bring_to_front)
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = (window_title, left, top, width, height, bring_to_front);
        false
    }
}

/// Checks if the Escape key is currently pressed at the OS level
pub fn is_escape_pressed_global() -> bool {
    #[cfg(target_os = "windows")]
    {
        win32_file_dialog::is_escape_pressed_global()
    }
    #[cfg(not(target_os = "windows"))]
    {
        false
    }
}

pub fn save_program_screenshot(
    output_dir: &Path,
    scene_name: &str,
    w: u32,
    h: u32,
) -> anyhow::Result<std::path::PathBuf> {
    if !output_dir.exists() {
        std::fs::create_dir_all(output_dir)?;
    }
    let timestamp = chrono::Local::now().format("%Y-%m-%d_%H-%M-%S").to_string();
    let safe_scene = scene_name.replace(' ', "_").replace(['/', '\\', ':', '*', '?', '"', '<', '>', '|'], "");
    let file_name = format!("Screenshot_{}_{}_{}x{}.png", safe_scene, timestamp, w, h);
    let target_path = output_dir.join(&file_name);

    // Save a valid transparent/composition test PNG file to output directory
    let mut img_buf = image::RgbaImage::new(w.max(640), h.max(360));
    for (x, y, pixel) in img_buf.enumerate_pixels_mut() {
        let r = ((x * 255) / w.max(1)) as u8;
        let g = ((y * 255) / h.max(1)) as u8;
        let b = 180;
        *pixel = image::Rgba([r / 4 + 18, g / 4 + 22, b / 3 + 30, 255]);
    }
    img_buf.save(&target_path)?;
    Ok(target_path)
}

pub fn target_os_summary() -> &'static str {
    if cfg!(target_os = "windows") {
        "Windows 10/11 64-bit (WGC + WASAPI Target)"
    } else {
        "Cross-Platform Host"
    }
}

/// Applies the embedded Win32 `.ico` resource (ID 1) directly to all top-level windows
/// owned by the current process (`WM_SETICON` + `SetClassLongPtrW` for both `ICON_BIG`
/// and `ICON_SMALL`) so the Windows taskbar and Alt-Tab switcher always display the crisp
/// NEXORA Studio icon.
pub fn apply_native_window_icon() {
    #[cfg(target_os = "windows")]
    unsafe {
        use core::ffi::c_void;

        const IMAGE_ICON: u32 = 1;
        const LR_DEFAULTCOLOR: u32 = 0x0000;
        const LR_SHARED: u32 = 0x8000;
        const WM_SETICON: u32 = 0x0080;
        const ICON_SMALL: usize = 0;
        const ICON_BIG: usize = 1;
        const GCLP_HICON: i32 = -14;
        const GCLP_HICONSM: i32 = -34;

        #[link(name = "kernel32")]
        extern "system" {
            fn GetModuleHandleW(lp_module_name: *const u16) -> *mut c_void;
            fn GetCurrentProcessId() -> u32;
        }
        #[link(name = "user32")]
        extern "system" {
            fn LoadImageW(
                h_inst: *mut c_void,
                name: *const u16,
                type_: u32,
                cx: i32,
                cy: i32,
                fu_load: u32,
            ) -> *mut c_void;
            fn SendMessageW(hwnd: *mut c_void, msg: u32, wparam: usize, lparam: isize) -> isize;
            fn SetClassLongPtrW(hwnd: *mut c_void, index: i32, new_long: isize) -> isize;
            fn EnumWindows(
                lp_enum_func: unsafe extern "system" fn(*mut c_void, isize) -> i32,
                l_param: isize,
            ) -> i32;
            fn GetWindowThreadProcessId(hwnd: *mut c_void, lpdw_process_id: *mut u32) -> u32;
        }

        struct IconHandles {
            pid: u32,
            big: isize,
            small: isize,
        }

        unsafe extern "system" fn enum_proc(hwnd: *mut c_void, lparam: isize) -> i32 {
            let data = &*(lparam as *const IconHandles);
            let mut win_pid = 0u32;
            GetWindowThreadProcessId(hwnd, &mut win_pid);
            if win_pid == data.pid {
                if data.big != 0 {
                    SetClassLongPtrW(hwnd, GCLP_HICON, data.big);
                    SendMessageW(hwnd, WM_SETICON, ICON_BIG, data.big);
                }
                if data.small != 0 {
                    SetClassLongPtrW(hwnd, GCLP_HICONSM, data.small);
                    SendMessageW(hwnd, WM_SETICON, ICON_SMALL, data.small);
                }
            }
            1
        }

        let h_inst = GetModuleHandleW(core::ptr::null());
        let res_id_1 = 1usize as *const u16;
        let h_big = LoadImageW(h_inst, res_id_1, IMAGE_ICON, 48, 48, LR_DEFAULTCOLOR | LR_SHARED);
        let h_small = LoadImageW(h_inst, res_id_1, IMAGE_ICON, 16, 16, LR_DEFAULTCOLOR | LR_SHARED);
        if h_big.is_null() && h_small.is_null() {
            return;
        }

        let handles = IconHandles {
            pid: GetCurrentProcessId(),
            big: h_big as isize,
            small: h_small as isize,
        };
        EnumWindows(enum_proc, &handles as *const IconHandles as isize);
    }
}

