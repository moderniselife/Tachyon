import { useEffect, useRef, useState } from 'react';
import type { Party } from '../api/party';
import { partyLink } from '../api/party';
import { IconPeople, IconShare } from '../components/Icons';
import { isBackKey } from '../lib/focus';
import { shareLink } from '../lib/shareLink';

interface Props {
  /** A Live TV party: changing channel moves everyone. */
  live?: boolean;
  party: Party | null;
  code: string | null;
  ended: string | null;
  start: () => Promise<Party>;
  leave: () => Promise<void>;
}

const share = (code: string, title: string) => shareLink(partyLink(code), 'Watch together', `Watch ${title} with me on Tachyon`);

/** The player's Watch together button and its panel: the code, a link to send, who's here, Leave. */
export function WatchTogether({ live = false, party, code, ended, start, leave }: Props) {
  const [open, setOpen] = useState(false);
  const [busy, setBusy] = useState(false);
  const [note, setNote] = useState<string | null>(null);
  const panel = useRef<HTMLDivElement>(null);
  const button = useRef<HTMLButtonElement>(null);
  useEffect(() => { if (open) panel.current?.querySelector<HTMLElement>('button')?.focus(); }, [open, code]);

  // Back closes the panel (and nothing else); the arrow keys stay inside it (`data-focus-trap` scopes them).
  const onPanelKey = (e: React.KeyboardEvent) => {
    if (isBackKey(e)) {
      e.preventDefault();
      e.stopPropagation();
      setOpen(false);
      button.current?.focus();
    }
  };

  const begin = async () => {
    setBusy(true);
    setNote(null);
    try {
      await start();
    } catch (e) {
      setNote(e instanceof Error ? e.message : 'Couldn’t start a watch party.');
    } finally {
      setBusy(false);
    }
  };
  const title = party ? (party.showTitle ? `${party.showTitle}` : party.title) : '';
  const others = party?.members.filter((m) => !m.you) ?? [];

  return (
    <>
      <button type="button" ref={button} className="pl-btn focusable" aria-label="Watch together" aria-expanded={open} aria-pressed={!!code} onClick={() => setOpen((x) => !x)}>
        <IconPeople size={22} />
        <span className="pl-btn-l">{code ? `Together${others.length ? ` · ${others.length + 1}` : ''}` : 'Watch together'}</span>
      </button>
      {open && (
        <div className="pl-party" role="dialog" aria-label="Watch together" ref={panel} data-focus-trap onKeyDown={onPanelKey}>
          {!code ? (
            <>
              <h2>Watch together</h2>
              <p>{live
                ? 'Start a watch party and send the link to friends on this server. Everyone watches this channel together, and changing channel moves everyone.'
                : 'Start a watch party and send the link to friends on this server. Play, pause and skipping stay in step for everyone.'}</p>
              {ended && <p className="pl-party-note">{ended}</p>}
              {note && <p className="pl-party-note">{note}</p>}
              <div className="pl-party-acts">
                <button type="button" className="btn btn-primary focusable" disabled={busy} onClick={() => void begin()}>{busy ? 'Starting…' : 'Start a watch party'}</button>
                <button type="button" className="btn focusable" onClick={() => setOpen(false)}>Close</button>
              </div>
            </>
          ) : (
            <>
              <h2>Watch party</h2>
              <p className="pl-party-code" aria-label={`Code ${code.split('').join(' ')}`}>{code}</p>
              <p>Friends open the link, or go to <strong>/party</strong> on this server and type the code.</p>
              <ul className="pl-party-who">
                {(party?.members ?? []).map((m) => (
                  <li key={`${m.name}-${m.you}`}>
                    {m.name}{m.you ? ' (you)' : ''}{m.host ? ' · started it' : ''}{m.buffering ? ' · loading' : ''}
                  </li>
                ))}
              </ul>
              {note && <p className="pl-party-note" role="status">{note}</p>}
              <div className="pl-party-acts">
                <button type="button" className="btn btn-primary focusable" onClick={() => void share(code, title).then((r) => setNote(r === 'copied' ? 'Link copied' : r === 'failed' ? partyLink(code) : null))}>
                  <IconShare size={20} />Invite
                </button>
                <button type="button" className="btn focusable" onClick={() => { void leave(); setOpen(false); }}>Leave</button>
                <button type="button" className="btn focusable" onClick={() => setOpen(false)}>Close</button>
              </div>
            </>
          )}
        </div>
      )}
    </>
  );
}

/** A line under the title: who's watching, and who last pressed something. */
export function PartyStrip({ party }: { party: Party | null }) {
  const [shown, setShown] = useState<string | null>(null);
  const seen = useRef<number | null>(null);
  useEffect(() => {
    if (!party) return;
    if (seen.current != null && party.version !== seen.current && party.changedBy) {
      const me = party.members.find((m) => m.you)?.name;
      if (party.changedBy !== me) {
        setShown(`${party.changedBy} ${party.playing ? 'pressed play' : 'paused'}`);
        const t = window.setTimeout(() => setShown(null), 4000);
        seen.current = party.version;
        return () => window.clearTimeout(t);
      }
    }
    seen.current = party.version;
  }, [party]);
  if (!party) return null;
  const n = party.members.length;
  return (
    <div className="pl-party-strip" role="status">
      <IconPeople size={16} />
      <span>{shown ?? (n > 1 ? `${n} watching together` : `Watch party ${party.code} · waiting for friends`)}</span>
    </div>
  );
}
