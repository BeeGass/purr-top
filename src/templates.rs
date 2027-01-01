//! Synchronous storage for the preferences worker.
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::{ErrorKind, Write};
use std::path::PathBuf;

use anyhow::{Context, Result};
use directories::ProjectDirs;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use tempfile::NamedTempFile;

use crate::model::{Column, JobSpec};

const SETTINGS_FILE: &str = "settings.json";
const TEMPLATES_FILE: &str = "templates.json";

/// Saved submission drafts keyed by their template name.
pub type Templates = BTreeMap<String, JobSpec>;

/// Job table spacing and visibility preset.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Density {
    /// Larger rows and fewer columns.
    Spacious,
    /// Intermediate row spacing and column visibility.
    Standard,
    /// Smallest rows and all columns.
    Compact,
}

/// Highlight palette shared by the application and bar.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Accent {
    /// Warm amber, the default.
    #[default]
    Amber,
    /// Warm red.
    Vermilion,
    /// Cool blue.
    Blue,
    /// Blue-green.
    Teal,
    /// Neutral slate.
    Slate,
}

impl Accent {
    /// Button fills followed by readable accent text, each for graphite and paper.
    #[must_use]
    pub fn colors(self) -> [u32; 4] {
        match self {
            Self::Amber => [0xe09f3e, 0x965c08, 0xebae52, 0x784803],
            Self::Vermilion => [0xff835d, 0xb23918, 0xff9978, 0x932f13],
            Self::Blue => [0x86b5ff, 0x245cb4, 0x9dc4ff, 0x224e91],
            Self::Teal => [0x64cfbd, 0x006f60, 0x85dece, 0x075d53],
            Self::Slate => [0xc6cbd5, 0x4a525e, 0xd8dee7, 0x343c4a],
        }
    }
}

/// Starting resources for a new draft without a saved template.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct JobDefaults {
    /// CPU count.
    pub cpus: u32,
    /// GPU count.
    pub gpus: u32,
    /// Memory in GiB.
    pub memory_gb: u32,
    /// Time in minutes.
    pub minutes: u32,
}

impl Default for JobDefaults {
    fn default() -> Self {
        let job = JobSpec::default();
        Self {
            cpus: job.cpus,
            gpus: job.gpus,
            memory_gb: job.memory_gb,
            minutes: 60,
        }
    }
}

impl JobDefaults {
    fn normalized(self) -> Self {
        Self {
            cpus: self.cpus.max(1),
            memory_gb: self.memory_gb.max(1),
            minutes: self.minutes.max(1),
            ..self
        }
    }
}

/// Persisted appearance, table preferences, cadence and draft defaults.
// GUARDRAIL-ALLOW(DESIGN-BOOL-STATE-MATRIX): owner=desktop reason=Independent user preferences must round-trip in any combination.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Use the light palette when system appearance is disabled.
    pub light: bool,
    /// Follow the desktop appearance.
    pub follow_system: bool,
    /// Highlight palette selection.
    pub accent: Accent,
    /// Show the individual GPU strip.
    pub gpu_strip: bool,
    /// Selected table density.
    pub density: Density,
    /// Show inline telemetry in the toolbar.
    pub telemetry: bool,
    /// Show the additional filter controls.
    pub quick_filters: bool,
    /// Keep row action buttons visible.
    pub row_actions: bool,
    /// Draw horizontal guides between rows.
    pub row_guides: bool,
    /// Include seconds in time displays.
    pub show_seconds: bool,
    /// Draw runtime progress bars.
    pub progress_bars: bool,
    /// Use UTC for timestamps.
    pub utc: bool,
    /// Skip interface transitions.
    pub reduced_motion: bool,
    /// Restore window placement and size.
    pub remember_window: bool,
    /// Delay between queue refreshes in seconds.
    pub refresh_secs: u64,
    /// Delay between detail refreshes in seconds.
    pub detail_secs: u64,
    /// Automatically follow the log tail when opening the inspector.
    pub follow_logs: bool,
    /// Template to load into a new job draft, if still present.
    pub default_template: Option<String>,
    /// Resource defaults for a new job without a template.
    pub defaults: JobDefaults,
    /// Columns manually hidden in the job table.
    pub hidden: BTreeSet<Column>,
    /// Window width and height in logical pixels.
    pub size: [f32; 2],
    /// Restore a maximized window.
    pub maximized: bool,
    /// Window top-left position in logical desktop coordinates, when supported.
    pub position: Option<[f32; 2]>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            light: false,
            follow_system: false,
            accent: Accent::default(),
            gpu_strip: false,
            density: Density::Spacious,
            telemetry: false,
            quick_filters: false,
            row_actions: false,
            row_guides: true,
            show_seconds: false,
            progress_bars: true,
            utc: false,
            reduced_motion: false,
            remember_window: true,
            refresh_secs: 1,
            detail_secs: 2,
            follow_logs: true,
            default_template: None,
            defaults: JobDefaults::default(),
            hidden: [Column::Partition, Column::Priority, Column::Started].into(),
            size: [1240., 780.],
            maximized: false,
            position: None,
        }
    }
}

