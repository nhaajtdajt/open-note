//! App.xaml.cs: the one value everything hangs from, startup, shutdown and the global shortcuts.

use crate::note_manager::NoteManager;
use crate::tray::Tray;
use crate::views::{api_keys_window, help_window, language_pick_window, notes_list_window, View};
use crate::views::note_window::menus::Exports;
use opennote_core::{
    note_file, ui as texts, AgentCommands, AgentNotes, AiCorrector, AppIdentity, AppSettings, FileError, Guid, HotkeyGesture, Language, Note,
    NoteStore, PictureError,
};
use opennote_platform::agent_pipe::{AgentServer, Command, Reply};
use opennote_platform::hotkeys::Hotkeys;
use opennote_platform::single_instance::{self, Instance, Launch};
use opennote_platform::speech::Speech;
use opennote_platform::system::SessionEnd;
use opennote_platform::{dialogs, memory, packaging, shortcut, startup};
use opennote_ui::gfx::Canvas;
use opennote_ui::{later, outside, post, quit, time, Application, Event, WinId};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};
use texts::{t, t_with};

/// How long the helper left behind at shutdown waits before bringing Open Note back.
const RESUME_DELAY: Duration = Duration::from_secs(20);

pub struct App {
    pub data_directory: PathBuf,
    custom_data_directory: bool,
    pub notes: NoteManager,
    /// AI text checking; built from settings.json (and rebuilt on Reload settings).
    pub ai: Arc<AiCorrector>,
    /// Offline read-aloud (Windows voices); the speech engine is only created while reading.
    pub speech: Speech,
    pub tray: Option<Tray>,
    hotkeys: Option<Hotkeys>,
    _session: Option<SessionEnd>,
    _agents: Option<AgentServer>,
    pub(crate) exports: Exports,
    /// The windows that aren't notes. One is taken out while it handles an event, so it can be given the app.
    views: HashMap<WinId, Box<dyn View>>,
    notes_list: WinId,
    help: WinId,
    api_keys: WinId,
    /// One of Open Note's windows is the one in use.
    active: bool,
    /// A note file to open once started (a double-click on an .onote file).
    note_file: Option<PathBuf>,
    settings_error: Option<String>,
    #[cfg(test)]
    pub(crate) save_warnings: usize,
    /// Last, so another copy can only start when everything above is gone.
    _instance: Instance,
}

/// Runs the app; the process's exit code.
pub fn start(args: Vec<String>) -> i32 {
    let resumed = args.iter().any(|a| a == "--resume");
    if resumed {
        // Started by a previous version as Windows began ending the session. If the PC really shuts
        // down, this window-less process simply ends with it; if the shutdown was cancelled, it
        // carries on after a pause and becomes Open Note again.
        std::thread::sleep(RESUME_DELAY);
    }
    let (data, custom) = crate::data_directory(&args);
    let id = single_instance::instance_id(&data.to_string_lossy());
    let note_file = args
        .iter()
        .filter(|a| a.to_lowercase().ends_with(note_file::EXTENSION) && Path::new(a).is_file())
        .find_map(|a| std::path::absolute(a).ok());
    // One instance per data folder. Launching again asks the running instance for a new note;
    // "--exit" asks it to save and quit (used when updating the app).
    let file = note_file.as_ref().map(|f| f.to_string_lossy());
    let launch = Launch { exit: args.iter().any(|a| a == "--exit"), resumed, note_file: file.as_deref() };
    let mut instance = match single_instance::start_in(&data, &id, &launch) {
        Ok(Some(instance)) => instance,
        Ok(None) => return 0,
        Err(_) if launch.exit => return 1,
        Err(e) => {
            crate::couldnt_start(&e.message(), &data);
            return 1;
        }
    };
    let heard = instance.listen(
        || {
            post(|a: &mut App| {
                a.notes.create_note(Default::default());
            })
        },
        || post(App::exit_from_signal),
    );
    log_panics(&data);

    let (settings, settings_error) = AppSettings::load(&data);
    let notes = heard.map_err(|e| e.message()).and_then(|()| NoteManager::new(NoteStore::new(&data), settings).map_err(|e| e.message));
    let notes = match notes {
        Ok(notes) => notes,
        Err(reason) => {
            log_error(&data, &reason);
            crate::couldnt_start(&reason, &data);
            return 1;
        }
    };
    opennote_ui::run(move || {
        let mut app = App {
            data_directory: data,
            custom_data_directory: custom,
            ai: Arc::new(notes.settings.create_ai_corrector()),
            notes,
            speech: Speech::default(),
            tray: None,
            hotkeys: None,
            _session: None,
            _agents: None,
            exports: Exports::default(),
            views: HashMap::new(),
            notes_list: WinId::NONE,
            help: WinId::NONE,
            api_keys: WinId::NONE,
            active: false,
            note_file,
            settings_error,
            #[cfg(test)]
            save_warnings: 0,
            _instance: instance,
        };
        let settings = &app.notes.settings;
        texts::use_language(settings.display_language());
        if app.notes.is_first_run() && settings.ui_language.is_empty() {
            let suggested = settings.display_language();
            language_pick_window::open(&mut app, suggested); // ends in `language_picked`
        } else {
            app.go(&id);
        }
        app
    });
    0
}

