use crate::ai_corrector::{AiCorrector, AiProvider, ApiStyle};
use crate::app_identity::AppIdentity;
use crate::json::{self, json_object, JsonError};
use crate::language::Language;
use crate::note::NoteFont;
use crate::note_store::without_bom;
use crate::palette;
use crate::sys::{self, FileError};
use crate::ui;
use std::path::{Path, PathBuf};

/// User-editable settings in settings.json. The app writes it only to create it and through
/// [`AppSettings::update`], which keeps hand edits.
#[derive(Debug, Clone, PartialEq)]
pub struct AppSettings {
    // Global shortcuts. Empty string disables one.
    pub new_note_hotkey: String,

    /// Show/hide: brings notes to the front, or hides them if you're already in a note.
    pub toggle_all_hotkey: String,

    pub notes_list_hotkey: String,

    /// Show all notes, then pick the ones to keep on screen (the choice is saved).
    pub pick_notes_hotkey: String,

    /// Show only the saved selection; again to hide everything.
    pub saved_notes_hotkey: String,

    /// Opens the window for adding Gemini API keys.
    pub api_keys_hotkey: String,

    /// Shows the short guide to Open Note and its shortcuts; again (or Esc) to close it.
    pub help_hotkey: String,

    /// Saves everything and quits Open Note completely (it no longer runs in the background).
    pub quit_hotkey: String,

    /// Set once the app has turned on "Start with Windows" by itself on its first run, so it never
    /// switches it back on after you turn it off.
    pub auto_start_configured: bool,

    /// Set once the app has put itself in the Start menu on its first run. After that it only
    /// keeps an existing shortcut up to date, so a shortcut you delete stays deleted.
    pub start_menu_configured: bool,

    /// The exe the Start menu shortcut was last pointed at; it is rewritten only when the app moves.
    pub start_menu_shortcut_target: String,

    /// Keep every note above other windows, so clicking into another app doesn't cover them.
    pub keep_notes_on_top: bool,

    /// Motion while you drag a note: shake it and it fades away and comes back, throw it and it
    /// slides and bounces off the screen edges, and an archive bin slides in from the right.
    /// Off, notes just move. Also off when Windows' "Show animations" is off.
    pub note_effects: bool,

    /// Off by default. On: while you work in another app the notes fade to 10%, so they stay in
    /// sight without covering it; clicking a note (or any Open Note window) brings them back.
    pub fade_when_inactive: bool,

    /// Turns `fade_when_inactive` on or off.
    pub fade_hotkey: String,

    /// On by default: AI agents on this PC may read the notes and add new ones with the
    /// opennote-ai command (never delete or rewrite them). Turned off on the how-to card.
    pub allow_agents: bool,

    /// How the user writes notes, in their own words, for AI agents to follow; empty: `AgentCommands::DEFAULT_STYLE`.
    pub note_style: String,

    /// The last "what's new" note shown (`NoteManager.WhatsNewId`): after an
    /// update it appears once, and never again, even if it is deleted. A new install starts with it set.
    pub whats_new_seen: String,

    /// Language of the app's menus and windows ("vi", "en", … see `Language::all`),
    /// picked at the first start and changed on the how-to card; empty: not picked yet.
    pub ui_language: String,

    /// The how-to card's language in test builds before 1.1.0 (English or Vietnamese): used as the display
    /// language by someone who had chosen it before there was one.
    pub help_language: String,

    pub default_color: String,
    pub default_opacity: f64,
    pub default_font: NoteFont,
    pub default_font_size: f64,

    /// OpenCode Zen API key (free models such as Big Pickle; create one at opencode.ai).
    /// If empty, the OPENCODE_API_KEY environment variable is used. When set, OpenCode is tried
    /// first and Gemini is the fallback.
    pub open_code_api_key: String,

    /// OpenCode models to try in order (all free).
    pub open_code_models: Vec<String>,

