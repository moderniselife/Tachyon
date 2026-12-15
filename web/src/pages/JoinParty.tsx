import { useEffect, useState } from 'react';
import type { FormEvent } from 'react';
import { useNavigate, useParams } from 'react-router-dom';
import { getParty, rememberParty } from '../api/party';
import { appLink, canOpenInApp } from '../lib/appLink';
import type { Party } from '../api/party';
import { usePageTitle } from '../lib/usePageTitle';

/** Opened from a watch party link (/party/CODE), or /party to type a code a friend read out. */
export default function JoinParty() {
  const { code: fromLink } = useParams();
  const navigate = useNavigate();
  usePageTitle('Watch together');
  const [typed, setTyped] = useState(fromLink ?? '');
  const [party, setParty] = useState<Party | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  const look = async (code: string) => {
    setBusy(true);
    setError(null);
    try {
      setParty(await getParty(code));
    } catch {
      setParty(null);
      setError('No watch party with that code. Check it with whoever sent it, or it may have ended.');
    } finally {
      setBusy(false);
    }
  };
  useEffect(() => { if (fromLink) void look(fromLink); }, [fromLink]);

  const join = () => {
    if (!party) return;
    if (party.kind === 'live' && party.channelId) {
      rememberParty(party.code, '', null, true);
      navigate(`/live/${party.channelId}`);
      return;
    }
    rememberParty(party.code, party.titleId, null);
    navigate(`/play/${party.titleId}`);
  };
  const submit = (e: FormEvent) => {
    e.preventDefault();
    if (typed.trim()) void look(typed.trim());
  };
  const name = party ? (party.showTitle ? `${party.showTitle}: ${party.title}` : party.title) : '';
  const host = party?.members.find((m) => m.host)?.name;

  return (
    <div className="library join-party">
      <header className="lib-head"><div className="lib-title"><h1>Watch together</h1></div></header>
      {party ? (
        <section className="jp-card" aria-live="polite">
          <p className="jp-who">{host ? `${host}’s watch party` : 'Watch party'} · {party.members.length} watching</p>
          <h2>{name}</h2>
          <p>{party.kind === 'live'
            ? 'Live TV: everyone watches the same channel, and changing channel moves everyone. You can leave any time from the player.'
            : 'Play, pause and skipping stay in step for everyone. You can leave any time from the player.'}</p>
          <div className="jp-acts">
            <button type="button" className="btn btn-primary focusable" autoFocus onClick={join}>Join</button>
            {canOpenInApp() && <a className="btn focusable" href={appLink('party', party.code)}>Open in app</a>}
            <button type="button" className="btn focusable" onClick={() => { setParty(null); setTyped(''); }}>Use another code</button>
          </div>
        </section>
      ) : (
        <form className="jp-card" onSubmit={submit}>
          <label htmlFor="jp-code">Party code</label>
          <input id="jp-code" className="input focusable jp-code" value={typed} onChange={(e) => setTyped(e.target.value.toUpperCase())}
            maxLength={8} autoComplete="off" autoCapitalize="characters" spellCheck={false} placeholder="ABC234" autoFocus={!fromLink} />
          {error && <p className="jp-error" role="alert">{error}</p>}
          <div className="jp-acts">
            <button type="submit" className="btn btn-primary focusable" disabled={busy || typed.trim().length < 6}>{busy ? 'Looking…' : 'Find party'}</button>
          </div>
        </form>
      )}
    </div>
  );
}
