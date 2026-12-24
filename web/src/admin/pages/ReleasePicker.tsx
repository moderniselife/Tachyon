import { useState } from 'react';
import { useQuery } from '@tanstack/react-query';
import { api } from '../../api/client';
import type { MediaRequest } from '../../api/requests';
import { errorMessage, useAct } from '../api';
import { Async, Field, Modal, Pill, TableWrap } from '../ui';

export interface FoundRelease {
  title: string;
  size: number;
  seeders: number;
  indexer: string | null;
  fits: boolean;
  /** Why it was ruled out (when it doesn't fit). */
  why: string | null;
  /** From a private tracker: only ever downloaded to your own disk. */
  private?: boolean;
}

/** The seeders of a release in words: what the trackers say now, next to what the site claims. */
export function seedersLabel(claim: number, real: number | null | undefined, checking: boolean): { text: string; note: string | null; dead: boolean } {
  if (real == null) return { text: String(claim), note: checking ? 'Checking…' : null, dead: false };
  return { text: String(real), note: `${real === claim ? 'Checked' : `Checked, the site says ${claim}`}${real === 0 ? '. Only works if your debrid service already has it' : ''}`, dead: real === 0 };
}

/** How many are checked at once, from the top of the list. */
const CHECKED = 20;

export const sizeLabel = (bytes: number): string => (bytes >= 1e9 ? `${(bytes / 1e9).toFixed(1)} GB` : bytes >= 1e6 ? `${Math.round(bytes / 1e6)} MB` : bytes > 0 ? `${Math.round(bytes / 1e3)} KB` : '—');

/**
 * Everything the indexer has for a request that found nothing fitting, so a person can choose
 * one and have it sent whether or not it meets the quality settings.
 */
