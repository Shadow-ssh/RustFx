//! Built-in RustFx factory presets on the standard ISO 10-band octave grid
//! plus user preset persistence in `$XDG_CONFIG_HOME/rustfx/presets/`.

use serde::{Deserialize, Serialize};
use std::fs::{self, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use crate::dsp::RtPresetPayload;
use crate::dsp::biquad::{
    BALANCE_MAX, BALANCE_MIN, EFFECT_MAX, EFFECT_MIN, EQ_FREQ_MAX, EQ_FREQ_MIN, EQ_GAIN_MAX,
    EQ_GAIN_MIN, FILTER_Q_MAX, FILTER_Q_MIN, FREQS_10, MASTER_GAIN_MAX, MASTER_GAIN_MIN,
    MAX_EQ_BANDS, VOLUME_LEVELING_MAX, VOLUME_LEVELING_MIN, default_frequencies_for_bands,
    snap_band_count,
};

fn default_effect_enabled() -> [bool; 5] {
    [true; 5]
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Preset {
    pub name: String,
    #[serde(default)]
    pub is_factory: bool,
    #[serde(default)]
    pub modified: bool,
    /// [Clarity, Ambience, Surround, DynamicBoost, BassBoost] in 0.0..=10.0
    pub effects: [f32; 5],
    #[serde(default = "default_effect_enabled")]
    pub effect_enabled: [bool; 5],
    pub eq_on: bool,
    pub num_bands: usize,
    pub band_freqs: Vec<f32>,
    pub band_gains: Vec<f32>,
    pub master_gain: f32,
    pub volume_leveling: f32,
    pub filter_q: f32,
    pub balance: f32,
    #[serde(skip)]
    pub file_path: Option<PathBuf>,
}

impl Preset {
    pub fn to_rt_payload(&self) -> RtPresetPayload {
        let mut band_freqs = [1000.0_f32; MAX_EQ_BANDS];
        let mut band_gains = [0.0_f32; MAX_EQ_BANDS];
        let n = self.num_bands.min(MAX_EQ_BANDS);
        for i in 0..n {
            if let Some(&f) = self.band_freqs.get(i) {
                band_freqs[i] = f;
            }
            if let Some(&g) = self.band_gains.get(i) {
                band_gains[i] = g;
            }
        }
        RtPresetPayload {
            effects: self.effects,
            effect_enabled: self.effect_enabled,
            eq_on: self.eq_on,
            num_bands: n,
            band_freqs,
            band_gains,
            master_gain: self.master_gain,
            volume_leveling: self.volume_leveling,
            filter_q: self.filter_q,
            balance: self.balance,
        }
    }

    pub fn set_num_bands_remapped(&mut self, new_bands: usize) {
        let new_bands = snap_band_count(new_bands);
        let old_n = self
            .num_bands
            .min(self.band_gains.len())
            .min(self.band_freqs.len());
        if old_n == 0 {
            self.num_bands = new_bands;
            self.band_freqs = default_frequencies_for_bands(new_bands).to_vec();
            self.band_gains = vec![0.0; new_bands];
            self.modified = true;
            return;
        }
        if old_n == new_bands
            && self.band_freqs.len() == new_bands
            && self.band_gains.len() == new_bands
        {
            return;
        }

        // Build sorted (log_freq, gain) curve from the preset's actual frequencies.
        let mut pts: Vec<(f32, f32)> = (0..old_n)
            .filter_map(|i| {
                let f = self.band_freqs[i];
                let g = self.band_gains[i];
                if f.is_finite() && f > 0.0 && g.is_finite() {
                    Some((f.clamp(EQ_FREQ_MIN, EQ_FREQ_MAX).ln(), g))
                } else {
                    None
                }
            })
            .collect();
        pts.sort_by(|a, b| a.0.total_cmp(&b.0));

        let target_freqs = default_frequencies_for_bands(new_bands);
        let mut new_gains = vec![0.0_f32; new_bands];
        if !pts.is_empty() {
            for (slot, &tf) in new_gains.iter_mut().zip(target_freqs.iter()) {
                let lt = tf.ln();
                let raw = if lt <= pts[0].0 {
                    pts[0].1
                } else if lt >= pts[pts.len() - 1].0 {
                    pts[pts.len() - 1].1
                } else {
                    let hi = pts.partition_point(|&(lf, _)| lf < lt);
                    let lo = hi.saturating_sub(1);
                    let (f0, g0) = pts[lo];
                    let (f1, g1) = pts[hi];
                    let span = (f1 - f0).max(1e-6);
                    g0 + (g1 - g0) * ((lt - f0) / span)
                };
                *slot = if raw.is_finite() {
                    ((raw * 2.0).round() * 0.5).clamp(EQ_GAIN_MIN, EQ_GAIN_MAX)
                } else {
                    0.0
                };
            }
        }
        self.num_bands = new_bands;
        self.band_freqs = target_freqs.to_vec();
        self.band_gains = new_gains;
        self.modified = true;
    }
}

/// Constructs a factory preset directly on the standard ISO 10-band grid (`FREQS_10`).
/// `effects`: `[Clarity, Ambience, Surround, DynamicBoost, BassBoost]` in `0.0..=10.0`.
/// `master_gain`: headroom trim (dB) keeping perceived loudness consistent across presets.
fn factory(name: &str, effects: [f32; 5], gains: [f32; 10], master_gain: f32) -> Preset {
    Preset {
        name: name.to_string(),
        is_factory: true,
        modified: false,
        effects,
        effect_enabled: effects.map(|v| v > 0.0),
        eq_on: true,
        num_bands: 10,
        band_freqs: FREQS_10.to_vec(),
        band_gains: gains.to_vec(),
        master_gain,
        volume_leveling: 0.0,
        filter_q: 1.0,
        balance: 0.0,
        file_path: None,
    }
}

pub fn factory_presets() -> Vec<Preset> {
    // Band order (FREQS_10):
    // [31.5, 63, 125, 250, 500, 1k, 2k, 4k, 8k, 16k] Hz
    // Effect order:
    // [Clarity, Ambience, Surround, DynamicBoost, BassBoost] in 0.0..=10.0
    vec![
        // --- 10 Base Presets ---
        factory(
            "General",
            [2.0, 0.0, 1.0, 2.0, 2.0],
            [0.0, 0.5, 0.5, 0.0, -0.5, 0.0, 0.5, 0.5, 0.5, 0.5],
            -1.0,
        ),
        factory(
            "Music",
            [3.0, 0.0, 3.0, 1.0, 3.0],
            [1.0, 1.0, 0.5, -0.5, -0.5, 0.0, 0.5, 1.0, 1.5, 2.0],
            -2.0,
        ),
        factory(
            "Voice",
            [1.0, 0.0, 0.0, 5.0, 0.0],
            [-6.0, -4.0, -1.5, 0.5, 1.5, 2.5, 2.5, 1.5, -1.0, -4.0],
            -1.5,
        ),
        factory(
            "Volume Boost",
            [1.0, 0.0, 0.0, 10.0, 0.0],
            [-1.5, 0.0, 0.0, 0.5, 1.0, 1.5, 1.5, 1.0, 0.0, 0.0],
            0.0,
        ),
        factory(
            "Gaming",
            [2.0, 0.0, 5.0, 4.0, 2.0],
            [0.0, 0.5, 0.0, -1.0, -0.5, 0.5, 2.0, 2.5, 1.5, 0.5],
            -2.0,
        ),
        factory(
            "Movies",
            [2.0, 2.0, 4.0, 5.0, 4.0],
            [1.5, 1.5, 0.0, -0.5, 0.5, 1.5, 1.5, 0.5, 0.5, 1.0],
            -2.0,
        ),
        factory(
            "Bass Boost",
            [1.0, 0.0, 2.0, 2.0, 6.0],
            [1.5, 1.5, 0.5, -0.5, -0.5, 0.0, 0.5, 0.5, 0.5, 0.5],
            -2.0,
        ),
        factory(
            "Streaming",
            [1.0, 0.0, 1.0, 5.0, 0.0],
            [-2.5, -1.0, 0.0, 0.5, 1.0, 1.5, 1.5, 0.5, 0.0, -0.5],
            -1.5,
        ),
        factory(
            "Transcription",
            [0.0, 0.0, 0.0, 8.0, 0.0],
            [-10.0, -8.0, -4.0, 0.5, 2.5, 4.0, 4.0, 3.0, -3.0, -9.0],
            -2.0,
        ),
        factory("Flat", [0.0, 0.0, 0.0, 0.0, 0.0], [0.0; 10], 0.0),
        // --- 5 Original RustFx Presets ---
        factory(
            "Night Mode",
            [0.0, 0.0, 0.0, 8.0, 0.0],
            [-9.0, -6.0, -2.5, 0.0, 1.0, 2.0, 2.0, 1.0, -1.5, -3.5],
            -4.5,
        ),
        factory(
            "Laptop Speakers",
            [2.0, 0.0, 3.0, 5.0, 0.0],
            [-9.0, -5.0, 2.5, 2.5, 0.5, 0.0, 0.5, 1.5, 1.5, 1.5],
            -2.0,
        ),
        factory(
            "Studio Warm",
            [0.0, 0.0, 1.0, 0.0, 1.0],
            [0.5, 1.0, 1.0, 0.5, 0.5, 0.0, -0.5, -1.5, 0.0, 0.5],
            -0.5,
        ),
        factory(
            "Electronic / Club",
            [4.0, 1.0, 4.0, 3.0, 6.0],
            [2.5, 2.0, 0.5, -1.0, -1.5, -1.0, 0.5, 1.5, 2.0, 2.5],
            -3.0,
        ),
        factory(
            "Acoustic / Lo-Fi",
            [0.0, 3.0, 2.0, 1.0, 0.0],
            [-1.5, 0.5, 2.0, 2.0, 1.0, 0.5, 0.0, -1.0, -2.5, -4.5],
            0.0,
        ),
    ]
}

/// Maps removed legacy factory preset names to their modern RustFx equivalents.
pub fn migrate_legacy_preset_name(name: &str) -> Option<&'static str> {
    match name {
        "Default" => Some("Flat"),
        "Streaming Video" => Some("Streaming"),
        "Classic Processing" => Some("General"),
        "Light Processing" => Some("Studio Warm"),
        "TV" => Some("Movies"),
        _ => None,
    }
}

/// Migrates legacy factory preset names in `settings.selected_preset` and
/// `settings.device_presets` unless a user preset with that name exists (in which
/// case the stored name is canonicalized to match the user preset's exact casing).
/// Returns `true` if any setting was updated.
pub fn migrate_settings_preset_names(settings: &mut AppSettings, presets: &[Preset]) -> bool {
    let find_user_preset = |name: &str| {
        presets
            .iter()
            .find(|p| !p.is_factory && p.name.eq_ignore_ascii_case(name))
            .map(|p| p.name.as_str())
    };
    let mut changed = false;

    if let Some(canonical) = find_user_preset(&settings.selected_preset) {
        if settings.selected_preset != canonical {
            settings.selected_preset = canonical.to_string();
            changed = true;
        }
    } else if let Some(new_name) = migrate_legacy_preset_name(&settings.selected_preset) {
        settings.selected_preset = new_name.to_string();
        changed = true;
    }

    for bound in settings.device_presets.values_mut() {
        if let Some(canonical) = find_user_preset(bound) {
            if bound != canonical {
                *bound = canonical.to_string();
                changed = true;
            }
        } else if let Some(new_name) = migrate_legacy_preset_name(bound) {
            *bound = new_name.to_string();
            changed = true;
        }
    }

    changed
}

pub fn config_dir() -> PathBuf {
    if let Some(xdg) = std::env::var_os("XDG_CONFIG_HOME")
        && !xdg.is_empty()
    {
        return PathBuf::from(xdg).join("rustfx");
    }
    if let Some(home) = std::env::var_os("HOME") {
        return PathBuf::from(home).join(".config").join("rustfx");
    }
    PathBuf::from(".rustfx")
}

pub fn user_presets_dir() -> PathBuf {
    config_dir().join("presets")
}

pub fn sanitize_preset_name(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .filter(|c| !c.is_control())
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(80)
        .collect();
    if cleaned.is_empty() {
        "User Preset".to_string()
    } else {
        cleaned
    }
}

pub fn sanitize_filename(name: &str) -> String {
    let s: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == ' ' {
                c
            } else {
                '_'
            }
        })
        .take(120)
        .collect();
    let trimmed = s.trim();
    if trimmed.is_empty() {
        "preset".to_string()
    } else {
        trimmed.to_string()
    }
}