impl App {
    #[cfg(test)]
    pub(crate) fn scripted(data_directory: PathBuf) -> Self {
        let id = opennote_core::Guid::new().to_n();
        let instance = single_instance::start(&id, &Launch { exit: false, resumed: false, note_file: None }).unwrap().unwrap();
        let (settings, _) = AppSettings::load(&data_directory);
        let notes = NoteManager::new(NoteStore::new(&data_directory), settings).unwrap();
        Self {
            custom_data_directory: true, data_directory, ai: Arc::new(notes.settings.create_ai_corrector()), notes,
            speech: Speech::default(), tray: None, hotkeys: None, _session: None, _agents: None,
            exports: Exports::default(),
            views: HashMap::new(), notes_list: WinId::NONE, help: WinId::NONE, api_keys: WinId::NONE,
            active: false, note_file: None, settings_error: None, save_warnings: 0, _instance: instance,
        }
    }

    /// The very first start: the language Open Note speaks was chosen. One other than English is also
    /// taken as your own language for Check with AI (someone picking English may well be learning it,
    /// so then that is still guessed from Windows).
    pub fn language_picked(&mut self, chosen: &'static Language) {
        self.notes.settings.update(&self.data_directory, |x| {
            x.ui_language = chosen.code.into();
            if x.native_language.is_empty() && chosen != Language::english() {
                x.native_language = chosen.code.into();
            }
        });
        let id = single_instance::instance_id(&self.data_directory.to_string_lossy());
        self.go(&id);
    }

    /// The rest of the start, once the display language is known.
    fn go(&mut self, id: &str) {
        texts::use_language(self.notes.settings.display_language());
        self.ai = Arc::new(self.notes.settings.create_ai_corrector());
        self.tray = Tray::new().map_err(|e| log_error(&self.data_directory, &e.message())).ok();
        self.hotkeys = Hotkeys::new().ok();

        self.notes.restore_windows();
        if self.notes.settings.fade_when_inactive {
            self.notes.set_faded(true); // starting in the background, with another app in front
        }
        self.configure_start_with_windows();
        let warning = self.settings_error.take();
        self.register_hotkeys(warning);
        self._session = SessionEnd::watch(|| save_for_session_end(Duration::from_secs(3))).ok();
        self._agents = AgentServer::start_guarded(id, |command, request| {
            answer_agent(command, request.deadline, move || request.active())
        }).ok();

        // Someone who just installed Open Note sees how to use it before anything else.
        if self.notes.is_first_run() {
            self.notes.create_welcome_note();
            later(App::toggle_help);
            // A new install already has everything: no "what's new" note later.
            if !self.notes.settings.read_failed {
                self.notes.settings.update(&self.data_directory, |x| x.whats_new_seen = NoteManager::WHATS_NEW_ID.into());
            }
        } else {
            self.notes.create_whats_new_note();
        }
        if let Some(file) = self.note_file.take() {
            later(move |a: &mut App| a.open_note_file(&file));
        }
        self.trim_soon(3.0);
    }

    // ---------- The windows that aren't notes ----------

    /// Keeps a window's state until it is destroyed.
    pub fn add_view(&mut self, win: WinId, view: Box<dyn View>) {
        self.views.insert(win, view);
    }

    pub fn show_notes_list(&mut self) {
        if !self.notes_list.exists() {
            self.notes_list = notes_list_window::open(self);
        }
        // Back from being minimized, in front, with the cursor in the search box.
        self.notes_list.show();
        self.notes_list.activate();
        if let Some(mut list) = self.views.remove(&self.notes_list) {
            list.reopened(self);
            self.views.insert(self.notes_list, list);
        }
    }

