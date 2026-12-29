use std::f32::consts::TAU;
use std::sync::OnceLock;
use windows_sys::Win32::Media::Audio::{PlaySoundW, SND_ASYNC, SND_MEMORY, SND_NODEFAULT};

static CHIME_WAV: OnceLock<Vec<u8>> = OnceLock::new();

/// Generates a warm, gentle two-note harmonic chime in memory (16-bit PCM WAV).
fn build_chime_wav() -> Vec<u8> {
    let sample_rate: u32 = 44_100;
    let duration_secs: f32 = 1.35;
    let num_samples = (sample_rate as f32 * duration_secs) as usize;
    let mut pcm = Vec::with_capacity(num_samples * 2);

    // Soft Apple-like ascending fifth (F5 -> C6) with gentle bell harmonics
    let notes = [
        (0.00_f32, 698.46_f32, 0.22_f32, 4.2_f32),
        (0.16_f32, 1046.50_f32, 0.16_f32, 3.6_f32),
    ];

    for i in 0..num_samples {
        let t = i as f32 / sample_rate as f32;
        let mut s = 0.0_f32;
        for &(start, freq, amp, decay) in &notes {
            let dt = t - start;
            if dt >= 0.0 {
                // Smooth 12ms attack to avoid any click
                let attack = (dt / 0.012).min(1.0);
                let env = attack * (-decay * dt).exp();
                let tone = (TAU * freq * dt).sin()
                    + 0.22 * (TAU * freq * 2.0 * dt).sin() * (-2.0 * dt).exp();
                s += amp * env * tone;
            }
        }
        let clamped = s.clamp(-0.95, 0.95);
        let sample_i16 = (clamped * 32767.0) as i16;
        pcm.extend_from_slice(&sample_i16.to_le_bytes());
    }

    let data_len = pcm.len() as u32;
    let mut wav = Vec::with_capacity(44 + pcm.len());
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&(36 + data_len).to_le_bytes());
    wav.extend_from_slice(b"WAVE");
    wav.extend_from_slice(b"fmt ");
    wav.extend_from_slice(&16u32.to_le_bytes()); // PCM chunk size
    wav.extend_from_slice(&1u16.to_le_bytes()); // PCM format
    wav.extend_from_slice(&1u16.to_le_bytes()); // mono
    wav.extend_from_slice(&sample_rate.to_le_bytes());
    wav.extend_from_slice(&(sample_rate * 2).to_le_bytes()); // byte rate
    wav.extend_from_slice(&2u16.to_le_bytes()); // block align
    wav.extend_from_slice(&16u16.to_le_bytes()); // bits per sample
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&data_len.to_le_bytes());
    wav.extend_from_slice(&pcm);
    wav
}

pub fn play_soft_chime() {
    let wav = CHIME_WAV.get_or_init(build_chime_wav);
    unsafe {
        PlaySoundW(
            wav.as_ptr() as *const u16,
            std::ptr::null_mut(),
            SND_MEMORY | SND_ASYNC | SND_NODEFAULT,
        );
    }
}
