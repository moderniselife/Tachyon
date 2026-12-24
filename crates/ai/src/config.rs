//! AI settings: what is stored (the `ai` row of the settings table, plus optional config-file
//! keys), what the API may show (never the keys), and how an admin's update is validated.

use std::collections::{BTreeMap, HashMap};
use std::fmt;

use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};

/// The settings-table key.
pub const SETTING_KEY: &str = "ai";

/// An API key. Never printed, never serialised: `Debug` and `Display` show `****`.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Secret(String);

impl Secret {
    pub fn new(s: impl Into<String>) -> Self {
        Self(s.into().trim().to_owned())
    }
    pub fn expose(&self) -> &str {
        &self.0
    }
    pub fn is_set(&self) -> bool {
        !self.0.is_empty()
    }
    /// `text` with the key (if any) blanked out.
    pub fn redact(&self, text: &str) -> String {
        if self.is_set() {
            text.replace(&self.0, "[redacted]")
        } else {
            text.to_owned()
        }
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(if self.is_set() {
            "Secret(****)"
        } else {
            "Secret(unset)"
        })
    }
}

impl fmt::Display for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(if self.is_set() { "****" } else { "" })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Feature {
    Subtitles,
    Translation,
    Organise,
    Search,
    Recap,
    /// Generated posters: picking frames and layout, writing the tagline.
    Posters,
    /// AI dubbing: speech-to-text, translation and text-to-speech into an extra audio track.
    Dubbing,
}

pub const FEATURES: [Feature; 7] = [
    Feature::Subtitles,
    Feature::Translation,
    Feature::Organise,
    Feature::Search,
    Feature::Recap,
    Feature::Posters,
    Feature::Dubbing,
];

impl Feature {
    pub fn as_str(self) -> &'static str {
        match self {
            Feature::Subtitles => "subtitles",
            Feature::Translation => "translation",
            Feature::Organise => "organise",
            Feature::Search => "search",
            Feature::Recap => "recap",
            Feature::Posters => "posters",
            Feature::Dubbing => "dubbing",
        }
    }
    pub fn parse(s: &str) -> Option<Self> {
        FEATURES.iter().copied().find(|f| f.as_str() == s)
    }
    fn idx(self) -> usize {
        FEATURES.iter().position(|f| *f == self).unwrap_or(0)
    }
    /// Monthly default: tokens for the LLM features, minutes of audio for subtitles.
    pub fn default_budget(self) -> u64 {
        match self {
            Feature::Subtitles => 1_200,
            Feature::Translation => 3_000_000,
            Feature::Organise => 500_000,
            Feature::Search => 500_000,
            Feature::Recap => 500_000,
            // a contact sheet of 12 frames is about 1,600 tokens in, 150 out
            Feature::Posters => 400_000,
            // dubbing is limited in dollars (`DubSettings::budget_usd`), not by a count
            Feature::Dubbing => 0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LlmKind {
    Anthropic,
    OpenAi,
    OpenAiCompatible,
    AnthropicCompatible,
}

impl LlmKind {
    pub fn as_str(self) -> &'static str {
        match self {
            LlmKind::Anthropic => "anthropic",
            LlmKind::OpenAi => "openai",
            LlmKind::OpenAiCompatible => "openai-compatible",
            LlmKind::AnthropicCompatible => "anthropic-compatible",
        }
    }
    pub fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "anthropic" => LlmKind::Anthropic,
            "openai" => LlmKind::OpenAi,
            "openai-compatible" => LlmKind::OpenAiCompatible,
            "anthropic-compatible" => LlmKind::AnthropicCompatible,
            _ => return None,
        })
    }
    pub fn is_anthropic(self) -> bool {
        matches!(self, LlmKind::Anthropic | LlmKind::AnthropicCompatible)
    }
    /// The vendor's own endpoint: a key is required. Compatible endpoints may be keyless.
    pub fn is_official(self) -> bool {
        matches!(self, LlmKind::Anthropic | LlmKind::OpenAi)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SttKind {
    OpenAi,
    OpenAiCompatible,
    WhisperCpp,
}

impl SttKind {
    pub fn as_str(self) -> &'static str {
        match self {
            SttKind::OpenAi => "openai",
            SttKind::OpenAiCompatible => "openai-compatible",
            SttKind::WhisperCpp => "whisper-cpp",
        }
    }
    pub fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "openai" => SttKind::OpenAi,
            "openai-compatible" => SttKind::OpenAiCompatible,
            "whisper-cpp" => SttKind::WhisperCpp,
            _ => return None,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TtsKind {
    OpenAi,
    /// OpenAI's `/audio/speech` shape: OpenRouter-style gateways, Kokoro-FastAPI, LocalAI,
    /// openedai-speech, or a separate local stack.
    OpenAiCompatible,
    ElevenLabs,
    Azure,
    Google,
    Piper,
}

impl TtsKind {
    pub fn as_str(self) -> &'static str {
        match self {
            TtsKind::OpenAi => "openai",
            TtsKind::OpenAiCompatible => "openai-compatible",
            TtsKind::ElevenLabs => "elevenlabs",
            TtsKind::Azure => "azure",
            TtsKind::Google => "google",
            TtsKind::Piper => "piper",
        }
    }
    pub fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "openai" => TtsKind::OpenAi,
            "openai-compatible" => TtsKind::OpenAiCompatible,
            "elevenlabs" => TtsKind::ElevenLabs,
            "azure" => TtsKind::Azure,
            "google" => TtsKind::Google,
            "piper" => TtsKind::Piper,
            _ => return None,
        })
    }
}

pub const TTS_KINDS: [&str; 6] = [
    "openai",
    "openai-compatible",
    "elevenlabs",
    "azure",
    "google",
    "piper",
];

#[derive(Debug, Clone, Default)]
pub struct TtsSettings {
    pub kind: Option<TtsKind>,
    pub base_url: String,
    pub model: String,
    pub api_key: Secret,
    /// The voice used when a language has none chosen.
    pub voice: String,
    /// Azure's region (`westeurope`), when no base URL is given.
    pub region: String,
}

/// When popular titles are dubbed ahead of time.
#[derive(Debug, Clone, PartialEq)]
pub struct PreDub {
    pub enabled: bool,
    /// How many of the most played titles to keep dubbed.
    pub popular_count: u32,
    /// `HH:MM-HH:MM` (server time, may cross midnight) or `anytime`.
    pub schedule: String,
}

