//! The keyboard shortcut that connects your headphones from anywhere: asking for it and naming it.
//!
//! A shortcut is kept as one number: the held keys (Ctrl, Alt, Shift, Win) in the upper half
//! and the key pressed with them in the lower half. Zero means no shortcut.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, S_FALSE, S_OK, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Controls::{
    TASKDIALOG_BUTTON, TASKDIALOGCONFIG, TASKDIALOGCONFIG_0, TDCBF_OK_BUTTON, TDE_MAIN_INSTRUCTION,
    TDF_ALLOW_DIALOG_CANCELLATION, TDM_SET_ELEMENT_TEXT, TDN_BUTTON_CLICKED, TaskDialogIndirect,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetActiveWindow, GetKeyNameTextW, GetKeyState, MAPVK_VK_TO_VSC_EX, MOD_ALT, MOD_CONTROL, MOD_SHIFT, MOD_WIN,
    MapVirtualKeyW, VK_CONTROL, VK_LWIN, VK_MENU, VK_RWIN, VK_SHIFT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, HC_ACTION, IDOK, SendMessageW, SetWindowsHookExW, UnhookWindowsHookEx, WH_KEYBOARD,
};
use windows::core::{HRESULT, HSTRING, PCWSTR, w};

/// The keys that are held rather than pressed, with their names.
const HELD: [(u32, i32, &str); 4] = [
    (MOD_CONTROL.0, VK_CONTROL.0 as i32, "Ctrl + "),
    (MOD_ALT.0, VK_MENU.0 as i32, "Alt + "),
    (MOD_SHIFT.0, VK_SHIFT.0 as i32, "Shift + "),
    (MOD_WIN.0, VK_LWIN.0 as i32, "Win + "),
];

const RESET: i32 = 100;

/// The shortcut the window is showing: the one that OK would accept.
static PRESSED: AtomicU32 = AtomicU32::new(0);
/// A whole shortcut has been pressed and some of its keys are still down.
static STILL_HOLDING: AtomicBool = AtomicBool::new(false);

/// Shows the `current` shortcut and lets the user press a new one. Returns the shortcut they
/// accepted, zero for none, or None if they closed the window without accepting.
pub fn ask(current: u32) -> Option<u32> {
    let buttons = [TASKDIALOG_BUTTON { nButtonID: RESET, pszButtonText: w!("Reset") }];
    let showing = HSTRING::from(name(current));

    let window = TASKDIALOGCONFIG {
        cbSize: size_of::<TASKDIALOGCONFIG>() as u32,
        hInstance: unsafe { GetModuleHandleW(None).unwrap_or_default().into() },
        Anonymous1: TASKDIALOGCONFIG_0 { pszMainIcon: PCWSTR(1 as _) }, // the app's own icon
        pszWindowTitle: w!("Keyboard shortcut"),
        pszMainInstruction: PCWSTR(showing.as_ptr()),
        pszContent: w!("Press the keys you want."),
        cButtons: 1,
        pButtons: buttons.as_ptr(),
        nDefaultButton: IDOK.0,
        dwCommonButtons: TDCBF_OK_BUTTON,
        dwFlags: TDF_ALLOW_DIALOG_CANCELLATION, // Esc and the close button work without a Cancel button
        pfCallback: Some(on_event),
        ..Default::default()
    };

    PRESSED.store(current, Relaxed);
    let mut button = 0;
    unsafe {
        // Listen to this app's own keystrokes, and only while the window is open.
        let listening = SetWindowsHookExW(WH_KEYBOARD, Some(on_key), None, GetCurrentThreadId()).ok()?;
        let shown = TaskDialogIndirect(&window, Some(&mut button), None, None);
        _ = UnhookWindowsHookEx(listening);
        shown.ok()?;
    }
    (button == IDOK.0).then(|| PRESSED.load(Relaxed))
}

/// Reset clears the shortcut but leaves the window open.
unsafe extern "system" fn on_event(window: HWND, event: u32, button: WPARAM, _: LPARAM, _: isize) -> HRESULT {
    if event == TDN_BUTTON_CLICKED.0 as u32 && button.0 == RESET as usize {
        PRESSED.store(0, Relaxed);
        show(window, 0);
        return S_FALSE;
    }
    S_OK
}

/// Hears each key go down or up while the window is open, and shows the shortcut taking shape.
extern "system" fn on_key(code: i32, key: WPARAM, details: LPARAM) -> LRESULT {
    unsafe {
        if code != HC_ACTION as i32 {
            return CallNextHookEx(None, code, key, details);
        }
        let going_down = details.0 & (1 << 31) == 0;
        let is_held_key = [VK_CONTROL, VK_MENU, VK_SHIFT, VK_LWIN, VK_RWIN].iter().any(|held| held.0 as usize == key.0);
        let held = HELD.iter().filter(|(_, key, _)| GetKeyState(*key) < 0).fold(0, |all, (bit, ..)| all | bit);

        // Shift alone doesn't make a shortcut: Shift + A is just a capital A. Keys pressed
        // that way are left alone, so Enter, Esc and Tab still work the window.
        let makes_shortcut = held & !MOD_SHIFT.0 != 0;
        if !is_held_key && !makes_shortcut {
            return CallNextHookEx(None, code, key, details);
        }

        if going_down && !is_held_key {
            PRESSED.store(held << 16 | key.0 as u32 & 0xFFFF, Relaxed);
            STILL_HOLDING.store(true, Relaxed);
        } else if held == 0 {
            STILL_HOLDING.store(false, Relaxed);
        }

        // Show the held keys as they gather, like "Ctrl + Alt + ". Once a shortcut is complete,
        // or the keys are let go without completing one, show the shortcut that stands.
        let gathering = held != 0 && !STILL_HOLDING.load(Relaxed);
        show(GetActiveWindow(), if gathering { held << 16 } else { PRESSED.load(Relaxed) });
        LRESULT(1)
    }
}

/// Writes a shortcut in the window's large text.
fn show(window: HWND, shortcut: u32) {
    let text = HSTRING::from(name(shortcut));
    let (element, text) = (WPARAM(TDE_MAIN_INSTRUCTION.0 as usize), LPARAM(text.as_ptr() as isize));
    unsafe { SendMessageW(window, TDM_SET_ELEMENT_TEXT.0 as u32, Some(element), Some(text)) };
}

/// The held keys and the pressed key that make up a shortcut.
pub fn parts(shortcut: u32) -> (u32, u32) {
    (shortcut >> 16, shortcut & 0xFFFF)
}

/// A shortcut as people write it, like "Ctrl + Alt + H".
pub fn name(shortcut: u32) -> String {
    if shortcut == 0 {
        return "None".into();
    }
    let (held, key) = parts(shortcut);
    let mut name: String = HELD.iter().filter(|(bit, ..)| held & bit != 0).map(|(.., name)| *name).collect();

    // Windows names keys by their position on the keyboard, so find where this key sits.
    let mut key_name = [0u16; 32];
    let length = unsafe {
        let position = MapVirtualKeyW(key, MAPVK_VK_TO_VSC_EX);
        let is_extended = position & 0xE000 != 0; // arrows, Home, End and the like
        GetKeyNameTextW(((position & 0xFF) << 16 | (is_extended as u32) << 24) as i32, &mut key_name)
    };
    name.push_str(&String::from_utf16_lossy(&key_name[..length as usize]));
    name
}