    /// The list shortcut: opens the list, and closes it when it is the window in front. A list left
    /// open behind other windows is brought to the front instead of being closed unseen.
    pub fn toggle_notes_list(&mut self) {
        if self.notes_list.visible() && self.notes_list.active() {
            self.notes_list.destroy();
        } else {
            self.show_notes_list();
        }
    }

    /// The AI languages and keys window (one at a time).
    pub fn show_api_keys(&mut self) {
        if !self.api_keys.exists() {
            self.api_keys = api_keys_window::open(self);
        }
        self.api_keys.show();
        self.api_keys.activate();
    }

    /// The guide card in the middle of the screen; the shortcut again closes it.
    pub fn toggle_help(&mut self) {
        if self.help.exists() {
            self.event(self.help, &Event::CloseRequested);
        } else {
            self.help = help_window::open(self);
            self.help.show();
            self.help.activate();
        }
    }

    /// Any change that a list of notes would show (text, state, color…).
    pub fn notes_changed(&mut self) {
        if let Some(mut list) = self.views.remove(&self.notes_list) {
            list.notes_changed(self);
            self.views.insert(self.notes_list, list);
        }
    }

    // ---------- Settings ----------

    /// Changes settings.json; says so on the tray icon when it can't be saved.
    pub fn change_settings(&mut self, change: impl Fn(&mut AppSettings)) {
        if let Some(error) = self.notes.settings.update(&self.data_directory, change) {
            self.warn(t("Couldn't save the setting"), &error);
        }
    }

    /// Changes the display language (from the how-to card); windows opened from now on use it.
    pub fn set_ui_language(&mut self, language: &'static Language) {
        texts::use_language(language);
        self.change_settings(|x| x.ui_language = language.code.into());
    }

    /// Saves your language and the one you're learning; Check with AI, spell check and read aloud follow them at once.
    pub fn save_languages(&mut self, native: &'static Language, learning: &'static Language) {
        let error = self.notes.settings.update(&self.data_directory, |x| {
            x.native_language = native.code.into();
            x.learning_language = learning.code.into();
        });
        self.ai = Arc::new(self.notes.settings.create_ai_corrector());
        self.notes.apply_languages();
        if let Some(error) = error {
            self.warn(t("Couldn't save the languages"), &error);
        }
    }

    /// Saves checked keys to settings.json and starts using them right away; what went wrong, or None.
    pub fn save_gemini_keys(&mut self, keys: &[String]) -> Option<String> {
        let error = self.notes.settings.update(&self.data_directory, |x| x.gemini_api_keys = keys.to_vec());
        self.ai = Arc::new(self.notes.settings.create_ai_corrector()); // usable now even if the file couldn't be written
        error
    }

    /// The fade shortcut / tray item: turns "fade when inactive" on or off and shows the result right away.
    pub fn toggle_fade_when_inactive(&mut self) {
        let on = !self.notes.settings.fade_when_inactive;
        let error = self.notes.settings.update(&self.data_directory, |x| x.fade_when_inactive = on);
        // The shortcut is usually pressed while another app is in front.
        self.notes.set_faded(on && !self.active);
        let key = self.notes.settings.fade_hotkey.clone();
        match (error, on) {
            (Some(error), _) => self.warn(t("Couldn't save the setting"), &error),
            (None, true) => self.info(t("Notes fade while you use other apps"), &t_with("Click a note to bring them back. {0} turns this off.", &[&key])),
            (None, false) => self.info(t("Notes stay solid"), &t_with("{0} turns fading back on.", &[&key])),
        }
    }

    /// Re-reads settings.json and re-registers the global shortcuts.
    pub fn reload_settings(&mut self) {
        let (mut fresh, error) = AppSettings::load(&self.data_directory);
        let old = &self.notes.settings;
        if fresh.read_failed {
            // An unreadable file mustn't turn AI agents back on.
            (fresh.allow_agents, fresh.note_style) = (old.allow_agents, old.note_style.clone());
        }
        // What only the app itself writes stays as it is, as does what the running copy already did.
        fresh.read_failed = old.read_failed;
        fresh.auto_start_configured = old.auto_start_configured;
        fresh.start_menu_configured = old.start_menu_configured;
        fresh.start_menu_shortcut_target = old.start_menu_shortcut_target.clone();
        fresh.whats_new_seen = old.whats_new_seen.clone();
        self.notes.settings = fresh;

        texts::use_language(self.notes.settings.display_language());
        if !self.notes.settings.fade_when_inactive {
            self.notes.set_faded(false);
        }
        self.notes.refresh_topmost();
        self.notes.apply_languages();
        self.ai = Arc::new(self.notes.settings.create_ai_corrector());
        if let Some(hotkeys) = &self.hotkeys {
            hotkeys.unregister_all();
        }
        self.register_hotkeys(error);
    }

