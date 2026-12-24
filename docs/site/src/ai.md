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
| ElevenLabs | API key | Multilingual voices; also clones voices from a sample (see Voice cloning below). |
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
- **Voice cloning** (off by default; see below). Cloning a voice needs the speaker's consent and may be restricted by law and by the provider's terms; check before switching it on.
- **Ready ahead**: how many seconds ahead of the viewer the dub is kept (default 30), and how many seconds are made first when someone starts a dub that does not exist yet (default 30).
- **Pre-dub** (off by default; see below): keep the most played titles dubbed ahead of time, within a time window you choose (default 02:00-06:00) and within the budget.
- **Children's profiles**: whether they may use dubbing.
- **Cache**: dubbed audio is kept so the next viewer gets it at once. The size limit defaults to 20 GB; point it at a larger volume with the cache path (`dubbing_cache_path` in the `[ai]` table, or the admin field). **Purge cache** deletes everything at once.

### Pre-dubbing popular titles

With **Dub popular titles ahead of time** on, the `AI pre-dubbing` task (see Admin, Tasks) takes the titles played most in the last 30 days (films and episodes; *How many titles* of them, default 20) and dubs each into every language on your list that has a voice, so that the first person to ask for it gets the dub at once. It makes the same cache a viewer's dub uses: speech-to-text transcripts, translations and speech; the final audio is mixed when someone plays, which is cheap. Because each title is dubbed into every language that has a voice, the cost is titles x languages: start with a few of each and watch the budget meter.

- It only starts **inside the time window** (server time, for example `02:00-06:00`, which may cross midnight, or `anytime`).
- It **gives way to people**: it does nothing while anyone is playing anything, drops the title it is working on within a couple of seconds of someone pressing Play, and tries again a minute later.
- It **never spends the last fifth of the monthly dubbing budget**: it stops at 80 %, and the rest is for viewers (when dubbing has no budget of its own, the overall spending cap counts the same way). The next month it carries on.
- It is **resumable**: every step is cached, so a run that was cut off (a viewer, the window closing, a restart) carries on where it stopped, and a title that is complete is skipped. Anything that leaves the cache (the size limit, a purge) makes the title a candidate again.
- The admin screen shows a line with what it is doing, and how many dubs are ready ahead of time.

For titles that are not pre-dubbed, a profile with a dub language gets the first seconds made **when it presses Play**, before it picks the audio track (*First seconds made at once*, default 30), so picking the track starts quickly. Profiles without a dub language cost nothing. The work for such a play goes on only while the viewer asks for the dub.

### Voice cloning

Off by default (**Let dubs sound like the original actors**). When on, and the text-to-speech provider can do it, the dub speaks a film's lines in a voice made from the film's own audio instead of the voice you chose:

- **ElevenLabs**: instant voice cloning (`POST /v1/voices/add`).
- **A local model behind an OpenAI-compatible server** that offers custom voices (`POST /audio/voices` with `name` and `audio_sample`, answering `{"id": ...}`, and `DELETE /audio/voices/{id}`). The id is then used as the `voice` of `/audio/speech`. Check your server's licence: XTTS-v2 is for non-commercial use only. Other providers (OpenAI, Azure, Google, Piper) do not clone; they keep speaking the chosen voice.

What is built, and what is approximate:

- **Speakers are told apart by pitch only.** Each line of dialogue is measured and put into a low band (below about 165 Hz, most men) or a high band (most women and children). Each band of a film is one speaker cluster with **one cloned voice**. Two men in a film share a voice, and a deep-voiced woman may land in the low band. There is no per-actor voice and no neural speaker embedding yet.
- The voice is made from the film's own clean speech of that band: lines of at least 1.2 seconds, up to 30 seconds in all, as soon as 8 seconds of it have been heard. Lines before that (usually the first minute) are spoken in the ordinary voice. The samples are deleted once the voice exists.
- The voice is kept with the film's audio (not per language: the model carries it into the language), so the next language or viewer does not make it again. It counts against the provider's voice limit (ElevenLabs plans have one).
- **Purging the cache deletes the cloned voices at the provider** as well as the files. The admin screen shows how many exist.
- The admin screen carries the consent and licence warning. Cloning a person's voice needs their consent, and the samples are sent to the provider.

### How a dub is made while someone watches

A person turns dubbing on for their profile (a language, and whether the original sound stays quietly underneath or only the voices play). When they start something, the picture and sound play as usual and the dub appears as an extra audio track in the player, next to "Original".

Behind it, one pipeline per film, audio track, language and voice does the work in pieces of about eight seconds: it listens (speech to text), writes short speakable lines in the language (the language model sees the last few lines for context, and the Egyptian setting asks for colloquial Egyptian Arabic), speaks each line (text to speech, kept by language, voice and words, so a repeated line costs nothing), plays it a little faster if it needs to fit (at most 1.25 times, 1.5 at the very most, otherwise it is cut short with a fade), places it where the original line was said, mixes it, and cuts it into AAC segments. Two versions are made on request: with the original quietly under the voices (`duck`), and voices only (`voice`).

- The dub stays **30 seconds ahead** of the viewer (the *Ready ahead* setting, between 12 and 90). A seek drops the work for the old place; a pause stops new work; a viewer who has sent nothing for a minute is let go. Everyone watching the same film in the same language and voice shares the work.
- **Late or unavailable audio is never silence**: a stretch that is not ready 3 seconds after the player asks for it, or that nobody could dub (nothing said, or the budget used up), plays the original sound.
- **Budget**: before every step the monthly dubbing budget and the overall spending cap are checked. When one is used up the dub stops, the player carries on in the original sound, and the status says so. What was already made still plays, and costs nothing.
- **Cache**: speech-to-text transcripts, translated lines, speech and finished audio are kept in the dub cache folder. When it is over its size, the least recently used files go first: finished audio, then speech, then translations, then transcripts (the costliest to redo).
- **Children's profiles** (profiles with a rating limit) get dubbing only when the setting allows it.

Players list the dub from the stream's playlist, so no extra request is needed to see it; the apps' own "Dub into..." picker comes later. A person's dub language and mix are in `PUT /preferences` (`dubLanguage`, `dubMix`), described in the API reference.
