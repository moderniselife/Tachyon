import { useQueryClient } from '@tanstack/react-query';
import { SUB_STEP_MS, applyTiming, nudge, syncSubtitleTracks, timingLabel } from '../lib/subtitleTiming';

import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { preferNativeHls } from '../lib/nativeHls';
import { nextResumeAction } from '../lib/resumeWatch';
import { useWatchParty } from '../player/useWatchParty';
import { ServerRestarting } from '../player/ServerRestarting';
import { serverState, waitForServer, type ServerState } from '../lib/serverUp';
import { RestartNotice, useRestartNotice } from '../player/RestartNotice';
import { PartyStrip, WatchTogether } from '../player/WatchTogether';
import { Link, useLocation, useNavigate } from 'react-router-dom';
import { usePlayDock } from '../player/dockContext';
import { api, getToken, mediaUrl } from '../api/client';
import { useAiStatus, usePreferences } from '../api/ai';
import { useDub } from '../player/useDub';
import { realAudioTracks } from '../lib/dub';
import { useSubtitlesStatus, type SubtitleDownload } from '../api/subtitles';
import type { EpisodeCard, PlayRequest, PlaySession, PlaySubtitle, PlayTrack, QualityAdvice, QualityReport, QualitySetting, QueueStep } from '../api/types';
import { bufferAheadMs, lineEstimateKbps, loadQuality, parseQuality, saveQuality, StallMeter } from '../lib/quality';
import { activeSkip } from '../lib/markers';
import { isEpisode } from '../api/types';
import { useCourse, useCourseSpeed, type CourseResource } from '../api/courses';
import { Resources } from './Course';
import { Art } from '../components/Art';
import { CastButtons } from '../components/CastButton';
import { PipButton, togglePictureInPicture } from '../components/PipButton';
import { IconAudio, IconBack, IconFullscreen, IconMinimize, IconClose, IconInfo, IconStats, IconPause, IconPlay, IconSeekBack, IconSeekFwd, IconSubtitles, IconMute, IconVolume, IconQueue, IconDownload, IconMore } from '../components/Icons';
import { FindSubtitles } from '../components/FindSubtitles';
import { Menu, type MenuItem } from '../components/Menu';
import { TestConnectionButton } from '../components/ConnectionTest';
import { StatsForNerds, useStatsCollector } from '../components/StatsForNerds';
import { ThroughputMeter } from '../lib/playbackStats';
import { Scrub } from '../components/Scrub';
import { Skel } from '../components/Skeleton';
import { progressLabel, translateTargets } from '../lib/ai';
import { useGeneratedTracks } from '../lib/aiSubtitles';
import { clientProfile } from '../lib/capabilities';
import { hasHostPlayer, onHostEvent, sendToHost } from '../lib/hostBridge';
import { loadStillSettings, looksLikeHostInteraction, sleepChoiceLabel, sleepTimer, SLEEP_CHOICES, stillWatching, STILL_ANSWER_SECS } from '../lib/sleepAndWatch';
import {
  activeTrackIds, castLoad, castPlayPause, castProfile, castSeek, castSetSubtitles, castSetVolume, castSource, castStopMedia, castToggleMute, endCastSession, getCastState, isLocalOrigin,
  subtitlesToCastTracks,
} from '../lib/cast';
import { useCast } from '../lib/useCast';
import { isBackKey } from '../lib/focus';
import { fmtBytes, fmtBitrate, fmtClock, fmtCodec, fmtRemaining, fmtResolution, fmtSeconds } from '../lib/format';
import { activeAudio, isBurnIn, modeLabel, usesHls } from '../lib/playback';
import { defaultSubtitleLanguage, pickDownloadedTrack } from '../lib/subtitles';
import { editionName, failoverVersion, groupByEdition, versionText } from '../lib/versions';
import { chapterAt, chapterName } from '../lib/chapters';
import { levelFactor } from '../lib/loudness';
import { useSettings } from '../lib/settings';
import { usePageTitle } from '../lib/usePageTitle';
import { SlowStartNotice } from '../player/SlowStartNotice';
import { stepLine, useStartStage } from '../lib/startStage';
import { sessionHeavy } from '../lib/slowStart';
import { SLOW_SOURCE_MS, SOURCE_SLOW, playbackErrorText, probeSessionEnded, probeStopped, sessionEndedFromResponse, stoppedFromResponse, stoppedMessage } from '../lib/playbackErrors';
import { RESUME_GIVE_UP, RESUME_SILENCE_MS, decideResume } from '../lib/resumeAfterRestart';

/** Playback speeds offered in the Audio menu. */
const SPEEDS = [0.5, 0.75, 1, 1.25, 1.5, 2];
/** A course lesson offers a wider range: people watch lectures fast. */
const COURSE_SPEEDS = [0.5, 0.75, 1, 1.25, 1.5, 1.75, 2, 2.5, 3];

// A native host (Xbox app) plays the stream in its own full-screen player; the web page only reports progress.
const HOSTED = hasHostPlayer();
/** Below this width the desktop player folds its less used buttons behind "More". */
const NARROW_QUERY = '(max-width: 860px)';
const SEEK_MS = 10_000;
const REPORT_MS = 10_000;
const NEXT_CARD_MS = 30_000;
const AUTOPLAY_SECS = 8;
const SLEEP_ENDED = 'Sleep timer ended. Playback paused.';
const NO_ANSWER = 'Nobody answered, so playback was stopped.';
const HIDE_MS = 3200;

/** Artwork for the Cast device: absolute, with the token on the query (images can't send headers). */
function absoluteArt(poster: string, origin: string): string | null {
  const u = mediaUrl(poster, 600);
  return u ? new URL(u, origin).toString() : null;
}

type VideoEx = HTMLVideoElement & { webkitEnterFullscreen?: () => void };

/** What the next play request asks for beyond the client profile. */
interface Wanted {
  audio: number | null;
  sub: number | null;
  startMs?: number;
  /** Quality for this play (kept over audio and subtitle changes); absent: the device's choice. */
  quality?: QualitySetting;
  /** Set while following the server's advice to step down. */
  qualityReason?: string;
}

const LANG: Record<string, string> = { eng: 'English', jpn: 'Japanese', spa: 'Spanish', fre: 'French', fra: 'French', ger: 'German', deu: 'German', ita: 'Italian', por: 'Portuguese', kor: 'Korean', chi: 'Chinese', zho: 'Chinese', rus: 'Russian' };

function trackLabel(t: PlayTrack): string {
  const lang = t.language ? LANG[t.language.toLowerCase()] ?? t.language.toUpperCase() : null;
  const base = t.title && lang && !t.title.toLowerCase().includes(lang.toLowerCase()) ? `${lang} · ${t.title}` : t.title ?? lang ?? `Track ${t.index}`;
  return base;
}

function subLabel(t: PlaySubtitle): string {
  const lang = t.language ? LANG[t.language.toLowerCase()] ?? t.language.toUpperCase() : null;
  const base = t.title && lang && !t.title.toLowerCase().includes(lang.toLowerCase()) ? `${lang} · ${t.title}` : t.title ?? lang ?? `Subtitle ${t.index}`;
  return t.external && !t.generated ? `${base} (file)` : base;
}

/** The conversion the person was last told about: the same one isn't repeated at every episode or track change. */
let toldConversion: string | null = null;

function FactsCard({ s, startedIn, className = '', onVersion }: { s: PlaySession; startedIn: number | null; className?: string; onVersion?: (fileId: string) => void }) {
  const video = s.video ? [fmtResolution(s.video.width, s.video.height), fmtCodec(s.video.codec), fmtBitrate(s.video.bitrateKbps)].filter(Boolean) : [];
  const vtxt = video.length > 2 ? `${video[0]} ${video[1]} · ${video[2]}` : video.join(' ') || 'Unknown';
  const rows: [string, string, boolean?][] = [
    ['Mode', modeLabel(s)],
    ['Video', vtxt],
    ['Started in', startedIn != null ? fmtSeconds(startedIn) : '…', true],
    ['Source', s.sourceLabel],
  ];
  return (
    <div className={`facts ${className}`} role="group" aria-label="Playback facts">
      <span className="facts-h">Playback</span>
      {rows.map(([k, v, hl]) => (
        <div key={k} className="facts-row"><span>{k}</span><span className={hl ? 'is-hl' : ''}>{v}</span></div>
      ))}
      {onVersion && (s.versions ?? []).length > 1 && (
        <label className="facts-row facts-version">
          <span>Version</span>
          <select className="focusable" value={s.fileId ?? ''} onChange={(e) => onVersion(e.target.value)} aria-label="Version">
            {groupByEdition(s.versions ?? []).map((g) => (
              <optgroup key={g.edition ?? ''} label={editionName(g.edition)}>
                {g.versions.map((v) => <option key={v.fileId} value={v.fileId}>{versionText(v)}</option>)}
              </optgroup>
            ))}
          </select>
        </label>
      )}
      {s.title?.id && <TestConnectionButton titleId={s.title.id} className="btn focusable facts-test" />}
      {(s.reasons ?? []).length > 0 && (
        <ul className="facts-why" aria-label="Why this mode">
          {s.reasons.map((r) => <li key={r}>{r}</li>)}
        </ul>
      )}
    </div>
  );
}

function NextCard({ next, countdown, onPlay, onCancel }: { next: EpisodeCard; countdown: number | null; onPlay: () => void; onCancel: () => void }) {
  return (
    <div className="nextcard" role="group" aria-label="Next episode">
      <Art art={next.art} variant="thumb" showTitle={false} className="nextcard-thumb" width={320} />
      <div className="nextcard-body">
        <span className="nextcard-h">{countdown !== null ? `Playing in ${countdown} s` : 'Up next'}</span>
        <span className="nextcard-t">{next.code} {'·'} {next.title}</span>
        <span className="nextcard-s">{next.ready ? 'Warmed · starts instantly' : next.showTitle}</span>
        {next.note && <span className="nextcard-s nextcard-note">{next.note}</span>}
        <div className="nextcard-actions">
          <button type="button" className="btn btn-primary focusable" onClick={onPlay}><IconPlay size={14} />Play now</button>
          {countdown !== null && <button type="button" className="btn focusable" onClick={onCancel}>Cancel</button>}
        </div>
      </div>
    </div>
  );
}