#[inline]
fn finite_or(v: f32, fallback: f32) -> f32 {
    if v.is_finite() { v } else { fallback }
}

const MAX_PRESET_BYTES: usize = 256 * 1024;
const MAX_SETTINGS_BYTES: usize = 64 * 1024;
static TMP_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Reads a regular (non-symlink, non-FIFO/device) file up to `max_bytes`.
fn read_regular_file_limited(path: &Path, max_bytes: usize) -> Result<String, String> {
    let meta = fs::symlink_metadata(path).map_err(|e| format!("Stat error: {e}"))?;
    if !meta.file_type().is_file() {
        return Err("Refusing to read non-regular file or symlink".to_string());
    }
    if meta.len() > max_bytes as u64 {
        return Err(format!("File exceeds {max_bytes} byte limit"));
    }
    let file = fs::File::open(path).map_err(|e| format!("Open error: {e}"))?;
    let mut buf = Vec::with_capacity(meta.len().min(max_bytes as u64) as usize);
    file.take((max_bytes + 1) as u64)
        .read_to_end(&mut buf)
        .map_err(|e| format!("Read error: {e}"))?;
    if buf.len() > max_bytes {
        return Err(format!("File exceeds {max_bytes} byte limit"));
    }
    String::from_utf8(buf).map_err(|e| format!("Invalid UTF-8: {e}"))
}

