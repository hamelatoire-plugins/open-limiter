//! User presets: save, load and delete the whole plugin state as JSON files (ADR 0016).
//!
//! This file is shared by every Hamelatoire plugin and is copied between them unchanged: keep
//! anything specific to one plugin out of it. The plugin passes in its name, its CLAP ID, the
//! parameters a preset leaves alone (the factory presets' `KEPT` list) and its factory presets'
//! names and descriptions; see `PresetMenu`.
//!
//! A preset is one file, `<presets folder>/<name>.json`:
//!
//! ```json
//! { "format": 1, "plugin": "com.hamelatoire.lofi", "name": "My tape",
//!   "values": { "drive": 8.0, "wob_on": 1.0, ... } }
//! ```
//!
//! Values are plain (units as shown, switches 0 or 1, choices by their index), keyed by
//! parameter ID, like the factory presets. Every parameter is saved. When loading, unknown IDs
//! are ignored and missing ones go back to their default, so presets survive parameters being
//! added or removed; a file that can't be read, is for another plugin or is a newer format is
//! skipped. Everything here runs on the GUI thread; nothing touches the audio thread.

use nice_plug::context::gui::GuiContext;
use nice_plug::prelude::*;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};

/// The file format's version. Bump it only for a change older plugins can't read; they skip
/// such files. Adding fields doesn't need a bump, since unknown fields are ignored.
pub const FORMAT: u32 = 1;

/// The longest file name a preset gets, in characters, before `.json`.
const MAX_NAME_CHARS: usize = 64;

/// Two values closer than this, normalized, count as the same.
const TOLERANCE: f32 = 1e-4;

/// Names Windows reserves for devices, with or without an extension.
const RESERVED: [&str; 22] = [
    "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8", "COM9", "LPT1",
    "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
];

/// The folder user presets go in by default: `<base>/Hamelatoire/<plugin name>/Presets`, where
/// the base is the Documents folder on Windows and Linux and `~/Library/Audio/Presets` on
/// macOS. `None` if the system has no home folder.
pub fn default_dir(plugin_name: &str) -> Option<PathBuf> {
    let base = if cfg!(target_os = "macos") {
        dirs::home_dir().map(|home| home.join("Library").join("Audio").join("Presets"))
    } else {
        dirs::document_dir().or_else(dirs::data_dir).or_else(dirs::home_dir)
    }?;
    let folder = sanitize(plugin_name).unwrap_or_else(|| "Plugin".to_owned());
    Some(base.join("Hamelatoire").join(folder).join("Presets"))
}

