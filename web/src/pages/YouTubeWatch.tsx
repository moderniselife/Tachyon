import { useCallback, useEffect, useRef, useState } from 'react';
import { useServerRestart } from '../lib/serverUp';
import { RestartNotice, useRestartNotice } from '../player/RestartNotice';
import { ServerRestarting } from '../player/ServerRestarting';
import { Link, useNavigate, useParams, useSearchParams } from 'react-router-dom';
import { mediaUrl } from '../api/client';
import { fmtViews, playYouTube, reportYouTube, stopYouTube, type YtPlay } from '../api/youtube';
import { IconBack, IconFullscreen, IconInfo, IconMute, IconPause, IconPlay, IconSeekBack, IconSeekFwd, IconVolume } from '../components/Icons';
import { PipButton, usePictureInPicture } from '../components/PipButton';
import { Scrub } from '../components/Scrub';
import { isBackKey } from '../lib/focus';
import { fmtClock } from '../lib/format';
import { hasHostPlayer, onHostEvent, sendToHost } from '../lib/hostBridge';
import { preferNativeHls } from '../lib/nativeHls';
import { SlowStartNotice } from '../player/SlowStartNotice';
import { usePageTitle } from '../lib/usePageTitle';
import { playbackErrorText, stoppedFromResponse, stoppedMessage } from '../lib/playbackErrors';

const HIDE_MS = 3500;
const SEEK_S = 10;
/** How often where the profile is gets saved while playing. */
const REPORT_MS = 15_000;