/// The `dubbing` settings. Whether dubbing is on at all is the `dubbing` feature switch.
#[derive(Debug, Clone, PartialEq)]
pub struct DubSettings {
    /// Languages people may dub into (BCP 47: `es`, `ar-EG`).
    pub languages: Vec<String>,
    /// Voice per language (a language tag, or its base language, to a provider voice id).
    pub voices: BTreeMap<String, String>,
    /// Voices that sound like the actors. Off unless the owner switches it on.
    pub voice_cloning: bool,
    /// How far ahead of the playhead the dub is kept ready, in seconds.
    pub lead_secs: u64,
    pub pre_dub: PreDub,
    /// On demand, how many seconds are made first so playback starts quickly.
    pub first_seconds_on_demand: u64,
    /// Whether kids' profiles may use dubbing.
    pub kids_profiles: bool,
    pub cache_gb: u64,
    /// Where dubbed audio is kept (a `dub` folder is made inside); empty = beside the AI cache.
    pub cache_path: String,
    /// What dubbing may cost in a calendar month, in US dollars; `None` = no limit of its own.
    pub budget_usd: Option<f64>,
}

pub const DEFAULT_DUB_BUDGET_USD: f64 = 50.0;

/// Languages offered in the admin list, as `(tag, name)`. Dialects are first-class: a voice,
/// the translation prompt and the speech-to-text language all use the full tag.
pub const DUB_LANGUAGES: &[(&str, &str)] = &[
    ("en", "English"),
    ("en-GB", "English (UK)"),
    ("es", "Spanish"),
    ("es-MX", "Spanish (Mexico)"),
    ("fr", "French"),
    ("de", "German"),
    ("it", "Italian"),
    ("pt", "Portuguese"),
    ("pt-BR", "Portuguese (Brazil)"),
    ("nl", "Dutch"),
    ("sv", "Swedish"),
    ("da", "Danish"),
    ("nb", "Norwegian"),
    ("fi", "Finnish"),
    ("pl", "Polish"),
    ("cs", "Czech"),
    ("ro", "Romanian"),
    ("hu", "Hungarian"),
    ("el", "Greek"),
    ("tr", "Turkish"),
    ("ru", "Russian"),
    ("uk", "Ukrainian"),
    ("ar", "Arabic (Modern Standard)"),
    ("ar-EG", "Arabic (Egyptian)"),
    ("ar-SA", "Arabic (Saudi)"),
    ("ar-AE", "Arabic (Gulf, UAE)"),
    ("ar-LB", "Arabic (Levantine, Lebanon)"),
    ("ar-MA", "Arabic (Moroccan)"),
    ("he", "Hebrew"),
    ("fa", "Persian"),
    ("hi", "Hindi"),
    ("bn", "Bengali"),
    ("ur", "Urdu"),
    ("ta", "Tamil"),
    ("id", "Indonesian"),
    ("ms", "Malay"),
    ("th", "Thai"),
    ("vi", "Vietnamese"),
    ("zh", "Chinese (Mandarin)"),
    ("zh-TW", "Chinese (Traditional, Taiwan)"),
    ("yue", "Cantonese"),
    ("ja", "Japanese"),
    ("ko", "Korean"),
    ("sw", "Swahili"),
];

impl Default for DubSettings {
    fn default() -> Self {
        Self {
            languages: ["en", "es", "fr", "de", "it", "pt", "ar-EG", "ar"]
                .iter()
                .map(|s| (*s).to_owned())
                .collect(),
            voices: BTreeMap::new(),
            voice_cloning: false,
            lead_secs: 30,
            pre_dub: PreDub {
                enabled: false,
                popular_count: 20,
                schedule: "02:00-06:00".into(),
            },
            first_seconds_on_demand: 30,
            kids_profiles: false,
            cache_gb: 20,
            cache_path: String::new(),
            budget_usd: Some(DEFAULT_DUB_BUDGET_USD),
        }
    }
}

impl DubSettings {
    /// The voice chosen for `lang`: the exact tag first, then its base language.
    pub fn voice_for(&self, lang: &str) -> Option<&str> {
        self.voices
            .get(lang)
            .or_else(|| self.voices.get(&crate::tts::base_lang(lang)))
            .map(String::as_str)
            .filter(|v| !v.is_empty())
    }
}

/// A language tag: letters, digits and dashes, starting with 2 or 3 letters.
pub fn valid_lang_tag(t: &str) -> bool {
    let t = t.replace('_', "-");
    let t = t.as_str();
    let mut parts = t.split('-');
    let first = parts.next().unwrap_or("");
    (2..=3).contains(&first.len())
        && first.chars().all(|c| c.is_ascii_alphabetic())
        && parts.all(|p| (2..=8).contains(&p.len()) && p.chars().all(|c| c.is_ascii_alphanumeric()))
        && t.len() <= 20
}

fn valid_schedule(s: &str) -> bool {
    if s == "anytime" {
        return true;
    }
    let ok = |t: &str| {
        let Some((h, m)) = t.split_once(':') else {
            return false;
        };
        matches!((h.parse::<u32>(), m.parse::<u32>()), (Ok(h), Ok(m)) if h < 24 && m < 60)
            && t.len() == 5
    };
    s.split_once('-').is_some_and(|(a, b)| ok(a) && ok(b))
}

#[derive(Debug, Clone, Default)]
pub struct LlmSettings {
    pub kind: Option<LlmKind>,
    pub base_url: String,
    pub model: String,
    pub api_key: Secret,
}

#[derive(Debug, Clone, Default)]
pub struct SttSettings {
    pub kind: Option<SttKind>,
    pub base_url: String,
    pub model: String,
    pub api_key: Secret,
    /// ISO 639-1 spoken language to force; empty = use the audio track's tag, else auto-detect.
    pub language: String,
}

/// Optional keys of the `[ai]` table in the config file; the admin settings win over them.
#[derive(Clone, Default, Deserialize)]
#[serde(default)]
pub struct FileConfig {
    pub provider: Option<String>,
    pub base_url: Option<String>,
    pub model: Option<String>,
    pub api_key: Option<String>,
    pub stt_provider: Option<String>,
    pub stt_base_url: Option<String>,
    pub stt_model: Option<String>,
    pub stt_api_key: Option<String>,
    pub stt_language: Option<String>,
    pub tts_provider: Option<String>,
    pub tts_base_url: Option<String>,
    pub tts_model: Option<String>,
    pub tts_api_key: Option<String>,
    pub tts_voice: Option<String>,
    pub tts_region: Option<String>,
    /// Where dubbed audio is kept (a `dub` folder is made inside).
    pub dubbing_cache_path: Option<String>,
    pub timeout_secs: Option<u64>,
    pub retries: Option<u32>,
}

