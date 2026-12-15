use super::*;
use ModifierAction::{Activate, DeactivateByInterrupt, DeactivateByRelease, None as Idle};

const ALT: u16 = VK_LMENU_CODE;
const RALT: u16 = VK_RMENU_CODE;
const WIN: u16 = VK_LWIN_CODE;
const CTRL: u16 = VK_LCONTROL_CODE;
const M: u16 = b'M' as u16;
const F2: u16 = 0x71;
const CAPS: u16 = 0x14;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Delivery {
    Pass,
    Swallow,
    MaskAndSwallow,
}
use Delivery::*;

fn flags(delivery: Delivery) -> (bool, bool, bool) {
    (delivery != Pass, delivery == MaskAndSwallow, false)
}

#[derive(Default)]
struct Checks(Vec<String>);

impl Checks {
    fn compare<T: std::fmt::Debug + PartialEq>(
        &mut self,
        label: &str,
        vk: u16,
        down: bool,
        got: T,
        want: T,
    ) {
        if got != want {
            self.0.push(format!(
                "{label} vk={vk:#x} down={down}: got {got:?}, expected {want:?}"
            ));
        }
    }

    fn chord(&mut self, required: &[ModifierKey], steps: &[(u16, bool, ModifierAction, Delivery)]) {
        let state = ModifierChordState::new(required.len());
        for &(vk, down, action, delivery) in steps {
            let out = state.process_event(required, vk.into(), down);
            self.compare(
                &format!("{required:?}"),
                vk,
                down,
                (
                    out.action,
                    (
                        out.swallow,
                        out.emit_mask_key,
                        out.cleanup_leaked_on_release,
                    ),
                ),
                (action, flags(delivery)),
            );
        }
    }

    fn finish(self) {
        assert!(self.0.is_empty(), "{}", self.0.join("\n"));
    }
}

#[test]
fn incomplete_recording_chords_preserve_native_sequences_in_both_slots() {
    let mut checks = Checks::default();
    let required = [ModifierKey::Alt, ModifierKey::Super];
    checks.chord(
        &required,
        &[(ALT, true, Idle, Pass), (ALT, false, Idle, Pass)],
    );
    checks.chord(
        &required,
        &[
            (ALT, true, Idle, Pass),
            (M, true, Idle, Pass),
            (M, false, Idle, Pass),
            (ALT, false, Idle, Pass),
        ],
    );
    for keys in [
        &[ALT][..],
        &[ALT, M],
        &[WIN],
        &[WIN, b'E' as u16],
        &[WIN, VK_LSHIFT_CODE, b'S' as u16],
    ] {
        let slots = [
            (
                [ModifierKey::Ctrl, ModifierKey::Super],
                ModifierChordState::new(2),
            ),
            (
                [ModifierKey::Alt, ModifierKey::Super],
                ModifierChordState::new(2),
            ),
        ];
        for (vk, down) in keys
            .iter()
            .map(|&vk| (vk, true))
            .chain(keys.iter().rev().map(|&vk| (vk, false)))
        {
            let mut swallow = false;
            for (required, state) in &slots {
                let out = state.process_event(required, vk.into(), down);
                swallow |= out.swallow;
                checks.compare(
                    &format!("{required:?}/{keys:?}"),
                    vk,
                    down,
                    (out.action, out.emit_mask_key, out.cleanup_leaked_on_release),
                    (Idle, false, false),
                );
            }
            checks.compare(&format!("both slots/{keys:?}"), vk, down, swallow, false);
        }
    }
    checks.finish();
}

#[test]
fn chord_delivery_follows_physical_down_through_repeats_interrupt_and_release() {
    let mut checks = Checks::default();
    for (modifier, key) in [(ModifierKey::Alt, ALT), (ModifierKey::Ctrl, CTRL)] {
        for (first, last) in [(key, WIN), (WIN, key)] {
            for release_first in [true, false] {
                for interrupt in [false, true] {
                    let activation = if first == CTRL {
                        Swallow
                    } else {
                        MaskAndSwallow
                    };
                    for repeat in [false, true] {
                        let mut steps = vec![
                            (first, true, Idle, Pass),
                            (last, true, Activate, activation),
                        ];
                        if repeat {
                            steps.extend([
                                (first, true, Idle, Swallow),
                                (last, true, Idle, Swallow),
                            ]);
                        }
                        if interrupt {
                            steps.extend([
                                (M, true, DeactivateByInterrupt, Pass),
                                (M, false, Idle, Pass),
                            ]);
                        }
                        let action = if interrupt { Idle } else { DeactivateByRelease };
                        if release_first {
                            steps.extend([
                                (first, false, action, Pass),
                                (last, false, Idle, Swallow),
                            ]);
                        } else {
                            steps.extend([
                                (last, false, action, Swallow),
                                (first, false, Idle, Pass),
                            ]);
                        }
                        checks.chord(&[modifier, ModifierKey::Super], &steps);
                    }
                }
            }
        }
    }
    checks.finish();
}