    fn register_hotkeys(&self, extra_warning: Option<String>) {
        let Some(hotkeys) = &self.hotkeys else { return };
        let s = &self.notes.settings;
        type HotkeyAction<'a> = (&'a str, fn(&mut App));
        let wanted: [HotkeyAction<'_>; 9] = [
            (&s.new_note_hotkey, |a| {
                a.notes.create_note(Default::default());
            }),
            (&s.toggle_all_hotkey, App::toggle_all_notes),
            (&s.notes_list_hotkey, App::toggle_notes_list),
            (&s.api_keys_hotkey, App::show_api_keys),
            (&s.pick_notes_hotkey, NoteManager::pick_selection),
            (&s.saved_notes_hotkey, NoteManager::toggle_saved_selection),
            (&s.help_hotkey, App::toggle_help),
            (&s.quit_hotkey, App::quit_from_user),
            (&s.fade_hotkey, App::toggle_fade_when_inactive),
        ];
        let problems: Vec<String> = extra_warning
            .into_iter()
            .chain(wanted.into_iter().filter_map(|(gesture, action)| {
                if gesture.trim().is_empty() {
                    return None; // disabled
                }
                let Some(g) = HotkeyGesture::try_parse(gesture) else {
                    return Some(format!("{gesture}: {}", t("not a valid shortcut")));
                };
                (!hotkeys.register(g.modifiers, g.virtual_key, move || later(action))).then(|| format!("{gesture}: {}", t("already used by another app")))
            }))
            .collect();
        if !problems.is_empty() {
            let text = format!("{}\n{}", problems.join("\n"), t("Change them via the tray icon → Edit settings."));
            self.warn(t("Some shortcuts are unavailable"), &text);
        }
    }

    /// Ready to go without any setup. The first run turns on "Start with Windows" and puts Open Note
    /// in the Start menu (so it can be found by name); every run keeps both pointing at the current
    /// exe. A Store package gets both from its manifest instead.
    fn configure_start_with_windows(&mut self) {
        // A copy run on another data folder (--data, e.g. a portable or test copy) must not take over
        // the main copy's entries. With unreadable settings, what the user turned off is unknown.
        if AppIdentity::IS_LAB || packaging::is_packaged() || self.custom_data_directory || self.notes.settings.read_failed {
            return;
        }
        // Not fatal: the app still runs, it just won't start by itself.
        if self.notes.settings.auto_start_configured {
            let _ = startup::refresh(AppIdentity::NAME);
        } else if self.notes.settings.update(&self.data_directory, |x| x.auto_start_configured = true).is_none() {
            let _ = startup::set_enabled(AppIdentity::NAME, true); // only once it's remembered, so turning it off sticks
        }

        // Writing a shortcut wakes up the Windows shell (handles, threads, memory), so it is only
        // done on the first run and when the exe has moved, not at every start.
        let exe = std::env::current_exe().map(|e| e.to_string_lossy().into_owned()).unwrap_or_default();
        let s = &self.notes.settings;
        let moved = !s.start_menu_shortcut_target.eq_ignore_ascii_case(&exe);
        if (!s.start_menu_configured || (moved && shortcut::exists())) && shortcut::write() {
            self.notes.settings.update(&self.data_directory, |x| {
                x.start_menu_configured = true;
                x.start_menu_shortcut_target = exe.clone();
            });
        }
    }

    // ---------- Notes ----------

    pub fn show_all_notes(&mut self) {
        if !self.notes.bring_all_to_front() {
            self.show_notes_list();
        }
    }

    fn toggle_all_notes(&mut self) {
        // Nothing on the desktop (every note is closed or archived): say so, rather than open the
        // notes list, which belongs to its own shortcut.
        if !self.notes.toggle_all() {
            let s = &self.notes.settings;
            let text = format!("{}: {}\n{}: {}", s.new_note_hotkey, t("new note"), s.notes_list_hotkey, t("all notes and archive"));
            self.info(t("No notes on the desktop"), &text);
        }
    }

    /// Opens an .onote file as a new note; says so on the tray icon when it can't.
    pub fn open_note_file(&mut self, path: &Path) {
        self.open_note_bytes(path, read_note_file(path), None);
    }

    fn open_note_bytes(&mut self, path: &Path, file: Result<Option<Vec<u8>>, FileError>, active: Option<&dyn Fn() -> bool>) -> bool {
        let result = file.and_then(|bytes| {
            let bytes = bytes.ok_or_else(|| FileError {
                unauthorized: false, message: t("This isn't an Open Note file.").into(),
            })?;
            match active {
                Some(active) => self.notes.import_note_guarded(&bytes, active),
                None => self.notes.import_note(&bytes).map(Some),
            }
        });
        if let Err(e) = &result {
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            self.warn(&t_with("Couldn't open {0}", &[&name]), &e.message);
        }
        result.is_ok_and(|opened| opened.is_some())
    }

    /// Tray menu: pick an .onote file and open it as a note.
    pub fn choose_note_file(&mut self) {
        let (name, pattern) = (t("Open Note note").to_string(), format!("*{}", note_file::EXTENSION));
        outside(
            move || dialogs::open_files(None, &[(&format!("{name} ({pattern})"), &pattern)], true),
            |a: &mut App, files| {
                for file in files {
                    a.open_note_file(&file);
                }
            },
        );
    }

    // ---------- Messages, memory, the end ----------

    pub fn warn(&self, title: &str, text: &str) {
        if let Some(tray) = &self.tray {
            tray.icon.show_warning(title, text);
        }
    }

    pub fn info(&self, title: &str, text: &str) {
        if let Some(tray) = &self.tray {
            tray.icon.show_info(title, text);
        }
    }

    /// The notes couldn't be saved (told once per streak of failures).
    pub fn save_failed(&mut self, reason: &str) {
        #[cfg(test)]
        { self.save_warnings += 1; }
        self.warn(t("Open Note couldn't save"), &format!("{reason}\n{}", t("Your notes are kept in memory and saving will be retried.")));
    }

    /// Gives idle memory back to Windows once the app has been left alone for this many seconds.
    pub fn trim_soon(&self, seconds: f64) {
        time::timer((WinId::NONE, "trim"), seconds * 1000.0, |a: &mut App| {
            // In use again: trimming now would make the next keystrokes wait; the next switch away trims.
            if !a.active {
                opennote_ui::run::release_bitmaps();
                memory::trim();
            }
        });
    }

    /// The tray's Exit and the quit shortcut. When the notes can't be saved (full disk, folder not
    /// writable), ask before quitting would lose the latest changes.
    pub fn quit_from_user(&mut self) {
        if self.exports.finish(Self::quit_from_user) {
            return;
        }
        self.notes.finish_inputs();
        match self.notes.try_save() {
            Ok(()) => self.exit(),
            Err(reason) => {
                let text = t_with("Open Note couldn't save your latest changes ({0}). Quit anyway? Those changes will be lost.", &[&reason]);
                outside(
                    move || dialogs::ask_yes_no(None, AppIdentity::NAME, &text),
                    |a: &mut App, yes| {
                        if yes {
                            a.exit();
                        }
                    },
                );
            }
        }
    }

    fn save_before_exit(&mut self) -> bool {
        self.notes.finish_inputs();
        self.notes.try_save().is_ok()
    }

    fn exit_from_signal(&mut self) {
        if self.exports.finish(Self::exit_from_signal) {
            return;
        }
        if self.save_before_exit() {
            self.exit();
        }
    }

    pub fn exit(&mut self) {
        if self.exports.finish(Self::exit) {
            return;
        }
        self.speech.stop();
        self.notes.shutdown();
        self._agents = None;
        self.hotkeys = None;
        self.tray = None;
        quit();
    }
}

