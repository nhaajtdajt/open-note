//! TrayService.cs: the app's only permanent presence, a notification-area icon and its menu.

use crate::app::App;
use crate::note_manager::NoteManager;
use opennote_core::ui::t;
use opennote_core::{AppIdentity, AppSettings};
use opennote_platform::tray_icon::TrayIcon;
use opennote_platform::{packaging, startup, system};
use opennote_ui::menu::{At, Item, Menu};
use opennote_ui::{later, WinId};
use std::path::{Path, PathBuf};
use windows::Win32::UI::WindowsAndMessaging::SetForegroundWindow;

pub struct Tray {
    pub icon: TrayIcon,
}

impl Tray {
    pub fn new() -> windows::core::Result<Tray> {
        let icon = TrayIcon::new(AppIdentity::NAME, || later(App::show_all_notes), || later(show_menu))?;
        Ok(Tray { icon })
    }
}

/// Built on demand and dropped when closed, so it costs nothing while unused.
fn show_menu(a: &mut App) {
    let s = &a.notes.settings;
    let item = |text: &str, keys: &str, action: fn(&mut App)| Item::new(t(text), action).keys(keys);
    let mut menu = Menu::new()
        .item(item("New note", &s.new_note_hotkey, |a| {
            a.notes.create_note(Default::default());
        }))
        .item(item("Show all notes", &s.toggle_all_hotkey, App::show_all_notes))
        .item(item("Hide all notes", "", |a| a.notes.hide_all()))
        .item(item("Choose notes to keep…", &s.pick_notes_hotkey, NoteManager::pick_selection))
        .item(item("Show saved selection", &s.saved_notes_hotkey, NoteManager::toggle_saved_selection))
        .item(item("All notes and archive…", &s.notes_list_hotkey, App::show_notes_list))
        .item(item("Open a note file…", "", App::choose_note_file))
        .separator()
        .item(item("Keep notes on top", "", |a| {
            toggle(a, |x| &mut x.keep_notes_on_top);
            a.notes.refresh_topmost();
        }).checked(s.keep_notes_on_top))
        .item(item("Note effects (shake, throw, archive bin)", "", |a| toggle(a, |x| &mut x.note_effects)).checked(s.note_effects))
        .item(item("Fade notes while I use other apps", &s.fade_hotkey, App::toggle_fade_when_inactive).checked(s.fade_when_inactive))
        .item(item("AI languages and keys…", &s.api_keys_hotkey, App::show_api_keys));
    if packaging::is_packaged() {
        // A Store package starts with Windows through its manifest; Windows' own page turns it on or off.
        menu.push(item("Start with Windows…", "", |_| {
            let _ = system::open("ms-settings:startupapps");
        }));
    } else {
        let on = startup::is_enabled(AppIdentity::NAME);
        menu.push(item("Start with Windows", "", |_| {
            let _ = startup::set_enabled(AppIdentity::NAME, !startup::is_enabled(AppIdentity::NAME));
        }).checked(on));
    }
    let menu = menu
        .item(item("Edit settings…", "", |a| system::open_or_notepad(&AppSettings::path_in(&a.data_directory))))
        .item(item("Reload settings", "", App::reload_settings))
        .item(item("Open data folder", "", |a| system::open_in_explorer(&real_folder(&a.data_directory))))
        .separator()
        .item(item("How to use…", &s.help_hotkey, App::toggle_help))
        .item(item("Exit", &s.quit_hotkey, App::quit_from_user));

    // Classic tray-menu rule: the menu must belong to the foreground window, otherwise it won't
    // close when you click elsewhere.
    if let Some(tray) = &a.tray {
        let _ = unsafe { SetForegroundWindow(tray.icon.hwnd()) };
    }
    menu.open(WinId::NONE, At::Mouse);
}

fn toggle(a: &mut App, setting: fn(&mut AppSettings) -> &mut bool) {
    let on = !*setting(&mut a.notes.settings);
    a.change_settings(move |x| *setting(x) = on);
}

/// The data folder as Explorer sees it (a Store package's app data is redirected).
fn real_folder(data: &Path) -> PathBuf {
    if packaging::is_packaged() && data == packaging::local_app_data().join(AppIdentity::FOLDER) {
        packaging::real_local_app_data_path(AppIdentity::FOLDER)
    } else {
        data.to_path_buf()
    }
}