#[test]
fn solo_modifier_owns_down_repeat_and_up_even_after_interrupt() {
    let mut checks = Checks::default();
    for (modifier, key) in [
        (ModifierKey::Alt, ALT),
        (ModifierKey::RightAlt, RALT),
        (ModifierKey::Super, WIN),
        (ModifierKey::LeftCtrl, CTRL),
    ] {
        checks.chord(
            &[modifier],
            &[
                (key, true, Activate, Swallow),
                (key, true, Idle, Swallow),
                (key, false, DeactivateByRelease, Swallow),
                (key, true, Activate, Swallow),
                (M, true, DeactivateByInterrupt, Pass),
                (key, true, Idle, Swallow),
                (key, false, Idle, Swallow),
                (M, false, Idle, Pass),
            ],
        );
    }
    checks.chord(
        &[ModifierKey::RightAlt],
        &[
            (CTRL, true, Idle, Pass),
            (RALT, true, Activate, Swallow),
            (CTRL, false, Idle, Pass),
            (RALT, false, DeactivateByRelease, Swallow),
        ],
    );
    checks.finish();
}

#[test]
fn generic_alt_tracks_each_physical_side() {
    let mut checks = Checks::default();
    checks.chord(
        &[ModifierKey::Alt, ModifierKey::Super],
        &[
            (ALT, true, Idle, Pass),
            (WIN, true, Activate, MaskAndSwallow),
            (RALT, true, Idle, Swallow),
            (ALT, false, Idle, Pass),
            (RALT, false, DeactivateByRelease, Swallow),
            (WIN, false, Idle, Swallow),
        ],
    );
    checks.finish();
}

#[test]
fn unrelated_input_taints_until_required_keys_are_released() {
    let mut checks = Checks::default();
    let required = [ModifierKey::Alt, ModifierKey::Super];
    checks.chord(
        &required,
        &[
            (CTRL, true, Idle, Pass),
            (ALT, true, Idle, Pass),
            (WIN, true, Idle, Pass),
            (WIN, false, Idle, Pass),
            (ALT, false, Idle, Pass),
            (CTRL, false, Idle, Pass),
        ],
    );
    checks.chord(
        &required,
        &[
            (ALT, true, Idle, Pass),
            (M, true, Idle, Pass),
            (M, false, Idle, Pass),
            (WIN, true, Idle, Pass),
            (ALT, false, Idle, Pass),
            (WIN, false, Idle, Pass),
            (ALT, true, Idle, Pass),
            (WIN, true, Activate, MaskAndSwallow),
            (WIN, false, DeactivateByRelease, Swallow),
            (ALT, false, Idle, Pass),
        ],
    );
    checks.finish();
}