impl fmt::Debug for FileConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FileConfig")
            .field("provider", &self.provider)
            .field("base_url", &self.base_url)
            .field("model", &self.model)
            .field("api_key", &self.api_key.as_ref().map(|_| "****"))
            .field("stt_provider", &self.stt_provider)
            .field("stt_base_url", &self.stt_base_url)
            .field("stt_model", &self.stt_model)
            .field("stt_api_key", &self.stt_api_key.as_ref().map(|_| "****"))
            .field("tts_provider", &self.tts_provider)
            .field("tts_base_url", &self.tts_base_url)
            .field("tts_model", &self.tts_model)
            .field("tts_api_key", &self.tts_api_key.as_ref().map(|_| "****"))
            .finish()
    }
}

#[derive(Debug, Clone)]
pub struct Settings {
    /// Turns every AI feature off at once, whatever else is set.
    pub kill_switch: bool,
    pub llm: LlmSettings,
    pub stt: SttSettings,
    pub tts: TtsSettings,
    pub dubbing: DubSettings,
    pub timeout_secs: u64,
    pub stt_timeout_secs: u64,
    pub retries: u32,
    /// First retry delay; doubles each time (a provider's `Retry-After` wins).
    pub retry_base_ms: u64,
    features: [bool; FEATURES.len()],
    budgets: [Option<u64>; FEATURES.len()],
    /// Its own model and key for generated posters; empty means the main language model.
    pub poster_llm: LlmSettings,
    pub auto_apply: bool,
    pub auto_apply_threshold: f64,
    /// What all language-model calls together may cost in a calendar month, in US dollars;
    /// `None` = no cap. Default $10.
    pub spend_cap_usd: Option<f64>,
    /// The match assistant works through unmatched titles and "To review" all the time.
    pub reviewer_enabled: bool,
    /// It applies a match or a proposal it is at least this sure of; the rest wait for you.
    pub reviewer_threshold: f64,
}

pub const DEFAULT_SPEND_CAP_USD: f64 = 10.0;
pub const DEFAULT_REVIEWER_THRESHOLD: f64 = 0.85;

impl Default for Settings {
    fn default() -> Self {
        let mut budgets = [None; FEATURES.len()];
        for f in FEATURES {
            budgets[f.idx()] = (f != Feature::Dubbing).then(|| f.default_budget());
        }
        Self {
            kill_switch: false,
            llm: LlmSettings::default(),
            stt: SttSettings::default(),
            tts: TtsSettings::default(),
            dubbing: DubSettings::default(),
            timeout_secs: 90,
            stt_timeout_secs: 300,
            retries: 2,
            retry_base_ms: 800,
            features: [false; FEATURES.len()],
            poster_llm: LlmSettings::default(),
            budgets,
            auto_apply: false,
            auto_apply_threshold: 0.95,
            spend_cap_usd: Some(DEFAULT_SPEND_CAP_USD),
            reviewer_enabled: true,
            reviewer_threshold: DEFAULT_REVIEWER_THRESHOLD,
        }
    }
}

fn llm_ready(l: &LlmSettings) -> bool {
    let Some(k) = l.kind else { return false };
    if l.model.is_empty() {
        return false;
    }
    if k.is_official() {
        l.api_key.is_set()
    } else {
        !l.base_url.is_empty()
    }
}

fn s(v: &Value, k: &str) -> Option<String> {
    v.get(k)
        .and_then(Value::as_str)
        .map(|x| x.trim().to_owned())
}

pub fn default_base(kind: LlmKind) -> &'static str {
    match kind {
        LlmKind::Anthropic | LlmKind::AnthropicCompatible => "https://api.anthropic.com",
        LlmKind::OpenAi | LlmKind::OpenAiCompatible => "https://api.openai.com/v1",
    }
}