/// Atomically writes `content` to `path` via a fresh temp file in the same directory,
/// refusing to follow symlinks at either the temp or destination path.
pub(crate) fn write_file_atomic(path: &Path, content: &str) -> Result<(), String> {
    if let Ok(meta) = fs::symlink_metadata(path)
        && !meta.file_type().is_file()
    {
        return Err("Refusing to overwrite symlink or non-regular file".to_string());
    }
    let parent = path
        .parent()
        .ok_or_else(|| "Invalid destination path".to_string())?;
    let file_name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("rustfx");
    let pid = std::process::id();
    let seq = TMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let tmp_path = parent.join(format!(".{file_name}.{pid}.{seq}.tmp"));

    let write_res = (|| -> Result<(), String> {
        let mut f = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&tmp_path)
            .map_err(|e| format!("Create temp file error: {e}"))?;
        f.write_all(content.as_bytes())
            .map_err(|e| format!("Write error: {e}"))?;
        f.sync_all().map_err(|e| format!("Sync error: {e}"))?;
        Ok(())
    })();

    if let Err(e) = write_res {
        let _ = fs::remove_file(&tmp_path);
        return Err(e);
    }

    if let Err(e) = fs::rename(&tmp_path, path) {
        let _ = fs::remove_file(&tmp_path);
        return Err(format!("Rename error: {e}"));
    }
    Ok(())
}

