use super::ModifierKey;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};

pub(super) const VK_LCONTROL_CODE: u16 = 0xA2;
pub(super) const VK_RCONTROL_CODE: u16 = 0xA3;
pub(super) const VK_LMENU_CODE: u16 = 0xA4;
pub(super) const VK_RMENU_CODE: u16 = 0xA5;
pub(super) const VK_LSHIFT_CODE: u16 = 0xA0;
pub(super) const VK_RSHIFT_CODE: u16 = 0xA1;
pub(super) const VK_LWIN_CODE: u16 = 0x5B;
pub(super) const VK_RWIN_CODE: u16 = 0x5C;
pub(super) const VK_MENU_MASK_CODE: u16 = 0xE8;

pub(super) const MODIFIER_VKS: [u16; 8] = [
    VK_LCONTROL_CODE,
    VK_RCONTROL_CODE,
    VK_LMENU_CODE,
    VK_RMENU_CODE,
    VK_LSHIFT_CODE,
    VK_RSHIFT_CODE,
    VK_LWIN_CODE,
    VK_RWIN_CODE,
];

const BIT_LCTRL: u8 = 1 << 0;
const BIT_RCTRL: u8 = 1 << 1;
const BIT_LALT: u8 = 1 << 2;
const BIT_RALT: u8 = 1 << 3;
const BIT_LSHIFT: u8 = 1 << 4;
const BIT_RSHIFT: u8 = 1 << 5;
const BIT_LWIN: u8 = 1 << 6;
const BIT_RWIN: u8 = 1 << 7;
const ALT_WIN_MASK: u8 = BIT_LALT | BIT_RALT | BIT_LWIN | BIT_RWIN;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ModifierAction {
    None,
    Activate,
    DeactivateByInterrupt,
    DeactivateByRelease,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct ModifierEventOutcome {
    pub(super) action: ModifierAction,
    pub(super) swallow: bool,
    pub(super) emit_mask_key: bool,
    pub(super) cleanup_leaked_on_release: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum StandardAction {
    None,
    Activate,
    Deactivate,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct StandardEventOutcome {
    pub(super) action: StandardAction,
    pub(super) swallow: bool,
    pub(super) emit_mask_key: bool,
    pub(super) cleanup_leaked_on_release: bool,
}

fn modifier_vk_bit(vk: u32) -> u8 {
    match vk as u16 {
        VK_LCONTROL_CODE => BIT_LCTRL,
        VK_RCONTROL_CODE => BIT_RCTRL,
        VK_LMENU_CODE => BIT_LALT,
        VK_RMENU_CODE => BIT_RALT,
        VK_LSHIFT_CODE => BIT_LSHIFT,
        VK_RSHIFT_CODE => BIT_RSHIFT,
        VK_LWIN_CODE => BIT_LWIN,
        VK_RWIN_CODE => BIT_RWIN,
        _ => 0,
    }
}

fn modifier_key_mask(key: ModifierKey) -> u8 {
    match key {
        ModifierKey::Ctrl => BIT_LCTRL | BIT_RCTRL,
        ModifierKey::LeftCtrl => BIT_LCTRL,
        ModifierKey::RightCtrl => BIT_RCTRL,
        ModifierKey::Alt => BIT_LALT | BIT_RALT,
        ModifierKey::LeftAlt => BIT_LALT,
        ModifierKey::RightAlt => BIT_RALT,
        ModifierKey::Shift => BIT_LSHIFT | BIT_RSHIFT,
        ModifierKey::Super => BIT_LWIN | BIT_RWIN,
    }
}

pub(super) fn accepts_right_alt_modifier(required_modifiers: &[ModifierKey]) -> bool {
    required_modifiers.contains(&ModifierKey::RightAlt)
}

pub(super) fn modifiers_down_after_event(
    required_modifiers: &[ModifierKey],
    physical_down_mask: u8,
    event_vk: u32,
    is_key_down: bool,
) -> bool {
    let event_bit = modifier_vk_bit(event_vk);
    let effective_mask = if event_bit == 0 {
        physical_down_mask
    } else if is_key_down {
        physical_down_mask | event_bit
    } else {
        physical_down_mask & !event_bit
    };
    required_modifiers
        .iter()
        .all(|m| (effective_mask & modifier_key_mask(*m)) != 0)
}

#[derive(Default)]
pub(super) struct ModifierChordState {
    pressed_mask: AtomicU8,
    swallowed_mask: AtomicU8,
    activated: AtomicBool,
    tainted: AtomicBool,
}

impl ModifierChordState {
    pub(super) fn new(_required_count: usize) -> Self {
        Self::default()
    }

    pub(super) fn process_event(
        &self,
        required_modifiers: &[ModifierKey],
        vk: u32,
        is_key_down: bool,
    ) -> ModifierEventOutcome {
        let vk_bit = modifier_vk_bit(vk);
        let is_required = vk_bit != 0
            && required_modifiers
                .iter()
                .any(|m| (modifier_key_mask(*m) & vk_bit) != 0);
        let is_altgr_ctrl_companion =
            vk as u16 == VK_LCONTROL_CODE && accepts_right_alt_modifier(required_modifiers);
        let was_activated = self.activated.load(Ordering::Acquire);

        if is_key_down {
            if is_required {
                let prev_pressed = self.pressed_mask.fetch_or(vk_bit, Ordering::AcqRel);
                let was_vk_down = (prev_pressed & vk_bit) != 0;
                let now_pressed = prev_pressed | vk_bit;
                let all_down = required_modifiers
                    .iter()
                    .all(|m| (now_pressed & modifier_key_mask(*m)) != 0);
                let mut action = ModifierAction::None;
                let mut emit_mask_key = false;

                if all_down && !was_activated && !self.tainted.load(Ordering::Acquire) {
                    self.activated.store(true, Ordering::Release);
                    action = ModifierAction::Activate;
                    let prev_swallowed = self.swallowed_mask.load(Ordering::Acquire);
                    emit_mask_key = ((prev_pressed & !prev_swallowed) & ALT_WIN_MASK) != 0;
                }

                let currently_activated = self.activated.load(Ordering::Acquire);
                let swallow = if !was_vk_down {
                    if currently_activated {
                        self.swallowed_mask.fetch_or(vk_bit, Ordering::AcqRel);
                        true
                    } else {
                        false
                    }
                } else {
                    currently_activated
                        || (self.swallowed_mask.load(Ordering::Acquire) & vk_bit) != 0
                };

                ModifierEventOutcome {
                    action,
                    swallow,
                    emit_mask_key,
                    cleanup_leaked_on_release: false,
                }
            } else {
                let mut action = ModifierAction::None;
                if !is_altgr_ctrl_companion {
                    self.tainted.store(true, Ordering::Release);
                    if was_activated {
                        self.activated.store(false, Ordering::Release);
                        action = ModifierAction::DeactivateByInterrupt;
                    }
                }
                ModifierEventOutcome {
                    action,
                    swallow: false,
                    emit_mask_key: false,
                    cleanup_leaked_on_release: false,
                }
            }
        } else {
            let mut action = ModifierAction::None;
            let mut swallow = false;
            let now_pressed = if is_required {
                let prev_pressed = self.pressed_mask.fetch_and(!vk_bit, Ordering::AcqRel);
                let remaining = prev_pressed & !vk_bit;
                swallow = (self.swallowed_mask.fetch_and(!vk_bit, Ordering::AcqRel) & vk_bit) != 0;
                let all_still_down = required_modifiers
                    .iter()
                    .all(|m| (remaining & modifier_key_mask(*m)) != 0);
                if was_activated && !all_still_down {
                    self.activated.store(false, Ordering::Release);
                    action = ModifierAction::DeactivateByRelease;
                }
                remaining
            } else {
                self.pressed_mask.load(Ordering::Acquire)
            };

            let any_still_down = required_modifiers
                .iter()
                .any(|m| (now_pressed & modifier_key_mask(*m)) != 0);
            if !any_still_down {
                self.tainted.store(false, Ordering::Release);
                self.activated.store(false, Ordering::Release);
            }

            ModifierEventOutcome {
                action,
                swallow,
                emit_mask_key: false,
                cleanup_leaked_on_release: false,
            }
        }
    }
}

#[derive(Default)]
pub(super) struct StandardHotkeyState {
    activated: AtomicBool,
    main_key_down: AtomicBool,
    swallowed_main_down: AtomicBool,
}

impl StandardHotkeyState {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn process_event(
        &self,
        main_vk: u16,
        consume_main_key: bool,
        has_super: bool,
        has_alt: bool,
        all_modifiers_down: bool,
        vk: u32,
        is_key_down: bool,
    ) -> StandardEventOutcome {
        let is_main_key = vk as u16 == main_vk;
        if is_key_down {
            if !is_main_key {
                return StandardEventOutcome {
                    action: StandardAction::None,
                    swallow: false,
                    emit_mask_key: false,
                    cleanup_leaked_on_release: false,
                };
            }
            let prev_main_down = self.main_key_down.swap(true, Ordering::AcqRel);
            let mut action = StandardAction::None;
            let mut emit_mask_key = false;
            if all_modifiers_down && !self.activated.load(Ordering::Acquire) {
                self.activated.store(true, Ordering::Release);
                action = StandardAction::Activate;
                emit_mask_key = has_super || has_alt;
            }
            let currently_activated = self.activated.load(Ordering::Acquire);
            let should_swallow = consume_main_key || currently_activated;
            let swallow = if !prev_main_down {
                if should_swallow {
                    self.swallowed_main_down.store(true, Ordering::Release);
                    true
                } else {
                    false
                }
            } else {
                should_swallow || self.swallowed_main_down.load(Ordering::Acquire)
            };
            StandardEventOutcome {
                action,
                swallow,
                emit_mask_key,
                cleanup_leaked_on_release: false,
            }
        } else {
            let mut action = StandardAction::None;
            if self.activated.load(Ordering::Acquire) && (is_main_key || !all_modifiers_down) {
                self.activated.store(false, Ordering::Release);
                action = StandardAction::Deactivate;
            }
            let swallow = if is_main_key {
                self.main_key_down.store(false, Ordering::Release);
                self.swallowed_main_down.swap(false, Ordering::AcqRel) || consume_main_key
            } else {
                false
            };
            StandardEventOutcome {
                action,
                swallow,
                emit_mask_key: false,
                cleanup_leaked_on_release: false,
            }
        }
    }
}

#[cfg(test)]
#[path = "hook_state_tests.rs"]
mod tests;
