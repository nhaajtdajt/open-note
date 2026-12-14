//! System-wide shortcuts via RegisterHotKey on a hidden message-only window (Services/HotkeyService.cs).

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use windows::core::Result;
use windows::Win32::Foundation::LRESULT;
use windows::Win32::UI::Input::KeyboardAndMouse::{RegisterHotKey, UnregisterHotKey, HOT_KEY_MODIFIERS, MOD_NOREPEAT};
use windows::Win32::UI::WindowsAndMessaging::{HWND_MESSAGE, WM_HOTKEY};

use crate::win32::HiddenWindow;

type Actions = Rc<RefCell<HashMap<i32, Rc<dyn Fn()>>>>;

/// The actions run on the thread that made this (the UI thread), from its message loop.
pub struct Hotkeys {
    window: HiddenWindow,
    actions: Actions,
    next_id: Cell<i32>,
}

impl Hotkeys {
    pub fn new() -> Result<Hotkeys> {
        let actions = Actions::default();
        let known = actions.clone();
        let window = HiddenWindow::new("OpenNoteHotkeys", Some(HWND_MESSAGE), move |_, msg, id, _| {
            // Not borrowed while it runs: the action may register or unregister shortcuts.
            let action = (msg == WM_HOTKEY).then(|| known.borrow().get(&(id.0 as i32)).cloned()).flatten()?;
            action();
            Some(LRESULT(0))
        })?;
        Ok(Hotkeys { window, actions, next_id: Cell::new(1) })
    }

    /// Registers a shortcut (Core's HotkeyGesture: MOD_* modifiers and a virtual key). False when
    /// another app already uses it.
    pub fn register(&self, modifiers: u32, virtual_key: u32, action: impl Fn() + 'static) -> bool {
        let id = self.next_id.replace(self.next_id.get() + 1);
        let modifiers = HOT_KEY_MODIFIERS(modifiers) | MOD_NOREPEAT;
        if unsafe { RegisterHotKey(Some(self.window.hwnd), id, modifiers, virtual_key) }.is_err() {
            return false;
        }
        self.actions.borrow_mut().insert(id, Rc::new(action));
        true
    }

    pub fn unregister_all(&self) {
        for (id, _) in self.actions.borrow_mut().drain() {
            unsafe {
                let _ = UnregisterHotKey(Some(self.window.hwnd), id);
            }
        }
    }
}

impl Drop for Hotkeys {
    fn drop(&mut self) {
        self.unregister_all();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;
    use windows::Win32::Foundation::{LPARAM, WPARAM};
    use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

    #[test]
    fn a_taken_shortcut_fails_and_a_press_runs_the_action() {
        const ALL: u32 = 1 | 2 | 4 | 8; // Ctrl+Alt+Shift+Win+F24: nothing uses it
        const F24: u32 = 0x87;
        let (a, b) = (Hotkeys::new().unwrap(), Hotkeys::new().unwrap());
        let a = Rc::new(a);
        let pressed = Rc::new(Cell::new(0));
        let (count, again) = (pressed.clone(), Rc::downgrade(&a));
        assert!(a.register(ALL, F24, move || {
            count.set(count.get() + 1);
            again.upgrade().unwrap().unregister_all(); // from inside its own action
        }));
        assert!(!b.register(ALL, F24, || ()));
        // What Windows sends for a press, without pressing anything.
        for _ in 0..2 {
            unsafe { PostMessageW(Some(a.window.hwnd), WM_HOTKEY, WPARAM(1), LPARAM(0)).unwrap() };
        }
        crate::win32::pump_until(|| false, Duration::from_millis(50));
        assert_eq!(pressed.get(), 1);
        assert!(b.register(ALL, F24, || ()), "free again");
    }
}
