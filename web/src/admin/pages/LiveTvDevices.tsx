import { useEffect, useRef, useState } from 'react';
import { useMutation, useQuery } from '@tanstack/react-query';
import { api } from '../../api/client';
import { errorMessage, useAct } from '../api';
import { useToast } from '../toast';
import { Async, Card, Field, Modal, Pill } from '../ui';

/** A tuner found on the network (not added yet). */
export interface DiscoveredDevice {
  deviceId: string;
  baseUrl: string;
  lineupUrl: string;
  tunerCount: number | null;
  model: string | null;
  firmware: string | null;
  name: string | null;
  foundBy: 'udp' | 'http';
  added: boolean;
}

export interface ScanStatus {
  scanning: boolean;
  progress: number | null;
  found: number | null;
  source: string | null;
  sources: string[];
}

export interface TunerSignal {
  resource: string;
  channel: string | null;
  channelName: string | null;
  frequencyHz: number | null;
  signalStrength: number | null;
  signalQuality: number | null;
  symbolQuality: number | null;
  bitrateBps: number | null;
  target: string | null;
  inUse: boolean;
}

export interface SignalReport {
  supported: boolean;
  tuners: TunerSignal[];
  error: string | null;
}

const tunersKey = ['admin', 'livetv', 'tuners'];
const channelsKey = ['admin', 'livetv', 'channels'];

/** What to call a found device: its friendly name, else its model and id. */
export function deviceTitle(d: DiscoveredDevice): string {
  const n = d.name?.trim();
  if (n) return n;
  return `HDHomeRun ${d.model ? `${d.model} ` : ''}${d.deviceId}`.replace(/\s+/g, ' ').trim();
}

/** "HDFX-4K · 4 tuners · firmware 20240101" */
export function deviceDetail(d: DiscoveredDevice): string {
  return [d.model, d.tunerCount ? `${d.tunerCount} ${d.tunerCount === 1 ? 'tuner' : 'tuners'}` : null, d.firmware ? `firmware ${d.firmware}` : null].filter(Boolean).join(' · ');
}

/** Colour of a signal reading: good from 70 %, fair from 40 %. */
export function signalTone(pct: number | null): 'ok' | 'warn' | 'bad' | 'muted' {
  if (pct == null) return 'muted';
  return pct >= 70 ? 'ok' : pct >= 40 ? 'warn' : 'bad';
}

/** `1.5 Mbit/s` style text for a stream rate. */
export function rateText(bps: number | null): string {
  if (!bps || bps <= 0) return '';
  return bps >= 1_000_000 ? `${(bps / 1_000_000).toFixed(1)} Mbit/s` : `${Math.round(bps / 1000)} kbit/s`;
}

/** The progress line of a scan. */
export function scanText(s: ScanStatus): string {
  if (s.scanning) return `Scanning${s.source ? ` ${s.source.toLowerCase()}` : ''}… ${s.progress ?? 0}%${s.found != null ? `, ${s.found} found so far` : ''}`;
  return s.found != null ? `Scan finished: ${s.found} ${s.found === 1 ? 'channel' : 'channels'} found.` : 'No scan running.';
}

function Meter({ label, pct }: { label: string; pct: number | null }) {
  const tone = signalTone(pct);
  return (
    <div className="ad-meter-row tv-signal-meter">
      <div className="ad-meter-top"><span>{label}</span><span>{pct == null ? 'n/a' : `${pct}%`}</span></div>
      <div className={`ad-meter is-${tone}`} role="progressbar" aria-label={label} aria-valuenow={pct ?? 0} aria-valuemin={0} aria-valuemax={100}><i style={{ width: `${pct ?? 0}%` }} /></div>
    </div>
  );
}

