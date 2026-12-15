import { useEffect, useState } from 'react';
import { useDiscordActions, useDiscordStatus, type DiscordCode } from '../api/discord';

/** The Discord part of Settings: get a code to send to the Tachyon helper on Discord, which links
 *  this account so it can look up what went wrong when you report something. */
export default function DiscordSection() {
  const [code, setCode] = useState<DiscordCode | null>(null);
  const status = useDiscordStatus(!!code);
  const act = useDiscordActions();
  const linked = !!status.data?.linked;

  // linked while the code was showing: done
  useEffect(() => {
    if (code && linked) setCode(null);
  }, [code, linked]);
  // a code lasts ten minutes
  useEffect(() => {
    if (!code) return;
    const t = setTimeout(() => setCode(null), Math.max(0, Date.parse(code.expiresAt) - Date.now()));
    return () => clearTimeout(t);
  }, [code]);

  if (status.isError) return null;
  return (
    <section className="set-section" aria-labelledby="set-discord">
      <h2 id="set-discord">Discord</h2>
      {linked ? (
        <>
          <p className="set-note">
            Linked{status.data?.linkedAt ? ` on ${new Date(status.data.linkedAt).toLocaleDateString()}` : ''}. When you report a
            problem on Discord, the Tachyon helper can see your devices, what you played and how it went, and your reports, so
            it doesn't have to ask.
          </p>
          <div className="set-actions">
            <button type="button" className="btn focusable" disabled={act.unlink.isPending} onClick={() => act.unlink.mutate()}>
              Unlink Discord
            </button>
          </div>
        </>
      ) : code ? (
        <>
          <p className="set-code" aria-label={`Code ${code.code.split('').join(' ')}`}>{code.code}</p>
          <p className="set-note" role="status">
            {code.hint.replace('CODE', code.code)} The code works for ten minutes; this page shows when it's linked.
          </p>
          <div className="set-actions">
            <button type="button" className="btn focusable" onClick={() => setCode(null)}>Cancel</button>
          </div>
        </>
      ) : (
        <>
          <p className="set-note">
            Link your Discord account so the Tachyon helper on Discord can look up your devices, plays and reports when you ask
            it for help. You can unlink any time.
          </p>
          <div className="set-actions">
            <button
              type="button"
              className="btn btn-primary focusable"
              disabled={act.code.isPending}
              onClick={() => act.code.mutate(undefined, { onSuccess: setCode })}
            >
              {act.code.isPending ? 'Getting a code…' : 'Link Discord'}
            </button>
          </div>
          {act.code.isError && <p className="set-note" role="alert">Couldn't get a code. Try again.</p>}
        </>
      )}
    </section>
  );
}
