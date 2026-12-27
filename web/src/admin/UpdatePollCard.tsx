import { useEffect, useState } from 'react';
import { api } from '../api/client';
import { errorMessage, useAct } from './api';
import { choiceLabel, decidedBy, pollKey, useUpdatePoll, whenText, type BotTest, type DiscordItem } from './updatePoll';
import { Async, Card, Field, Pill, Toggle } from './ui';

const ZONES = ['Australia/Sydney', 'Australia/Melbourne', 'Australia/Brisbane', 'Australia/Perth', 'Pacific/Auckland', 'Europe/London', 'Europe/Berlin', 'America/New_York', 'America/Chicago', 'America/Los_Angeles', 'UTC'];

function Waiting() {
  const q = useUpdatePoll();
  const act = useAct((path: string) => api.post(path, {}), [pollKey], 'Done.');
  return (
    <Async q={q}>
      {(i) => {
        const p = i.poll;
        return (
          <>
            {!i.waiting ? (
              <p className="ad-muted">No update is waiting. This server runs the newest build it has been given.</p>
            ) : (
              <>
                <p>
                  A new build is waiting{i.waiting.urgent ? ' ' : '. '}
                  {i.waiting.urgent && <Pill tone="bad">Urgent</Pill>}
                </p>
                <ul className="ad-list">
                  {i.waiting.changes.slice(0, 8).map((c, n) => <li key={n}>{c}</li>)}
                  {i.waiting.changes.length > 8 && <li className="ad-muted">and {i.waiting.changes.length - 8} more</li>}
                </ul>
                {p && p.open && (
                  <>
                    <p>
                      The vote is open until {whenText(p.closesAt)}. {p.votes} {p.votes === 1 ? 'vote' : 'votes'} so far ({p.appVotes} in the apps).
                      {i.config.discord === 'none' && ' It is not posted to Discord: set up a webhook under Notifications, or a bot below.'}
                      {p.postError && ` Discord would not take the poll: ${p.postError}`}
                      {p.countsUnreadable && " Discord did not say how many voted, so only the apps' votes count."}
                    </p>
                    <ul className="ad-list">
                      {p.choices.map((c) => <li key={c.id}>{c.label}: {c.votes}</li>)}
                    </ul>
                  </>
                )}
                {p?.decided && (
                  <p>
                    <strong>Installs {whenText(p.decided.installAt)}</strong> ({p.decided.by === 'urgent' ? 'urgent' : choiceLabel(i, p.decided.choice)}; {decidedBy(p.decided.by)}). It goes in earlier when nobody is watching, and never later than {whenText(p.deadline)}.
                  </p>
                )}
                {!p && <p className="ad-muted">Nobody is watching, so it goes in by itself in a few minutes.</p>}
                <div className="ad-form-actions">
                  <button type="button" className="btn btn-primary focusable" disabled={act.isPending} onClick={() => act.mutate('/admin/update-poll/install-now')}>Install now</button>
                  <button type="button" className="btn focusable" disabled={act.isPending} onClick={() => act.mutate('/admin/update-poll/postpone')}>Postpone 1 hour</button>
                </div>
              </>
            )}
          </>
        );
      }}
    </Async>
  );
}

