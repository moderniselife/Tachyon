import { useRef, useState } from 'react';
import { ApiError } from '../api/client';
import { describeImport, sourceName, useHistoryImportActions, useHistoryImports, type ImportUpload } from '../api/historyImport';
import { useSettings } from '../lib/settings';

/** Settings: bring in what this profile watched on Netflix (or any CSV), so suggestions know its taste. */
export default function HistoryImportSection() {
  const status = useHistoryImports();
  const act = useHistoryImportActions();
  const { mode } = useSettings();
  const file = useRef<HTMLInputElement>(null);
  const [pending, setPending] = useState<ImportUpload | null>(null);
  const [profiles, setProfiles] = useState<string[]>([]);
  const [problem, setProblem] = useState<string | null>(null);
  const [replace, setReplace] = useState(false);

  const send = (b: ImportUpload) => {
    setProblem(null);
    act.start.mutate(b, {
      onSuccess: () => {
        setPending(null);
        setProfiles([]);
      },
      onError: (e) => {
        if (e instanceof ApiError && e.code === 'choose_profile') {
          setPending(b);
          setProfiles(((e.data as { profiles?: string[] } | undefined)?.profiles ?? []).slice(0, 12));
          return;
        }
        setProblem(e instanceof ApiError ? e.message : 'Could not send that file. Try again.');
      },
    });
  };

  const pick = async (f: File | undefined) => {
    if (!f) return;
    if (f.size > 16 * 1024 * 1024) {
      setProblem('That file is over 16 MB. Use the viewing activity download for one profile.');
      return;
    }
    const text = await f.text();
    send({ mode: replace ? 'replace' : 'add', source: /netflix|viewingactivity/i.test(f.name) || /^\uFEFF?"?(title|profile name)"?,/i.test(text) ? 'netflix' : 'csv', text });
    if (file.current) file.current.value = '';
  };

  const d = status.data;
  const busy = !!d?.running || act.start.isPending;
  // only worth asking when a service already has imported titles
  const hasImported = !!d?.sources.some((s) => s.source !== 'trakt' && s.titles > 0);
  return (
    <section className="set-section" aria-labelledby="set-history">
      <h2 id="set-history">Watch history from other services</h2>
      <p className="set-note">
        Tachyon learns your taste from what you’ve watched elsewhere: it suggests more like it, and stops suggesting what you’ve seen. Anything that’s also on this
        server is marked watched.
      </p>
      {mode === 'tv' ? (
        <p className="set-note">To bring in your Netflix history, open Tachyon on a phone or computer and go to Settings.</p>
      ) : (
        <>
          <p className="set-note">
            Netflix: on a computer, open Account, pick your profile, choose Viewing activity, then Download all at the bottom of the list. Pick that file here.
          </p>
          {hasImported && (
            <fieldset className="set-note" disabled={busy}>
              <legend>If this service was imported before</legend>
              <label>
                <input type="radio" name="history-mode" className="focusable" checked={!replace} onChange={() => setReplace(false)} /> Add to what’s already imported
              </label>{' '}
              <label>
                <input type="radio" name="history-mode" className="focusable" checked={replace} onChange={() => setReplace(true)} /> Replace what’s already imported
              </label>
            </fieldset>
          )}
          <div className="set-actions">
            <input
              ref={file}
              type="file"
              accept=".csv,text/csv"
              hidden
              aria-hidden="true"
              tabIndex={-1}
              onChange={(e) => void pick(e.target.files?.[0])}
            />
            <button type="button" className="btn focusable" disabled={busy} onClick={() => file.current?.click()}>
              {busy ? 'Importing…' : 'Choose a file'}
            </button>
          </div>
        </>
      )}
      {profiles.length > 0 && pending && (
        <div role="group" aria-labelledby="set-history-who">
          <p className="set-note" id="set-history-who">
            This file has every profile on the Netflix account. Which one is yours?
          </p>
          <div className="set-actions">
            {profiles.map((p) => (
              <button key={p} type="button" className="btn focusable" disabled={busy} onClick={() => send({ ...pending, profileName: p })}>
                {p}
              </button>
            ))}
          </div>
        </div>
      )}
      <div role="status" aria-live="polite">
        {d?.running && (
          <p className="set-note">
            Matching titles{d.total ? `: ${d.done ?? 0} of ${d.total}` : '…'} You can leave this page.
          </p>
        )}
        {!d?.running && d?.last && <p className="set-note">{describeImport(d.last)}</p>}
      </div>
      {(problem || d?.error) && (
        <p className="set-note" role="alert">
          {problem ?? d?.error}
        </p>
      )}
      {d && d.sources.length > 0 && (
        <ul className="set-list" aria-label="Imported history">
          {d.sources.map((s) => (
            <li key={s.source} className="set-list-row">
              <span>
                {sourceName(s.source)}: {s.titles} {s.titles === 1 ? 'title' : 'titles'}
              </span>
              {s.source !== 'trakt' && (
                <button type="button" className="btn btn-ghost focusable" disabled={busy || act.forget.isPending} onClick={() => act.forget.mutate(s.source)}>
                  Remove
                </button>
              )}
            </li>
          ))}
        </ul>
      )}
      <p className="set-note">
        Disney+, Prime Video and most other services don’t offer a download. Connect Trakt above and use a Trakt browser extension while you watch there, or pick any
        CSV file with a Title column.
      </p>
    </section>
  );
}
