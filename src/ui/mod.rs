pub mod components;
pub mod layout;
pub mod pages;
pub mod theme;
pub mod visualization;

use std::fmt;
use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use iced::keyboard::{self, Key, key::Named};
use iced::widget::operation::focus;
use iced::widget::text_editor;
use iced::{Element, Size, Subscription, Task, Theme, window};

use crate::audio::{AudioEngine, AudioEvent, OutputDevice};
use crate::dsp::analyzer::SpectrumAnalyzer;
use crate::dsp::biquad::{
    BALANCE_MAX, BALANCE_MIN, EFFECT_MAX, EFFECT_MIN, FILTER_Q_MAX, FILTER_Q_MIN, MASTER_GAIN_MAX,
    MASTER_GAIN_MIN, VOLUME_LEVELING_MAX, VOLUME_LEVELING_MIN, default_frequencies_for_bands,
    evaluate_eq_response_db, snap_band_count,
};
use crate::dsp::{DspCommand, EffectKind};
use crate::instance::SingleInstance;
use crate::presets::{
    AppSettings, Preset, ThemeMode, config_dir, delete_user_preset, export_preset_json,
    import_preset_json, load_all_presets, load_settings, migrate_settings_preset_names,
    rename_user_preset, sanitize_preset_name, save_settings, save_settings_async, save_user_preset,
    unique_json_path, unique_preset_name, write_file_atomic,
};
use crate::tray::{TrayAction, TrayController, TraySnapshot};
use crate::ui::components::command_palette::{
    PALETTE_INPUT_ID, PaletteAction, PaletteItem, build_palette_items, command_palette_overlay,
};
use crate::ui::components::dialog::{MODAL_INPUT_ID, preset_modal_dialog};
use crate::ui::layout::application_shell::application_shell;
use crate::ui::pages::audio::audio_page;
use crate::ui::pages::devices::devices_page;
use crate::ui::pages::presets::presets_page;
use crate::ui::pages::settings::settings_page;
use crate::ui::theme::colors::ThemeTokens;
use crate::ui::theme::spacing::SIDEBAR_BREAKPOINT;
use crate::ui::theme::{app_window_icon, resolve_tokens, to_iced_theme};
use crate::ui::visualization::equalizer::EqInteraction;

pub const PRO_SIZE: Size = Size::new(1280.0, 820.0);
pub const PRO_MIN_SIZE: Size = Size::new(960.0, 640.0);
const EQ_RESP_SAMPLES: usize = 140;