fn normalize_preset(parsed: &mut Preset) {
    parsed.name = sanitize_preset_name(&parsed.name);
    let bands = snap_band_count(parsed.num_bands);
    parsed.num_bands = bands;
    let defaults = default_frequencies_for_bands(bands);
    if parsed.band_freqs.len() < bands {
        let mut freqs = defaults.to_vec();
        for (i, &f) in parsed.band_freqs.iter().enumerate() {
            freqs[i] = finite_or(f, defaults[i]).clamp(EQ_FREQ_MIN, EQ_FREQ_MAX);
        }
        parsed.band_freqs = freqs;
    } else {
        parsed.band_freqs.truncate(bands);
        for (i, f) in parsed.band_freqs.iter_mut().enumerate() {
            *f = finite_or(*f, defaults[i]).clamp(EQ_FREQ_MIN, EQ_FREQ_MAX);
        }
    }
    if parsed.band_gains.len() < bands {
        parsed.band_gains.resize(bands, 0.0);
    } else {
        parsed.band_gains.truncate(bands);
    }
    for g in &mut parsed.band_gains {
        *g = finite_or(*g, 0.0).clamp(EQ_GAIN_MIN, EQ_GAIN_MAX);
    }
    // Guarantee ascending frequency order (keeping paired gains attached).
    if parsed.band_freqs.windows(2).any(|w| w[0] > w[1]) {
        let mut pairs: Vec<(f32, f32)> = parsed
            .band_freqs
            .iter()
            .copied()
            .zip(parsed.band_gains.iter().copied())
            .collect();
        pairs.sort_by(|a, b| a.0.total_cmp(&b.0));
        let (f, g): (Vec<f32>, Vec<f32>) = pairs.into_iter().unzip();
        parsed.band_freqs = f;
        parsed.band_gains = g;
    }
    for i in 0..5 {
        let v = finite_or(parsed.effects[i], 0.0)
            .round()
            .clamp(EFFECT_MIN, EFFECT_MAX);
        parsed.effects[i] = v;
        parsed.effect_enabled[i] = parsed.effect_enabled[i] && v > 0.0;
    }
    parsed.filter_q = finite_or(parsed.filter_q, 1.0).clamp(FILTER_Q_MIN, FILTER_Q_MAX);
    parsed.volume_leveling =
        finite_or(parsed.volume_leveling, 0.0).clamp(VOLUME_LEVELING_MIN, VOLUME_LEVELING_MAX);
    parsed.balance = finite_or(parsed.balance, 0.0).clamp(BALANCE_MIN, BALANCE_MAX);
    parsed.master_gain = finite_or(parsed.master_gain, 0.0).clamp(MASTER_GAIN_MIN, MASTER_GAIN_MAX);
}

pub fn unique_json_path(dir: &Path, name: &str) -> PathBuf {
    let base = sanitize_filename(name);
    let first = dir.join(format!("{base}.json"));
    if fs::symlink_metadata(&first).is_err() {
        return first;
    }
    let mut n = 2usize;
    loop {
        let candidate = dir.join(format!("{base}_{n}.json"));
        if fs::symlink_metadata(&candidate).is_err() {
            return candidate;
        }
        n += 1;
    }
}

pub fn load_all_presets() -> (Vec<Preset>, usize) {
    load_all_presets_from_dir(&user_presets_dir())
}

fn load_all_presets_from_dir(dir: &Path) -> (Vec<Preset>, usize) {
    let mut presets = factory_presets();
    let factory_count = presets.len();
    let mut skipped = 0usize;
    if let Ok(entries) = fs::read_dir(dir) {
        let mut user_presets = Vec::new();
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) != Some("json") {
                continue;
            }
            match read_regular_file_limited(&path, MAX_PRESET_BYTES)
                .and_then(|data| serde_json::from_str::<Preset>(&data).map_err(|e| e.to_string()))
            {
                Ok(mut p) => {
                    normalize_preset(&mut p);
                    p.is_factory = false;
                    p.modified = false;
                    p.file_path = Some(path);
                    user_presets.push(p);
                }
                Err(err) => {
                    eprintln!("Skipping preset {}: {err}", path.display());
                    skipped += 1;
                }
            }
        }
        user_presets.sort_by_key(|a| a.name.to_lowercase());
        let (colliding, non_colliding): (Vec<_>, Vec<_>) =
            user_presets.into_iter().partition(|p| {
                presets[..factory_count]
                    .iter()
                    .any(|f| f.name.eq_ignore_ascii_case(&p.name))
            });
        for mut p in non_colliding {
            p.name = unique_preset_name(&p.name, &presets);
            presets.push(p);
        }
        for mut p in colliding {
            let disambiguated = format!("{} (User)", p.name);
            p.name = unique_preset_name(&disambiguated, &presets);
            presets.push(p);
        }
        presets[factory_count..].sort_by_key(|a| a.name.to_lowercase());
    }
    (presets, skipped)
}

pub fn save_user_preset(preset: &Preset) -> Result<Preset, String> {
    let dir = user_presets_dir();
    fs::create_dir_all(&dir).map_err(|e| format!("Failed to create presets dir: {e}"))?;

    let mut saved = preset.clone();
    normalize_preset(&mut saved);
    saved.is_factory = false;
    saved.modified = false;

    let path = match &preset.file_path {
        Some(p) if !preset.is_factory && p.parent() == Some(dir.as_path()) => p.clone(),
        _ => unique_json_path(&dir, &saved.name),
    };

    let json = serde_json::to_string_pretty(&saved).map_err(|e| format!("Serialize error: {e}"))?;
    write_file_atomic(&path, &json)?;
    saved.file_path = Some(path);
    Ok(saved)
}

pub fn rename_user_preset(preset: &Preset, new_name: &str) -> Result<Preset, String> {
    if preset.is_factory {
        return Err("Cannot rename a factory preset".to_string());
    }
    let dir = user_presets_dir();
    fs::create_dir_all(&dir).map_err(|e| format!("Failed to create presets dir: {e}"))?;

    let clean_name = sanitize_preset_name(new_name);
    if factory_presets()
        .iter()
        .any(|f| f.name.eq_ignore_ascii_case(&clean_name))
    {
        return Err(format!("'{clean_name}' is a built-in preset name"));
    }

    let mut updated = preset.clone();
    updated.name = clean_name;
    normalize_preset(&mut updated);
    updated.is_factory = false;
    updated.modified = false;

    let target_stem = sanitize_filename(&updated.name);
    let same_file = preset.file_path.as_ref().is_some_and(|old| {
        old.parent() == Some(dir.as_path())
            && old
                .file_stem()
                .and_then(|s| s.to_str())
                .is_some_and(|s| s.eq_ignore_ascii_case(&target_stem))
    });
    let new_path = if same_file {
        preset.file_path.clone().unwrap()
    } else {
        unique_json_path(&dir, &updated.name)
    };

    let json =
        serde_json::to_string_pretty(&updated).map_err(|e| format!("Serialize error: {e}"))?;
    write_file_atomic(&new_path, &json)?;

    if let Some(old_path) = &preset.file_path
        && old_path != &new_path
        && !old_path
            .file_name()
            .and_then(|s| s.to_str())
            .zip(new_path.file_name().and_then(|s| s.to_str()))
            .is_some_and(|(a, b)| a.eq_ignore_ascii_case(b))
        && old_path.parent() == Some(dir.as_path())
        && fs::symlink_metadata(old_path).is_ok_and(|m| m.file_type().is_file())
        && let Err(e) = fs::remove_file(old_path)
    {
        eprintln!(
            "Failed to remove old preset file {}: {e}",
            old_path.display()
        );
    }
    updated.file_path = Some(new_path);
    Ok(updated)
}

