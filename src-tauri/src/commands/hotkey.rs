#[cfg(test)]
use crate::commands::audio::{
    RECORDING_ALREADY_ACTIVE_ERROR, RECORDING_NOT_READY_ERROR, RECORDING_START_CANCELLED_ERROR,
};
use crate::state::{AppState, RecordingTrigger};
use crate::utils::AppError;
#[cfg(target_os = "windows")]
use std::sync::atomic::AtomicU32;
#[cfg(target_os = "windows")]
use std::sync::Mutex;
use std::sync::{
    atomic::{AtomicBool, AtomicU64, Ordering},
    Arc, OnceLock,
};
#[cfg(target_os = "windows")]
use std::thread::JoinHandle;
use tauri::{Emitter, Manager};
#[cfg(target_os = "windows")]
use windows_sys::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
#[cfg(target_os = "windows")]
use windows_sys::Win32::System::{LibraryLoader::GetModuleHandleW, Threading::GetCurrentThreadId};
#[cfg(target_os = "windows")]
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    RegisterHotKey, UnregisterHotKey, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, MOD_WIN,
    VK_BACK, VK_CAPITAL, VK_DELETE, VK_DOWN, VK_END, VK_ESCAPE, VK_F1, VK_HOME, VK_INSERT,
    VK_LCONTROL, VK_LEFT, VK_LMENU, VK_LSHIFT, VK_LWIN, VK_NEXT, VK_PRIOR, VK_RCONTROL, VK_RETURN,
    VK_RIGHT, VK_RMENU, VK_RSHIFT, VK_RWIN, VK_SPACE, VK_TAB, VK_UP,
};
#[cfg(target_os = "windows")]
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, DispatchMessageW, GetMessageW, PeekMessageW, PostThreadMessageW,
    SetWindowsHookExW, TranslateMessage, UnhookWindowsHookEx, HC_ACTION, KBDLLHOOKSTRUCT, MSG,
    PM_NOREMOVE, WH_KEYBOARD_LL, WM_HOTKEY, WM_KEYDOWN, WM_KEYUP, WM_NULL, WM_QUIT, WM_SYSKEYDOWN,
    WM_SYSKEYUP,
};

mod dispatch;
mod start_owner;
#[cfg(test)]
use dispatch::is_ignorable_start_audio_error;
use dispatch::{dispatch_hotkey_press, dispatch_hotkey_release, handle_hotkey_stop};
pub(crate) use start_owner::HotkeyStartOwner;

const HOTKEY_REPRESS_DEBOUNCE_MS: u64 = 180;

#[cfg(target_os = "windows")]
const PROBE_HOTKEY_ID: i32 = 0x4C57;

#[cfg(target_os = "windows")]
static IGNORED_INJECTED_COUNT: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum HotkeyBackend {
    RegisterHotKey,

    LowLevelHook,
}

fn classify_backend(spec: &HotkeySpec) -> HotkeyBackend {
    if is_toggle_mode() && !spec.force_low_level_hook() {
        HotkeyBackend::RegisterHotKey
    } else {
        HotkeyBackend::LowLevelHook
    }
}

#[cfg(target_os = "windows")]
fn lock_unpoisoned<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|p| p.into_inner())
}

#[cfg(target_os = "windows")]
enum DispatchEvent {
    Press(Arc<UnifiedHookState>, String),
    Release(Arc<UnifiedHookState>, String),
}

#[cfg(target_os = "windows")]
fn dispatch_channel() -> &'static std::sync::mpsc::Sender<DispatchEvent> {
    static TX: OnceLock<std::sync::mpsc::Sender<DispatchEvent>> = OnceLock::new();
    TX.get_or_init(|| {
        let (tx, rx) = std::sync::mpsc::channel::<DispatchEvent>();
        std::thread::Builder::new()
            .name("hotkey-dispatch".into())
            .spawn(move || {
                for event in rx {
                    let (state, msg, is_press) = match event {
                        DispatchEvent::Press(s, m) => (s, m, true),
                        DispatchEvent::Release(s, m) => (s, m, false),
                    };
                    let f = if is_press {
                        dispatch_hotkey_press
                    } else {
                        dispatch_hotkey_release
                    };
                    f(
                        &state.app_handle,
                        &state.gate,
                        state.trigger,
                        &msg,
                        state.spec.label(),
                    );
                }
            })
            .expect("failed to start hotkey dispatch worker");
        tx
    })
}

#[cfg(target_os = "windows")]
fn send_dispatch(event: DispatchEvent) {
    let _ = dispatch_channel().send(event);
}

#[cfg(target_os = "windows")]
fn probe_system_hotkey_conflict(spec: &HotkeySpec) -> Option<String> {
    let HotkeySpec::Standard {
        modifiers,
        main_vk,
        force_low_level_hook: false,
        ..
    } = spec
    else {
        return None;
    };

    let ok = unsafe {
        RegisterHotKey(
            std::ptr::null_mut(),
            PROBE_HOTKEY_ID,
            modifiers.to_win_mods(0),
            *main_vk as u32,
        )
    };
    if ok != 0 {
        unsafe { UnregisterHotKey(std::ptr::null_mut(), PROBE_HOTKEY_ID) };
        None
    } else {
        Some(format!(
            "快捷键 {} 可能已被其他程序占用，部分情况下可能同时触发两个程序的功能",
            spec.label()
        ))
    }
}

#[derive(Clone, Debug)]
enum HotkeySpec {
    ModifierOnly {
        label: String,
        required_modifiers: Vec<ModifierKey>,
    },
    Standard {
        label: String,
        modifiers: ShortcutModifiers,
        main_vk: u16,
        force_low_level_hook: bool,
        consume_main_key: bool,
    },
}

impl HotkeySpec {
    fn label(&self) -> &str {
        match self {
            Self::ModifierOnly { label, .. } | Self::Standard { label, .. } => label,
        }
    }

