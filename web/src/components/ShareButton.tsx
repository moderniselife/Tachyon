import { useState } from 'react';
import { shareLink } from '../lib/shareLink';
import { titleLink, type ShareKind } from '../lib/titleLink';
import { IconShare } from './Icons';

/** Shares a link to a title, album or book: the system share sheet where there is one, otherwise it copies the link. */
export function ShareButton({ kind, id, name, iconOnly = true, className = '' }: { kind: ShareKind; id: string; name: string; iconOnly?: boolean; className?: string }) {
  const [note, setNote] = useState<string | null>(null);
  const label = note ?? 'Share';
  const go = () => {
    void shareLink(titleLink(kind, id, window.location.origin), name, `Watch or listen to ${name} on Tachyon`).then((r) => {
      setNote(r === 'copied' ? 'Link copied' : r === 'failed' ? 'Couldn’t share' : null);
      window.setTimeout(() => setNote(null), 3000);
    });
  };
  return (
    <button type="button" className={`btn focusable ${iconOnly && !note ? 'btn-icon' : ''} ${className}`.trim()} aria-label={note ?? `Share ${name}`} title={label} onClick={go}>
      <IconShare size={iconOnly ? 20 : 16} />{(!iconOnly || note) && label}
    </button>
  );
}
