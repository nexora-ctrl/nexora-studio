use crate::audio::bus::{SourceBusKind, SourceBusSpec};
use crate::audio::{AudioMixerState, SourceMeterRequest};
use crate::capture::{CaptureCatalog, CaptureRequestTarget, LiveCaptureEngine};
use crate::encoder::EncoderConfig;
use crate::media_library::MediaLibrary;
use crate::project::{NexoraProject, ProjectManager};
use crate::recording::RecordingController;
use crate::settings::{AppSettings, ScreenLayoutPreset};
use crate::studio::source::{SourceItem, SourceKind};
use crate::studio::StudioState;
use crate::ui::theme::{apply_studio_theme, ThemePalette};
use directories::ProjectDirs;
use std::collections::HashSet;
use std::hash::{Hash, Hasher};
use std::path::PathBuf;
use std::time::Duration;
use uuid::Uuid;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SettingsCategory {
    #[default]
    General,
    VideoOutput,
    HardwarePerformance,
    AudioMixer,
    Hotkeys,
    Update,
    About,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QuickScreenTemplate {
    FullScreenCamBottomRight,
    FullScreenCamBottomLeft,
    FullScreenCamTopRight,
    SideBySideSplit,
    FullScreenOnly,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PreviewDragMode {
    #[default]
    None,
    Move,
    ResizeTopLeft,
    ResizeTopRight,
    ResizeBottomLeft,
    ResizeBottomRight,
    ResizeTop,
    ResizeBottom,
    ResizeLeft,
    ResizeRight,
    CropTop,
    CropBottom,
    CropLeft,
    CropRight,
}

#[derive(Clone)]
pub struct UndoSnapshot {
    pub studio: StudioState,
    pub audio_mixer: AudioMixerState,
}

/// A pointer grab on a `Source` panel row, used for drag-and-drop reordering.
///
/// The list order *is* the Z-order (index 0 = front-most layer), so a drop is just a move of the
/// dragged source to a new slot. The same struct models the two phases: a press that may still
/// become a click (`source_press`) and a confirmed drag (`source_reorder_drag`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SourceDragGrab {
    /// Source currently held by the pointer.
    pub source_id: uuid::Uuid,
    /// Index the source held when the drag started (used to exclude it from the drop gap).
    pub from_index: usize,
    /// Pointer offset inside the row at press time, so the floating ghost keeps the grab point.
    pub grip_offset_y: f32,
}

/// A pointer grab on a `Scenes` panel card, used for drag-and-drop reordering.
///
/// Scenes are a flat, purely visual list (the LIVE / PREVIEW selection travels with the scene id,
/// not with its index), so a drop is just a move of the dragged scene to a new slot. Modelled like
/// [`SourceDragGrab`]: a press that may still become a click (`scene_press`) and a confirmed drag
/// (`scene_reorder_drag`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SceneDragGrab {
    /// Scene currently held by the pointer.
    pub scene_id: uuid::Uuid,
    /// Index the scene held when the drag started (used to exclude it from the drop gap).
    pub from_index: usize,
    /// Pointer offset inside the row/card at press time, so the floating ghost keeps the grab point.
    pub grip_offset_y: f32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectorTarget {
    pub is_program: bool,
    pub is_fullscreen: bool,
    pub label: String,
    pub left: i32,
    pub top: i32,
    pub width: u32,
    pub height: u32,
    pub snap_frames_remaining: u8,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum VirtualCameraOutputType {
    Program,
    Preview,
    Scene,
}

impl Default for VirtualCameraOutputType {
    fn default() -> Self {
        Self::Program
    }
}

impl VirtualCameraOutputType {
    pub fn label(&self) -> &'static str {
        match self {
            Self::Program => "Program (Default)",
            Self::Preview => "Preview",
            Self::Scene => "Scene",
        }
    }

    pub fn all() -> &'static [Self] {
        &[Self::Program, Self::Preview, Self::Scene]
    }
}

pub struct NexoraApp {
    pub settings: AppSettings,
    pub studio: StudioState,
    pub capture_catalog: CaptureCatalog,
    pub capture_engine: LiveCaptureEngine,
    pub audio_mixer: AudioMixerState,
    pub recording: RecordingController,
    pub encoder_config: EncoderConfig,
    pub project_manager: ProjectManager,
    pub media_library: MediaLibrary,
    pub show_settings_dialog: bool,
    pub settings_category: SettingsCategory,
    pub show_add_scene_dialog: bool,
    pub add_scene_name_buffer: String,
    pub show_rename_scene_dialog: bool,
    pub rename_scene_buffer: String,
    pub show_save_favorite_scene_dialog: bool,
    pub save_favorite_scene_target: Option<(Uuid, String)>,
    pub save_favorite_scene_name_buffer: String,
    pub show_source_properties_dialog: bool,
    pub show_source_filters_dialog: bool,
    /// OBS-style per-source **audio** filter chain modal (Gain / Noise Gate / Noise Suppression).
    pub show_audio_filters_dialog: bool,
    /// Filter kind queued by the context menu for the "add" dropdown of the audio filter modal.
    pub pending_audio_filter_kind: Option<crate::audio::filters::AudioFilterKind>,
    pub show_slideshow_manager_dialog: bool,
    pub show_rename_source_dialog: bool,
    pub rename_source_buffer: String,
    pub show_save_layout_dialog: bool,
    pub save_layout_name_buffer: String,
    pub show_add_source_dialog: bool,
    pub add_source_search: String,
    pub add_source_selected_type: crate::studio::source::AddSourceType,
    pub add_source_name_buffer: String,
    pub add_source_file_path: String,
    pub add_source_error_message: Option<String>,
    pub add_source_color_rgba: [u8; 4],
    pub add_source_text_content: String,
    pub add_source_browser_url: String,
    pub add_source_subtitle_api_key: String,
    pub add_source_subtitle_lang: String,
    pub add_source_open_properties: bool,
    pub eyedropper_active: bool,
    pub eyedropper_armed: bool,
    pub eyedropper_color: Option<[u8; 3]>,
    pub preview_canvas_rect: Option<egui::Rect>,
    pub program_canvas_rect: Option<egui::Rect>,
    pub show_projector_window: bool,
    pub projector_target_label: String,
    pub projector_target: Option<ProjectorTarget>,
    pub screenshot_notify: Option<(String, std::time::Instant)>,
    pub preview_drag_mode: PreviewDragMode,
    pub preview_crop_mode: bool,
    pub media_audio_engine: crate::platform::MediaAudioEngine,
    pub brand_icon_texture: Option<egui::TextureHandle>,
    pub initial_maximized_applied: bool,
    pub update_check_on_startup_done: bool,
    pub updater: std::sync::Arc<std::sync::Mutex<crate::platform::updater::UpdaterState>>,
    pub copied_source: Option<crate::studio::source::SourceItem>,
    /// Row pressed in the `Source` panel: still a click until the pointer moves far enough.
    pub source_press: Option<SourceDragGrab>,
    /// Active drag-and-drop reorder in the `Source` panel (`None` when no row is being dragged).
    pub source_reorder_drag: Option<SourceDragGrab>,
    /// Card pressed in the `Scenes` panel: still a click until the pointer moves far enough.
    pub scene_press: Option<SceneDragGrab>,
    /// Active drag-and-drop reorder in the `Scenes` panel (`None` when nothing is being dragged).
    pub scene_reorder_drag: Option<SceneDragGrab>,
    pub virtual_camera_active: bool,
    pub virtual_camera_service: Option<crate::virtual_camera::VirtualCameraService>,
    pub virtual_camera_output_type: VirtualCameraOutputType,
    pub virtual_camera_scene_id: Option<uuid::Uuid>,
    pub show_virtual_camera_dialog: bool,
    pub virtual_camera_dialog_draft_type: VirtualCameraOutputType,
    pub virtual_camera_dialog_draft_scene_id: Option<uuid::Uuid>,
    pub perf_monitor: crate::platform::perf::PerformanceMonitor,
    pub live_subtitle_service: crate::platform::subtitle::LiveSubtitleService,
    pub snap_guides_active: (bool, bool, bool, bool, bool, bool),
    pub drag_raw_pos: Option<(f32, f32)>,
    pub active_mp4_writer: Option<crate::encoder::Mp4RecordingWriter>,
    undo_stack: Vec<UndoSnapshot>,
    redo_stack: Vec<UndoSnapshot>,
    committed_snapshot: UndoSnapshot,
    committed_hash: u64,
    last_live_hash: u64,
    last_change_time: f64,
    last_autosave_hash: u64,
    last_autosave_check: f64,
    last_vcam_capture_time: f64,
    last_recording_capture_time: f64,
    /// Signature of the per-source audio bus list last handed to the encoder, so fader / device
    /// changes are forwarded exactly once and identical frames are skipped.
    last_source_bus_signature: String,
    /// Transient target ID when the user is rebinding a hotkey in Preferences -> Hotkeys
    pub hotkey_capture_target: Option<&'static str>,
}