    fn force_low_level_hook(&self) -> bool {
        matches!(
            self,
            Self::ModifierOnly { .. }
                | Self::Standard {
                    force_low_level_hook: true,
                    ..
                }
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ModifierKey {
    Ctrl,
    LeftCtrl,
    RightCtrl,
    Alt,
    LeftAlt,
    RightAlt,
    Shift,
    Super,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ModifierFamily {
    Ctrl,
    Alt,
    Shift,
    Super,
}

const MODIFIER_ORDER: [ModifierKey; 8] = [
    ModifierKey::Ctrl,
    ModifierKey::LeftCtrl,
    ModifierKey::RightCtrl,
    ModifierKey::Alt,
    ModifierKey::LeftAlt,
    ModifierKey::RightAlt,
    ModifierKey::Shift,
    ModifierKey::Super,
];

impl ModifierKey {
    fn label(self) -> &'static str {
        match self {
            Self::Ctrl => "Ctrl",
            Self::LeftCtrl => "Left Ctrl",
            Self::RightCtrl => "Right Ctrl",
            Self::Alt => "Alt",
            Self::LeftAlt => "Left Alt",
            Self::RightAlt => "Right Alt",
            Self::Shift => "Shift",
            Self::Super => "Win",
        }
    }

    fn family(self) -> ModifierFamily {
        match self {
            Self::Ctrl | Self::LeftCtrl | Self::RightCtrl => ModifierFamily::Ctrl,
            Self::Alt | Self::LeftAlt | Self::RightAlt => ModifierFamily::Alt,
            Self::Shift => ModifierFamily::Shift,
            Self::Super => ModifierFamily::Super,
        }
    }

    fn is_generic(self) -> bool {
        matches!(self, Self::Ctrl | Self::Alt | Self::Shift | Self::Super)
    }

    #[cfg(target_os = "windows")]
    fn vks(self) -> &'static [u16] {
        match self {
            Self::Ctrl => &[VK_LCONTROL, VK_RCONTROL],
            Self::LeftCtrl => &[VK_LCONTROL],
            Self::RightCtrl => &[VK_RCONTROL],
            Self::Alt => &[VK_LMENU, VK_RMENU],
            Self::LeftAlt => &[VK_LMENU],
            Self::RightAlt => &[VK_RMENU],
            Self::Shift => &[VK_LSHIFT, VK_RSHIFT],
            Self::Super => &[VK_LWIN, VK_RWIN],
        }
    }

    #[cfg(target_os = "windows")]
    fn matches_vk(self, physical_vk: u32) -> bool {
        self.vks().contains(&(physical_vk as u16))
    }

    #[cfg(target_os = "windows")]
    fn is_physically_down(self) -> bool {
        self.vks().iter().any(|&vk| is_key_physically_down(vk))
    }

    fn is_alt(self) -> bool {
        self.family() == ModifierFamily::Alt
    }

    fn is_super(self) -> bool {
        self == Self::Super
    }
}

#[derive(Clone, Default, Debug)]
struct ShortcutModifiers {
    keys: Vec<ModifierKey>,
}

impl ShortcutModifiers {
    fn insert(&mut self, key: ModifierKey) -> Result<(), AppError> {
        if self.keys.contains(&key) {
            return Ok(());
        }
        if self.keys.iter().any(|existing| {
            existing.family() == key.family() && (existing.is_generic() || key.is_generic())
        }) {
            return Err(AppError::Other(format!(
                "快捷键格式无效：{} 不能与同类左右修饰键同时使用",
                key.label()
            )));
        }
        self.keys.push(key);
        Ok(())
    }

    fn ordered_keys(&self) -> impl Iterator<Item = ModifierKey> + '_ {
        MODIFIER_ORDER
            .into_iter()
            .filter(|key| self.keys.contains(key))
    }

    fn is_empty(&self) -> bool {
        self.keys.is_empty()
    }

    fn has_family(&self, family: ModifierFamily) -> bool {
        self.keys.iter().any(|key| key.family() == family)
    }

    fn has_alt(&self) -> bool {
        self.has_family(ModifierFamily::Alt)
    }

    fn has_super(&self) -> bool {
        self.keys.contains(&ModifierKey::Super)
    }

    fn has_side_specific(&self) -> bool {
        self.keys.iter().any(|key| !key.is_generic())
    }

    #[cfg(target_os = "windows")]
    fn to_win_mods(&self, extra: u32) -> u32 {
        let mut m = extra;
        if self.has_family(ModifierFamily::Ctrl) {
            m |= MOD_CONTROL;
        }
        if self.has_alt() {
            m |= MOD_ALT;
        }
        if self.keys.contains(&ModifierKey::Shift) {
            m |= MOD_SHIFT;
        }
        if self.has_super() {
            m |= MOD_WIN;
        }
        m
    }
}

struct HotkeyEventGate {
    is_pressed: AtomicBool,
    last_release_ms: AtomicU64,
    toggle_active: AtomicBool,
    start_owner: Arc<HotkeyStartOwner>,
    transition: parking_lot::Mutex<()>,
    registered: AtomicBool,
}

impl Default for HotkeyEventGate {
    fn default() -> Self {
        Self {
            is_pressed: AtomicBool::new(false),
            last_release_ms: AtomicU64::new(0),
            toggle_active: AtomicBool::new(false),
            start_owner: Arc::new(HotkeyStartOwner::default()),
            transition: parking_lot::Mutex::new(()),
            registered: AtomicBool::new(true),
        }
    }
}

fn now_unix_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn reset_hotkey_event_gate(gate: &HotkeyEventGate) {
    gate.start_owner.release();
    gate.is_pressed.store(false, Ordering::Release);
    gate.last_release_ms.store(0, Ordering::Release);
    gate.toggle_active.store(false, Ordering::Release);
}

#[cfg(target_os = "windows")]
fn hotkey_gate_is_current(trigger: RecordingTrigger, gate: &Arc<HotkeyEventGate>) -> bool {
    let guard = unified_hook_state_snapshot().load_full();
    let kind = match trigger {
        RecordingTrigger::DictationOriginal => HotkeyKind::Dictation,
        RecordingTrigger::DictationTranslated => HotkeyKind::Translation,
        RecordingTrigger::Assistant => HotkeyKind::Assistant,
    };
    guard
        .slot(kind)
        .as_ref()
        .is_some_and(|s| Arc::ptr_eq(&s.gate, gate))
}

#[cfg(not(target_os = "windows"))]
fn hotkey_gate_is_current(_trigger: RecordingTrigger, _gate: &Arc<HotkeyEventGate>) -> bool {
    true
}

fn hotkey_configuration_lock() -> &'static parking_lot::Mutex<()> {
    static LOCK: parking_lot::Mutex<()> = parking_lot::Mutex::new(());
    &LOCK
}

fn toggle_mode_flag() -> &'static AtomicBool {
    static FLAG: OnceLock<AtomicBool> = OnceLock::new();
    FLAG.get_or_init(|| AtomicBool::new(false))
}

fn is_toggle_mode() -> bool {
    toggle_mode_flag().load(Ordering::Acquire)
}

fn emit_recording_error(app_handle: &tauri::AppHandle, message: &str) {
    let _ = app_handle.emit("recording-error", serde_json::json!({ "message": message }));
}

fn hotkey_warning_message(shortcut_label: &str) -> Option<String> {
    if shortcut_label.contains("Win") {
        Some("部分 Win 组合键可能被系统或其他软件保留。".to_string())
    } else if shortcut_label == "Alt" {
        Some("独立 Alt 热键会阻止菜单栏激活。".to_string())
    } else {
        None
    }
}

fn ensure_hotkey_not_conflicting(
    _app_handle: &tauri::AppHandle,
    kind: HotkeyKind,
    candidate_label: &str,
) -> Result<(), AppError> {
    #[cfg(target_os = "windows")]
    {
        let guard = lock_unpoisoned(unified_hook_state_slot());
        for (other_kind, state) in guard.entries() {
            if other_kind != kind && state.is_some_and(|s| s.spec.label() == candidate_label) {
                return Err(AppError::Other(format!(
                    "快捷键 {} 已被{}热键占用，请使用不同的组合键",
                    candidate_label,
                    other_kind.label()
                )));
            }
        }
    }

    #[cfg(not(target_os = "windows"))]
    let _ = (kind, candidate_label);

    Ok(())
}

fn update_hotkey_diagnostic<F>(app_handle: &tauri::AppHandle, update: F)
where
    F: FnOnce(&mut crate::state::HotkeyDiagnosticState),
{
    let (_, snapshot) = app_handle
        .state::<AppState>()
        .update_hotkey_diagnostic(update);
    let _ = app_handle.emit("hotkey-diagnostic", snapshot);
}

fn update_hotkey_diagnostic_for_trigger<F>(
    app_handle: &tauri::AppHandle,
    trigger: RecordingTrigger,
    update: F,
) where
    F: FnOnce(&mut crate::state::HotkeyDiagnosticState),
{
    if trigger == RecordingTrigger::DictationOriginal {
        update_hotkey_diagnostic(app_handle, update);
    }
}

fn record_registration_error(
    app_handle: &tauri::AppHandle,
    shortcut: String,
    err: &AppError,
    warning: Option<String>,
) {
    let now_ms = now_unix_ms();
    update_hotkey_diagnostic(app_handle, |diagnostic| {
        diagnostic.shortcut = shortcut;
        diagnostic.registered = false;
        diagnostic.backend = "none".to_string();
        diagnostic.is_pressed = false;
        diagnostic.last_error = Some(err.to_string());
        diagnostic.warning = warning;
        diagnostic.last_event = Some("error".to_string());
        diagnostic.last_event_at_ms = Some(now_ms);
    });
}

#[cfg(target_os = "windows")]
struct UnifiedHookState {
    app_handle: tauri::AppHandle,
    spec: HotkeySpec,
    trigger: RecordingTrigger,
    gate: Arc<HotkeyEventGate>,
    backend: HotkeyBackend,
    reg_hotkey_id: Option<i32>,
    key_down: Vec<AtomicBool>,
    activated: AtomicBool,
    tainted: AtomicBool,
    modifier_leaked: AtomicBool,
}

#[cfg(target_os = "windows")]
#[derive(Default, Clone)]
struct UnifiedHookBundle {
    dictation: Option<Arc<UnifiedHookState>>,
    translation: Option<Arc<UnifiedHookState>>,
    assistant: Option<Arc<UnifiedHookState>>,
}

#[cfg(target_os = "windows")]
impl UnifiedHookBundle {
    fn slot(&self, kind: HotkeyKind) -> &Option<Arc<UnifiedHookState>> {
        match kind {
            HotkeyKind::Dictation => &self.dictation,
            HotkeyKind::Translation => &self.translation,
            HotkeyKind::Assistant => &self.assistant,
        }
    }

