import { useState, type KeyboardEvent as RKeyboardEvent } from 'react';
import { useDownloadSubtitle, useSubtitleSearch, type SubtitleDownload, type SubtitleHit } from '../api/subtitles';
import { isBackKey } from '../lib/focus';
import { resultBadges, resultMeta, resultTitle, subtitleErrorMessage, subtitleLanguageName, subtitleLanguageOptions } from '../lib/subtitles';

interface Props {
  titleId: string;
  /** The file being played: the download is added to its sessions. */
  fileId?: string;
  /** The language to search first (the profile's preference). */
  defaultLanguage: string;
  /** `is-float` on desktop (over the picture), `is-inline` on mobile (in the page). */
  className?: string;
  onClose: () => void;
  /** Called once the subtitle is saved; the player restarts the stream and selects it. */
  onDownloaded: (saved: SubtitleDownload, hit: SubtitleHit) => void;
}

/** "Find subtitles…": search the subtitle providers for this title in one language and download a result. */
export function FindSubtitles({ titleId, fileId, defaultLanguage, className = '', onClose, onDownloaded }: Props) {
  const [picked, setPicked] = useState<string | null>(null);
  const lang = picked ?? defaultLanguage;
  const [pending, setPending] = useState<number | null>(null);
  const [error, setError] = useState<string | null>(null);
  const search = useSubtitleSearch(titleId, lang, true);
  const download = useDownloadSubtitle(titleId);
  const items = search.data?.items ?? [];

  const start = (hit: SubtitleHit) => {
    setError(null);
    setPending(hit.osFileId);
    download.mutate(
      { osFileId: hit.osFileId, language: hit.language, fileId },
      {
        onSuccess: (saved) => {
          setPending(null);
          onDownloaded(saved, hit);
        },
        onError: (e) => {
          setPending(null);
          setError(subtitleErrorMessage(e));
        },
      },
    );
  };

  // Escape and Back close the panel here rather than leaving the player.
  const onKey = (e: RKeyboardEvent) => {
    if (!isBackKey(e)) return;
    e.preventDefault();
    e.stopPropagation();
    onClose();
  };

  return (
    <div className={`find-subs ${className}`} role="dialog" aria-label="Find subtitles" onKeyDown={onKey}>
      <div className="find-subs-head">
        <span className="facts-h">Find subtitles</span>
        <button type="button" className="btn focusable" onClick={onClose}>Close</button>
      </div>
      <label className="find-subs-lang">
        <span>Language</span>
        <select className="field focusable" value={lang} autoFocus onChange={(e) => setPicked(e.target.value)}>
          {subtitleLanguageOptions(lang).map((l) => (
            <option key={l.code} value={l.code}>{l.name}</option>
          ))}
        </select>
      </label>
      {error && <p className="find-subs-error" role="alert">{error}</p>}
      {search.isPending && <p className="find-subs-note" role="status">Searching…</p>}
      {search.error && !search.isPending && <p className="find-subs-error" role="alert">{subtitleErrorMessage(search.error)}</p>}
      {!search.isPending && !search.error && items.length === 0 && <p className="find-subs-note">No {subtitleLanguageName(lang)} subtitles found for this title.</p>}
      {items.length > 0 && (
        <ul className="find-subs-list" aria-label={`${subtitleLanguageName(lang)} subtitles`}>
          {items.map((hit) => (
            <li key={hit.osFileId} className="find-subs-row">
              <div className="find-subs-text">
                <span className="find-subs-release">{resultTitle(hit)}</span>
                <span className="find-subs-meta">{resultMeta(hit)}</span>
                {resultBadges(hit).length > 0 && (
                  <span className="find-subs-badges">
                    {resultBadges(hit).map((b) => (
                      <span key={b.key} className={`find-subs-badge is-${b.key}`}>{b.label}</span>
                    ))}
                  </span>
                )}
              </div>
              <button type="button" className="btn focusable" disabled={pending !== null} onClick={() => start(hit)}>
                {pending === hit.osFileId ? 'Downloading…' : 'Download'}
              </button>
            </li>
          ))}
        </ul>
      )}
    </div>
  );
}