export function PlayerInner({ id }: { id: string }) {
  const dock = usePlayDock();
  const mini = dock.mini;
  const { mode, levelVolume } = useSettings();
  // The volume the viewer chose; the element plays it times the levelling factor.
  const userVol = useRef(1);
  const navigate = useNavigate();
  const qc = useQueryClient();
  // what was just played changes Home (Continue watching) and the title pages: refetch once the server has the place
  const refreshHome = useCallback(() => {
    for (const k of ['home', 'title', 'children']) void qc.invalidateQueries({ queryKey: [k] });
  }, [qc]);
  const location = useLocation();
  const search = useMemo(() => new URLSearchParams(dock.target.search), [dock.target.search]);
  const navState = dock.target.state;
  const queueId = search.get('queue');
  const fileParam = search.get('file');
  const mobile = mode === 'mobile';
  const t0 = useMemo(() => {
    const s = (navState as { t0?: number } | null)?.t0;
    const now = performance.now();
    return typeof s === 'number' && s <= now ? s : now;
  }, []);

  const [session, setSession] = useState<PlaySession | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [mediaError, setMediaError] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(() => (navState as { note?: string } | null)?.note ?? null);
  // Versions that already failed in this visit, so failover never loops.
  const failedVersions = useRef<Set<string>>(new Set());
  const [pos, setPos] = useState(0);
  const [preview, setPreview] = useState<number | null>(null);
  const [dur, setDur] = useState(0);
  const [buffered, setBuffered] = useState(0);
  const [paused, setPaused] = useState(true);
  const [waiting, setWaiting] = useState(true);
  const lastTime = useRef(-1);
  const [ended, setEnded] = useState(false);
  const endedRef = useRef(false);
  endedRef.current = ended;
  const [muted, setMuted] = useState(false);
  const [startedIn, setStartedIn] = useState<number | null>(null);
  const [visible, setVisible] = useState(true);
  const [info, setInfo] = useState(true);
  const [nerds, setNerds] = useState(false); // Stats for nerds: hidden until asked for
  // A narrow desktop window (a tablet held upright): the less used buttons fold behind a "More" button so none run off the edge.
  const [narrow, setNarrow] = useState(() => typeof window !== 'undefined' && typeof window.matchMedia === 'function' && window.matchMedia(NARROW_QUERY).matches);
  const [moreOpen, setMoreOpen] = useState(false);
  useEffect(() => {
    if (typeof window.matchMedia !== 'function') return;
    const mq = window.matchMedia(NARROW_QUERY);
    const on = () => { setNarrow(mq.matches); if (!mq.matches) setMoreOpen(false); };
    mq.addEventListener?.('change', on);
    return () => mq.removeEventListener?.('change', on);
  }, []);
  const [audioIdx, setAudioIdx] = useState<number | null>(null);
  const [subIdx, setSubIdx] = useState<number | null>(null);
  // Subtitles out of step with the picture: shown this many ms later (negative: earlier).
  const [subOffset, setSubOffset] = useState(0);
  // Playback speed; the browser keeps the voice's pitch. Kept across a stream restart.
  const [speed, setSpeed] = useState(1);
  const [countdown, setCountdown] = useState<number | null>(null);
  // "Are you still watching?" is waiting for an answer; or playback was stopped (sleep timer, no answer): where to carry on from
  const [asking, setAsking] = useState(false);
  const [halt, setHalt] = useState<{ message: string; atMs: number; ended: boolean } | null>(null);
  const haltRef = useRef(halt);
  haltRef.current = halt;
  const [nextDismissed, setNextDismissed] = useState(false);
  const [fs, setFs] = useState(false);
  const [restartKey, setRestartKey] = useState(0);
  // The server went away (a restart or an update): where to carry on from when it's back.
  const [restarting, setRestarting] = useState<number | null>(null);
  // while away: false = the server is restarting, true = it is only slow to answer
  const [slowServer, setSlowServer] = useState(false);
  const holdFor = useCallback((s: ServerState, at: number) => {
    setSlowServer(s === 'slow');
    setRestarting(at);
  }, []);
  const restartNotice = useRestartNotice(!!session);
  const posRef = useRef(0);
  const [findOpen, setFindOpen] = useState(false);
  // Opening a file on a slow remote source can take most of a minute before the first frame: the
  // notice under the spinner (SlowStartNotice) says so after 5 s and again after 20 s.
  // Stalling mid-play, once it had started: after 10 s say the source is slow.
  const [slowBuffer, setSlowBuffer] = useState(false);
  // Which step of the start the server is at (an older server says nothing: plain spinner).
  const startStage = useStartStage(session?.id ?? null, waiting && startedIn === null);

  const videoRef = useRef<VideoEx>(null);
  // in a party only once the stream has started (its resume seek and autoplay are done)
  const party = useWatchParty(id, videoRef, !!session && startedIn !== null);
  const stageRef = useRef<HTMLDivElement>(null);
  const sessionRef = useRef<PlaySession | null>(null);
  const hideTimer = useRef<number>();
  const stopped = useRef(false);
  const stoppedHandled = useRef(false);
  const visibleRef = useRef(true);
  const pausedRef = useRef(true);
  const wanted = useRef<Wanted>({ audio: null, sub: null });
  // A downloaded subtitle to select once the restarted session is in: the tracks it had before.
  const pendingSub = useRef<{ before: number[] } | null>(null);
  const restartedAt = useRef<number | null>(null);
  /** Times this play was reopened after the stream stopped coming. */
  const stallReloads = useRef(0);
  // After a restart: a new session at the same place ("Tachyon restarted, picking up where you left off").
  const [resumed, setResumed] = useState(false);
  const resumeTries = useRef(0);
  const warnedRef = useRef(false);
  const resumeTimer = useRef(0);
  const jsHls = useRef(false);
  const hlsRef = useRef<{ startLoad(position?: number): void; bandwidthEstimate?: number } | null>(null);
  const statsMeter = useRef<ThroughputMeter | null>(null);
  const nerdsRef = useRef(false);
  // The Skip intro / Skip credits / Next episode prompt when it is alone on a TV screen (see "TV prompt" below)
  const promptRef = useRef<{ alone: boolean; dismiss: () => void }>({ alone: false, dismiss: () => {} });
  const [skipDismissed, setSkipDismissed] = useState<'intro' | 'credits' | null>(null);
  const dubRestart = useRef<() => void>(() => undefined);
  // Casting: a second play session (Chromecast profile) feeds the remote player; the local video stays paused.
  const cast = useCast();
  const castSess = useRef<PlaySession | null>(null);
  const castingRef = useRef(false);
  const subRef = useRef<number | null>(null);
  const [casting, setCasting] = useState(false);
  const [castError, setCastError] = useState<string | null>(null);
  subRef.current = subIdx;

  const noMedia = !!session && session.url.startsWith('mock:');
  usePageTitle(session ? (isEpisode(session.title as EpisodeCard) ? `${(session.title as EpisodeCard).showTitle} ${(session.title as EpisodeCard).code}` : session.title.title) : 'Playing');

  // ---- create the play session (again, with a new audio track or burned-in subtitle) ----
  useEffect(() => {
    let cancelled = false;
    const w = wanted.current;
    const body: PlayRequest = { profile: clientProfile() };
    if (fileParam) body.fileId = fileParam;
    if (w.audio !== null) body.audioIndex = w.audio;
    if (w.sub !== null) body.subtitleIndex = w.sub;
    if (w.startMs !== undefined) body.startMs = Math.round(w.startMs);
    body.quality = w.quality ?? loadQuality();
    if (w.qualityReason) body.qualityReason = w.qualityReason;
    api.post<PlaySession>(`/titles/${id}/play`, body).then(
      (s) => {
        if (cancelled) return;
        stopped.current = false;
        sessionRef.current = s;
        setSession(s);
        const conversion = s.note;
        if (conversion && conversion !== toldConversion) {
          toldConversion = conversion;
          setNotice((n) => (n ? `${n} ${conversion}` : conversion));
        }
        setDur(s.durationMs ?? 0);
        setPos(s.startMs);
        setAudioIdx(activeAudio(s, w.audio)?.index ?? null);
        const added = pendingSub.current ? pickDownloadedTrack(pendingSub.current.before, s.subtitles) : undefined;
        pendingSub.current = null;
        setSubIdx(added ? added.index : restartKey > 0 ? w.sub : s.subtitles.find((t) => t.default)?.index ?? null);
        if (s.url.startsWith('mock:')) {
          setWaiting(false);
        }
      },
      (e: Error) => {
        pendingSub.current = null;
        if (cancelled) return;
        // a server that's restarting answers nothing: wait for it instead of failing
        void serverState().then((up) => {
          if (cancelled) return;
          if (up !== 'up') holdFor(up, w.startMs ?? posRef.current);
          else {
            const gone = stoppedMessage(e);
            if (gone !== null) stoppedRef.current(gone);
            else setError(playbackErrorText(e, 'Could not start playback'));
          }
        });
      },
    );
    return () => {
      cancelled = true;
    };
  }, [id, restartKey, fileParam, holdFor]);

  // Switching audio or burning a subtitle in needs a new stream: start one at the current position.
  const switchTo = useCallback((audio: number | null, sub: number | null, q?: { quality: QualitySetting; reason?: string }) => {
    const v = videoRef.current;
    const s = sessionRef.current;
    if (!s) return;
    const startMs = castingRef.current ? getCastState().position * 1000 : v && v.currentTime > 0 ? v.currentTime * 1000 : s.startMs;
    stop();
    wanted.current = {
      audio, sub, startMs,
      quality: q ? q.quality : wanted.current.quality,
      qualityReason: q ? q.reason : wanted.current.qualityReason,
    };
    restartedAt.current = performance.now();
    sessionRef.current = null;
    setSession(null);
    setStartedIn(null);
    setWaiting(true);
    setMediaError(null);
    setRestartKey((k) => k + 1);
  }, []);

  // A subtitle was downloaded: restart at the same place, with the new track selected.
  const onDownloaded = (_saved: SubtitleDownload) => {
    pendingSub.current = { before: (sessionRef.current?.subtitles ?? []).map((t) => t.index) };
    setFindOpen(false);
    switchTo(audioIdx, null);
  };

  // Another version of the same title: same position, new session.
  const switchVersion = useCallback((fileId: string) => {
    dock.updateSearch((p) => {
      const n = new URLSearchParams(p);
      n.set('file', fileId);
      return n;
    });
    switchTo(wanted.current.audio, wanted.current.sub);
  }, [switchTo, dock]);

  // A stream that dies mid-play switches to another release of the same title at the same
  // position (same edition first), instead of stopping.
  const streamFailed = useCallback((why: string) => {
    void serverState().then((up) => {
      if (up === 'up') streamFailedNow(why);
      else holdFor(up, posRef.current || sessionRef.current?.startMs || 0);
    });
  }, [holdFor]);
  const streamFailedNow = useCallback((why: string) => {
    const s = sessionRef.current;
    if (s?.fileId) {
      failedVersions.current.add(s.fileId);
      const next = failoverVersion(s.versions, s.fileId, failedVersions.current);
      if (next) {
        const from = s.versions?.find((x) => x.fileId === s.fileId);
        setNotice(`${from ? versionText(from) : 'This copy'} stopped playing, so Tachyon switched to ${versionText(next)}.`);
        switchVersion(next.fileId);
        return;
      }
    }
    setMediaError(why);
  }, [switchVersion]);
  const goBackRef = useRef<() => void>(() => undefined);
  const stoppedRef = useRef<(message: string) => void>(() => undefined);
  const streamFailedRef = useRef(streamFailed);
  streamFailedRef.current = streamFailed;
  posRef.current = pos > 0 ? pos : posRef.current;

  // The session is gone (the server restarted, or says `session_ended`; or nothing came for 10 s after
  // a restart warning): open a new one at the same place, backing off, and give up after a few tries.
  const resumeSession = useCallback((endedByServer: boolean, silentMs: number) => {
    if (resumeTimer.current) return;
    const v = videoRef.current;
    const at = castingRef.current ? getCastState().position * 1000 : v && v.currentTime > 0 ? v.currentTime * 1000 : posRef.current || sessionRef.current?.startMs || 0;
    const d = decideResume({ endedByServer, warned: warnedRef.current, silentMs, tries: resumeTries.current, positionMs: at });
    if (d.action === 'wait') return;
    if (d.action === 'give-up') {
      setMediaError(RESUME_GIVE_UP);
      return;
    }
    resumeTries.current += 1;
    setResumed(true);
    resumeTimer.current = window.setTimeout(() => {
      resumeTimer.current = 0;
      stop();
      wanted.current = { ...wanted.current, startMs: d.atMs };
      restartedAt.current = performance.now();
      sessionRef.current = null;
      setSession(null);
      setStartedIn(null);
      setWaiting(true);
      setMediaError(null);
      setRestartKey((k) => k + 1);
    }, d.delayMs);
  }, []);
  const resumeRef = useRef(resumeSession);
  resumeRef.current = resumeSession;
  useEffect(() => () => window.clearTimeout(resumeTimer.current), []);
  useEffect(() => {
    if (restartNotice.secondsLeft !== null) warnedRef.current = true;
  }, [restartNotice.secondsLeft]);
  useEffect(() => {
    if (startedIn !== null) {
      resumeTries.current = 0;
      setResumed(false);
    }
  }, [startedIn]);

  // While the server is away: hold the picture, check every few seconds, and when it answers
  // start a new session where it stopped (the old one died with the server).
  useEffect(() => {
    if (restarting === null) return;
    videoRef.current?.pause();
    return waitForServer(() => {
      const at = restarting;
      setResumed(true);
      wanted.current = { ...wanted.current, startMs: at };
      restartedAt.current = performance.now();
      sessionRef.current = null;
      setSession(null);
      setStartedIn(null);
      setWaiting(true);
      setMediaError(null);
      setError(null);
      setRestarting(null);
      setRestartKey((k) => k + 1);
    }, 3000, (s) => setSlowServer(s === 'slow'));
  }, [restarting]);

  useEffect(() => {
    stallReloads.current = 0;
  }, [id]);

  // Play pressed after a pause and the picture doesn't move (dead connections after a long pause): after 5 s ask
  // the player to load again from here, after 12 s open the stream again (a fresh session, at most twice a play).
  useEffect(() => {
    if (paused || startedIn === null || restarting !== null || castingRef.current) return;
    const v = videoRef.current;
    if (!v || v.currentTime <= 0) return;
    const from = v.currentTime;
    let elapsed = 0;
    let nudged = false;
    const tick = window.setInterval(() => {
      elapsed += 1;
      const cur = videoRef.current;
      if (!cur || cur.paused && elapsed < 2) return;
      const moved = !cur.paused && Math.abs(cur.currentTime - from) > 0.4;
      const action = nextResumeAction(elapsed, moved, nudged);
      if (moved || elapsed > 40) window.clearInterval(tick);
      if (action === 'nudge') {
        nudged = true;
        if (hlsRef.current) hlsRef.current.startLoad(cur.currentTime);
        else {
          const at = cur.currentTime;
          cur.load();
          cur.currentTime = at;
        }
        void cur.play().catch(() => undefined);
      } else if (action === 'reopen') {
        window.clearInterval(tick);
        if (stallReloads.current >= 2) return;
        stallReloads.current += 1;
        switchTo(wanted.current.audio, wanted.current.sub);
      }
    }, 1000);
    return () => window.clearInterval(tick);
  }, [paused, startedIn, restarting, switchTo]);

  // Stuck loading mid-play for a while: if the server has gone, that's why.
  useEffect(() => {
    if (!waiting || paused || startedIn === null || restarting !== null || castingRef.current) return;
    const t = window.setTimeout(() => {
      void serverState().then((up) => {
        // slow: the picture is only waiting on a busy server, it keeps going by itself
        if (up === 'down') holdFor(up, posRef.current);
        else if (up === 'up' && warnedRef.current) resumeRef.current(false, RESUME_SILENCE_MS);
      });
    }, RESUME_SILENCE_MS);
    // The server is fine but the stream stopped coming: after 25 s, open it again from here
    // (a fresh session), at most twice a play.
    const reopen = window.setTimeout(() => {
      if (stallReloads.current >= 2) return;
      stallReloads.current += 1;
      switchTo(wanted.current.audio, wanted.current.sub);
    }, 25_000);
    return () => {
      window.clearTimeout(t);
      window.clearTimeout(reopen);
    };
  }, [waiting, paused, startedIn, restarting, switchTo, holdFor]);

  // Buffering for 10 s: the source is slow.
  useEffect(() => {
    if (!waiting || paused) { setSlowBuffer(false); return; }
    const t = window.setTimeout(() => setSlowBuffer(true), SLOW_SOURCE_MS);
    return () => window.clearTimeout(t);
  }, [waiting, paused]);

  // ---- quality: the stalls the server needs to judge the whole path ----
  const stallMeter = useRef(new StallMeter());
  const toldStorage = useRef<string | null>(null);
  const [raiseOffer, setRaiseOffer] = useState<string | null>(null);
  useEffect(() => {
    stallMeter.current = new StallMeter();
    setRaiseOffer(null);
  }, [session?.id]);
  const reportQuality = useCallback(() => {
    const s = sessionRef.current;
    const q = s?.quality;
    // only a session the server may advise on: Auto, or one it already lowered
    if (HOSTED || !s || !q || stopped.current || castingRef.current || !(q.setting === 'auto' || q.automatic)) return;
    const report: QualityReport = { ...stallMeter.current.totals(performance.now()), bandwidthKbps: lineEstimateKbps(hlsRef.current), bufferAheadMs: bufferAheadMs(videoRef.current) };
    api.post<QualityAdvice>(`/sessions/${s.id}/quality`, report).then((a) => {
      if (sessionRef.current?.id !== s.id || stopped.current) return;
      if (a.action === 'lower' && a.level) {
        switchTo(wanted.current.audio, wanted.current.sub, { quality: a.level, reason: a.cause ?? 'connection' });
      } else if (a.action === 'raise') {
        setRaiseOffer(a.message ?? 'Playback has been smooth. You can go back to the original quality.');
      } else if (a.cause === 'storage' && a.message && toldStorage.current !== s.id) {
        toldStorage.current = s.id;
        setNotice(a.message);
      }
    }, () => undefined);
  }, [switchTo]);
  useEffect(() => {
    if (HOSTED || !session || startedIn === null || castingRef.current) return;
    const v = videoRef.current;
    if (paused) { stallMeter.current.cancel(); return; }
    if (waiting) {
      if (v?.seeking) stallMeter.current.cancel();
      else stallMeter.current.begin(performance.now());
      return;
    }
    if (stallMeter.current.end(performance.now())) reportQuality();
  }, [waiting, paused, session, startedIn, reportQuality]);
  // While playing: the line estimate and the buffer, every 15 s, so a line too slow for the original is noticed before the picture freezes.
  useEffect(() => {
    if (HOSTED || !session?.quality || startedIn === null || paused) return;
    const t = window.setInterval(reportQuality, 15_000);
    return () => window.clearInterval(t);
  }, [session, startedIn, paused, reportQuality]);
  // Stuck for 10 s: say so now, without waiting for the picture to come back.
  useEffect(() => {
    if (slowBuffer) reportQuality();
  }, [slowBuffer, reportQuality]);

  useEffect(() => {
    if (!notice) return;
    const t = window.setTimeout(() => setNotice(null), 8000);
    return () => window.clearTimeout(t);
  }, [notice]);

  // Volume levelling: apply the session's loudness factor on top of the viewer's volume.
  useEffect(() => {
    const v = videoRef.current;
    if (v) v.volume = userVol.current * levelFactor(session?.loudness, levelVolume);
  }, [session, levelVolume]);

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

  // ---- HLS (remux and transcode): hls.js where the browser can't do it natively ----
  useEffect(() => {
    const v = videoRef.current;
    if (HOSTED || !session || !v || !usesHls(session)) return;
    const url = mediaUrl(session.hlsUrl);
    if (!url) return;
    jsHls.current = false;
    if (preferNativeHls((t) => v.canPlayType(t))) {
      v.src = url; // Safari and iOS play HLS natively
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
      jsHls.current = true;
      const h = new Hls({ startPosition: session.startMs > 0 ? session.startMs / 1000 : -1, maxBufferLength: 30, backBufferLength: 30 });
      let recovered = false;
      h.on(Hls.Events.ERROR, (_e, d) => {
        if (sessionEndedFromResponse(d.response)) {
          resumeRef.current(true, 0);
          return;
        }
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
          // Say what actually went wrong: a codec this browser lacks is not the server's fault.
          const codec = /codec|addsourcebuffer|bufferincompatible/i.test(d.details);
          const network = d.type === Hls.ErrorTypes.NETWORK_ERROR;
          streamFailedRef.current(
            codec
              ? "This browser can't decode this video. Try another browser or the Tachyon app."
              : network
                ? `The server stopped sending the stream (${d.details}). It may be busy transcoding or the source may be down.`
                : `The stream stopped (${d.details}).`,
          );
        }
      });
      h.on(Hls.Events.FRAG_LOADED, (_e, d) => {
        const st = d.frag.stats;
        statsMeter.current?.add(st.total, st.loading.end - st.loading.start, performance.now());
      });
      h.loadSource(url);
      h.attachMedia(v);
      hls = h;
      hlsRef.current = h;
    });
    return () => {
      gone = true;
      hlsRef.current = null;
      hls?.destroy();
    };
  }, [session]);

  // ---- native host player (Xbox app): hand over the stream, mirror its progress to the API ----
  useEffect(() => {
    const s = session;
    if (!HOSTED || !s || noMedia) return;
    const t = s.title as EpisodeCard;
    const url = mediaUrl(usesHls(s) ? s.hlsUrl : s.url);
    if (!url) return;
    const abs = (u: string) => new URL(u, window.location.origin).toString();
    let last = s.startMs;
    let lastSent = 0;
    let hostSeen: { positionMs: number; paused: boolean; at: number } | null = null;
    let done = false;
    const finish = (ms: number, ended: boolean) => {
      if (done) return;
      done = true;
      stopped.current = true;
      void api.post(`/sessions/${s.id}/stop`, { positionMs: Math.round(ms) }, { keepalive: true }).catch(() => undefined).finally(refreshHome);
      if (ended) setEnded(true);
    };
    const off = onHostEvent((e) => {
      if (e.type === 'progress') {
        const nowAt = Date.now();
        if (looksLikeHostInteraction(hostSeen, e, nowAt)) stillWatching.interact();
        hostSeen = { positionMs: e.positionMs, paused: e.paused, at: nowAt };
        last = e.positionMs;
        setPos(e.positionMs);
        if (e.durationMs > 0) setDur(e.durationMs);
        setPaused(e.paused);
        setWaiting(false);
        const now = Date.now();
        if (e.paused || now - lastSent >= REPORT_MS) {
          lastSent = now;
          void api.post(`/sessions/${s.id}/progress`, { positionMs: Math.round(e.positionMs), paused: e.paused }).catch((err: unknown) => {
            const gone = stoppedMessage(err);
            if (gone !== null) {
              done = true;
              sendToHost({ type: 'stop' });
              stoppedRef.current(gone);
            }
          });
        }
      } else if (e.type === 'ended') {
        finish(s.durationMs ?? last, true);
      } else if (e.type === 'closed') {
        finish(e.positionMs || last, false);
        goBackRef.current();
      } else if (e.type === 'error') {
        setMediaError(e.message);
      }
    });
    sendToHost({
      type: 'play',
      url: abs(url),
      hls: usesHls(s),
      startMs: s.startMs,
      durationMs: s.durationMs ?? undefined,
      title: isEpisode(t) ? t.showTitle : s.title.title,
      subtitle: isEpisode(t) ? `${t.code} ${t.title}` : undefined,
      subtitles: s.subtitles.filter((x) => x.url).map((x) => ({ url: abs(mediaUrl(x.url) ?? x.url), language: x.language ?? undefined, label: subLabel(x), default: x.default })),
    });
    return () => {
      off();
      sendToHost({ type: 'stop' });
      finish(last, false);
    };
  }, [session, noMedia, refreshHome]);

  // ---- progress reporting ----
  // An admin stopped this stream: the next progress report is answered 410 with their message.
  const onProgressError = useCallback((err: unknown) => {
    const gone = stoppedMessage(err);
    if (gone !== null) stoppedRef.current(gone);
  }, []);
  const report = useCallback((paused: boolean, keepalive = false) => {
    const cs = castSess.current;
    if (cs && castingRef.current) {
      void api.post(`/sessions/${cs.id}/progress`, { positionMs: Math.round(getCastState().position * 1000), paused }, { keepalive }).catch(onProgressError);
      return;
    }
    const s = sessionRef.current;
    const v = videoRef.current;
    if (HOSTED || !s || !v || stopped.current || s.url.startsWith('mock:')) return;
    void api.post(`/sessions/${s.id}/progress`, { positionMs: Math.round(v.currentTime * 1000), paused }, { keepalive }).catch(onProgressError);
  }, [onProgressError]);

  const stop = useCallback(() => {
    const cs = castSess.current;
    const castMs = Math.round(getCastState().position * 1000);
    if (cs) {
      castSess.current = null;
      castingRef.current = false;
      setCasting(false);
      void api.post(`/sessions/${cs.id}/stop`, { positionMs: castMs }, { keepalive: true }).catch(() => undefined);
      castStopMedia();
    }
    const s = sessionRef.current;
    const v = videoRef.current;
    if (!s || stopped.current) return;
    stopped.current = true;
    const positionMs = cs ? castMs : v && v.currentTime > 0 ? Math.round(v.currentTime * 1000) : s.startMs;
    void api.post(`/sessions/${s.id}/stop`, { positionMs }, { keepalive: true }).catch(() => undefined).finally(refreshHome);
  }, [refreshHome]);

  // Pause, save the place and end the play session on the server (nothing keeps running); the screen says why and offers to carry on.
  const haltPlayback = useCallback((message: string) => {
    if (haltRef.current) return;
    const s = sessionRef.current;
    const v = videoRef.current;
    const ended = endedRef.current;
    const atMs = castingRef.current ? Math.round(getCastState().position * 1000) : v && v.currentTime > 0 ? Math.round(v.currentTime * 1000) : posRef.current;
    sleepTimer.clear();
    setAsking(false);
    setHalt({ message, atMs, ended });
    if (HOSTED) {
      sendToHost({ type: 'stop' });
      if (s && !stopped.current) {
        stopped.current = true;
        void api.post(`/sessions/${s.id}/stop`, { positionMs: atMs }, { keepalive: true }).catch(() => undefined);
      }
      return;
    }
    stop();
    v?.pause();
  }, [stop]);
  const haltRef2 = useRef(haltPlayback);
  haltRef2.current = haltPlayback;
  // Carry on from where it stopped with a new play session.
  const resumeAfterHalt = useCallback(() => {
    const h = haltRef.current;
    if (!h) return;
    stillWatching.interact();
    setHalt(null);
    stop();
    wanted.current = { ...wanted.current, startMs: h.atMs };
    restartedAt.current = performance.now();
    sessionRef.current = null;
    setSession(null);
    setStartedIn(null);
    setWaiting(true);
    setMediaError(null);
    setEnded(false);
    setRestartKey((k) => k + 1);
  }, [stop]);

  // ---- sleep timer and "Are you still watching?" ----
  useEffect(() => {
    const on = () => stillWatching.interact();
    const events = ['keydown', 'pointerdown', 'touchstart'] as const;
    events.forEach((n) => window.addEventListener(n, on, true));
    return () => events.forEach((n) => window.removeEventListener(n, on, true));
  }, []);
  useEffect(() => {
    const t = window.setInterval(() => { if (sleepTimer.due() && !haltRef.current) haltRef2.current(SLEEP_ENDED); }, 5000);
    return () => window.clearInterval(t);
  }, []);
  // nobody answered in a minute
  useEffect(() => {
    if (!asking) return;
    const t = window.setTimeout(() => haltRef2.current(NO_ANSWER), STILL_ANSWER_SECS * 1000);
    return () => window.clearTimeout(t);
  }, [asking]);

  useEffect(() => {
    if (!session || noMedia) return;
    // a paused player keeps reporting (paused): the server keeps its stream ready instead of dropping it as abandoned
    const t = window.setInterval(() => report(paused), REPORT_MS);
    return () => window.clearInterval(t);
  }, [paused, session, noMedia, report]);

  useEffect(() => {
    const onHide = () => stop();
    window.addEventListener('pagehide', onHide);
    return () => {
      window.removeEventListener('pagehide', onHide);
      stop();
    };
  }, [stop]);

  // ---- casting ----
  // Connected (or already connected when the page opens): start a Chromecast-profile session at the
  // current position, load it on the device and keep the local video paused.
  useEffect(() => {
    if (!cast.connected || !session || noMedia) return;
    if (isLocalOrigin(window.location.origin)) {
      setCastError('Open Tachyon at its network address (not localhost) so the Cast device can reach the server.');
      endCastSession();
      return;
    }
    let cancelled = false;
    const prev = castSess.current;
    if (prev) void api.post(`/sessions/${prev.id}/stop`, { positionMs: Math.round(getCastState().position * 1000) }).catch(() => undefined);
    const w = wanted.current;
    const startMs = Math.round(castingRef.current ? getCastState().position * 1000 : (videoRef.current?.currentTime ?? 0) > 0 ? videoRef.current!.currentTime * 1000 : session.startMs);
    const body: PlayRequest = { profile: castProfile({ uhd: cast.uhd }), startMs };
    if (fileParam) body.fileId = fileParam;
    if (w.audio !== null) body.audioIndex = w.audio;
    if (w.sub !== null) body.subtitleIndex = w.sub;
    videoRef.current?.pause();
    castSess.current = null;
    castingRef.current = true;
    setCasting(true);
    setCastError(null);
    setWaiting(true);
    void (async () => {
      let cs: PlaySession | null = null;
      try {
        cs = await api.post<PlaySession>(`/titles/${id}/play`, body);
        if (cancelled || !getCastState().connected) {
          void api.post(`/sessions/${cs.id}/stop`, { positionMs: startMs }).catch(() => undefined);
          return;
        }
        castSess.current = cs;
        const origin = window.location.origin;
        const tracks = subtitlesToCastTracks(cs.subtitles ?? [], origin);
        const t = cs.title;
        const e = isEpisode(t as EpisodeCard) ? (t as EpisodeCard) : null;
        await castLoad({
          source: castSource(cs, origin, getToken()),
          startSec: startMs / 1000,
          title: e ? `${e.showTitle} ${e.code} · ${e.title}` : t.title,
          subtitle: e ? undefined : t.meta,
          image: t.art?.poster ? absoluteArt(t.art.poster, origin) : null,
          tracks,
          activeTrackIds: activeTrackIds(subRef.current, tracks),
        });
      } catch (e) {
        if (cancelled) return;
        if (cs) void api.post(`/sessions/${cs.id}/stop`, { positionMs: startMs }).catch(() => undefined);
        castSess.current = null;
        castingRef.current = false;
        setCasting(false);
        setCastError(e instanceof Error ? e.message : 'Could not start casting');
        endCastSession();
      }
    })();
    return () => {
      cancelled = true;
    };
  }, [cast.connected, session?.id]);

  // The device went away: stop its session and carry on locally from where it got to.
  useEffect(() => {
    if (cast.connected || !castSess.current) return;
    const cs = castSess.current;
    const ms = Math.round(getCastState().position * 1000);
    castSess.current = null;
    castingRef.current = false;
    setCasting(false);
    void api.post(`/sessions/${cs.id}/stop`, { positionMs: ms }).catch(() => undefined);
    const v = videoRef.current;
    if (v && ms > 0) v.currentTime = ms / 1000;
    void v?.play().catch(() => undefined);
  }, [cast.connected]);

  // Mirror the remote player into the UI state the controls read.
  useEffect(() => {
    if (!casting) return;
    setPos(cast.position * 1000);
    setPaused(cast.paused);
    if (cast.duration > 0) setDur(cast.duration * 1000);
    setMuted(cast.muted || cast.volume === 0);
    const loaded = cast.playerState === 'PLAYING' || cast.playerState === 'PAUSED';
    setWaiting(!loaded && !cast.ended);
    if (loaded) setStartedIn((x) => x ?? performance.now() - t0);
  }, [casting, cast.position, cast.paused, cast.duration, cast.muted, cast.volume, cast.playerState, cast.ended, t0]);
  useEffect(() => {
    if (!casting || !cast.ended) return;
    setEnded(true);
    setPaused(true);
    stop();
  }, [casting, cast.ended, stop]);
  useEffect(() => {
    const cs = castSess.current;
    if (!casting || !cs) return;
    castSetSubtitles(activeTrackIds(subIdx, subtitlesToCastTracks(cs.subtitles ?? [], window.location.origin)));
  }, [casting, subIdx]);

  // ---- controls visibility ----
  const wake = useCallback(() => {
    visibleRef.current = true;
    setVisible(true);
    window.clearTimeout(hideTimer.current);
    hideTimer.current = window.setTimeout(() => {
      if (pausedRef.current || document.querySelector('.pl-controls [data-focus-trap]')) return;
      visibleRef.current = false;
      setVisible(false);
      const a = document.activeElement as HTMLElement | null;
      if (a && stageRef.current?.contains(a) && a !== stageRef.current) stageRef.current.focus({ preventScroll: true });
    }, HIDE_MS);
  }, []);
  useEffect(() => {
    pausedRef.current = paused;
    wake();
    return () => window.clearTimeout(hideTimer.current);
  }, [paused, wake]);

  // ---- actions ----
  const toggle = useCallback(() => {
    const v = videoRef.current;
    if (castingRef.current) {
      castPlayPause();
      return;
    }
    if (!v || !sessionRef.current || sessionRef.current.url.startsWith('mock:')) return;
    if (v.paused || v.ended) void v.play().catch(() => undefined);
    else v.pause();
  }, []);
  const seekTo = useCallback((ms: number) => {
    if (castingRef.current) {
      castSeek(Math.max(0, ms) / 1000);
      setPos(Math.max(0, ms));
      setEnded(false);
      return;
    }
    const v = videoRef.current;
    if (!v) return;
    const total = (v.duration && isFinite(v.duration) ? v.duration * 1000 : sessionRef.current?.durationMs) ?? 0;
    v.currentTime = Math.max(0, Math.min(total || Infinity, ms)) / 1000;
    setPos(v.currentTime * 1000);
    setEnded(false);
  }, []);
  const seekBy = useCallback((delta: number) => seekTo((castingRef.current ? getCastState().position : videoRef.current?.currentTime ?? 0) * 1000 + delta), [seekTo]);
  const toggleMute = useCallback(() => {
    if (castingRef.current) castToggleMute();
    else if (videoRef.current) videoRef.current.muted = !videoRef.current.muted;
  }, []);
  const nudgeVolume = useCallback((d: number) => {
    if (castingRef.current) castSetVolume(getCastState().volume + d);
    else if (videoRef.current) {
      userVol.current = Math.min(1, Math.max(0, userVol.current + d));
      videoRef.current.volume = userVol.current * levelFactor(sessionRef.current?.loudness, levelVolume);
    }
  }, [levelVolume]);
  const goBack = useCallback(() => {
    const s = sessionRef.current;
    if (location.key !== 'default') navigate(-1);
    else navigate(s && isEpisode(s.title as EpisodeCard) ? `/title/${(s.title as EpisodeCard).showId}` : s ? `/title/${s.title.id}` : '/');
  }, [location.key, navigate]);
  goBackRef.current = goBack;
  // Shrink to a small window over the page behind: the same video carries on, nothing restarts.
  const minimize = useCallback(() => {
    dock.minimize();
    goBack();
  }, [dock, goBack]);
  // A message the small window has no room for: show it full size.
  const needsRoom = !!error || restarting !== null || asking || !!halt;
  useEffect(() => {
    if (mini && needsRoom) dock.expand();
  }, [mini, needsRoom, dock]);
  // An admin stopped the stream: end the session here, go to the title page and show their message there.
  stoppedRef.current = (message: string) => {
    if (stoppedHandled.current) return;
    stoppedHandled.current = true;
    stopped.current = true;
    dock.close();
    videoRef.current?.pause();
    const s = sessionRef.current;
    const t = s?.title as EpisodeCard | undefined;
    const to = t && isEpisode(t) ? `/title/${t.showId}` : `/title/${s?.title.id ?? id}`;
    navigate(to, { replace: true, state: { stopMessage: message } });
  };
  const toggleFs = useCallback(() => {
    const v = videoRef.current;
    if (document.fullscreenElement) {
      void document.exitFullscreen();
    } else if (mobile && v) {
      if (v.requestFullscreen) void v.requestFullscreen().catch(() => undefined);
      else v.webkitEnterFullscreen?.();
    } else {
      void stageRef.current?.requestFullscreen?.().catch(() => undefined);
    }
  }, [mobile]);
  useEffect(() => {
    const on = () => setFs(!!document.fullscreenElement);
    document.addEventListener('fullscreenchange', on);
    return () => document.removeEventListener('fullscreenchange', on);
  }, []);

  // With a queue (playlist, collection, shuffle) the server decides what comes next.
  const [queueNext, setQueueNext] = useState<EpisodeCard | null>(null);
  useEffect(() => {
    setQueueNext(null);
    if (!queueId) return;
    // peek: the queue is advanced only when the next title actually starts
    let gone = false;
    void api.get<{ index: number; items: (EpisodeCard | PlaySession['title'])[] }>(`/queues/${queueId}`).then((q) => {
      const n = q.items[q.index + 1];
      if (!gone && n) setQueueNext(n as EpisodeCard);
    }).catch(() => undefined);
    return () => { gone = true; };
  }, [queueId, id]);
  const nextItem: EpisodeCard | null = queueId ? queueNext : session?.next ?? null;
  const playNext = useCallback(() => {
    if (queueId) {
      void api.post<QueueStep>(`/queues/${queueId}/next`).then((step) => {
        if (step.item) dock.replace(step.item.id, `?queue=${queueId}`, { t0: performance.now(), note: (step.item as EpisodeCard).note ?? undefined });
      });
      return;
    }
    const n = sessionRef.current?.next;
    if (n) dock.replace(n.id, '', { t0: performance.now(), note: n.note ?? undefined });
  }, [dock, queueId]);

  // A lesson is an episode of a course: its speed is remembered per course, and its files are listed.
  const lessonShowId = session && isEpisode(session.title as EpisodeCard) ? (session.title as EpisodeCard).showId : null;
  const course = useCourse(lessonShowId, !!lessonShowId, 30_000).data ?? null;
  const saveCourseSpeed = useCourseSpeed(course?.id ?? '');
  const speedFor = useRef<string | null>(null);
  useEffect(() => {
    // Start each course at the speed chosen for it (once, so a change in the menu is not undone)
    if (!course || speedFor.current === course.id) return;
    speedFor.current = course.id;
    setSpeed(course.speed || 1);
  }, [course]);
  const lessonFiles: CourseResource[] = course && session
    ? course.sections.flatMap((sec) => (sec.lessons.some((l) => l.id === session.title.id) ? [...sec.lessons.find((l) => l.id === session.title.id)!.resources, ...sec.resources] : []))
    : [];

  // autoplay countdown after the episode ends
  useEffect(() => {
    if (!ended || !nextItem || nextDismissed || halt) {
      setCountdown(null);
      return;
    }
    if (sleepTimer.stopsAtEnd()) {
      haltRef2.current(SLEEP_ENDED);
      return;
    }
    setCountdown(AUTOPLAY_SECS);
    const t = window.setInterval(() => setCountdown((c) => (c === null ? null : c - 1)), 1000);
    return () => window.clearInterval(t);
  }, [ended, nextItem, nextDismissed, halt]);
  useEffect(() => {
    if (countdown !== 0) return;
    const ask = loadStillSettings();
    stillWatching.enabled = ask.ask;
    stillWatching.limit = ask.limit;
    if (stillWatching.shouldAsk()) {
      setAsking(true);
      return;
    }
    stillWatching.autoplayStarted();
    playNext();
  }, [countdown, playNext]);
  // the end of a film or of the last episode: the sleep timer may be waiting for it
  useEffect(() => {
    if (ended && !nextItem && sleepTimer.stopsAtEnd()) haltRef2.current(SLEEP_ENDED);
  }, [ended, nextItem]);

  // ---- stats for nerds ----
  nerdsRef.current = nerds;
  const stats = useStatsCollector(videoRef, hlsRef, session, nerds && !HOSTED);
  statsMeter.current = stats.meter;
  stats.error.current = mediaError ?? error;

  // ---- keyboard ----
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (mini) return; // a small window beside other pages must not take their keys
      if (e.altKey || e.ctrlKey || e.metaKey) return;
      const tgt = e.target as HTMLElement;
      if (tgt.closest('input, select, textarea')) return;
      const inMenu = !!tgt.closest('[role="menu"], .conn-scrim');
      if (inMenu) return;
      const onButton = !!tgt.closest('button, a');
      const wasVisible = visibleRef.current;
      // TV: the focused Skip / Next episode prompt is the only thing showing. OK triggers it without bringing the
      // controls up, and Back dismisses it (for good, until the next prompt) instead of leaving the player.
      if (promptRef.current.alone && !nerdsRef.current) {
        if (isBackKey(e)) { e.preventDefault(); promptRef.current.dismiss(); return; }
        if ((e.key === 'Enter' || e.key === ' ') && tgt.closest('.pl-skip, .nextcard')) return;
      }
      wake();
      if (isBackKey(e) && nerdsRef.current) {
        // Back closes the stats panel first
        e.preventDefault();
        setNerds(false);
        return;
      }
      if (isBackKey(e)) {
        if (document.fullscreenElement) return; // browser exits fullscreen first
        e.preventDefault();
        goBack();
        return;
      }
      switch (e.key) {
        case ' ':
        case 'k':
        case 'MediaPlayPause':
          if (onButton && e.key === ' ') return;
          e.preventDefault();
          if (!e.repeat) toggle(); // a held key repeats: each repeat would flip it straight back
          break;
        case 'j':
          seekBy(-SEEK_MS);
          break;
        case 'l':
          seekBy(SEEK_MS);
          break;
        case 'f':
          toggleFs();
          break;
        case 'm':
          toggleMute();
          break;
        case 'I':
          if (!HOSTED) setNerds((x) => !x);
          break;
        case 'i':
          setInfo((x) => !x);
          break;
        case 'p':
          togglePictureInPicture(videoRef.current);
          break;
        case 'ArrowLeft':
        case 'ArrowRight': {
          const tv = document.documentElement.dataset.mode === 'tv';
          if (tgt.closest('.scrub')) return; // slider handles its own keys
          if (tv && onButton && wasVisible) return; // spatial nav between controls
          e.preventDefault();
          seekBy(e.key === 'ArrowLeft' ? -SEEK_MS : SEEK_MS);
          break;
        }
        case 'ArrowUp':
        case 'ArrowDown': {
          const tv = document.documentElement.dataset.mode === 'tv';
          if (tv) {
            if (!wasVisible) {
              e.preventDefault();
              stageRef.current?.querySelector<HTMLElement>('.pl-play')?.focus();
            }
          } else if (!onButton) {
            e.preventDefault();
            nudgeVolume(e.key === 'ArrowUp' ? 0.1 : -0.1);
          }
          break;
        }
        case 'Enter':
          if (!onButton && !wasVisible && !e.repeat) toggle();
          break;
        case 'MediaTrackNext':
          if (sessionRef.current?.next || queueId) {
            e.preventDefault();
            playNext();
          }
          break;
      }
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [mini, wake, toggle, seekBy, toggleFs, goBack, toggleMute, nudgeVolume, playNext, queueId]);

  // ---- video events ----
  const syncBuffered = () => {
    const v = videoRef.current;
    if (!v) return;
    const t = v.currentTime;
    let end = 0;
    for (let i = 0; i < v.buffered.length; i++) {
      if (v.buffered.start(i) <= t + 0.25 && v.buffered.end(i) >= t) end = v.buffered.end(i);
    }
    setBuffered(end * 1000);
  };

  // AI subtitles: generated tracks grow while they are made, and can be translated.
  const aiStatus = useAiStatus();
  const prefs = usePreferences();
  const subsStatus = useSubtitlesStatus();
  const findLang = defaultSubtitleLanguage(prefs.data?.subtitleLanguage);
  const gen = useGeneratedTracks(session, subIdx);
  const trackSig = gen.subtitles.map((t) => `${t.index}:${gen.version(t.index)}`).join(',');

  // Text subtitles are <track> elements (WebVTT from the server); show the chosen one and nothing else. Every text track
  // the video has is set, matched by its own element (not by position), and again whenever the browser adds one: Chrome
  // switches on a track in the viewer's language by itself when a <track> is added, which drew each line twice.
  useEffect(() => {
    const v = videoRef.current;
    if (!v || !session) return;
    const sync = () => syncSubtitleTracks(v, subIdx);
    sync();
    v.textTracks.addEventListener('addtrack', sync);
    return () => v.textTracks.removeEventListener('addtrack', sync);
  }, [session, subIdx, trackSig]);
  useEffect(() => {
    const v = videoRef.current;
    if (v) applyTiming(v, subOffset);
  }, [subOffset, subIdx, trackSig]);
  useEffect(() => {
    const v = videoRef.current;
    if (!v) return;
    v.defaultPlaybackRate = speed;
    v.playbackRate = speed;
    const keep = () => { if (v.playbackRate !== speed) v.playbackRate = speed; };
    v.addEventListener('loadedmetadata', keep);
    return () => v.removeEventListener('loadedmetadata', keep);
  }, [speed, session]);

  const tracks = session?.tracks ?? [];
  const dub = useDub({ session, videoRef, hlsRef, on: !HOSTED && !!aiStatus.data?.features.dubbing, prefs: prefs.data, restart: () => dubRestart.current() });
  const audioTracks: MenuItem[] = realAudioTracks(tracks).map((t) => ({
    key: String(t.index), label: trackLabel(t), hint: t.codec.toUpperCase(), selected: t.index === audioIdx,
    onSelect: () => { if (t.index !== audioIdx) switchTo(t.index, burnedRef()); },
  }));
  // Quality: what this device plays at. Auto is the original; the server only steps down when it can't be kept up.
  const qualityChosen: QualitySetting = session?.quality ? (session.quality.automatic ? 'auto' : parseQuality(session.quality.setting)) : 'auto';
  const chooseQuality = (q: QualitySetting, remember: boolean) => {
    if (remember) saveQuality(q);
    if (q === qualityChosen && !session?.quality?.automatic) return;
    switchTo(wanted.current.audio, wanted.current.sub, { quality: q });
  };
  const qualityItems: MenuItem[] = session?.quality && !casting ? [
    { key: 'quality-h', label: 'Quality', section: true },
    { key: 'quality-auto', label: 'Auto', hint: 'Original unless it can\u2019t keep up', selected: qualityChosen === 'auto', onSelect: () => chooseQuality('auto', true) },
    ...session.quality.options.map((o) => ({
      key: `quality-${o.id}`, label: o.label, selected: qualityChosen === o.id, onSelect: () => chooseQuality(parseQuality(o.id), true),
    })),
  ] : [];
  // Playback speed (the voice keeps its pitch): with the audio tracks, a menu people already open.
  const audioItems: MenuItem[] = [
    ...(audioTracks.length > 0 ? [{ key: 'tracks-h', label: 'Track', section: true }, ...audioTracks] : []),
    ...dub.items,
    ...qualityItems,
    { key: 'sleep-h', label: 'Sleep timer', section: true },
    ...SLEEP_CHOICES.map((c) => ({ key: `sleep-${c}`, label: sleepChoiceLabel(c, !!session && !isEpisode(session.title as EpisodeCard)), selected: sleepTimer.choice === c, onSelect: () => sleepTimer.set(c) })),
    { key: 'speed-h', label: 'Speed', section: true },
    ...(course ? COURSE_SPEEDS : SPEEDS).map((r) => ({ key: `speed-${r}`, label: r === 1 ? 'Normal' : `${r}×`, selected: speed === r, onSelect: () => { setSpeed(r); if (course) saveCourseSpeed.mutate(r); } })),
  ];
  // The subtitle burned into the current stream, if any
  const burnedRef = (): number | null => {
    const sel = session && subIdx !== null ? tracks.find((t) => t.index === subIdx) : undefined;
    return session && sel && isBurnIn(session, sel) ? sel.index : null;
  };
  const textSubs = gen.subtitles;
  // What "Translate to ..." works on: the selected text track, else the first real one, else the AI transcription.
  const translateSource: PlaySubtitle | undefined =
    textSubs.find((t) => t.index === subIdx && t.generated !== 'ai-translation') ?? textSubs.find((t) => !t.generated) ?? textSubs.find((t) => t.generated === 'ai-transcription');
  const startTranslation = (language: string) => {
    if (!translateSource || !language) return;
    void gen.translate(translateSource.index, language).then((idx) => setSubIdx(idx), () => undefined);
  };
  const burnSubs = tracks.filter((t) => t.type === 'subtitle' && session && isBurnIn(session, t));
  const subItems: MenuItem[] = [
    // Timing first: right there after picking a track, not at the end of a long list.
    ...(subIdx !== null && textSubs.some((t) => t.index === subIdx)
      ? [
          { key: 'timing', label: `Timing: ${timingLabel(subOffset)}`, section: true },
          { key: 'sub-earlier', label: 'Show earlier', hint: `−${SUB_STEP_MS / 1000} s`, action: true, stay: true, onSelect: () => setSubOffset((o) => nudge(o, -SUB_STEP_MS)) },
          { key: 'sub-later', label: 'Show later', hint: `+${SUB_STEP_MS / 1000} s`, action: true, stay: true, onSelect: () => setSubOffset((o) => nudge(o, SUB_STEP_MS)) },
          ...(subOffset !== 0 ? [{ key: 'sub-reset', label: 'Reset timing', action: true, onSelect: () => setSubOffset(0) }] : []),
        ]
      : []),
    { key: 'off', label: 'Off', selected: subIdx === null, onSelect: () => { const had = burnedRef() !== null; setSubIdx(null); if (had) switchTo(audioIdx, null); } },
    ...textSubs.map((t) => ({
      key: String(t.index),
      label: subLabel(t),
      hint: t.generated ? (progressLabel(gen.progress[t.index]) || (t.state === 'ready' ? 'AI' : 'AI \u00b7 on demand')) : t.codec.toUpperCase(),
      selected: t.index === subIdx,
      onSelect: () => { const had = burnedRef() !== null; setSubIdx(t.index); if (had) switchTo(audioIdx, null); },
    })),
    ...(aiStatus.data?.features.translation && prefs.data?.subtitleLanguage && textSubs.length > 0 && translateSource
      ? [{
          key: 'translate-pref',
          label: `Translate to ${(aiStatus.data.languages.find((l) => l.code === prefs.data?.subtitleLanguage)?.name) ?? prefs.data.subtitleLanguage}`,
          hint: 'AI',
          onSelect: () => startTranslation(prefs.data?.subtitleLanguage ?? ''),
        }]
      : []),
    ...burnSubs.map((t) => ({
      key: `burn-${t.index}`, label: trackLabel(t), hint: 'BURN-IN', selected: t.index === subIdx,
      onSelect: () => { if (t.index !== subIdx) { setSubIdx(t.index); switchTo(audioIdx, t.index); } },
    })),
    ...(subsStatus.data?.enabled ? [{ key: 'find-subs', label: 'Find subtitles…', action: true, onSelect: () => setFindOpen(true) }] : []),
  ];
  dubRestart.current = () => switchTo(audioIdx, burnedRef());
  const audioNote = (
    <>
      <p className="menu-note">Changing the audio track or the quality restarts the stream at the current position.</p>
      {dub.line && <p className={`menu-note${dub.isError ? ' is-error' : ''}`} role="status">{dub.line}</p>}
    </>
  );
  const translating = Object.entries(gen.progress).some(([i, p]) => p.state === 'running' && gen.subtitles.find((t) => t.index === Number(i))?.generated === 'ai-translation');
  const subNote = (
    <>
      {aiStatus.data?.features.translation && translateSource && (
        <label className="menu-translate">
          <span>Translate {translateSource.generated ? 'these subtitles' : 'the selected track'} to</span>
          <select
            className="field focusable"
            value=""
            disabled={translating}
            onChange={(e) => { if (e.target.value) startTranslation(e.target.value); e.currentTarget.value = ''; }}
          >
            <option value="">Choose a language</option>
            {translateTargets(aiStatus.data.languages, prefs.data?.subtitleLanguage, translateSource.language).map((l) => <option key={l.code} value={l.code}>{l.name}</option>)}
          </select>
        </label>
      )}
      {gen.error && <p className="menu-note is-error" role="alert">{gen.error}</p>}
      <p className="menu-note">{burnSubs.length > 0 ? 'Picture subtitles are burned into the video, which restarts the stream.' : ''}</p>
    </>
  );

  const title = session?.title;
  const ep = title && isEpisode(title as EpisodeCard) ? (title as EpisodeCard) : null;
  const total = dur || session?.durationMs || 0;
  const shownPos = preview ?? pos;
  const remaining = Math.max(0, total - shownPos);
  const nextCardOn = !!nextItem && !nextDismissed && (ended || (total > 0 && total - pos <= NEXT_CARD_MS && pos > 0));
  const playLabel = paused ? 'Play' : 'Pause';
  const controlsOn = visible || paused || mobile;
  const rawSkip = activeSkip(session?.markers, pos, total);
  const skip = rawSkip && rawSkip.kind === skipDismissed ? null : rawSkip;
  // Skip credits plays the next episode when there is one; otherwise it jumps to the end.
  const doSkip = () => {
    if (!skip) return;
    if (skip.kind === 'credits' && nextItem) playNext();
    else seekTo(skip.toMs);
  };

  // ---- TV prompt ----
  // On a TV the Skip intro / Skip credits / Next episode prompt takes the focus by itself, so one OK triggers it, and the
  // rest of the player (bar, title) stays hidden. It never takes the focus while the controls, a panel or the error
  // screen are up (it waits until they hide), and hands the focus back to the player when it is gone.
  const skipShown = !!skip && !nextCardOn;
  const promptShown = skipShown || (nextCardOn && !!nextItem);
  const promptAlone = mode === 'tv' && !mini && promptShown && !controlsOn && !findOpen && !nerds && !error && restarting === null;
  promptRef.current = {
    alone: promptAlone,
    dismiss: () => { if (skipShown && skip) setSkipDismissed(skip.kind); else setNextDismissed(true); },
  };
  useEffect(() => { if (!rawSkip) setSkipDismissed(null); }, [rawSkip]);
  useEffect(() => {
    if (!promptAlone) return;
    const stage = stageRef.current;
    const btn = stage?.querySelector<HTMLElement>('.pl-skip button, .nextcard .btn-primary');
    if (btn && document.activeElement !== btn && !document.querySelector('.pl-controls [data-focus-trap]')) btn.focus({ preventScroll: true });
    return () => {
      // the prompt was triggered, dismissed or went away: the player itself takes the focus back, so OK pauses again
      const a = document.activeElement;
      if (!a || a === document.body) stage?.focus({ preventScroll: true });
    };
  }, [promptAlone, skipShown, nextCardOn]);

  if (restarting !== null) {
    return <div className="player"><ServerRestarting slow={slowServer} atMs={restarting} title={ep ? `${ep.showTitle} ${ep.code}` : title?.title ?? ''} onLeave={() => goBackRef.current()} /></div>;
  }

  if (error) {
    return (
      <div className="player-msg" role="alert">
        <p>{error}</p>
        <button type="button" className="btn focusable" onClick={() => navigate(-1)}><IconBack size={18} />Back</button>
      </div>
    );
  }

  const volBtn = (
    <button type="button" className="pl-btn focusable" aria-label={muted ? 'Unmute' : 'Mute'} onClick={toggleMute}>
      {muted ? <IconMute size={22} /> : <IconVolume size={22} />}
    </button>
  );
  const audioMenu = (cls: string, content: React.ReactNode) => (
    <Menu radio placement="top" align={mobile ? 'start' : 'end'} heading="Audio" items={audioItems} footer={audioNote}
      button={({ props }) => <button type="button" className={`${cls} focusable`} aria-label="Audio, quality and speed" {...props}>{content}</button>} />
  );
  const chapters = session?.chapters ?? [];
  const nowChapter = chapterAt(chapters, pos);
  const chapterMenu = (cls: string, content: React.ReactNode) => (
    <Menu radio placement="top" align="end" heading="Chapters"
      items={chapters.map((c, i) => ({ key: String(i), label: `${chapterName(c, i)} · ${fmtClock(c.startMs)}`, selected: i === nowChapter, onSelect: () => seekTo(c.startMs) }))}
      button={({ props }) => <button type="button" className={`${cls} focusable`} aria-label="Chapters" {...props}>{content}</button>} />
  );
  const filesMenu = (
    <Menu placement="top" align="end" heading="Files for this lesson"
      items={lessonFiles.map((r) => ({
        key: r.id, label: r.name, hint: fmtBytes(r.size, 1),
        onSelect: () => { const a = document.createElement('a'); a.href = mediaUrl(r.url) ?? r.url; a.download = r.name; document.body.appendChild(a); a.click(); a.remove(); },
      }))}
      button={({ props }) => <button type="button" className="pl-btn focusable" aria-label={`Files for this lesson, ${lessonFiles.length}`} {...props}><IconDownload size={22} /><span className="pl-btn-l">Files</span></button>} />
  );
  const subMenu = (cls: string, content: React.ReactNode) => (
    <Menu radio placement="top" align={mobile ? 'end' : 'end'} heading="Subtitles" items={subItems} footer={subNote}
      button={({ props }) => <button type="button" className={`${cls} focusable`} aria-label="Subtitles" {...props}>{content}</button>} />
  );

  const center = (
    <div className="pl-center">
      <button type="button" className="pl-seek focusable" aria-label="Back 10 seconds" onClick={() => seekBy(-SEEK_MS)}><IconSeekBack size={28} /></button>
      <button type="button" className="pl-play pl-bigplay focusable" aria-label={playLabel} onClick={toggle} disabled={noMedia}>
        {paused ? <IconPlay size={26} /> : <IconPause size={26} />}
      </button>
      <button type="button" className="pl-seek focusable" aria-label="Forward 10 seconds" onClick={() => seekBy(SEEK_MS)}><IconSeekFwd size={28} /></button>
    </div>
  );

  const miniControls = mini && (
    <div className="vdock-bar">
      <span className="vdock-title">{ep?.showTitle ?? title?.title ?? ' '}</span>
      <button type="button" className="vdock-btn focusable" aria-label={playLabel} onClick={toggle} disabled={noMedia}>
        {paused ? <IconPlay size={18} /> : <IconPause size={18} />}
      </button>
      <button type="button" className="vdock-btn focusable" aria-label="Back to the full player" onClick={dock.expand}><IconFullscreen size={18} /></button>
      <button type="button" className="vdock-btn focusable" aria-label="Close the player" onClick={dock.close}><IconClose size={18} /></button>
    </div>
  );
  const canMinimize = !HOSTED && !noMedia;

  const video = (
    <>
      <RestartNotice notice={restartNotice} />
      {dub.line && <p className={`pl-dub-line${dub.isError ? ' is-error' : ''}`} role="status">{dub.line}</p>}
      {session && !noMedia && (
        <video
          ref={videoRef}
          className="pl-video"
          src={HOSTED || usesHls(session) ? undefined : mediaUrl(session.url) ?? undefined}
          playsInline
          x-webkit-airplay="allow"
          preload="auto"
          autoPlay
          onClick={toggle}
          onDoubleClick={toggleFs}
          onLoadedMetadata={(e) => {
            const v = e.currentTarget;
            setDur(isFinite(v.duration) ? v.duration * 1000 : session.durationMs ?? 0);
            if (!jsHls.current && session.startMs > 0 && (!isFinite(v.duration) || session.startMs < v.duration * 1000 - 5000)) v.currentTime = session.startMs / 1000;
          }}
          onDurationChange={(e) => isFinite(e.currentTarget.duration) && setDur(e.currentTarget.duration * 1000)}
          onTimeUpdate={(e) => {
            if (castingRef.current) return;
            const t = e.currentTarget.currentTime;
            // The clock moving means it's playing: after a stall Chrome doesn't always send
            // 'playing' or 'canplay' again, which left the buffering spinner up for good.
            if (!e.currentTarget.paused && t !== lastTime.current) setWaiting(false);
            lastTime.current = t;
            setPos(t * 1000);
            syncBuffered();
          }}
          onProgress={syncBuffered}
          onPlay={() => !castingRef.current && setPaused(false)}
          onPlaying={(e) => {
            if (castingRef.current) {
              e.currentTarget.pause();
              return;
            }
            setPaused(false);
            setWaiting(false);
            setEnded(false);
            setStartedIn((s) => s ?? performance.now() - (restartedAt.current ?? t0));
          }}
          onPause={(e) => { if (castingRef.current) return; setPaused(true); if (!e.currentTarget.ended) report(true); }}
          onWaiting={() => !castingRef.current && setWaiting(true)}
          onCanPlay={() => !castingRef.current && setWaiting(false)}
          onSeeked={() => { if (castingRef.current) return; syncBuffered(); report(pausedRef.current); }}
          onEnded={() => { if (castingRef.current) return; setEnded(true); setPaused(true); stop(); }}
          onVolumeChange={(e) => !castingRef.current && setMuted(e.currentTarget.muted || e.currentTarget.volume === 0)}
          onError={() => {
            const v = videoRef.current;
            // A decode/format error before anything played is the browser, not the copy: no failover.
            const played = !!v && v.currentTime > 1;
            const why = usesHls(session) ? "This browser couldn't play the stream." : "This browser can't play this file directly. Try another browser or a native app.";
            const hls = usesHls(session) ? mediaUrl(session.hlsUrl) : null;
            if (hls) {
              void probeSessionEnded(hls).then(async (ended) => {
                if (ended) {
                  resumeRef.current(true, 0);
                  return;
                }
                const gone = await probeStopped(hls);
                if (gone !== null) stoppedRef.current(gone);
                else if (played || v?.error?.code === 2) streamFailed(why);
                else void serverState().then((up) => (up === 'up' ? setMediaError(why) : holdFor(up, posRef.current || session.startMs)));
              });
              return;
            }
            if (played || v?.error?.code === 2) streamFailed(why);
            else void serverState().then((up) => (up === 'up' ? setMediaError(why) : holdFor(up, posRef.current || session.startMs)));
          }}
        >
          {gen.subtitles.map((t) => (
            <track key={`${session.id}-${t.index}-${gen.version(t.index)}`} data-sub={t.index} kind="subtitles" onLoad={() => { if (videoRef.current) applyTiming(videoRef.current, subOffset); }} src={mediaUrl(t.url) ?? undefined} srcLang={t.language ?? undefined} label={subLabel(t)} />
          ))}
        </video>
      )}
      {casting && (
        <div className="pl-casting" role="status">
          <strong>Casting to {cast.device ?? 'your device'}</strong>
          <span>{ep ? `${ep.showTitle} ${ep.code}` : title?.title ?? ''}</span>
        </div>
      )}
      {castError && <div className="pl-nomedia" role="alert"><strong>Couldn't cast</strong><span>{castError}</span></div>}
      {!session && <Skel className="pl-skel" />}
      {!session && !mediaError && (
        <div className="pl-opening" role="status" aria-live="polite">
          <div className="pl-spinner" aria-hidden="true" />
          <span className="pl-opening-text">Opening…</span>
        </div>
      )}
      {noMedia && (
        <div className="pl-nomedia" role="status">
          <strong>No media in mock mode</strong>
          <span>The mock API has no video to stream. Open the app with <code>?media=&lt;video url&gt;</code> or set <code>VITE_MOCK_MEDIA_URL</code> to try the real player.</span>
        </div>
      )}
      {mediaError && (
        <div className="pl-nomedia" role="alert">
          <strong>Playback failed</strong>
          <span>{mediaError}</span>
          <button type="button" autoFocus className="btn btn-sm focusable pl-retry" onClick={() => {
            // every version may be tried again: the earlier failures could have been a bad moment
            failedVersions.current.clear();
            if (sessionRef.current) switchTo(audioIdx, subIdx);
            else {
              setMediaError(null);
              setRestartKey((k) => k + 1);
            }
          }}>Try again</button>
          <button type="button" className="btn btn-sm focusable pl-back" onClick={() => goBackRef.current()}>Back</button>
        </div>
      )}
      {notice && !mediaError && <div className="pl-notice" role="status">{notice}</div>}
      {session?.quality?.automatic && !mediaError && !ended && (
        <div className="pl-quality" role="status">
          <span>{raiseOffer ?? session.quality.message ?? 'Playing in lower quality to keep it smooth.'}</span>
          <button type="button" className="btn btn-sm focusable" onClick={() => chooseQuality('original', false)}>Original quality</button>
        </div>
      )}
      {session && !noMedia && waiting && !mediaError && !ended && !castError && <div className="pl-spinner" role="status" aria-label="Buffering" />}
      {session && !noMedia && waiting && slowBuffer && startedIn !== null && !mediaError && !ended && !castError && <div className="pl-slow" role="status" aria-live="polite">{SOURCE_SLOW}</div>}
      {session && !noMedia && !mediaError && !ended && !castError && startStage && <div className="pl-step" role="status" aria-live="polite">{stepLine(startStage)}</div>}
      <SlowStartNotice resumed={resumed} starting={!mediaError && !ended && !castError && !noMedia && (!session || (waiting && startedIn === null))} heavy={sessionHeavy(session)} />
    </>
  );

  if (mobile) {
    return (
      <div className="player is-mobile" ref={stageRef} tabIndex={-1}>
        <header className="pm-head">
          <button type="button" className="icon-btn focusable" aria-label="Back" onClick={goBack}><IconBack size={22} /></button>
          <div className="pm-titles">
            <span className="pm-t1">{ep?.showTitle ?? title?.title ?? ' '}</span>
            <span className="pm-t2">{ep ? `${ep.code} · ${ep.title}` : title?.meta ?? ''}</span>
          </div>
        </header>
        <div className="pm-stage" style={{ '--art-bg': title?.art.bg ?? '#10131B' } as React.CSSProperties}>
          {video}
          {!noMedia && !mediaError && center}
        </div>
        <div className="pm-scrub">
          <Scrub pos={pos} dur={total} buffered={buffered} onSeek={seekTo} onPreview={setPreview} disabled={noMedia} trickplay={session?.trickplay} chapters={session?.chapters} />
          <div className="pm-times"><span>{fmtClock(shownPos)}</span><span>{fmtRemaining(remaining)}</span></div>
        </div>
        {session && <FactsCard s={session} startedIn={startedIn} onVersion={switchVersion} />}
        {nerds && !HOSTED && session && <StatsForNerds session={session} audioIdx={audioIdx} subIdx={subIdx} live={stats.live} onClose={() => setNerds(false)} />}
      {findOpen && session && <FindSubtitles className="is-inline" titleId={id} fileId={session.fileId} defaultLanguage={findLang} onClose={() => setFindOpen(false)} onDownloaded={onDownloaded} />}
        <div className="pm-buttons">
          {audioMenu('pm-btn', 'Audio')}
          {subMenu('pm-btn', 'Subtitles')}
          <CastButtons media={videoRef} dep={session?.id} className="pm-btn" />
          {!HOSTED && <button type="button" className="pm-btn focusable" aria-pressed={nerds} onClick={() => setNerds((x) => !x)}>Stats</button>}
          <button type="button" className="pm-btn focusable" onClick={toggleFs} disabled={noMedia}>Fullscreen</button>
        </div>
        {nextItem && (
          <div className="pm-next">
            <span className="facts-h">Up next</span>
            <button type="button" className="pm-next-row focusable" onClick={playNext}>
              <Art art={nextItem.art} variant="thumb" showTitle={false} className="pm-next-thumb" width={240} />
              <span className="pm-next-text">
                <span>{nextItem.code} {'·'} {nextItem.title}</span>
                <span className="is-hl">{nextItem.ready ? 'Warmed · starts instantly' : nextItem.showTitle}</span>
              </span>
            </button>
          </div>
        )}
        {lessonFiles.length > 0 && (
          <div className="pm-next">
            <span className="facts-h">Files for this lesson</span>
            <Resources items={lessonFiles} label="Files for this lesson" />
          </div>
        )}
        {ended && nextItem && countdown !== null && (
          <div className="pm-countdown" role="status">Playing next {course ? 'lesson' : 'episode'} in {countdown} s <button type="button" className="focusable" onClick={() => setNextDismissed(true)}>Cancel</button></div>
        )}
        {miniControls}
      </div>
    );
  }

  const secondary = (
    <>
      {!casting && <WatchTogether party={party.party} code={party.code} ended={party.ended} start={party.start} leave={party.leave} />}
          <CastButtons media={videoRef} dep={session?.id} />
          <PipButton video={videoRef} dep={session?.id} />
          {canMinimize && <button type="button" className="pl-btn focusable" aria-label="Minimise the player" onClick={minimize}><IconMinimize size={22} /></button>}
          <button type="button" className="pl-btn focusable" aria-label="Playback info" aria-pressed={info} onClick={() => setInfo((x) => !x)}><IconInfo size={22} /></button>
          {!HOSTED && <button type="button" className="pl-btn focusable" aria-label="Stats for nerds" aria-pressed={nerds} onClick={() => setNerds((x) => !x)}><IconStats size={22} /></button>}
    </>
  );

  return (
    <div
      className={`player ${controlsOn ? 'is-active' : 'is-idle'} ${fs ? 'is-fs' : ''} ${mini ? 'is-mini' : ''}`}
      ref={stageRef}
      tabIndex={-1}
      onPointerMove={wake}
      onPointerDown={wake}
    >
      {video}
      <div className="pl-top pl-controls" aria-hidden={!controlsOn}>
        <Link to="/" onClick={(e) => { e.preventDefault(); goBack(); }} className="pl-back focusable" aria-label="Back">
          <IconBack size={24} />
        </Link>
        <div className="pl-titles">
          <span className="pl-t1">{ep?.showTitle ?? title?.title ?? ' '}</span>
          <span className="pl-t2">{ep ? `${ep.code} · ${ep.title}` : title?.meta ?? ''}</span>
          <PartyStrip party={party.party} />
        </div>
        {session && info && <FactsCard s={session} startedIn={startedIn} className="facts-float" onVersion={switchVersion} />}
      </div>
      {findOpen && session && <FindSubtitles className="is-float" titleId={id} fileId={session.fileId} defaultLanguage={findLang} onClose={() => setFindOpen(false)} onDownloaded={onDownloaded} />}

      {controlsOn && paused && !noMedia && session && !ended && !mediaError && (
        <button type="button" className="pl-hugeplay focusable" aria-label="Play" onClick={toggle}><IconPlay size={44} /></button>
      )}

      {skip && !nextCardOn && (
        <div className="pl-skip">
          <button type="button" className="btn focusable" onClick={doSkip}>{skip.kind === 'intro' ? 'Skip intro' : nextItem ? (course ? 'Next lesson' : 'Next episode') : 'Skip credits'}</button>
        </div>
      )}

      {asking && (
        <div className="player-msg pl-halt" role="alertdialog" aria-label="Are you still watching?" style={{ position: 'absolute', inset: 0, background: 'rgba(0,0,0,0.88)', zIndex: 30 }}>
          <h2>Are you still watching?</h2>
          <p>The last {stillWatching.autoplayed} episodes started by themselves. Playback stops in a minute if nobody answers.</p>
          <div style={{ display: 'flex', gap: 12 }}>
            <button type="button" autoFocus className="btn btn-primary focusable" onClick={() => { setAsking(false); stillWatching.interact(); playNext(); }}>Keep watching</button>
            <button type="button" className="btn focusable" onClick={() => goBackRef.current()}>Stop</button>
          </div>
        </div>
      )}
      {halt && (
        <div className="player-msg pl-halt" role="alertdialog" aria-label={halt.message} style={{ position: 'absolute', inset: 0, background: 'rgba(0,0,0,0.88)', zIndex: 30 }}>
          <h2>{halt.message}</h2>
          <div style={{ display: 'flex', gap: 12 }}>
            {!halt.ended && <button type="button" autoFocus className="btn btn-primary focusable" onClick={resumeAfterHalt}>Resume</button>}
            {halt.ended && nextItem && <button type="button" autoFocus className="btn btn-primary focusable" onClick={() => { stillWatching.interact(); setHalt(null); playNext(); }}>Play next {course ? 'lesson' : 'episode'}</button>}
            <button type="button" autoFocus={halt.ended && !nextItem} className="btn focusable" onClick={() => goBackRef.current()}>Leave</button>
          </div>
        </div>
      )}

      {nextCardOn && nextItem && (
        <NextCard next={nextItem} countdown={countdown} onPlay={playNext} onCancel={() => setNextDismissed(true)} />
      )}

      <div className="pl-bottom pl-controls" aria-hidden={!controlsOn}>
        <Scrub pos={pos} dur={total} buffered={buffered} onSeek={seekTo} onPreview={setPreview} disabled={noMedia} trickplay={session?.trickplay} chapters={session?.chapters} />
        <div className="pl-row">
          <button type="button" className="pl-btn pl-play focusable" aria-label={playLabel} onClick={toggle} disabled={noMedia}>
            {paused ? <IconPlay size={24} /> : <IconPause size={24} />}
          </button>
          <button type="button" className="pl-btn focusable" aria-label="Back 10 seconds" onClick={() => seekBy(-SEEK_MS)}><IconSeekBack size={24} /></button>
          <button type="button" className="pl-btn focusable" aria-label="Forward 10 seconds" onClick={() => seekBy(SEEK_MS)}><IconSeekFwd size={24} /></button>
          {volBtn}
          {casting && <input type="range" className="pl-vol focusable" aria-label="Volume" min={0} max={1} step={0.05} value={cast.muted ? 0 : cast.volume} onChange={(e) => castSetVolume(Number(e.target.value))} />}
          <span className="pl-time">{fmtClock(shownPos)} <span aria-hidden="true">/</span> {fmtClock(total)}</span>
          <span className="pl-spacer" />
          {audioMenu('pl-btn', <><IconAudio size={22} /><span className="pl-btn-l">Audio</span></>)}
          {subMenu('pl-btn', <><IconSubtitles size={22} /><span className="pl-btn-l">Subtitles</span></>)}
          {lessonFiles.length > 0 && mode !== 'tv' && filesMenu}
          {chapters.length > 1 && chapterMenu('pl-btn', <><IconQueue size={22} /><span className="pl-btn-l">Chapters</span></>)}
          {narrow && (
            <div className="pl-more">
              <button type="button" className="pl-btn focusable" aria-label="More options" aria-haspopup="true" aria-expanded={moreOpen} aria-pressed={moreOpen} onClick={() => setMoreOpen((x) => !x)}><IconMore size={22} /></button>
              {moreOpen && <div className="pl-more-pop" role="group" aria-label="More options">{secondary}</div>}
            </div>
          )}
          {!narrow && secondary}
          <button type="button" className="pl-btn focusable" aria-label={fs ? 'Exit fullscreen' : 'Fullscreen'} onClick={toggleFs}><IconFullscreen size={22} /></button>
        </div>
      </div>
      {miniControls}
    </div>
  );
}

/**
 * The /play/:id route. The player itself is drawn by PlayerHost (above the routes) so it can keep
 * playing when it is shrunk; the route only says which title and when it is full size.
 */
export default function Player() {
  return null;
}