impl Settings {
    /// Minimum supported window dimensions in logical pixels.
    pub const MIN_SIZE: [f32; 2] = [900., 560.];
    /// Queue and detail polling intervals offered by settings.
    pub const INTERVALS: [u64; 4] = [1, 2, 5, 10];

    /// Start a job draft using the selected template or the resource defaults.
    #[must_use]
    pub fn new_job(&self, templates: &Templates) -> JobSpec {
        if let Some(spec) = self
            .default_template
            .as_ref()
            .and_then(|name| templates.get(name))
        {
            return spec.clone();
        }
        let defaults = self.defaults.normalized();
        JobSpec {
            cpus: defaults.cpus,
            gpus: defaults.gpus,
            memory_gb: defaults.memory_gb,
            time_limit_secs: u64::from(defaults.minutes) * 60,
            ..JobSpec::default()
        }
    }

    /// Ignore unsupported intervals from older or manually edited settings.
    ///
    /// Returns queue and detail refresh seconds, in that order.
    #[must_use]
    pub fn intervals(&self) -> (u64, u64) {
        let valid = |seconds, fallback| {
            if Self::INTERVALS.contains(&seconds) {
                seconds
            } else {
                fallback
            }
        };
        (valid(self.refresh_secs, 1), valid(self.detail_secs, 2))
    }

    /// Apply a density preset and its associated table visibility settings.
    pub fn preset(&mut self, density: Density) {
        self.density = density;
        self.hidden = match density {
            Density::Spacious => Self::default().hidden,
            Density::Standard => [Column::Started].into(),
            Density::Compact => BTreeSet::new(),
        };
        self.telemetry = density != Density::Spacious;
        self.quick_filters = self.telemetry;
        self.gpu_strip = density == Density::Compact;
        self.row_actions = self.gpu_strip;
    }

    fn normalized(mut self) -> Self {
        if !self.remember_window {
            self.size = Self::default().size;
            self.position = None;
            self.maximized = false;
        }
        (self.refresh_secs, self.detail_secs) = self.intervals();
        self.defaults = self.defaults.normalized();
        for (axis, value) in self.size.iter_mut().enumerate() {
            *value = if value.is_finite() {
                value.clamp(Self::MIN_SIZE[axis], 8192.)
            } else {
                Self::default().size[axis]
            };
        }
        // Displays left of or above the primary display have negative coordinates.
        self.position = self
            .position
            .filter(|p| p.iter().all(|v| v.abs() <= 32768.));
        self.hidden
            .retain(|c| !matches!(c, Column::Name | Column::Id | Column::State));
        self
    }
}

/// Synchronous access to the per-user settings and templates directory.
#[derive(Clone, Debug)]
pub struct Store {
    dir: PathBuf,
}

impl Store {
    /// Resolve the platform's standard per-user configuration directory.
    ///
    /// # Errors
    ///
    /// Returns an error when no platform configuration directory is available.
    pub fn discover() -> Result<Self> {
        let dirs = ProjectDirs::from("", "", "purr-top")
            .context("Cannot locate the purr-top configuration directory")?;
        Ok(Self {
            dir: dirs.config_dir().to_owned(),
        })
    }

    /// Load normalized preferences or use defaults if the file is absent.
    ///
    /// # Errors
    ///
    /// Returns an error for an unreadable file or invalid JSON.
    pub fn load_settings(&self) -> Result<Settings> {
        self.load::<Settings>(SETTINGS_FILE)
            .map(Settings::normalized)
    }

    /// Load saved drafts or an empty set if the file is absent.
    ///
    /// # Errors
    ///
    /// Returns an error for an unreadable file or invalid JSON.
    pub fn load_templates(&self) -> Result<Templates> {
        self.load(TEMPLATES_FILE)
    }

