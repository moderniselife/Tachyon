import { useState } from 'react';
import { Link } from 'react-router-dom';
import { ApiError } from '../api/client';
import { estimateBytes, isActive, QUALITIES, QUALITY_ORDER, saveTarget, useCreateDownload, useDownloads, type DownloadQuality } from '../api/downloads';
import { fmtBytes } from '../lib/format';
import { IconCheck, IconDownload } from './Icons';
import { Menu } from './Menu';

/**
 * "Download" for a movie or an episode: pick a quality (with the size it will roughly be),
 * and the server makes the file. Once it is ready the same button saves it.
 */
export function DownloadButton({ titleId, durationMs, fileId, originalBytes, iconOnly = false }: { titleId: string; durationMs?: number | null; fileId?: string | null; originalBytes?: number | null; iconOnly?: boolean }) {
  const cls = iconOnly ? 'btn btn-icon focusable' : 'btn focusable';
  const { data: jobs } = useDownloads();
  const create = useCreateDownload();
  const [error, setError] = useState<string | null>(null);
  const mine = (jobs ?? []).filter((j) => j.titleId === titleId && j.state !== 'failed');
  const ready = mine.find((j) => j.state === 'ready');
  const active = mine.find(isActive);
  const target = ready ? saveTarget(ready) : null;

  if (target) {
    return (
      <>
        <a className={cls} href={target.href} download={target.filename} aria-label={`Save to this device (${QUALITIES[ready!.quality].label})`} title={iconOnly ? 'Save file' : undefined}>
          <IconCheck size={20} />{!iconOnly && 'Save file'}
        </a>
        {!iconOnly && <Link className="btn focusable" to="/downloads">Downloads</Link>}
      </>
    );
  }
  if (active) {
    return (
      <Link className={cls} to="/downloads" aria-live="polite" aria-label={iconOnly ? (active.state === 'queued' ? 'Download queued' : `Preparing download, ${Math.round(active.progress * 100)}%`) : undefined}>
        <IconDownload size={20} />{iconOnly ? (active.state === 'queued' ? null : <span className="btn-icon-badge">{Math.round(active.progress * 100)}%</span>) : active.state === 'queued' ? 'Download queued' : `Preparing ${Math.round(active.progress * 100)}%`}
      </Link>
    );
  }
  const ask = (quality: DownloadQuality) => {
    setError(null);
    create.mutate({ titleId, quality, fileId }, { onError: (e) => setError(e instanceof ApiError ? e.message : 'Could not start the download.') });
  };
  return (
    <>
      <Menu
        heading="Download quality"
        placement="bottom"
        align="start"
        items={QUALITY_ORDER.map((q) => {
          const size = estimateBytes(q, durationMs, originalBytes);
          return { key: q, label: `${QUALITIES[q].label} · ${QUALITIES[q].hint}`, hint: size ? `~${fmtBytes(size, 1)}` : undefined, onSelect: () => ask(q) };
        })}
        button={({ props }) => (
          <button type="button" className={cls} disabled={create.isPending} aria-label={iconOnly ? 'Download' : undefined} title={iconOnly ? 'Download' : undefined} {...props}>
            <IconDownload size={20} />{!iconOnly && (create.isPending ? 'Starting…' : 'Download')}
          </button>
        )}
      />
      {error && <span className="req-error" role="alert">{error}</span>}
    </>
  );
}
