import { ChannelLogo } from './ChannelLogo';
import { HealthDot } from './HealthDot';
import { memo, useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from 'react';
import type { Channel, Guide, Programme } from '../api/livetv';
import { fmtTime } from '../api/livetv';
import { CHANNEL_W, HEADER_H, PX_PER_MIN, ROW_H, gridWidth, layoutRow, nowOffset, scrollForTime, timeTicks, visibleCells, visibleRows, type Cell } from '../lib/guide';

interface Props {
  channels: Channel[];
  guide: Guide | undefined;
  startMs: number;
  endMs: number;
  onSelect: (p: Programme, channel: Channel) => void;
  onWatch: (channel: Channel) => void;
  /** Scrolled near the last channel: load more. */
  onNearEnd?: () => void;
}

const Row = memo(function Row({
  channel, cells, top, scrollLeft, viewportW, nowMs, onSelect, onWatch,
}: {
  channel: Channel;
  cells: Cell<Programme>[];
  top: number;
  scrollLeft: number;
  viewportW: number;
  nowMs: number;
  onSelect: (p: Programme, c: Channel) => void;
  onWatch: (c: Channel) => void;
}) {
  const shown = visibleCells(cells, scrollLeft, viewportW);
  return (
    <div className="gg-row" role="row" style={{ top, height: ROW_H }}>
      <button type="button" className="gg-chan focusable" onClick={() => onWatch(channel)} aria-label={`Watch ${channel.name}`}>
        <span className="gg-num">{channel.number}</span>
        <ChannelLogo channel={channel} className="gg-logo" />
        <span className="gg-name"><HealthDot health={channel.health} />{channel.name}</span>
      </button>
      {shown.map((c) => {
        const live = Date.parse(c.p.start) <= nowMs && Date.parse(c.p.stop) > nowMs;
        return (
          <button
            key={c.p.id}
            type="button"
            role="gridcell"
            className={`gg-cell focusable ${live ? 'is-live' : ''} ${c.clippedStart ? 'is-cs' : ''} ${c.clippedEnd ? 'is-ce' : ''} ${c.p.recordingState ? `rec-${c.p.recordingState}` : ''}`}
            // A programme that started before the visible time keeps its words in view, just right
            // of the channel column, instead of scrolling them away under it.
            style={{ left: CHANNEL_W + c.left, width: c.width - 2, paddingLeft: 10 + Math.max(0, Math.min(scrollLeft - c.left, c.width - 120)) }}
            onClick={() => onSelect(c.p, channel)}
            title={`${c.p.title || channel.name} · ${fmtTime(c.p.start)}`}
          >
            <span className="gg-title">
              {c.p.recordingState && c.p.recordingState !== 'cancelled' && <i className="gg-dot" aria-label={`Recording ${c.p.recordingState}`} />}
              {c.p.title || channel.name}
            </span>
            <span className="gg-sub">{c.p.subtitle ?? c.p.episodeNum ?? fmtTime(c.p.start)}{c.p.isNew ? ' · New' : ''}</span>
          </button>
        );
      })}
    </div>
  );
});

/** The guide: a time axis across, channels down. Rows are virtualised and each row only renders the programmes in view. */
export function GuideGrid({ channels, guide, startMs, endMs, onSelect, onWatch, onNearEnd }: Props) {
  const scroller = useRef<HTMLDivElement>(null);
  const [view, setView] = useState({ left: 0, top: 0, w: 1200, h: 700 });
  const [nowMs, setNowMs] = useState(() => Date.now());
  const raf = useRef(0);

  const sync = useCallback(() => {
    const el = scroller.current;
    if (!el) return;
    setView((v) => (v.left === el.scrollLeft && v.top === el.scrollTop && v.w === el.clientWidth && v.h === el.clientHeight ? v : { left: el.scrollLeft, top: el.scrollTop, w: el.clientWidth, h: el.clientHeight }));
  }, []);
  const onScroll = useCallback(() => {
    cancelAnimationFrame(raf.current);
    raf.current = requestAnimationFrame(sync);
  }, [sync]);

  useLayoutEffect(() => {
    sync();
    const el = scroller.current;
    if (!el || typeof ResizeObserver === 'undefined') return;
    const ro = new ResizeObserver(sync);
    ro.observe(el);
    return () => ro.disconnect();
  }, [sync]);

  useEffect(() => {
    const t = setInterval(() => setNowMs(Date.now()), 30_000);
    return () => clearInterval(t);
  }, []);

  const width = gridWidth(startMs, endMs);
  const jumpToNow = useCallback(() => {
    scroller.current?.scrollTo({ left: scrollForTime(Date.now(), startMs, 20 * PX_PER_MIN), behavior: 'smooth' });
  }, [startMs]);
  const didInit = useRef(false);
  useEffect(() => {
    if (didInit.current || !scroller.current) return;
    didInit.current = true;
    scroller.current.scrollLeft = scrollForTime(Date.now(), startMs, 20 * PX_PER_MIN);
  }, [startMs]);

  // layout per channel, memoised on the guide
  const rows = useMemo(() => {
    const byChannel = new Map(guide?.channels.map((c) => [c.channelId, c.programmes]));
    return channels.map((c) => layoutRow(byChannel.get(c.id) ?? [], startMs, endMs));
  }, [channels, guide, startMs, endMs]);

  const ticks = useMemo(() => timeTicks(startMs, endMs), [startMs, endMs]);
  const [first, last] = visibleRows(view.top, Math.max(0, view.h - HEADER_H), channels.length);
  const now = nowOffset(nowMs, startMs, endMs);
  useEffect(() => {
    if (onNearEnd && channels.length > 0 && last >= channels.length - 15) onNearEnd();
  }, [onNearEnd, last, channels.length]);

  return (
    <div className="gg-wrap">
      <button type="button" className="chip focusable gg-now-btn" onClick={jumpToNow}>Now</button>
      <div className="gg-scroll" ref={scroller} onScroll={onScroll} role="grid" aria-label="TV guide" aria-rowcount={channels.length}>
        <div className="gg-inner" style={{ width: CHANNEL_W + width, height: HEADER_H + channels.length * ROW_H }}>
          <div className="gg-head" style={{ height: HEADER_H }} role="row">
            <div className="gg-corner" style={{ width: CHANNEL_W }} />
            {ticks.map((t) => (
              <span key={t.ms} className={`gg-tick ${t.major ? 'is-major' : ''}`} style={{ left: CHANNEL_W + t.x }}>{fmtTime(t.ms)}</span>
            ))}
          </div>
          <div className="gg-body" style={{ top: HEADER_H }}>
            {now !== null && <div className="gg-nowline" style={{ left: CHANNEL_W + now }} aria-hidden="true" />}
            {channels.slice(first, last).map((c, i) => (
              <Row
                key={c.id}
                channel={c}
                cells={rows[first + i]}
                top={(first + i) * ROW_H}
                scrollLeft={view.left}
                viewportW={view.w}
                nowMs={nowMs}
                onSelect={onSelect}
                onWatch={onWatch}
              />
            ))}
          </div>
        </div>
      </div>
    </div>
  );
}