fn read_note_file(path: &Path) -> Result<Option<Vec<u8>>, FileError> {
    use std::io::Read;
    let read = || {
        let file = std::fs::File::open(path)?;
        if file.metadata()?.len() > note_file::MAX_BYTES {
            return Ok(None);
        }
        let mut bytes = Vec::new();
        file.take(note_file::MAX_BYTES + 1).read_to_end(&mut bytes)?;
        Ok((bytes.len() as u64 <= note_file::MAX_BYTES).then_some(bytes))
    };
    read().map_err(|e| FileError::new(&e, path))
}

fn save_for_session_end(wait: Duration) -> bool {
    // The shutdown window has its own thread, so a busy UI can finish its handler before saving.
    let (answer, answered) = mpsc::channel();
    post(move |a: &mut App| { let _ = answer.send(a.save_before_exit()); });
    answered.recv_timeout(wait).unwrap_or(false)
}

impl Application for App {
    fn event(&mut self, win: WinId, e: &Event) -> bool {
        if let Event::AppActive(on) = *e {
            self.active = on;
            if on {
                time::cancel((WinId::NONE, "trim"));
                self.notes.set_faded(false);
            } else {
                // When you go back to other apps, give idle memory back to Windows.
                self.trim_soon(10.0);
                if self.notes.settings.fade_when_inactive {
                    self.notes.set_faded(true);
                }
            }
            return true;
        }
        let Some(mut view) = self.views.remove(&win) else { return NoteManager::event(self, win, e) };
        let handled = view.event(self, e);
        if matches!(e, Event::Destroyed) {
            for cached in [&mut self.help, &mut self.notes_list, &mut self.api_keys] {
                if *cached == win {
                    *cached = WinId::NONE;
                }
            }
            self.trim_soon(2.0);
        } else {
            self.views.insert(win, view);
        }
        handled
    }

