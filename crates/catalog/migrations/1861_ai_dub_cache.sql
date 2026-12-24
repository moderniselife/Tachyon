-- AI dubbing keeps what it makes (chunk transcripts, translations, speech, finished audio
-- segments) as files in the dub cache folder. This index says what is there and when it was
-- last used, so the oldest can be removed when the cache passes its limit, and so the admin
-- "Purge cache" button knows what to count.
CREATE TABLE ai_dub_chunks (
    -- one dub of one audio track: a hash of (file, track, language, voice)
    key          TEXT        NOT NULL,
    -- stt | tx | tts | seg
    kind         TEXT        NOT NULL,
    idx          INT         NOT NULL,
    -- relative to the dub cache folder
    path         TEXT        NOT NULL,
    bytes        BIGINT      NOT NULL DEFAULT 0,
    created_at   TIMESTAMPTZ NOT NULL DEFAULT now(),
    last_used_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (key, kind, idx)
);
CREATE INDEX ai_dub_chunks_oldest ON ai_dub_chunks (last_used_at);