pub fn delete_user_preset(preset: &Preset) -> Result<(), String> {
    if preset.is_factory {
        return Err("Cannot delete a factory preset".to_string());
    }
    let dir = user_presets_dir();
    if let Some(path) = &preset.file_path
        && path.parent() == Some(dir.as_path())
        && fs::symlink_metadata(path).is_ok_and(|m| m.file_type().is_file())
    {
        fs::remove_file(path).map_err(|e| format!("Delete error: {e}"))?;
    }
    Ok(())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum ThemeMode {
    #[default]
    Dark,
    Light,
    System,
}

impl ThemeMode {
    pub const ALL: [ThemeMode; 3] = [ThemeMode::Dark, ThemeMode::Light, ThemeMode::System];

    pub fn label(self) -> &'static str {
        match self {
            ThemeMode::Dark => "Dark",
            ThemeMode::Light => "Light",
            ThemeMode::System => "System",
        }
    }
}

impl std::fmt::Display for ThemeMode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.label())
    }
}

pub fn export_preset_json(preset: &Preset) -> Result<String, String> {
    serde_json::to_string_pretty(preset).map_err(|e| format!("Serialize error: {e}"))
}

pub fn unique_preset_name(base: &str, existing: &[Preset]) -> String {
    let trimmed = base.trim();
    let candidate = if trimmed.is_empty() {
        "User Preset"
    } else {
        trimmed
    };
    if !existing
        .iter()
        .any(|p| p.name.eq_ignore_ascii_case(candidate))
    {
        return candidate.to_string();
    }
    let mut n = 2usize;
    loop {
        let next = format!("{candidate} {n}");
        if !existing.iter().any(|p| p.name.eq_ignore_ascii_case(&next)) {
            return next;
        }
        n += 1;
    }
}

fn parse_autoeq_number(tok: &str) -> Option<f32> {
    let trimmed = tok.trim().trim_end_matches([',', ';']);
    let bytes = trimmed.as_bytes();
    let stripped = if bytes.len() >= 2
        && (bytes[bytes.len() - 2..].eq_ignore_ascii_case(b"db")
            || bytes[bytes.len() - 2..].eq_ignore_ascii_case(b"hz"))
    {
        &trimmed[..trimmed.len() - 2]
    } else {
        trimmed
    };
    stripped.parse::<f32>().ok().filter(|v| v.is_finite())
}

fn try_parse_autoeq(raw: &str) -> Option<Preset> {
    let mut pairs: Vec<(f32, f32)> = Vec::new();
    let mut preamp_db = 0.0_f32;
    let trimmed = raw.trim();

    for line in trimmed.lines() {
        let l = line.split('#').next().unwrap_or("").trim();
        if l.is_empty() {
            continue;
        }
        if let Some(rest) = l.strip_prefix("Preamp:") {
            if let Some(tok) = rest.split_whitespace().next()
                && let Some(val) = parse_autoeq_number(tok)
            {
                preamp_db = val.clamp(MASTER_GAIN_MIN, MASTER_GAIN_MAX);
            }
        } else if let Some(rest) = l.strip_prefix("GraphicEQ:") {
            for part in rest.split(';') {
                let mut nums = part.split_whitespace();
                if let (Some(f_s), Some(g_s)) = (nums.next(), nums.next())
                    && let (Some(f), Some(g)) = (parse_autoeq_number(f_s), parse_autoeq_number(g_s))
                {
                    pairs.push((
                        f.clamp(EQ_FREQ_MIN, EQ_FREQ_MAX),
                        g.clamp(EQ_GAIN_MIN, EQ_GAIN_MAX),
                    ));
                }
            }
        } else if l.starts_with("Filter") {
            let tokens: Vec<&str> = l.split_whitespace().collect();
            if !tokens.contains(&"ON") {
                continue;
            }
            let mut fc = None;
            let mut gain = None;
            for w in tokens.windows(2) {
                if w[0] == "Fc" {
                    fc = parse_autoeq_number(w[1]);
                } else if w[0] == "Gain" {
                    gain = parse_autoeq_number(w[1]);
                }
            }
            if let (Some(f), Some(g)) = (fc, gain) {
                pairs.push((
                    f.clamp(EQ_FREQ_MIN, EQ_FREQ_MAX),
                    g.clamp(EQ_GAIN_MIN, EQ_GAIN_MAX),
                ));
            }
        }
    }
    if pairs.is_empty() {
        return None;
    }
    pairs.sort_by(|a, b| a.0.total_cmp(&b.0));

    let bands = if pairs.len() <= 5 {
        5
    } else if pairs.len() <= 10 {
        10
    } else if pairs.len() <= 15 {
        15
    } else if pairs.len() <= 20 {
        20
    } else {
        31
    };
    let mut freqs = default_frequencies_for_bands(bands).to_vec();
    let mut gains = vec![0.0_f32; bands];
    if pairs.len() == bands {
        for (i, &(f, g)) in pairs.iter().enumerate() {
            freqs[i] = f;
            gains[i] = g;
        }
    } else if pairs.len() < bands {
        // Place each parsed filter into its nearest frequency slot while preserving monotonicity.
        let mut used = vec![false; bands];
        for &(pf, pg) in &pairs {
            let mut best_idx = None;
            let mut best_d = f32::MAX;
            for (i, &tf) in freqs.iter().enumerate() {
                if used[i] {
                    continue;
                }
                let d = (pf.ln() - tf.ln()).abs();
                if d < best_d {
                    best_d = d;
                    best_idx = Some(i);
                }
            }
            if let Some(idx) = best_idx {
                used[idx] = true;
                freqs[idx] = pf;
                gains[idx] = pg;
            }
        }
        // Guarantee strict ascending frequency order even when filters cluster.
        let mut combined: Vec<(f32, f32)> = freqs.into_iter().zip(gains).collect();
        combined.sort_by(|a, b| a.0.total_cmp(&b.0));
        (freqs, gains) = combined.into_iter().unzip();
    } else {
        // Resample pairs to `bands` nearest targets in log-frequency space
        for (i, tf) in freqs.iter().enumerate() {
            let mut best_g = 0.0;
            let mut best_d = f32::MAX;
            for &(pf, pg) in &pairs {
                let d = (pf.ln() - tf.ln()).abs();
                if d < best_d {
                    best_d = d;
                    best_g = pg;
                }
            }
            gains[i] = best_g;
        }
    }
    Some(Preset {
        name: "AutoEq Profile".to_string(),
        is_factory: false,
        modified: false,
        effects: [0.0; 5],
        effect_enabled: [false; 5],
        eq_on: true,
        num_bands: bands,
        band_freqs: freqs,
        band_gains: gains,
        master_gain: preamp_db,
        volume_leveling: 0.0,
        filter_q: 1.0,
        balance: 0.0,
        file_path: None,
    })
}