impl NexoraApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        crate::ui::icons::install_tabler_icons(&cc.egui_ctx);
        crate::platform::apply_native_window_icon();
        crate::virtual_camera::ensure_nexora_virtual_cam_registered();
        let mut settings = AppSettings::load_or_default();
        apply_studio_theme(&cc.egui_ctx, settings.theme);

        let mut media_library = MediaLibrary::default();
        media_library.scan_directory(&settings.output_directory);

        let capture_catalog = CaptureCatalog::default();
        let mut studio = StudioState::default();
        let mut audio_mixer = AudioMixerState::default();
        let mut encoder_config = EncoderConfig::default();
        let mut project_manager = ProjectManager::new();

        // Try to restore the last saved studio session (scenes, sources, screen/camera layout, audio mixer)
        let snapshot_path = Self::default_project_snapshot_path();
        let loaded_from_disk = if let Ok(proj) = NexoraProject::load_from_file(&snapshot_path) {
            project_manager.project_name = proj.project_name;
            project_manager.current_project_path = Some(snapshot_path.clone());
            studio = proj.studio;
            audio_mixer = proj.audio_mixer;
            encoder_config = proj.encoder_config;
            true
        } else {
            false
        };

        Self::reconcile_sources_with_catalog(&mut studio, &capture_catalog, !loaded_from_disk);
        audio_mixer.refresh_devices_from_system();

        // Reconcile selected GPU / VGA adapter with detected system GPUs
        if !capture_catalog.gpus.is_empty() {
            if !settings.preferred_gpu_name.is_empty() {
                if let Some(matched) = capture_catalog
                    .gpus
                    .iter()
                    .find(|g| g.name.eq_ignore_ascii_case(&settings.preferred_gpu_name))
                {
                    settings.preferred_gpu_index = Some(matched.index);
                    settings.preferred_gpu_name = matched.name.clone();
                }
            }
            let idx_valid = settings
                .preferred_gpu_index
                .map(|idx| capture_catalog.gpus.iter().any(|g| g.index == idx))
                .unwrap_or(false);
            if !idx_valid {
                if let Some(first_gpu) = capture_catalog.gpus.first() {
                    settings.preferred_gpu_index = Some(first_gpu.index);
                    settings.preferred_gpu_name = first_gpu.name.clone();
                }
            } else if settings.preferred_gpu_name.is_empty() {
                if let Some(idx) = settings.preferred_gpu_index {
                    if let Some(g) = capture_catalog.gpus.iter().find(|g| g.index == idx) {
                        settings.preferred_gpu_name = g.name.clone();
                    }
                }
            }
        }

        // Ensure Default Studio Layout preset exists if user has no presets yet
        if settings.saved_layout_presets.is_empty() {
            settings.saved_layout_presets.push(ScreenLayoutPreset {
                name: "Default Studio Layout".to_string(),
                updated_at: chrono::Local::now().format("%Y-%m-%d %H:%M").to_string(),
                panels: settings.panels.clone(),
                dock_height: settings.dock_height,
                preview_fit_to_window: settings.preview_fit_to_window,
                preview_zoom: settings.preview_zoom,
                show_safe_margins: settings.show_safe_margins,
                snapping_enabled: settings.snapping_enabled,
                video_preset: settings.video_preset,
                bitrate_preset: settings.bitrate_preset,
                studio: studio.clone(),
                audio_mixer: audio_mixer.clone(),
            });
        }

        let brand_icon_texture =
            crate::ui::icons::decode_embedded_ico_rgba(48).map(|(w, h, rgba)| {
                let color_image =
                    egui::ColorImage::from_rgba_unmultiplied([w as usize, h as usize], &rgba);
                cc.egui_ctx.load_texture(
                    "nexora_brand_icon_ico",
                    color_image,
                    egui::TextureOptions::LINEAR,
                )
            });

        let initial_snapshot = UndoSnapshot {
            studio: studio.clone(),
            audio_mixer: audio_mixer.clone(),
        };

        let mut app = Self {
            settings,
            studio,
            capture_catalog,
            capture_engine: LiveCaptureEngine::new(),
            audio_mixer,
            recording: RecordingController::default(),
            encoder_config,
            project_manager,
            media_library,
            show_settings_dialog: false,
            settings_category: SettingsCategory::default(),
            show_add_scene_dialog: false,
            add_scene_name_buffer: String::new(),
            show_rename_scene_dialog: false,
            rename_scene_buffer: String::new(),
            show_save_favorite_scene_dialog: false,
            save_favorite_scene_target: None,
            save_favorite_scene_name_buffer: String::new(),
            show_source_properties_dialog: false,
            show_source_filters_dialog: false,
            show_audio_filters_dialog: false,
            pending_audio_filter_kind: None,
            show_slideshow_manager_dialog: false,
            show_rename_source_dialog: false,
            rename_source_buffer: String::new(),
            show_save_layout_dialog: false,
            save_layout_name_buffer: String::new(),
            show_add_source_dialog: false,
            add_source_search: String::new(),
            add_source_selected_type: crate::studio::source::AddSourceType::DisplayCapture,
            add_source_name_buffer: String::new(),
            add_source_file_path: String::new(),
            add_source_error_message: None,
            add_source_color_rgba: [37, 99, 235, 255],
            add_source_text_content: "NEXORA Studio Live".to_string(),
            add_source_browser_url: "https://obsproject.com/browser-source".to_string(),
            add_source_subtitle_api_key: String::new(),
            add_source_subtitle_lang: "id".to_string(),
            add_source_open_properties: false,
            eyedropper_active: false,
            eyedropper_armed: false,
            eyedropper_color: None,
            preview_canvas_rect: None,
            program_canvas_rect: None,
            show_projector_window: false,
            projector_target_label: String::new(),
            projector_target: None,
            screenshot_notify: None,
            preview_drag_mode: PreviewDragMode::None,
            preview_crop_mode: false,
            media_audio_engine: crate::platform::MediaAudioEngine::default(),
            brand_icon_texture,
            initial_maximized_applied: false,
            update_check_on_startup_done: false,
            updater: std::sync::Arc::new(std::sync::Mutex::new(crate::platform::updater::UpdaterState::default())),
            copied_source: None,
            source_press: None,
            source_reorder_drag: None,
            scene_press: None,
            scene_reorder_drag: None,
            virtual_camera_active: false,
            virtual_camera_service: None,
            virtual_camera_output_type: VirtualCameraOutputType::Program,
            virtual_camera_scene_id: None,
            show_virtual_camera_dialog: false,
            virtual_camera_dialog_draft_type: VirtualCameraOutputType::Program,
            virtual_camera_dialog_draft_scene_id: None,
            perf_monitor: crate::platform::perf::PerformanceMonitor::new(),
            live_subtitle_service: crate::platform::subtitle::LiveSubtitleService::new(),
            snap_guides_active: (false, false, false, false, false, false),
            drag_raw_pos: None,
            active_mp4_writer: None,
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
            committed_snapshot: initial_snapshot,
            committed_hash: 0,
            last_live_hash: 0,
            last_change_time: 0.0,
            last_autosave_hash: 0,
            last_autosave_check: 0.0,
            last_vcam_capture_time: 0.0,
            last_recording_capture_time: 0.0,
            last_source_bus_signature: String::new(),
            hotkey_capture_target: None,
        };

        if loaded_from_disk {
            app.recording.last_message =
                "Restored last saved Screen, Layout & Studio settings".to_string();
        } else {
            app.save_all_state();
        }
        let u_hash = app.compute_undoable_hash();
        app.committed_hash = u_hash;
        app.last_live_hash = u_hash;
        app.last_autosave_hash = app.compute_state_hash();
        app
    }

    /// Reconciles saved or default sources with live connected monitors, windows, and cameras
    pub fn reconcile_sources_with_catalog(
        studio: &mut StudioState,
        capture_catalog: &CaptureCatalog,
        is_fresh_default: bool,
    ) {
        let primary_disp = capture_catalog.displays.first();
        let first_win = capture_catalog.windows.first();
        let first_cam = capture_catalog
            .cameras
            .iter()
            .find(|c| c.is_online)
            .or_else(|| capture_catalog.cameras.first());

        for scene in &mut studio.scenes {
            for src in &mut scene.sources {
                match &mut src.kind {
                    SourceKind::DisplayCapture {
                        monitor_id,
                        monitor_name,
                        resolution,
                        ..
                    } => {
                        if let Some(matched) = capture_catalog.find_display(monitor_id).or_else(|| {
                            capture_catalog
                                .displays
                                .iter()
                                .find(|d| d.name == *monitor_name)
                        }) {
                            *monitor_id = matched.id.clone();
                            *monitor_name = matched.name.clone();
                            *resolution = (matched.width, matched.height);
                        } else if let Some(primary) = primary_disp {
                            *monitor_id = primary.id.clone();
                            *monitor_name = primary.name.clone();
                            *resolution = (primary.width, primary.height);
                        }
                    }
                    SourceKind::WindowCapture {
                        window_hwnd,
                        window_title,
                        executable_name,
                        ..
                    } => {
                        let hwnd_alive = capture_catalog
                            .windows
                            .iter()
                            .any(|w| w.hwnd == *window_hwnd);
                        if !hwnd_alive {
                            // Try matching by executable + title, or by executable name alone
                            let matched = capture_catalog
                                .windows
                                .iter()
                                .find(|w| {
                                    w.executable.eq_ignore_ascii_case(executable_name)
                                        && w.title == *window_title
                                })
                                .or_else(|| {
                                    capture_catalog
                                        .windows
                                        .iter()
                                        .find(|w| w.executable.eq_ignore_ascii_case(executable_name))
                                });

                            if let Some(w) = matched {
                                *window_hwnd = w.hwnd;
                                *window_title = w.title.clone();
                                *executable_name = w.executable.clone();
                            } else if is_fresh_default {
                                if let Some(w) = first_win {
                                    *window_hwnd = w.hwnd;
                                    *window_title = w.title.clone();
                                    *executable_name = w.executable.clone();
                                }
                            }
                        }
                    }
                    SourceKind::WebcamDevice {
                        device_id,
                        device_name,
                        ..
                    } => {
                        let matched = capture_catalog
                            .cameras
                            .iter()
                            .find(|c| c.id == *device_id)
                            .or_else(|| {
                                capture_catalog
                                    .cameras
                                    .iter()
                                    .find(|c| c.name == *device_name)
                            });
                        if let Some(cam) = matched {
                            *device_id = cam.id.clone();
                            *device_name = cam.name.clone();
                        } else if let Some(cam) = first_cam {
                            *device_id = cam.id.clone();
                            *device_name = cam.name.clone();
                        }
                    }
                    _ => {}
                }
            }
        }

        if let Some(prog_scene) = studio
            .scenes
            .iter()
            .find(|s| s.id == studio.program_scene_id)
            .cloned()
        {
            studio.program_scene_snapshot = prog_scene;
        } else {
            studio.program_scene_snapshot = studio.preview_scene().clone();
        }
    }

    pub fn sync_active_capture_requests(&mut self) {
        // Auto-extract & cache PowerPoint and PDF slides if any source was saved/loaded with empty slides
        for scene in &mut self.studio.scenes {
            for src in &mut scene.sources {
                match &mut src.kind {
                    SourceKind::PowerPointSource { file_path, window_hwnd, slides, slide_count, load_attempted, .. } => {
                        if *window_hwnd == 0 && slides.is_empty() && !file_path.trim().is_empty() && !*load_attempted {
                            *load_attempted = true;
                            let exported = crate::platform::get_or_export_ppt_slides(file_path);
                            if !exported.is_empty() {
                                *slide_count = exported.len();
                                *slides = exported;
                            }
                        }
                    }
                    SourceKind::PdfSource { file_path, pages, page_count, load_attempted, .. } => {
                        if pages.is_empty() && !file_path.trim().is_empty() && !*load_attempted {
                            *load_attempted = true;
                            let exported = crate::platform::get_or_export_pdf_pages(file_path);
                            if !exported.is_empty() {
                                *page_count = exported.len();
                                *pages = exported;
                            }
                        }
                    }
                    _ => {}
                }
            }
        }

        let mut set = HashSet::new();
        let mut audio_specs = Vec::new();
        let mut seen_audio_keys = HashSet::new();

        // Collect active video/image capture targets from both Preview and Program,
        // but ONLY output Media Source audio when the source is active & visible in PROGRAM!
        for (is_program_scene, scene) in [
            (true, self.studio.program_scene()),
            (false, self.studio.preview_scene()),
        ] {
            for src in &scene.sources {
                if !src.visible {
                    continue;
                }
                match &src.kind {
                    SourceKind::DisplayCapture {
                        monitor_id,
                        capture_cursor,
                        ..
                    } => {
                        if let Some(disp) = self.capture_catalog.find_display(monitor_id) {
                            set.insert(CaptureRequestTarget::Display {
                                monitor_id: disp.id.clone(),
                                left: disp.left,
                                top: disp.top,
                                width: disp.width,
                                height: disp.height,
                                capture_cursor: *capture_cursor,
                            });
                        }
                    }
                    SourceKind::WindowCapture {
                        window_hwnd,
                        capture_cursor,
                        ..
                    }
                    | SourceKind::GameCapture {
                        window_hwnd,
                        capture_cursor,
                        ..
                    } => {
                        if *window_hwnd != 0 {
                            set.insert(CaptureRequestTarget::Window {
                                hwnd: *window_hwnd,
                                capture_cursor: *capture_cursor,
                            });
                        }
                    }
                    SourceKind::WebcamDevice {
                        device_id,
                        resolution,
                        ..
                    } => {
                        set.insert(CaptureRequestTarget::Camera {
                            device_id: device_id.clone(),
                            resolution: *resolution,
                        });
                    }
                    SourceKind::MediaSource {
                        file_path,
                        loop_playback,
                        use_hardware_decoding,
                        is_playing,
                        volume,
                        muted,
                        restart_nonce,
                        ..
                    } => {
                        if !file_path.trim().is_empty() {
                            if !SourceKind::is_audio_only_media(file_path) {
                                let (max_w, max_h) = self.settings.media_decode_scale.max_dimensions();
                                set.insert(CaptureRequestTarget::MediaFile {
                                    file_path: file_path.clone(),
                                    loop_playback: *loop_playback,
                                    is_playing: *is_playing,
                                    use_hardware_decoding: *use_hardware_decoding,
                                    gpu_index: self.settings.preferred_gpu_index.unwrap_or(0),
                                    max_decode_width: max_w,
                                    max_decode_height: max_h,
                                    restart_nonce: *restart_nonce,
                                });
                            }
                            if is_program_scene {
                                let id_key = format!("nx_med_{}", src.id.simple());
                                if seen_audio_keys.insert(id_key.clone()) {
                                    audio_specs.push(crate::platform::ActiveMediaAudioSpec {
                                        id_key,
                                        file_path: file_path.clone(),
                                        loop_playback: *loop_playback,
                                        is_playing: *is_playing,
                                        volume: *volume,
                                        muted: *muted,
                                        restart_nonce: *restart_nonce,
                                    });
                                }
                            }
                        }
                    }
                    SourceKind::ImageSource { file_path, .. } => {
                        if !file_path.trim().is_empty() {
                            set.insert(CaptureRequestTarget::ImageFile {
                                file_path: file_path.clone(),
                            });
                        }
                    }
                    SourceKind::ImageSlideShow { files, .. } => {
                        for f in files {
                            if !f.trim().is_empty() {
                                set.insert(CaptureRequestTarget::ImageFile {
                                    file_path: f.clone(),
                                });
                            }
                        }
                    }
                    SourceKind::PowerPointSource {
                        file_path: _,
                        window_hwnd,
                        slides,
                        slide_index,
                        ..
                    } => {
                        if *window_hwnd != 0 {
                            set.insert(CaptureRequestTarget::Window {
                                hwnd: *window_hwnd,
                                capture_cursor: true,
                            });
                        } else if let Some(cur_slide) = slides.get(*slide_index) {
                            set.insert(CaptureRequestTarget::ImageFile {
                                file_path: cur_slide.clone(),
                            });
                        }
                    }
                    SourceKind::PdfSource {
                        file_path,
                        pages,
                        page_index,
                        ..
                    } => {
                        let cur_page = if let Some(p) = pages.get(*page_index) {
                            if std::path::Path::new(p).exists() {
                                Some(p.clone())
                            } else {
                                crate::platform::ensure_pdf_page_rendered(file_path, *page_index)
                            }
                        } else {
                            crate::platform::ensure_pdf_page_rendered(file_path, *page_index)
                        };
                        if let Some(target_file) = cur_page {
                            set.insert(CaptureRequestTarget::ImageFile {
                                file_path: target_file,
                            });
                        }
                    }
                    _ => {}
                }
            }
        }
        // Screen & window capture are bounded by the active video preset: they must never
        // produce more pixels than the encoder stores, and they run at the preset's frame rate.
        // Pushing the limits before the request list keeps both in sync within the same frame.
        let (out_w, out_h) = self.settings.video_preset.dimensions();
        self.capture_engine
            .set_capture_limits((out_w, out_h), self.settings.video_preset.fps());
        self.capture_engine
            .set_active_requests(set.into_iter().collect());
        self.media_audio_engine.sync_active_media(&audio_specs);

        // Sync Live Subtitle background service with active scene/source settings
        let mut sub_cfg: Option<crate::platform::subtitle::SubtitleConfig> = None;
        for scene in &self.studio.scenes {
            for src in &scene.sources {
                if let SourceKind::LiveSubtitle {
                    groq_api_key,
                    language,
                    is_active,
                    ..
                } = &src.kind
                {
                    if *is_active && !groq_api_key.trim().is_empty() {
                        sub_cfg = Some(crate::platform::subtitle::SubtitleConfig {
                            api_key: groq_api_key.trim().to_string(),
                            language: language.clone(),
                            is_active: true,
                        });
                        break;
                    }
                }
            }
            if sub_cfg.is_some() {
                break;
            }
        }
        crate::platform::subtitle::update_live_subtitle_config(sub_cfg);
    }

    /// Collects every audio-capable source that should reach the recording mixer as its own
    /// independent bus (OBS-style per-source audio).
    ///
    /// Rules mirrored from the rest of the studio:
    /// * Only sources present in **Preview** or **Program** are considered.
    /// * A source counts as *live* only when it is in the Program scene and `visible`; audio from
    ///   a Preview-only source stays silent until the user transitions it (same rule MediaSource
    ///   playback already follows).
    /// * Hidden sources produce a silenced bus rather than no bus, so flipping `visible` back on
    ///   does not restart the device.
    /// * Duplicates (the same source id reachable from both scenes) are emitted once.
    pub fn collect_source_audio_buses(&self) -> Vec<SourceBusSpec> {
        use std::collections::HashSet;

        let program_id = self.studio.program_scene_id;
        let preview_id = self.studio.preview_scene_id;

        let mut specs: Vec<SourceBusSpec> = Vec::new();
        let mut seen: HashSet<uuid::Uuid> = HashSet::new();

        for scene in &self.studio.scenes {
            let is_program = scene.id == program_id;
            if !is_program && scene.id != preview_id {
                continue;
            }

            for src in &scene.sources {
                if !seen.insert(src.id) {
                    continue;
                }

                let (kind, device_name, volume, muted) = match &src.kind {
                    SourceKind::AudioInputCapture {
                        device_name,
                        volume,
                        muted,
                    } => (
                        SourceBusKind::CaptureInput,
                        device_name.clone(),
                        *volume,
                        *muted,
                    ),
                    SourceKind::AudioOutputCapture {
                        device_name,
                        volume,
                        muted,
                    } => (
                        SourceBusKind::RenderLoopback,
                        device_name.clone(),
                        *volume,
                        *muted,
                    ),
                    SourceKind::ApplicationAudioCapture {
                        executable_name,
                        volume,
                        muted,
                        ..
                    } => {
                        let pid = crate::audio::endpoints::find_pid_for_executable(executable_name)
                            .unwrap_or(0);
                        (
                            SourceBusKind::ProcessLoopback { pid },
                            executable_name.clone(),
                            *volume,
                            *muted,
                        )
                    }
                    _ => continue,
                };

                // Audio only leaves a source once it is live on Program (Preview is standby).
                let live = is_program && src.visible;
                let has_device = !device_name.trim().is_empty();

                specs.push(SourceBusSpec {
                    bus_id: Self::source_bus_id(src.id),
                    label: src.name.clone(),
                    kind,
                    device_name,
                    volume,
                    muted,
                    enabled: live && has_device,
                    // Filters are resolved once here so the encoder never has to walk the chain
                    // again: bypassed entries are dropped and the rest keep their configured order.
                    filters: src
                        .audio_filters
                        .iter()
                        .filter(|f| f.enabled)
                        .cloned()
                        .collect(),
                });
            }
        }

        specs
    }

    /// Stable per-source bus id used to correlate a mixer row with the encoder bus.
    pub fn source_bus_id(source_id: uuid::Uuid) -> String {
        format!("nx_src_{}", source_id.simple())
    }

    /// Describes every per-source bus that needs a live meter this frame.
    ///
    /// The meter intentionally reads the **input** level rather than the recorded level, so a
    /// source sitting in Preview still shows a live signal and the user can verify the device
    /// before transitioning it. Whether the audio actually reaches the recording is communicated
    /// separately by the `PGM` / `PRV` badge and the MUTE state.
    pub fn build_source_meter_requests(&self) -> Vec<crate::audio::SourceMeterRequest> {
        self.collect_source_audio_buses()
            .into_iter()
            .map(|s| crate::audio::SourceMeterRequest {
                gain: if s.muted {
                    0.0
                } else {
                    s.volume.clamp(0.0, 1.5)
                },
                bus_id: s.bus_id,
                is_loopback: !s.kind.is_input(),
                device_name: s.device_name,
                is_input: s.kind.is_input(),
            })
            .collect()
    }

    pub fn new_project(&mut self) {
        self.studio = StudioState::default();
        Self::reconcile_sources_with_catalog(&mut self.studio, &self.capture_catalog, true);
        self.audio_mixer = AudioMixerState::default();
        self.project_manager.project_name = "Untitled Studio Project".to_string();
        self.save_all_state();
        self.recording.last_message = "Created new Studio project (Auto-saved)".to_string();
    }

    /// Advances or rewinds the active presentation slide by delta (+1 = next, -1 = prev).
    /// Priority order:
    /// 1. Program Output (LIVE) if it contains a PowerPoint or PDF presentation.
    /// 2. Active Preview scene if Program has no presentation.
    /// 3. Any scene in the project containing PPT or PDF (allows advancing slides even while switching/previewing other scenes).
    /// All instances of the presentation are automatically synchronized across Program, Preview, and all scenes.
    pub fn advance_source_slide(&mut self, target_source_id: Option<uuid::Uuid>, delta: i32) -> bool {
        let mut pres_info: Option<(uuid::Uuid, String, usize, usize, bool)> = None;

        // A. If a specific source ID was targeted (e.g. from dock row buttons)
        if let Some(target_id) = target_source_id {
            for src in &self.studio.program_scene_snapshot.sources {
                if src.id == target_id {
                    match &src.kind {
                        SourceKind::PowerPointSource { file_path, slide_index, slide_count, slides, .. } => {
                            let total = if *slide_count > 0 { *slide_count } else { slides.len() };
                            if total > 0 {
                                pres_info = Some((src.id, file_path.clone(), *slide_index, total, true));
                                break;
                            }
                        }
                        SourceKind::PdfSource { file_path, page_index, page_count, pages, .. } => {
                            let total = if *page_count > 0 { *page_count } else { pages.len() };
                            if total > 0 {
                                pres_info = Some((src.id, file_path.clone(), *page_index, total, false));
                                break;
                            }
                        }
                        _ => {}
                    }
                }
            }
            if pres_info.is_none() {
                for scene in &self.studio.scenes {
                    for src in &scene.sources {
                        if src.id == target_id {
                            match &src.kind {
                                SourceKind::PowerPointSource { file_path, slide_index, slide_count, slides, .. } => {
                                    let total = if *slide_count > 0 { *slide_count } else { slides.len() };
                                    if total > 0 {
                                        pres_info = Some((src.id, file_path.clone(), *slide_index, total, true));
                                        break;
                                    }
                                }
                                SourceKind::PdfSource { file_path, page_index, page_count, pages, .. } => {
                                    let total = if *page_count > 0 { *page_count } else { pages.len() };
                                    if total > 0 {
                                        pres_info = Some((src.id, file_path.clone(), *page_index, total, false));
                                        break;
                                    }
                                }
                                _ => {}
                            }
                        }
                    }
                    if pres_info.is_some() {
                        break;
                    }
                }
            }
        }

        // B. If no target ID or not found, search with priority on VISIBLE presentations
        if pres_info.is_none() {
            let check_src = |src: &crate::studio::source::SourceItem| -> Option<(uuid::Uuid, String, usize, usize, bool)> {
                match &src.kind {
                    SourceKind::PowerPointSource { file_path, slide_index, slide_count, slides, .. } => {
                        let total = if *slide_count > 0 { *slide_count } else { slides.len() };
                        if total > 0 {
                            return Some((src.id, file_path.clone(), *slide_index, total, true));
                        }
                    }
                    SourceKind::PdfSource { file_path, page_index, page_count, pages, .. } => {
                        let total = if *page_count > 0 { *page_count } else { pages.len() };
                        if total > 0 {
                            return Some((src.id, file_path.clone(), *page_index, total, false));
                        }
                    }
                    _ => {}
                }
                None
            };

            // 1. Visible presentation in Program Output
            for src in &self.studio.program_scene_snapshot.sources {
                if src.visible {
                    if let Some(info) = check_src(src) {
                        pres_info = Some(info);
                        break;
                    }
                }
            }

            // 2. Visible presentation in Preview scene
            if pres_info.is_none() {
                for src in &self.studio.preview_scene().sources {
                    if src.visible {
                        if let Some(info) = check_src(src) {
                            pres_info = Some(info);
                            break;
                        }
                    }
                }
            }

            // 3. Visible presentation anywhere in project
            if pres_info.is_none() {
                'outer_vis: for scene in &self.studio.scenes {
                    for src in &scene.sources {
                        if src.visible {
                            if let Some(info) = check_src(src) {
                                pres_info = Some(info);
                                break 'outer_vis;
                            }
                        }
                    }
                }
            }

            // 4. Fallback: Any presentation (even if hidden)
            if pres_info.is_none() {
                for src in &self.studio.program_scene_snapshot.sources {
                    if let Some(info) = check_src(src) {
                        pres_info = Some(info);
                        break;
                    }
                }
            }
            if pres_info.is_none() {
                for src in &self.studio.preview_scene().sources {
                    if let Some(info) = check_src(src) {
                        pres_info = Some(info);
                        break;
                    }
                }
            }
            if pres_info.is_none() {
                'outer_any: for scene in &self.studio.scenes {
                    for src in &scene.sources {
                        if let Some(info) = check_src(src) {
                            pres_info = Some(info);
                            break 'outer_any;
                        }
                    }
                }
            }
        }

        let Some((target_id, target_file_path, cur_idx, total, is_ppt)) = pres_info else {
            return false;
        };

        let new_idx = if delta > 0 {
            (cur_idx + (delta as usize)).min(total.saturating_sub(1))
        } else {
            cur_idx.saturating_sub((-delta) as usize)
        };

        if new_idx == cur_idx {
            return false;
        }

        let mut changed = false;

        // Ensure PDF page is rendered immediately
        let rendered_pdf_path = if !is_ppt && !target_file_path.is_empty() {
            crate::platform::ensure_pdf_page_rendered(&target_file_path, new_idx)
        } else {
            None
        };

        // 1. Update matching source in Program Output (LIVE)
        for src in &mut self.studio.program_scene_snapshot.sources {
            let matches_src = src.id == target_id || match &src.kind {
                SourceKind::PowerPointSource { file_path, .. } => is_ppt && !file_path.is_empty() && file_path == &target_file_path,
                SourceKind::PdfSource { file_path, .. } => !is_ppt && !file_path.is_empty() && file_path == &target_file_path,
                _ => false,
            };
            if matches_src {
                if let SourceKind::PowerPointSource { slide_index, .. } = &mut src.kind {
                    *slide_index = new_idx;
                    changed = true;
                } else if let SourceKind::PdfSource { page_index, pages, .. } = &mut src.kind {
                    *page_index = new_idx;
                    if let Some(ref r_path) = rendered_pdf_path {
                        if new_idx >= pages.len() {
                            pages.resize(new_idx + 1, String::new());
                        }
                        pages[new_idx] = r_path.clone();
                    }
                    changed = true;
                }
            }
        }

        // 2. Synchronize across all scenes (Preview & saved project)
        for scene in &mut self.studio.scenes {
            for src in &mut scene.sources {
                let matches_src = src.id == target_id || match &src.kind {
                    SourceKind::PowerPointSource { file_path, .. } => is_ppt && !file_path.is_empty() && file_path == &target_file_path,
                    SourceKind::PdfSource { file_path, .. } => !is_ppt && !file_path.is_empty() && file_path == &target_file_path,
                    _ => false,
                };
                if matches_src {
                    if let SourceKind::PowerPointSource { slide_index, .. } = &mut src.kind {
                        *slide_index = new_idx;
                        changed = true;
                    } else if let SourceKind::PdfSource { page_index, pages, .. } = &mut src.kind {
                        *page_index = new_idx;
                        if let Some(ref r_path) = rendered_pdf_path {
                            if new_idx >= pages.len() {
                                pages.resize(new_idx + 1, String::new());
                            }
                            pages[new_idx] = r_path.clone();
                        }
                        changed = true;
                    }
                }
            }
        }

        if changed {
            self.studio.sync_media_transport_to_program();
            if self.studio.auto_sync_program {
                self.studio.sync_if_linked();
            }
            self.sync_active_capture_requests();
        }

        changed
    }

    /// Advances or rewinds the active presentation slide by delta (+1 = next, -1 = prev).
    pub fn advance_presentation_slide(&mut self, delta: i32) -> bool {
        self.advance_source_slide(None, delta)
    }

    /// Advances all running TimeSource clocks and countdown timers by the given delta time
    pub fn advance_active_time_sources(&mut self, dt: f32) {
        if dt <= 0.0 {
            return;
        }

        // 1. Advance in all scenes (preview and standby scenes)
        for scene in &mut self.studio.scenes {
            for src in &mut scene.sources {
                if let SourceKind::TimeSource {
                    mode,
                    target_duration_sec,
                    elapsed_sec,
                    is_running,
                    ..
                } = &mut src.kind
                {
                    if *is_running {
                        match mode {
                            crate::studio::source::TimeSourceMode::RealTimeClock => {}
                            crate::studio::source::TimeSourceMode::CountUpStopwatch => {
                                *elapsed_sec += dt;
                            }
                            crate::studio::source::TimeSourceMode::CountdownTimer => {
                                if *elapsed_sec < *target_duration_sec as f32 {
                                    *elapsed_sec = (*elapsed_sec + dt).min(*target_duration_sec as f32);
                                }
                            }
                        }
                    }
                }
            }
        }

        // 2. Advance in Program scene snapshot
        for src in &mut self.studio.program_scene_snapshot.sources {
            if let SourceKind::TimeSource {
                mode,
                target_duration_sec,
                elapsed_sec,
                is_running,
                ..
            } = &mut src.kind
            {
                if *is_running {
                    match mode {
                        crate::studio::source::TimeSourceMode::RealTimeClock => {}
                        crate::studio::source::TimeSourceMode::CountUpStopwatch => {
                            *elapsed_sec += dt;
                        }
                        crate::studio::source::TimeSourceMode::CountdownTimer => {
                            if *elapsed_sec < *target_duration_sec as f32 {
                                *elapsed_sec = (*elapsed_sec + dt).min(*target_duration_sec as f32);
                            }
                        }
                    }
                }
            }
        }
    }

    fn default_project_snapshot_path() -> PathBuf {
        if let Some(dirs) = ProjectDirs::from("com", "Nexora", "NexoraStudio") {
            dirs.config_dir().join("default_project.nexora.json")
        } else {
            PathBuf::from("default_project.nexora.json")
        }
    }

    /// Saves all application settings, window/dock layout, scenes, sources, and audio mixer state
    pub fn save_all_state(&mut self) {
        let _ = self.settings.save();
        let path = Self::default_project_snapshot_path();
        let mut proj = NexoraProject {
            schema_version: 1,
            project_name: self.project_manager.project_name.clone(),
            updated_at: chrono::Local::now(),
            video_preset: self.settings.video_preset,
            bitrate_preset: self.settings.bitrate_preset,
            studio: self.studio.clone(),
            audio_mixer: self.audio_mixer.clone(),
            encoder_config: self.encoder_config.clone(),
        };
        if proj.save_to_file(&path).is_ok() {
            self.project_manager.current_project_path = Some(path);
        }
        self.last_autosave_hash = self.compute_state_hash();
    }

    pub fn quick_save_project(&mut self) {
        self.save_all_state();
        let path = Self::default_project_snapshot_path();
        self.recording.last_message =
            format!("All screen, layout & studio settings saved -> {}", path.display());
    }

    pub fn quick_load_project(&mut self) {
        let path = Self::default_project_snapshot_path();
        match NexoraProject::load_from_file(&path) {
            Ok(proj) => {
                self.project_manager.project_name = proj.project_name;
                self.settings.video_preset = proj.video_preset;
                self.settings.bitrate_preset = proj.bitrate_preset;
                self.studio = proj.studio;
                self.audio_mixer = proj.audio_mixer;
                self.encoder_config = proj.encoder_config;
                Self::reconcile_sources_with_catalog(
                    &mut self.studio,
                    &self.capture_catalog,
                    false,
                );
                self.audio_mixer.refresh_devices_from_system();
                let _ = self.settings.save();
                self.last_autosave_hash = self.compute_state_hash();
                self.recording.last_message =
                    format!("Project & layout loaded <- {}", path.display());
            }
            Err(err) => {
                self.recording.last_message = format!("Project load error: {}", err);
            }
        }
    }

    /// Saves or updates a named Screen & Layout Preset
    pub fn save_layout_preset(&mut self, name: &str) {
        let clean_name = name.trim();
        if clean_name.is_empty() {
            return;
        }
        let preset = ScreenLayoutPreset {
            name: clean_name.to_string(),
            updated_at: chrono::Local::now().format("%Y-%m-%d %H:%M").to_string(),
            panels: self.settings.panels.clone(),
            dock_height: self.settings.dock_height,
            preview_fit_to_window: self.settings.preview_fit_to_window,
            preview_zoom: self.settings.preview_zoom,
            show_safe_margins: self.settings.show_safe_margins,
            snapping_enabled: self.settings.snapping_enabled,
            video_preset: self.settings.video_preset,
            bitrate_preset: self.settings.bitrate_preset,
            studio: self.studio.clone(),
            audio_mixer: self.audio_mixer.clone(),
        };

        if let Some(existing) = self
            .settings
            .saved_layout_presets
            .iter_mut()
            .find(|p| p.name.eq_ignore_ascii_case(clean_name))
        {
            *existing = preset;
        } else {
            self.settings.saved_layout_presets.push(preset);
        }
        self.settings.active_layout_name = clean_name.to_string();
        self.save_all_state();
        self.recording.last_message =
            format!("Saved Screen & Layout Preset: '{}'", clean_name);
    }

    /// Loads a saved Screen & Layout Preset by index
    pub fn load_layout_preset(&mut self, index: usize) {
        if let Some(preset) = self.settings.saved_layout_presets.get(index).cloned() {
            self.settings.panels = preset.panels;
            self.settings.dock_height = preset.dock_height.clamp(210.0, 380.0);
            self.settings.preview_fit_to_window = preset.preview_fit_to_window;
            self.settings.preview_zoom = preset.preview_zoom;
            self.settings.show_safe_margins = preset.show_safe_margins;
            self.settings.snapping_enabled = preset.snapping_enabled;
            self.settings.video_preset = preset.video_preset;
            self.settings.bitrate_preset = preset.bitrate_preset;
            self.settings.active_layout_name = preset.name.clone();
            self.studio = preset.studio;
            self.audio_mixer = preset.audio_mixer;

            Self::reconcile_sources_with_catalog(&mut self.studio, &self.capture_catalog, false);
            self.audio_mixer.refresh_devices_from_system();
            self.save_all_state();
            self.recording.last_message =
                format!("Loaded Screen & Layout Preset: '{}'", preset.name);
        }
    }

    /// Deletes a saved Screen & Layout Preset by index
    pub fn delete_layout_preset(&mut self, index: usize) {
        if index < self.settings.saved_layout_presets.len()
            && self.settings.saved_layout_presets.len() > 1
        {
            let removed = self.settings.saved_layout_presets.remove(index);
            if self.settings.active_layout_name == removed.name {
                if let Some(first) = self.settings.saved_layout_presets.first() {
                    self.settings.active_layout_name = first.name.clone();
                }
            }
            self.save_all_state();
            self.recording.last_message =
                format!("Deleted Layout Preset: '{}'", removed.name);
        }
    }

    /// Saves a scene as a reusable Favorite Scene Template
    pub fn save_scene_as_favorite(&mut self, scene_id: Uuid, template_name: &str) {
        let clean_name = template_name.trim();
        if clean_name.is_empty() {
            return;
        }
        let sources = self
            .studio
            .scenes
            .iter()
            .find(|s| s.id == scene_id)
            .map(|s| s.sources.clone())
            .unwrap_or_default();

        let template = crate::settings::FavoriteSceneTemplate::new(clean_name, &sources);
        if let Some(existing) = self
            .settings
            .favorite_scene_templates
            .iter_mut()
            .find(|t| t.name.eq_ignore_ascii_case(clean_name))
        {
            *existing = template;
        } else {
            self.settings.favorite_scene_templates.push(template);
        }
        self.save_all_state();
        self.recording.last_message = format!("Saved Favorite Scene: '{}'", clean_name);
    }

    /// Deletes a saved Favorite Scene Template by ID
    pub fn delete_favorite_scene_template(&mut self, template_id: Uuid) {
        if let Some(idx) = self
            .settings
            .favorite_scene_templates
            .iter()
            .position(|t| t.id == template_id)
        {
            let removed = self.settings.favorite_scene_templates.remove(idx);
            self.save_all_state();
            self.recording.last_message = format!("Removed Favorite Scene: '{}'", removed.name);
        }
    }

    /// Adds a new scene from a Favorite Scene Template
    pub fn add_scene_from_favorite(&mut self, template_id: Uuid, custom_name: Option<String>) -> Option<Uuid> {
        let template = self
            .settings
            .favorite_scene_templates
            .iter()
            .find(|t| t.id == template_id)?
            .clone();

        let name = custom_name.unwrap_or_else(|| {
            let base = template.name.clone();
            let mut candidate = base.clone();
            let mut counter = 2;
            while self.studio.scenes.iter().any(|s| s.name.eq_ignore_ascii_case(&candidate)) {
                candidate = format!("{} {}", base, counter);
                counter += 1;
            }
            candidate
        });

        let scene = template.instantiate(name);
        let id = scene.id;
        self.studio.scenes.push(scene);
        self.studio.preview_scene_id = id;
        self.studio.sync_if_linked();
        self.save_all_state();
        Some(id)
    }

    /// Applies a 1-click Screen + Camera arrangement template to the active Preview scene
    pub fn apply_quick_screen_template(&mut self, template: QuickScreenTemplate) {
        let primary_disp = self.capture_catalog.displays.first().cloned();
        let first_cam = self
            .capture_catalog
            .cameras
            .iter()
            .find(|c| c.is_online)
            .or_else(|| self.capture_catalog.cameras.first())
            .cloned();

        let scene = self.studio.preview_scene_mut();

        // Ensure Display source exists
        let has_disp = scene
            .sources
            .iter()
            .any(|s| matches!(s.kind, SourceKind::DisplayCapture { .. }));
        if !has_disp {
            let (mon_id, mon_name, res) = if let Some(d) = primary_disp {
                (d.id, d.name, (d.width, d.height))
            } else {
                (
                    "MONITOR_0".to_string(),
                    "Primary Monitor (Display 1)".to_string(),
                    (1920, 1080),
                )
            };
            scene.sources.insert(
                0,
                SourceItem::new(
                    "Primary Display",
                    SourceKind::DisplayCapture {
                        monitor_id: mon_id,
                        monitor_name: mon_name,
                        resolution: res,
                        capture_cursor: true,
                    },
                ),
            );
        }

        // Ensure Webcam source exists when needed
        if template != QuickScreenTemplate::FullScreenOnly {
            let has_cam = scene
                .sources
                .iter()
                .any(|s| matches!(s.kind, SourceKind::WebcamDevice { .. }));
            if !has_cam {
                let (cam_id, cam_name) = if let Some(c) = first_cam {
                    (c.id, c.name)
                } else {
                    ("CAM_0".to_string(), "Integrated Studio Camera".to_string())
                };
                scene.add_source(SourceItem::new(
                    "Video Capture Device",
                    SourceKind::WebcamDevice {
                        device_id: cam_id,
                        device_name: cam_name,
                        resolution: (1280, 720),
                        corner_radius: 0.0,
                        border_thickness: 0.0,
                        border_color_rgba: [255, 255, 255, 255],
                    },
                ));
            }
        }

        for src in &mut scene.sources {
            match &src.kind {
                SourceKind::DisplayCapture { .. } | SourceKind::WindowCapture { .. } => {
                    src.visible = true;
                    match template {
                        QuickScreenTemplate::SideBySideSplit => {
                            src.transform.pos_x = 0.01;
                            src.transform.pos_y = 0.12;
                            src.transform.scale = 0.48;
                        }
                        _ => {
                            src.transform.reset_full_canvas();
                        }
                    }
                }
                SourceKind::WebcamDevice { .. } => match template {
                    QuickScreenTemplate::FullScreenCamBottomRight => {
                        src.visible = true;
                        src.transform.preset_pip_bottom_right();
                    }
                    QuickScreenTemplate::FullScreenCamBottomLeft => {
                        src.visible = true;
                        src.transform.preset_pip_bottom_left();
                    }
                    QuickScreenTemplate::FullScreenCamTopRight => {
                        src.visible = true;
                        src.transform.preset_pip_top_right();
                    }
                    QuickScreenTemplate::SideBySideSplit => {
                        src.visible = true;
                        src.transform.pos_x = 0.51;
                        src.transform.pos_y = 0.12;
                        src.transform.scale = 0.48;
                    }
                    QuickScreenTemplate::FullScreenOnly => {
                        src.visible = false;
                    }
                },
                _ => {}
            }
        }

        self.studio.sync_if_linked();
        self.save_all_state();
        self.recording.last_message = "Applied Screen & Camera Layout template (Auto-saved)".to_string();
    }

    fn compute_undoable_hash(&self) -> u64 {
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        if let Ok(s) = serde_json::to_string(&self.studio) {
            s.hash(&mut hasher);
        }
        if let Ok(s) = serde_json::to_string(&self.audio_mixer) {
            s.hash(&mut hasher);
        }
        hasher.finish()
    }

    pub fn is_any_modal_open(&self) -> bool {
        self.show_settings_dialog
            || self.show_add_scene_dialog
            || self.show_rename_scene_dialog
            || self.show_rename_source_dialog
            || self.show_source_properties_dialog
            || self.show_slideshow_manager_dialog
            || self.show_source_filters_dialog
            || self.show_audio_filters_dialog
            || self.show_save_layout_dialog
            || self.show_save_favorite_scene_dialog
            || self.show_add_source_dialog
            || self.show_virtual_camera_dialog
    }

    pub fn open_virtual_camera_dialog(&mut self) {
        self.virtual_camera_dialog_draft_type = self.virtual_camera_output_type;
        self.virtual_camera_dialog_draft_scene_id = self.virtual_camera_scene_id.or_else(|| self.studio.scenes.first().map(|s| s.id));
        self.show_virtual_camera_dialog = true;
    }

    pub fn virtual_camera_target_label(&self) -> String {
        match self.virtual_camera_output_type {
            VirtualCameraOutputType::Program => "Program".to_string(),
            VirtualCameraOutputType::Preview => "Preview".to_string(),
            VirtualCameraOutputType::Scene => {
                let name = self.studio.scenes.iter()
                    .find(|s| Some(s.id) == self.virtual_camera_scene_id)
                    .map(|s| s.name.clone())
                    .unwrap_or_else(|| "Scene".to_string());
                format!("Scene: {}", name)
            }
        }
    }

    /// Takes any `Event::Screenshot` delivered this frame, crops the target canvas
    /// (Program / Preview / Scene) in physical pixels and hands it to the Virtual Camera thread.
    fn forward_virtual_camera_screenshot(&mut self, ctx: &egui::Context) {
        if !self.virtual_camera_active {
            return;
        }

        let time_sec = ctx.input(|i| i.time);
        if time_sec - self.last_vcam_capture_time < 1.0 / 30.0 {
            return;
        }
        self.last_vcam_capture_time = time_sec;

        let (target_w, target_h) = (1920, 1080);
        let scene_to_render = match self.virtual_camera_output_type {
            VirtualCameraOutputType::Program => self.studio.program_scene(),
            VirtualCameraOutputType::Preview => self.studio.preview_scene(),
            VirtualCameraOutputType::Scene => {
                if let Some(id) = self.virtual_camera_scene_id {
                    self.studio
                        .scenes
                        .iter()
                        .find(|s| s.id == id)
                        .unwrap_or_else(|| self.studio.program_scene())
                } else {
                    self.studio.program_scene()
                }
            }
        };

        // 1. Direct High-Resolution Offscreen Compositor for Virtual Camera
        if let Some(composed_rgba) = crate::studio::compositor::compose_scene_to_rgba(
            scene_to_render,
            &self.capture_engine,
            target_w,
            target_h,
            time_sec,
        ) {
            if let Some(svc) = self.virtual_camera_service.as_mut() {
                svc.push_direct_rgba(composed_rgba);
            }
            return;
        }

        // 2. Fallback to UI viewport screenshot
        ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::UserData::default()));
        let shot = ctx.input(|i| {
            i.raw.events.iter().rev().find_map(|e| match e {
                egui::Event::Screenshot { image, .. } => Some(std::sync::Arc::clone(image)),
                _ => None,
            })
        });
        let Some(image) = shot else { return };

        // Choose which on-screen canvas represents the selected output
        let use_preview = match self.virtual_camera_output_type {
            VirtualCameraOutputType::Program => false,
            VirtualCameraOutputType::Preview => true,
            VirtualCameraOutputType::Scene => {
                let target = self.virtual_camera_scene_id;
                target.is_some()
                    && target == Some(self.studio.preview_scene_id)
                    && target != Some(self.studio.program_scene_id)
            }
        };
        let rect = if use_preview {
            self.preview_canvas_rect.or(self.program_canvas_rect)
        } else {
            self.program_canvas_rect.or(self.preview_canvas_rect)
        };
        let Some(rect) = rect else { return };

        // Convert logical points -> physical pixels, inset slightly to skip canvas border strokes
        let ppp = ctx.pixels_per_point();
        let inset = 1.0 * ppp;
        let img_w = image.width() as f32;
        let img_h = image.height() as f32;
        let x0 = (rect.min.x * ppp + inset).clamp(0.0, img_w);
        let y0 = (rect.min.y * ppp + inset).clamp(0.0, img_h);
        let x1 = (rect.max.x * ppp - inset).clamp(0.0, img_w);
        let y1 = (rect.max.y * ppp - inset).clamp(0.0, img_h);
        if x1 - x0 < 2.0 || y1 - y0 < 2.0 {
            return;
        }
        let crop = [x0 as usize, y0 as usize, (x1 - x0) as usize, (y1 - y0) as usize];
        if let Some(svc) = self.virtual_camera_service.as_mut() {
            svc.push_canvas_screenshot(image, crop);
        }
    }

    /// Feeds the real Program canvas frame to the native MP4 encoder during active recording
    fn forward_recording_screenshot(&mut self, ctx: &egui::Context) {
        if self.recording.status != crate::recording::RecordingStatus::Recording {
            return;
        }
        let Some(writer) = self.active_mp4_writer.as_ref() else {
            return;
        };

        let rec_fps = self.settings.video_preset.fps().max(1) as f64;
        let rec_interval = 1.0 / rec_fps;
        let time_sec = ctx.input(|i| i.time);

        // Rate limit frame capture to the exact video preset FPS
        if time_sec - self.last_recording_capture_time < rec_interval {
            return;
        }
        self.last_recording_capture_time = time_sec;

        // Mirror the live Audio Mixer panel (faders, mute, Disabled device) into the encoder
        writer.set_mixer(
            self.audio_mixer.desktop_audio.volume,
            self.audio_mixer.desktop_audio.muted,
            !self.audio_mixer.desktop_audio.is_disabled(),
            &self.audio_mixer.desktop_audio.selected_device,
            self.audio_mixer.microphone.volume,
            self.audio_mixer.microphone.muted,
            !self.audio_mixer.microphone.is_disabled(),
            &self.audio_mixer.microphone.selected_device,
        );

        // Mirror the live per-source audio buses (OBS-style) into the encoder. Sent only when a
        // meaningful value changed; the encoder independently compares the *routing* signature
        // and re-opens WASAPI streams only when a device / application actually changed —
        // faders and mutes are applied in place.
        let bus_specs = self.collect_source_audio_buses();
        let bus_signature = crate::audio::bus::buses_signature(&bus_specs);
        if bus_signature != self.last_source_bus_signature {
            self.last_source_bus_signature = bus_signature;
            writer.set_source_buses(bus_specs);
        }

        let (target_w, target_h) = self.settings.video_preset.dimensions();
        let time_sec = ctx.input(|i| i.time);
        let program_scene = self.studio.program_scene();

        // 1. Direct High-Resolution Offscreen Canvas Compositor (OBS Studio Architecture):
        // Directly blits/scales the native high-resolution captured source frames (1080p Desktop Duplication,
        // 1080p Window Capture, Webcam, Media files, Slides) into a full-resolution target buffer.
        // This guarantees 100% pixel-perfect native quality and completely bypasses the catastrophic
        // downscaling to the small UI preview window (~600x338) and nearest-neighbor upscaling.
        let maybe_composed = crate::studio::compositor::compose_scene_to_rgba(
            program_scene,
            &self.capture_engine,
            target_w,
            target_h,
            time_sec,
        );

        if let Some(composed_rgba) = maybe_composed {
            writer.push_frame(composed_rgba, target_w, target_h);
            self.recording.encoded_frames += 1;
            self.recording.dropped_frames = writer.dropped_frames();
            return;
        }

        // 2. Fallback to UI Viewport Screenshot (only when scene contains exclusively egui-only vector layers)
        ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::UserData::default()));
        let shot = ctx.input(|i| {
            i.raw.events.iter().rev().find_map(|e| match e {
                egui::Event::Screenshot { image, .. } => Some(std::sync::Arc::clone(image)),
                _ => None,
            })
        });
        let Some(image) = shot else { return };

        let rect = self.program_canvas_rect.or(self.preview_canvas_rect);
        let Some(rect) = rect else { return };

        let ppp = ctx.pixels_per_point();
        let inset = 1.0 * ppp;
        let img_w = image.width() as f32;
        let img_h = image.height() as f32;
        let x0 = (rect.min.x * ppp + inset).clamp(0.0, img_w);
        let y0 = (rect.min.y * ppp + inset).clamp(0.0, img_h);
        let x1 = (rect.max.x * ppp - inset).clamp(0.0, img_w);
        let y1 = (rect.max.y * ppp - inset).clamp(0.0, img_h);
        let crop_w = (x1 - x0) as usize;
        let crop_h = (y1 - y0) as usize;
        if crop_w < 2 || crop_h < 2 {
            return;
        }

        let scaled_rgba = crate::virtual_camera::crop_and_scale_color_image(
            &image,
            x0 as usize,
            y0 as usize,
            crop_w,
            crop_h,
            target_w as usize,
            target_h as usize,
        );

        writer.push_frame(scaled_rgba, target_w, target_h);
        self.recording.encoded_frames += 1;
        // `push_frame` silently discards the frame when the encoder queue is full, so the real drop
        // count lives in the writer. Mirroring it here keeps the status bar honest.
        self.recording.dropped_frames = writer.dropped_frames();
    }

    pub fn start_recording_session(&mut self) {
        let (w, h) = self.settings.video_preset.dimensions();
        let fps = self.settings.video_preset.fps();
        let bitrate_bps = self.settings.bitrate_preset.kbps() * 1000;

        match self.recording.start_session(
            &self.settings.output_directory,
            &self.settings.container_format,
        ) {
            Ok(out_path) => {
                match crate::encoder::Mp4RecordingWriter::start(
                    out_path.clone(),
                    w,
                    h,
                    fps,
                    bitrate_bps,
                ) {
                    Ok(writer) => {
                        self.active_mp4_writer = Some(writer);
                        // Force the first frame of the new session to deliver the bus list.
                        self.last_source_bus_signature.clear();
                        self.recording.last_message = format!(
                            "Recording started -> {}",
                            out_path.file_name().unwrap_or_default().to_string_lossy()
                        );
                    }
                    Err(e) => {
                        self.recording.status = crate::recording::RecordingStatus::Idle;
                        self.recording.last_message = format!("Encoder failed to start: {}", e);
                    }
                }
            }
            Err(e) => {
                self.recording.last_message = format!("Failed to create recording session: {}", e);
            }
        }
    }

    pub fn toggle_recording_pause(&mut self) {
        self.recording.toggle_pause();
        if let Some(ref writer) = self.active_mp4_writer {
            writer.set_paused(self.recording.status == crate::recording::RecordingStatus::Paused);
        }
    }

    pub fn stop_recording_session(&mut self) {
        if let Some(mut writer) = self.active_mp4_writer.take() {
            writer.stop();
        }

        if let Some((saved_path, elapsed)) = self.recording.stop_session() {
            let total_secs = elapsed.as_secs();
            let mins = total_secs / 60;
            let secs = total_secs % 60;
            self.media_library.scan_directory(&self.settings.output_directory);
            self.recording.last_message = format!(
                "Saved recording ({:02}:{:02}) -> {}",
                mins,
                secs,
                saved_path.file_name().unwrap_or_default().to_string_lossy()
            );
        }
    }

    pub fn toggle_virtual_camera(&mut self) {
        self.virtual_camera_active = !self.virtual_camera_active;
        if self.virtual_camera_active {
            self.virtual_camera_service = Some(crate::virtual_camera::VirtualCameraService::start());
            let out_label = self.virtual_camera_target_label();
            self.recording.last_message = format!("Virtual Camera: LIVE ({})", out_label);
        } else {
            if let Some(mut svc) = self.virtual_camera_service.take() {
                svc.stop();
            }
            self.recording.last_message = "Virtual Camera: Stopped".to_string();
        }
    }

    pub fn open_add_scene_dialog(&mut self) {
        self.add_scene_name_buffer = self.studio.generate_unique_scene_name();
        self.show_add_scene_dialog = true;
    }

    pub fn open_add_source_dialog(&mut self, source_type: crate::studio::source::AddSourceType) {
        self.show_add_source_dialog = true;
        self.add_source_search.clear();
        self.add_source_selected_type = source_type;
        self.add_source_error_message = None;
        self.add_source_open_properties = false;
        self.capture_catalog.refresh_from_system();

        let prefix = source_type.default_name_prefix();
        self.add_source_name_buffer = self.studio.preview_scene().generate_unique_source_name(prefix);

        match source_type {
            crate::studio::source::AddSourceType::ColorSource => {
                self.add_source_color_rgba = [37, 99, 235, 255];
            }
            crate::studio::source::AddSourceType::TextGdiPlus => {
                self.add_source_text_content = "NEXORA Studio Live".to_string();
            }
            crate::studio::source::AddSourceType::BrowserSource => {
                self.add_source_browser_url = "https://obsproject.com/browser-source".to_string();
            }
            _ => {
                self.add_source_file_path.clear();
            }
        }
    }

    pub fn copy_source_by_id(&mut self, src_id: uuid::Uuid) {
        if let Some(src) = self.studio.preview_scene().sources.iter().find(|s| s.id == src_id) {
            self.copied_source = Some(src.clone());
            self.recording.last_message = format!("Copied: {}", src.name);
        }
    }

    pub fn copy_selected_source(&mut self) {
        if let Some(src) = self.studio.preview_scene().selected_source() {
            self.copied_source = Some(src.clone());
            self.recording.last_message = format!("Copied: {}", src.name);
        }
    }

    pub fn paste_copied_source(&mut self) -> bool {
        if let Some(copied) = self.copied_source.clone() {
            let _ = self.studio.preview_scene_mut().paste_source(&copied);
            self.studio.sync_if_linked();
            self.recording.last_message = format!("Pasted to '{}'", self.studio.preview_scene().name);
            true
        } else {
            false
        }
    }

    pub fn duplicate_selected_source(&mut self) {
        if self.studio.preview_scene_mut().duplicate_selected_source().is_some() {
            self.studio.sync_if_linked();
            self.recording.last_message = "Menduplikasi source".to_string();
        }
    }

    /// Resolves the true native pixel dimensions (width, height) of any source kind
    pub fn resolve_source_dimensions(
        src: &crate::studio::source::SourceItem,
        capture_engine: &crate::capture::LiveCaptureEngine,
        capture_catalog: &crate::capture::CaptureCatalog,
    ) -> Option<(u32, u32)> {
        use crate::studio::source::SourceKind;
        match &src.kind {
            SourceKind::ImageSource { file_path, .. } => {
                let key = format!("IMG:{}", file_path);
                if let Some((w, h)) = capture_engine.get_frame_dimensions(&key) {
                    return Some((w as u32, h as u32));
                }
                if let Ok((w, h)) = image::image_dimensions(file_path) {
                    return Some((w, h));
                }
                None
            }
            SourceKind::ImageSlideShow { files, .. } => {
                for f in files {
                    if !f.trim().is_empty() {
                        let key = format!("IMG:{}", f);
                        if let Some((w, h)) = capture_engine.get_frame_dimensions(&key) {
                            return Some((w as u32, h as u32));
                        }
                        if let Ok((w, h)) = image::image_dimensions(f) {
                            return Some((w, h));
                        }
                    }
                }
                None
            }
            SourceKind::MediaSource { file_path, .. } => {
                let key = format!("MEDIA:{}", file_path);
                if let Some((w, h)) = capture_engine.get_frame_dimensions(&key) {
                    return Some((w as u32, h as u32));
                }
                if let Ok((w, h)) = image::image_dimensions(file_path) {
                    return Some((w, h));
                }
                Some((1920, 1080))
            }
            SourceKind::DisplayCapture { monitor_id, resolution, .. } => {
                if let Some(disp) = capture_catalog.find_display(monitor_id) {
                    if disp.width > 0 && disp.height > 0 {
                        return Some((disp.width, disp.height));
                    }
                }
                if resolution.0 > 0 && resolution.1 > 0 {
                    return Some(*resolution);
                }
                let key = format!("DISP:{}:true", monitor_id);
                if let Some((w, h)) = capture_engine.get_frame_dimensions(&key) {
                    return Some((w as u32, h as u32));
                }
                None
            }
            SourceKind::WindowCapture { window_hwnd, .. }
            | SourceKind::GameCapture { window_hwnd, .. } => {
                let key_cur = format!("WIN:{}:true", window_hwnd);
                if let Some((w, h)) = capture_engine.get_frame_dimensions(&key_cur) {
                    return Some((w as u32, h as u32));
                }
                let key_nocur = format!("WIN:{}:false", window_hwnd);
                if let Some((w, h)) = capture_engine.get_frame_dimensions(&key_nocur) {
                    return Some((w as u32, h as u32));
                }
                if *window_hwnd != 0 {
                    if let Some(dims) = crate::capture::get_window_size(*window_hwnd) {
                        return Some(dims);
                    }
                }
                None
            }
            SourceKind::WebcamDevice { resolution, device_id, .. } => {
                if resolution.0 > 0 && resolution.1 > 0 {
                    return Some(*resolution);
                }
                let key = format!("CAM:{}:{}x{}", device_id, resolution.0, resolution.1);
                if let Some((w, h)) = capture_engine.get_frame_dimensions(&key) {
                    return Some((w as u32, h as u32));
                }
                Some((1280, 720))
            }
            SourceKind::PowerPointSource { window_hwnd, slides, slide_index, .. } => {
                if *window_hwnd != 0 {
                    if let Some(dims) = crate::capture::get_window_size(*window_hwnd) {
                        return Some(dims);
                    }
                }
                if let Some(slide_path) = slides.get(*slide_index).or_else(|| slides.first()) {
                    if let Ok((w, h)) = image::image_dimensions(slide_path) {
                        return Some((w, h));
                    }
                }
                Some((1920, 1080))
            }
            SourceKind::PdfSource { pages, page_index, .. } => {
                if let Some(page_path) = pages.get(*page_index).or_else(|| pages.first()) {
                    if let Ok((w, h)) = image::image_dimensions(page_path) {
                        return Some((w, h));
                    }
                }
                Some((1920, 1080))
            }
            SourceKind::ColorSource { width, height, .. } => Some((*width, *height)),
            SourceKind::BrowserSource { width, height, .. } => Some((*width, *height)),
            SourceKind::TimeSource { .. } => Some((380, 110)),
            SourceKind::TextGdiPlus { .. } => Some((800, 120)),
            _ => None,
        }
    }

    /// Resets source transform to its 1:1 original native pixel size and natural aspect ratio
    pub fn reset_source_to_original_size(&mut self, source_id: uuid::Uuid) {
        let (canvas_w, canvas_h) = self.settings.video_preset.dimensions();
        let scene = self.studio.preview_scene_mut();
        if let Some(src) = scene.sources.iter_mut().find(|s| s.id == source_id) {
            let maybe_dims = Self::resolve_source_dimensions(
                src,
                &self.capture_engine,
                &self.capture_catalog,
            );
            if let Some((nw, nh)) = maybe_dims {
                if nw > 0 && nh > 0 {
                    let norm_w = nw as f32 / canvas_w.max(1) as f32;
                    let norm_h = nh as f32 / canvas_h.max(1) as f32;
                    src.transform.reset_to_native_size(norm_w, norm_h);
                    self.recording.last_message = format!("Reset '{}' to original size ({}x{})", src.name, nw, nh);
                } else {
                    src.transform.reset_transform();
                    self.recording.last_message = format!("Reset transform '{}'", src.name);
                }
            } else {
                src.transform.reset_transform();
                self.recording.last_message = format!("Reset transform '{}'", src.name);
            }
        }
        self.studio.sync_if_linked();
    }

    /// Fits source cleanly inside canvas while preserving its original aspect ratio and centering it
    pub fn fit_source_to_screen(&mut self, source_id: uuid::Uuid) {
        let (canvas_w, canvas_h) = self.settings.video_preset.dimensions();
        let scene = self.studio.preview_scene_mut();
        if let Some(src) = scene.sources.iter_mut().find(|s| s.id == source_id) {
            let maybe_dims = Self::resolve_source_dimensions(
                src,
                &self.capture_engine,
                &self.capture_catalog,
            );
            if let Some((nw, nh)) = maybe_dims {
                if nw > 0 && nh > 0 {
                    let norm_w = nw as f32 / canvas_w.max(1) as f32;
                    let norm_h = nh as f32 / canvas_h.max(1) as f32;
                    src.transform.fit_to_screen_with_native_size(norm_w, norm_h);
                    self.recording.last_message = format!("Fit '{}' to screen ({}x{})", src.name, nw, nh);
                } else {
                    src.transform.fit_to_screen();
                }
            } else {
                src.transform.fit_to_screen();
            }
        }
        self.studio.sync_if_linked();
    }

    pub fn can_undo(&self) -> bool {
        !self.undo_stack.is_empty() || self.compute_undoable_hash() != self.committed_hash
    }

    pub fn can_redo(&self) -> bool {
        !self.redo_stack.is_empty()
    }

    pub fn undo_count(&self) -> usize {
        self.undo_stack.len()
            + usize::from(self.compute_undoable_hash() != self.committed_hash)
    }

    pub fn redo_count(&self) -> usize {
        self.redo_stack.len()
    }

    /// Reverts the last change made to Scenes, Sources, Transform/Crop, or Audio Mixer (`Ctrl+Z`)
    pub fn undo(&mut self) {
        let cur_hash = self.compute_undoable_hash();
        let current_snap = UndoSnapshot {
            studio: self.studio.clone(),
            audio_mixer: self.audio_mixer.clone(),
        };

        if cur_hash != self.committed_hash {
            // Revert uncommitted change directly back to `committed_snapshot`
            self.redo_stack.push(current_snap);
            self.studio = self.committed_snapshot.studio.clone();
            self.audio_mixer = self.committed_snapshot.audio_mixer.clone();
            self.audio_mixer.refresh_devices_from_system();
            let h = self.compute_undoable_hash();
            self.committed_hash = h;
            self.last_live_hash = h;
            self.recording.last_message =
                format!("Undo applied ({} step(s) remaining)", self.undo_stack.len());
            return;
        }

        if let Some(prev) = self.undo_stack.pop() {
            self.redo_stack.push(current_snap);
            self.studio = prev.studio.clone();
            self.audio_mixer = prev.audio_mixer.clone();
            self.audio_mixer.refresh_devices_from_system();
            self.committed_snapshot = prev;
            let h = self.compute_undoable_hash();
            self.committed_hash = h;
            self.last_live_hash = h;
            self.recording.last_message =
                format!("Undo applied ({} step(s) remaining)", self.undo_stack.len());
        }
    }

    /// Re-applies an undone change (`Ctrl+Y` or `Ctrl+Shift+Z`)
    pub fn redo(&mut self) {
        if let Some(next) = self.redo_stack.pop() {
            let current_snap = UndoSnapshot {
                studio: self.studio.clone(),
                audio_mixer: self.audio_mixer.clone(),
            };
            if self.undo_stack.len() >= 50 {
                self.undo_stack.remove(0);
            }
            self.undo_stack.push(current_snap);
            self.studio = next.studio.clone();
            self.audio_mixer = next.audio_mixer.clone();
            self.audio_mixer.refresh_devices_from_system();
            self.committed_snapshot = next;
            let h = self.compute_undoable_hash();
            self.committed_hash = h;
            self.last_live_hash = h;
            self.recording.last_message =
                format!("Redo applied ({} step(s) remaining)", self.redo_stack.len());
        }
    }

    fn compute_state_hash(&self) -> u64 {
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        if let Ok(s) = serde_json::to_string(&self.settings) {
            s.hash(&mut hasher);
        }
        if let Ok(s) = serde_json::to_string(&self.studio) {
            s.hash(&mut hasher);
        }
        if let Ok(s) = serde_json::to_string(&self.audio_mixer) {
            s.hash(&mut hasher);
        }
        hasher.finish()
    }
}