/// A file name for a preset name, safe on Windows, macOS and Linux: no path separators or
/// characters Windows forbids, no control characters, no leading dot or trailing dot or space,
/// not a reserved device name, at most `MAX_NAME_CHARS` characters. `None` if nothing is left.
pub fn sanitize(name: &str) -> Option<String> {
    let mut out: String = name
        .trim()
        .chars()
        .map(|c| if c.is_control() || r#"<>:"/\|?*"#.contains(c) { '_' } else { c })
        .take(MAX_NAME_CHARS)
        .collect();
    out = out.trim_end_matches(['.', ' ']).trim_start().to_owned();
    if out.starts_with('.') {
        out.replace_range(..1, "_");
    }
    if out.is_empty() {
        return None;
    }
    let stem = out.split('.').next().unwrap_or("").trim_end();
    if RESERVED.iter().any(|r| r.eq_ignore_ascii_case(stem)) {
        out.insert(0, '_');
    }
    Some(out)
}

/// The file as stored.
#[derive(Serialize, Deserialize)]
struct PresetFile {
    format: u32,
    #[serde(default)]
    plugin: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    values: BTreeMap<String, f32>,
}

/// A user preset in memory.
#[derive(Clone, Debug, PartialEq)]
pub struct UserPreset {
    pub name: String,
    /// Plain values by parameter ID.
    pub values: BTreeMap<String, f32>,
    /// The file it was read from, if any.
    pub path: Option<PathBuf>,
}

impl UserPreset {
    /// The parameters' current values, all of them.
    pub fn capture(name: &str, params: &dyn Params) -> Self {
        let values = params
            .param_map()
            .into_iter()
            // SAFETY: the pointers come from `params`, which is alive for the whole call.
            .map(|(id, ptr, _)| (id, unsafe { ptr.unmodulated_plain_value() }))
            .collect();
        Self { name: name.trim().to_owned(), values, path: None }
    }

    /// The normalized value this preset gives each parameter it sets: its saved value, or the
    /// default for one it doesn't name. Parameters in `kept` are left out.
    pub fn targets(&self, params: &dyn Params, kept: &[&str]) -> Vec<(ParamPtr, f32)> {
        params
            .param_map()
            .into_iter()
            .filter(|(id, _, _)| !kept.contains(&id.as_str()))
            .map(|(id, ptr, _)| {
                // SAFETY: as above.
                let target = unsafe {
                    match self.values.get(&id) {
                        Some(&plain) if plain.is_finite() => ptr.preview_normalized(plain),
                        _ => ptr.default_normalized_value(),
                    }
                };
                (ptr, target)
            })
            .collect()
    }

    /// Whether every parameter it sets still has its value.
    pub fn matches(&self, params: &dyn Params, kept: &[&str]) -> bool {
        self.targets(params, kept)
            .into_iter()
            // SAFETY: as above.
            .all(|(ptr, t)| unsafe { (ptr.unmodulated_normalized_value() - t).abs() < TOLERANCE })
    }

    /// Sets every parameter through the host, as one gesture each, so it can be undone.
    pub fn apply(&self, params: &dyn Params, gui: &GuiContext, kept: &[&str]) {
        for (ptr, target) in self.targets(params, kept) {
            // SAFETY: as above, and this runs on the GUI thread.
            unsafe {
                gui.raw_begin_set_parameter(ptr);
                gui.raw_set_parameter_normalized(ptr, target);
                gui.raw_end_set_parameter(ptr);
            }
        }
    }
}

/// A folder of one plugin's preset files.
pub struct Store {
    dir: PathBuf,
    plugin_id: String,
}

impl Store {
    pub fn new(dir: PathBuf, plugin_id: &str) -> Self {
        Self { dir, plugin_id: plugin_id.to_owned() }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Where the preset with this name lives, or `None` for a name with nothing usable in it.
    pub fn path(&self, name: &str) -> Option<PathBuf> {
        sanitize(name).map(|file| self.dir.join(format!("{file}.json")))
    }

    /// Whether saving under this name would replace a file.
    pub fn exists(&self, name: &str) -> bool {
        self.path(name).is_some_and(|p| p.exists())
    }

    /// Writes the preset, replacing any with the same file name. It's written to a temporary
    /// file first, so a failed write never leaves half a preset.
    pub fn save(&self, preset: &UserPreset) -> io::Result<PathBuf> {
        let path = self.path(&preset.name).ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "the name is empty"))?;
        fs::create_dir_all(&self.dir)?;
        let file = PresetFile {
            format: FORMAT,
            plugin: self.plugin_id.clone(),
            name: preset.name.clone(),
            values: preset.values.iter().filter(|(_, v)| v.is_finite()).map(|(k, v)| (k.clone(), *v)).collect(),
        };
        let json = serde_json::to_string_pretty(&file).map_err(io::Error::other)?;
        let temp = path.with_extension("json.tmp");
        fs::write(&temp, json + "\n")?;
        fs::rename(&temp, &path).inspect_err(|_| {
            let _ = fs::remove_file(&temp);
        })?;
        Ok(path)
    }

    /// Reads one file. `None` if it isn't a preset this plugin can load.
    pub fn read(&self, path: &Path) -> Option<UserPreset> {
        let text = fs::read_to_string(path).ok()?;
        let file: PresetFile = serde_json::from_str(&text).ok()?;
        if file.format == 0 || file.format > FORMAT || (!file.plugin.is_empty() && file.plugin != self.plugin_id) {
            return None;
        }
        let stem = path.file_stem()?.to_str()?;
        // The file name wins, so renaming the file renames the preset; the stored name only
        // brings back the characters the file name couldn't hold.
        let name = match sanitize(&file.name) {
            Some(s) if s.eq_ignore_ascii_case(stem) => file.name.trim().to_owned(),
            _ => stem.to_owned(),
        };
        let values = file.values.into_iter().filter(|(_, v)| v.is_finite()).collect();
        Some(UserPreset { name, values, path: Some(path.to_owned()) })
    }

    /// Every preset in the folder, sorted by name, and how many `.json` files were skipped.
    /// A missing folder has none.
    pub fn load_all(&self) -> (Vec<UserPreset>, usize) {
        let Ok(entries) = fs::read_dir(&self.dir) else {
            return (Vec::new(), 0);
        };
        let mut skipped = 0;
        let mut presets: Vec<UserPreset> = entries
            .filter_map(Result::ok)
            .map(|e| e.path())
            .filter(|p| p.is_file() && p.extension().is_some_and(|e| e.eq_ignore_ascii_case("json")))
            .filter_map(|p| {
                let preset = self.read(&p);
                skipped += usize::from(preset.is_none());
                preset
            })
            .collect();
        presets.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()).then_with(|| a.name.cmp(&b.name)));
        (presets, skipped)
    }

    /// Deletes a preset's file.
    pub fn delete(&self, preset: &UserPreset) -> io::Result<()> {
        match preset.path.clone().or_else(|| self.path(&preset.name)) {
            Some(path) => fs::remove_file(path),
            None => Err(io::Error::new(io::ErrorKind::NotFound, "no such preset")),
        }
    }

    /// Shows the folder in the system's file manager, creating it first.
    pub fn open_folder(&self) -> io::Result<()> {
        fs::create_dir_all(&self.dir)?;
        let program = if cfg!(target_os = "windows") {
            "explorer"
        } else if cfg!(target_os = "macos") {
            "open"
        } else {
            "xdg-open"
        };
        std::process::Command::new(program).arg(&self.dir).spawn().map(drop)
    }
}