pub fn import_preset_json(raw: &str, existing: &[Preset]) -> Result<Preset, String> {
    if raw.len() > MAX_PRESET_BYTES {
        return Err("Preset input exceeds 256 KiB limit".to_string());
    }
    let mut parsed: Preset = match serde_json::from_str(raw) {
        Ok(p) => p,
        Err(json_err) => try_parse_autoeq(raw)
            .ok_or_else(|| format!("Invalid preset JSON or AutoEq text: {json_err}"))?,
    };
    parsed.is_factory = false;
    parsed.file_path = None;
    normalize_preset(&mut parsed);
    parsed.name = unique_preset_name(&parsed.name, existing);
    save_user_preset(&parsed)
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct AppSettings {
    pub power_on: bool,
    pub selected_preset: String,
    pub selected_output: Option<String>,
    pub theme_mode: ThemeMode,
    pub sidebar_collapsed: bool,
    pub show_spectrum: bool,
    pub close_to_tray: bool,
    pub start_bypassed: bool,
    pub limiter_enabled: bool,
    pub visualizer_fps: u32,
    pub device_presets: std::collections::BTreeMap<String, String>,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            power_on: true,
            selected_preset: "General".to_string(),
            selected_output: None,
            theme_mode: ThemeMode::Dark,
            sidebar_collapsed: false,
            show_spectrum: true,
            close_to_tray: true,
            start_bypassed: false,
            limiter_enabled: true,
            visualizer_fps: 60,
            device_presets: std::collections::BTreeMap::new(),
        }
    }
}

pub fn load_settings() -> AppSettings {
    let path = config_dir().join("settings.json");
    let mut settings: AppSettings = read_regular_file_limited(&path, MAX_SETTINGS_BYTES)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default();
    settings.visualizer_fps = if settings.visualizer_fps <= 30 {
        30
    } else {
        60
    };
    settings
}

static SETTINGS_WRITE_SEQ: AtomicU64 = AtomicU64::new(0);

fn settings_io_lock() -> &'static std::sync::Mutex<()> {
    static LOCK: std::sync::OnceLock<std::sync::Mutex<()>> = std::sync::OnceLock::new();
    LOCK.get_or_init(|| std::sync::Mutex::new(()))
}

fn write_settings_inner(settings: &AppSettings) {
    let dir = config_dir();
    if let Err(e) = fs::create_dir_all(&dir) {
        eprintln!("Failed to create config dir: {e}");
        return;
    }
    match serde_json::to_string_pretty(settings) {
        Ok(json) => {
            let final_path = dir.join("settings.json");
            if let Err(e) = write_file_atomic(&final_path, &json) {
                eprintln!("Failed to write settings.json: {e}");
            }
        }
        Err(e) => eprintln!("Failed to serialize settings: {e}"),
    }
}

pub fn save_settings(settings: &AppSettings) {
    SETTINGS_WRITE_SEQ.fetch_add(1, Ordering::AcqRel);
    let _guard = settings_io_lock().lock().unwrap_or_else(|e| e.into_inner());
    write_settings_inner(settings);
}