export default function ReleasePicker({ request, onClose }: { request: Pick<MediaRequest, 'id' | 'title' | 'mediaType' | 'missedParts'>; onClose: () => void }) {
  const tv = request.mediaType === 'tv';
  const parts = request.missedParts ?? [];
  const [part, setPart] = useState(parts[0] ?? '');
  const [text, setText] = useState('');
  const [asked, setAsked] = useState<{ part: string; q: string } | null>(tv && !parts[0] ? null : { part: parts[0] ?? '', q: '' });
  const found = useQuery({
    queryKey: ['requests', 'releases', request.id, asked?.part ?? '', asked?.q ?? ''],
    enabled: asked !== null,
    retry: false,
    staleTime: 0,
    queryFn: ({ signal }) => api.get<{ query: string; releases: FoundRelease[]; fallback?: boolean | null }>(`/requests/${request.id}/releases`, { part: asked?.part || undefined, q: asked?.q || undefined }, signal),
  });
  const first = (found.data?.releases ?? []).filter((r) => !r.private).slice(0, CHECKED);
  const real = useQuery({
    queryKey: ['requests', 'seeders', request.id, asked?.part ?? '', asked?.q ?? '', found.dataUpdatedAt],
    enabled: first.length > 0 && !found.isFetching,
    retry: false,
    staleTime: Infinity,
    queryFn: () =>
      api
        .post<{ checked: boolean; seeders: (number | null)[] }>(`/requests/${request.id}/seeders`, { part: asked?.part || undefined, q: asked?.q || undefined, releases: first.map((r) => ({ title: r.title, indexer: r.indexer })) })
        .then((v) => new Map(first.map((r, i) => [`${r.indexer ?? ''}|${r.title}`, v.seeders[i]]))),
  });
  const [where, setWhere] = useState<boolean | null>(null);
  // Null when something other than SchroDrive downloads, or the server is older than this page
  const fallback = found.data?.fallback == null ? undefined : where ?? found.data.fallback;
  const send = useAct(
    (r: FoundRelease) => api.post(`/requests/${request.id}/release`, { part: asked?.part || undefined, q: asked?.q || undefined, title: r.title, indexer: r.indexer ?? undefined, fallback }),
    [['requests']],
    (_, r) => `Sent ${r.title}.`,
  );
  const search = (p: string, q: string) => setAsked({ part: p.trim(), q: q.trim() });
  return (
    <Modal title={`Pick a release for ${request.title}`} onClose={onClose} wide>
      <form
        className="ad-form"
        onSubmit={(e) => {
          e.preventDefault();
          search(part, text);
        }}
      >
        {tv && (
          <Field label="Which episode or season" hint={parts.length ? 'These had no fitting release. Or type another, like S01E05 or S02.' : 'Type it like S01E05, or S02 for a season.'}>
            <span className="ad-inline">
              {parts.map((p) => (
                <button key={p} type="button" className={`btn btn-sm focusable ${asked?.part === p && !asked.q ? 'btn-primary' : ''}`} onClick={() => { setPart(p); search(p, ''); setText(''); }}>{p}</button>
              ))}
              <input className="ad-input" aria-label="Episode or season" value={part} onChange={(e) => setPart(e.target.value)} placeholder="S01E02" />
            </span>
          </Field>
        )}
        <Field label="Search for" hint="Optional. Leave empty to search the way Tachyon does.">
          <input className="ad-input" value={text} onChange={(e) => setText(e.target.value)} placeholder="Another spelling or name" />
        </Field>
        <div className="ad-form-actions">
          <button type="submit" className="btn btn-primary focusable" disabled={tv && !part.trim() && !text.trim()}>Search</button>
        </div>
      </form>
      {fallback !== undefined && (
        <Field label="Download with" hint="Releases from private trackers always go to your own disk. Your own disk needs local torrents on in SchroDrive.">
          <select className="ad-input" value={fallback ? 'both' : 'debrid'} onChange={(e) => setWhere(e.target.value === 'both')}>
            <option value="both">Debrid first, then your own disk</option>
            <option value="debrid">Debrid only</option>
          </select>
        </Field>
      )}
      {asked === null ? (
        <p className="ad-muted">Choose what to look for, then search.</p>
      ) : (
        <Async q={found}>
          {(d) =>
            d.releases.length === 0 ? (
              <p className="ad-muted">The indexer found nothing for “{d.query}”. Try another search.</p>
            ) : (
              <TableWrap>
                <table className="ad-table">
                  <caption className="sr-only">Releases for “{d.query}”</caption>
                  <thead><tr><th>Release</th><th>Size</th><th>Seeders</th><th><span className="sr-only">Send</span></th></tr></thead>
                  <tbody>
                    {d.releases.map((r) => {
                      const key = `${r.indexer ?? ''}|${r.title}`;
                      const s = seedersLabel(r.seeders, real.data?.get(key), real.isFetching && first.includes(r));
                      return (
                      <tr key={key}>
                        <td>
                          {r.title}
                          <div className="ad-small">
                            {r.fits ? <Pill tone="ok">Fits</Pill> : <Pill tone="warn">{`Skipped: ${r.why ?? 'doesn’t fit'}`}</Pill>}
                            {r.private && <Pill tone="muted">Private</Pill>}
                            {r.indexer && <span className="ad-muted"> {r.indexer}</span>}
                          </div>
                        </td>
                        <td>{sizeLabel(r.size)}</td>
                        <td>
                          {s.dead ? <Pill tone="bad">Nobody</Pill> : s.text}
                          {s.note && <div className="ad-muted ad-small">{s.note}</div>}
                        </td>
                        <td className="ad-actions">
                          <button type="button" className={`btn btn-sm focusable ${r.fits ? 'btn-primary' : ''}`} disabled={send.isPending || (r.private && fallback === false)} onClick={() => send.mutate(r, { onSuccess: onClose })}>{r.fits ? 'Send this one' : 'Send anyway'}</button>
                        </td>
                      </tr>
                      );
                    })}
                  </tbody>
                </table>
              </TableWrap>
            )
          }
        </Async>
      )}
      {send.isError && <p className="ad-error" role="alert">{errorMessage(send.error)}</p>}
    </Modal>
  );
}