    fn slot_mut(&mut self, kind: HotkeyKind) -> &mut Option<Arc<UnifiedHookState>> {
        match kind {
            HotkeyKind::Dictation => &mut self.dictation,
            HotkeyKind::Translation => &mut self.translation,
            HotkeyKind::Assistant => &mut self.assistant,
        }
    }

    fn entries(&self) -> [(HotkeyKind, Option<&Arc<UnifiedHookState>>); 3] {
        [
            (HotkeyKind::Dictation, self.dictation.as_ref()),
            (HotkeyKind::Translation, self.translation.as_ref()),
            (HotkeyKind::Assistant, self.assistant.as_ref()),
        ]
    }

    fn states(&self) -> impl Iterator<Item = &Arc<UnifiedHookState>> {
        [
            self.dictation.as_ref(),
            self.translation.as_ref(),
            self.assistant.as_ref(),
        ]
        .into_iter()
        .flatten()
    }

    fn is_empty(&self) -> bool {
        self.states().next().is_none()
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum HotkeyKind {
    Dictation,
    Translation,
    Assistant,
}

impl HotkeyKind {
    #[cfg(target_os = "windows")]
    const ALL: [Self; 3] = [Self::Dictation, Self::Translation, Self::Assistant];

    fn label(self) -> &'static str {
        match self {
            Self::Dictation => "说话",
            Self::Translation => "翻译",
            Self::Assistant => "助手",
        }
    }
}

#[cfg(target_os = "windows")]
fn unified_hook_state_slot() -> &'static Mutex<UnifiedHookBundle> {
    static SLOT: OnceLock<Mutex<UnifiedHookBundle>> = OnceLock::new();
    SLOT.get_or_init(|| Mutex::new(UnifiedHookBundle::default()))
}

#[cfg(target_os = "windows")]
fn unified_hook_state_snapshot() -> &'static arc_swap::ArcSwap<UnifiedHookBundle> {
    static SNAPSHOT: OnceLock<arc_swap::ArcSwap<UnifiedHookBundle>> = OnceLock::new();
    SNAPSHOT.get_or_init(|| arc_swap::ArcSwap::from_pointee(UnifiedHookBundle::default()))
}

#[cfg(target_os = "windows")]
fn set_unified_hook_state(
    kind: HotkeyKind,
    state: Option<Arc<UnifiedHookState>>,
) -> Option<Arc<UnifiedHookState>> {
    let mut guard = lock_unpoisoned(unified_hook_state_slot());
    let previous = std::mem::replace(guard.slot_mut(kind), state);
    unified_hook_state_snapshot().store(Arc::new(guard.clone()));
    previous
}

#[cfg(target_os = "windows")]
fn get_unified_hook_states() -> UnifiedHookBundle {
    lock_unpoisoned(unified_hook_state_slot()).clone()
}

#[cfg(target_os = "windows")]
const SYNTHETIC_KEY_MARKER: usize = 0x4C575F53;

#[cfg(target_os = "windows")]
fn send_synthetic_key_up(vk: u16) {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP,
    };

    let input = INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: vk,
                wScan: 0,
                dwFlags: KEYEVENTF_KEYUP,
                time: 0,
                dwExtraInfo: SYNTHETIC_KEY_MARKER,
            },
        },
    };
    unsafe { SendInput(1, &input, std::mem::size_of::<INPUT>() as i32) };
}

#[cfg(target_os = "windows")]
fn cleanup_leaked_modifiers(has_super: bool, has_alt: bool, log_cleanup: bool) {
    if has_super {
        if log_cleanup {
            log::debug!("补发合成 Win key-up 修复 OS 修饰键状态");
        }
        send_synthetic_key_up(VK_LWIN);
        send_synthetic_key_up(VK_RWIN);
    }
    if has_alt {
        if log_cleanup {
            log::debug!("补发合成 Alt key-up 修复 OS 修饰键状态");
        }
        send_synthetic_key_up(VK_LMENU);
        send_synthetic_key_up(VK_RMENU);
    }
}

#[cfg(target_os = "windows")]
fn is_modifier_vk(vk: u32) -> bool {
    [
        VK_LCONTROL,
        VK_RCONTROL,
        VK_LMENU,
        VK_RMENU,
        VK_LSHIFT,
        VK_RSHIFT,
        VK_LWIN,
        VK_RWIN,
    ]
    .contains(&(vk as u16))
}

#[cfg(target_os = "windows")]
fn is_win_vk(vk: u32) -> bool {
    matches!(vk as u16, x if x == VK_LWIN || x == VK_RWIN)
}

#[cfg(target_os = "windows")]
fn is_alt_vk(vk: u32) -> bool {
    matches!(vk as u16, x if x == VK_LMENU || x == VK_RMENU)
}

#[cfg(target_os = "windows")]
fn vk_to_required_index(spec: &HotkeySpec, vk: u32) -> Option<usize> {
    match spec {
        HotkeySpec::ModifierOnly {
            required_modifiers, ..
        } => required_modifiers.iter().position(|r| r.matches_vk(vk)),
        HotkeySpec::Standard { .. } => None,
    }
}

#[cfg(target_os = "windows")]
fn accepts_right_alt(required_modifiers: &[ModifierKey]) -> bool {
    required_modifiers
        .iter()
        .any(|r| r.matches_vk(VK_RMENU as u32))
}

#[cfg(target_os = "windows")]
fn is_key_physically_down(vk: u16) -> bool {
    unsafe { windows_sys::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState(vk as i32) < 0 }
}

#[cfg(target_os = "windows")]
fn all_modifiers_down(mods: &ShortcutModifiers) -> bool {
    mods.keys.iter().all(|key| key.is_physically_down())
}

#[cfg(target_os = "windows")]
unsafe extern "system" fn unified_low_level_keyboard_proc(
    n_code: i32,
    w_param: WPARAM,
    l_param: LPARAM,
) -> LRESULT {
    let pass_through = || unsafe { CallNextHookEx(std::ptr::null_mut(), n_code, w_param, l_param) };
    if n_code != HC_ACTION as i32 {
        return pass_through();
    }

    let bundle = unified_hook_state_snapshot().load_full();
    if bundle.is_empty() {
        return pass_through();
    }

    let keyboard = unsafe { &*(l_param as *const KBDLLHOOKSTRUCT) };
    if keyboard.dwExtraInfo == SYNTHETIC_KEY_MARKER {
        return pass_through();
    }
    if keyboard.flags & 0x10 != 0 {
        IGNORED_INJECTED_COUNT.fetch_add(1, Ordering::Relaxed);
        return pass_through();
    }

    let message = w_param as u32;
    let is_key_down = matches!(message, WM_KEYDOWN | WM_SYSKEYDOWN);
    if !is_key_down && !matches!(message, WM_KEYUP | WM_SYSKEYUP) {
        return pass_through();
    }

    let vk = keyboard.vkCode;
    let mut swallow = false;
    for state in bundle
        .states()
        .filter(|s| s.backend == HotkeyBackend::LowLevelHook)
    {
        swallow |= match &state.spec {
            HotkeySpec::ModifierOnly {
                label,
                required_modifiers,
            } => handle_modifier_only_event(state, vk, is_key_down, label, required_modifiers),
            HotkeySpec::Standard {
                label,
                modifiers,
                main_vk,
                consume_main_key,
                ..
            } => handle_standard_event(
                state,
                vk,
                is_key_down,
                label,
                modifiers,
                *main_vk,
                *consume_main_key,
            ),
        };
    }

    if swallow {
        1
    } else {
        pass_through()
    }
}