/** A YouTube video, played through the server as HLS. */
function Watch({ id }: { id: string }) {
  const navigate = useNavigate();
  const [params] = useSearchParams();
  const videoRef = useRef<HTMLVideoElement>(null);
  const stageRef = useRef<HTMLDivElement>(null);
  const [play, setPlay] = useState<YtPlay | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [mediaError, setMediaError] = useState<string | null>(null);
  const [paused, setPaused] = useState(true);
  const [waiting, setWaiting] = useState(true);
  const [muted, setMuted] = useState(false);
  const [pos, setPos] = useState(0);
  const [buffered, setBuffered] = useState(0);
  const [fs, setFs] = useState(false);
  const [active, setActive] = useState(true);
  const [info, setInfo] = useState(false);
  const hideTimer = useRef<ReturnType<typeof setTimeout>>(undefined);
  const playRef = useRef<YtPlay | null>(null);
  const lastPos = useRef(0);
  // the <video> as last rendered, to let go of its stream when leaving
  const lastVideo = useRef<HTMLVideoElement | null>(null);
  useEffect(() => {
    if (videoRef.current) lastVideo.current = videoRef.current;
  });
  usePageTitle(play ? `${play.video.title} · YouTube` : 'YouTube');

  const durationS = play?.durationMs ? play.durationMs / 1000 : 0;
  const restartNotice = useRestartNotice(!!play);

  // a server restart: "Tachyon is restarting", then the video starts again where it was
  const [attempt, setAttempt] = useState(0);
  const { restarting, slow, check } = useServerRestart(() => {
    setPlay(null);
    setMediaError(null);
    setWaiting(true);
    setAttempt((a) => a + 1);
  });
  // stuck buffering after it had started: maybe the server went away
  useEffect(() => {
    if (!waiting || restarting || lastPos.current <= 0) return;
    const t = setTimeout(() => check(() => undefined), 10_000);
    return () => clearTimeout(t);
  }, [waiting, restarting, check]);

  const report = useCallback((keepalive = false) => {
    const p = playRef.current;
    if (!p || p.live || lastPos.current <= 0) return;
    void reportYouTube(p.video.id, lastPos.current, p.durationMs ? p.durationMs / 1000 : undefined, keepalive).catch((e: unknown) => {
      // an admin stopped this video: leave with their message
      const gone = stoppedMessage(e);
      if (gone !== null) stoppedRef.current(gone);
    });
  }, []);
  const stoppedRef = useRef<(message: string) => void>(() => undefined);
  const stoppedHandled = useRef(false);

  // start the video
  useEffect(() => {
    let cancelled = false;
    const t = Number(params.get('t'));
    // after a server restart: carry on where it was
    const body = attempt > 0 && lastPos.current > 0
      ? { startS: lastPos.current }
      : Number.isFinite(t) && t > 0 ? { startS: t } : params.get('restart') ? { restart: true } : {};
    playYouTube(id, body).then(
      (p) => {
        if (cancelled) {
          void stopYouTube(p.id).catch(() => undefined);
          return;
        }
        playRef.current = p;
        lastPos.current = p.startMs / 1000;
        setPos(p.startMs / 1000);
        setPlay(p);
      },
      (e: Error) => !cancelled && check(() => {
        const gone = stoppedMessage(e);
        if (gone !== null) stoppedRef.current(gone);
        else setError(playbackErrorText(e, "The video couldn't be started."));
      }),
    );
    const leave = () => {
      report(true);
      const p = playRef.current;
      if (p) void stopYouTube(p.id).catch(() => undefined);
    };
    window.addEventListener('pagehide', leave);
    return () => {
      cancelled = true;
      window.removeEventListener('pagehide', leave);
      leave();
      playRef.current = null;
      const v = lastVideo.current;
      if (v) {
        v.pause();
        v.removeAttribute('src');
        v.load();
      }
    };
  }, [id, attempt]); // eslint-disable-line react-hooks/exhaustive-deps

  // save progress now and then while playing
  useEffect(() => {
    if (!play || play.live) return;
    const t = setInterval(() => {
      if (!videoRef.current?.paused || hasHostPlayer()) report();
    }, REPORT_MS);
    return () => clearInterval(t);
  }, [play, report]);

  // the Xbox app's own player
  useEffect(() => {
    if (!hasHostPlayer() || !play) return;
    const url = mediaUrl(play.hlsUrl);
    if (!url) return;
    const off = onHostEvent((e) => {
      if (e.type === 'progress') lastPos.current = e.positionMs / 1000;
      else if (e.type === 'closed') {
        if (e.positionMs > 0) lastPos.current = e.positionMs / 1000;
        report();
        navigate(-1);
      } else if (e.type === 'ended') {
        lastPos.current = durationS || lastPos.current;
        report();
        navigate(-1);
      } else if (e.type === 'error') setMediaError(e.message);
    });
    sendToHost({ type: 'play', url: new URL(url, window.location.origin).toString(), hls: true, startMs: play.startMs, durationMs: play.durationMs ?? undefined, live: play.live, title: play.video.title, subtitle: play.video.channel ?? undefined });
    return () => {
      off();
      sendToHost({ type: 'stop' });
    };
  }, [play, navigate, report, durationS]);

  // hls.js (or the browser's own HLS)
  useEffect(() => {
    const v = videoRef.current;
    if (hasHostPlayer() || !play || !v) return;
    const url = mediaUrl(play.hlsUrl);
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
      const h = new Hls(play.live ? { liveSyncDurationCount: 3 } : { startPosition: play.startMs / 1000, maxBufferLength: 60 });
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
          const why = `The video stopped (${d.details}).`;
          check(() => setMediaError(why));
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
  }, [play, check]);

  const wake = useCallback(() => {
    setActive(true);
    clearTimeout(hideTimer.current);
    hideTimer.current = setTimeout(() => setActive(false), HIDE_MS);
  }, []);
  useEffect(() => {
    wake();
    return () => clearTimeout(hideTimer.current);
  }, [wake]);

  const toggle = useCallback(() => {
    const v = videoRef.current;
    if (!v) return;
    if (v.paused) void v.play();
    else v.pause();
  }, []);
  const seekTo = useCallback((s: number) => {
    const v = videoRef.current;
    if (!v) return;
    // only what the server has remuxed so far can be reached
    const end = v.seekable.length ? v.seekable.end(v.seekable.length - 1) : s;
    v.currentTime = Math.max(0, Math.min(s, end - 0.5));
  }, []);
  const seekBy = useCallback((d: number) => seekTo((videoRef.current?.currentTime ?? 0) + d), [seekTo]);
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
  stoppedRef.current = (message: string) => {
    if (stoppedHandled.current) return;
    stoppedHandled.current = true;
    videoRef.current?.pause();
    navigate('/youtube', { replace: true, state: { stopMessage: message } });
  };
  const goBack = useCallback(() => {
    if (window.history.length > 1) navigate(-1);
    else navigate('/youtube');
  }, [navigate]);
  const { toggle: togglePip } = usePictureInPicture(videoRef, play?.id);

  useEffect(() => {
    const key = (e: KeyboardEvent) => {
      wake();
      const tgt = e.target as HTMLElement | null;
      if (tgt?.closest('.scrub')) return;
      if (e.key === ' ' || e.key === 'k' || e.key === 'MediaPlayPause') toggle();
      else if (e.key === 'ArrowLeft' || e.key === 'j' || e.key === 'MediaRewind') seekBy(-SEEK_S);
      else if (e.key === 'ArrowRight' || e.key === 'l' || e.key === 'MediaFastForward') seekBy(SEEK_S);
      else if (e.key === 'f') toggleFs();
      else if (e.key === 'm') setMuted((m) => !m);
      else if (e.key === 'p') togglePip();
      else if (e.key === 'i') setInfo((x) => !x);
      else if (e.key === 'Escape' && info) setInfo(false);
      else if (isBackKey(e) || e.key === 'Escape') goBack();
      else return;
      e.preventDefault();
    };
    window.addEventListener('keydown', key);
    return () => window.removeEventListener('keydown', key);
  }, [wake, toggle, seekBy, toggleFs, togglePip, goBack, info]);

  useEffect(() => {
    if (videoRef.current) videoRef.current.muted = muted;
  }, [muted, play]);

  if (restarting) {
    return <div className="player"><ServerRestarting slow={slow} live={!!play?.live} atMs={lastPos.current * 1000} title={play?.video.title ?? 'the video'} onLeave={goBack} /></div>;
  }
  if (error) {
    return (
      <div className="player-msg" role="alert">
        <p>{error}</p>
        <button type="button" className="btn focusable" onClick={goBack}>Back</button>
      </div>
    );
  }
  const v = play?.video;
  const meta = [v?.channel, fmtViews(v?.viewCount), v?.uploadDate ? new Date(`${v.uploadDate}T00:00:00`).toLocaleDateString() : null].filter(Boolean);
  const total = durationS || pos;
  return (
    <div className={`player yt-player ${active || info ? 'is-active' : 'is-idle'} ${fs ? 'is-fs' : ''}`} ref={stageRef} tabIndex={-1} onPointerMove={wake} onPointerDown={wake}>
      <RestartNotice notice={restartNotice} />
      {play && !hasHostPlayer() && (
        <video
          ref={videoRef}
          className="pl-video"
          playsInline
          x-webkit-airplay="allow"
          autoPlay
          onClick={toggle}
          onDoubleClick={toggleFs}
          onPlay={() => setPaused(false)}
          onPlaying={() => { setPaused(false); setWaiting(false); }}
          onPause={() => { setPaused(true); report(); }}
          onWaiting={() => setWaiting(true)}
          onCanPlay={() => setWaiting(false)}
          onTimeUpdate={(e) => {
            const el = e.currentTarget;
            setPos(el.currentTime);
            if (el.currentTime > 0) lastPos.current = el.currentTime;
            if (el.buffered.length) setBuffered(el.buffered.end(el.buffered.length - 1));
          }}
          onEnded={() => { lastPos.current = durationS || lastPos.current; report(); }}
          onError={() => check(() => setMediaError("This browser couldn't play the video."))}
        />
      )}
      {mediaError && <div className="pl-nomedia" role="alert"><strong>Playback failed</strong><span>{mediaError}</span></div>}
      {(!play || (waiting && !mediaError)) && !hasHostPlayer() && <div className="pl-spinner" role="status" aria-label={play ? 'Buffering' : 'Starting the video'} />}
      <SlowStartNotice starting={!error && !mediaError && !hasHostPlayer() && (!play || (waiting && pos <= 0))} />
      {!play && <p className="pl-tuning" aria-live="polite">Getting the video from YouTube…</p>}

      <div className="pl-top pl-controls" aria-hidden={!active}>
        <Link to="/youtube" onClick={(e) => { e.preventDefault(); goBack(); }} className="pl-back focusable" aria-label="Back"><IconBack size={24} /></Link>
        <div className="pl-titles">
          <span className="pl-t1">{v?.title ?? ' '}</span>
          <span className="pl-t2">{meta.join(' · ')}</span>
        </div>
      </div>

      {info && v && (
        <aside className="yt-info glass" aria-label="About this video">
          <h2>{v.title}</h2>
          {v.channelId && <Link to={`/youtube/channel/${v.channelId}`} className="btn focusable">{v.channel ?? 'Channel'}</Link>}
          <p className="lt-muted">{meta.join(' · ')}{v.likeCount != null ? ` · ${v.likeCount.toLocaleString()} likes` : ''}</p>
          {v.chapters.length > 0 && (
            <ol className="yt-chapters">
              {v.chapters.map((c) => (
                <li key={c.start}><button type="button" className="focusable" onClick={() => seekTo(c.start)}>{fmtClock(c.start * 1000)} · {c.title}</button></li>
              ))}
            </ol>
          )}
          {v.description && <p className="yt-desc">{v.description}</p>}
        </aside>
      )}

      {active && paused && play && !waiting && !mediaError && !hasHostPlayer() && (
        <button type="button" className="pl-hugeplay focusable" aria-label="Play" onClick={toggle}><IconPlay size={44} /></button>
      )}

      <div className="pl-bottom pl-controls" aria-hidden={!active}>
        {play && !play.live && (
          <Scrub pos={pos * 1000} dur={total * 1000} buffered={buffered * 1000} onSeek={(ms) => seekTo(ms / 1000)} chapters={v?.chapters.map((c) => ({ startMs: c.start * 1000, endMs: c.end * 1000, title: c.title }))} />
        )}
        <div className="pl-row">
          <button type="button" className="pl-btn pl-play focusable" aria-label={paused ? 'Play' : 'Pause'} onClick={toggle}>{paused ? <IconPlay size={24} /> : <IconPause size={24} />}</button>
          {play && !play.live && (
            <>
              <button type="button" className="pl-btn focusable" aria-label={`Back ${SEEK_S} seconds`} onClick={() => seekBy(-SEEK_S)}><IconSeekBack size={22} /></button>
              <button type="button" className="pl-btn focusable" aria-label={`Forward ${SEEK_S} seconds`} onClick={() => seekBy(SEEK_S)}><IconSeekFwd size={22} /></button>
            </>
          )}
          <button type="button" className="pl-btn focusable" aria-label={muted ? 'Unmute' : 'Mute'} onClick={() => setMuted((m) => !m)}>{muted ? <IconMute size={22} /> : <IconVolume size={22} />}</button>
          <span className="pl-time">{play?.live ? 'LIVE' : `${fmtClock(pos * 1000)} / ${fmtClock(total * 1000)}`}</span>
          <span className="pl-spacer" />
          <PipButton video={videoRef} dep={play?.id} />
          <button type="button" className="pl-btn focusable" aria-label="About this video" aria-pressed={info} onClick={() => setInfo((x) => !x)}><IconInfo size={22} /></button>
          <button type="button" className="pl-btn focusable" aria-label={fs ? 'Exit fullscreen' : 'Fullscreen'} onClick={toggleFs}><IconFullscreen size={22} /></button>
        </div>
      </div>
    </div>
  );
}

export default function YouTubeWatch() {
  const { id = '' } = useParams();
  return <Watch key={id} id={id} />;
}