impl Settings {
    /// The effective settings: the config file's keys, overridden by what is stored.
    pub fn build(file: &FileConfig, stored: Option<&Value>) -> Self {
        let mut me = Settings::default();
        let empty = json!({});
        let st = stored.unwrap_or(&empty);
        let llm = st.get("llm").unwrap_or(&empty);
        let stt = st.get("stt").unwrap_or(&empty);
        let pick = |a: Option<String>, b: &Option<String>| {
            a.filter(|x| !x.is_empty())
                .or_else(|| b.clone().filter(|x| !x.trim().is_empty()))
                .unwrap_or_default()
        };
        me.llm.kind = LlmKind::parse(&pick(s(llm, "provider"), &file.provider));
        me.llm.base_url = pick(s(llm, "baseUrl"), &file.base_url);
        me.llm.model = pick(s(llm, "model"), &file.model);
        me.llm.api_key = Secret::new(pick(s(llm, "apiKey"), &file.api_key));
        let pl = st.get("posterLlm").unwrap_or(&empty);
        me.poster_llm.kind = s(pl, "provider").and_then(|p| LlmKind::parse(&p));
        me.poster_llm.base_url = s(pl, "baseUrl").unwrap_or_default();
        me.poster_llm.model = s(pl, "model").unwrap_or_default();
        me.poster_llm.api_key = Secret::new(s(pl, "apiKey").unwrap_or_default());
        me.stt.kind = SttKind::parse(&pick(s(stt, "provider"), &file.stt_provider));
        me.stt.base_url = pick(s(stt, "baseUrl"), &file.stt_base_url);
        me.stt.model = pick(s(stt, "model"), &file.stt_model);
        me.stt.api_key = Secret::new(pick(s(stt, "apiKey"), &file.stt_api_key));
        me.stt.language = pick(s(stt, "language"), &file.stt_language);
        let tts = st.get("tts").unwrap_or(&empty);
        me.tts.kind = TtsKind::parse(&pick(s(tts, "provider"), &file.tts_provider));
        me.tts.base_url = pick(s(tts, "baseUrl"), &file.tts_base_url);
        me.tts.model = pick(s(tts, "model"), &file.tts_model);
        me.tts.api_key = Secret::new(pick(s(tts, "apiKey"), &file.tts_api_key));
        me.tts.voice = pick(s(tts, "voice"), &file.tts_voice);
        me.tts.region = pick(s(tts, "region"), &file.tts_region);
        me.kill_switch = st
            .get("killSwitch")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        me.timeout_secs = st
            .get("timeoutSecs")
            .and_then(Value::as_u64)
            .or(file.timeout_secs)
            .unwrap_or(me.timeout_secs);
        me.stt_timeout_secs = st
            .get("sttTimeoutSecs")
            .and_then(Value::as_u64)
            .unwrap_or(me.stt_timeout_secs);
        me.retries = st
            .get("retries")
            .and_then(Value::as_u64)
            .map(|r| r as u32)
            .or(file.retries)
            .unwrap_or(me.retries);
        if let Some(f) = st.get("features").and_then(Value::as_object) {
            for ft in FEATURES {
                if let Some(b) = f.get(ft.as_str()).and_then(Value::as_bool) {
                    me.features[ft.idx()] = b;
                }
            }
        }
        if let Some(b) = st.get("budgets").and_then(Value::as_object) {
            for ft in FEATURES {
                match b.get(ft.as_str()) {
                    Some(Value::Null) => me.budgets[ft.idx()] = None,
                    Some(v) => {
                        if let Some(n) = v.as_u64() {
                            me.budgets[ft.idx()] = Some(n)
                        }
                    }
                    None => {}
                }
            }
        }
        match st.get("spendCapUsd") {
            Some(Value::Null) => me.spend_cap_usd = None,
            Some(v) => {
                if let Some(n) = v.as_f64() {
                    me.spend_cap_usd = Some(n)
                }
            }
            None => {}
        }
        if let Some(r) = st.get("reviewer") {
            me.reviewer_enabled = r
                .get("enabled")
                .and_then(Value::as_bool)
                .unwrap_or(me.reviewer_enabled);
            me.reviewer_threshold = r
                .get("threshold")
                .and_then(Value::as_f64)
                .unwrap_or(me.reviewer_threshold);
        }
        me.dubbing.cache_path = file
            .dubbing_cache_path
            .clone()
            .map(|p| p.trim().to_owned())
            .unwrap_or_default();
        if let Some(d) = st.get("dubbing") {
            let dub = &mut me.dubbing;
            if let Some(l) = d.get("languages").and_then(Value::as_array) {
                dub.languages = l
                    .iter()
                    .filter_map(Value::as_str)
                    .filter(|t| valid_lang_tag(t))
                    .map(crate::tts::normalise_lang)
                    .collect();
            }
            if let Some(v) = d.get("voices").and_then(Value::as_object) {
                dub.voices = v
                    .iter()
                    .filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_owned())))
                    .collect();
            }
            dub.voice_cloning = d
                .get("voiceCloning")
                .and_then(Value::as_bool)
                .unwrap_or(dub.voice_cloning);
            dub.lead_secs = d
                .get("leadSecs")
                .and_then(Value::as_u64)
                .unwrap_or(dub.lead_secs)
                .clamp(12, 90);
            if let Some(p) = d.get("preDub") {
                dub.pre_dub.enabled = p
                    .get("enabled")
                    .and_then(Value::as_bool)
                    .unwrap_or(dub.pre_dub.enabled);
                dub.pre_dub.popular_count = p
                    .get("popularCount")
                    .and_then(Value::as_u64)
                    .map(|n| n.min(500) as u32)
                    .unwrap_or(dub.pre_dub.popular_count);
                if let Some(sc) = p.get("schedule").and_then(Value::as_str) {
                    if valid_schedule(sc) {
                        dub.pre_dub.schedule = sc.to_owned();
                    }
                }
            }
            dub.first_seconds_on_demand = d
                .get("firstSecondsOnDemand")
                .and_then(Value::as_u64)
                .unwrap_or(dub.first_seconds_on_demand)
                .clamp(8, 120);
            dub.kids_profiles = d
                .get("kidsProfiles")
                .and_then(Value::as_bool)
                .unwrap_or(dub.kids_profiles);
            dub.cache_gb = d
                .get("cacheGb")
                .and_then(Value::as_u64)
                .unwrap_or(dub.cache_gb);
            if let Some(p) = d.get("cachePath").and_then(Value::as_str) {
                if !p.trim().is_empty() {
                    dub.cache_path = p.trim().to_owned();
                }
            }
            match d.get("budgetUsd") {
                Some(Value::Null) => dub.budget_usd = None,
                Some(v) => {
                    if let Some(n) = v.as_f64() {
                        dub.budget_usd = Some(n)
                    }
                }
                None => {}
            }
        }
        if let Some(a) = st.get("autoApply") {
            me.auto_apply = a.get("enabled").and_then(Value::as_bool).unwrap_or(false);
            me.auto_apply_threshold = a
                .get("threshold")
                .and_then(Value::as_f64)
                .unwrap_or(0.95)
                .clamp(0.5, 1.0);
        }
        me
    }

    pub fn llm_configured(&self) -> bool {
        llm_ready(&self.llm)
    }

    /// Whether posters have their own model and key.
    pub fn poster_llm_configured(&self) -> bool {
        llm_ready(&self.poster_llm)
    }

    /// The model generated posters use: their own when set up, else the main one.
    pub fn poster_llm_effective(&self) -> Option<&LlmSettings> {
        if self.poster_llm_configured() {
            Some(&self.poster_llm)
        } else if self.llm_configured() {
            Some(&self.llm)
        } else {
            None
        }
    }

    /// The key used for speech-to-text: its own, else the OpenAI LLM key when both are OpenAI.
    pub fn stt_key(&self) -> Secret {
        if self.stt.api_key.is_set() {
            self.stt.api_key.clone()
        } else if self.stt.kind == Some(SttKind::OpenAi) && self.llm.kind == Some(LlmKind::OpenAi) {
            self.llm.api_key.clone()
        } else {
            Secret::default()
        }
    }

    /// The key used for text-to-speech: its own, else the OpenAI LLM key when both are OpenAI.
    pub fn tts_key(&self) -> Secret {
        if self.tts.api_key.is_set() {
            self.tts.api_key.clone()
        } else if self.tts.kind == Some(TtsKind::OpenAi) && self.llm.kind == Some(LlmKind::OpenAi) {
            self.llm.api_key.clone()
        } else {
            Secret::default()
        }
    }

    pub fn tts_configured(&self) -> bool {
        match self.tts.kind {
            None => false,
            Some(TtsKind::OpenAi | TtsKind::ElevenLabs | TtsKind::Google) => {
                self.tts_key().is_set()
            }
            Some(TtsKind::Azure) => {
                self.tts_key().is_set()
                    && (!self.tts.region.is_empty() || !self.tts.base_url.is_empty())
            }
            Some(TtsKind::OpenAiCompatible | TtsKind::Piper) => !self.tts.base_url.is_empty(),
        }
    }

    /// The folder dubbed audio is kept in: `dub` inside the chosen path, else inside `ai_cache`.
    pub fn dub_cache_dir(&self, ai_cache: &std::path::Path) -> std::path::PathBuf {
        if self.dubbing.cache_path.is_empty() {
            ai_cache.join("dub")
        } else {
            std::path::Path::new(&self.dubbing.cache_path).join("dub")
        }
    }

    pub fn stt_configured(&self) -> bool {
        match self.stt.kind {
            None => false,
            Some(SttKind::OpenAi) => self.stt_key().is_set(),
            Some(_) => !self.stt.base_url.is_empty(),
        }
    }

    /// Feature switch as the admin set it (see also [`Settings::feature_on`]).
    pub fn feature_flag(&self, f: Feature) -> bool {
        self.features[f.idx()]
    }

    /// Whether a feature may run now: no kill switch, its toggle on, and what it needs set up.
    pub fn feature_on(&self, f: Feature) -> bool {
        if self.kill_switch || !self.features[f.idx()] {
            return false;
        }
        match f {
            Feature::Subtitles => self.stt_configured(),
            Feature::Posters => self.poster_llm_effective().is_some(),
            Feature::Dubbing => {
                self.stt_configured() && self.llm_configured() && self.tts_configured()
            }
            _ => self.llm_configured(),
        }
    }

    pub fn budget(&self, f: Feature) -> Option<u64> {
        self.budgets[f.idx()]
    }

    /// What the API shows. Keys appear only as `hasKey`.
    pub fn public(&self) -> Value {
        let mut features = Map::new();
        let mut budgets = Map::new();
        let mut available = Map::new();
        for f in FEATURES {
            features.insert(f.as_str().into(), json!(self.features[f.idx()]));
            budgets.insert(f.as_str().into(), json!(self.budgets[f.idx()]));
            available.insert(f.as_str().into(), json!(self.feature_on(f)));
        }
        json!({
            "killSwitch": self.kill_switch,
            "configured": self.llm_configured(),
            "sttConfigured": self.stt_configured(),
            "ttsConfigured": self.tts_configured(),
            "llm": {
                "provider": self.llm.kind.map(LlmKind::as_str),
                "baseUrl": self.llm.base_url,
                "model": self.llm.model,
                "hasKey": self.llm.api_key.is_set(),
            },
            "stt": {
                "provider": self.stt.kind.map(SttKind::as_str),
                "baseUrl": self.stt.base_url,
                "model": self.stt.model,
                "hasKey": self.stt_key().is_set(),
                "language": self.stt.language,
            },
            "tts": {
                "provider": self.tts.kind.map(TtsKind::as_str),
                "baseUrl": self.tts.base_url,
                "model": self.tts.model,
                "hasKey": self.tts_key().is_set(),
                "voice": self.tts.voice,
                "region": self.tts.region,
            },
            "dubbing": {
                "enabled": self.features[Feature::Dubbing.idx()],
                "languages": self.dubbing.languages,
                "knownLanguages": DUB_LANGUAGES.iter().map(|(c, n)| json!({"code": c, "name": n})).collect::<Vec<_>>(),
                "voices": self.dubbing.voices,
                "voiceCloning": self.dubbing.voice_cloning,
                "leadSecs": self.dubbing.lead_secs,
                "preDub": {
                    "enabled": self.dubbing.pre_dub.enabled,
                    "popularCount": self.dubbing.pre_dub.popular_count,
                    "schedule": self.dubbing.pre_dub.schedule,
                },
                "firstSecondsOnDemand": self.dubbing.first_seconds_on_demand,
                "kidsProfiles": self.dubbing.kids_profiles,
                "cacheGb": self.dubbing.cache_gb,
                "cachePath": self.dubbing.cache_path,
                "budgetUsd": self.dubbing.budget_usd,
            },
            "posterLlm": {
                "provider": self.poster_llm.kind.map(LlmKind::as_str),
                "baseUrl": self.poster_llm.base_url,
                "model": self.poster_llm.model,
                "hasKey": self.poster_llm.api_key.is_set(),
                "configured": self.poster_llm_configured(),
            },
            "timeoutSecs": self.timeout_secs,
            "sttTimeoutSecs": self.stt_timeout_secs,
            "retries": self.retries,
            "features": features,
            "budgets": budgets,
            "available": available,
            "autoApply": { "enabled": self.auto_apply, "threshold": self.auto_apply_threshold },
            "spendCapUsd": self.spend_cap_usd,
            "reviewer": { "enabled": self.reviewer_enabled, "threshold": self.reviewer_threshold },
        })
    }
}