    /// Any other OpenAI-compatible service (OpenRouter, Groq, Cerebras, Mistral...), tried after
    /// OpenCode and before Gemini. Example:
    /// { "name": "OpenRouter", "baseUrl": "https://openrouter.ai/api/v1", "apiKey": "...", "models": ["openrouter/free"] }
    pub ai_services: Vec<AiServiceSetting>,

    /// Your own language ("vi", "en", … see `Language::all`); empty: guessed from Windows.
    pub native_language: String,

    /// The language you're learning: text in your language is translated into it, text in it is checked.
    pub learning_language: String,

    /// Gemini API keys, used in turn. If empty, GEMINI_API_KEY, GEMINI_API_KEY_2, ... environment variables are used.
    pub gemini_api_keys: Vec<String>,

    /// Gemini models to try in order; the next one is used when one is overloaded. Flash-Lite
    /// first: it answers in about a second and is enough for checking a sentence, while Flash is
    /// often overloaded (503, or no answer at all) on free keys.
    pub gemini_models: Vec<String>,

    /// True when settings.json exists but couldn't be read: these are stand-in defaults. Never written.
    pub read_failed: bool,

    /// Strings that were null in the file (a hand edit): while still empty they are written as null again.
    pub nulls: Vec<&'static str>,
}

const GEMINI_MODELS: [&str; 2] = ["gemini-flash-lite-latest", "gemini-flash-latest"];
const OPEN_CODE_MODELS: [&str; 3] = ["big-pickle", "deepseek-v4.1-flash-free", "glm-5.3-flash-free"];

/// The default list up to version 1.0.x, saved in many settings.json files: slow (Flash first)
/// and with two models Google has retired. A file still holding exactly this list gets the new one.
const OLD_DEFAULT_GEMINI_MODELS: [&str; 4] =
    ["gemini-flash-latest", "gemini-flash-lite-latest", "gemini-2.5-flash", "gemini-2.5-flash-lite"];

impl Default for AppSettings {
    fn default() -> Self {
        let hotkey = |key: &str| format!("{}{key}", AppIdentity::HOTKEY_PREFIX);
        AppSettings {
            new_note_hotkey: hotkey("N"),
            toggle_all_hotkey: hotkey("H"),
            notes_list_hotkey: hotkey("M"),
            pick_notes_hotkey: hotkey("P"),
            saved_notes_hotkey: hotkey("J"),
            api_keys_hotkey: hotkey("K"),
            help_hotkey: hotkey("/"),
            quit_hotkey: hotkey("Q"),
            auto_start_configured: false,
            start_menu_configured: false,
            start_menu_shortcut_target: String::new(),
            keep_notes_on_top: true,
            note_effects: true,
            fade_when_inactive: false,
            fade_hotkey: hotkey("F"),
            allow_agents: true,
            note_style: String::new(),
            whats_new_seen: String::new(),
            ui_language: String::new(),
            help_language: String::new(),
            default_color: palette::default_color().hex.into(),
            default_opacity: 0.9,
            default_font: NoteFont::Mono,
            default_font_size: 14.0,
            open_code_api_key: String::new(),
            open_code_models: OPEN_CODE_MODELS.map(str::to_owned).into(),
            ai_services: vec![],
            native_language: String::new(),
            learning_language: "en".into(),
            gemini_api_keys: vec![],
            gemini_models: GEMINI_MODELS.map(str::to_owned).into(),
            read_failed: false,
            nulls: vec![],
        }
    }
}