    fn paint(&mut self, win: WinId, c: &Canvas) {
        match self.views.get_mut(&win) {
            Some(view) => view.paint(c),
            None => self.notes.paint(win, c),
        }
    }

    /// Never lose notes to a bug: save what we have and keep running (error.log has the details).
    fn panicked(&mut self) {
        let _ = self.notes.try_save();
    }
}

// ---------- AI agents on this PC (Services/AgentServer.cs) ----------

/// On the pipe's thread: read input before asking the UI to apply the command.
fn answer_agent(command: Command, deadline: Instant, connected: impl Fn() -> bool + Send + 'static) -> Reply {
    let timed_out = || Reply { code: 1, output: "Open Note didn't answer in time.".into() };
    let wait = || deadline.saturating_duration_since(Instant::now());
    let mut note_file = None;
    let mut text_input = None;
    match &command {
        Command::OpenFile(path) if connected() && !wait().is_zero() => {
            note_file = Some(read_note_file(Path::new(path)));
        }
        Command::Run { args, cwd } if args.iter().any(|arg| arg == "--file") => {
            if let Some(file) = AgentCommands::input_file(args) {
                let (send, answer) = mpsc::channel();
                let args = args.clone();
                post(move |a: &mut App| {
                    let refused = (!a.notes.settings.allow_agents).then(|| {
                        let (code, output) = AgentCommands::run(&args, "", a);
                        Reply { code, output }
                    });
                    let _ = send.send(refused);
                });
                match answer.recv_timeout(wait()) {
                    Ok(Some(reply)) => return reply,
                    Ok(None) if connected() && !wait().is_zero() => text_input = Some(AgentCommands::read_input(&file, cwd)),
                    _ => return timed_out(),
                }
            }
        }
        _ => {}
    }
    let (answer, answered) = mpsc::channel();
    post(move |a: &mut App| {
        let active = || Instant::now() < deadline && connected();
        if !active() {
            return;
        }
        let reply = match command {
            Command::OpenFile(file) => {
                let opened = note_file.is_some_and(|bytes| a.open_note_bytes(Path::new(&file), bytes, Some(&active)));
                Reply { code: i32::from(!opened), output: String::new() }
            }
            Command::Run { args, cwd } => {
                let (code, output) = AgentCommands::run_with_input(&args, &cwd, a, &active, text_input);
                Reply { code, output }
            }
        };
        let _ = answer.send(reply);
    });
    answered.recv_timeout(wait()).unwrap_or_else(|_| timed_out())
}

impl AgentNotes for App {
    fn notes(&self) -> &[Note] {
        self.notes.notes()
    }

    fn settings(&self) -> &AppSettings {
        &self.notes.settings
    }

    fn picture_path(&self, relative_path: &str) -> Option<String> {
        self.notes.images.full_path(relative_path).map(|p| p.to_string_lossy().into_owned())
    }

    fn save_picture(&mut self, file: &str) -> Result<String, PictureError> {
        crate::views::picture_view::save_file(&self.notes.images, Path::new(file))
    }

    fn create(&mut self, heading: &str, text: &str, color: &str) -> Note {
        let new = crate::note_manager::NewNote { text: text.into(), heading: heading.into(), color: Some(color.into()), activate: false, ..Default::default() };
        let id = self.notes.create_note(new);
        self.notes.note(id).expect("just made").clone()
    }

    fn append(&mut self, note: Guid, text: &str) {
        self.notes.append_text(note, text);
    }

    fn save_style(&mut self, style: &str) -> Option<String> {
        self.notes.settings.update(&self.data_directory, |x| x.note_style = style.into())
    }
}

