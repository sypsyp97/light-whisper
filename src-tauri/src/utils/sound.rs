use std::sync::OnceLock;

use crate::services::audio_service;

const SAMPLE_RATE: u32 = 22050;
const AMPLITUDE: f32 = 0.25;
const SWEEP_RANGE: f32 = 0.5;

static START_WAV: OnceLock<Vec<u8>> = OnceLock::new();
static STOP_WAV: OnceLock<Vec<u8>> = OnceLock::new();
static ASSISTANT_START_WAV: OnceLock<Vec<u8>> = OnceLock::new();
static ASSISTANT_STOP_WAV: OnceLock<Vec<u8>> = OnceLock::new();

fn tone_sample(i: usize, progress: f32, base_freq: f32, ascending: bool) -> i16 {
    let t = i as f32 / SAMPLE_RATE as f32;
    let freq = base_freq * (1.0 + if ascending { progress } else { 1.0 - progress } * SWEEP_RANGE);
    ((progress * std::f32::consts::PI).sin()
        * AMPLITUDE
        * (2.0 * std::f32::consts::PI * freq * t).sin()
        * 32767.0) as i16
}

fn generate_tones(
    base_freq: f32,
    tone_ms: u32,
    gap_ms: u32,
    repeat: usize,
    ascending: bool,
) -> Vec<u8> {
    let tone = (SAMPLE_RATE as f32 * tone_ms as f32 / 1000.0) as usize;
    let gap = (SAMPLE_RATE as f32 * gap_ms as f32 / 1000.0) as usize;
    let period = tone + gap;
    let total = tone * repeat + gap * repeat.saturating_sub(1);
    let samples: Vec<i16> = (0..total)
        .map(|i| {
            let local = if period == 0 { 0 } else { i % period };
            if local >= tone {
                0
            } else {
                tone_sample(i, local as f32 / tone as f32, base_freq, ascending)
            }
        })
        .collect();
    audio_service::encode_wav(&samples, SAMPLE_RATE).expect("static tone encoding must succeed")
}

#[cfg(target_os = "windows")]
fn play_cached(slot: &OnceLock<Vec<u8>>, freq: f32, ms: u32, gap: u32, repeat: usize, asc: bool) {
    use windows_sys::Win32::Media::Audio::{PlaySoundW, SND_ASYNC, SND_MEMORY};
    let wav = slot.get_or_init(|| generate_tones(freq, ms, gap, repeat, asc));
    unsafe {
        PlaySoundW(
            wav.as_ptr() as *const u16,
            std::ptr::null_mut(),
            SND_MEMORY | SND_ASYNC,
        )
    };
}

#[cfg(not(target_os = "windows"))]
fn play_cached(_: &OnceLock<Vec<u8>>, _: f32, _: u32, _: u32, _: usize, _: bool) {}

pub fn play_start_sound() {
    play_cached(&START_WAV, 880.0, 100, 0, 1, true);
}
pub fn play_stop_sound() {
    play_cached(&STOP_WAV, 660.0, 100, 0, 1, false);
}
pub fn play_assistant_start_sound() {
    play_cached(&ASSISTANT_START_WAV, 1174.0, 80, 30, 2, true);
}
pub fn play_assistant_stop_sound() {
    play_cached(&ASSISTANT_STOP_WAV, 932.0, 80, 30, 2, false);
}