#[test]
fn standard_hotkeys_pair_main_key_delivery_and_mask_only_on_activation() {
    use StandardAction::{Activate as Start, Deactivate as Stop, None as NoAction};
    let mut checks = Checks::default();
    let mut run =
        |main, consume, has_alt, steps: &[(u16, bool, bool, StandardAction, Delivery)]| {
            let state = StandardHotkeyState::default();
            for &(vk, down, mods, action, delivery) in steps {
                let out = state.process_event(main, consume, false, has_alt, mods, vk.into(), down);
                checks.compare(
                    "standard",
                    vk,
                    down,
                    (
                        out.action,
                        (
                            out.swallow,
                            out.emit_mask_key,
                            out.cleanup_leaked_on_release,
                        ),
                    ),
                    (action, flags(delivery)),
                );
            }
        };
    run(
        F2,
        false,
        true,
        &[
            (ALT, true, true, NoAction, Pass),
            (ALT, false, false, NoAction, Pass),
            (ALT, true, true, NoAction, Pass),
            (M, true, true, NoAction, Pass),
            (M, false, true, NoAction, Pass),
            (ALT, false, false, NoAction, Pass),
            (F2, true, false, NoAction, Pass),
            (F2, false, false, NoAction, Pass),
        ],
    );
    for alt_up_first in [true, false] {
        let mut steps = vec![
            (ALT, true, true, NoAction, Pass),
            (F2, true, true, Start, MaskAndSwallow),
            (F2, true, true, NoAction, Swallow),
        ];
        if alt_up_first {
            steps.extend([
                (ALT, false, false, Stop, Pass),
                (F2, false, false, NoAction, Swallow),
            ]);
        } else {
            steps.extend([
                (F2, false, true, Stop, Swallow),
                (ALT, false, false, NoAction, Pass),
            ]);
        }
        run(F2, false, true, &steps);
    }
    run(
        F2,
        false,
        false,
        &[
            (F2, true, true, Start, Swallow),
            (F2, true, true, NoAction, Swallow),
            (F2, false, true, Stop, Swallow),
        ],
    );
    run(
        CAPS,
        true,
        true,
        &[
            (CAPS, true, false, NoAction, Swallow),
            (CAPS, false, false, NoAction, Swallow),
        ],
    );
    run(
        CAPS,
        true,
        false,
        &[
            (CAPS, true, true, Start, Swallow),
            (CAPS, false, true, Stop, Swallow),
        ],
    );
    checks.finish();
}

#[test]
fn physical_snapshot_bits_match_hook_keys_and_shortcut_modifiers() {
    use ModifierKey::{LeftAlt, LeftCtrl, RightAlt, RightCtrl, Shift, Super};
    let required = [
        LeftCtrl, RightCtrl, LeftAlt, RightAlt, Shift, Shift, Super, Super,
    ];
    for (idx, &vk) in MODIFIER_VKS.iter().enumerate() {
        let bit = 1u8 << idx;
        assert_eq!(modifier_vk_bit(vk.into()), bit, "vk={vk:#x}");
        assert!(modifiers_down_after_event(
            &[required[idx]],
            bit,
            F2.into(),
            true
        ));
    }
}

#[test]
fn generic_alt_release_preserves_the_other_physical_side() {
    let required = [ModifierKey::Alt];
    assert!(modifiers_down_after_event(
        &required,
        BIT_LALT | BIT_RALT,
        ALT.into(),
        false
    ));
}

#[test]
fn standard_alt_and_win_f2_follow_the_event_even_when_the_snapshot_lags() {
    use StandardAction::{Activate, Deactivate, None as Idle};

    for (modifier, key, bit) in [
        (ModifierKey::Alt, ALT, BIT_LALT),
        (ModifierKey::Super, WIN, BIT_LWIN),
    ] {
        let state = StandardHotkeyState::default();
        for (vk, down, snapshot, held, action, mask) in [
            (key, true, 0, true, Idle, false),
            (F2, true, bit, true, Activate, true),
            (F2, true, bit, true, Idle, false),
            (key, false, bit, false, Deactivate, false),
            (F2, false, 0, false, Idle, false),
        ] {
            let mods = modifiers_down_after_event(&[modifier], snapshot, vk.into(), down);
            assert_eq!(mods, held, "{modifier:?} vk={vk:#x} down={down}");
            let out = state.process_event(
                F2,
                false,
                modifier == ModifierKey::Super,
                modifier == ModifierKey::Alt,
                mods,
                vk.into(),
                down,
            );
            assert_eq!(
                (out.action, out.emit_mask_key),
                (action, mask),
                "{modifier:?} vk={vk:#x} down={down}"
            );
        }
    }
}

#[test]
fn passed_f2_down_keeps_its_release_after_a_modified_repeat() {
    let mut checks = Checks::default();
    let state = StandardHotkeyState::default();
    for (vk, down, mods, is_repeat) in [
        (F2, true, false, false),
        (ALT, true, true, false),
        (F2, true, true, true),
        (F2, false, true, false),
        (ALT, false, false, false),
    ] {
        let out = state.process_event(F2, false, false, true, mods, vk.into(), down);
        if !is_repeat {
            checks.compare("native delivery", vk, down, out.swallow, false);
        }
        checks.compare("cleanup", vk, down, out.cleanup_leaked_on_release, false);
        if out.action != StandardAction::Activate {
            checks.compare(
                "mask outside activation",
                vk,
                down,
                out.emit_mask_key,
                false,
            );
        }
    }
    checks.finish();
}