/** Finds HDHomeRun devices on the network. With `onPick` choosing one fills a form; without it, Add creates the tuner. */
export function DiscoverModal({ onClose, onPick }: { onClose: () => void; onPick?: (d: DiscoveredDevice) => void }) {
  const [address, setAddress] = useState('');
  const toast = useToast();
  const find = useMutation({
    mutationFn: (addresses: string[]) => api.post<{ items: DiscoveredDevice[] }>('/admin/livetv/tuners/discover', { addresses }),
    onError: (e) => toast.error(errorMessage(e)),
  });
  const run = () => find.mutate(address.trim() ? [address.trim()] : []);
  const add = useAct(
    (d: DiscoveredDevice) => api.post('/admin/livetv/tuners', { kind: 'hdhomerun', name: deviceTitle(d), url: d.baseUrl, ...(d.tunerCount ? { tunerCount: d.tunerCount } : {}) }),
    [tunersKey, channelsKey, ['livetv']],
    (_, d) => `${deviceTitle(d)} added. Its channels and guide load in the background.`,
  );
  const once = useRef(false);
  const { mutate: findNow } = find;
  useEffect(() => {
    if (once.current) return;
    once.current = true;
    findNow([]);
  }, [findNow]);
  const items = find.data?.items;
  return (
    <Modal title="Find tuners on my network" onClose={onClose} wide footer={<button type="button" className="btn focusable" onClick={onClose}>Close</button>}>
      {find.isPending && <p className="ad-muted" role="status">Looking for HDHomeRun devices…</p>}
      {items && items.length === 0 && (
        <p className="ad-muted">
          No devices answered. If Tachyon runs in Docker or on another network, broadcasts may not get through: enter the device’s address below.
        </p>
      )}
      {items && items.length > 0 && (
        <ul className="tv-found">
          {items.map((d) => (
            <li key={d.deviceId}>
              <div>
                <strong>{deviceTitle(d)}</strong> {d.added && <Pill tone="muted">Already added</Pill>}
                <div className="ad-muted tv-tuner-meta"><span>{deviceDetail(d)}</span><span className="ad-mono">{d.baseUrl}</span></div>
              </div>
              {onPick ? (
                <button type="button" className="btn btn-sm focusable" onClick={() => { onPick(d); onClose(); }}>Use this one</button>
              ) : (
                <button type="button" className="btn btn-sm btn-primary focusable" disabled={d.added || add.isPending} onClick={() => add.mutate(d)}>Add</button>
              )}
            </li>
          ))}
        </ul>
      )}
      <form
        className="tv-found-probe"
        onSubmit={(e) => {
          e.preventDefault();
          run();
        }}
      >
        <Field label="Device address" hint="Optional, for networks that block discovery: 192.168.1.50">
          <input className="ad-input" value={address} onChange={(e) => setAddress(e.target.value)} spellCheck={false} />
        </Field>
        <button type="submit" className="btn btn-sm focusable" disabled={find.isPending}>Look again</button>
      </form>
    </Modal>
  );
}