json_object!(AppSettings, "OpenNote.Core.AppSettings", nulls, {
    "newNoteHotkey" => new_note_hotkey,
    "toggleAllHotkey" => toggle_all_hotkey,
    "notesListHotkey" => notes_list_hotkey,
    "pickNotesHotkey" => pick_notes_hotkey,
    "savedNotesHotkey" => saved_notes_hotkey,
    "apiKeysHotkey" => api_keys_hotkey,
    "helpHotkey" => help_hotkey,
    "quitHotkey" => quit_hotkey,
    "autoStartConfigured" => auto_start_configured,
    "startMenuConfigured" => start_menu_configured,
    "startMenuShortcutTarget" => start_menu_shortcut_target,
    "keepNotesOnTop" => keep_notes_on_top,
    "noteEffects" => note_effects,
    "fadeWhenInactive" => fade_when_inactive,
    "fadeHotkey" => fade_hotkey,
    "allowAgents" => allow_agents,
    "noteStyle" => note_style,
    "whatsNewSeen" => whats_new_seen,
    "uiLanguage" => ui_language,
    "helpLanguage" => help_language,
    "defaultColor" => default_color,
    "defaultOpacity" => default_opacity,
    "defaultFont" => default_font,
    "defaultFontSize" => default_font_size,
    "openCodeApiKey" => open_code_api_key,
    "openCodeModels" => open_code_models,
    "aiServices" => ai_services,
    "nativeLanguage" => native_language,
    "learningLanguage" => learning_language,
    "geminiApiKeys" => gemini_api_keys,
    "geminiModels" => gemini_models,
});

/// One extra OpenAI-compatible AI service in settings.json.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct AiServiceSetting {
    pub name: String,
    pub base_url: String,
    pub api_key: String,
    pub models: Vec<String>,

    /// As `AppSettings::nulls`.
    pub nulls: Vec<&'static str>,
}

json_object!(AiServiceSetting, "OpenNote.Core.AiServiceSetting", nulls, {
    "name" => name,
    "baseUrl" => base_url,
    "apiKey" => api_key,
    "models" => models,
});

impl AppSettings {
    /// The display language: the one picked, else the old card language, else guessed from Windows.
    pub fn display_language(&self) -> &'static Language {
        Language::find(&self.ui_language).or_else(|| Language::find(&self.help_language)).unwrap_or_else(Language::guess_from_windows)
    }

    pub fn native(&self) -> &'static Language {
        Language::find(&self.native_language).unwrap_or_else(Language::guess_from_windows)
    }

    pub fn learning(&self) -> &'static Language {
        Language::find(&self.learning_language).unwrap_or(Language::english())
    }

    pub fn effective_gemini_keys(&self) -> Vec<String> {
        if !self.gemini_api_keys.is_empty() {
            return self.gemini_api_keys.clone();
        }
        (1..=20)
            .filter_map(|i| std::env::var(if i == 1 { "GEMINI_API_KEY".into() } else { format!("GEMINI_API_KEY_{i}") }).ok())
            .filter(|key| !key.is_empty())
            .collect()
    }

    pub fn effective_open_code_keys(&self) -> Vec<String> {
        Some(self.open_code_api_key.clone())
            .filter(|key| !key.trim().is_empty())
            .or_else(|| std::env::var("OPENCODE_API_KEY").ok())
            .filter(|key| !key.trim().is_empty())
            .into_iter()
            .collect()
    }

    /// The AI services to use, in the order they are tried (providers without a key are skipped).
    pub fn create_ai_corrector(&self) -> AiCorrector {
        let chat = |name: &str, base_url: &str, keys, models: &[String]| AiProvider {
            name: name.into(),
            style: ApiStyle::OpenAiChat,
            base_url: base_url.into(),
            keys,
            models: models.to_vec(),
        };
        let mut providers = vec![chat("OpenCode", AiProvider::OPEN_CODE_URL, self.effective_open_code_keys(), &self.open_code_models)];
        for s in self.ai_services.iter().filter(|s| !s.base_url.trim().is_empty()) {
            let name = if s.name.trim().is_empty() { &s.base_url } else { &s.name };
            providers.push(chat(name, &s.base_url, vec![s.api_key.clone()], &s.models));
        }
        providers.push(AiProvider {
            name: "Gemini".into(),
            style: ApiStyle::Gemini,
            base_url: AiProvider::GEMINI_URL.into(),
            keys: self.effective_gemini_keys(),
            models: self.gemini_models.clone(),
        });
        AiCorrector::new(providers, self.native(), self.learning())
    }

    pub fn path_in(directory: &Path) -> PathBuf {
        directory.join("settings.json")
    }

    /// Changes a setting here and in settings.json (used by the tray menu and the keys window).
    /// The file is read again first so hand edits since the last load are kept, and it is never
    /// written while it can't be read. Returns an error message, or None when saved.
    pub fn update(&mut self, directory: &Path, change: impl Fn(&mut AppSettings)) -> Option<String> {
        change(self);
        let path = Self::path_in(directory);
        let mut on_disk = AppSettings::default();
        if path.is_file() {
            on_disk = match read(&path) {
                Ok(settings) => settings,
                Err(ReadError::Json(_)) => {
                    return Some(ui::t("settings.json has a mistake in it, so it wasn't changed. Fix it (tray icon → Edit settings), then Reload settings.").into());
                }
                Err(ReadError::File(e)) => return Some(couldnt_be_saved(&e)),
            };
        }
        change(&mut on_disk);
        write(&path, &on_disk).err().map(|e| couldnt_be_saved(&e))
    }

    /// Loads settings, creating the file with defaults if missing. Also gives an error message for an unreadable file.
    pub fn load(directory: &Path) -> (AppSettings, Option<String>) {
        let path = Self::path_in(directory);
        let loaded = if path.is_file() {
            read(&path)
        } else {
            let defaults = AppSettings::default();
            sys::create_directory(directory).and_then(|()| write(&path, &defaults)).map(|()| defaults).map_err(ReadError::File)
        };
        match loaded {
            Ok(settings) => (settings, None),
            Err(ReadError::Json(JsonError(message)) | ReadError::File(FileError { message, .. })) => {
                let error = ui::t_with("settings.json could not be read ({0}). Using defaults until it's fixed.", &[&message]);
                // AI agents stay locked out until the file can be read: it may be where they were turned off.
                (AppSettings { read_failed: true, allow_agents: false, ..Default::default() }, Some(error))
            }
        }
    }
}

