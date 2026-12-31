import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { preferNativeHls } from '../lib/nativeHls';
import { Link, useNavigate, useParams } from 'react-router-dom';
import { api, getToken, mediaUrl } from '../api/client';
import { fmtTime, useNeighbours, type LivePlaySession } from '../api/livetv';
import { CastButtons } from '../components/CastButton';
import { PipButton, usePictureInPicture } from '../components/PipButton';
import { GuideOverlay } from '../livetv/GuideOverlay';
import { IconBack, IconFullscreen, IconMute, IconPause, IconPlay, IconShare, IconVolume } from '../components/Icons';
import { shareLink } from '../lib/shareLink';
import { useServerRestart } from '../lib/serverUp';
import { RestartNotice, useRestartNotice } from '../player/RestartNotice';
import { useLiveParty } from '../player/useLiveParty';
import { WatchTogether } from '../player/WatchTogether';
import { ServerRestarting } from '../player/ServerRestarting';
import { appLink, canOpenInApp } from '../lib/appLink';
import { castLoad, castPlayPause, castSetVolume, castSource, castStopMedia, castToggleMute, endCastSession, isLocalOrigin } from '../lib/cast';
import { clientProfile } from '../lib/capabilities';
import { hasHostPlayer, onHostEvent, sendToHost } from '../lib/hostBridge';
import { useCast } from '../lib/useCast';
import { progressAt } from '../lib/guide';
import { usePageTitle } from '../lib/usePageTitle';
import { SlowStartNotice } from '../player/SlowStartNotice';
import { CHANNEL_UNAVAILABLE, SLOW_SOURCE_MS, SOURCE_SLOW, playbackErrorText, probeStopped, stoppedFromResponse, stoppedMessage } from '../lib/playbackErrors';

const HIDE_MS = 3500;