#[cfg(target_os = "windows")]
fn handle_modifier_only_event(
    state: &Arc<UnifiedHookState>,
    vk: u32,
    is_key_down: bool,
    label: &str,
    required_modifiers: &[ModifierKey],
) -> bool {
    let required_idx = vk_to_required_index(&state.spec, vk);
    let is_required = required_idx.is_some();
    let is_altgr_ctrl_companion = vk as u16 == VK_LCONTROL && accepts_right_alt(required_modifiers);
    let was_activated = state.activated.load(Ordering::Acquire);

    if is_key_down {
        if let Some(idx) = required_idx {
            state.key_down[idx].store(true, Ordering::Release);
            if state.key_down.iter().all(|b| b.load(Ordering::Acquire))
                && !was_activated
                && !state.tainted.load(Ordering::Acquire)
            {
                state.activated.store(true, Ordering::Release);
                send_dispatch(DispatchEvent::Press(
                    state.clone(),
                    format!("{} 按下，开始录音", label),
                ));
            }
        } else if !is_altgr_ctrl_companion {
            state.tainted.store(true, Ordering::Release);
            if was_activated {
                state.activated.store(false, Ordering::Release);
                send_dispatch(DispatchEvent::Release(
                    state.clone(),
                    format!("{} 被非热键按键打断，停止录音", label),
                ));
            }
        }
    } else {
        if let Some(idx) = required_idx {
            state.key_down[idx].store(false, Ordering::Release);
            if was_activated {
                state.activated.store(false, Ordering::Release);
                send_dispatch(DispatchEvent::Release(
                    state.clone(),
                    format!("{} 松开，停止录音", label),
                ));
            }
        }

        if !state.key_down.iter().any(|b| b.load(Ordering::Acquire)) {
            let need_cleanup = was_activated && state.modifier_leaked.swap(false, Ordering::AcqRel);
            state.tainted.store(false, Ordering::Release);
            state.activated.store(false, Ordering::Release);
            if need_cleanup {
                for required in required_modifiers {
                    cleanup_leaked_modifiers(required.is_super(), required.is_alt(), true);
                }
            }
        }
    }

    let swallow = should_swallow_modifier_only(state, vk);
    if is_key_down && is_required && !swallow && is_modifier_vk(vk) {
        state.modifier_leaked.store(true, Ordering::Release);
    }
    swallow
}

#[cfg(target_os = "windows")]
fn should_swallow_modifier_only(state: &UnifiedHookState, vk: u32) -> bool {
    if vk_to_required_index(&state.spec, vk).is_none() {
        return false;
    }
    let currently_activated = state.activated.load(Ordering::Acquire);
    let any_required_down = state.key_down.iter().any(|b| b.load(Ordering::Acquire));
    if is_win_vk(vk) || is_alt_vk(vk) {
        currently_activated || any_required_down
    } else {
        currently_activated
    }
}

#[cfg(target_os = "windows")]
fn handle_standard_event(
    state: &Arc<UnifiedHookState>,
    vk: u32,
    is_key_down: bool,
    label: &str,
    modifiers: &ShortcutModifiers,
    main_vk: u16,
    consume_main_key: bool,
) -> bool {
    let is_main_key = vk as u16 == main_vk;
    if is_key_down && is_main_key {
        if all_modifiers_down(modifiers) && !state.activated.load(Ordering::Acquire) {
            state.activated.store(true, Ordering::Release);
            send_dispatch(DispatchEvent::Press(
                state.clone(),
                format!("{} 按下，开始录音", label),
            ));
        }
    } else if !is_key_down
        && state.activated.load(Ordering::Acquire)
        && (is_main_key || !all_modifiers_down(modifiers))
    {
        state.activated.store(false, Ordering::Release);
        send_dispatch(DispatchEvent::Release(
            state.clone(),
            format!("{} 松开，停止录音", label),
        ));
        if state.modifier_leaked.swap(false, Ordering::AcqRel) {
            cleanup_leaked_modifiers(modifiers.has_super(), modifiers.has_alt(), false);
        }
    }

    let currently_activated = state.activated.load(Ordering::Acquire);
    if is_key_down
        && !currently_activated
        && ((is_win_vk(vk) && modifiers.has_super()) || (is_alt_vk(vk) && modifiers.has_alt()))
    {
        state.modifier_leaked.store(true, Ordering::Release);
    }
    is_main_key && (consume_main_key || currently_activated)
}

#[cfg(target_os = "windows")]
enum RegHotkeyCmd {
    Register {
        id: i32,
        mods: u32,
        vk: u32,
        state: Arc<UnifiedHookState>,
        result_tx: std::sync::mpsc::SyncSender<Result<(), String>>,
    },
    Unregister {
        id: i32,
    },
}

#[cfg(target_os = "windows")]
fn reg_hotkey_cmd_channel() -> &'static (
    std::sync::mpsc::Sender<RegHotkeyCmd>,
    Mutex<std::sync::mpsc::Receiver<RegHotkeyCmd>>,
) {
    static CH: OnceLock<(
        std::sync::mpsc::Sender<RegHotkeyCmd>,
        Mutex<std::sync::mpsc::Receiver<RegHotkeyCmd>>,
    )> = OnceLock::new();
    CH.get_or_init(|| {
        let (tx, rx) = std::sync::mpsc::channel();
        (tx, Mutex::new(rx))
    })
}

#[cfg(target_os = "windows")]
struct Win32MsgThread {
    thread_id: u32,
    handle: JoinHandle<()>,
}

#[cfg(target_os = "windows")]
fn reg_backend_slot() -> &'static Mutex<Option<Win32MsgThread>> {
    static SLOT: OnceLock<Mutex<Option<Win32MsgThread>>> = OnceLock::new();
    SLOT.get_or_init(|| Mutex::new(None))
}

#[cfg(target_os = "windows")]
fn monitor_slot() -> &'static Mutex<Option<Win32MsgThread>> {
    static SLOT: OnceLock<Mutex<Option<Win32MsgThread>>> = OnceLock::new();
    SLOT.get_or_init(|| Mutex::new(None))
}

#[cfg(target_os = "windows")]
fn stop_msg_thread(slot: &Mutex<Option<Win32MsgThread>>) {
    if let Some(worker) = lock_unpoisoned(slot).take() {
        let _ = unsafe { PostThreadMessageW(worker.thread_id, WM_QUIT, 0, 0) };
        let _ = worker.handle.join();
    }
}

#[cfg(target_os = "windows")]
fn spawn_msg_thread<F>(
    slot: &Mutex<Option<Win32MsgThread>>,
    name: &str,
    spawn_err: &str,
    wait_err: &str,
    run_loop: F,
) -> Result<(), AppError>
where
    F: FnOnce(std::sync::mpsc::Sender<Result<u32, String>>) + Send + 'static,
{
    if lock_unpoisoned(slot).is_some() {
        return Ok(());
    }
    let (ready_tx, ready_rx) = std::sync::mpsc::channel();
    let handle = std::thread::Builder::new()
        .name(name.into())
        .spawn(move || run_loop(ready_tx))
        .map_err(|e| AppError::Other(format!("{spawn_err}: {e}")))?;

    let thread_id = ready_rx
        .recv_timeout(std::time::Duration::from_secs(2))
        .map_err(|e| AppError::Other(format!("{wait_err}: {e}")))?
        .map_err(AppError::Other)?;

    *lock_unpoisoned(slot) = Some(Win32MsgThread { thread_id, handle });
    Ok(())
}

#[cfg(target_os = "windows")]
fn allocate_reg_hotkey_id(next: &AtomicU32) -> Option<i32> {
    next.try_update(Ordering::AcqRel, Ordering::Acquire, |id| {
        (id <= 0xBFFF).then(|| id + 1)
    })
    .ok()
    .map(|id| id as i32)
}

#[cfg(target_os = "windows")]
fn next_reg_hotkey_id() -> Option<i32> {
    static NEXT: AtomicU32 = AtomicU32::new(1);
    allocate_reg_hotkey_id(&NEXT)
}

#[cfg(target_os = "windows")]
fn wake_reg_backend() {
    if let Some(tid) = lock_unpoisoned(reg_backend_slot())
        .as_ref()
        .map(|b| b.thread_id)
    {
        unsafe { PostThreadMessageW(tid, WM_NULL, 0, 0) };
    }
}