enum ReadError {
    Json(JsonError),
    File(FileError),
}

fn couldnt_be_saved(e: &FileError) -> String {
    ui::t_with("settings.json couldn't be saved: {0}", &[&e.message])
}

fn read(path: &Path) -> Result<AppSettings, ReadError> {
    let bytes = sys::read_file(path).map_err(ReadError::File)?;
    // Hand edits are forgiven a trailing comma or a // comment.
    let mut loaded: AppSettings = json::deserialize(without_bom(&bytes), true).map_err(ReadError::Json)?.unwrap_or_default();
    loaded.nulls.retain(|&name| name != "openCodeApiKey");
    // A hand edit can leave blanks in a list: drop them rather than fail later (nulls never get this far).
    let drop_blanks = |list: &mut Vec<String>| list.retain(|x| !x.trim().is_empty());
    drop_blanks(&mut loaded.open_code_models);
    if loaded.open_code_models.is_empty() {
        loaded.open_code_models = OPEN_CODE_MODELS.map(str::to_owned).into();
    }
    loaded.ai_services.iter_mut().for_each(|service| drop_blanks(&mut service.models));
    drop_blanks(&mut loaded.gemini_api_keys);
    // Numbers too big to be one (1e999) can't be written back, so no setting could be changed any more.
    let usual = AppSettings::default();
    if !loaded.default_opacity.is_finite() {
        loaded.default_opacity = usual.default_opacity;
    }
    if !loaded.default_font_size.is_finite() {
        loaded.default_font_size = usual.default_font_size;
    }
    drop_blanks(&mut loaded.gemini_models);
    if loaded.gemini_models.is_empty() || loaded.gemini_models == OLD_DEFAULT_GEMINI_MODELS {
        loaded.gemini_models = GEMINI_MODELS.map(str::to_owned).into(); // a hand-made list is kept as it is
    }
    Ok(loaded)
}

/// Writes to a temp file first, so a crash mid-write can't leave half a file (and lose the keys).
fn write(path: &Path, settings: &AppSettings) -> Result<(), FileError> {
    let temp = path.with_extension("json.tmp");
    sys::write_to_disk(&temp, &json::serialize(settings)?)?; // on disk before the swap, so a power cut can't leave an empty settings.json
    sys::move_file(&temp, path)
}