// ---------- error.log ----------

/// Never lose notes to a bug: what went wrong goes to error.log (the toolkit keeps the app running).
pub(crate) fn log_panics(data: &Path) {
    let data = data.to_path_buf();
    std::panic::set_hook(Box::new(move |info| log_error(&data, &format!("{info}\n{}", std::backtrace::Backtrace::force_capture()))));
}

/// Appends to error.log, starting it over once it passes 1 MB.
pub fn log_error(data: &Path, what: &str) {
    use std::io::Write;
    let file = data.join("error.log");
    if std::fs::metadata(&file).is_ok_and(|m| m.len() > 1_000_000) {
        let _ = std::fs::remove_file(&file);
    }
    if let Ok(mut log) = std::fs::OpenOptions::new().create(true).append(true).open(&file) {
        let _ = write!(log, "[{}] {what}\n\n", opennote_core::DateTime::utc_now().to_iso());
    }
}

#[cfg(test)]
#[path = "../../tools/handles_cases.rs"]
mod handles_cases;

#[cfg(test)]
mod tests {
    use super::*;
    use opennote_ui::run;
    use std::fs;

    fn test_app() -> PathBuf {
        #[link(name = "kernel32")]
        unsafe extern "system" { fn SetErrorMode(mode: u32) -> u32; }
        unsafe { SetErrorMode(0x8003); }
        let folder = std::env::temp_dir().join(format!("opennote-app-test-{}", Guid::new().to_n()));
        run::install(App::scripted(folder.clone()));
        folder
    }