    /// Replace the preferences file atomically after normalizing its fields.
    ///
    /// # Errors
    ///
    /// Returns an error if the current file is malformed or the write fails.
    pub fn save_settings(&self, settings: &Settings) -> Result<()> {
        self.save(SETTINGS_FILE, &settings.clone().normalized())
    }

    /// Replace the templates file atomically.
    ///
    /// # Errors
    ///
    /// Returns an error if the current file is malformed or the write fails.
    pub fn save_templates(&self, templates: &Templates) -> Result<()> {
        self.save(TEMPLATES_FILE, templates)
    }

    fn load<T: DeserializeOwned + Default>(&self, file: &str) -> Result<T> {
        let path = self.dir.join(file);
        match fs::read(&path) {
            Ok(bytes) => serde_json::from_slice(&bytes)
                .with_context(|| format!("Invalid JSON in {}", path.display())),
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(T::default()),
            Err(e) => Err(e).with_context(|| format!("Cannot read {}", path.display())),
        }
    }

    fn save<T: Serialize + DeserializeOwned + Default>(&self, file: &str, value: &T) -> Result<()> {
        // An automatic settings save must not replace unreadable user data with defaults.
        self.load::<T>(file)?;
        let mut dirs = fs::DirBuilder::new();
        dirs.recursive(true);
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut dirs, 0o700);
        dirs.create(&self.dir)
            .with_context(|| format!("Cannot create {}", self.dir.display()))?;