fn check_url(v: &str) -> Result<(), String> {
    if v.is_empty()
        || ((v.starts_with("http://") || v.starts_with("https://"))
            && v.len() < 300
            && !v.contains(char::is_whitespace))
    {
        Ok(())
    } else {
        Err("base URL must start with http:// or https://".into())
    }
}

fn section(stored: &mut Map<String, Value>, name: &str) -> Map<String, Value> {
    stored
        .get(name)
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default()
}

/// Apply an admin's update to the stored settings value. Only known keys are read; an
/// `apiKey` that is absent or empty keeps the saved key, `clearKey: true` removes it.
/// Returns the new stored value or a message naming what is wrong.
pub fn apply_update(stored: Option<&Value>, body: &Value) -> Result<Value, String> {
    let mut out: Map<String, Value> = stored
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let b = body.as_object().ok_or("the body must be a JSON object")?;
    if let Some(v) = b.get("killSwitch") {
        out.insert(
            "killSwitch".into(),
            json!(v.as_bool().ok_or("killSwitch must be true or false")?),
        );
    }
    for (name, kinds) in [
        (
            "llm",
            &[
                "anthropic",
                "openai",
                "openai-compatible",
                "anthropic-compatible",
            ][..],
        ),
        (
            "posterLlm",
            &[
                "anthropic",
                "openai",
                "openai-compatible",
                "anthropic-compatible",
            ][..],
        ),
        ("stt", &["openai", "openai-compatible", "whisper-cpp"][..]),
        ("tts", &TTS_KINDS[..]),
    ] {
        let Some(sec) = b.get(name) else { continue };
        let sec = sec
            .as_object()
            .ok_or_else(|| format!("{name} must be an object"))?;
        let mut cur = section(&mut out, name);
        if let Some(v) = sec.get("provider") {
            let p = v.as_str().ok_or("provider must be text")?;
            if !p.is_empty() && !kinds.contains(&p) {
                return Err(format!(
                    "{name} provider must be one of {}",
                    kinds.join(", ")
                ));
            }
            cur.insert("provider".into(), json!(p));
        }
        if let Some(v) = sec.get("baseUrl") {
            let u = v
                .as_str()
                .ok_or("baseUrl must be text")?
                .trim()
                .trim_end_matches('/');
            check_url(u)?;
            cur.insert("baseUrl".into(), json!(u));
        }
        for k in ["model", "language", "voice", "region"] {
            if matches!(k, "voice" | "region") && name != "tts" {
                continue;
            }
            if let Some(v) = sec.get(k) {
                let t = v
                    .as_str()
                    .ok_or_else(|| format!("{k} must be text"))?
                    .trim();
                if t.len() > 120 {
                    return Err(format!("{k} is too long"));
                }
                cur.insert(k.into(), json!(t));
            }
        }
        if sec
            .get("clearKey")
            .and_then(Value::as_bool)
            .unwrap_or(false)
        {
            cur.remove("apiKey");
        } else if let Some(k) = sec
            .get("apiKey")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|k| !k.is_empty())
        {
            if k.len() > 500 || k.contains(char::is_whitespace) {
                return Err("that does not look like an API key".into());
            }
            cur.insert("apiKey".into(), json!(k));
        }
        out.insert(name.into(), Value::Object(cur));
    }
    if let Some(d) = b.get("dubbing") {
        let d = d.as_object().ok_or("dubbing must be an object")?;
        let mut cur = section(&mut out, "dubbing");
        if let Some(v) = d.get("enabled") {
            let on = v.as_bool().ok_or("dubbing.enabled must be true or false")?;
            let mut f = section(&mut out, "features");
            f.insert("dubbing".into(), json!(on));
            out.insert("features".into(), Value::Object(f));
        }
        if let Some(v) = d.get("languages") {
            let l = v.as_array().ok_or("dubbing.languages must be a list")?;
            let mut tags: Vec<String> = vec![];
            for t in l {
                let t = t.as_str().ok_or("dubbing.languages must be text")?.trim();
                if !valid_lang_tag(t) {
                    return Err(format!("{t} is not a language code such as es or ar-EG"));
                }
                let t = crate::tts::normalise_lang(t);
                if !tags.contains(&t) {
                    tags.push(t);
                }
            }
            if tags.len() > 80 {
                return Err("dubbing.languages has too many entries".into());
            }
            cur.insert("languages".into(), json!(tags));
        }
        if let Some(v) = d.get("voices") {
            let m = v.as_object().ok_or("dubbing.voices must be an object")?;
            let mut voices = Map::new();
            for (k, v) in m {
                if !valid_lang_tag(k) {
                    return Err(format!("{k} is not a language code such as es or ar-EG"));
                }
                let t = v.as_str().ok_or("a voice must be text")?.trim();
                if t.len() > 120 {
                    return Err("a voice name is too long".into());
                }
                if !t.is_empty() {
                    voices.insert(crate::tts::normalise_lang(k), json!(t));
                }
            }
            cur.insert("voices".into(), Value::Object(voices));
        }
        for k in ["voiceCloning", "kidsProfiles"] {
            if let Some(v) = d.get(k) {
                cur.insert(
                    k.into(),
                    json!(v
                        .as_bool()
                        .ok_or_else(|| format!("dubbing.{k} must be true or false"))?),
                );
            }
        }
        for (k, lo, hi) in [
            ("leadSecs", 12u64, 90u64),
            ("firstSecondsOnDemand", 8, 120),
            ("cacheGb", 1, 100_000),
        ] {
            if let Some(v) = d.get(k) {
                let n = v
                    .as_u64()
                    .ok_or_else(|| format!("dubbing.{k} must be a whole number"))?;
                if !(lo..=hi).contains(&n) {
                    return Err(format!("dubbing.{k} must be between {lo} and {hi}"));
                }
                cur.insert(k.into(), json!(n));
            }
        }
        if let Some(v) = d.get("cachePath") {
            let p = v.as_str().ok_or("dubbing.cachePath must be text")?.trim();
            if p.len() > 300 || p.contains("..") || p.contains('\0') {
                return Err("dubbing.cachePath is not a usable folder".into());
            }
            if !p.is_empty() && !p.starts_with('/') && !p.contains(":\\") {
                return Err("dubbing.cachePath must be a full path".into());
            }
            cur.insert("cachePath".into(), json!(p));
        }
        if let Some(v) = d.get("budgetUsd") {
            match v {
                Value::Null => cur.insert("budgetUsd".into(), Value::Null),
                v => {
                    let n = v
                        .as_f64()
                        .filter(|n| n.is_finite() && (0.0..=1_000_000.0).contains(n))
                        .ok_or(
                            "dubbing.budgetUsd must be an amount of dollars, or null for no limit",
                        )?;
                    cur.insert("budgetUsd".into(), json!((n * 100.0).round() / 100.0))
                }
            };
        }
        if let Some(p) = d.get("preDub") {
            let p = p.as_object().ok_or("dubbing.preDub must be an object")?;
            let mut pd = cur
                .get("preDub")
                .and_then(Value::as_object)
                .cloned()
                .unwrap_or_default();
            if let Some(v) = p.get("enabled") {
                pd.insert(
                    "enabled".into(),
                    json!(v
                        .as_bool()
                        .ok_or("dubbing.preDub.enabled must be true or false")?),
                );
            }
            if let Some(v) = p.get("popularCount") {
                let n = v
                    .as_u64()
                    .filter(|n| *n <= 500)
                    .ok_or("dubbing.preDub.popularCount must be between 0 and 500")?;
                pd.insert("popularCount".into(), json!(n));
            }
            if let Some(v) = p.get("schedule") {
                let t = v
                    .as_str()
                    .ok_or("dubbing.preDub.schedule must be text")?
                    .trim();
                if !valid_schedule(t) {
                    return Err(
                        "dubbing.preDub.schedule must look like 02:00-06:00, or be anytime".into(),
                    );
                }
                pd.insert("schedule".into(), json!(t));
            }
            cur.insert("preDub".into(), Value::Object(pd));
        }
        out.insert("dubbing".into(), Value::Object(cur));
    }
    for (k, lo, hi) in [
        ("timeoutSecs", 5u64, 600u64),
        ("sttTimeoutSecs", 10, 1800),
        ("retries", 0, 6),
    ] {
        if let Some(v) = b.get(k) {
            let n = v
                .as_u64()
                .ok_or_else(|| format!("{k} must be a whole number"))?;
            if !(lo..=hi).contains(&n) {
                return Err(format!("{k} must be between {lo} and {hi}"));
            }
            out.insert(k.into(), json!(n));
        }
    }
    if let Some(f) = b.get("features") {
        let f = f.as_object().ok_or("features must be an object")?;
        let mut cur = section(&mut out, "features");
        for (k, v) in f {
            let ft = Feature::parse(k).ok_or_else(|| format!("unknown feature {k}"))?;
            cur.insert(
                ft.as_str().into(),
                json!(v
                    .as_bool()
                    .ok_or_else(|| format!("features.{k} must be true or false"))?),
            );
        }
        out.insert("features".into(), Value::Object(cur));
    }
    if let Some(f) = b.get("budgets") {
        let f = f.as_object().ok_or("budgets must be an object")?;
        let mut cur = section(&mut out, "budgets");
        for (k, v) in f {
            let ft = Feature::parse(k).ok_or_else(|| format!("unknown feature {k}"))?;
            match v {
                Value::Null => cur.insert(ft.as_str().into(), Value::Null),
                v => cur.insert(
                    ft.as_str().into(),
                    json!(v
                        .as_u64()
                        .ok_or_else(|| format!("budgets.{k} must be a whole number or null"))?),
                ),
            };
        }
        out.insert("budgets".into(), Value::Object(cur));
    }
    if let Some(v) = b.get("spendCapUsd") {
        match v {
            Value::Null => out.insert("spendCapUsd".into(), Value::Null),
            v => {
                let n = v
                    .as_f64()
                    .filter(|n| n.is_finite() && (0.0..=1_000_000.0).contains(n))
                    .ok_or("spendCapUsd must be an amount of dollars, or null for no cap")?;
                out.insert(
                    "spendCapUsd".into(),
                    json!((n * 1_000_000.0).round() / 1_000_000.0),
                )
            }
        };
    }
    if let Some(r) = b.get("reviewer") {
        let r = r.as_object().ok_or("reviewer must be an object")?;
        let mut cur = section(&mut out, "reviewer");
        if let Some(v) = r.get("enabled") {
            cur.insert(
                "enabled".into(),
                json!(v
                    .as_bool()
                    .ok_or("reviewer.enabled must be true or false")?),
            );
        }
        if let Some(v) = r.get("threshold") {
            let t = v.as_f64().ok_or("reviewer.threshold must be a number")?;
            if !(0.5..=1.0).contains(&t) {
                return Err("reviewer.threshold must be between 0.5 and 1".into());
            }
            cur.insert("threshold".into(), json!(t));
        }
        out.insert("reviewer".into(), Value::Object(cur));
    }
    if let Some(a) = b.get("autoApply") {
        let a = a.as_object().ok_or("autoApply must be an object")?;
        let mut cur = section(&mut out, "autoApply");
        if let Some(v) = a.get("enabled") {
            cur.insert(
                "enabled".into(),
                json!(v
                    .as_bool()
                    .ok_or("autoApply.enabled must be true or false")?),
            );
        }
        if let Some(v) = a.get("threshold") {
            let t = v.as_f64().ok_or("autoApply.threshold must be a number")?;
            if !(0.5..=1.0).contains(&t) {
                return Err("autoApply.threshold must be between 0.5 and 1".into());
            }
            cur.insert("threshold".into(), json!(t));
        }
        out.insert("autoApply".into(), Value::Object(cur));
    }
    Ok(Value::Object(out))
}

