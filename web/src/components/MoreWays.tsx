import { useEffect, useRef, useState } from 'react';
import type { Version } from '../api/types';
import { fmtBytes } from '../lib/format';
import { allVersions, defaultVersion, versionBadge } from '../lib/versions';
import { IconClose, IconPlay } from './Icons';
import { PlayLink } from './PlayLink';

/** The sheet: every way to watch one title, hidden remote copies included, each playable on its own. */
export function MoreWaysSheet({ titleId, versions, more, onClose }: { titleId: string; versions: Version[]; more: Version[]; onClose: () => void }) {
  const closeRef = useRef<HTMLButtonElement>(null);
  useEffect(() => {
    const previous = document.activeElement as HTMLElement | null;
    closeRef.current?.focus();
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape') onClose();
    };
    window.addEventListener('keydown', onKey);
    return () => {
      window.removeEventListener('keydown', onKey);
      previous?.focus();
    };
  }, [onClose]);
  const all = allVersions(versions, more);
  const preferred = defaultVersion(versions);
  return (
    <div className="ways-scrim" role="presentation" onClick={onClose}>
      <div className="ways-sheet glass-thick" role="dialog" aria-modal="true" aria-label="More ways to watch" onClick={(e) => e.stopPropagation()}>
        <div className="ways-head">
          <h2>More ways to watch</h2>
          <button ref={closeRef} type="button" className="btn btn-icon focusable" aria-label="Close" onClick={onClose}><IconClose size={20} /></button>
        </div>
        <p className="ways-note">Plays from local storage by default. Copies that were pulled to local storage stay on their original source and show up here.</p>
        <ul className="ways-list">
          {all.map((v) => {
            const badge = versionBadge(v);
            return (
              <li key={v.fileId} className={`ways-row ${v.hidden ? 'is-hidden' : ''}`}>
                <div className="ways-text">
                  <span className="ways-label">{v.label}</span>
                  <span className="ways-meta">{v.friendServer ?? v.storage} · {fmtBytes(v.size, 1)}{v.fileId === preferred?.fileId ? ' · plays by default' : ''}</span>
                </div>
                {badge && <span className={`ways-badge ${v.copiedLocally ? 'is-local' : ''}`}>{badge}</span>}
                <PlayLink id={titleId} fileId={v.fileId} className="btn focusable" aria-label={`Play ${v.label} from ${v.storage}`}>
                  <IconPlay size={18} />Play
                </PlayLink>
              </li>
            );
          })}
        </ul>
      </div>
    </div>
  );
}

/** The "More ways to watch" button next to Play. Shown only when something is hidden: with nothing
 *  hidden, the ordinary version picker already lists every copy. */
export function MoreWays({ titleId, versions, more }: { titleId: string; versions: Version[]; more: Version[] }) {
  const [open, setOpen] = useState(false);
  if (more.length === 0) return null;
  return (
    <>
      <button type="button" className="btn focusable" aria-haspopup="dialog" onClick={() => setOpen(true)}>More ways to watch</button>
      {open && <MoreWaysSheet titleId={titleId} versions={versions} more={more} onClose={() => setOpen(false)} />}
    </>
  );
}
