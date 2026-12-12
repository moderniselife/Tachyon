import { useState, type CSSProperties } from 'react';
import { Link } from 'react-router-dom';
import { channelSource, fmtTime, useSchedule, type Channel, type NetworkSummary, type Programme } from '../api/livetv';
import { ChannelLogo } from './ChannelLogo';
import { IconPlay } from '../components/Icons';
import { useAmbient } from '../components/Ambient';
import { airing, countsLabel, networkColour, tint, type Featured } from '../lib/liveNetworks';
import { progressAt } from '../lib/guide';

const pct = (p: Programme, now: number) => `${Math.round(progressAt(p, now) * 100)}%`;

/** A programme picture (XMLTV icon); hides itself when it will not load. */
function Pic({ src, className }: { src: string; className?: string }) {
  const [bad, setBad] = useState(false);
  return bad ? null : <img src={src} alt="" loading="lazy" decoding="async" className={className} onError={() => setBad(true)} />;
}

/** A network's logo (its lead channel's, through the server). Without one: its name where the
 *  mark stands alone (`showName`), else its initial, since the name is printed beside it. */
export function NetworkMark({ network, className, showName }: { network: Pick<NetworkSummary, 'name' | 'logo' | 'logoChannelId'>; className?: string; showName?: boolean }) {
  const initial = network.name.trim().charAt(0).toUpperCase() || '·';
  return (
    <span className={`nw-mark ${className ?? ''}`}>
      <ChannelLogo channel={{ id: network.logoChannelId ?? '', logo: network.logoChannelId ? network.logo : null }} fallback={showName ? <b>{network.name}</b> : <span className="nw-initial" aria-hidden="true">{initial}</span>} />
    </span>
  );
}

/** What a channel is showing right now as a card: the programme's picture, or the channel logo on
 *  the network colour; the channel's logo chip, a red progress line, "until 10:37pm" and "Then ...". */
export function LiveCard({ channel, now, to, showNumber }: { channel: Channel; now: number; to?: string; showNumber?: boolean }) {
  const p = airing(channel, now);
  const colour = channel.network?.colour ?? null;
  const next = channel.next;
  return (
    <Link to={to ?? `/live/${channel.id}`} className="lt-card focusable" aria-label={`Watch ${channel.name}${p ? `: ${p.title}` : ''}`}>
      <div className="lt-art art" style={{ '--wash': tint(colour, 40) } as CSSProperties}>
        {p?.icon ? <Pic src={p.icon} className="cover is-loaded" /> : (
          <div className="lt-wash"><ChannelLogo channel={channel} fallback={<b>{channel.name}</b>} /></div>
        )}
        {p?.icon && <span className="lt-logochip lt-chip"><ChannelLogo channel={channel} fallback={<b>{channel.name.slice(0, 4)}</b>} /></span>}
        {p && <span className="lt-bar" aria-hidden="true"><i style={{ width: pct(p, now) }} /></span>}
      </div>
      <div className="lt-text">
        <div className="lt-title lt-clamp1">{p ? p.title : 'No guide data'}</div>
        <div className="lt-meta lt-clamp1">{showNumber && `${channel.number} · `}{channel.name}{showNumber && ` · ${channelSource(channel)}`}{p && ` · until ${fmtTime(p.stop)}`}</div>
        {next && <div className="lt-next lt-clamp1">Then {next.title}</div>}
      </div>
    </Link>
  );
}

/** A network tile: logo on its colour, name, counts and a few pictures of what is on. */
export function NetworkTile({ network }: { network: NetworkSummary }) {
  return (
    <Link to={`/live/network/${encodeURIComponent(network.id)}`} className="nw-tile glass-thin focusable" style={{ '--nw': networkColour(network.colour) } as CSSProperties} aria-label={`${network.name}, ${countsLabel(network)}`}>
      <NetworkMark network={network} className="nw-tile-logo" />
      <div className="nw-tile-name">{network.name}</div>
      <div className="nw-tile-count">{countsLabel(network)}</div>
      {network.thumbs.length > 0 && (
        <div className="nw-thumbs" aria-hidden="true">
          {network.thumbs.slice(0, 3).map((t) => <span key={t}><Pic src={t} /></span>)}
        </div>
      )}
    </Link>
  );
}

/** The phone's compact tile: just the logo on the network colour. */
export function NetworkSquare({ network }: { network: NetworkSummary }) {
  return (
    <Link to={`/live/network/${encodeURIComponent(network.id)}`} className="nw-square glass-thin focusable" style={{ '--nw': networkColour(network.colour) } as CSSProperties} aria-label={network.name}>
      <NetworkMark network={network} showName />
    </Link>
  );
}

/** The "on now" billboard: a live airing, with Watch, Record and the network it is on. */
export function OnNowBillboard({ featured, now, canRecord }: { featured: Featured; now: number; canRecord: boolean }) {
  const { channel, programme: p } = featured;
  const schedule = useSchedule();
  const [imgOk, setImgOk] = useState(false);
  useAmbient(p.icon, null);
  const rec = p.recordingState && p.recordingState !== 'cancelled' ? p.recordingState : schedule.isSuccess ? 'scheduled' : null;
  const meta = [p.categories[0], `started ${fmtTime(p.start)}`, `until ${fmtTime(p.stop)}`].filter(Boolean).join(' · ');
  const net = channel.network;
  return (
    <section className="billboard ltv-bb glass" aria-label="On now" style={{ '--nw': networkColour(net?.colour ?? null) } as CSSProperties}>
      <div className="bb-art" aria-hidden="true">{p.icon && <img src={p.icon} alt="" className={imgOk ? 'is-loaded' : ''} onLoad={() => setImgOk(true)} onError={() => setImgOk(false)} />}</div>
      <div className="bb-body">
        <div className="bb-kicker">
          <span className="lt-live">LIVE</span>
          <span className="ltv-bb-logo"><ChannelLogo channel={channel} fallback={<b>{channel.name}</b>} /></span>
          <span className="bb-meta">Channel {channel.number}</span>
        </div>
        <h2 className="bb-title">{p.title}</h2>
        <p className="bb-overview">{meta}{channel.next ? `. Then ${channel.next.title} at ${fmtTime(channel.next.start)}.` : '.'}</p>
        <div className="ltv-bb-bar lt-prog" aria-label={`${pct(p, now)} through`}><i style={{ width: pct(p, now) }} /></div>
        <div className="bb-actions">
          <Link to={`/live/${channel.id}`} className="btn btn-primary hero-play focusable"><IconPlay size={18} />Watch live</Link>
          {canRecord && (
            <button type="button" className="btn focusable" disabled={!!rec || schedule.isPending} onClick={() => schedule.mutate(p.id)}>
              <svg width="16" height="16" viewBox="0 0 24 24" aria-hidden="true"><circle cx="12" cy="12" r="6" fill="#ff453a" /></svg>
              {rec === 'recording' ? 'Recording' : rec ? 'Recording scheduled' : 'Record'}
            </button>
          )}
          {net && <Link to={`/live/network/${encodeURIComponent(net.id)}`} className="btn focusable">More on {net.name}</Link>}
        </div>
      </div>
    </section>
  );
}