pub fn main_window_settings() -> window::Settings {
    window::Settings {
        size: PRO_SIZE,
        min_size: Some(PRO_MIN_SIZE),
        resizable: true,
        decorations: true,
        exit_on_close_request: false,
        icon: app_window_icon(),
        ..Default::default()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NavPage {
    Audio,
    Presets,
    Devices,
    Settings,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PresetFilter {
    All,
    Factory,
    User,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AbSlot {
    A,
    B,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceChoice {
    pub node_name: Option<String>,
    pub label: String,
}

impl fmt::Display for DeviceChoice {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.label)
    }
}

#[derive(Debug, Clone)]
pub enum PresetModal {
    SaveNew {
        input: String,
        error: Option<String>,
    },
    Rename {
        target: String,
        input: String,
        error: Option<String>,
    },
    ConfirmDelete(String),
}

#[derive(Debug, Clone)]
pub struct StatusNotice {
    pub text: String,
    pub is_error: bool,
    pub expires_at: Option<Instant>,
}

#[derive(Debug, Clone)]
pub enum Message {
    Noop,
    FrameTick,
    BackgroundTick,
    TogglePower,
    ToggleEqOn,
    SelectAbSlot(AbSlot),
    Navigate(NavPage),
    ToggleSidebar,
    WindowResized(Size),
    SystemThemeChanged(iced::theme::Mode),
    SetThemeMode(ThemeMode),
    ToggleShowSpectrum,
    ToggleCloseToTray,
    ToggleStartBypassed,
    ToggleLimiter,
    SetVisualizerFps(u32),
    ToggleEqConfig,
    SaveCurrentOrAs,
    RevertPreset,
    SelectPreset(String),
    SelectOutputNode(Option<String>),
    SetAsDefaultSink,
    BindDevicePreset(String, Option<String>),
    SetEffect(EffectKind, f32),
    EqChanged(EqInteraction),
    SetBandCount(usize),
    SetMasterGain(f32),
    SetVolumeLeveling(f32),
    SetFilterQ(f32),
    SetBalance(f32),
    RestoreEqDefaults,
    OpenSaveModal,
    OpenRenameModalFor(String),
    OpenDeleteModalFor(String),
    ModalInputChanged(String),
    ModalConfirm,
    ModalCancel,
    PresetsPageQueryChanged(String),
    SetPresetFilter(PresetFilter),
    DuplicatePreset(String),
    ExportPreset(String),
    ToggleImportPanel,
    ImportEditorAction(text_editor::Action),
    ImportJsonSubmit,
    PaletteOpen,
    PaletteClose,
    PaletteQueryChanged(String),
    PaletteMove(isize),
    PaletteConfirm,
    PaletteExecuteIndex(usize),
    KeyboardEvent(keyboard::Event),
    DismissStatusNote,
    QuitApp,
    WindowClosed(window::Id),
    WindowDestroyed(window::Id),
    ScreenshotCaptured(window::Screenshot),
}

pub struct RustFxApp {
    audio: AudioEngine,
    dsp_desynced: bool,
    is_default_sink: bool,
    analyzer: SpectrumAnalyzer,
    display_bands: [f32; 10],
    spectrum_active: bool,
    hovered_eq_freq: Option<f32>,
    spec_rx: Option<rtrb::Consumer<f32>>,
    clipped_flag: Arc<AtomicBool>,
    clip_hold_until: Option<Instant>,
    tray: Option<TrayController>,
    instance: Option<SingleInstance>,
    presets: Vec<Preset>,
    cached_preset_names: Vec<String>,
    cached_auto_preset_choices: Vec<String>,
    current: Preset,
    preset_baseline: Option<Preset>,
    ab_slot: AbSlot,
    ab_backup: Option<Preset>,
    power_on: bool,
    active_page: NavPage,
    window_width: f32,
    system_theme_mode: iced::theme::Mode,
    cached_tokens: ThemeTokens,
    cached_iced_theme: Theme,
    outputs: Vec<OutputDevice>,
    cached_device_choices: Vec<DeviceChoice>,
    cached_selected_device: Option<DeviceChoice>,
    selected_output: Option<String>,
    sample_rate: u32,
    eq_eval_freqs: Vec<f32>,
    cached_eq_resp_db: Vec<f32>,
    modal: Option<PresetModal>,
    eq_config_open: bool,
    presets_page_query: String,
    preset_filter: PresetFilter,
    import_open: bool,
    import_editor: text_editor::Content,
    palette_open: bool,
    palette_query: String,
    palette_selected: usize,
    cached_palette_items: Vec<PaletteItem>,
    main_window: Option<window::Id>,
    window_minimized: bool,
    pending_user_save_at: Option<Instant>,
    settings: AppSettings,
    screenshot_path: Option<PathBuf>,
    screenshot_frames: u32,
    screenshot_pending: bool,
    status_note: Option<StatusNotice>,
}

impl RustFxApp {
    pub fn boot(
        screenshot_path: Option<PathBuf>,
        instance: Option<SingleInstance>,
    ) -> (Self, Task<Message>) {
        let mut settings = load_settings();
        let (presets, skipped_presets) = load_all_presets();
        if migrate_settings_preset_names(&mut settings, &presets) && screenshot_path.is_none() {
            save_settings_async(settings.clone());
        }
        let active_preset = presets
            .iter()
            .find(|p| p.name == settings.selected_preset)
            .or_else(|| {
                presets
                    .iter()
                    .find(|p| p.name.eq_ignore_ascii_case(&settings.selected_preset))
            })
            .or_else(|| presets.first())
            .cloned()
            .expect("Built-in factory presets cannot be empty");

        let initial_power = if settings.start_bypassed {
            false
        } else {
            settings.power_on
        };

        let mut audio = AudioEngine::start(settings.selected_output.clone(), 48_000);
        let spec_rx = audio.take_spectrum_consumer();
        let clipped_flag = audio.clipped_flag();
        let mut dsp_desynced = false;
        dsp_desynced |= !audio.send_dsp_command(DspCommand::SetPower(initial_power));
        dsp_desynced |= !audio.send_dsp_command(DspCommand::SetLimiter(settings.limiter_enabled));
        dsp_desynced |=
            !audio.send_dsp_command(DspCommand::ApplyPreset(active_preset.to_rt_payload()));

        let tray = if screenshot_path.is_none() {
            Some(TrayController::start(TraySnapshot {
                power_on: initial_power,
                eq_on: active_preset.eq_on,
                active_preset: active_preset.name.clone(),
                presets: presets.iter().map(|p| p.name.clone()).collect(),
                active_output: settings.selected_output.clone(),
                outputs: Vec::new(),
            }))
        } else {
            None
        };

        let tokens = resolve_tokens(settings.theme_mode, iced::theme::Mode::Dark);
        let iced_theme = to_iced_theme(tokens);

        let mut app = Self {
            audio,
            dsp_desynced,
            is_default_sink: false,
            analyzer: SpectrumAnalyzer::new(48_000.0),
            display_bands: [0.0; 10],
            spectrum_active: true,
            hovered_eq_freq: None,
            spec_rx,
            clipped_flag,
            clip_hold_until: None,
            tray,
            instance,
            presets,
            cached_preset_names: Vec::new(),
            cached_auto_preset_choices: Vec::new(),
            preset_baseline: Some(active_preset.clone()),
            current: active_preset,
            ab_slot: AbSlot::A,
            ab_backup: None,
            power_on: initial_power,
            active_page: NavPage::Audio,
            window_width: PRO_SIZE.width,
            system_theme_mode: iced::theme::Mode::Dark,
            cached_tokens: tokens,
            cached_iced_theme: iced_theme,
            outputs: Vec::new(),
            cached_device_choices: Vec::new(),
            cached_selected_device: None,
            selected_output: settings.selected_output.clone(),
            sample_rate: 48_000,
            eq_eval_freqs: Vec::with_capacity(EQ_RESP_SAMPLES),
            cached_eq_resp_db: Vec::new(),
            modal: None,
            eq_config_open: false,
            presets_page_query: String::new(),
            preset_filter: PresetFilter::All,
            import_open: false,
            import_editor: text_editor::Content::new(),
            palette_open: false,
            palette_query: String::new(),
            palette_selected: 0,
            cached_palette_items: Vec::new(),
            main_window: None,
            window_minimized: false,
            pending_user_save_at: None,
            settings,
            screenshot_path,
            screenshot_frames: 0,
            screenshot_pending: false,
            status_note: None,
        };
        if skipped_presets > 0 {
            app.set_notice(
                format!(
                    "Skipped {skipped_presets} invalid user preset file(s) in config directory"
                ),
                true,
            );
        }
        app.rebuild_preset_caches();
        app.rebuild_device_choices();
        app.rebuild_eq_resp_cache();

        let (win_id, open_task) = window::open(main_window_settings());
        app.main_window = Some(win_id);

        (app, open_task.discard())
    }

    pub fn title(&self) -> String {
        if self.power_on {
            "RustFx".to_string()
        } else {
            "RustFx (Bypassed)".to_string()
        }
    }

    pub fn title_window(&self, _id: window::Id) -> String {
        self.title()
    }

    pub fn iced_theme(&self) -> Theme {
        self.cached_iced_theme.clone()
    }

    pub fn theme_window(&self, _id: window::Id) -> Theme {
        self.iced_theme()
    }

    pub fn view_window(&self, _id: window::Id) -> Element<'_, Message> {
        self.view()
    }

    fn refresh_theme_cache(&mut self) {
        let tokens = resolve_tokens(self.settings.theme_mode, self.system_theme_mode);
        if tokens != self.cached_tokens {
            self.cached_tokens = tokens;
            self.cached_iced_theme = to_iced_theme(tokens);
        }
    }

    pub fn subscription(&self) -> Subscription<Message> {
        let needs_vsync = self.screenshot_path.is_some()
            || (!self.window_minimized
                && self.power_on
                && self.active_page == NavPage::Audio
                && self.settings.show_spectrum
                && (self.spectrum_active || self.clip_hold_until.is_some()));

        let tick_sub = if needs_vsync {
            if self.screenshot_path.is_some() {
                window::frames().map(|_| Message::FrameTick)
            } else {
                let frame_ms = if self.settings.visualizer_fps <= 30 {
                    33
                } else {
                    16
                };
                iced::time::every(Duration::from_millis(frame_ms)).map(|_| Message::FrameTick)
            }
        } else {
            let idle_ms = if self.window_minimized { 500 } else { 150 };
            iced::time::every(Duration::from_millis(idle_ms)).map(|_| Message::FrameTick)
        };

        Subscription::batch([
            tick_sub,
            iced::time::every(Duration::from_millis(250)).map(|_| Message::BackgroundTick),
            window::close_requests().map(Message::WindowClosed),
            window::close_events().map(Message::WindowDestroyed),
            window::resize_events().map(|(_id, size)| Message::WindowResized(size)),
            iced::system::theme_changes().map(Message::SystemThemeChanged),
            keyboard::listen().map(Message::KeyboardEvent),
        ])
    }

    fn send_dsp(&mut self, cmd: DspCommand) {
        if !self.audio.send_dsp_command(cmd) {
            self.dsp_desynced = true;
        }
    }

    fn resync_dsp_if_needed(&mut self) {
        if !self.dsp_desynced {
            return;
        }
        let ok = self
            .audio
            .send_dsp_command(DspCommand::SetPower(self.power_on))
            && self
                .audio
                .send_dsp_command(DspCommand::SetLimiter(self.settings.limiter_enabled))
            && self
                .audio
                .send_dsp_command(DspCommand::ApplyPreset(self.current.to_rt_payload()));
        if ok {
            self.dsp_desynced = false;
        }
    }

    fn sync_tray(&self) {
        if let Some(tray) = &self.tray {
            tray.update(TraySnapshot {
                power_on: self.power_on,
                eq_on: self.current.eq_on,
                active_preset: self.current.name.clone(),
                presets: self.cached_preset_names.clone(),
                active_output: self.selected_output.clone(),
                outputs: self
                    .outputs
                    .iter()
                    .map(|d| (d.name.clone(), d.description.clone()))
                    .collect(),
            });
        }
    }

    fn persist_settings(&mut self) {
        self.settings.selected_preset = self.current.name.clone();
        self.settings.power_on = self.power_on;
        self.settings.selected_output = self.selected_output.clone();
        save_settings_async(self.settings.clone());
    }

    fn rebuild_palette_cache(&mut self) {
        if self.palette_open {
            self.cached_palette_items =
                build_palette_items(&self.palette_query, &self.presets, self.power_on);
        }
    }

    fn rebuild_preset_caches(&mut self) {
        self.cached_preset_names = self.presets.iter().map(|p| p.name.clone()).collect();
        let mut auto = Vec::with_capacity(self.presets.len() + 1);
        auto.push("No Auto-Preset".to_string());
        auto.extend(self.cached_preset_names.iter().cloned());
        self.cached_auto_preset_choices = auto;
        self.rebuild_palette_cache();
    }

    fn apply_preset_by_name(&mut self, name: &str) -> bool {
        let _ = self.flush_user_preset_save();
        if let Some(preset) = self
            .presets
            .iter()
            .find(|p| p.name == name)
            .or_else(|| {
                self.presets
                    .iter()
                    .find(|p| p.name.eq_ignore_ascii_case(name))
            })
            .cloned()
        {
            self.current = preset;
            self.current.modified = false;
            self.preset_baseline = Some(self.current.clone());
            self.ab_slot = AbSlot::A;
            self.ab_backup = None;
            self.send_dsp(DspCommand::ApplyPreset(self.current.to_rt_payload()));
            self.rebuild_eq_resp_cache();
            self.persist_settings();
            self.sync_tray();
            true
        } else {
            false
        }
    }

    fn select_output_node(&mut self, node_name: Option<String>) {
        self.selected_output = node_name.clone();
        self.rebuild_selected_device_choice();
        self.audio.select_output(node_name.clone());
        if let Some(dev) = &node_name
            && let Some(bound_preset) = self.settings.device_presets.get(dev).cloned()
            && self.apply_preset_by_name(&bound_preset)
        {
            return;
        }
        self.persist_settings();
        self.sync_tray();
    }

    fn schedule_user_preset_save(&mut self) {
        self.current.modified = true;
        if !self.current.is_factory && self.ab_slot == AbSlot::A {
            self.pending_user_save_at = Some(Instant::now() + Duration::from_millis(400));
        }
    }

    fn flush_user_preset_save(&mut self) -> bool {
        self.pending_user_save_at = None;
        if !self.current.is_factory && self.ab_slot == AbSlot::A {
            self.current.modified = false;
            match save_user_preset(&self.current) {
                Ok(saved) => {
                    let eq_changed = saved.band_freqs != self.current.band_freqs
                        || saved.band_gains != self.current.band_gains;
                    self.current = saved.clone();
                    self.preset_baseline = Some(saved.clone());
                    if let Some(slot) = self
                        .presets
                        .iter_mut()
                        .find(|p| !p.is_factory && p.name == saved.name)
                    {
                        *slot = saved;
                    }
                    if eq_changed {
                        self.rebuild_eq_resp_cache();
                        self.send_dsp(DspCommand::ApplyPreset(self.current.to_rt_payload()));
                    }
                    true
                }
                Err(err) => {
                    self.current.modified = true;
                    self.set_notice(err, true);
                    false
                }
            }
        } else {
            true
        }
    }

    fn restore_or_open_window(&mut self) -> Task<Message> {
        self.window_minimized = false;
        if self.power_on {
            self.spectrum_active = true;
        }
        if let Some(id) = self.main_window {
            Task::batch([window::minimize(id, false), window::gain_focus(id)])
        } else {
            self.window_width = PRO_SIZE.width;
            let (id, open_task) = window::open(main_window_settings());
            self.main_window = Some(id);
            open_task.discard()
        }
    }

    fn flush_before_exit(&mut self) {
        let _ = self.flush_user_preset_save();
        self.settings.selected_preset = self.current.name.clone();
        self.settings.power_on = self.power_on;
        self.settings.selected_output = self.selected_output.clone();
        save_settings(&self.settings);
    }

    fn set_notice(&mut self, text: impl Into<String>, is_error: bool) {
        self.status_note = Some(StatusNotice {
            text: text.into(),
            is_error,
            expires_at: if is_error {
                None
            } else {
                Some(Instant::now() + Duration::from_secs(4))
            },
        });
    }

    fn rebuild_device_choices(&mut self) {
        let mut choices = Vec::with_capacity(self.outputs.len() + 1);
        choices.push(DeviceChoice {
            node_name: None,
            label: "Auto (Default)".to_string(),
        });
        for dev in &self.outputs {
            choices.push(DeviceChoice {
                node_name: Some(dev.name.clone()),
                label: dev.description.clone(),
            });
        }
        self.cached_device_choices = choices;
        self.rebuild_selected_device_choice();
    }

    /// Recomputes piecewise-log evaluation frequencies so each sample `s` on the EQ
    /// response curve aligns exactly with the visual x-coordinate of the EQ band columns.
    fn rebuild_eq_resp_cache(&mut self) {
        let freqs = &self.current.band_freqs;
        self.eq_eval_freqs.clear();
        if freqs.len() >= 2 {
            let segs = freqs.len() - 1;
            for s in 0..EQ_RESP_SAMPLES {
                let u = s as f32 / (EQ_RESP_SAMPLES - 1) as f32 * segs as f32;
                let idx = (u.floor() as usize).min(segs - 1);
                let frac = u - idx as f32;
                let f0 = freqs[idx].max(20.0).ln();
                let f1 = freqs[idx + 1].max(20.0).ln();
                self.eq_eval_freqs.push((f0 + (f1 - f0) * frac).exp());
            }
        } else {
            let f = freqs.first().copied().unwrap_or(1000.0).max(20.0);
            self.eq_eval_freqs.resize(EQ_RESP_SAMPLES, f);
        }

        self.cached_eq_resp_db = evaluate_eq_response_db(
            self.sample_rate as f32,
            &self.current.band_freqs,
            &self.current.band_gains,
            self.current.filter_q,
            &self.eq_eval_freqs,
        );
    }

    fn rebuild_selected_device_choice(&mut self) {
        self.cached_selected_device = match &self.selected_output {
            None => Some(DeviceChoice {
                node_name: None,
                label: "Auto (Default)".to_string(),
            }),
            Some(target) => self
                .outputs
                .iter()
                .find(|d| d.name == *target)
                .map(|d| DeviceChoice {
                    node_name: Some(d.name.clone()),
                    label: d.description.clone(),
                })
                .or_else(|| {
                    Some(DeviceChoice {
                        node_name: None,
                        label: "Auto (Default)".to_string(),
                    })
                }),
        };
    }

    fn any_text_input_active(&self) -> bool {
        self.palette_open
            || self.modal.is_some()
            || self.import_open
            || self.active_page == NavPage::Presets
    }

    fn handle_key_event(&mut self, event: keyboard::Event) -> Task<Message> {
        let keyboard::Event::KeyPressed { key, modifiers, .. } = event else {
            return Task::none();
        };

        let ctrl = modifiers.control() || modifiers.command();

        if matches!(key, Key::Named(Named::Escape)) {
            if self.palette_open {
                return self.update(Message::PaletteClose);
            }
            if self.modal.is_some() {
                return self.update(Message::ModalCancel);
            }
            if self.import_open {
                self.import_open = false;
                return Task::none();
            }
            if self.eq_config_open {
                self.eq_config_open = false;
                return Task::none();
            }
            return Task::none();
        }

        if self.modal.is_some() {
            return Task::none();
        }

        if ctrl && matches!(key, Key::Named(Named::Space)) {
            return self.update(Message::TogglePower);
        }

        if ctrl && matches!(&key, Key::Character(c) if c.eq_ignore_ascii_case("k")) {
            return if self.palette_open {
                self.update(Message::PaletteClose)
            } else {
                self.update(Message::PaletteOpen)
            };
        }

        if self.palette_open {
            match key {
                Key::Named(Named::ArrowDown) => return self.update(Message::PaletteMove(1)),
                Key::Named(Named::ArrowUp) => return self.update(Message::PaletteMove(-1)),
                _ => return Task::none(),
            }
        }

        if ctrl {
            match &key {
                Key::Character(c) if c == "1" => {
                    return self.update(Message::Navigate(NavPage::Audio));
                }
                Key::Character(c) if c == "2" => {
                    return self.update(Message::Navigate(NavPage::Presets));
                }
                Key::Character(c) if c == "3" => {
                    return self.update(Message::Navigate(NavPage::Devices));
                }
                Key::Character(c) if c == "4" || c == "," => {
                    return self.update(Message::Navigate(NavPage::Settings));
                }
                Key::Character(c) if c.eq_ignore_ascii_case("b") => {
                    return self.update(Message::ToggleSidebar);
                }
                Key::Character(c) if c.eq_ignore_ascii_case("a") && modifiers.shift() => {
                    let next = if self.ab_slot == AbSlot::A {
                        AbSlot::B
                    } else {
                        AbSlot::A
                    };
                    return self.update(Message::SelectAbSlot(next));
                }
                Key::Character(c) if c.eq_ignore_ascii_case("q") => {
                    return self.update(Message::QuitApp);
                }
                Key::Character(c) if c.eq_ignore_ascii_case("s") => {
                    if modifiers.shift() {
                        return self.update(Message::OpenSaveModal);
                    } else {
                        return self.update(Message::SaveCurrentOrAs);
                    }
                }
                _ => {}
            }
        }

        if matches!(key, Key::Named(Named::Space))
            && !ctrl
            && !modifiers.alt()
            && !self.any_text_input_active()
        {
            return self.update(Message::TogglePower);
        }

        Task::none()
    }

    fn execute_palette_action(&mut self, action: PaletteAction) -> Task<Message> {
        self.palette_open = false;
        match action {
            PaletteAction::Navigate(page) => self.update(Message::Navigate(page)),
            PaletteAction::TogglePower => self.update(Message::TogglePower),
            PaletteAction::ToggleEqOn => self.update(Message::ToggleEqOn),
            PaletteAction::ToggleAb => {
                let next = if self.ab_slot == AbSlot::A {
                    AbSlot::B
                } else {
                    AbSlot::A
                };
                self.update(Message::SelectAbSlot(next))
            }
            PaletteAction::SavePreset => self.update(Message::SaveCurrentOrAs),
            PaletteAction::SavePresetAs => self.update(Message::OpenSaveModal),
            PaletteAction::ToggleSidebar => self.update(Message::ToggleSidebar),
            PaletteAction::SetAsDefaultSink => self.update(Message::SetAsDefaultSink),
            PaletteAction::QuitApp => self.update(Message::QuitApp),
            PaletteAction::SelectPreset(name) => self.update(Message::SelectPreset(name)),
        }
    }

    fn poll_background(&mut self) -> Task<Message> {
        self.resync_dsp_if_needed();

        let now = Instant::now();
        if let Some(note) = &self.status_note
            && let Some(exp) = note.expires_at
            && now >= exp
        {
            self.status_note = None;
        }

        let live_sr = self.audio.active_sample_rate();
        if live_sr != self.sample_rate {
            self.sample_rate = live_sr;
            self.analyzer.set_sample_rate(live_sr as f32);
            self.rebuild_eq_resp_cache();
        }

        if let Some(deadline) = self.pending_user_save_at
            && now >= deadline
        {
            let _ = self.flush_user_preset_save();
        }

        while let Some(ev) = self.audio.try_recv_event() {
            match ev {
                AudioEvent::DevicesChanged(devs) => {
                    self.outputs = devs;
                    self.rebuild_device_choices();
                    self.sync_tray();
                }
                AudioEvent::DefaultSinkChanged(is_def) => {
                    self.is_default_sink = is_def;
                }
                AudioEvent::EngineReady => {}
                AudioEvent::EngineError(err) => {
                    self.set_notice(err, true);
                }
            }
        }

        let mut tray_tasks: Vec<Task<Message>> = Vec::new();
        if self
            .instance
            .as_ref()
            .is_some_and(SingleInstance::try_recv_show)
        {
            tray_tasks.push(self.restore_or_open_window());
        }
        while let Some(act) = self.tray.as_ref().and_then(|t| t.try_recv()) {
            match act {
                TrayAction::ShowWindow => {
                    tray_tasks.push(self.restore_or_open_window());
                }
                TrayAction::TogglePower => {
                    tray_tasks.push(self.update(Message::TogglePower));
                }
                TrayAction::ToggleEqOn => {
                    tray_tasks.push(self.update(Message::ToggleEqOn));
                }
                TrayAction::SelectPreset(name) => {
                    self.apply_preset_by_name(&name);
                }
                TrayAction::SelectOutput(out) => {
                    self.select_output_node(out);
                }
                TrayAction::Quit => {
                    self.flush_before_exit();
                    return iced::exit();
                }
            }
        }
        if !tray_tasks.is_empty() {
            return Task::batch(tray_tasks);
        }
        Task::none()
    }

    pub fn update(&mut self, msg: Message) -> Task<Message> {
        match msg {
            Message::Noop => Task::none(),
            Message::BackgroundTick => self.poll_background(),
            Message::FrameTick => {
                let show_spec = !self.window_minimized
                    && self.active_page == NavPage::Audio
                    && self.settings.show_spectrum;
                if let Some(rx) = &mut self.spec_rx {
                    if show_spec {
                        self.spectrum_active = self.analyzer.update_from_ring(rx, self.power_on);
                        self.display_bands = *self.analyzer.bands();
                    } else {
                        let avail = rx.slots();
                        if avail > 0
                            && let Ok(chunk) = rx.read_chunk(avail)
                        {
                            chunk.commit_all();
                        }
                        self.spectrum_active = false;
                    }
                }

                if self.clipped_flag.swap(false, Ordering::Relaxed) {
                    self.clip_hold_until = Some(Instant::now() + Duration::from_millis(350));
                } else if let Some(until) = self.clip_hold_until
                    && Instant::now() >= until
                {
                    self.clip_hold_until = None;
                }

                if self.screenshot_path.is_some() && !self.screenshot_pending {
                    self.screenshot_frames += 1;
                    if self.screenshot_frames >= 30 {
                        self.screenshot_pending = true;
                        if let Some(id) = self.main_window {
                            return window::screenshot(id).map(Message::ScreenshotCaptured);
                        }
                        return iced::exit();
                    }
                }

                Task::none()
            }
            Message::TogglePower => {
                self.power_on = !self.power_on;
                if self.power_on {
                    self.spectrum_active = true;
                }
                self.send_dsp(DspCommand::SetPower(self.power_on));
                self.persist_settings();
                self.sync_tray();
                Task::none()
            }
            Message::ToggleEqOn => {
                self.current.eq_on = !self.current.eq_on;
                if !self.current.eq_on {
                    self.hovered_eq_freq = None;
                }
                self.send_dsp(DspCommand::SetEqOn(self.current.eq_on));
                self.schedule_user_preset_save();
                self.sync_tray();
                Task::none()
            }
            Message::SelectAbSlot(slot) => {
                if self.ab_slot == slot {
                    return Task::none();
                }
                if self.ab_slot == AbSlot::A && self.pending_user_save_at.is_some() {
                    let _ = self.flush_user_preset_save();
                }
                self.pending_user_save_at = None;
                let baseline = self
                    .ab_backup
                    .take()
                    .or_else(|| self.preset_baseline.clone())
                    .or_else(|| {
                        self.presets
                            .iter()
                            .find(|p| p.name == self.current.name)
                            .cloned()
                    })
                    .unwrap_or_else(|| self.current.clone());
                self.ab_backup = Some(self.current.clone());
                self.current = baseline;
                self.ab_slot = slot;
                if self.ab_slot == AbSlot::A && self.current.modified && !self.current.is_factory {
                    self.schedule_user_preset_save();
                }
                self.rebuild_eq_resp_cache();
                self.send_dsp(DspCommand::ApplyPreset(self.current.to_rt_payload()));
                self.sync_tray();
                Task::none()
            }
            Message::Navigate(page) => {
                self.active_page = page;
                if page == NavPage::Audio && self.power_on {
                    self.spectrum_active = true;
                }
                Task::none()
            }
            Message::ToggleSidebar => {
                if self.window_width >= SIDEBAR_BREAKPOINT {
                    self.settings.sidebar_collapsed = !self.settings.sidebar_collapsed;
                    self.persist_settings();
                }
                Task::none()
            }
            Message::WindowResized(size) => {
                self.window_width = size.width;
                Task::none()
            }
            Message::SystemThemeChanged(mode) => {
                self.system_theme_mode = mode;
                self.refresh_theme_cache();
                Task::none()
            }
            Message::SetThemeMode(mode) => {
                self.settings.theme_mode = mode;
                self.refresh_theme_cache();
                self.persist_settings();
                Task::none()
            }
            Message::ToggleShowSpectrum => {
                self.settings.show_spectrum = !self.settings.show_spectrum;
                self.persist_settings();
                Task::none()
            }
            Message::ToggleCloseToTray => {
                self.settings.close_to_tray = !self.settings.close_to_tray;
                self.persist_settings();
                Task::none()
            }
            Message::ToggleStartBypassed => {
                self.settings.start_bypassed = !self.settings.start_bypassed;
                self.persist_settings();
                Task::none()
            }
            Message::ToggleLimiter => {
                self.settings.limiter_enabled = !self.settings.limiter_enabled;
                self.send_dsp(DspCommand::SetLimiter(self.settings.limiter_enabled));
                self.persist_settings();
                Task::none()
            }
            Message::SetVisualizerFps(fps) => {
                self.settings.visualizer_fps = if fps <= 30 { 30 } else { 60 };
                self.persist_settings();
                Task::none()
            }
            Message::ToggleEqConfig => {
                self.eq_config_open = !self.eq_config_open;
                Task::none()
            }
            Message::SaveCurrentOrAs => {
                if self.current.is_factory {
                    return self.update(Message::OpenSaveModal);
                }
                self.ab_slot = AbSlot::A;
                self.ab_backup = None;
                if self.flush_user_preset_save() {
                    self.preset_baseline = Some(self.current.clone());
                    self.set_notice(format!("Saved \"{}\"", self.current.name), false);
                }
                Task::none()
            }
            Message::RevertPreset => {
                self.pending_user_save_at = None;
                let name = self.current.name.clone();
                if let Some(orig) = self
                    .preset_baseline
                    .clone()
                    .or_else(|| self.presets.iter().find(|p| p.name == name).cloned())
                {
                    self.current = orig;
                    self.current.modified = false;
                    self.ab_slot = AbSlot::A;
                    self.ab_backup = None;
                    if !self.current.is_factory {
                        let _ = self.flush_user_preset_save();
                    }
                    self.rebuild_eq_resp_cache();
                    self.send_dsp(DspCommand::ApplyPreset(self.current.to_rt_payload()));
                    self.sync_tray();
                }
                Task::none()
            }
            Message::SelectPreset(name) => {
                self.apply_preset_by_name(&name);
                Task::none()
            }
            Message::SelectOutputNode(node_name) => {
                self.select_output_node(node_name);
                Task::none()
            }
            Message::SetAsDefaultSink => {
                self.audio.set_as_default_sink();
                self.set_notice("Requested PipeWire to set RustFx as default sink", false);
                Task::none()
            }
            Message::BindDevicePreset(dev_name, preset_name) => {
                if let Some(p) = preset_name {
                    self.settings.device_presets.insert(dev_name, p);
                } else {
                    self.settings.device_presets.remove(&dev_name);
                }
                self.persist_settings();
                Task::none()
            }
            Message::SetEffect(kind, val) => {
                let v = val.round().clamp(EFFECT_MIN, EFFECT_MAX);
                self.current.effects[kind as usize] = v;
                self.current.effect_enabled[kind as usize] = v > 0.0;
                self.send_dsp(DspCommand::SetEffect {
                    kind,
                    value: v,
                    enabled: v > 0.0,
                });
                self.schedule_user_preset_save();
                Task::none()
            }
            Message::EqChanged(interaction) => {
                match interaction {
                    EqInteraction::SetGain { band, gain_db } => {
                        if let Some(slot) = self.current.band_gains.get_mut(band) {
                            *slot = gain_db;
                            self.rebuild_eq_resp_cache();
                            self.send_dsp(DspCommand::SetEqBandGain {
                                band,
                                boost_db: gain_db,
                            });
                            self.schedule_user_preset_save();
                        }
                    }
                    EqInteraction::SetFreq { band, freq_hz } => {
                        if let Some(slot) = self.current.band_freqs.get_mut(band) {
                            *slot = freq_hz;
                            self.hovered_eq_freq = Some(freq_hz);
                            let out_of_order =
                                self.current.band_freqs.windows(2).any(|w| w[0] > w[1]);
                            if out_of_order {
                                let n = self
                                    .current
                                    .band_freqs
                                    .len()
                                    .min(self.current.band_gains.len());
                                let mut pairs: Vec<(f32, f32)> = (0..n)
                                    .map(|i| {
                                        (self.current.band_freqs[i], self.current.band_gains[i])
                                    })
                                    .collect();
                                pairs.sort_by(|a, b| a.0.total_cmp(&b.0));
                                for (i, (f, g)) in pairs.into_iter().enumerate() {
                                    self.current.band_freqs[i] = f;
                                    self.current.band_gains[i] = g;
                                }
                                self.rebuild_eq_resp_cache();
                                self.send_dsp(DspCommand::ApplyPreset(
                                    self.current.to_rt_payload(),
                                ));
                            } else {
                                self.rebuild_eq_resp_cache();
                                self.send_dsp(DspCommand::SetEqBandFreq { band, freq_hz });
                            }
                            self.schedule_user_preset_save();
                        }
                    }
                    EqInteraction::HoverFreq(freq) => {
                        self.hovered_eq_freq = freq;
                    }
                }
                Task::none()
            }
            Message::SetBandCount(count) => {
                let target = snap_band_count(count);
                if target == self.current.num_bands
                    && self.current.band_freqs.len() == target
                    && self.current.band_gains.len() == target
                {
                    return Task::none();
                }
                self.current.set_num_bands_remapped(target);
                self.rebuild_eq_resp_cache();
                self.send_dsp(DspCommand::ApplyPreset(self.current.to_rt_payload()));
                self.schedule_user_preset_save();
                Task::none()
            }
            Message::SetMasterGain(val) => {
                let v = val.clamp(MASTER_GAIN_MIN, MASTER_GAIN_MAX);
                self.current.master_gain = v;
                self.send_dsp(DspCommand::SetMasterGain(v));
                self.schedule_user_preset_save();
                Task::none()
            }
            Message::SetVolumeLeveling(val) => {
                let v = val.clamp(VOLUME_LEVELING_MIN, VOLUME_LEVELING_MAX);
                self.current.volume_leveling = v;
                self.send_dsp(DspCommand::SetVolumeLeveling(v));
                self.schedule_user_preset_save();
                Task::none()
            }
            Message::SetFilterQ(val) => {
                let v = val.clamp(FILTER_Q_MIN, FILTER_Q_MAX);
                self.current.filter_q = v;
                self.rebuild_eq_resp_cache();
                self.send_dsp(DspCommand::SetFilterQ(v));
                self.schedule_user_preset_save();
                Task::none()
            }
            Message::SetBalance(val) => {
                let v = val.clamp(BALANCE_MIN, BALANCE_MAX);
                self.current.balance = v;
                self.send_dsp(DspCommand::SetBalance(v));
                self.schedule_user_preset_save();
                Task::none()
            }
            Message::RestoreEqDefaults => {
                self.current.band_gains.fill(0.0);
                self.current.band_freqs =
                    default_frequencies_for_bands(self.current.num_bands).to_vec();
                self.current.filter_q = 1.0;
                self.rebuild_eq_resp_cache();
                self.send_dsp(DspCommand::ApplyPreset(self.current.to_rt_payload()));
                self.schedule_user_preset_save();
                Task::none()
            }
            Message::OpenSaveModal => {
                let suggested =
                    unique_preset_name(&format!("{} Copy", self.current.name), &self.presets);
                self.modal = Some(PresetModal::SaveNew {
                    input: suggested,
                    error: None,
                });
                focus(MODAL_INPUT_ID)
            }
            Message::OpenRenameModalFor(name) => {
                if self.presets.iter().any(|p| p.name == name && !p.is_factory) {
                    self.modal = Some(PresetModal::Rename {
                        target: name.clone(),
                        input: name,
                        error: None,
                    });
                    return focus(MODAL_INPUT_ID);
                }
                Task::none()
            }
            Message::OpenDeleteModalFor(name) => {
                if self.presets.iter().any(|p| p.name == name && !p.is_factory) {
                    self.modal = Some(PresetModal::ConfirmDelete(name));
                }
                Task::none()
            }
            Message::ModalInputChanged(val) => {
                match &mut self.modal {
                    Some(PresetModal::SaveNew { input, error })
                    | Some(PresetModal::Rename { input, error, .. }) => {
                        *input = val;
                        *error = None;
                    }
                    _ => {}
                }
                Task::none()
            }
            Message::ModalCancel => {
                self.modal = None;
                Task::none()
            }
            Message::ModalConfirm => {
                match &mut self.modal {
                    Some(PresetModal::SaveNew { input, error }) => {
                        let has_visible =
                            input.chars().any(|c| !c.is_control() && !c.is_whitespace());
                        if !has_visible {
                            *error = Some("Preset name cannot be empty".to_string());
                            return Task::none();
                        }
                        let name = sanitize_preset_name(input);
                        if self
                            .presets
                            .iter()
                            .any(|p| p.name.eq_ignore_ascii_case(&name))
                        {
                            *error = Some(format!("\"{name}\" already exists"));
                            return Task::none();
                        }
                        let mut to_save = self.current.clone();
                        to_save.name = name;
                        to_save.is_factory = false;
                        to_save.modified = false;
                        to_save.file_path = None;
                        self.modal = None;
                        match save_user_preset(&to_save) {
                            Ok(saved) => {
                                let saved_name = saved.name.clone();
                                if let Some(slot) = self
                                    .presets
                                    .iter_mut()
                                    .find(|p| !p.is_factory && p.name == saved.name)
                                {
                                    *slot = saved.clone();
                                } else {
                                    self.presets.push(saved.clone());
                                }
                                self.rebuild_preset_caches();
                                self.preset_baseline = Some(saved.clone());
                                self.current = saved;
                                self.ab_slot = AbSlot::A;
                                self.ab_backup = None;
                                self.pending_user_save_at = None;
                                self.persist_settings();
                                self.sync_tray();
                                self.set_notice(format!("Saved preset \"{saved_name}\""), false);
                            }
                            Err(err) => self.set_notice(err, true),
                        }
                    }
                    Some(PresetModal::Rename {
                        target,
                        input,
                        error,
                    }) => {
                        let has_visible =
                            input.chars().any(|c| !c.is_control() && !c.is_whitespace());
                        if !has_visible {
                            *error = Some("Preset name cannot be empty".to_string());
                            return Task::none();
                        }
                        let new_name = sanitize_preset_name(input);
                        let target_name = target.clone();
                        if !new_name.eq_ignore_ascii_case(&target_name)
                            && self
                                .presets
                                .iter()
                                .any(|p| p.name.eq_ignore_ascii_case(&new_name))
                        {
                            *error = Some(format!("\"{new_name}\" already exists"));
                            return Task::none();
                        }
                        self.modal = None;
                        if self.current.name == target_name && !self.current.is_factory {
                            let _ = self.flush_user_preset_save();
                        }
                        if let Some(src) = self
                            .presets
                            .iter()
                            .find(|p| p.name == target_name && !p.is_factory)
                            .cloned()
                        {
                            match rename_user_preset(&src, &new_name) {
                                Ok(renamed) => {
                                    if let Some(slot) = self
                                        .presets
                                        .iter_mut()
                                        .find(|p| p.name == target_name && !p.is_factory)
                                    {
                                        *slot = renamed.clone();
                                    }
                                    self.rebuild_preset_caches();
                                    let mut bindings_changed = false;
                                    for bound in self.settings.device_presets.values_mut() {
                                        if *bound == target_name {
                                            *bound = renamed.name.clone();
                                            bindings_changed = true;
                                        }
                                    }
                                    if let Some(base) = &mut self.preset_baseline
                                        && base.name == target_name
                                    {
                                        base.name = renamed.name.clone();
                                        base.file_path = renamed.file_path.clone();
                                    }
                                    if let Some(backup) = &mut self.ab_backup
                                        && backup.name == target_name
                                    {
                                        backup.name = renamed.name.clone();
                                        backup.file_path = renamed.file_path.clone();
                                    }
                                    if self.current.name == target_name {
                                        if self.ab_slot == AbSlot::A {
                                            self.current = renamed;
                                        } else {
                                            self.current.name = renamed.name;
                                            self.current.file_path = renamed.file_path;
                                        }
                                        self.persist_settings();
                                    } else if bindings_changed {
                                        self.persist_settings();
                                    }
                                    self.sync_tray();
                                }
                                Err(err) => self.set_notice(err, true),
                            }
                        }
                    }
                    Some(PresetModal::ConfirmDelete(target_name)) => {
                        let target_name = target_name.clone();
                        self.modal = None;
                        if let Some(target) = self
                            .presets
                            .iter()
                            .find(|p| p.name == target_name && !p.is_factory)
                            .cloned()
                        {
                            match delete_user_preset(&target) {
                                Ok(()) => {
                                    self.presets
                                        .retain(|p| !(p.name == target_name && !p.is_factory));
                                    self.rebuild_preset_caches();
                                    let prev_len = self.settings.device_presets.len();
                                    self.settings
                                        .device_presets
                                        .retain(|_, v| *v != target_name);
                                    if self.settings.device_presets.len() != prev_len {
                                        self.persist_settings();
                                    }
                                    if self.current.name == target_name
                                        && let Some(fallback) =
                                            self.presets.first().map(|p| p.name.clone())
                                    {
                                        self.pending_user_save_at = None;
                                        self.current.is_factory = true;
                                        self.apply_preset_by_name(&fallback);
                                    } else {
                                        self.sync_tray();
                                    }
                                }
                                Err(err) => self.set_notice(err, true),
                            }
                        }
                    }
                    None => {}
                }
                Task::none()
            }
            Message::PresetsPageQueryChanged(q) => {
                self.presets_page_query = q;
                Task::none()
            }
            Message::SetPresetFilter(f) => {
                self.preset_filter = f;
                Task::none()
            }
            Message::DuplicatePreset(name) => {
                let src_opt = if self.current.name == name {
                    Some(self.current.clone())
                } else {
                    self.presets.iter().find(|p| p.name == name).cloned()
                };
                if let Some(mut copy) = src_opt {
                    copy.name = unique_preset_name(&format!("{name} Copy"), &self.presets);
                    copy.is_factory = false;
                    copy.modified = false;
                    copy.file_path = None;
                    match save_user_preset(&copy) {
                        Ok(saved) => {
                            let name = saved.name.clone();
                            self.presets.push(saved);
                            self.rebuild_preset_caches();
                            self.set_notice(format!("Duplicated as \"{name}\""), false);
                            self.sync_tray();
                        }
                        Err(err) => self.set_notice(err, true),
                    }
                }
                Task::none()
            }
            Message::ExportPreset(name) => {
                let p_opt = if self.current.name == name {
                    Some(&self.current)
                } else {
                    self.presets.iter().find(|p| p.name == name)
                };
                if let Some(p) = p_opt {
                    match export_preset_json(p) {
                        Ok(json) => {
                            let dir = config_dir().join("exports");
                            if let Err(e) = fs::create_dir_all(&dir) {
                                self.set_notice(format!("Export dir error: {e}"), true);
                            } else {
                                let path = unique_json_path(&dir, &p.name);
                                match write_file_atomic(&path, &json) {
                                    Ok(()) => {
                                        self.set_notice(
                                            format!("Exported to {}", path.display()),
                                            false,
                                        );
                                    }
                                    Err(e) => {
                                        self.set_notice(format!("Export write error: {e}"), true);
                                    }
                                }
                            }
                        }
                        Err(e) => self.set_notice(e, true),
                    }
                }
                Task::none()
            }
            Message::ToggleImportPanel => {
                self.import_open = !self.import_open;
                if !self.import_open {
                    self.import_editor = text_editor::Content::new();
                }
                Task::none()
            }
            Message::ImportEditorAction(action) => {
                self.import_editor.perform(action);
                Task::none()
            }
            Message::ImportJsonSubmit => {
                let raw = self.import_editor.text();
                match import_preset_json(&raw, &self.presets) {
                    Ok(saved) => {
                        let name = saved.name.clone();
                        self.presets.push(saved);
                        self.rebuild_preset_caches();
                        self.import_open = false;
                        self.import_editor = text_editor::Content::new();
                        self.presets_page_query.clear();
                        self.preset_filter = PresetFilter::All;
                        self.set_notice(format!("Imported \"{name}\""), false);
                        self.sync_tray();
                    }
                    Err(e) => self.set_notice(e, true),
                }
                Task::none()
            }
            Message::PaletteOpen => {
                self.palette_open = true;
                self.palette_query.clear();
                self.palette_selected = 0;
                self.rebuild_palette_cache();
                focus(PALETTE_INPUT_ID)
            }
            Message::PaletteClose => {
                self.palette_open = false;
                self.cached_palette_items.clear();
                Task::none()
            }
            Message::PaletteQueryChanged(q) => {
                self.palette_query = q;
                self.palette_selected = 0;
                self.rebuild_palette_cache();
                Task::none()
            }
            Message::PaletteMove(delta) => {
                if self.cached_palette_items.is_empty() {
                    self.palette_selected = 0;
                } else {
                    let len = self.cached_palette_items.len() as isize;
                    let next = (self.palette_selected as isize + delta).rem_euclid(len);
                    self.palette_selected = next as usize;
                }
                Task::none()
            }
            Message::PaletteConfirm => {
                if !self.palette_open {
                    return Task::none();
                }
                if let Some(action) = self
                    .cached_palette_items
                    .get(self.palette_selected)
                    .map(|it| it.action.clone())
                {
                    return self.execute_palette_action(action);
                }
                Task::none()
            }
            Message::PaletteExecuteIndex(idx) => {
                if let Some(action) = self
                    .cached_palette_items
                    .get(idx)
                    .map(|it| it.action.clone())
                {
                    return self.execute_palette_action(action);
                }
                Task::none()
            }
            Message::KeyboardEvent(ev) => self.handle_key_event(ev),
            Message::DismissStatusNote => {
                self.status_note = None;
                Task::none()
            }
            Message::QuitApp => {
                self.flush_before_exit();
                iced::exit()
            }
            Message::WindowClosed(id) => {
                let tray_active = self.tray.as_ref().is_some_and(|t| t.is_active());
                if tray_active && self.settings.close_to_tray {
                    let _ = self.flush_user_preset_save();
                    self.window_minimized = true;
                    if self.main_window == Some(id) {
                        self.main_window = None;
                    }
                    window::close(id)
                } else {
                    self.flush_before_exit();
                    iced::exit()
                }
            }
            Message::WindowDestroyed(id) => {
                if self.main_window == Some(id) {
                    self.main_window = None;
                    self.window_minimized = true;
                    let tray_active = self.tray.as_ref().is_some_and(|t| t.is_active());
                    if self.screenshot_path.is_some()
                        || !(tray_active && self.settings.close_to_tray)
                    {
                        self.flush_before_exit();
                        return iced::exit();
                    }
                }
                Task::none()
            }
            Message::ScreenshotCaptured(shot) => {
                if let Some(path) = &self.screenshot_path
                    && let Some(img) = image::RgbaImage::from_raw(
                        shot.size.width,
                        shot.size.height,
                        shot.rgba.to_vec(),
                    )
                    && let Err(e) = img.save(path)
                {
                    eprintln!("Failed to save screenshot to {}: {e}", path.display());
                }
                iced::exit()
            }
        }
    }

    pub fn view(&self) -> Element<'_, Message> {
        let tokens = self.cached_tokens;
        let auto_collapsed = self.window_width < SIDEBAR_BREAKPOINT;
        let sidebar_compact = auto_collapsed || self.settings.sidebar_collapsed;
        let clipped = self
            .clip_hold_until
            .is_some_and(|until| Instant::now() < until);

        let page: Element<'_, Message> = match self.active_page {
            NavPage::Audio => audio_page(
                &self.current,
                &self.cached_preset_names,
                &self.cached_device_choices,
                self.cached_selected_device.clone(),
                &self.display_bands,
                &self.cached_eq_resp_db,
                self.hovered_eq_freq,
                self.power_on,
                self.settings.show_spectrum,
                clipped,
                self.ab_slot,
                self.eq_config_open,
                tokens,
            ),
            NavPage::Presets => presets_page(
                &self.presets,
                &self.current,
                &self.presets_page_query,
                self.preset_filter,
                self.import_open,
                &self.import_editor,
                tokens,
            ),
            NavPage::Devices => devices_page(
                &self.outputs,
                self.selected_output.as_deref(),
                self.is_default_sink,
                &self.cached_auto_preset_choices,
                &self.settings.device_presets,
                self.power_on,
                self.sample_rate,
                tokens,
            ),
            NavPage::Settings => settings_page(&self.settings, tokens),
        };

        let modal_overlay = self.modal.as_ref().map(|m| preset_modal_dialog(m, tokens));

        let palette_overlay = if self.palette_open {
            Some(command_palette_overlay(
                &self.palette_query,
                self.palette_selected
                    .min(self.cached_palette_items.len().saturating_sub(1)),
                &self.cached_palette_items,
                tokens,
            ))
        } else {
            None
        };

        application_shell(
            self.active_page,
            sidebar_compact,
            auto_collapsed,
            self.power_on,
            self.status_note.as_ref(),
            tokens,
            page,
            modal_overlay,
            palette_overlay,
        )
    }
}
