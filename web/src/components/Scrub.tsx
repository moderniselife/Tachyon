import { useRef, useState, type KeyboardEvent as RKeyboardEvent, type PointerEvent as RPointerEvent } from 'react';
import { mediaUrl } from '../api/client';
import type { Chapter, TrickplayManifest } from '../api/types';
import { chapterAt, chapterName, chapterTicks } from '../lib/chapters';
import { fmtClock } from '../lib/format';
import { locateTile, sheetUrl } from '../lib/trickplay';

/** The thumbnail for a scrub position, cut from a trickplay sheet. */
function ScrubPreview({ m, ms, left }: { m: TrickplayManifest; ms: number; left: number }) {
  const t = locateTile(m, ms);
  const url = mediaUrl(sheetUrl(m, t.sheet));
  return (
    <span
      className="scrub-preview"
      aria-hidden="true"
      style={{ left: `${left}%`, width: m.tileWidth, height: m.tileHeight, backgroundImage: url ? `url(${url})` : undefined, backgroundPosition: `-${t.x}px -${t.y}px`, backgroundSize: `${m.columns * m.tileWidth}px ${m.rows * m.tileHeight}px` }}
    />
  );
}

export function Scrub({ pos, dur, buffered, onSeek, onPreview, disabled, trickplay, chapters }: { pos: number; dur: number; buffered: number; onSeek: (ms: number) => void; onPreview?: (ms: number | null) => void; disabled?: boolean; trickplay?: TrickplayManifest; chapters?: Chapter[] }) {
  const track = useRef<HTMLDivElement>(null);
  const [drag, setDrag] = useState<number | null>(null);
  const [hover, setHover] = useState<number | null>(null);
  const ratioAt = (clientX: number) => {
    const r = track.current!.getBoundingClientRect();
    return Math.min(1, Math.max(0, (clientX - r.left) / r.width));
  };
  const shownPos = drag ?? pos;
  const pct = dur > 0 ? (shownPos / dur) * 100 : 0;
  const bufPct = dur > 0 ? Math.min(100, (buffered / dur) * 100) : 0;
  const down = (e: RPointerEvent) => {
    if (disabled || dur <= 0) return;
    e.currentTarget.setPointerCapture(e.pointerId);
    const ms = ratioAt(e.clientX) * dur;
    setDrag(ms);
    onPreview?.(ms);
  };
  const move = (e: RPointerEvent) => {
    if (dur <= 0) return;
    const ms = ratioAt(e.clientX) * dur;
    setHover(ms);
    if (drag !== null) {
      setDrag(ms);
      onPreview?.(ms);
    }
  };
  const up = (e: RPointerEvent) => {
    if (drag === null) return;
    onSeek(ratioAt(e.clientX) * dur);
    setDrag(null);
    onPreview?.(null);
  };
  const key = (e: RKeyboardEvent) => {
    if (disabled) return;
    const step = e.shiftKey ? 30_000 : 5_000;
    if (e.key === 'ArrowLeft') onSeek(Math.max(0, pos - step));
    else if (e.key === 'ArrowRight') onSeek(Math.min(dur, pos + step));
    else if (e.key === 'Home') onSeek(0);
    else if (e.key === 'End') onSeek(dur);
    else return;
    // Claim the key so spatial navigation doesn't move focus off the slider.
    e.preventDefault();
    e.stopPropagation();
    e.nativeEvent.stopImmediatePropagation();
  };
  return (
    <div
      className={`scrub ${drag !== null ? 'is-drag' : ''} ${disabled ? 'is-disabled' : ''}`}
      role="slider"
      tabIndex={disabled ? -1 : 0}
      aria-label="Seek"
      aria-valuemin={0}
      aria-valuemax={Math.round(dur / 1000)}
      aria-valuenow={Math.round(shownPos / 1000)}
      aria-valuetext={`${fmtClock(shownPos)} of ${fmtClock(dur)}`}
      onKeyDown={key}
      onPointerDown={down}
      onPointerMove={move}
      onPointerUp={up}
      onPointerCancel={() => { setDrag(null); onPreview?.(null); }}
      onPointerLeave={() => setHover(null)}
    >
      <div className="scrub-track" ref={track}>
        <i className="scrub-buf" style={{ width: `${bufPct}%` }} />
        <i className="scrub-fill" style={{ width: `${pct}%` }} />
        {chapterTicks(chapters, dur).map((p) => <i key={p} className="scrub-chapter" style={{ left: `${p}%` }} />)}
        <i className="scrub-thumb" style={{ left: `${pct}%` }} />
        {(hover !== null || drag !== null) && dur > 0 && trickplay && <ScrubPreview m={trickplay} ms={drag ?? hover!} left={Math.min(96, Math.max(4, ((drag ?? hover!) / dur) * 100))} />}
        {(hover !== null || drag !== null) && dur > 0 && (
          <span className={`scrub-tip ${trickplay ? 'has-preview' : ''}`} style={{ left: `${((drag ?? hover!) / dur) * 100}%` }}>
            {(() => { const i = chapterAt(chapters, drag ?? hover!); return i >= 0 && chapters ? `${chapterName(chapters[i], i)} · ` : ''; })()}{fmtClock(drag ?? hover!)}
          </span>
        )}
      </div>
    </div>
  );
}