function BotSection({ hasToken, guildId, channelId }: { hasToken: boolean; guildId: string; channelId: string }) {
  const [token, setToken] = useState('');
  const [guild, setGuild] = useState(guildId);
  const [channel, setChannel] = useState(channelId);
  const [guilds, setGuilds] = useState<DiscordItem[]>([]);
  const [channels, setChannels] = useState<DiscordItem[]>([]);
  const [msg, setMsg] = useState<string | null>(null);
  const [test, setTest] = useState<BotTest | null>(null);
  const save = useAct((b: Record<string, unknown>) => api.put('/admin/update-poll/config', b), [pollKey], 'Discord bot saved.');
  useEffect(() => { setGuild(guildId); setChannel(channelId); }, [guildId, channelId]);
  const load = async () => {
    setMsg(null);
    try {
      const g = await api.get<{ items: DiscordItem[]; error?: string }>('/admin/update-poll/discord/guilds');
      setGuilds(g.items);
      if (g.error) setMsg(g.error);
      if (guild) {
        const c = await api.get<{ items: DiscordItem[]; error?: string }>('/admin/update-poll/discord/channels', { guild });
        setChannels(c.items);
      }
    } catch (e) { setMsg(errorMessage(e)); }
  };
  useEffect(() => {
    if (!hasToken || !guild) { setChannels([]); return; }
    api.get<{ items: DiscordItem[] }>('/admin/update-poll/discord/channels', { guild }).then((c) => setChannels(c.items), () => setChannels([]));
  }, [hasToken, guild]);
  return (
    <section className="ad-subsection" aria-labelledby="bot-h">
      <h3 id="bot-h">Discord bot (optional)</h3>
      <p className="ad-muted">Without a bot the poll is posted through the notification webhook: Tachyon can read how many voted, but not who, and Discord closes the poll itself. With a bot Tachyon sees who voted, closes the poll the moment it is decided and edits the message with the time.</p>
      <Field label="Bot token" hint={hasToken ? 'A token is saved. It is never shown again; leave blank to keep it.' : 'From the Discord developer portal. Give the bot View Channel, Send Messages, Read Message History and Create Polls.'}>
        <input className="ad-input" type="password" autoComplete="new-password" value={token} onChange={(e) => setToken(e.target.value)} />
      </Field>
      <div className="ad-form-actions">
        <button type="button" className="btn focusable" disabled={save.isPending || (!token && !hasToken)} onClick={() => save.mutate({ bot: { ...(token ? { token } : {}), guildId: guild, channelId: channel } }, { onSuccess: () => { setToken(''); void load(); } })}>Save and load servers</button>
        {hasToken && <button type="button" className="btn focusable" onClick={() => save.mutate({ bot: { clearToken: true } })}>Remove the bot</button>}
      </div>
      {msg && <p className="ad-error">{msg}</p>}
      {hasToken && (
        <>
          <Field label="Server">
            <select className="ad-input" value={guild} onChange={(e) => { setGuild(e.target.value); setChannel(''); }} onFocus={() => guilds.length === 0 && void load()}>
              <option value="">Choose a server…</option>
              {guild && !guilds.some((g) => g.id === guild) && <option value={guild}>{guild}</option>}
              {guilds.map((g) => <option key={g.id} value={g.id}>{g.name}</option>)}
            </select>
          </Field>
          <Field label="Channel">
            <select className="ad-input" value={channel} onChange={(e) => setChannel(e.target.value)} disabled={!guild}>
              <option value="">Choose a channel…</option>
              {channel && !channels.some((c) => c.id === channel) && <option value={channel}>{channel}</option>}
              {channels.map((c) => <option key={c.id} value={c.id}>#{c.name}</option>)}
            </select>
          </Field>
          <div className="ad-form-actions">
            <button type="button" className="btn focusable" disabled={save.isPending || !guild || !channel} onClick={() => save.mutate({ bot: { guildId: guild, channelId: channel } })}>Save channel</button>
            <button type="button" className="btn focusable" onClick={() => { setTest(null); api.post<BotTest>('/admin/update-poll/discord/test', {}).then(setTest, (e) => setTest({ ok: false, error: errorMessage(e), missing: [] })); }}>Test</button>
            {test && (test.ok ? <Pill tone="ok">The bot can post polls here</Pill> : <Pill tone="bad">{test.error ?? 'Failed'}</Pill>)}
          </div>
        </>
      )}
    </section>
  );
}

function Settings() {
  const q = useUpdatePoll();
  const save = useAct((b: Record<string, unknown>) => api.put('/admin/update-poll/config', b), [pollKey], 'Saved.');
  return (
    <Async q={q}>
      {(i) => (
        <>
          <Toggle checked={i.config.enabled} onChange={(enabled) => save.mutate({ enabled })} label="Ask before updating" description="On: a waiting update is put to a vote on Discord and in the apps, and never waits more than 24 hours. Off: it goes in when nobody has played anything for three minutes, as before." />
          <Field label="Time zone" hint="Where “Tonight at 3 am” is. The apps and Discord show times in each person's own time zone.">
            <select className="ad-input" value={i.config.timezone} onChange={(e) => save.mutate({ timezone: e.target.value })}>
              {[...new Set([i.config.timezone, ...ZONES])].map((z) => <option key={z} value={z}>{z}</option>)}
            </select>
          </Field>
          <Toggle checked={i.config.roughMatch} onChange={(roughMatch) => save.mutate({ roughMatch })} label="Count votes against viewers" description="When Discord only says how many voted (not who), 3 votes with 3 people watching closes the vote early. Turn off to always wait the full hour." />
          <p className="ad-muted">Discord: {i.config.discord === 'bot' ? 'posted by the bot' : i.config.discord === 'webhook' ? 'posted through the notification webhook' : 'not set up'}.</p>
          <BotSection hasToken={i.config.bot.hasToken} guildId={i.config.bot.guildId} channelId={i.config.bot.channelId} />
        </>
      )}
    </Async>
  );
}

export default function UpdatePollCard() {
  return (
    <>
      <Card title="Server update" className="ad-span-2"><Waiting /></Card>
      <Card title="Update poll settings" className="ad-span-2"><Settings /></Card>
    </>
  );
}