pub fn save_settings_async(settings: AppSettings) {
    use std::sync::{OnceLock, mpsc};
    static TX: OnceLock<Option<mpsc::Sender<(u64, AppSettings)>>> = OnceLock::new();
    let tx = TX.get_or_init(|| {
        let (tx, rx) = mpsc::channel::<(u64, AppSettings)>();
        std::thread::Builder::new()
            .name("rustfx-settings-io".into())
            .spawn(move || {
                while let Ok(mut latest) = rx.recv() {
                    while let Ok(newer) = rx.try_recv() {
                        latest = newer;
                    }
                    let _guard = settings_io_lock().lock().unwrap_or_else(|e| e.into_inner());
                    if latest.0 == SETTINGS_WRITE_SEQ.load(Ordering::Acquire) {
                        write_settings_inner(&latest.1);
                    }
                }
            })
            .ok()
            .map(|_| tx)
    });
    let seq = SETTINGS_WRITE_SEQ.fetch_add(1, Ordering::AcqRel) + 1;
    if let Some(tx) = tx
        && tx.send((seq, settings.clone())).is_ok()
    {
        return;
    }
    let _guard = settings_io_lock().lock().unwrap_or_else(|e| e.into_inner());
    if seq == SETTINGS_WRITE_SEQ.load(Ordering::Acquire) {
        write_settings_inner(&settings);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn autoeq_parses_preamp_and_sorts_filters_monotonically() {
        let raw = "\
Preamp: -4.5 dB
Filter 1: ON PK Fc 4000 Hz Gain 3.0 dB Q 1.4
Filter 2: ON PK Fc 100 Hz Gain -2.0 dB Q 1.4
Filter 3: ON PK Fc 1000 Hz Gain 1.5 dB Q 1.4
";
        let preset = try_parse_autoeq(raw).expect("valid AutoEq text");
        assert!((preset.master_gain - (-4.5)).abs() < 1e-5);
        assert_eq!(preset.num_bands, 5);
        for w in preset.band_freqs.windows(2) {
            assert!(
                w[0] <= w[1],
                "expected sorted band frequencies, got {:?}",
                preset.band_freqs
            );
        }
    }

    #[test]
    fn sanitize_preset_name_strips_controls_and_caps_length() {
        let dirty = format!("  My\n\t\x07Preset  {}  ", "a".repeat(200));
        let clean = sanitize_preset_name(&dirty);
        assert!(!clean.chars().any(|c| c.is_control()));
        assert!(clean.chars().count() <= 80);
        assert!(clean.starts_with("MyPreset "));
        assert_eq!(sanitize_preset_name("   \n\t "), "User Preset");
    }

    #[cfg(unix)]
    #[test]
    fn regular_file_io_rejects_symlinks() {
        use std::os::unix::fs::symlink;
        let dir = std::env::temp_dir().join(format!("rustfx-symlink-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let target = dir.join("target.json");
        let link = dir.join("link.json");
        fs::write(&target, "{}").unwrap();
        symlink(&target, &link).unwrap();

        assert!(read_regular_file_limited(&link, MAX_PRESET_BYTES).is_err());
        assert!(write_file_atomic(&link, "{}").is_err());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn factory_presets_have_15_unique_iso_profiles() {
        let presets = factory_presets();
        assert_eq!(presets.len(), 15);
        let mut names = std::collections::HashSet::new();
        for p in &presets {
            assert!(p.is_factory);
            assert_eq!(p.num_bands, 10);
            assert_eq!(p.band_freqs.as_slice(), &FREQS_10);
            assert_eq!(p.band_gains.len(), 10);
            assert!(
                names.insert(p.name.to_lowercase()),
                "duplicate factory preset '{}'",
                p.name
            );
        }
    }

    #[test]
    fn migrate_settings_maps_legacy_names_unless_user_preset_exists() {
        let mut presets = factory_presets();
        let mut user_tv = presets[0].clone();
        user_tv.name = "TV".to_string();
        user_tv.is_factory = false;
        presets.push(user_tv);

        let mut settings = AppSettings {
            selected_preset: "Default".to_string(),
            ..AppSettings::default()
        };
        settings
            .device_presets
            .insert("sink-a".to_string(), "Streaming Video".to_string());
        settings
            .device_presets
            .insert("sink-b".to_string(), "Classic Processing".to_string());
        settings
            .device_presets
            .insert("sink-c".to_string(), "Light Processing".to_string());
        settings
            .device_presets
            .insert("sink-d".to_string(), "TV".to_string());

        assert!(migrate_settings_preset_names(&mut settings, &presets));
        assert_eq!(settings.selected_preset, "Flat");
        assert_eq!(
            settings.device_presets.get("sink-a").map(String::as_str),
            Some("Streaming")
        );
        assert_eq!(
            settings.device_presets.get("sink-b").map(String::as_str),
            Some("General")
        );
        assert_eq!(
            settings.device_presets.get("sink-c").map(String::as_str),
            Some("Studio Warm")
        );
        // Preserved because a user preset named "TV" exists.
        assert_eq!(
            settings.device_presets.get("sink-d").map(String::as_str),
            Some("TV")
        );
    }

    #[test]
    fn user_preset_colliding_with_factory_name_is_disambiguated_without_overwriting_disk() {
        let dir =
            std::env::temp_dir().join(format!("rustfx-collision-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        let mut custom = factory_presets()[0].clone();
        custom.name = "Night Mode".to_string();
        custom.is_factory = false;
        let path = dir.join("Night Mode.json");
        let original_json = serde_json::to_string_pretty(&custom).unwrap();
        fs::write(&path, &original_json).unwrap();

        let mut custom_user = custom.clone();
        custom_user.name = "Night Mode (User)".to_string();
        let path_user = dir.join("Night Mode (User).json");
        fs::write(
            &path_user,
            serde_json::to_string_pretty(&custom_user).unwrap(),
        )
        .unwrap();

        let (loaded, skipped) = load_all_presets_from_dir(&dir);
        assert_eq!(skipped, 0);
        assert!(
            loaded
                .iter()
                .any(|p| p.is_factory && p.name == "Night Mode")
        );
        assert!(
            loaded
                .iter()
                .any(|p| !p.is_factory && p.name == "Night Mode (User)")
        );
        assert!(
            loaded
                .iter()
                .any(|p| !p.is_factory && p.name == "Night Mode (User) 2")
        );
        // Every loaded preset name must be unique.
        let unique_count: std::collections::HashSet<String> =
            loaded.iter().map(|p| p.name.to_lowercase()).collect();
        assert_eq!(unique_count.len(), loaded.len());
        // File on disk must remain untouched.
        assert_eq!(fs::read_to_string(&path).unwrap(), original_json);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn normalize_preset_preserves_disabled_effects_and_remap_snaps_band_count() {
        let mut p = factory_presets()[0].clone();
        p.effects[0] = 6.0;
        p.effect_enabled[0] = false;
        normalize_preset(&mut p);
        assert_eq!(p.effects[0], 6.0);
        assert!(!p.effect_enabled[0]);

        p.set_num_bands_remapped(7);
        assert_eq!(p.num_bands, 5);
        assert_eq!(p.band_freqs.len(), p.num_bands);
        assert_eq!(p.band_gains.len(), p.num_bands);
    }

    #[test]
    fn autoeq_ignores_off_filter_with_on_substring_in_comment() {
        let raw = "\
Filter 1: OFF PK Fc 100 Hz Gain 6.0 dB Q 1.4 # REASON
Filter 2: ON PK Fc 1000 Hz Gain 2.0 dB Q 1.4
";
        let preset = try_parse_autoeq(raw).expect("valid AutoEq text");
        assert!(preset.band_gains.iter().all(|&g| g <= 2.5));
    }

    #[test]
    fn autoeq_parses_inline_comments_and_attached_units() {
        let raw = "\
Preamp: -4.5dB # headroom trim
Filter 1: OFF PK Fc 100Hz Gain 8.0dB Q 1.4 # ON comment must be ignored
Filter 2: ON PK Fc 250Hz Gain -2.5dB Q 1.2 # cut mud
Filter 3: ON PK Fc 2000Hz Gain +3.5dB Q 1.4 # presence
";
        let preset = try_parse_autoeq(raw).expect("valid AutoEq text");
        assert!((preset.master_gain - (-4.5)).abs() < 1e-5);
        assert!(preset.band_gains.iter().all(|&g| g <= 3.6));
        assert!(preset.band_gains.iter().any(|&g| (g - (-2.5)).abs() < 1e-4));
        assert!(preset.band_gains.iter().any(|&g| (g - 3.5).abs() < 1e-4));
    }

    #[test]
    fn log_frequency_band_remapping_preserves_spectral_shape() {
        let mut p = factory_presets()[0].clone();
        p.band_freqs = FREQS_10.to_vec();
        p.band_gains = vec![6.0, 6.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0];
        p.set_num_bands_remapped(5);
        // 62.5 Hz (band 0 of FREQS_5) must stay at +6.0 dB, 250 Hz (band 1) at 0.0 dB.
        assert!((p.band_gains[0] - 6.0).abs() < 1e-5);
        assert!(p.band_gains[1].abs() < 1e-5);
    }

    #[test]
    fn migrate_settings_canonicalizes_user_preset_casing() {
        let mut presets = factory_presets();
        let mut user_tv = presets[0].clone();
        user_tv.name = "tv".to_string();
        user_tv.is_factory = false;
        presets.push(user_tv);

        let mut settings = AppSettings {
            selected_preset: "TV".to_string(),
            ..AppSettings::default()
        };
        assert!(migrate_settings_preset_names(&mut settings, &presets));
        assert_eq!(settings.selected_preset, "tv");
    }

    #[test]
    fn normalize_preset_sorts_freqs_and_defaults_missing_effect_enabled() {
        let json = r#"{
            "name": "Minimal",
            "effects": [3.0, 0.0, 2.0, 0.0, 0.0],
            "eq_on": true,
            "num_bands": 5,
            "band_freqs": [1000.0, 250.0, 16000.0, 62.5, 4000.0],
            "band_gains": [1.0, -2.0, 3.0, 4.0, -1.0],
            "master_gain": 0.0,
            "volume_leveling": 0.0,
            "filter_q": 1.0,
            "balance": 0.0
        }"#;
        let mut parsed: Preset = serde_json::from_str(json).expect("valid preset JSON");
        normalize_preset(&mut parsed);
        assert_eq!(parsed.effect_enabled, [true, false, true, false, false]);
        assert_eq!(
            parsed.band_freqs,
            vec![62.5, 250.0, 1000.0, 4000.0, 16000.0]
        );
        assert_eq!(parsed.band_gains, vec![4.0, -2.0, 1.0, -1.0, 3.0]);
    }

    #[test]
    fn autoeq_handles_non_ascii_utf8_without_panicking() {
        let raw = "\
Preamp: −3.5 dB
Filter 1: ON PK Fc 100 Hz Gain −2.0 dB Q 1.0
Filter 2: ON PK Fc — Hz Gain +3.0 dB Q 1.0
Filter 3: ON PK Fc 1000Hz Gain +2.5dB Q 1.4
Filter 4: ON PK Fc 4000 Гц Gain +1.0 дБ Q 1.0
";
        let p = try_parse_autoeq(raw).expect("valid ASCII filter should still parse");
        assert_eq!(p.num_bands, 5);
        assert_eq!(p.band_gains[2], 2.5);
        assert_eq!(p.band_gains[3], 1.0);
        assert!(parse_autoeq_number("−3").is_none());
        assert!(parse_autoeq_number("—").is_none());
    }
}