/** Starts a channel scan on a real tuner and shows its progress. */
export function ScanModal({ tunerId, name, onClose }: { tunerId: string; name: string; onClose: () => void }) {
  const [source, setSource] = useState<'Antenna' | 'Cable'>('Antenna');
  const [started, setStarted] = useState(false);
  const status = useQuery({
    queryKey: ['admin', 'livetv', 'scan', tunerId],
    queryFn: ({ signal }) => api.get<ScanStatus>(`/admin/livetv/tuners/${tunerId}/scan`, undefined, signal),
    refetchInterval: (q) => (started || q.state.data?.scanning ? 2000 : false),
    retry: false,
  });
  const start = useAct(() => api.post<ScanStatus>(`/admin/livetv/tuners/${tunerId}/scan`, { source }), [['admin', 'livetv', 'scan', tunerId]]);
  const s = status.data;
  const scanning = s?.scanning ?? false;
  const done = started && s && !s.scanning;
  return (
    <Modal title={`Scan channels on ${name}`} onClose={onClose} footer={<button type="button" className="btn focusable" onClick={onClose}>Close</button>}>
      <p className="ad-muted">The device searches for channels, which takes a few minutes and uses its tuners. The channel list refreshes when it finishes.</p>
      <Field label="Signal source">
        <select className="ad-input" value={source} onChange={(e) => setSource(e.target.value as 'Antenna' | 'Cable')} disabled={scanning}>
          <option value="Antenna">Antenna</option>
          <option value="Cable">Cable</option>
        </select>
      </Field>
      <div className="ad-form-actions">
        <button type="button" className="btn btn-primary focusable" disabled={scanning || start.isPending} onClick={() => start.mutate(undefined, { onSuccess: () => setStarted(true) })}>
          {scanning ? 'Scanning…' : 'Start scan'}
        </button>
      </div>
      {status.isError && !s && <p className="tv-tuner-error">This tuner didn’t report a scan status. It may not support scanning.</p>}
      {s && (started || scanning) && (
        <div className="ad-meter-row" role="status">
          <div className="ad-meter-top"><span>{scanText(s)}</span></div>
          <div className="ad-meter" role="progressbar" aria-label="Scan progress" aria-valuenow={done ? 100 : (s.progress ?? 0)} aria-valuemin={0} aria-valuemax={100}><i style={{ width: `${done ? 100 : (s.progress ?? 0)}%` }} /></div>
        </div>
      )}
    </Modal>
  );
}

/** Per-tuner status of a real device: channel, signal strength and quality, who is streaming. */
export function SignalCard({ tunerId, name, onClose }: { tunerId: string; name: string; onClose: () => void }) {
  const q = useQuery({
    queryKey: ['admin', 'livetv', 'signal', tunerId],
    queryFn: ({ signal }) => api.get<SignalReport>(`/admin/livetv/tuners/${tunerId}/signal`, undefined, signal),
    refetchInterval: 3000,
  });
  return (
    <Card title={`Signal on ${name}`} actions={<button type="button" className="btn btn-sm focusable" onClick={onClose}>Hide</button>}>
      <Async q={q}>
        {(r) =>
          !r.supported ? (
            <p className="ad-muted">{r.error ?? 'This tuner doesn’t report signal information.'}</p>
          ) : (
            <ul className="tv-signal">
              {r.tuners.map((t) => (
                <li key={t.resource}>
                  <div className="tv-tuner-head">
                    <strong>{t.resource.replace(/^tuner/, 'Tuner ')}</strong>
                    {t.inUse ? <Pill tone="ok">{t.channel ? `${t.channel}${t.channelName ? ` ${t.channelName}` : ''}` : 'Streaming'}</Pill> : <Pill tone="muted">Idle</Pill>}
                    {t.target && <span className="ad-muted">to {t.target}</span>}
                    {rateText(t.bitrateBps) && <span className="ad-muted">{rateText(t.bitrateBps)}</span>}
                  </div>
                  {t.inUse && (
                    <div className="tv-signal-meters">
                      <Meter label="Signal strength" pct={t.signalStrength} />
                      <Meter label="Signal quality" pct={t.signalQuality} />
                      <Meter label="Symbol quality" pct={t.symbolQuality} />
                    </div>
                  )}
                </li>
              ))}
            </ul>
          )
        }
      </Async>
    </Card>
  );
}

/** What a folder holds, for a tuner (the server looks into each sub-folder). */
export type Holds = 'channels' | 'folders' | 'guide' | 'addon' | 'nothing' | 'unreadable';

export interface DirFolder {
  name: string;
  url: string;
  playlist?: string | null;
  guide?: string | null;
  holds?: Holds;
}

export interface DirListing {
  kind: 'directory' | 'playlist';
  url: string;
  folders: DirFolder[];
  playlist: string | null;
  radioPlaylist: string | null;
  guide: string | null;
  holds?: Holds;
}

/** Can a tuner be made of this folder (servers before the look-inside said nothing: yes). */
export function pickable(f: DirFolder): boolean {
  return f.holds === undefined || f.holds === 'channels';
}

