//! Key messages.

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetActiveWindow, GetKeyState, GetKeyboardLayout, GetKeyboardState, ToUnicodeEx, VIRTUAL_KEY,
    VK_CAPITAL, VK_CONTROL, VK_F4, VK_LCONTROL, VK_LMENU, VK_MENU, VK_NUMLOCK, VK_RCONTROL,
    VK_RMENU, VK_SCROLL, VK_SHIFT, VK_SPACE,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetMenuState, GetSystemMenu, MF_BYCOMMAND, MF_DISABLED, MF_GRAYED, SC_CLOSE, SendMessageW,
    WM_KEYUP, WM_SYSCOMMAND, WM_SYSKEYDOWN, WM_SYSKEYUP,
};

use super::state::State;
use crate::events::{ControlKeys, KeyLparam};
use crate::{KeyInput, KeyMods, WindowEvent};

/// `ToUnicodeEx` flag: do not change the keyboard state (dead keys); Windows 10 1607+.
const TO_UNICODE_KEEP_STATE: u32 = 1 << 2;

pub(super) fn key_down(vk: u16) -> bool {
    // SAFETY: plain query of this thread's key state.
    let state = unsafe { GetKeyState(i32::from(vk)) };
    state < 0
}

/// This thread's key state (as `GetKeyState` sees it), all zero if it cannot be read.
fn keyboard_state() -> [u8; 256] {
    let mut keys = [0u8; 256];
    // SAFETY: a valid 256-byte output array.
    if unsafe { GetKeyboardState(&mut keys) }.is_err() {
        keys = [0; 256];
    }
    keys
}

pub(super) fn pressed(keys: &[u8; 256], vk: VIRTUAL_KEY) -> bool {
    keys[usize::from(vk.0)] & 0x80 != 0
}

fn toggled(keys: &[u8; 256], vk: VIRTUAL_KEY) -> bool {
    keys[usize::from(vk.0)] & 0x01 != 0
}

/// Translates a key message. `sys` is `WM_SYSKEYDOWN`/`WM_SYSKEYUP` and `up` a release.
fn key_input(vk: u16, lparam: isize, sys: bool, up: bool) -> KeyInput {
    let lp = KeyLparam::parse(lparam);
    let mut keys = keyboard_state();
    let alt_released = up && [VK_MENU.0, VK_LMENU.0, VK_RMENU.0].contains(&vk);
    if sys && lp.alt_context && !pressed(&keys, VK_MENU) && !alt_released {
        // The message says Alt is down (context code) although the key state disagrees (a
        // synthetic message): report it as the left Alt, like the console would. The release
        // of Alt itself is exempt: Alt is no longer down then.
        keys[usize::from(VK_MENU.0)] |= 0x80;
        keys[usize::from(VK_LMENU.0)] |= 0x80;
    }
    let mods = KeyMods::resolve(
        pressed(&keys, VK_SHIFT),
        pressed(&keys, VK_CONTROL),
        pressed(&keys, VK_MENU),
        pressed(&keys, VK_RMENU) && pressed(&keys, VK_LCONTROL),
    );
    let control = ControlKeys {
        right_alt: pressed(&keys, VK_RMENU),
        left_alt: pressed(&keys, VK_LMENU),
        right_ctrl: pressed(&keys, VK_RCONTROL),
        left_ctrl: pressed(&keys, VK_LCONTROL),
        shift: pressed(&keys, VK_SHIFT),
        num_lock: toggled(&keys, VK_NUMLOCK),
        scroll_lock: toggled(&keys, VK_SCROLL),
        caps_lock: toggled(&keys, VK_CAPITAL),
        extended: lp.extended,
    };
    KeyInput {
        vk,
        scan: lp.scan,
        mods,
        repeat: lp.repeat && !up,
        base_char: base_char(vk, lp.scan, mods.shift),
        extended: lp.extended,
        control: control.mask(),
        unicode: to_unicode(vk, lp.scan, &keys),
    }
}