#[cfg(target_os = "windows")]
fn ensure_reg_hotkey_backend() -> Result<(), AppError> {
    spawn_msg_thread(
        reg_backend_slot(),
        "register-hotkey-backend",
        "启动 RegisterHotKey 线程失败",
        "等待 RegisterHotKey 就绪超时",
        |ready_tx| {
            let thread_id = unsafe { GetCurrentThreadId() };
            let mut msg: MSG = unsafe { std::mem::zeroed() };
            unsafe { PeekMessageW(&mut msg, std::ptr::null_mut(), 0, 0, PM_NOREMOVE) };
            if ready_tx.send(Ok(thread_id)).is_err() {
                return;
            }
            let mut registered = std::collections::HashMap::<i32, Arc<UnifiedHookState>>::new();
            while unsafe { GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) } > 0 {
                match msg.message {
                    WM_HOTKEY => {
                        if let Some(state) = registered.get(&(msg.wParam as i32)) {
                            send_dispatch(DispatchEvent::Press(
                                state.clone(),
                                format!("{} 按下（RegisterHotKey）", state.spec.label()),
                            ));
                        }
                    }
                    WM_NULL => {
                        let rx = lock_unpoisoned(&reg_hotkey_cmd_channel().1);
                        while let Ok(cmd) = rx.try_recv() {
                            match cmd {
                                RegHotkeyCmd::Register {
                                    id,
                                    mods,
                                    vk,
                                    state,
                                    result_tx,
                                } => {
                                    let res = if !state.gate.registered.load(Ordering::Acquire) {
                                        Err("热键注册已失效".into())
                                    } else if unsafe {
                                        RegisterHotKey(std::ptr::null_mut(), id, mods, vk)
                                    } != 0
                                    {
                                        registered.insert(id, state);
                                        Ok(())
                                    } else {
                                        Err(format!(
                                            "RegisterHotKey 失败: {}",
                                            std::io::Error::last_os_error()
                                        ))
                                    };
                                    let _ = result_tx.send(res);
                                }
                                RegHotkeyCmd::Unregister { id } => {
                                    if registered.remove(&id).is_some() {
                                        unsafe { UnregisterHotKey(std::ptr::null_mut(), id) };
                                    }
                                }
                            }
                        }
                    }
                    _ => unsafe {
                        TranslateMessage(&msg);
                        DispatchMessageW(&msg);
                    },
                }
            }
            for &id in registered.keys() {
                unsafe { UnregisterHotKey(std::ptr::null_mut(), id) };
            }
        },
    )
}

#[cfg(target_os = "windows")]
fn register_via_reg_hotkey(
    mods: &ShortcutModifiers,
    main_vk: u16,
    state: Arc<UnifiedHookState>,
) -> Result<(), AppError> {
    ensure_reg_hotkey_backend()?;
    let id = state
        .reg_hotkey_id
        .ok_or_else(|| AppError::Other("RegisterHotKey ID 已用尽，使用低层键盘钩子".into()))?;
    let (result_tx, result_rx) = std::sync::mpsc::sync_channel(1);
    reg_hotkey_cmd_channel()
        .0
        .send(RegHotkeyCmd::Register {
            id,
            mods: mods.to_win_mods(MOD_NOREPEAT),
            vk: main_vk as u32,
            state,
            result_tx,
        })
        .map_err(|_| AppError::Other("RegisterHotKey 命令通道已关闭".into()))?;
    wake_reg_backend();
    result_rx
        .recv_timeout(std::time::Duration::from_secs(2))
        .map_err(|_| AppError::Other("RegisterHotKey 注册超时".into()))?
        .map_err(AppError::Other)
}

#[cfg(target_os = "windows")]
fn unregister_via_reg_hotkey(kind: HotkeyKind) {
    if let Some(id) = get_unified_hook_states()
        .slot(kind)
        .as_ref()
        .and_then(|s| s.reg_hotkey_id)
    {
        unregister_reg_hotkey_id(id);
    }
}

#[cfg(target_os = "windows")]
fn unregister_reg_hotkey_id(id: i32) {
    let _ = reg_hotkey_cmd_channel()
        .0
        .send(RegHotkeyCmd::Unregister { id });
    wake_reg_backend();
}

#[cfg(target_os = "windows")]
fn stop_unified_hotkey_monitor() {
    stop_msg_thread(monitor_slot());
}

#[cfg(not(target_os = "windows"))]
fn stop_unified_hotkey_monitor() {}

#[cfg(target_os = "windows")]
fn ensure_unified_hotkey_monitor(_app_handle: tauri::AppHandle) -> Result<(), AppError> {
    spawn_msg_thread(
        monitor_slot(),
        "unified-hotkey-monitor",
        "启动热键监听线程失败",
        "等待热键监听就绪超时",
        |ready_tx| {
            let thread_id = unsafe { GetCurrentThreadId() };
            let module = unsafe { GetModuleHandleW(std::ptr::null()) };
            let hook = unsafe {
                SetWindowsHookExW(
                    WH_KEYBOARD_LL,
                    Some(unified_low_level_keyboard_proc),
                    module,
                    0,
                )
            };
            if hook.is_null() {
                let _ = ready_tx.send(Err(format!(
                    "安装键盘钩子失败: {}",
                    std::io::Error::last_os_error()
                )));
                return;
            }
            let mut msg: MSG = unsafe { std::mem::zeroed() };
            unsafe { PeekMessageW(&mut msg, std::ptr::null_mut(), 0, 0, PM_NOREMOVE) };
            if ready_tx.send(Ok(thread_id)).is_ok() {
                while unsafe { GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) } > 0 {
                    unsafe {
                        TranslateMessage(&msg);
                        DispatchMessageW(&msg);
                    }
                }
            }
            unsafe { UnhookWindowsHookEx(hook) };
        },
    )
}

#[cfg(target_os = "windows")]
fn force_release_hotkey(state: &UnifiedHookState) {
    let _transition = state.gate.transition.lock();
    state.gate.registered.store(false, Ordering::Release);
    if let Some(id) = state.reg_hotkey_id {
        unregister_reg_hotkey_id(id);
    }
    if let Some(session_id) = state.gate.start_owner.release() {
        handle_hotkey_stop(
            state.app_handle.clone(),
            state.spec.label().to_string(),
            state.trigger,
            session_id,
        );
    }
    reset_hotkey_event_gate(&state.gate);
}

#[cfg(not(target_os = "windows"))]
fn ensure_unified_hotkey_monitor(_app_handle: tauri::AppHandle) -> Result<(), AppError> {
    Err(AppError::Other(
        "当前系统暂不支持低层键盘钩子热键".to_string(),
    ))
}

#[cfg(target_os = "windows")]
fn build_hook_state(
    app_handle: tauri::AppHandle,
    spec: HotkeySpec,
    trigger: RecordingTrigger,
) -> Arc<UnifiedHookState> {
    let backend = classify_backend(&spec);
    build_hook_state_with_backend(app_handle, spec, trigger, backend)
}

#[cfg(target_os = "windows")]
fn build_hook_state_with_backend(
    app_handle: tauri::AppHandle,
    spec: HotkeySpec,
    trigger: RecordingTrigger,
    backend: HotkeyBackend,
) -> Arc<UnifiedHookState> {
    let key_down_count = match &spec {
        HotkeySpec::ModifierOnly {
            required_modifiers, ..
        } => required_modifiers.len(),
        HotkeySpec::Standard { .. } => 0,
    };
    Arc::new(UnifiedHookState {
        app_handle,
        backend,
        reg_hotkey_id: (backend == HotkeyBackend::RegisterHotKey)
            .then(next_reg_hotkey_id)
            .flatten(),
        spec,
        trigger,
        gate: Arc::new(HotkeyEventGate::default()),
        key_down: (0..key_down_count)
            .map(|_| AtomicBool::new(false))
            .collect(),
        activated: AtomicBool::new(false),
        tainted: AtomicBool::new(false),
        modifier_leaked: AtomicBool::new(false),
    })
}

#[cfg(target_os = "windows")]
fn sync_hotkey_monitor_lifecycle(app_handle: tauri::AppHandle) -> Result<(), AppError> {
    let has_llkh = lock_unpoisoned(unified_hook_state_slot())
        .states()
        .any(|s| s.backend == HotkeyBackend::LowLevelHook);
    if has_llkh {
        ensure_unified_hotkey_monitor(app_handle)
    } else {
        stop_unified_hotkey_monitor();
        Ok(())
    }
}

#[cfg(not(target_os = "windows"))]
fn sync_hotkey_monitor_lifecycle(app_handle: tauri::AppHandle) -> Result<(), AppError> {
    ensure_unified_hotkey_monitor(app_handle)
}

#[cfg(target_os = "windows")]
fn parse_main_key_to_vk(main_key: &str) -> Option<u16> {
    match main_key {
        "Escape" => Some(VK_ESCAPE),
        "Enter" => Some(VK_RETURN),
        "Tab" => Some(VK_TAB),
        "Space" => Some(VK_SPACE),
        "Backspace" => Some(VK_BACK),
        "Delete" => Some(VK_DELETE),
        "Insert" => Some(VK_INSERT),
        "Home" => Some(VK_HOME),
        "End" => Some(VK_END),
        "PageUp" => Some(VK_PRIOR),
        "PageDown" => Some(VK_NEXT),
        "ArrowUp" => Some(VK_UP),
        "ArrowDown" => Some(VK_DOWN),
        "ArrowLeft" => Some(VK_LEFT),
        "ArrowRight" => Some(VK_RIGHT),
        "CapsLock" => Some(VK_CAPITAL),
        _ if main_key.len() == 1 => {
            let b = main_key.as_bytes()[0];
            (b.is_ascii_uppercase() || b.is_ascii_digit()).then_some(b as u16)
        }
        _ => main_key
            .strip_prefix('F')
            .and_then(|s| s.parse::<u16>().ok())
            .filter(|i| (1..=24).contains(i))
            .map(|i| VK_F1 + i - 1),
    }
}