/// Usage of one feature in one month.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Usage {
    pub input_tokens: i64,
    pub output_tokens: i64,
    pub audio_seconds: i64,
    pub requests: i64,
}

impl Usage {
    /// What is counted against a feature's budget: tokens, or minutes of audio for subtitles.
    pub fn counted(&self, f: Feature) -> u64 {
        match f {
            Feature::Subtitles | Feature::Dubbing => (self.audio_seconds / 60).max(0) as u64,
            _ => (self.input_tokens + self.output_tokens).max(0) as u64,
        }
    }
}

pub type UsageMap = HashMap<String, Usage>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_runs_until_configured() {
        let s = Settings::build(&FileConfig::default(), None);
        assert!(!s.llm_configured() && !s.stt_configured());
        assert!(FEATURES.iter().all(|f| !s.feature_on(*f)));
    }

    #[test]
    fn update_keeps_key_and_never_shows_it() {
        let v = apply_update(None, &json!({"llm": {"provider": "anthropic", "model": "claude-sonnet-4-5", "apiKey": "sk-ant-secret"}, "features": {"search": true}})).unwrap();
        let v2 = apply_update(Some(&v), &json!({"llm": {"model": "other"}})).unwrap();
        let s = Settings::build(&FileConfig::default(), Some(&v2));
        assert_eq!(s.llm.model, "other");
        assert_eq!(s.llm.api_key.expose(), "sk-ant-secret");
        assert!(s.feature_on(Feature::Search) && !s.feature_on(Feature::Recap));
        let public = s.public().to_string();
        assert!(
            !public.contains("sk-ant-secret") && public.contains("\"hasKey\":true"),
            "{public}"
        );
        assert!(!format!("{s:?}").contains("sk-ant-secret"));
        let cleared = apply_update(Some(&v2), &json!({"llm": {"clearKey": true}})).unwrap();
        assert!(!Settings::build(&FileConfig::default(), Some(&cleared))
            .llm
            .api_key
            .is_set());
    }

    #[test]
    fn update_validates() {
        assert!(apply_update(None, &json!({"llm": {"provider": "bard"}})).is_err());
        assert!(apply_update(None, &json!({"llm": {"baseUrl": "ftp://x"}})).is_err());
        assert!(apply_update(None, &json!({"retries": 99})).is_err());
        assert!(apply_update(None, &json!({"features": {"magic": true}})).is_err());
        assert!(apply_update(None, &json!({"autoApply": {"threshold": 0.1}})).is_err());
        assert!(apply_update(None, &json!({"budgets": {"search": null, "recap": 10}})).is_ok());
    }

    #[test]
    fn kill_switch_and_file_config() {
        let file = FileConfig {
            provider: Some("openai-compatible".into()),
            base_url: Some("http://localhost:1234/v1".into()),
            model: Some("qwen".into()),
            ..Default::default()
        };
        let stored = json!({"features": {"search": true}});
        let mut s = Settings::build(&file, Some(&stored));
        assert!(
            s.feature_on(Feature::Search),
            "keyless local endpoint is enough"
        );
        s.kill_switch = true;
        assert!(!s.feature_on(Feature::Search));
    }

    fn dub_ready() -> Value {
        json!({
            "llm": {"provider": "openai-compatible", "baseUrl": "http://x/v1", "model": "m"},
            "stt": {"provider": "whisper-cpp", "baseUrl": "http://x"},
            "tts": {"provider": "openai-compatible", "baseUrl": "http://x/v1", "apiKey": "tts-secret"},
        })
    }

    #[test]
    fn dubbing_is_off_by_default_and_needs_all_three_models() {
        let s = Settings::build(&FileConfig::default(), None);
        assert!(!s.feature_flag(Feature::Dubbing));
        assert!(!s.dubbing.voice_cloning && !s.dubbing.pre_dub.enabled);
        assert_eq!(
            (s.dubbing.cache_gb, s.dubbing.first_seconds_on_demand),
            (20, 30)
        );
        assert_eq!(s.dubbing.budget_usd, Some(50.0));
        assert_eq!(s.budget(Feature::Dubbing), None);
        // everything set up but the admin switch still off
        let v = apply_update(None, &dub_ready()).unwrap();
        let s = Settings::build(&FileConfig::default(), Some(&v));
        assert!(s.tts_configured() && !s.feature_on(Feature::Dubbing));
        // switch on through `dubbing.enabled`
        let v = apply_update(Some(&v), &json!({"dubbing": {"enabled": true}})).unwrap();
        let s = Settings::build(&FileConfig::default(), Some(&v));
        assert!(s.feature_on(Feature::Dubbing));
        assert_eq!(s.public()["dubbing"]["enabled"], true);
        assert_eq!(s.public()["available"]["dubbing"], true);
        // without text-to-speech it cannot run
        let v = apply_update(Some(&v), &json!({"tts": {"provider": ""}})).unwrap();
        assert!(!Settings::build(&FileConfig::default(), Some(&v)).feature_on(Feature::Dubbing));
        // without speech-to-text neither
        let mut ready = dub_ready();
        ready["stt"] = json!({"provider": ""});
        ready["dubbing"] = json!({"enabled": true});
        let v = apply_update(None, &ready).unwrap();
        assert!(!Settings::build(&FileConfig::default(), Some(&v)).feature_on(Feature::Dubbing));
    }

    #[test]
    fn dubbing_settings_validate_and_round_trip() {
        let v = apply_update(
            None,
            &json!({"dubbing": {
            "languages": ["ar_eg", "es", "es"], "voices": {"ar-eg": "ar-EG-SalmaNeural"},
            "voiceCloning": true, "leadSecs": 40, "firstSecondsOnDemand": 20, "kidsProfiles": true,
            "cacheGb": 200, "cachePath": "/data/dubbing", "budgetUsd": 12.5,
            "preDub": {"enabled": true, "popularCount": 10, "schedule": "23:00-05:30"}}}),
        )
        .unwrap();
        let s = Settings::build(&FileConfig::default(), Some(&v));
        assert_eq!(s.dubbing.languages, ["ar-EG", "es"]);
        assert_eq!(s.dubbing.voice_for("ar-EG"), Some("ar-EG-SalmaNeural"));
        assert_eq!(s.dubbing.voice_for("es"), None);
        assert!(s.dubbing.voice_cloning && s.dubbing.kids_profiles && s.dubbing.pre_dub.enabled);
        assert_eq!((s.dubbing.lead_secs, s.dubbing.cache_gb), (40, 200));
        assert_eq!(s.dubbing.budget_usd, Some(12.5));
        assert_eq!(
            s.dub_cache_dir(std::path::Path::new("/c/ai")),
            std::path::PathBuf::from("/data/dubbing/dub")
        );
        // partial updates keep the rest
        let v2 = apply_update(
            Some(&v),
            &json!({"dubbing": {"preDub": {"popularCount": 5}}}),
        )
        .unwrap();
        let s2 = Settings::build(&FileConfig::default(), Some(&v2));
        assert_eq!(s2.dubbing.pre_dub.schedule, "23:00-05:30");
        assert_eq!(s2.dubbing.pre_dub.popular_count, 5);
        assert_eq!(s2.dubbing.languages, ["ar-EG", "es"]);
        let off = apply_update(Some(&v2), &json!({"dubbing": {"budgetUsd": null}})).unwrap();
        assert_eq!(
            Settings::build(&FileConfig::default(), Some(&off))
                .dubbing
                .budget_usd,
            None
        );
        for bad in [
            json!({"dubbing": {"languages": ["not a language"]}}),
            json!({"dubbing": {"leadSecs": 1}}),
            json!({"dubbing": {"cacheGb": 0}}),
            json!({"dubbing": {"cachePath": "../x"}}),
            json!({"dubbing": {"cachePath": "relative/dir"}}),
            json!({"dubbing": {"preDub": {"schedule": "late"}}}),
            json!({"dubbing": {"voiceCloning": "yes"}}),
            json!({"tts": {"provider": "robot"}}),
        ] {
            assert!(apply_update(None, &bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn tts_keys_never_show_and_each_kind_needs_its_own_things() {
        let v = apply_update(None, &dub_ready()).unwrap();
        let s = Settings::build(&FileConfig::default(), Some(&v));
        let shown = s.public().to_string();
        assert!(
            !shown.contains("tts-secret") && shown.contains("\"hasKey\":true"),
            "{shown}"
        );
        assert!(!format!("{s:?}").contains("tts-secret"));
        let cfg = |body: Value| {
            Settings::build(
                &FileConfig::default(),
                Some(&apply_update(None, &body).unwrap()),
            )
            .tts_configured()
        };
        assert!(!cfg(json!({"tts": {"provider": "elevenlabs"}})));
        assert!(cfg(
            json!({"tts": {"provider": "elevenlabs", "apiKey": "k"}})
        ));
        assert!(!cfg(json!({"tts": {"provider": "azure", "apiKey": "k"}})));
        assert!(cfg(
            json!({"tts": {"provider": "azure", "apiKey": "k", "region": "westeurope"}})
        ));
        assert!(!cfg(json!({"tts": {"provider": "piper"}})));
        assert!(cfg(
            json!({"tts": {"provider": "piper", "baseUrl": "http://localhost:5000"}})
        ));
        // OpenAI text-to-speech may use the OpenAI language-model key
        assert!(cfg(
            json!({"llm": {"provider": "openai", "apiKey": "k", "model": "m"}, "tts": {"provider": "openai"}})
        ));
    }

    #[test]
    fn secret_formats_hide() {
        let k = Secret::new("abc123");
        assert_eq!(format!("{k:?} {k}"), "Secret(****) ****");
        assert_eq!(k.redact("bad key abc123 here"), "bad key [redacted] here");
    }
}