        // Same-directory temporary files allow atomic replacement. On Unix
        // NamedTempFile creates the file with mode 0600 before any data is written.
        let path = self.dir.join(file);
        let mut temp = NamedTempFile::new_in(&self.dir)
            .with_context(|| format!("Cannot write in {}", self.dir.display()))?;
        let mut bytes = serde_json::to_vec_pretty(value)?;
        bytes.push(b'\n');
        temp.write_all(&bytes)?;
        temp.as_file().sync_all()?;
        temp.persist(&path)
            .with_context(|| format!("Cannot replace {}", path.display()))?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn templates_round_trip_and_replace_without_leftover_files() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let store = Store {
            dir: temp.path().join("purr-top"),
        };
        assert!(store.load_templates()?.is_empty());
        let spec = JobSpec {
            name: "finetune".into(),
            command: "python 'train model.py'".into(),
            env: [("LABEL".into(), "trial=λ".into())].into(),
            ..JobSpec::default()
        };
        let mut templates = Templates::from([("Train".into(), spec)]);
        store.save_templates(&templates)?;
        assert_eq!(store.load_templates()?, templates);
        templates.get_mut("Train").unwrap().cpus = 2;
        store.save_templates(&templates)?;
        assert_eq!(store.load_templates()?, templates);
        assert_eq!(fs::read_dir(&store.dir)?.count(), 1);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            for path in [store.dir.clone(), store.dir.join(TEMPLATES_FILE)] {
                assert_eq!(fs::metadata(path)?.permissions().mode() & 0o077, 0);
            }
        }
        Ok(())
    }

    #[test]
    fn settings_support_partial_files_and_sanitize_window_geometry() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let store = Store {
            dir: temp.path().to_owned(),
        };
        assert_eq!(store.load_settings()?, Settings::default());
        fs::write(
            store.dir.join(SETTINGS_FILE),
            r#"{"light":true,"size":[1,999999],"position":[-1440,0]}"#,
        )?;
        let mut settings = store.load_settings()?;
        assert!(settings.light);
        assert!(!settings.follow_system);
        assert_eq!(settings.accent, Accent::Amber);
        assert!(settings.row_guides && settings.progress_bars && settings.follow_logs);
        assert!(!settings.show_seconds && !settings.utc);
        assert_eq!(settings.intervals(), (1, 2));
        assert_eq!(settings.default_template, None);
        assert_eq!(settings.new_job(&Templates::new()), JobSpec::default());
        assert_eq!(settings.size, [Settings::MIN_SIZE[0], 8192.]);
        assert_eq!(settings.position, Some([-1440., 0.]));
        settings.gpu_strip = true;
        settings.hidden.insert(Column::Priority);
        settings.size = [1280., 800.];
        settings.maximized = true;
        store.save_settings(&settings)?;
        assert_eq!(store.load_settings()?, settings);
        settings.position = Some([f32::NAN, 0.]);
        settings.size = [f32::INFINITY, 720.];
        store.save_settings(&settings)?;
        let restored = store.load_settings()?;
        assert_eq!(restored.size, [1240., 720.]);
        assert!(restored.position.is_none());
        Ok(())
    }

    #[test]
    fn blank_drafts_apply_numeric_defaults_and_fill_partial_settings() -> Result<()> {
        let mut settings: Settings =
            serde_json::from_str(r#"{"defaults":{"gpus":2,"minutes":90}}"#)?;
        assert_eq!(
            settings.new_job(&Templates::new()),
            JobSpec {
                gpus: 2,
                time_limit_secs: 5400,
                ..JobSpec::default()
            }
        );
        settings.defaults = JobDefaults {
            cpus: 0,
            gpus: 0,
            memory_gb: 0,
            minutes: 0,
        };
        let job = settings.new_job(&Templates::new());
        assert_eq!(
            (job.cpus, job.gpus, job.memory_gb, job.time_limit_secs),
            (1, 0, 1, 60)
        );
        settings.defaults.minutes = u32::MAX;
        assert_eq!(
            settings.new_job(&Templates::new()).time_limit_secs,
            u64::from(u32::MAX) * 60
        );
        Ok(())
    }

    #[test]
    fn selected_template_is_cloned_and_missing_template_uses_blank_defaults() {
        let settings = Settings {
            default_template: Some("Train".into()),
            defaults: JobDefaults {
                cpus: 3,
                gpus: 1,
                memory_gb: 16,
                minutes: 45,
            },
            ..Settings::default()
        };
        let template = JobSpec {
            name: "training".into(),
            command: "train".into(),
            ..JobSpec::default()
        };
        let mut templates = Templates::from([("Train".into(), template.clone())]);
        let mut draft = settings.new_job(&templates);
        assert_eq!(draft, template);
        draft.name.clear();
        assert_eq!(templates.remove("Train"), Some(template));
        assert_eq!(
            settings.new_job(&templates),
            JobSpec {
                cpus: 3,
                gpus: 1,
                memory_gb: 16,
                time_limit_secs: 2700,
                ..JobSpec::default()
            }
        );
    }

    #[test]
    fn preferences_survive_presets_and_out_of_range_intervals_revert_independently() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let store = Store {
            dir: temp.path().to_owned(),
        };
        let mut settings = Settings {
            follow_system: true,
            accent: Accent::Vermilion,
            row_guides: false,
            progress_bars: false,
            show_seconds: true,
            utc: true,
            follow_logs: false,
            default_template: Some("Sweep".into()),
            refresh_secs: 10,
            detail_secs: 5,
            ..Settings::default()
        };
        settings.preset(Density::Compact);
        store.save_settings(&settings)?;
        assert_eq!(store.load_settings()?, settings);
        assert_eq!(settings.intervals(), (10, 5));
        assert!(settings.follow_system && settings.utc && settings.show_seconds);
        assert_eq!(settings.accent, Accent::Vermilion);
        assert!(!settings.follow_logs && !settings.progress_bars && !settings.row_guides);
        assert_eq!(settings.default_template.as_deref(), Some("Sweep"));
        for (refresh, detail, expected) in [(0, 10, (1, 10)), (5, 3, (5, 2)), (u64::MAX, 0, (1, 2))]
        {
            let input = serde_json::json!({ "refresh_secs": refresh, "detail_secs": detail });
            fs::write(store.dir.join(SETTINGS_FILE), input.to_string())?;
            let loaded = store.load_settings()?;
            assert_eq!((loaded.refresh_secs, loaded.detail_secs), expected);
        }
        Ok(())
    }

    #[test]
    fn disabling_restore_skips_geometry_without_changing_other_choices() {
        let s = Settings {
            remember_window: false,
            light: true,
            size: [1510., 913.],
            position: Some([55., 91.]),
            maximized: true,
            ..Settings::default()
        }
        .normalized();
        assert_eq!(s.size, Settings::default().size);
        assert!(s.position.is_none() && !s.maximized && s.light);
    }

    #[test]
    fn corrupt_data_is_reported_and_preserved_on_save() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let store = Store {
            dir: temp.path().to_owned(),
        };
        let path = store.dir.join(TEMPLATES_FILE);
        fs::write(&path, b"{")?;
        assert!(store.load_templates().is_err());
        assert!(store.save_templates(&Templates::new()).is_err());
        assert_eq!(fs::read(path)?, b"{");
        store.save_settings(&Settings::default())?;
        Ok(())
    }
}