fn normalize_shortcut(raw: &str) -> Result<HotkeySpec, AppError> {
    let mut modifiers = ShortcutModifiers::default();
    let mut main_key: Option<String> = None;

    for token in raw.split('+').map(str::trim) {
        if token.is_empty() {
            return Err(AppError::Other(
                "快捷键格式无效：存在空白项，请重新设置".to_string(),
            ));
        }
        let modifier = match token.to_ascii_lowercase().as_str() {
            "ctrl" | "control" => Some(ModifierKey::Ctrl),
            "leftctrl" | "ctrlleft" | "leftcontrol" | "controlleft" => Some(ModifierKey::LeftCtrl),
            "rightctrl" | "ctrlright" | "rightcontrol" | "controlright" => {
                Some(ModifierKey::RightCtrl)
            }
            "alt" | "option" | "altgraph" => Some(ModifierKey::Alt),
            "leftalt" | "altleft" | "leftoption" => Some(ModifierKey::LeftAlt),
            "rightalt" | "altright" | "rightoption" => Some(ModifierKey::RightAlt),
            "shift" => Some(ModifierKey::Shift),
            "super" | "meta" | "win" | "windows" | "cmd" | "command" | "os" => {
                Some(ModifierKey::Super)
            }
            _ => None,
        };
        if let Some(modifier) = modifier {
            modifiers.insert(modifier)?;
        } else if main_key.is_some() {
            return Err(AppError::Other(
                "快捷键格式无效：只能包含一个主键（例如 Ctrl+Win+R）".to_string(),
            ));
        } else {
            main_key = Some(token.to_string());
        }
    }

    let mut label_parts: Vec<String> = modifiers
        .ordered_keys()
        .map(|m| m.label().to_string())
        .collect();

    if let Some(mk) = main_key {
        #[cfg(target_os = "windows")]
        let main_vk = parse_main_key_to_vk(&mk)
            .ok_or_else(|| AppError::Other(format!("无法识别的按键：{}", mk)))?;
        #[cfg(not(target_os = "windows"))]
        let main_vk = 0u16;

        let consume_main_key = mk.eq_ignore_ascii_case("CapsLock");
        let force_low_level_hook = modifiers.has_side_specific() || consume_main_key;
        label_parts.push(mk);
        Ok(HotkeySpec::Standard {
            label: label_parts.join("+"),
            modifiers,
            main_vk,
            force_low_level_hook,
            consume_main_key,
        })
    } else {
        if modifiers.is_empty() {
            return Err(AppError::Other(
                "快捷键格式无效：请至少指定一个按键".to_string(),
            ));
        }
        #[cfg(target_os = "windows")]
        let required_modifiers = modifiers.ordered_keys().collect();
        #[cfg(not(target_os = "windows"))]
        let required_modifiers = Vec::new();
        Ok(HotkeySpec::ModifierOnly {
            label: label_parts.join("+"),
            required_modifiers,
        })
    }
}

#[cfg(target_os = "windows")]
fn fallback_to_low_level_hook(kind: HotkeyKind, state: &UnifiedHookState) {
    force_release_hotkey(state);
    let fallback = build_hook_state_with_backend(
        state.app_handle.clone(),
        state.spec.clone(),
        state.trigger,
        HotkeyBackend::LowLevelHook,
    );
    set_unified_hook_state(kind, Some(fallback));
}

#[cfg(target_os = "windows")]
fn restore_hotkey_registrations(
    app_handle: &tauri::AppHandle,
    previous: &[(HotkeyKind, Option<Arc<UnifiedHookState>>)],
) -> Result<(), AppError> {
    let clear_all = || {
        for (kind, _) in previous {
            if let Some(current) = set_unified_hook_state(*kind, None) {
                force_release_hotkey(&current);
            }
        }
    };
    clear_all();
    for (kind, state) in previous {
        if let Some(state) = state {
            let fresh =
                build_hook_state(state.app_handle.clone(), state.spec.clone(), state.trigger);
            set_unified_hook_state(*kind, Some(fresh.clone()));
            try_register_hotkey_backend(*kind, &fresh);
        }
    }
    if let Err(error) = sync_hotkey_monitor_lifecycle(app_handle.clone()) {
        clear_all();
        return Err(error);
    }
    Ok(())
}

#[cfg(target_os = "windows")]
fn rollback_hotkey_error(
    app_handle: &tauri::AppHandle,
    previous: &[(HotkeyKind, Option<Arc<UnifiedHookState>>)],
    error: AppError,
) -> AppError {
    match restore_hotkey_registrations(app_handle, previous) {
        Ok(()) => error,
        Err(restore_error) => {
            AppError::Other(format!("{error}；恢复原快捷键失败: {restore_error}"))
        }
    }
}

#[cfg(target_os = "windows")]
fn register_on_chosen_backend(
    app_handle: &tauri::AppHandle,
    kind: HotkeyKind,
    chosen_backend: HotkeyBackend,
    hook_state: Arc<UnifiedHookState>,
    previous_state: Option<Arc<UnifiedHookState>>,
    label: &str,
) -> Result<&'static str, AppError> {
    if chosen_backend == HotkeyBackend::RegisterHotKey {
        if let HotkeySpec::Standard {
            modifiers, main_vk, ..
        } = &hook_state.spec
        {
            match register_via_reg_hotkey(&modifiers.clone(), *main_vk, hook_state.clone()) {
                Ok(()) => {
                    if let Err(error) = sync_hotkey_monitor_lifecycle(app_handle.clone()) {
                        return Err(rollback_hotkey_error(
                            app_handle,
                            &[(kind, previous_state)],
                            error,
                        ));
                    }
                    return Ok("registerHotKey");
                }
                Err(reg_err) => {
                    log::warn!(
                        "RegisterHotKey 注册 {} 失败，回退到低层键盘钩子: {}",
                        label,
                        reg_err
                    );
                    fallback_to_low_level_hook(kind, &hook_state);
                }
            }
        }
    }

    if let Err(err) = sync_hotkey_monitor_lifecycle(app_handle.clone()) {
        let err = rollback_hotkey_error(app_handle, &[(kind, previous_state)], err);
        record_registration_error(
            app_handle,
            label.to_string(),
            &err,
            hotkey_warning_message(label),
        );
        return Err(err);
    }
    Ok("lowLevelHook")
}

#[cfg(target_os = "windows")]
fn try_register_hotkey_backend(kind: HotkeyKind, state: &Arc<UnifiedHookState>) {
    if state.backend == HotkeyBackend::RegisterHotKey {
        if let HotkeySpec::Standard {
            modifiers, main_vk, ..
        } = &state.spec
        {
            if let Err(e) = register_via_reg_hotkey(&modifiers.clone(), *main_vk, state.clone()) {
                log::warn!(
                    "{} RegisterHotKey 失败，回退到 LLKH: {}",
                    state.spec.label(),
                    e
                );
                fallback_to_low_level_hook(kind, state);
            }
        }
    }
}

