use crate::app::{NexoraApp, QuickScreenTemplate, SettingsCategory};
use crate::recording::RecordingStatus;
use crate::settings::ThemeMode;
use crate::ui::icons;
use crate::ui::theme::{apply_studio_theme, ThemePalette};
use egui::{Color32, CornerRadius, RichText, Stroke, Vec2};

pub fn render_top_bar(ctx: &egui::Context, app: &mut NexoraApp) {
    let p = ThemePalette::for_mode(app.settings.theme);

    egui::TopBottomPanel::top("nexora_top_bar")
        .exact_height(34.0)
        .frame(
            egui::Frame::new()
                .fill(p.bg_panel)
                .inner_margin(egui::Margin::symmetric(10, 4))
                .stroke(Stroke::new(1.0_f32, p.border_subtle)),
        )
        .show(ctx, |ui| {
            ui.horizontal_centered(|ui| {
                // Brand Icon (`assets/icons/nexorastudio-icon.ico`) & Title
                if let Some(ref icon_tex) = app.brand_icon_texture {
                    ui.add(
                        egui::Image::from_texture(icon_tex)
                            .fit_to_exact_size(egui::Vec2::new(20.0, 20.0))
                            .corner_radius(CornerRadius::same(4)),
                    );
                } else {
                    let brand_badge = egui::Frame::new()
                        .fill(p.accent_primary)
                        .corner_radius(CornerRadius::same(4))
                        .inner_margin(egui::Margin::symmetric(6, 2));
                    brand_badge.show(ui, |ui| {
                        ui.label(
                            RichText::new("NX")
                                .size(11.8)
                                .color(Color32::WHITE),
                        );
                    });
                }

                // Sora SemiBold (600) with cool blue gradient for the brand wordmark
                {
                    let brand_text = "NEXORA Studio";
                    let font_id = egui::FontId::new(14.5, icons::sora_semibold_family());
                    let is_dark = ui.visuals().dark_mode;
                    let (c0, c1, c2) = if is_dark {
                        (
                            Color32::from_rgb(56, 189, 248),  // Sky 400
                            Color32::from_rgb(96, 165, 250),  // Blue 400
                            Color32::from_rgb(129, 140, 248), // Indigo 400
                        )
                    } else {
                        (
                            Color32::from_rgb(2, 132, 199),  // Sky 600
                            Color32::from_rgb(37, 99, 235),  // Blue 600
                            Color32::from_rgb(67, 56, 202),  // Indigo 700
                        )
                    };
                    let lerp_c = |a: Color32, b: Color32, t: f32| -> Color32 {
                        let t = t.clamp(0.0, 1.0);
                        Color32::from_rgb(
                            (a.r() as f32 + (b.r() as f32 - a.r() as f32) * t).round() as u8,
                            (a.g() as f32 + (b.g() as f32 - a.g() as f32) * t).round() as u8,
                            (a.b() as f32 + (b.b() as f32 - a.b() as f32) * t).round() as u8,
                        )
                    };
                    let mut job = egui::text::LayoutJob::default();
                    let char_count = brand_text.chars().count().max(2);
                    for (idx, ch) in brand_text.char_indices() {
                        let char_idx = brand_text[..idx].chars().count();
                        let t = char_idx as f32 / (char_count - 1) as f32;
                        let color = if t < 0.5 {
                            lerp_c(c0, c1, t * 2.0)
                        } else {
                            lerp_c(c1, c2, (t - 0.5) * 2.0)
                        };
                        let mut buf = [0u8; 4];
                        let s = ch.encode_utf8(&mut buf);
                        job.append(
                            s,
                            0.0,
                            egui::TextFormat {
                                font_id: font_id.clone(),
                                color,
                                ..Default::default()
                            },
                        );
                    }
                    ui.label(job);
                }
                ui.label(
                    RichText::new(concat!("v", env!("CARGO_PKG_VERSION")))
                        .size(10.8)
                        .color(p.text_muted),
                );

                ui.separator();

                // Undo / Redo Quick Buttons
                let can_undo = app.can_undo();
                let undo_steps = app.undo_count();
                let undo_btn = crate::ui::button_3d::Button3D::new("Undo")
                    .icon(icons::UNDO)
                    .min_size(Vec2::new(0.0, 22.0))
                    .enabled(can_undo)
                    .tooltip(format!(
                        "Undo last change (Ctrl+Z) — {} step(s) available",
                        undo_steps
                    ));

                if ui.add(undo_btn).clicked() {
                    app.undo();
                }

                let can_redo = app.can_redo();
                let redo_steps = app.redo_count();
                let redo_btn = crate::ui::button_3d::Button3D::new("Redo")
                    .icon(icons::REDO)
                    .min_size(Vec2::new(0.0, 22.0))
                    .enabled(can_redo)
                    .tooltip(format!(
                        "Redo change (Ctrl+Y / Ctrl+Shift+Z) — {} step(s) available",
                        redo_steps
                    ));

                if ui.add(redo_btn).clicked() {
                    app.redo();
                }

                ui.separator();

                // Project / File menu
                ui.menu_button(format!("{} Project", icons::FOLDER), |ui| {
                    ui.set_min_width(205.0);
                    if ui
                        .button(format!("{}  New Studio Project", icons::FILE))
                        .on_hover_text("Reset scenes and sources to a clean Studio project")
                        .clicked()
                    {
                        app.new_project();
                        ui.close_menu();
                    }
                    if ui
                        .button(format!(
                            "{}  Save All Settings & Layout (Ctrl+S)",
                            icons::DEVICE_FLOPPY
                        ))
                        .on_hover_text(
                            "Save all scenes, sources, screen/camera layout, audio mixer, and app settings to disk",
                        )
                        .clicked()
                    {
                        app.quick_save_project();
                        ui.close_menu();
                    }
                    if ui
                        .button(format!(
                            "{}  Save As Screen & Layout Preset...",
                            icons::PLUS
                        ))
                        .on_hover_text("Save current screen and layout setup as a named preset")
                        .clicked()
                    {
                        app.save_layout_name_buffer = app.settings.active_layout_name.clone();
                        app.show_save_layout_dialog = true;
                        ui.close_menu();
                    }
                    if ui
                        .button(format!("{}  Load Saved Snapshot", icons::FOLDER_OPEN))
                        .on_hover_text("Reload the saved project configuration from disk")
                        .clicked()
                    {
                        app.quick_load_project();
                        ui.close_menu();
                    }
                    ui.separator();
                    if ui
                        .button(format!("{}  Open Output Folder", icons::FOLDER_OPEN))
                        .clicked()
                    {
                        let _ = crate::platform::open_folder_in_explorer(
                            &app.settings.output_directory,
                        );
                        ui.close_menu();
                    }
                });

                // Screen & Layout Presets menu (Save / Load / Quick Templates)
                ui.menu_button(
                    format!(
                        "{} Screen & Layout: {}",
                        icons::TRANSFORM,
                        app.settings.active_layout_name
                    ),
                    |ui| {
                        ui.set_min_width(275.0);
                        ui.label(
                            RichText::new("Screen & Layout Saving (Auto-Saved on Exit)")
                                .small()
                                .color(p.text_muted),
                        );

                        if ui
                            .button(format!(
                                "{}  Update '{}' (Ctrl+S)",
                                icons::DEVICE_FLOPPY,
                                app.settings.active_layout_name
                            ))
                            .on_hover_text(
                                "Overwrite the active layout preset with your current screen, camera, audio, and panel setup",
                            )
                            .clicked()
                        {
                            let current = app.settings.active_layout_name.clone();
                            app.save_layout_preset(&current);
                            ui.close_menu();
                        }

                        if ui
                            .button(format!(
                                "{}  Save New Screen & Layout Preset...",
                                icons::PLUS
                            ))
                            .on_hover_text(
                                "Save current screen, sources, and panel layout under a new preset name",
                            )
                            .clicked()
                        {
                            app.save_layout_name_buffer = format!(
                                "Studio Layout {}",
                                app.settings.saved_layout_presets.len() + 1
                            );
                            app.show_save_layout_dialog = true;
                            ui.close_menu();
                        }

                        ui.separator();
                        ui.label(
                            RichText::new("Saved Screen & Layout Presets")
                                .small()
                                .color(p.text_muted),
                        );

                        let presets_snapshot: Vec<(usize, String, String)> = app
                            .settings
                            .saved_layout_presets
                            .iter()
                            .enumerate()
                            .map(|(idx, pr)| (idx, pr.name.clone(), pr.updated_at.clone()))
                            .collect();
                        let can_delete = presets_snapshot.len() > 1;
                        let mut load_idx = None;
                        let mut save_over_name = None;
                        let mut delete_idx = None;

                        for (idx, name, updated_at) in presets_snapshot {
                            let is_active = app.settings.active_layout_name == name;
                            ui.horizontal(|ui| {
                                let label_text = if is_active {
                                    format!("{} {}", icons::CHECK, name)
                                } else {
                                    format!("  {}", name)
                                };
                                if ui
                                    .selectable_label(is_active, RichText::new(label_text))
                                    .on_hover_text(format!(
                                        "Click to load preset '{}' (Saved: {})",
                                        name, updated_at
                                    ))
                                    .clicked()
                                {
                                    load_idx = Some(idx);
                                }

                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        if can_delete
                                            && ui
                                                .small_button(icons::TRASH)
                                                .on_hover_text("Delete this layout preset")
                                                .clicked()
                                        {
                                            delete_idx = Some(idx);
                                        }
                                        if ui
                                            .small_button(icons::DEVICE_FLOPPY)
                                            .on_hover_text(
                                                "Save current screen & layout into this preset",
                                            )
                                            .clicked()
                                        {
                                            save_over_name = Some(name.clone());
                                        }
                                    },
                                );
                            });
                        }

                        if let Some(idx) = load_idx {
                            app.load_layout_preset(idx);
                            ui.close_menu();
                        }
                        if let Some(name) = save_over_name {
                            app.save_layout_preset(&name);
                            ui.close_menu();
                        }
                        if let Some(idx) = delete_idx {
                            app.delete_layout_preset(idx);
                        }

                        ui.separator();
                        ui.label(
                            RichText::new("Quick Screen & Camera Templates")
                                .small()
                                .color(p.text_muted),
                        );

                        if ui
                            .button(format!(
                                "{}  Full Screen + Cam Bottom-Right (PiP)",
                                icons::DEVICE_DESKTOP
                            ))
                            .clicked()
                        {
                            app.apply_quick_screen_template(
                                QuickScreenTemplate::FullScreenCamBottomRight,
                            );
                            ui.close_menu();
                        }
                        if ui
                            .button(format!(
                                "{}  Full Screen + Cam Bottom-Left (PiP)",
                                icons::DEVICE_DESKTOP
                            ))
                            .clicked()
                        {
                            app.apply_quick_screen_template(
                                QuickScreenTemplate::FullScreenCamBottomLeft,
                            );
                            ui.close_menu();
                        }
                        if ui
                            .button(format!(
                                "{}  Full Screen + Cam Top-Right (PiP)",
                                icons::DEVICE_DESKTOP
                            ))
                            .clicked()
                        {
                            app.apply_quick_screen_template(
                                QuickScreenTemplate::FullScreenCamTopRight,
                            );
                            ui.close_menu();
                        }
                        if ui
                            .button(format!(
                                "{}  Side-by-Side Split (Screen + Camera)",
                                icons::LAYOUT_COLUMNS
                            ))
                            .clicked()
                        {
                            app.apply_quick_screen_template(QuickScreenTemplate::SideBySideSplit);
                            ui.close_menu();
                        }
                        if ui
                            .button(format!(
                                "{}  Full Screen Only (Hide Camera)",
                                icons::MAXIMIZE
                            ))
                            .clicked()
                        {
                            app.apply_quick_screen_template(QuickScreenTemplate::FullScreenOnly);
                            ui.close_menu();
                        }
                    },
                );

                // Workspace / View menu for panel minimization
                ui.menu_button(format!("{} Panels", icons::LAYOUT_COLUMNS), |ui| {
                    ui.set_min_width(195.0);
                    ui.label(RichText::new("Workspace Mode").small().color(p.text_muted));
                    if ui
                        .checkbox(
                            &mut app.settings.panels.studio_mode,
                            "Studio Mode (Dual Preview)",
                        )
                        .changed()
                    {
                        let _ = app.settings.save();
                    }
                    ui.separator();
                    ui.label(RichText::new("Dock Panels").small().color(p.text_muted));
                    let mut changed = false;
                    changed |= ui
                        .checkbox(&mut app.settings.panels.show_scenes, "Scenes Panel")
                        .changed();
                    changed |= ui
                        .checkbox(&mut app.settings.panels.show_sources, "Source Panel")
                        .changed();
                    changed |= ui
                        .checkbox(&mut app.settings.panels.show_audio_mixer, "Audio Mixer")
                        .changed();
                    changed |= ui
                        .checkbox(
                            &mut app.settings.panels.show_recording_controls,
                            "Controls Panel",
                        )
                        .changed();
                    changed |= ui
                        .checkbox(
                            &mut app.settings.panels.show_library_drawer,
                            "Recording Library Drawer",
                        )
                        .changed();
                    if changed {
                        let _ = app.settings.save();
                    }
                });

                // Studio Mode quick pill
                let (studio_label, studio_icon) = if app.settings.panels.studio_mode {
                    ("Studio Mode: ON", icons::LAYOUT_COLUMNS)
                } else {
                    ("Studio Mode: Single", icons::LAYOUT_COLUMNS)
                };
                let studio_btn = crate::ui::button_3d::Button3D::new(studio_label)
                    .icon(studio_icon)
                    .selected(app.settings.panels.studio_mode)
                    .min_size(Vec2::new(0.0, 22.0))
                    .tooltip("Toggle Dual Preview + Program Studio workspace");
                if ui.add(studio_btn).clicked() {
                    app.settings.panels.studio_mode = !app.settings.panels.studio_mode;
                    let _ = app.settings.save();
                }

                // Smooth dynamic updater badge right beside Studio Mode
                let updater_badge = {
                    let st = app
                        .updater
                        .lock()
                        .unwrap_or_else(|poisoned| poisoned.into_inner());
                    match st.status {
                        crate::platform::updater::UpdateStatus::UpdateAvailable { .. } => {
                            Some(("Update Available · Update Now".to_string(), icons::SPARKLES, "A new version of NEXORA Studio is available! Click to open Update Preferences."))
                        }
                        crate::platform::updater::UpdateStatus::Downloading { progress, .. } => {
                            Some((format!("Downloading Update ({:.0}%)...", progress * 100.0), icons::CLOUD_DOWNLOAD, "Download in progress. Click to view details."))
                        }
                        crate::platform::updater::UpdateStatus::ReadyToRestart { .. } => {
                            Some(("Update Ready · Restart Now".to_string(), icons::REFRESH, "Update downloaded successfully! Click to install and restart."))
                        }
                        _ => None,
                    }
                };

                if let Some((badge_label, badge_icon, badge_tooltip)) = updater_badge {
                    ui.add_space(4.0);
                    let badge_btn = crate::ui::button_3d::Button3D::success(&badge_label)
                        .icon(badge_icon)
                        .min_size(Vec2::new(0.0, 22.0))
                        .tooltip(badge_tooltip);

                    if ui.add(badge_btn).clicked() {
                        app.show_settings_dialog = true;
                        app.settings_category = SettingsCategory::Update;
                    }
                }

                // Right-aligned indicators and controls
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    // Settings Dialog trigger
                    let settings_btn = crate::ui::button_3d::Button3D::new("Settings")
                        .icon(icons::SETTINGS)
                        .min_size(Vec2::new(0.0, 22.0))
                        .tooltip("Configure video resolution, FPS, bitrate, and output path");

                    if ui.add(settings_btn).clicked() {
                        app.show_settings_dialog = !app.show_settings_dialog;
                    }

                    // Recording Library Drawer toggle
                    let lib_btn = crate::ui::button_3d::Button3D::new("Library")
                        .icon(icons::MOVIE)
                        .min_size(Vec2::new(0.0, 22.0))
                        .selected(app.settings.panels.show_library_drawer)
                        .tooltip("Toggle Recording Library side drawer");

                    if ui.add(lib_btn).clicked() {
                        app.settings.panels.show_library_drawer =
                            !app.settings.panels.show_library_drawer;
                        if app.settings.panels.show_library_drawer {
                            app.media_library
                                .scan_directory(&app.settings.output_directory);
                        }
                        let _ = app.settings.save();
                    }

                    // Theme toggle (Dark / Light)
                    let (theme_label, theme_icon) = match app.settings.theme {
                        ThemeMode::Dark => ("Light Mode", icons::SUN),
                        ThemeMode::Light => ("Dark Mode", icons::MOON),
                    };
                    let theme_btn = crate::ui::button_3d::Button3D::new(theme_label)
                        .icon(theme_icon)
                        .min_size(Vec2::new(0.0, 22.0))
                        .tooltip("Switch between Dark Mode and Light Mode across all panels");

                    if ui.add(theme_btn).clicked() {
                        app.settings.theme.toggle();
                        apply_studio_theme(ctx, app.settings.theme);
                        let _ = app.settings.save();
                    }

                    ui.separator();

                    // Live Recording Status Indicator (Precisely centered timer, dot, and status label)
                    let (status_color, status_label) = match app.recording.status {
                        RecordingStatus::Idle => (
                            p.text_muted,
                            "STANDBY",
                        ),
                        RecordingStatus::Recording => (
                            p.rec_red,
                            "REC",
                        ),
                        RecordingStatus::Paused => (
                            p.pause_amber,
                            "PAUSED",
                        ),
                    };

                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;

                        // 1. Status label ("STANDBY" / "REC" / "PAUSED") - added first so it appears on the right in right-to-left layout
                        ui.label(
                            RichText::new(status_label)
                                .size(12.0)
                                .color(status_color),
                        );

                        // 2. Status Dot - mathematically centered between label and time readout
                        let (dot_rect, _) = ui.allocate_exact_size(
                            egui::vec2(7.0, 7.0),
                            egui::Sense::hover(),
                        );
                        ui.painter().circle_filled(
                            dot_rect.center(),
                            3.5,
                            status_color,
                        );

                        // 3. Time readout ("00:00:00") - added last so it appears on the left in right-to-left layout
                        ui.label(
                            RichText::new(app.recording.formatted_timer())
                                .monospace()
                                .size(12.0)
                                .color(p.text_primary),
                        );
                    });
                });
            });
        });
}