/** Live channel playback: the Player page's chrome with hls.js in live mode and channel surfing. */
function LivePlayerInner({ id }: { id: string }) {
  const navigate = useNavigate();
  const videoRef = useRef<HTMLVideoElement>(null);
  const stageRef = useRef<HTMLDivElement>(null);
  const sessionRef = useRef<LivePlaySession | null>(null);
  // the channels either side of this one, for up and down (not the whole list: thousands)
  const { data: channels } = useNeighbours(id, null);
  const [session, setSession] = useState<LivePlaySession | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [mediaError, setMediaError] = useState<string | null>(null);
  const [paused, setPaused] = useState(true);
  const [waiting, setWaiting] = useState(true);
  const [muted, setMuted] = useState(false);
  const [fs, setFs] = useState(false);
  const [active, setActive] = useState(true);
  // The guide over the picture (the Guide button, or g): channels change without leaving.
  const [guideOpen, setGuideOpen] = useState(false);
  const [shared, setShared] = useState<string | null>(null);
  const closeGuide = useCallback(() => setGuideOpen(false), []);
  const hideTimer = useRef<ReturnType<typeof setTimeout>>(undefined);
  const cast = useCast();
  const [casting, setCasting] = useState(false);
  const [castError, setCastError] = useState<string | null>(null);
  const castingRef = useRef(false);
  const stoppedRef = useRef<(message: string) => void>(() => undefined);
  const stoppedHandled = useRef(false);
  const noMedia = !!session && session.url.startsWith('mock:');

  // Leaving the player: drop the stream now. A <video> taken out of the page keeps its connection
  // open until it is garbage-collected, and the browser only allows six per server.
  const lastVideo = useRef<HTMLVideoElement | null>(null);
  useEffect(() => {
    if (videoRef.current) lastVideo.current = videoRef.current;
  });
  useEffect(() => () => {
    const v = lastVideo.current;
    if (!v) return;
    v.pause();
    v.removeAttribute('src');
    v.load();
  }, []);

  const channel = session?.channel ?? channels?.find((c) => c.id === id);

  // A tuner that accepts the channel but never sends a picture would leave the spinner up for
  // good: after 25 s of nothing, say so instead.
  const started = useRef(false);
  useEffect(() => {
    started.current = false;
  }, [session]);
  useEffect(() => {
    if (!session || noMedia || casting || mediaError) return;
    const t = setTimeout(() => {
      if (!started.current) {
        setMediaError(CHANNEL_UNAVAILABLE);
      }
    }, 25_000);
    return () => clearTimeout(t);
  }, [session, noMedia, casting, mediaError, channel]);
  usePageTitle(channel ? `${channel.name} · Live` : 'Live TV');

  const stop = useCallback(() => {
    const s = sessionRef.current;
    sessionRef.current = null;
    if (castingRef.current) {
      castingRef.current = false;
      castStopMedia();
    }
    if (s) void api.post(`/livetv/sessions/${s.id}/stop`, {}, { keepalive: true }).catch(() => undefined);
  }, []);

  // Tuners can take a while to hand over a first picture: say so rather than leave a bare spinner.
  const [slowStart, setSlowStart] = useState(false);
  const restartNotice = useRestartNotice(!!session);
  // Waiting for a picture for 10 s: the source is slow.
  const [slowBuffer, setSlowBuffer] = useState(false);
  useEffect(() => {
    if (!waiting || paused) { setSlowBuffer(false); return; }
    const t = setTimeout(() => setSlowBuffer(true), SLOW_SOURCE_MS);
    return () => clearTimeout(t);
  }, [waiting, paused]);
  const party = useLiveParty(id);
  // a server restart: "Tachyon is restarting", then the channel starts again by itself
  const [attempt, setAttempt] = useState(0);
  const { restarting, slow, check } = useServerRestart(() => {
    sessionRef.current = null;
    started.current = false;
    setSession(null);
    setMediaError(null);
    setWaiting(true);
    setAttempt((a) => a + 1);
  });
  // stuck buffering after it had started: maybe the server went away
  useEffect(() => {
    if (!waiting || !started.current || restarting) return;
    const t = setTimeout(() => check(() => undefined), 10_000);
    return () => clearTimeout(t);
  }, [waiting, restarting, check]);
  useEffect(() => {
    setSlowStart(false);
    if (session) return;
    const t = setTimeout(() => setSlowStart(true), SLOW_SOURCE_MS);
    return () => clearTimeout(t);
  }, [id, session]);

  // A start that never answers: give up after 75 s (the server allows 45 s and one retry).
  useEffect(() => {
    if (session || error || restarting) return;
    const t = setTimeout(() => setError(CHANNEL_UNAVAILABLE), 75_000);
    return () => clearTimeout(t);
  }, [id, session, error, channel, restarting]);

  // start (or join) the live stream
  useEffect(() => {
    let cancelled = false;
    api.post<LivePlaySession>(`/livetv/channels/${id}/play`, { profile: clientProfile() }).then(
      (s) => {
        if (cancelled) {
          void api.post(`/livetv/sessions/${s.id}/stop`, {}).catch(() => undefined);
          return;
        }
        sessionRef.current = s;
        setSession(s);
        if (s.url.startsWith('mock:')) setWaiting(false);
      },
      (e: Error) => !cancelled && check(() => {
        const gone = stoppedMessage(e);
        if (gone !== null) stoppedRef.current(gone);
        else setError(playbackErrorText(e, 'Could not start the channel'));
      }),
    );
    const leave = () => stop();
    window.addEventListener('pagehide', leave);
    return () => {
      cancelled = true;
      window.removeEventListener('pagehide', leave);
      stop();
    };
  }, [id, stop, attempt, check]);

  // Connected to a Cast device: the channel's HLS URL goes to the receiver (the session id is its credential).
  useEffect(() => {
    if (!cast.connected || !session || noMedia) return;
    if (isLocalOrigin(window.location.origin)) {
      setCastError('Open Tachyon at its network address (not localhost) so the Cast device can reach the server.');
      endCastSession();
      return;
    }
    let cancelled = false;
    videoRef.current?.pause();
    castingRef.current = true;
    setCasting(true);
    setCastError(null);
    const c = session.channel;
    const now = session.now;
    void castLoad({
      source: castSource({ url: session.url, hlsUrl: session.hlsUrl, method: session.method, mime: session.mime }, window.location.origin, getToken()),
      live: true,
      title: `${c.number} ${c.name}`,
      subtitle: now?.title,
    }).catch((e: unknown) => {
      if (cancelled) return;
      castingRef.current = false;
      setCasting(false);
      setCastError(e instanceof Error ? e.message : 'Could not start casting');
      endCastSession();
    });
    return () => { cancelled = true; };
  }, [cast.connected, session?.id]); // eslint-disable-line react-hooks/exhaustive-deps
  useEffect(() => {
    if (cast.connected || !castingRef.current) return;
    castingRef.current = false;
    setCasting(false);
    void videoRef.current?.play().catch(() => undefined);
  }, [cast.connected]);

  // Native host (Xbox app): its full-screen player takes the live HLS stream; closing it leaves the channel.
  useEffect(() => {
    if (!hasHostPlayer() || !session || noMedia) return;
    const url = mediaUrl(session.hlsUrl);
    if (!url) return;
    const off = onHostEvent((e) => {
      if (e.type === 'closed') navigate(-1);
      else if (e.type === 'error') setMediaError(e.message);
    });
    sendToHost({ type: 'play', url: new URL(url, window.location.origin).toString(), hls: true, startMs: 0, live: true, title: session.channel.name });
    return () => {
      off();
      sendToHost({ type: 'stop' });
    };
  }, [session, noMedia, navigate]);

  // hls.js in live mode: stay near the live edge, no VOD seeking
  useEffect(() => {
    const v = videoRef.current;
    if (hasHostPlayer() || !session || !v || noMedia) return;
    const url = mediaUrl(session.hlsUrl);
    if (!url) return;
    if (preferNativeHls((t) => v.canPlayType(t))) {
      v.src = url;
      return;
    }
    let hls: { destroy(): void } | null = null;
    let gone = false;
    void import('hls.js').then(({ default: Hls }) => {
      if (gone) return;
      if (!Hls.isSupported()) {
        setMediaError("This browser can't play HLS streams.");
        return;
      }
      const h = new Hls({ liveSyncDurationCount: 2, liveMaxLatencyDurationCount: 8, maxBufferLength: 20, backBufferLength: 20, lowLatencyMode: false });
      let recovered = false;
      h.on(Hls.Events.ERROR, (_e, d) => {
        if (!d.fatal) return;
        const gone = stoppedFromResponse(d.response);
        if (gone !== null) {
          stoppedRef.current(gone);
          return;
        }
        if (d.type === Hls.ErrorTypes.MEDIA_ERROR && !recovered) {
          recovered = true;
          h.recoverMediaError();
        } else {
          check(() => setMediaError(CHANNEL_UNAVAILABLE));
        }
      });
      h.loadSource(url);
      h.attachMedia(v);
      hls = h;
    });
    return () => {
      gone = true;
      hls?.destroy();
    };
  }, [session, noMedia, check]);

  const wake = useCallback(() => {
    setActive(true);
    clearTimeout(hideTimer.current);
    hideTimer.current = setTimeout(() => setActive(false), HIDE_MS);
  }, []);
  useEffect(() => {
    wake();
    return () => clearTimeout(hideTimer.current);
  }, [wake]);

  const idx = useMemo(() => (channels ?? []).findIndex((c) => c.id === id), [channels, id]);
  const surf = useCallback(
    (d: number) => {
      if (!channels?.length) return;
      const n = channels[(Math.max(0, idx) + d + channels.length) % channels.length];
      if (n && n.id !== id) navigate(`/live/${n.id}`, { replace: true });
    },
    [channels, idx, id, navigate],
  );

  const toggle = useCallback(() => {
    if (castingRef.current) {
      castPlayPause();
      return;
    }
    const v = videoRef.current;
    if (!v) return;
    if (v.paused) void v.play();
    else v.pause();
  }, []);
  const toggleFs = useCallback(() => {
    const el = stageRef.current;
    if (!el) return;
    if (document.fullscreenElement) void document.exitFullscreen();
    else void el.requestFullscreen?.();
  }, []);
  useEffect(() => {
    const on = () => setFs(!!document.fullscreenElement);
    document.addEventListener('fullscreenchange', on);
    return () => document.removeEventListener('fullscreenchange', on);
  }, []);
  const goBack = useCallback(() => navigate('/live'), [navigate]);
  // An admin stopped this stream: leave the channel and show their message on the guide.
  stoppedRef.current = (message: string) => {
    if (stoppedHandled.current) return;
    stoppedHandled.current = true;
    videoRef.current?.pause();
    navigate('/live', { replace: true, state: { stopMessage: message } });
  };

  const toggleMute = useCallback(() => {
    if (castingRef.current) castToggleMute();
    else setMuted((m) => !m);
  }, []);
  const { toggle: togglePip } = usePictureInPicture(videoRef, session?.id);
  useEffect(() => {
    const key = (e: KeyboardEvent) => {
      wake();
      if (guideOpen) {
        // the guide has the arrow keys; Escape or g closes it
        if (e.key === 'Escape' || e.key === 'g' || e.key === 'Backspace') {
          setGuideOpen(false);
          e.preventDefault();
        }
        return;
      }
      if (e.key === 'g' || e.key === 'Guide') setGuideOpen(true);
      else if (e.key === 'p') togglePip();
      else if (e.key === 'ArrowUp' || e.key === 'PageUp' || e.key === 'ChannelUp') surf(-1);
      else if (e.key === 'ArrowDown' || e.key === 'PageDown' || e.key === 'ChannelDown') surf(1);
      else if (e.key === ' ' || e.key === 'k') toggle();
      else if (e.key === 'f') toggleFs();
      else if (e.key === 'm') toggleMute();
      else if (e.key === 'Escape' || e.key === 'Backspace') goBack();
      else return;
      e.preventDefault();
    };
    window.addEventListener('keydown', key);
    return () => window.removeEventListener('keydown', key);
  }, [surf, toggle, toggleFs, goBack, wake, toggleMute, guideOpen, togglePip]);

  useEffect(() => {
    if (videoRef.current) videoRef.current.muted = muted;
  }, [muted, session]);

  if (restarting) {
    return <div className="player"><ServerRestarting slow={slow} live atMs={0} title={channel?.name ?? 'the channel'} onLeave={goBack} /></div>;
  }
  if (error) {
    return (
      <div className="player-msg" role="alert">
        <p>{error}</p>
        <Link to="/live" className="btn focusable">Back to Live TV</Link>
      </div>
    );
  }
  const now = session?.now ?? channel?.now ?? null;
  const next = session?.next ?? channel?.next ?? null;
  return (
    <div className={`player ${active || guideOpen || !session || mediaError ? 'is-active' : 'is-idle'} ${fs ? 'is-fs' : ''} ${guideOpen ? 'has-guide' : ''}`} ref={stageRef} tabIndex={-1} onPointerMove={wake} onPointerDown={wake}>
      <RestartNotice notice={restartNotice} />
      {session && !noMedia && (
        <video
          ref={videoRef}
          className="pl-video"
          playsInline
          x-webkit-airplay="allow"
          autoPlay
          onClick={toggle}
          onDoubleClick={toggleFs}
          onPlay={() => !castingRef.current && setPaused(false)}
          onPlaying={(e) => { if (castingRef.current) { e.currentTarget.pause(); return; } started.current = true; setPaused(false); setWaiting(false); }}
          onTimeUpdate={(e) => { if (!e.currentTarget.paused && e.currentTarget.currentTime > 0) { started.current = true; setWaiting(false); } }}
          onPause={() => !castingRef.current && setPaused(true)}
          onWaiting={() => setWaiting(true)}
          onCanPlay={() => setWaiting(false)}
          onError={() => {
            const url = session ? mediaUrl(session.hlsUrl) : null;
            const fail = () => check(() => setMediaError(CHANNEL_UNAVAILABLE));
            if (!url) fail();
            else void probeStopped(url).then((gone) => (gone !== null ? stoppedRef.current(gone) : fail()));
          }}
        />
      )}
      {casting && <div className="pl-casting" role="status"><strong>Casting to {cast.device ?? 'your device'}</strong><span>{channel ? `${channel.number} ${channel.name}` : 'Live TV'}</span></div>}
      {castError && <div className="pl-nomedia" role="alert"><strong>Couldn't cast</strong><span>{castError}</span></div>}
      {noMedia && <div className="pl-nomedia" role="status"><strong>No media in mock mode</strong><span>The mock API has no live stream to play.</span></div>}
      {mediaError && (
        <div className="pl-nomedia" role="alert">
          <strong>Playback failed</strong>
          <span>{mediaError}</span>
          <span className="pl-msg-acts">
            <button type="button" className="btn focusable" onClick={goBack} autoFocus>Back to Live TV</button>
            <button type="button" className="btn focusable" onClick={() => window.location.reload()}>Try again</button>
          </span>
        </div>
      )}
      {session && !noMedia && waiting && !casting && !mediaError && <div className="pl-spinner" role="status" aria-label="Buffering" />}
      {session && !noMedia && waiting && slowBuffer && started.current && !casting && !mediaError && <div className="pl-slow" role="status" aria-live="polite">{SOURCE_SLOW}</div>}
      {!session && !error && <div className="pl-spinner" role="status" aria-label="Starting channel" />}
      {!session && !error && (
        <div className="pl-tuning" aria-live="polite">
          <p>{`Tuning${channel ? ` ${channel.name}` : ''}…`}</p>
          {slowStart && <button type="button" className="btn focusable" onClick={goBack}>Cancel</button>}
        </div>
      )}
      <SlowStartNotice starting={!error && !mediaError && !casting && !noMedia && (!session || (waiting && !started.current))} />

      <div className="pl-top pl-controls" aria-hidden={!active}>
        <Link to="/live" onClick={(e) => { e.preventDefault(); goBack(); }} className="pl-back focusable" aria-label="Back to guide"><IconBack size={24} /></Link>
        <div className="pl-titles">
          <span className="pl-t1">{channel ? `${channel.number} ${channel.name}` : ' '}</span>
          <span className="pl-t2">{now ? `${now.title}${now.subtitle ? ` · ${now.subtitle}` : ''}` : 'Live'}</span>
        </div>
        {session && <span className="ll-mode">{session.method === 'remux' ? 'Direct stream' : 'Transcode'}</span>}
      </div>

      {guideOpen && <GuideOverlay channel={channel} onClose={closeGuide} />}
      <div className="pl-bottom pl-controls" aria-hidden={!active}>
        {now && (
          <div className="ll-now">
            <span className="ll-badge">LIVE</span>
            <span className="ll-time">{fmtTime(now.start)}</span>
            <span className="ll-bar" aria-hidden="true"><i style={{ width: `${progressAt(now, Date.now()) * 100}%` }} /></span>
            <span className="ll-time">{fmtTime(now.stop)}</span>
          </div>
        )}
        <div className="pl-row">
          <button type="button" className="pl-btn pl-play focusable" aria-label={(casting ? cast.paused : paused) ? 'Play' : 'Pause'} onClick={toggle}>{(casting ? cast.paused : paused) ? <IconPlay size={24} /> : <IconPause size={24} />}</button>
          <button type="button" className="pl-btn focusable" aria-label="Previous channel" onClick={() => surf(-1)}>CH −</button>
          <button type="button" className="pl-btn focusable" aria-label="Next channel" onClick={() => surf(1)}>CH +</button>
          <button type="button" className="pl-btn focusable" aria-label={(casting ? cast.muted : muted) ? 'Unmute' : 'Mute'} onClick={toggleMute}>{(casting ? cast.muted : muted) ? <IconMute size={22} /> : <IconVolume size={22} />}</button>
          {casting && <input type="range" className="pl-vol focusable" aria-label="Volume" min={0} max={1} step={0.05} value={cast.muted ? 0 : cast.volume} onChange={(e) => castSetVolume(Number(e.target.value))} />}
          <span className="pl-time">{next ? `Next ${fmtTime(next.start)} · ${next.title}` : ''}</span>
          <span className="pl-spacer" />
          <CastButtons media={videoRef} dep={session?.id} />
          <PipButton video={videoRef} dep={session?.id} />
          <button type="button" className="pl-btn focusable" aria-label={shared ?? 'Share this channel'} onClick={() => void shareLink(`${window.location.origin}/live/${id}`, channel?.name ?? 'Live TV', `Watch ${channel?.name ?? 'this channel'} live on Tachyon`).then((r) => { setShared(r === 'copied' ? 'Link copied' : r === 'failed' ? 'Couldn\u2019t share' : null); window.setTimeout(() => setShared(null), 3000); })}>
            <IconShare size={22} /><span className="pl-btn-l">{shared ?? 'Share'}</span>
          </button>
          {canOpenInApp() && <a className="pl-btn focusable" href={appLink('live', id)}>Open in app</a>}
          <WatchTogether live {...party} />
          <button type="button" className="pl-btn focusable" aria-pressed={guideOpen} onClick={() => setGuideOpen((g) => !g)}>Guide</button>
          <button type="button" className="pl-btn focusable" aria-label={fs ? 'Exit fullscreen' : 'Fullscreen'} onClick={toggleFs}><IconFullscreen size={22} /></button>
        </div>
      </div>
    </div>
  );
}

export default function LivePlayer() {
  const { id = '' } = useParams();
  // Remount per channel so surfing starts a fresh session.
  return <LivePlayerInner key={id} id={id} />;
}
