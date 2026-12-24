//! What a model call costs, for the monthly spending cap and the spend shown in the AI settings.
//!
//! Prices are US dollars per million tokens (input, output), matched on the model's name so a
//! dated or provider-prefixed id still finds its row. A model that is not listed costs nothing
//! here (local and self-hosted models are free; for a hosted model that is missing the spend is
//! simply not counted, and the settings say so).

/// `(input, output)` dollars per million tokens, if the model is known.
pub fn price_per_mtok(model: &str) -> Option<(f64, f64)> {
    let m = model.to_ascii_lowercase();
    let has = |s: &str| m.contains(s);
    Some(if has("fable-5-2") || has("mythos-5-2") {
        (8.0, 40.0)
    } else if has("fable") || has("mythos") {
        (10.0, 50.0)
    } else if has("opus-5-5") {
        (4.0, 20.0)
    } else if has("opus-4-1") || m.ends_with("opus-4") || has("opus-4-0") || has("opus-3") {
        (15.0, 75.0)
    } else if has("opus") {
        (5.0, 25.0)
    } else if has("sonnet-5") {
        (2.0, 10.0)
    } else if has("sonnet") {
        (3.0, 15.0)
    } else if has("haiku-5") {
        (0.10, 0.50)
    } else if has("haiku-4") {
        (1.0, 5.0)
    } else if has("haiku-3-5") {
        (0.80, 4.0)
    } else if has("haiku") {
        (0.25, 1.25)
    } else if has("gpt-4o-mini") {
        (0.15, 0.60)
    } else if has("gpt-4o") {
        (2.5, 10.0)
    } else if has("gpt-4.1-mini") {
        (0.40, 1.60)
    } else if has("gpt-4.1-nano") {
        (0.10, 0.40)
    } else if has("gpt-4.1") {
        (2.0, 8.0)
    } else {
        return None;
    })
}

/// The cost in millionths of a dollar of one call. Zero for an unlisted model (a gateway in
/// front of Claude is still priced by the model's name).
pub fn cost_micro(model: &str, input: u64, output: u64) -> i64 {
    let Some((pi, po)) = price_per_mtok(model) else {
        return 0;
    };
    // dollars per million tokens is exactly micro-dollars per token
    (pi * input as f64 + po * output as f64).round() as i64
}

/// Dollars per minute of audio for speech-to-text, if the model is a priced one. Local and
/// self-hosted models (and endpoints that are not OpenAI's) are free here.
pub fn stt_per_minute(kind: crate::config::SttKind, model: &str) -> f64 {
    if kind != crate::config::SttKind::OpenAi {
        return 0.0;
    }
    let m = model.to_ascii_lowercase();
    if m.contains("mini-transcribe") {
        0.003
    } else {
        // whisper-1 and gpt-4o-transcribe
        0.006
    }
}

/// Millionths of a dollar for `secs` seconds of audio sent to speech-to-text.
pub fn stt_cost_micro(kind: crate::config::SttKind, model: &str, secs: f64) -> i64 {
    (stt_per_minute(kind, model) * secs.max(0.0) / 60.0 * 1_000_000.0).round() as i64
}

/// Dollars per million characters of speech, by provider and model. Local text-to-speech
/// (Piper, Kokoro, anything behind a compatible endpoint) is free here; the compatible kind is
/// only priced when its model name is one of OpenAI's.
pub fn tts_per_mchar(kind: crate::config::TtsKind, model: &str) -> f64 {
    use crate::config::TtsKind::*;
    let m = model.to_ascii_lowercase();
    match kind {
        OpenAi | OpenAiCompatible => {
            if m.contains("tts-1-hd") {
                30.0
            } else if m.contains("gpt-4o-mini-tts") {
                12.0
            } else if m == "tts-1" || m.is_empty() && kind == OpenAi {
                15.0
            } else {
                0.0
            }
        }
        // about $0.18 per 1,000 characters on a mid plan
        ElevenLabs => {
            if m.contains("flash") || m.contains("turbo") {
                90.0
            } else {
                180.0
            }
        }
        Azure => 16.0,
        Google => {
            if m.contains("chirp") {
                30.0
            } else if m.contains("standard") {
                4.0
            } else {
                16.0
            }
        }
        Piper => 0.0,
    }
}

/// Millionths of a dollar for speaking `chars` characters. For Google and Azure the model is
/// the voice name (`en-US-Standard-A`, `...Neural`), so the voice is passed as `model`.
pub fn tts_cost_micro(kind: crate::config::TtsKind, model: &str, chars: u64) -> i64 {
    // dollars per million characters is exactly micro-dollars per character
    (tts_per_mchar(kind, model) * chars as f64).round() as i64
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{SttKind, TtsKind};

    #[test]
    fn speech_is_priced_by_minute_and_character() {
        // an hour of whisper-1 is $0.36
        assert_eq!(
            stt_cost_micro(SttKind::OpenAi, "whisper-1", 3600.0),
            360_000
        );
        assert_eq!(stt_cost_micro(SttKind::WhisperCpp, "x", 3600.0), 0);
        assert_eq!(
            stt_cost_micro(SttKind::OpenAiCompatible, "whisper-1", 3600.0),
            0
        );
        // 1,000 characters on tts-1 is $0.015
        assert_eq!(tts_cost_micro(TtsKind::OpenAi, "tts-1", 1_000), 15_000);
        assert_eq!(tts_cost_micro(TtsKind::OpenAi, "tts-1-hd", 1_000), 30_000);
        assert_eq!(tts_cost_micro(TtsKind::ElevenLabs, "", 1_000), 180_000);
        assert_eq!(
            tts_cost_micro(TtsKind::OpenAiCompatible, "kokoro", 1_000_000),
            0
        );
        assert_eq!(tts_cost_micro(TtsKind::Piper, "", 1_000_000), 0);
        assert_eq!(
            tts_cost_micro(TtsKind::Google, "en-US-Standard-A", 1_000_000),
            4_000_000
        );
    }

    #[test]
    fn prices_follow_the_model_name() {
        assert_eq!(price_per_mtok("claude-sonnet-5-5"), Some((2.0, 10.0)));
        assert_eq!(price_per_mtok("claude-haiku-5-5"), Some((0.10, 0.50)));
        assert_eq!(price_per_mtok("claude-opus-5-5"), Some((4.0, 20.0)));
        assert_eq!(
            price_per_mtok("anthropic.claude-opus-4-8"),
            Some((5.0, 25.0))
        );
        assert_eq!(price_per_mtok("claude-haiku-4-5"), Some((1.0, 5.0)));
        assert_eq!(price_per_mtok("gpt-4o-mini"), Some((0.15, 0.60)));
        assert_eq!(price_per_mtok("qwen2.5-14b"), None);
    }

    #[test]
    fn cost_is_tokens_times_price() {
        // 1,000 in and 200 out on Sonnet 5.5: $0.002 + $0.002 = $0.004
        assert_eq!(cost_micro("claude-sonnet-5-5", 1_000, 200), 4_000);
        assert_eq!(cost_micro("local-model", 1_000_000, 1_000_000), 0);
    }
}
