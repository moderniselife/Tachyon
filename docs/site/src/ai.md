# AI features

Optional, off by default, and you bring your own model. Nothing is sent anywhere until an admin picks a provider and switches a feature on.

## Set up

Open **Admin, AI**. Choose a provider:

- Anthropic, OpenAI, or anything that speaks one of those APIs by `base_url` (Ollama, LM Studio, vLLM, OpenRouter, a gateway).
- For speech to text: an OpenAI-compatible `/v1/audio/transcriptions` endpoint or a whisper.cpp server.

Press **Test**, then switch features on. The same keys can come from an `[ai]` table in `tachyon.toml` (see [Configuration](configuration.html)); the admin page wins. The API key is stored on the server only: no route returns it.

## Features

| Feature | What it does |
| --- | --- |
| Subtitles | Transcribes a file's audio when it has no track in the viewer's language. |
| Translation | Translates an existing subtitle track. |
| Organise | Finds unmatched or misfiled files and proposes where they belong. Nothing is applied until an admin accepts, unless auto-apply is on (off by default, threshold 0.95). Everything can be undone and is in the audit log. |
| Search | Turns a sentence such as "90s sci-fi under two hours" into library rules. A bad answer falls back to plain title search. |
| Recap | A short "previously on" for an episode. |
| Dubbing | Speaks a title in another language: speech to text, translation, then text to speech (see below). Off until you set up all three and switch it on. |

## Cost control

Monthly budgets per feature: audio minutes for subtitles, tokens for the rest. A feature over budget falls back to the plain behaviour. The kill switch stops every call at once.

## Dubbing: the text-to-speech setup

Dubbing needs three models: speech to text (to hear the original), a language model (to translate) and **text to speech** (to speak the result). Each can be a cloud service or something you run yourself. Under **Admin, AI, Text to speech** choose a provider and press **Say a test phrase** to hear it before you save.

| Provider | Needs | Notes |
| --- | --- | --- |
| OpenAI | API key | `tts-1`, `tts-1-hd`, `gpt-4o-mini-tts`; a fixed set of voices. |
| OpenAI-compatible endpoint | base URL (key if it wants one) | The `/v1/audio/speech` shape: OpenRouter-style gateways, Kokoro-FastAPI, LocalAI, openedai-speech, or a separate machine on your network that copies the OpenAI API. |
| ElevenLabs | API key | Multilingual voices; the only provider that can clone a voice. |
| Azure Speech | key and region (or base URL) | Has Egyptian Arabic (`ar-EG`) neural voices and many other dialects. |
| Google Cloud | API key | Standard, WaveNet, Neural2 and Chirp voices. |
| Piper | base URL of its HTTP server | Small, fast, runs on a CPU; many languages. |

Addresses and keys live only in the admin settings on your server. Nothing about your network belongs in a config file you share.

### Choosing a model to run yourself

For a home server with a mid-range graphics card (for example an 8 GB RTX 3070 Ti) the practical choices are:

- **Kokoro-82M**, run with [Kokoro-FastAPI](https://github.com/remsky/Kokoro-FastAPI) (a Docker image with GPU support that speaks the OpenAI API, so choose *OpenAI-compatible endpoint* and the model `kokoro`). Apache-2.0 licence, very small (well under 1 GB of GPU memory, many times faster than real time), a few dozen distinct voices, and natural pacing and pauses for its size. Its languages are English (US and UK), Spanish, French, Hindi, Italian, Brazilian Portuguese, Japanese and Mandarin. It has no Arabic and no German. This is the recommended default for those languages.
- **Piper**, for the languages Kokoro does not cover (Arabic, German, Dutch, Turkish and many more). Free to use, runs fast on the CPU, each language has one to a few voices. It sounds plainer than Kokoro, with less expressive pauses. Run its HTTP server (`python -m piper.http_server`) and choose *Piper*. Its Arabic voice is a Jordanian one, not Egyptian.
- **Chatterbox Multilingual** (MIT) or **XTTS-v2** if you want voices cloned from the original actors, behind any OpenAI-compatible wrapper. Both cover Arabic and fit in 8 GB. XTTS-v2 is licensed for non-commercial use only. Quality in each language varies; check a few phrases with the test button.

For Egyptian Arabic in particular, a cloud voice is the safest start (Azure's `ar-EG` voices, or ElevenLabs); the local models above produce standard or Gulf/Levantine-flavoured Arabic.

### Settings

All under **Admin, AI, Dubbing**:

- **Switch** (off by default) and the **monthly budget** for dubbing, in dollars (default $50). Dubbing also counts toward the overall monthly spending cap. Local models cost nothing; cloud speech is priced per minute (speech to text) or per character (text to speech).
- **Languages** people can dub into, with a voice for each. Dialects such as `ar-EG` are languages in their own right. How good a dub is in a language nobody has checked is not guaranteed.
- **Voice cloning** (off by default). Only ElevenLabs does it as a service. Cloning a voice needs the speaker's consent and may be restricted by law and by the provider's terms; check before switching it on.
- **Ready ahead**: how many seconds ahead of the viewer the dub is kept (default 30), and how many seconds are made first when someone starts a dub that does not exist yet (default 30).
- **Pre-dub**: keep the most played titles dubbed ahead of time, within a time window you choose (default 02:00-06:00) and within the budget.
- **Children's profiles**: whether they may use dubbing.
- **Cache**: dubbed audio is kept so the next viewer gets it at once. The size limit defaults to 20 GB; point it at a larger volume with the cache path (`dubbing_cache_path` in the `[ai]` table, or the admin field). **Purge cache** deletes everything at once.
