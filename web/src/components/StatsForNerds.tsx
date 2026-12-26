import { useEffect, useMemo, useRef, useState, type MutableRefObject, type RefObject } from 'react';
import type { PlaySession } from '../api/types';
import { StallCounter, ThroughputMeter, bufferAheadSeconds, buildSections, sectionsText, type LiveStats } from '../lib/playbackStats';

/** The parts of an hls.js player the panel reads. */
interface HlsLike {
  levels?: { bitrate?: number }[];
  currentLevel?: number;
}

type QualityVideo = HTMLVideoElement & {
  getVideoPlaybackQuality?: () => { droppedVideoFrames: number; totalVideoFrames: number };
};

export interface StatsHandle {
  meter: ThroughputMeter;
  /** Tell the panel about an error the player showed. */
  error: MutableRefObject<string | null>;
}

/** Collects the numbers the panel shows. Cheap when the panel is closed: it only listens for stalls. */
export function useStatsCollector(video: RefObject<HTMLVideoElement | null>, hls: MutableRefObject<unknown>, session: PlaySession | null, on: boolean) {
  const meter = useMemo(() => new ThroughputMeter(), []);
  const stalls = useMemo(() => new StallCounter(), []);
  const lastError = useRef<string | null>(null);
  const frames = useRef<{ at: number; total: number; fps: number | null }>({ at: 0, total: 0, fps: null });
  const [live, setLive] = useState<LiveStats | null>(null);
  const sid = session?.id;

  useEffect(() => {
    meter.reset();
    stalls.reset();
    lastError.current = null;
    frames.current = { at: 0, total: 0, fps: null };
  }, [sid, meter, stalls]);

  useEffect(() => {
    const v = video.current;
    if (!v) return;
    let started = false;
    const begin = () => { if (started && !v.paused && !v.seeking) stalls.begin(performance.now()); };
    const end = () => { started = true; stalls.end(performance.now()); };
    v.addEventListener('waiting', begin);
    v.addEventListener('playing', end);
    v.addEventListener('pause', end);
    v.addEventListener('seeking', end);
    return () => {
      v.removeEventListener('waiting', begin);
      v.removeEventListener('playing', end);
      v.removeEventListener('pause', end);
      v.removeEventListener('seeking', end);
    };
  }, [video, stalls, sid]);

  useEffect(() => {
    if (!on) return;
    const tick = () => {
      const v = video.current as QualityVideo | null;
      if (!v) return;
      const now = performance.now();
      const h = hls.current as HlsLike | null;
      const q = v.getVideoPlaybackQuality?.();
      if (q) {
        const f = frames.current;
        if (f.at > 0 && now > f.at && q.totalVideoFrames >= f.total) f.fps = ((q.totalVideoFrames - f.total) * 1000) / (now - f.at);
        f.at = now;
        f.total = q.totalVideoFrames;
      }
      const ranges: { start: number; end: number }[] = [];
      for (let i = 0; i < v.buffered.length; i++) ranges.push({ start: v.buffered.start(i), end: v.buffered.end(i) });
      const level = h && h.currentLevel !== undefined && h.currentLevel >= 0 ? h.levels?.[h.currentLevel]?.bitrate : undefined;
      const conn = (navigator as Navigator & { connection?: { downlink?: number } }).connection;
      setLive({
        playerName: h ? 'hls.js (the browser decodes)' : session && session.method !== 'direct' ? 'Native HLS (the browser)' : 'Native video (the browser)',
        shownWidth: v.videoWidth || null,
        shownHeight: v.videoHeight || null,
        fps: frames.current.fps,
        levelBps: level ?? null,
        throughputBps: meter.bitsPerSecond(now),
        estimateBps: conn?.downlink ? conn.downlink * 1_000_000 : null,
        bufferAhead: bufferAheadSeconds(ranges, v.currentTime),
        droppedFrames: q?.droppedVideoFrames ?? null,
        totalFrames: q?.totalVideoFrames ?? null,
        stalls: stalls.count,
        stalledMs: stalls.totalAt(now),
        lastError: lastError.current,
        screen: `${Math.round(window.screen.width * window.devicePixelRatio)}×${Math.round(window.screen.height * window.devicePixelRatio)}`,
      });
    };
    tick();
    const t = window.setInterval(tick, 1000);
    return () => window.clearInterval(t);
  }, [on, video, hls, meter, stalls, session]);

  return { meter, live, error: lastError } satisfies StatsHandle & { live: LiveStats | null };
}

/** The "Stats for nerds" panel: hidden until asked for, one second behind the player at most. */
export function StatsForNerds({ session, audioIdx, subIdx, live, onClose }: { session: PlaySession; audioIdx: number | null; subIdx: number | null; live: LiveStats | null; onClose: () => void }) {
  const [copied, setCopied] = useState(false);
  const sections = useMemo(
    () => (live ? buildSections(session, audioIdx, subIdx, live) : []),
    [session, audioIdx, subIdx, live],
  );
  const copy = () => {
    void navigator.clipboard?.writeText(sectionsText(sections)).then(() => {
      setCopied(true);
      window.setTimeout(() => setCopied(false), 1500);
    }, () => undefined);
  };
  return (
    <div className="stats-nerds" role="group" aria-label="Stats for nerds">
      <div className="stats-nerds-head">
        <span className="facts-h">STATS FOR NERDS</span>
        <button type="button" className="btn focusable" onClick={copy}>{copied ? 'Copied' : 'Copy'}</button>
        <button type="button" className="btn focusable" onClick={onClose} aria-label="Close stats for nerds">Close</button>
      </div>
      {sections.map((sec) => (
        <div key={sec.title} className="stats-nerds-sec">
          <span className="stats-nerds-t">{sec.title}</span>
          {sec.rows.map(([k, v], i) => (
            <div key={`${k}${i}`} className="facts-row"><span>{k}</span><span>{v}</span></div>
          ))}
        </div>
      ))}
    </div>
  );
}
