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

## Cost control

Monthly budgets per feature: audio minutes for subtitles, tokens for the rest. A feature over budget falls back to the plain behaviour. The kill switch stops every call at once.