/// A factory preset as the menu shows it.
pub struct Factory<'a> {
    pub name: &'a str,
    pub description: &'a str,
}

enum Dialog {
    None,
    /// Asking for a name. `overwrite` once the user was warned the name is taken.
    Save { name: String, overwrite: bool },
    Delete(UserPreset),
}

/// The editor's preset menu, with Save, Delete and the folder button. Keep one in the editor,
/// call `refresh` when the window opens and `ui` in the header.
pub struct PresetMenu {
    store: Option<Store>,
    kept: &'static [&'static str],
    /// The user preset last loaded or saved, by name, or empty. Shared with a `#[persist]`
    /// field so it's saved with the project.
    selected: Arc<RwLock<String>>,
    presets: Vec<UserPreset>,
    skipped: usize,
    dialog: Dialog,
    error: Option<String>,
    menu_was_open: bool,
}

impl PresetMenu {
    /// `plugin_name` names the folder (`Plugin::NAME`), `plugin_id` goes in every file
    /// (`ClapPlugin::CLAP_ID`), `kept` lists the parameters loading leaves alone.
    pub fn new(plugin_name: &str, plugin_id: &str, kept: &'static [&'static str], selected: Arc<RwLock<String>>) -> Self {
        Self::with_store(default_dir(plugin_name).map(|dir| Store::new(dir, plugin_id)), kept, selected)
    }

    pub fn with_store(store: Option<Store>, kept: &'static [&'static str], selected: Arc<RwLock<String>>) -> Self {
        Self { store, kept, selected, presets: Vec::new(), skipped: 0, dialog: Dialog::None, error: None, menu_was_open: false }
    }

    /// Reads the folder again.
    pub fn refresh(&mut self) {
        (self.presets, self.skipped) = self.store.as_ref().map(Store::load_all).unwrap_or_default();
    }

    pub fn presets(&self) -> &[UserPreset] {
        &self.presets
    }

    fn selected_name(&self) -> String {
        self.selected.read().map(|s| s.clone()).unwrap_or_default()
    }

    fn select(&self, name: &str) {
        if let Ok(mut s) = self.selected.write() {
            name.clone_into(&mut s);
        }
    }

    /// The selected user preset, if it still exists.
    fn selected_preset(&self) -> Option<&UserPreset> {
        let name = self.selected_name();
        (!name.is_empty()).then(|| self.presets.iter().find(|p| p.name == name)).flatten()
    }

    /// The name the menu shows: the selected user preset while the parameters match it, else
    /// the factory preset they match, else "Custom".
    pub fn current_name<'a>(&'a self, params: &dyn Params, factory: &[Factory<'a>], current_factory: Option<usize>) -> &'a str {
        match self.selected_preset() {
            Some(p) if p.matches(params, self.kept) => &p.name,
            _ => current_factory.and_then(|i| factory.get(i)).map_or("Custom", |f| f.name),
        }
    }

    /// The menu, Save, Delete and the folder button, laid out left to right. Returns the index
    /// of the factory preset the user picked, for the plugin to apply.
    pub fn ui(&mut self, ui: &mut egui::Ui, params: &dyn Params, gui: &GuiContext, factory: &[Factory], current_factory: Option<usize>) -> Option<usize> {
        let mut picked_factory = None;
        let mut picked_user = None;
        let shown = self.current_name(params, factory, current_factory).to_owned();
        let user_shown = self.selected_preset().is_some_and(|p| p.name == shown);

        let menu = egui::ComboBox::from_id_salt("preset").width(170.0).selected_text(shown.as_str()).show_ui(ui, |ui| {
            if !self.menu_was_open {
                self.refresh();
            }
            let weak = ui.visuals().weak_text_color();
            ui.label(egui::RichText::new("FACTORY").size(10.0).color(weak));
            for (i, f) in factory.iter().enumerate() {
                if ui.selectable_label(!user_shown && current_factory == Some(i), f.name).on_hover_text(f.description).clicked() {
                    picked_factory = Some(i);
                }
            }
            ui.separator();
            ui.label(egui::RichText::new("USER").size(10.0).color(weak));
            if self.store.is_none() {
                ui.label(egui::RichText::new("No presets folder on this system").color(weak));
            } else if self.presets.is_empty() {
                ui.label(egui::RichText::new("None yet: use Save").color(weak));
            }
            for (i, p) in self.presets.iter().enumerate() {
                if ui.selectable_label(user_shown && p.name == shown, p.name.as_str()).clicked() {
                    picked_user = Some(i);
                }
            }
            if self.skipped > 0 {
                ui.label(egui::RichText::new(format!("{} file(s) couldn't be read", self.skipped)).size(10.0).color(weak))
                    .on_hover_text("Files that aren't valid presets for this plugin, or are from a newer version");
            }
        });
        self.menu_was_open = menu.inner.is_some();

        if picked_factory.is_some() {
            // The plugin applies it.
            self.select("");
            self.error = None;
        }
        if let Some(p) = picked_user.and_then(|i| self.presets.get(i)) {
            p.apply(params, gui, self.kept);
            self.select(&p.name.clone());
            self.error = None;
        }

        let has_store = self.store.is_some();
        if ui.add_enabled(has_store, egui::Button::new("Save")).on_hover_text("Save the current settings as a user preset").clicked() {
            self.dialog = Dialog::Save { name: self.selected_name(), overwrite: false };
            self.error = None;
        }
        let deletable = self.selected_preset().cloned();
        let hover = deletable.as_ref().map_or("Select a user preset to delete it".to_owned(), |p| format!("Delete the user preset \"{}\"", p.name));
        if ui.add_enabled(deletable.is_some(), egui::Button::new("Delete")).on_hover_text(hover).clicked() {
            if let Some(p) = deletable {
                self.dialog = Dialog::Delete(p);
            }
        }
        let folder_hover = self.store.as_ref().map_or("No presets folder on this system".to_owned(), |s| s.dir().display().to_string());
        if ui.add_enabled(has_store, egui::Button::new("Folder")).on_hover_text(format!("Open the presets folder: {folder_hover}")).clicked() {
            if let Some(Err(e)) = self.store.as_ref().map(Store::open_folder) {
                self.error = Some(format!("Couldn't open the folder: {e}"));
            }
        }
        if let Some(e) = &self.error {
            ui.label(egui::RichText::new(e).color(ui.visuals().error_fg_color));
        }

        self.dialogs(ui.ctx(), params);
        picked_factory
    }

    fn dialogs(&mut self, ctx: &egui::Context, params: &dyn Params) {
        match std::mem::replace(&mut self.dialog, Dialog::None) {
            Dialog::None => {}
            Dialog::Save { mut name, mut overwrite } => {
                let mut save = false;
                let mut cancel = false;
                let response = egui::Modal::new(egui::Id::unique("user-preset-save")).show(ctx, |ui| {
                    ui.set_width(300.0);
                    ui.heading("Save preset");
                    let edit = ui.add(egui::TextEdit::singleline(&mut name).hint_text("Preset name").desired_width(f32::INFINITY));
                    if !edit.has_focus() && !overwrite {
                        edit.request_focus();
                    }
                    if edit.changed() {
                        overwrite = false;
                    }
                    let enter = edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                    if overwrite {
                        ui.label(format!("\"{}\" already exists. Replace it?", name.trim()));
                    }
                    if let Some(e) = &self.error {
                        ui.label(egui::RichText::new(e).color(ui.visuals().error_fg_color));
                    }
                    ui.horizontal(|ui| {
                        let valid = sanitize(&name).is_some();
                        save = ui.add_enabled(valid, egui::Button::new(if overwrite { "Replace" } else { "Save" })).clicked() || (enter && valid);
                        cancel = ui.button("Cancel").clicked();
                    });
                });
                if cancel || response.should_close() {
                    self.error = None;
                    return;
                }
                if save {
                    if !overwrite && self.store.as_ref().is_some_and(|s| s.exists(&name)) {
                        overwrite = true;
                    } else if let Some(store) = &self.store {
                        let preset = UserPreset::capture(&name, params);
                        match store.save(&preset) {
                            Ok(_) => {
                                self.select(&preset.name);
                                self.refresh();
                                self.error = None;
                                return;
                            }
                            Err(e) => self.error = Some(format!("Couldn't save: {e}")),
                        }
                    }
                }
                self.dialog = Dialog::Save { name, overwrite };
            }
            Dialog::Delete(preset) => {
                let mut delete = false;
                let mut cancel = false;
                let response = egui::Modal::new(egui::Id::unique("user-preset-delete")).show(ctx, |ui| {
                    ui.set_width(300.0);
                    ui.heading("Delete preset");
                    ui.label(format!("Delete the user preset \"{}\"? Its file goes too.", preset.name));
                    ui.horizontal(|ui| {
                        delete = ui.button("Delete").clicked();
                        cancel = ui.button("Cancel").clicked();
                    });
                });
                if cancel || response.should_close() {
                    return;
                }
                if delete {
                    if let Some(store) = &self.store {
                        match store.delete(&preset) {
                            Ok(()) => self.select(""),
                            Err(e) => self.error = Some(format!("Couldn't delete: {e}")),
                        }
                    }
                    self.refresh();
                    return;
                }
                self.dialog = Dialog::Delete(preset);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Enum, Debug, Clone, Copy, PartialEq, Eq)]
    enum Shape {
        Sine,
        Square,
        Saw,
    }

    #[derive(Params)]
    struct TestParams {
        #[id = "gain"]
        gain: FloatParam,
        #[id = "freq"]
        freq: FloatParam,
        #[id = "on"]
        on: BoolParam,
        #[id = "shape"]
        shape: EnumParam<Shape>,
        #[id = "steps"]
        steps: IntParam,
        #[id = "mix"]
        mix: FloatParam,
    }

    impl Default for TestParams {
        fn default() -> Self {
            Self {
                gain: FloatParam::new("Gain", 0.0, FloatRange::Linear { min: -24.0, max: 24.0 }).with_step_size(0.1),
                freq: FloatParam::new("Freq", 1_000.0, FloatRange::Skewed { min: 20.0, max: 20_000.0, factor: FloatRange::skew_factor(-2.0) }),
                on: BoolParam::new("On", true),
                shape: EnumParam::new("Shape", Shape::Sine),
                steps: IntParam::new("Steps", 4, IntRange::Linear { min: 1, max: 16 }),
                mix: FloatParam::new("Mix", 1.0, FloatRange::Linear { min: 0.0, max: 1.0 }),
            }
        }
    }

    const KEPT: [&str; 1] = ["mix"];

    /// Sets a parameter the way a host does.
    fn set<P: Param>(param: &P, value: P::Plain) {
        // SAFETY: the parameter outlives the call, and nothing else reads it meanwhile.
        unsafe { param.as_ptr()._internal_set_normalized_value(param.preview_normalized(value)) };
    }

    /// What `apply` does, without a host.
    fn apply(preset: &UserPreset, params: &TestParams, kept: &[&str]) {
        for (ptr, t) in preset.targets(params, kept) {
            // SAFETY: as above.
            unsafe { ptr._internal_set_normalized_value(t) };
        }
    }

    /// A fresh, empty folder under the system's temp folder.
    fn temp_store(test: &str) -> Store {
        let dir = std::env::temp_dir().join(format!("hamelatoire-user-presets-{}-{test}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        Store::new(dir, "com.example.test")
    }

    fn changed() -> TestParams {
        let p = TestParams::default();
        set(&p.gain, -7.3);
        set(&p.freq, 345.6);
        set(&p.on, false);
        set(&p.shape, Shape::Saw);
        set(&p.steps, 11);
        set(&p.mix, 0.25);
        p
    }

    #[test]
    fn save_then_load_round_trips() {
        let store = temp_store("round-trip");
        let source = changed();
        store.save(&UserPreset::capture("  My Tape ", &source)).unwrap();
        let (loaded, skipped) = store.load_all();
        assert_eq!(skipped, 0);
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[0].name, "My Tape");

        let target = TestParams::default();
        apply(&loaded[0], &target, &[]);
        assert!((target.gain.value() - -7.3).abs() < 1e-4);
        assert!((target.freq.value() - 345.6).abs() < 1e-2);
        assert!(!target.on.value());
        assert_eq!(target.shape.value(), Shape::Saw);
        assert_eq!(target.steps.value(), 11);
        assert!((target.mix.value() - 0.25).abs() < 1e-6);
        assert!(loaded[0].matches(&target, &[]));
        assert!(loaded[0].matches(&source, &KEPT));
        let _ = fs::remove_dir_all(store.dir());
    }

    #[test]
    fn kept_parameters_are_left_alone_and_moves_are_noticed() {
        let preset = UserPreset::capture("x", &changed());
        let target = TestParams::default();
        apply(&preset, &target, &KEPT);
        assert_eq!(target.mix.value(), 1.0);
        assert!(preset.matches(&target, &KEPT));
        set(&target.mix, 0.5);
        assert!(preset.matches(&target, &KEPT), "a kept parameter doesn't count");
        set(&target.gain, 3.0);
        assert!(!preset.matches(&target, &KEPT));
    }

    #[test]
    fn unknown_ids_are_ignored_and_missing_ones_go_to_their_default() {
        let store = temp_store("ids");
        fs::create_dir_all(store.dir()).unwrap();
        fs::write(
            store.dir().join("Old.json"),
            r#"{ "format": 1, "plugin": "com.example.test", "name": "Old",
                 "values": { "gain": 5.0, "removed_param": 3.0, "shape": 1.0 }, "future_field": true }"#,
        )
        .unwrap();
        let (loaded, skipped) = store.load_all();
        assert_eq!((loaded.len(), skipped), (1, 0));
        let target = changed();
        apply(&loaded[0], &target, &KEPT);
        assert!((target.gain.value() - 5.0).abs() < 1e-4);
        assert_eq!(target.shape.value(), Shape::Square);
        assert_eq!(target.freq.value(), 1_000.0, "missing goes to its default");
        assert!(target.on.value());
        assert_eq!(target.steps.value(), 4);
        assert_eq!(target.mix.value(), 0.25, "kept");
        let _ = fs::remove_dir_all(store.dir());
    }

    #[test]
    fn bad_files_are_skipped() {
        let store = temp_store("bad");
        fs::create_dir_all(store.dir()).unwrap();
        let files = [
            ("Broken.json", "{ not json"),
            ("Empty.json", ""),
            ("Array.json", "[1, 2, 3]"),
            ("Other plugin.json", r#"{ "format": 1, "plugin": "com.example.other", "values": {} }"#),
            ("Future.json", r#"{ "format": 99, "plugin": "com.example.test", "values": {} }"#),
            ("Wrong type.json", r#"{ "format": 1, "values": { "gain": "loud" } }"#),
        ];
        for (name, text) in files {
            fs::write(store.dir().join(name), text).unwrap();
        }
        fs::write(store.dir().join("notes.txt"), "not a preset").unwrap();
        fs::write(store.dir().join("Good.json"), r#"{ "format": 1, "values": { "gain": 1.0 } }"#).unwrap();
        let (loaded, skipped) = store.load_all();
        assert_eq!(loaded.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(), ["Good"]);
        assert_eq!(skipped, files.len());
        let _ = fs::remove_dir_all(store.dir());
    }

    #[test]
    fn a_missing_folder_has_no_presets() {
        let store = temp_store("missing");
        assert_eq!(store.load_all().0.len(), 0);
    }

    #[test]
    fn names_are_sorted_renamed_files_win_and_delete_removes_the_file() {
        let store = temp_store("names");
        let params = TestParams::default();
        for name in ["beta", "Alpha", "A/B: test?"] {
            store.save(&UserPreset::capture(name, &params)).unwrap();
        }
        assert!(store.dir().join("A_B_ test_.json").exists());
        assert!(store.exists("Alpha") && store.exists("A/B: test?") && !store.exists("Delta"));
        fs::rename(store.dir().join("beta.json"), store.dir().join("Gamma.json")).unwrap();
        let (loaded, _) = store.load_all();
        let names: Vec<_> = loaded.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, ["A/B: test?", "Alpha", "Gamma"]);

        store.delete(&loaded[1]).unwrap();
        let names: Vec<_> = store.load_all().0.into_iter().map(|p| p.name).collect();
        assert_eq!(names, ["A/B: test?", "Gamma"]);
        let _ = fs::remove_dir_all(store.dir());
    }

    #[test]
    fn saving_replaces_a_preset_with_the_same_name() {
        let store = temp_store("replace");
        let params = changed();
        store.save(&UserPreset::capture("Same", &TestParams::default())).unwrap();
        store.save(&UserPreset::capture("Same", &params)).unwrap();
        let (loaded, _) = store.load_all();
        assert_eq!(loaded.len(), 1);
        assert!(loaded[0].matches(&params, &[]));
        assert!(!fs::read_dir(store.dir()).unwrap().any(|e| e.unwrap().path().extension().is_some_and(|e| e == "tmp")));
        let _ = fs::remove_dir_all(store.dir());
    }

    #[test]
    fn names_are_sanitized() {
        assert_eq!(sanitize("Warm Tape").as_deref(), Some("Warm Tape"));
        assert_eq!(sanitize("  padded  ").as_deref(), Some("padded"));
        assert_eq!(sanitize(r#"a<b>c:d"e/f\g|h?i*j"#).as_deref(), Some("a_b_c_d_e_f_g_h_i_j"));
        assert_eq!(sanitize("tab\there").as_deref(), Some("tab_here"));
        assert_eq!(sanitize("ends with dots...").as_deref(), Some("ends with dots"));
        assert_eq!(sanitize(".hidden").as_deref(), Some("_hidden"));
        assert_eq!(sanitize("..").as_deref(), None);
        assert_eq!(sanitize("CON").as_deref(), Some("_CON"));
        assert_eq!(sanitize("nul.txt").as_deref(), Some("_nul.txt"));
        assert_eq!(sanitize("Com1").as_deref(), Some("_Com1"));
        assert_eq!(sanitize("CONSOLE").as_deref(), Some("CONSOLE"));
        assert_eq!(sanitize("Café ☕").as_deref(), Some("Café ☕"));
        assert_eq!(sanitize(""), None);
        assert_eq!(sanitize("   "), None);
        assert_eq!(sanitize(&"x".repeat(200)).map(|s| s.chars().count()), Some(MAX_NAME_CHARS));
    }

    #[test]
    fn the_default_folder_is_per_plugin() {
        if let Some(dir) = default_dir("Open Test: 2") {
            assert!(dir.ends_with(Path::new("Hamelatoire").join("Open Test_ 2").join("Presets")));
        }
    }
}