/** Why a folder can't be picked, for the admin. */
export function holdsNote(h: Holds | undefined): string | null {
  switch (h) {
    case 'guide':
      return 'Programme guide only, no channels to play. Its guide can go on a tuner that has these channels.';
    case 'addon':
      return 'Data for a Kodi add-on, which signs in to the service itself. No channels to play.';
    case 'nothing':
      return 'No playlist or guide here.';
    case 'unreadable':
      return "Couldn't be read.";
    default:
      return null;
  }
}

const holdsLabel: Partial<Record<Holds, string>> = { channels: 'Channels', folders: 'Folders', guide: 'Guide only', addon: 'Kodi add-on data' };

interface AddResult {
  name: string;
  tunerId: string | null;
  error: string | null;
}

/** "3 added, 1 failed" style summary of adding tuners from a folder. */
export function addSummary(items: AddResult[]): string {
  const ok = items.filter((i) => i.tunerId).length;
  const failed = items.filter((i) => !i.tunerId);
  const why = failed.map((i) => `${i.name}: ${i.error ?? 'failed'}`).join('; ');
  return [ok ? `${ok} added` : '', failed.length ? `${failed.length} not added (${why})` : ''].filter(Boolean).join(', ') || 'Nothing added';
}

/** Adds M3U tuners from a directory index (pick folders) or a direct playlist link. */
export function DirectoryModal({ onClose }: { onClose: () => void }) {
  const [url, setUrl] = useState('');
  const [picked, setPicked] = useState<string[]>([]);
  const [radio, setRadio] = useState(false);
  const look = useAct((u: string) => api.post<DirListing>('/admin/livetv/tuners/directory', { url: u }), []);
  const add = useAct(
    (b: { url: string; folders: string[]; radio: boolean }) => api.post<{ items: AddResult[] }>('/admin/livetv/tuners/directory/add', b),
    [tunersKey, channelsKey, ['livetv']],
    (r) => `${addSummary(r.items)}. Channels and guides load in the background.`,
  );
  const listing = look.data;
  const valid = /^https?:\/\//.test(url.trim());
  const toggle = (u: string) => setPicked((p) => (p.includes(u) ? p.filter((x) => x !== u) : [...p, u]));
  const canAdd = listing && (listing.kind === 'playlist' || listing.playlist || picked.length > 0);
  return (
    <Modal
      title="Add from a folder"
      onClose={onClose}
      wide
      onSubmit={(e) => {
        e.preventDefault();
        if (valid) look.mutate(url.trim(), { onSuccess: () => setPicked([]) });
      }}
      footer={
        <>
          <button type="button" className="btn focusable" onClick={onClose}>Close</button>
          <button type="button" className="btn btn-primary focusable" disabled={!canAdd || add.isPending} onClick={() => listing && add.mutate({ url: listing.url, folders: picked, radio }, { onSuccess: onClose })}>
            {listing?.kind === 'playlist' ? 'Add tuner' : picked.length > 1 ? `Add ${picked.length} tuners` : 'Add tuner'}
          </button>
        </>
      }
    >
      <p className="ad-muted">Enter a web folder that lists regions (like http://i.mjh.nz/au/) or a direct M3U link. Each chosen folder becomes a tuner with its TV channels and guide.</p>
      <div className="tv-found-probe">
        <Field label="Folder or playlist URL">
          <input className="ad-input" value={url} onChange={(e) => setUrl(e.target.value)} spellCheck={false} placeholder="http://i.mjh.nz/au/" />
        </Field>
        <button type="submit" className="btn btn-sm focusable" disabled={!valid || look.isPending}>{look.isPending ? 'Looking…' : 'Look'}</button>
      </div>
      {listing?.kind === 'playlist' && <p className="ad-muted">This is a playlist. It will be added as one tuner.</p>}
      {listing?.kind === 'directory' && (
        <>
          {listing.playlist && <p className="ad-muted">This folder has its own playlist{listing.guide ? ' and guide' : ''}. Add it directly, or pick sub-folders.</p>}
          {listing.folders.length === 0 && !listing.playlist && <p className="ad-muted">No sub-folders or playlists found there.</p>}
          {(listing.holds === 'guide' || listing.holds === 'addon') && <p className="ad-muted">{holdsNote(listing.holds)}{listing.guide && <> Guide: <code>{listing.guide}</code></>}</p>}
          <ul className="tv-found">
            {listing.folders.map((f) => (
              <li key={f.url}>
                <label className="tv-pick" title={holdsNote(f.holds) ?? undefined}>
                  <input type="checkbox" checked={picked.includes(f.url)} disabled={!pickable(f)} onChange={() => toggle(f.url)} /> <strong>{f.name}</strong>
                  {f.holds && holdsLabel[f.holds] && <> <Pill tone={f.holds === 'channels' ? 'ok' : 'muted'}>{holdsLabel[f.holds]}</Pill></>}
                </label>
                {f.holds === 'folders' && (
                  <button type="button" className="btn btn-sm focusable" onClick={() => { setUrl(f.url); look.mutate(f.url, { onSuccess: () => setPicked([]) }); }}>Open</button>
                )}
                {holdsNote(f.holds) && (
                  <p className="ad-hint">
                    {holdsNote(f.holds)}
                    {f.holds === 'guide' && f.guide && <> <code>{f.guide}</code></>}
                  </p>
                )}
              </li>
            ))}
          </ul>
          <label className="tv-pick"><input type="checkbox" checked={radio} onChange={(e) => setRadio(e.target.checked)} /> Also add radio as a separate tuner</label>
        </>
      )}
    </Modal>
  );
}

/** How many playlist lines the text has (blank lines and # notes don't count). */
export function playlistLines(text: string): number {
  return text.split('\n').filter((l) => /https?:\/\//.test(l) && !l.trim().startsWith('#')).length;
}

/** Adds an M3U tuner for each playlist link, one per line: `[name] url [guide url]`. */
export function PlaylistsModal({ onClose }: { onClose: () => void }) {
  const [text, setText] = useState('');
  const add = useAct(
    (t: string) => api.post<{ items: AddResult[] }>('/admin/livetv/tuners/playlists', { text: t }),
    [tunersKey, channelsKey, ['livetv']],
    (r) => `${addSummary(r.items)}. Channels and guides load in the background.`,
  );
  const n = playlistLines(text);
  const results = add.data?.items;
  return (
    <Modal
      title="Add M3U playlists"
      onClose={onClose}
      wide
      onSubmit={(e) => {
        e.preventDefault();
        if (n > 0) add.mutate(text);
      }}
      footer={
        <>
          <button type="button" className="btn focusable" onClick={onClose}>Close</button>
          <button type="submit" className="btn btn-primary focusable" disabled={n === 0 || add.isPending}>
            {add.isPending ? 'Checking…' : n > 1 ? `Add ${n} playlists` : 'Add playlist'}
          </button>
        </>
      }
    >
      <p className="ad-muted">
        One playlist link per line. Put a name before the link if you like, and a guide (XMLTV) link after it; without one, the
        playlist's own guide is used. Each becomes a tuner.
      </p>
      <Field label="Playlist links">
        <textarea
          className="ad-input ad-mono"
          rows={8}
          value={text}
          onChange={(e) => setText(e.target.value)}
          spellCheck={false}
          placeholder={'https://example.com/playlist.m3u8\nKids: https://example.com/kids.m3u https://example.com/kids.xml.gz'}
        />
      </Field>
      {results && (
        <ul className="tv-found">
          {results.map((r, i) => (
            <li key={i}>
              <strong>{r.name}</strong> {r.tunerId ? <Pill tone="ok">Added</Pill> : <Pill tone="bad">Not added</Pill>}
              {r.error && <p className="ad-hint">{r.error}</p>}
            </li>
          ))}
        </ul>
      )}
    </Modal>
  );
}
