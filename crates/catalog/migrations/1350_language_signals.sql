-- Language hiding, round two: which cheap signal decided a title's verdict (so the admin list and
-- a debugging session can see why), why a title is still undecided, and the automatic
-- "request the English version" bookkeeping.
--
-- titles (movies and episodes):
--   lang_source  the signal that decided: audio (probed tracks), release (a tag in the file or
--                folder name), folder (kdrama/, cdrama/ ...), tmdb (original language), country
--                (TMDB origin country), season / show (inferred from the other episodes)
--   lang_reason  only while lang_unknown: noSignal, unlabelledTracks, multiUnproven,
--                dubbedUnnamed or mixedLanguages
-- media_requests:
--   want_audio   audio language the fulfilment must find ('en'); set on English-version requests
-- lang_auto_requests: one row per title the server asked an English version of on its own (a title
--   is asked for once; the hourly cap counts these rows).

ALTER TABLE titles ADD COLUMN lang_source TEXT;
ALTER TABLE titles ADD COLUMN lang_reason TEXT;
ALTER TABLE media_requests ADD COLUMN want_audio TEXT;

CREATE TABLE lang_auto_requests (
    title_id   BIGINT      PRIMARY KEY REFERENCES titles (id) ON DELETE CASCADE,
    request_id BIGINT      REFERENCES media_requests (id) ON DELETE SET NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX lang_auto_requests_time_idx ON lang_auto_requests (created_at);

-- Counts by signal and the re-inference of episodes that took their show's verdict.
CREATE INDEX titles_lang_source_idx   ON titles (lang_source) WHERE lang_source IS NOT NULL;
CREATE INDEX titles_lang_inferred_idx ON titles (parent_id) WHERE lang_source IN ('season', 'show');
CREATE INDEX titles_lang_reason_idx   ON titles (lang_reason) WHERE lang_unknown;