#[tauri::command]
pub async fn register_custom_hotkey(
    app_handle: tauri::AppHandle,
    shortcut: String,
) -> Result<String, AppError> {
    let _configuration = hotkey_configuration_lock().lock();
    let spec = match normalize_shortcut(&shortcut) {
        Ok(spec) => spec,
        Err(err) => {
            record_registration_error(&app_handle, shortcut.replace("Super", "Win"), &err, None);
            return Err(err);
        }
    };

    let label = spec.label().to_string();
    ensure_hotkey_not_conflicting(&app_handle, HotkeyKind::Dictation, &label)?;

    #[cfg(target_os = "windows")]
    let (system_conflict, backend_label) = {
        unregister_via_reg_hotkey(HotkeyKind::Dictation);
        let conflict = probe_system_hotkey_conflict(&spec);
        if let Some(ref msg) = conflict {
            log::warn!("系统快捷键冲突检测: {}", msg);
        }
        let hook_state = build_hook_state(
            app_handle.clone(),
            spec,
            RecordingTrigger::DictationOriginal,
        );
        let chosen_backend = hook_state.backend;
        let previous_state =
            set_unified_hook_state(HotkeyKind::Dictation, Some(hook_state.clone()));
        if let Some(previous) = previous_state.as_ref() {
            force_release_hotkey(previous);
        }
        let backend_label = register_on_chosen_backend(
            &app_handle,
            HotkeyKind::Dictation,
            chosen_backend,
            hook_state,
            previous_state,
            &label,
        )?;
        (conflict, backend_label)
    };

    #[cfg(not(target_os = "windows"))]
    let (system_conflict, backend_label) = {
        sync_hotkey_monitor_lifecycle(app_handle.clone())?;
        (None::<String>, "lowLevelHook")
    };

    let now_ms = now_unix_ms();
    update_hotkey_diagnostic(&app_handle, |diagnostic| {
        diagnostic.shortcut = label.clone();
        diagnostic.registered = true;
        diagnostic.backend = backend_label.to_string();
        diagnostic.is_pressed = false;
        diagnostic.last_error = None;
        diagnostic.warning = hotkey_warning_message(&label);
        diagnostic.system_conflict = system_conflict;
        diagnostic.last_event = Some("registered".to_string());
        diagnostic.last_event_at_ms = Some(now_ms);
        diagnostic.last_registered_at_ms = Some(now_ms);
    });

    log::info!("自定义快捷键 {} 已注册（{}）", label, backend_label);
    Ok(format!("快捷键 {} 已注册", label))
}

fn register_secondary_hotkey(
    app_handle: tauri::AppHandle,
    kind: HotkeyKind,
    trigger: RecordingTrigger,
    shortcut: Option<String>,
) -> Result<String, AppError> {
    let _configuration = hotkey_configuration_lock().lock();
    let kind_name = kind.label();
    #[cfg(not(target_os = "windows"))]
    {
        let _ = trigger;
        if shortcut.is_some() {
            ensure_unified_hotkey_monitor(app_handle)?;
        }
        return Ok(format!("{kind_name}热键已更新"));
    }

    #[cfg(target_os = "windows")]
    {
        let next_state = match shortcut {
            Some(shortcut) => {
                let spec = normalize_shortcut(&shortcut)?;
                ensure_hotkey_not_conflicting(&app_handle, kind, spec.label())?;
                Some(build_hook_state(app_handle.clone(), spec, trigger))
            }
            None => None,
        };
        let previous_state = set_unified_hook_state(kind, next_state.clone());
        if let Some(previous) = previous_state.as_ref() {
            force_release_hotkey(previous);
        }
        if let Some(ref state) = next_state {
            try_register_hotkey_backend(kind, state);
        }
        if let Err(err) = sync_hotkey_monitor_lifecycle(app_handle.clone()) {
            return Err(rollback_hotkey_error(
                &app_handle,
                &[(kind, previous_state)],
                err,
            ));
        }
        let label = next_state
            .as_ref()
            .map_or("未设置", |state| state.spec.label());
        log::info!("{}热键已更新: {}", kind_name, label);
        Ok(format!("{kind_name}热键已更新: {label}"))
    }
}

fn non_empty_trimmed(shortcut: String) -> Option<String> {
    let trimmed = shortcut.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_string())
}

#[tauri::command]
pub async fn register_translation_hotkey(
    app_handle: tauri::AppHandle,
    shortcut: String,
) -> Result<String, AppError> {
    register_translation_hotkey_inner(app_handle, non_empty_trimmed(shortcut))
}

pub(crate) fn register_translation_hotkey_inner(
    app_handle: tauri::AppHandle,
    shortcut: Option<String>,
) -> Result<String, AppError> {
    register_secondary_hotkey(
        app_handle,
        HotkeyKind::Translation,
        RecordingTrigger::DictationTranslated,
        shortcut,
    )
}

#[tauri::command]
pub async fn register_assistant_hotkey(
    app_handle: tauri::AppHandle,
    shortcut: String,
) -> Result<String, AppError> {
    register_assistant_hotkey_inner(app_handle, non_empty_trimmed(shortcut))
}

pub(crate) fn register_assistant_hotkey_inner(
    app_handle: tauri::AppHandle,
    shortcut: Option<String>,
) -> Result<String, AppError> {
    register_secondary_hotkey(
        app_handle,
        HotkeyKind::Assistant,
        RecordingTrigger::Assistant,
        shortcut,
    )
}

#[tauri::command]
pub async fn unregister_all_hotkeys(app_handle: tauri::AppHandle) -> Result<String, AppError> {
    let _configuration = hotkey_configuration_lock().lock();
    #[cfg(target_os = "windows")]
    {
        for kind in HotkeyKind::ALL {
            unregister_via_reg_hotkey(kind);
            if let Some(previous) = set_unified_hook_state(kind, None) {
                force_release_hotkey(&previous);
            }
        }
    }
    stop_unified_hotkey_monitor();
    #[cfg(target_os = "windows")]
    stop_msg_thread(reg_backend_slot());

    let now_ms = now_unix_ms();
    update_hotkey_diagnostic(&app_handle, |diagnostic| {
        diagnostic.registered = false;
        diagnostic.is_pressed = false;
        diagnostic.last_error = None;
        diagnostic.last_event = Some("unregistered".to_string());
        diagnostic.last_event_at_ms = Some(now_ms);
    });

    log::info!("所有全局快捷键已注销");
    Ok("所有全局快捷键已注销".to_string())
}

#[tauri::command]
pub async fn set_recording_mode(
    _app_handle: tauri::AppHandle,
    toggle: bool,
) -> Result<(), AppError> {
    let _configuration = hotkey_configuration_lock().lock();
    let previous_mode = toggle_mode_flag().swap(toggle, Ordering::AcqRel);
    if previous_mode == toggle {
        return Ok(());
    }

    if !toggle {
        let active_session = _app_handle
            .state::<AppState>()
            .recording
            .recording
            .lock()
            .as_ref()
            .map(|slot| (slot.session_id(), slot.trigger()));
        if let Some((session_id, trigger)) = active_session {
            handle_hotkey_stop(
                _app_handle.clone(),
                "切换到按住模式，停止当前录音".to_string(),
                trigger,
                session_id,
            );
        }
    }

    #[cfg(target_os = "windows")]
    {
        let bundle = get_unified_hook_states();
        for (kind, old_state) in bundle
            .entries()
            .into_iter()
            .filter_map(|(k, s)| s.map(|s| (k, s)))
        {
            log::info!(
                "模式切换：{} 从 {:?} 迁移到 {:?}",
                old_state.spec.label(),
                old_state.backend,
                classify_backend(&old_state.spec)
            );
            force_release_hotkey(old_state);
            let new_state = build_hook_state(
                old_state.app_handle.clone(),
                old_state.spec.clone(),
                old_state.trigger,
            );
            set_unified_hook_state(kind, Some(new_state.clone()));
            try_register_hotkey_backend(kind, &new_state);
        }
        if let Err(error) = sync_hotkey_monitor_lifecycle(_app_handle.clone()) {
            toggle_mode_flag().store(previous_mode, Ordering::Release);
            return Err(rollback_hotkey_error(
                &_app_handle,
                &[
                    (HotkeyKind::Dictation, bundle.dictation),
                    (HotkeyKind::Translation, bundle.translation),
                    (HotkeyKind::Assistant, bundle.assistant),
                ],
                error,
            ));
        }
    }

    log::info!("录音模式已设置为: {}", if toggle { "切换" } else { "按住" });
    Ok(())
}

#[tauri::command]
pub async fn get_hotkey_diagnostic(
    state: tauri::State<'_, AppState>,
) -> Result<crate::state::HotkeyDiagnosticState, AppError> {
    Ok(state.hotkey_diagnostic_snapshot())
}

#[cfg(test)]
mod tests {
    #[cfg(target_os = "windows")]
    use super::{accepts_right_alt, VK_CAPITAL, VK_LCONTROL, VK_LMENU, VK_RCONTROL, VK_RMENU};
    use super::{
        is_ignorable_start_audio_error, normalize_shortcut, reset_hotkey_event_gate,
        HotkeyEventGate, HotkeySpec, ModifierKey, RECORDING_ALREADY_ACTIVE_ERROR,
        RECORDING_NOT_READY_ERROR, RECORDING_START_CANCELLED_ERROR,
    };
    use std::sync::atomic::Ordering;