    #[test]
    fn whats_new_tabs_are_saved_once_in_language_order() {
        use opennote_core::StoreData;
        let tabs = [
            ("en", "English"), ("vi", "Tiếng Việt"), ("zh", "中文"), ("es", "Español"),
            ("ja", "日本語"), ("ko", "한국어"), ("fr", "Français"),
        ];
        let folder = test_app();
        for (language, title) in tabs {
            let dir = folder.join(language);
            let mut store = NoteStore::new(&dir);
            store.save(&StoreData::default()).unwrap();
            let (mut settings, _) = AppSettings::load(&dir);
            assert!(settings.update(&dir, |s| s.ui_language = language.into()).is_none());
            run::install(App::scripted(dir.clone()));
            let previous_language = texts::current();
            run::with(|app: &mut App| app.notes.create_whats_new_note());
            assert_eq!(texts::current(), previous_language);

            let data = store.load().unwrap();
            assert_eq!(data.notes.len(), tabs.len());
            assert_eq!(data.groups.len(), 1);
            let group = &data.groups[0];
            let headings: Vec<_> = group.notes.iter().map(|id| data.note(*id).unwrap().heading.as_str()).collect();
            assert_eq!(headings, tabs.map(|(_, title)| title));
            let active = data.note(group.active).unwrap();
            assert_eq!(active.heading, title);
            assert!(active.width > 0 && active.height > 0);
            assert!(data.notes.iter().all(|n| !n.is_important && n.color == active.color
                && (n.width, n.height, n.font_size) == (active.width, active.height, active.font_size)));
            assert_eq!(AppSettings::load(&dir).0.whats_new_seen, NoteManager::WHATS_NEW_ID);

            run::with(|app: &mut App| {
                for &id in &group.notes {
                    assert_eq!(app.notes.window(id).is_some_and(|w| w.win.visible()), id == group.active);
                }
                app.notes.create_whats_new_note();
                assert_eq!(app.notes.notes().len(), tabs.len());
                app.notes.delete_forever(group.active);
                app.notes.shutdown();
            });
            run::install(App::scripted(dir.clone()));
            run::with(|app: &mut App| {
                app.notes.create_whats_new_note();
                assert_eq!(app.notes.notes().len(), tabs.len() - 1);
                assert_eq!(app.notes.tabs(group.notes.iter().copied().find(|id| *id != group.active).unwrap()).len(), tabs.len() - 1);
            });
        }
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn exit_signal_keeps_changes_in_memory_when_saving_fails() {
        let folder = test_app();
        let store = NoteStore::new(&folder);
        let note = Note { text: "persisted".into(), ..Default::default() };
        let id = note.id;
        store.save(&opennote_core::StoreData { notes: vec![note], ..Default::default() }).unwrap();
        run::install(App::scripted(folder.clone()));
        let temp = folder.join("notes.json.tmp");
        fs::create_dir(&temp).unwrap();
        run::with(|app: &mut App| {
            app.notes.append_text(id, "unsaved");
            app.exit_from_signal();
            assert!(app.notes.note(id).unwrap().text.ends_with("unsaved"));
            let mut message = windows::Win32::UI::WindowsAndMessaging::MSG::default();
            use windows::Win32::UI::WindowsAndMessaging::{PeekMessageW, PM_REMOVE, WM_QUIT};
            assert!(!unsafe { PeekMessageW(&mut message, None, WM_QUIT, WM_QUIT, PM_REMOVE) }.as_bool());
            fs::remove_dir(&temp).unwrap();
            assert!(app.notes.try_save().is_ok());
        });
        assert!(NoteStore::new(&folder).load().unwrap().note(id).unwrap().text.ends_with("unsaved"));
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn session_vote_waits_until_a_busy_ui_saves_its_latest_edit() {
        let folder = test_app();
        let (result, vote) = mpsc::channel();
        let id = run::with(|app: &mut App| {
            let id = app.notes.create_note(crate::note_manager::NewNote { activate: false, ..Default::default() });
            app.notes.append_text(id, "last edit");
            std::thread::spawn(move || { let _ = result.send(save_for_session_end(Duration::from_secs(3))); });
            assert!(vote.recv_timeout(Duration::from_millis(50)).is_err());
            id
        });
        let until = Instant::now() + Duration::from_secs(3);
        loop {
            run::pump();
            match vote.try_recv() {
                Ok(saved) => { assert!(saved); break }
                Err(mpsc::TryRecvError::Empty) => assert!(Instant::now() < until),
                Err(error) => panic!("{error}"),
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(NoteStore::new(&folder).load().unwrap().note(id).unwrap().text, "last edit");
        run::with(|app: &mut App| app.notes.shutdown());
        run::pump();
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn exit_cannot_succeed_until_a_finished_recording_is_published() {
        use std::os::windows::fs::OpenOptionsExt;
        let folder = test_app();
        let store = NoteStore::new(&folder);
        let images = opennote_core::ImageStore::new(&folder);
        let path = images.new_path("wav").unwrap();
        let file = images.full_path(&path).unwrap();
        let pending = file.with_extension("wav.recording");
        let wav = [opennote_core::wave_file::header(4).as_slice(), &[1, 2, 3, 4]].concat();
        fs::write(&pending, &wav).unwrap();
        let held = fs::OpenOptions::new().write(true).share_mode(0).open(&pending).unwrap();
        run::with(|app: &mut App| {
            let text = opennote_core::image_store::line(&path);
            app.notes.create_note(crate::note_manager::NewNote { text, activate: false, ..Default::default() });
            app.notes.recording_added(path);
            assert!(!app.save_before_exit());
            assert!(!store.file_path().exists());
            drop(held);
            assert!(app.save_before_exit());
            assert!(store.file_path().exists());
            assert_eq!(fs::read(file).unwrap(), wav);
            app.notes.shutdown();
        });
        run::pump();
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn an_agent_request_expires_while_the_ui_is_busy() {
        let folder = test_app();
        let note = Note { text: "keep".into(), ..Default::default() };
        let id = note.id;
        NoteStore::new(&folder).save(&opennote_core::StoreData { notes: vec![note], ..Default::default() }).unwrap();
        run::install(App::scripted(folder.clone()));
        let reply = answer_agent(
            Command::Run { args: vec!["add".into(), id.to_string(), "--text".into(), "expired".into()], cwd: String::new() },
            Instant::now() + Duration::from_millis(20),
            || true,
        );
        assert_eq!(reply.code, 1);
        run::pump();
        run::with(|app: &mut App| assert_eq!(app.notes.note(id).unwrap().text, "keep"));
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn destroyed_views_clear_the_cached_shortcut_ids() {
        struct Dummy;
        impl View for Dummy {
            fn event(&mut self, _: &mut App, _: &Event) -> bool { true }
            fn paint(&mut self, _: &Canvas) {}
        }

        let folder = test_app();
        run::with(|app: &mut App| {
            let (help, list, keys) = (WinId(101), WinId(102), WinId(103));
            (app.help, app.notes_list, app.api_keys) = (help, list, keys);
            for win in [help, list, keys] {
                app.add_view(win, Box::new(Dummy));
                assert!(app.event(win, &Event::Destroyed));
            }
            assert_eq!([app.help, app.notes_list, app.api_keys], [WinId::NONE; 3]);
        });
        fs::remove_dir_all(folder).unwrap();
    }
}