impl eframe::App for NexoraApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        // Enforce maximized/fullscreen window on startup
        if !self.initial_maximized_applied {
            self.initial_maximized_applied = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(true));
            crate::platform::apply_native_window_icon();
        }

        // Automatically check for updates on startup if internet is available
        if !self.update_check_on_startup_done {
            self.update_check_on_startup_done = true;
            crate::platform::updater::check_for_updates_async(self.updater.clone(), ctx.clone());
        }

        self.perf_monitor.on_frame();
        let time_sec = ctx.input(|i| i.time);
        // Build the per-source meter requests first so the mixer panel can render live levels
        // for the OBS-style source buses in the same frame they are sampled.
        let meter_requests: Vec<SourceMeterRequest> = self.build_source_meter_requests();
        self.audio_mixer.tick_meters_with_sources(time_sec, &meter_requests);
        self.sync_active_capture_requests();

        // Surface a failed live-subtitle worker once. The worker is best-effort, so a spawn failure
        // must not take down the studio — but staying silent would leave the user wondering why
        // subtitles never appear.
        if let Some(err) = self.live_subtitle_service.startup_error() {
            if self.recording.last_message != err {
                self.recording.last_message = err.to_string();
            }
        }

        // Check for incoming transcribed text from background live subtitle worker
        if let Some(transcribed_text) = self.live_subtitle_service.try_recv() {
            let mut updated_any = false;
            // 1. Update all scenes (Preview & other scenes)
            for scene in &mut self.studio.scenes {
                for src in &mut scene.sources {
                    if let SourceKind::LiveSubtitle {
                        current_text,
                        is_active,
                        ..
                    } = &mut src.kind
                    {
                        if *is_active {
                            *current_text = transcribed_text.clone();
                            updated_any = true;
                        }
                    }
                }
            }
            // 2. Update Program scene snapshot as well
            for src in &mut self.studio.program_scene_snapshot.sources {
                if let SourceKind::LiveSubtitle {
                    current_text,
                    is_active,
                    ..
                } = &mut src.kind
                {
                    if *is_active {
                        *current_text = transcribed_text.clone();
                        updated_any = true;
                    }
                }
            }
            if updated_any {
                ctx.request_repaint();
            }
        }

        // Virtual Camera: forward the rendered canvas pixels (from last frame's screenshot) to the vcam thread
        self.forward_virtual_camera_screenshot(ctx);

        // Native MP4 Recording: feed cropped Program canvas frame to background MF H.264 writer
        self.forward_recording_screenshot(ctx);
        // Track window size, position, Maximized state, and keyboard shortcuts (Ctrl+S, Ctrl+Z, Ctrl+Y)
        ctx.input(|i| {
            let vp = i.viewport();
            if let Some(max) = vp.maximized {
                self.settings.window_maximized = max;
            }
            let minimized = vp.minimized.unwrap_or(false);
            if !self.settings.window_maximized && !minimized {
                if let Some(inner) = vp.inner_rect {
                    let w = inner.width();
                    let h = inner.height();
                    if w >= 800.0 && h >= 500.0 {
                        self.settings.window_size = (w, h);
                    }
                }
                if let Some(outer) = vp.outer_rect {
                    if outer.min.x > -3000.0 && outer.min.y > -3000.0 {
                        self.settings.window_pos = Some((outer.min.x, outer.min.y));
                    }
                }
            }
        });

        let (ctrl_s, ctrl_z, ctrl_y) = ctx.input(|i| {
            let s = i.modifiers.ctrl && !i.modifiers.shift && i.key_pressed(egui::Key::S);
            let z = i.modifiers.ctrl && !i.modifiers.shift && i.key_pressed(egui::Key::Z);
            let y = (i.modifiers.ctrl && i.key_pressed(egui::Key::Y))
                || (i.modifiers.ctrl && i.modifiers.shift && i.key_pressed(egui::Key::Z));
            (s, z, y)
        });
        if ctrl_s {
            let active_name = self.settings.active_layout_name.clone();
            self.save_layout_preset(&active_name);
        }
        if ctrl_z {
            self.undo();
        } else if ctrl_y {
            self.redo();
        }

        // Advance running time sources (stopwatch, countdown timer)
        let dt = ctx.input(|i| i.stable_dt);
        self.advance_active_time_sources(dt);

        // Global Presenter Remote Clicker / Pointer & Keyboard Slide Navigation
        if !ctx.wants_keyboard_input() && !self.is_any_modal_open() {
            let (next_slide, prev_slide) = ctx.input(|i| {
                let next = !i.modifiers.ctrl && !i.modifiers.alt && (
                    i.key_pressed(egui::Key::ArrowRight)
                        || i.key_pressed(egui::Key::PageDown)
                        || i.key_pressed(egui::Key::Space)
                );
                let prev = !i.modifiers.ctrl && !i.modifiers.alt && (
                    i.key_pressed(egui::Key::ArrowLeft)
                        || i.key_pressed(egui::Key::PageUp)
                        || i.key_pressed(egui::Key::Backspace)
                );
                (next, prev)
            });

            if next_slide {
                self.advance_presentation_slide(1);
            } else if prev_slide {
                self.advance_presentation_slide(-1);
            }

            // Custom Studio Hotkeys (Preferences -> Hotkeys)
            let hk = self.settings.hotkeys.clone();
            let (
                do_rec_toggle,
                do_rec_pause,
                do_transition,
                do_mute_mic,
                do_mute_desk,
                do_studio_mode,
                scene_idx,
            ) = ctx.input(|i| {
                let rec = hk.start_stop_recording.as_ref().is_some_and(|b| b.matches(i));
                let pause = hk.pause_resume_recording.as_ref().is_some_and(|b| b.matches(i));
                let trans = hk.transition.as_ref().is_some_and(|b| b.matches(i));
                let mic = hk.toggle_mute_mic.as_ref().is_some_and(|b| b.matches(i));
                let desk = hk.toggle_mute_desktop.as_ref().is_some_and(|b| b.matches(i));
                let sm = hk.toggle_studio_mode.as_ref().is_some_and(|b| b.matches(i));
                let s_idx = if hk.switch_scene_1.as_ref().is_some_and(|b| b.matches(i)) {
                    Some(0usize)
                } else if hk.switch_scene_2.as_ref().is_some_and(|b| b.matches(i)) {
                    Some(1)
                } else if hk.switch_scene_3.as_ref().is_some_and(|b| b.matches(i)) {
                    Some(2)
                } else if hk.switch_scene_4.as_ref().is_some_and(|b| b.matches(i)) {
                    Some(3)
                } else {
                    None
                };
                (rec, pause, trans, mic, desk, sm, s_idx)
            });

            if do_rec_toggle {
                if self.recording.status == crate::recording::RecordingStatus::Idle {
                    self.start_recording_session();
                } else {
                    self.stop_recording_session();
                }
            }
            if do_rec_pause && self.recording.status != crate::recording::RecordingStatus::Idle {
                self.toggle_recording_pause();
            }
            if do_transition && self.settings.panels.studio_mode {
                self.studio.transition_preview_to_program();
            }
            if do_mute_mic {
                self.audio_mixer.microphone.muted = !self.audio_mixer.microphone.muted;
            }
            if do_mute_desk {
                self.audio_mixer.desktop_audio.muted = !self.audio_mixer.desktop_audio.muted;
            }
            if do_studio_mode {
                self.settings.panels.studio_mode = !self.settings.panels.studio_mode;
                self.studio.sync_if_linked();
            }
            if let Some(idx) = scene_idx {
                if let Some(scene) = self.studio.scenes.get(idx) {
                    let id = scene.id;
                    self.studio.preview_scene_id = id;
                    if self.settings.panels.studio_mode {
                        self.studio.sync_if_linked();
                    } else {
                        self.studio.transition_preview_to_program();
                    }
                }
            }
        }

        // 1. Top Bar (Brand, Menus, Undo/Redo, Studio Mode switch, Live Status Pill, Theme Toggle, Settings)
        crate::ui::top_bar::render_top_bar(ctx, self);

        // 2. Bottom Status Bar (Capture, Video Preset, Audio Status, Session Telemetry)
        crate::ui::status_bar::render_status_bar(ctx, self);

        // 3. Resizable Bottom Studio Dock (Scenes | Sources | Audio Mixer | Recording Controls)
        crate::ui::dock::render_bottom_studio_dock(ctx, self);

        // 4. Optional Right Side Drawer for Recording Library
        crate::ui::dialogs::render_library_drawer_if_open(ctx, self);

        // 5. Central Workspace (Dual Preview + Program Studio Viewports)
        let p = ThemePalette::for_mode(self.settings.theme);
        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(p.bg_app)
                    .inner_margin(egui::Margin::same(8)),
            )
            .show(ctx, |ui| {
                crate::ui::workspace::render_preview_workspace(ui, self, time_sec);
            });

        // 6. Floating Modal Dialogs (Settings, Rename Scene, Save Screen & Layout Preset)
        crate::ui::dialogs::render_dialogs(ctx, self);
        crate::ui::dialogs::render_eyedropper_overlay(ctx, self);

        // 7. Automatic Undo History Commit (settled after mouse release) & Background Auto-Save
        let pointer_down = ctx.input(|i| i.pointer.any_down());
        let is_modal_open = self.is_any_modal_open();

        // Skip heavy JSON serialization while actively dragging or when a modal is open to ensure maximum FPS
        if !pointer_down && self.preview_drag_mode == PreviewDragMode::None && !is_modal_open {
            let live_u_hash = self.compute_undoable_hash();
            if live_u_hash != self.last_live_hash {
                self.last_live_hash = live_u_hash;
                self.last_change_time = time_sec;
            }
            if live_u_hash != self.committed_hash && (time_sec - self.last_change_time) >= 0.25 {
                if self.undo_stack.len() >= 50 {
                    self.undo_stack.remove(0);
                }
                self.undo_stack.push(self.committed_snapshot.clone());
                self.redo_stack.clear();
                self.committed_snapshot = UndoSnapshot {
                    studio: self.studio.clone(),
                    audio_mixer: self.audio_mixer.clone(),
                };
                self.committed_hash = live_u_hash;
            }
        }

        if time_sec - self.last_autosave_check >= 1.5 {
            self.last_autosave_check = time_sec;
            let current_hash = self.compute_state_hash();
            if current_hash != self.last_autosave_hash {
                self.save_all_state();
            }
        }

        // Responsive Repaint Engine:
        // When recording or virtual camera is active, request continuous repaint to sync with VSync/60fps.
        // When actively dragging, trigger immediate repaint for 1:1 hardware pointer tracking.
        // When idle, maintain ~60fps refresh cadence for audio meters and telemetry.
        let rec_active = self.recording.status == crate::recording::RecordingStatus::Recording;
        let is_actively_dragging = ctx.input(|i| {
            (i.pointer.is_moving() && i.pointer.any_down()) || !i.raw.events.is_empty()
        });

        if rec_active || self.virtual_camera_active || is_actively_dragging {
            ctx.request_repaint();
        } else {
            ctx.request_repaint_after(Duration::from_millis(16));
        }
    }

    fn on_exit(&mut self) {
        if let Some(mut writer) = self.active_mp4_writer.take() {
            writer.stop();
        }
        crate::platform::signal_app_shutting_down();
        self.media_audio_engine.shutdown_all();
        // Update the active layout preset with the final state and save all settings & project files
        let active_name = self.settings.active_layout_name.clone();
        self.save_layout_preset(&active_name);
    }
}