    #[cfg(target_os = "windows")]
    #[test]
    fn registration_ids_are_not_reused_for_the_same_hotkey() {
        let first = super::next_reg_hotkey_id().unwrap();
        let second = super::next_reg_hotkey_id().unwrap();
        assert_ne!(
            first, second,
            "queued WM_HOTKEY must keep its original registration identity"
        );
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn registration_id_exhaustion_does_not_wrap() {
        let next = super::AtomicU32::new(0xBFFF);
        assert_eq!(super::allocate_reg_hotkey_id(&next), Some(0xBFFF));
        assert_eq!(super::allocate_reg_hotkey_id(&next), None);
        assert_eq!(super::allocate_reg_hotkey_id(&next), None);
    }

    #[test]
    fn mode_changes_replace_gates_even_without_backend_migration() {
        let source = include_str!("hotkey.rs");
        let body = source
            .split("pub async fn set_recording_mode(")
            .nth(1)
            .unwrap();
        let body = body.split("#[tauri::command]").next().unwrap();
        assert!(
            !body.contains("if new_backend != old_state.backend"),
            "a same-backend mode switch must also invalidate queued presses"
        );
        assert!(!body.contains("release_hotkey_registration(old_state, false)"));
    }

    #[test]
    fn failed_registration_does_not_restore_retired_arcs() {
        let source = include_str!("hotkey.rs");
        let production = source.split("mod tests {").next().unwrap();
        assert!(!production.contains("set_unified_hook_state(kind, previous_state)"));
        assert!(
            !production.contains("set_unified_hook_state(HotkeyKind::Translation, previous_state)")
        );
        assert!(
            !production.contains("set_unified_hook_state(HotkeyKind::Assistant, previous_state)")
        );
    }

    #[test]
    fn native_success_and_mode_change_do_not_swallow_lifecycle_errors() {
        let source = include_str!("hotkey.rs");
        let native = source
            .split("fn register_on_chosen_backend(")
            .nth(1)
            .unwrap();
        let success = native
            .split("Ok(()) => {")
            .nth(1)
            .unwrap()
            .split("Err(reg_err) => {")
            .next()
            .unwrap();
        assert!(!success.contains("let _ = sync_hotkey_monitor_lifecycle"));
        let mode = source
            .split("pub async fn set_recording_mode(")
            .nth(1)
            .unwrap()
            .split("#[tauri::command]")
            .next()
            .unwrap();
        assert!(!mode.contains("let _ = sync_hotkey_monitor_lifecycle"));
    }

    #[test]
    fn quick_cancel_is_not_rebroadcast_as_a_start_error() {
        assert!(is_ignorable_start_audio_error(
            RECORDING_START_CANCELLED_ERROR
        ));
        assert!(!is_ignorable_start_audio_error("麦克风不可用"));
    }

    #[test]
    fn all_expected_start_audio_races_are_ignored_but_other_audio_errors_are_not() {
        for message in [
            RECORDING_NOT_READY_ERROR,
            RECORDING_ALREADY_ACTIVE_ERROR,
            RECORDING_START_CANCELLED_ERROR,
        ] {
            assert!(
                is_ignorable_start_audio_error(message),
                "known start race should be ignored: {message}"
            );
        }
        assert!(!is_ignorable_start_audio_error("麦克风不可用"));
    }

    #[test]
    fn reset_hotkey_event_gate_clears_press_release_and_toggle_state() {
        let gate = HotkeyEventGate::default();
        gate.is_pressed.store(true, Ordering::Relaxed);
        gate.last_release_ms.store(123, Ordering::Relaxed);
        gate.toggle_active.store(true, Ordering::Relaxed);

        reset_hotkey_event_gate(&gate);

        assert!(!gate.is_pressed.load(Ordering::Relaxed));
        assert_eq!(gate.last_release_ms.load(Ordering::Relaxed), 0);
        assert!(!gate.toggle_active.load(Ordering::Relaxed));
    }

    #[test]
    fn low_level_hook_callback_does_not_lock_state_slot() {
        let source = include_str!("hotkey.rs");
        let hook_start = source
            .find("fn unified_low_level_keyboard_proc")
            .expect("low-level hook callback should exist");
        let hook_rest = &source[hook_start..];
        let hook_end = hook_rest
            .find("fn handle_modifier_only_event(")
            .expect("hook callback section should end before the modifier handler");
        let hook_body = &hook_rest[..hook_end];

        assert!(
            !hook_body.contains("get_unified_hook_states()")
                && !hook_body.contains("unified_hook_state_slot()")
                && !hook_body.contains(".lock()"),
            "WH_KEYBOARD_LL callback must read lock-free state only; mutex locking in the hook path can stall global keyboard input"
        );
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn side_specific_ctrl_is_not_collapsed_to_generic_ctrl() {
        let left = normalize_shortcut("LeftCtrl").expect("Left Ctrl should parse");
        let generic = normalize_shortcut("Ctrl").expect("generic Ctrl should parse");

        let HotkeySpec::ModifierOnly {
            required_modifiers: left_required,
            ..
        } = left
        else {
            panic!("Left Ctrl should be a modifier-only shortcut");
        };
        assert_eq!(left_required, vec![ModifierKey::LeftCtrl]);
        assert!(left_required[0].matches_vk(VK_LCONTROL as u32));
        assert!(!left_required[0].matches_vk(VK_RCONTROL as u32));

        let HotkeySpec::ModifierOnly {
            required_modifiers: generic_required,
            ..
        } = generic
        else {
            panic!("Ctrl should be a modifier-only shortcut");
        };
        assert!(generic_required[0].matches_vk(VK_LCONTROL as u32));
        assert!(generic_required[0].matches_vk(VK_RCONTROL as u32));
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn right_alt_accepts_altgr_companion_but_not_left_alt() {
        let spec = normalize_shortcut("RightAlt").expect("Right Alt should parse");
        let HotkeySpec::ModifierOnly {
            required_modifiers, ..
        } = spec
        else {
            panic!("Right Alt should be a modifier-only shortcut");
        };

        assert!(accepts_right_alt(&required_modifiers));
        assert!(required_modifiers[0].matches_vk(VK_RMENU as u32));
        assert!(!required_modifiers[0].matches_vk(VK_LMENU as u32));
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn caps_lock_uses_low_level_hook_and_consumes_native_toggle() {
        let spec = normalize_shortcut("CapsLock").expect("Caps Lock should parse");
        let HotkeySpec::Standard {
            main_vk,
            force_low_level_hook,
            consume_main_key,
            ..
        } = spec
        else {
            panic!("Caps Lock should be a standard main key");
        };

        assert_eq!(main_vk, VK_CAPITAL);
        assert!(force_low_level_hook);
        assert!(consume_main_key);
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn side_specific_modifier_combinations_force_the_low_level_hook() {
        let spec = normalize_shortcut("RightCtrl+LeftAlt+R")
            .expect("side-specific modifier combination should parse");
        let HotkeySpec::Standard {
            modifiers,
            main_vk,
            force_low_level_hook,
            consume_main_key,
            ..
        } = spec
        else {
            panic!("modifier plus R should be a standard shortcut");
        };

        assert_eq!(
            modifiers.keys,
            vec![ModifierKey::RightCtrl, ModifierKey::LeftAlt]
        );
        assert_eq!(main_vk, b'R' as u16);
        assert!(force_low_level_hook);
        assert!(!consume_main_key);
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn legacy_generic_modifier_combinations_keep_the_standard_backend_path() {
        let spec = normalize_shortcut("Ctrl+Alt+F2")
            .expect("legacy generic modifier combination should parse");
        let HotkeySpec::Standard {
            force_low_level_hook,
            consume_main_key,
            ..
        } = spec
        else {
            panic!("modifier plus F2 should be a standard shortcut");
        };

        assert!(!force_low_level_hook);
        assert!(!consume_main_key);
    }

    #[test]
    fn generic_and_side_specific_aliases_cannot_be_mixed() {
        let error = normalize_shortcut("Ctrl+LeftCtrl")
            .expect_err("generic and side-specific Ctrl should conflict")
            .to_string();
        assert!(error.contains("同类左右修饰键"));
    }
}