/// The character `vk` produces with only Shift applied, without changing dead-key state.
fn base_char(vk: u16, scan: u16, shift: bool) -> Option<char> {
    let mut keys = [0u8; 256];
    if shift {
        keys[usize::from(VK_SHIFT.0)] = 0x80;
    }
    to_unicode(vk, scan, &keys).filter(|c| !c.is_control())
}

/// The single character `vk` produces with the key state `keys`, without changing dead-key
/// state; `None` for no character, a dead key or more than one character.
fn to_unicode(vk: u16, scan: u16, keys: &[u8; 256]) -> Option<char> {
    let mut buf = [0u16; 8];
    // SAFETY: plain query of the current thread's layout.
    let layout = unsafe { GetKeyboardLayout(0) };
    // SAFETY: valid key-state array and output buffer; TO_UNICODE_KEEP_STATE leaves the
    // kernel's dead-key state untouched.
    let n = unsafe {
        ToUnicodeEx(
            u32::from(vk),
            u32::from(scan),
            keys,
            &mut buf,
            TO_UNICODE_KEEP_STATE,
            Some(layout),
        )
    };
    let len = usize::try_from(n).ok().filter(|n| (1..=2).contains(n))?;
    let mut chars = char::decode_utf16(buf[..len].iter().copied());
    let c = chars.next()?.ok()?;
    chars.next().is_none().then_some(c)
}

/// Alt+F4: auto-repeat is ignored. For the active window `DefWindowProcW` produces the close
/// (`SC_CLOSE` -> `WM_CLOSE`, honouring a disabled Close item). It ignores Alt+F4 for an
/// inactive window, which only synthetic messages can reach, so there we send `SC_CLOSE`
/// ourselves after the same Close-item check.
fn alt_f4(hwnd: HWND, lparam: isize) -> Option<LRESULT> {
    if KeyLparam::parse(lparam).repeat {
        return Some(LRESULT(0));
    }
    // SAFETY: plain query of this thread's active window.
    if unsafe { GetActiveWindow() } == hwnd {
        return None;
    }
    if close_item_enabled(hwnd) {
        // SAFETY: a window owned by this thread; no pointers.
        unsafe {
            SendMessageW(
                hwnd,
                WM_SYSCOMMAND,
                Some(WPARAM(SC_CLOSE as usize)),
                Some(LPARAM(0)),
            )
        };
    }
    Some(LRESULT(0))
}

fn close_item_enabled(hwnd: HWND) -> bool {
    // SAFETY: a window owned by this thread; `false` returns its (possibly new) system menu.
    let menu = unsafe { GetSystemMenu(hwnd, false) };
    if menu.is_invalid() {
        return true;
    }
    // SAFETY: a valid menu handle; SC_CLOSE is looked up by command.
    let state = unsafe { GetMenuState(menu, SC_CLOSE, MF_BYCOMMAND) };
    state == u32::MAX || state & (MF_GRAYED.0 | MF_DISABLED.0) == 0
}

/// Alt+F4 (close) and Alt+Space (system menu) stay with `DefWindowProcW`.
fn is_system_shortcut(vk: u16, lparam: isize) -> bool {
    (vk == VK_F4.0 || vk == VK_SPACE.0) && KeyLparam::parse(lparam).alt_context
}

/// A key press or release; `None` means "pass to `DefWindowProcW`".
pub(super) fn key_message(
    state: &State,
    hwnd: HWND,
    msg: u32,
    vk: u16,
    lparam: isize,
) -> Option<LRESULT> {
    let sys = msg == WM_SYSKEYDOWN || msg == WM_SYSKEYUP;
    let up = msg == WM_KEYUP || msg == WM_SYSKEYUP;
    if sys && is_system_shortcut(vk, lparam) {
        if vk == VK_F4.0 && !up {
            return alt_f4(hwnd, lparam);
        }
        return None;
    }
    let key = key_input(vk, lparam, sys, up);
    // A WM_SYSKEYUP is not passed on either, so a lone Alt or F10 does not enter menu mode.
    state.push(if up {
        WindowEvent::KeyUp(key)
    } else {
        WindowEvent::Key(key)
    });
    Some(LRESULT(0))
}
