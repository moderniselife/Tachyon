import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { matchPath, useLocation, useNavigate } from 'react-router-dom';
import { useAuth } from '../lib/auth';
import { useMusicPlayer } from '../lib/musicPlayer';
import { PlayerInner } from '../pages/Player';
import { resetWatchGuard } from '../lib/sleepAndWatch';
import { clampPos, PlayDockCtx, type PlayDock, type PlayTarget, type Pos } from './dockContext';

const STEP = 24;

/**
 * Where the video player lives. It sits above the routes, so the same <video> carries on when the
 * viewer shrinks it to a floating window and browses other pages, and when they expand it again.
 * Leaving the player page any other way (Back, a link) still ends the play, as before.
 */
export function PlayerHost() {
  const { token } = useAuth();
  const location = useLocation();
  const navigate = useNavigate();
  const hasMusic = useMusicPlayer().current !== null;
  const m = matchPath('/play/:id', location.pathname);
  const onRoute = useMemo<PlayTarget | null>(
    () => (m ? { id: m.params.id ?? '', search: location.search, state: location.state } : null),
    [m?.params.id, location.search, location.state], // eslint-disable-line react-hooks/exhaustive-deps
  );
  // What was playing when it was shrunk, and whether it is (still) shrunk.
  const [kept, setKept] = useState<PlayTarget | null>(null);
  const [minimized, setMinimized] = useState(false);
  useEffect(() => {
    if (onRoute) {
      setKept(onRoute);
      setMinimized(false);
    }
  }, [onRoute]);

  const target = onRoute ?? (minimized ? kept : null);
  const mini = !onRoute && target !== null;
  // closing the player drops the sleep timer and the "still watching" count
  useEffect(() => { if (!target) resetWatchGuard(); }, [target]);
  const targetRef = useRef(target);
  targetRef.current = target;

  const dock = useMemo<PlayDock | null>(() => {
    if (!target) return null;
    const open = (t: PlayTarget, opts?: { replace?: boolean }) => navigate(`/play/${t.id}${t.search}`, { replace: opts?.replace, state: t.state });
    return {
      target,
      mini,
      minimize: () => {
        setKept(target);
        setMinimized(true);
      },
      expand: () => open(target),
      close: () => {
        setMinimized(false);
        setKept(null);
      },
      replace: (id, search, state) => {
        const t = { id, search, state };
        if (mini) setKept(t);
        else open(t, { replace: true });
      },
      updateSearch: (fn) => {
        const cur = targetRef.current;
        if (!cur) return;
        const p = new URLSearchParams(cur.search);
        const next = fn(p) ?? p;
        const search = next.toString() ? `?${next.toString()}` : '';
        const t = { ...cur, search };
        setKept(t);
        if (!mini) navigate(`/play/${t.id}${search}`, { replace: true, state: t.state });
      },
    };
  }, [target, mini, navigate]);

  // ---- the floating window: where it is, and moving it (pointer drag, or the arrow keys) ----
  const box = useRef<HTMLDivElement>(null);
  const [pos, setPos] = useState<Pos | null>(null);
  const drag = useRef<{ dx: number; dy: number; moved: boolean; px: number; py: number } | null>(null);
  const justDragged = useRef(false);
  const place = useCallback((p: Pos) => {
    const el = box.current;
    if (!el) return;
    const r = el.getBoundingClientRect();
    setPos(clampPos(p, r.width, r.height, window.innerWidth, window.innerHeight));
  }, []);
  useEffect(() => {
    if (!mini || !pos) return;
    const on = () => place(pos);
    window.addEventListener('resize', on);
    return () => window.removeEventListener('resize', on);
  }, [mini, pos, place]);
  const onDown = (e: React.PointerEvent<HTMLDivElement>) => {
    if (!mini || (e.pointerType === 'mouse' && e.button !== 0)) return;
    if ((e.target as HTMLElement).closest('button, a, input, [role="menu"]') && !(e.target as HTMLElement).closest('.vdock-grip')) return;
    const r = box.current!.getBoundingClientRect();
    drag.current = { dx: e.clientX - r.left, dy: e.clientY - r.top, moved: false, px: e.clientX, py: e.clientY };
  };
  const onMove = (e: React.PointerEvent<HTMLDivElement>) => {
    const d = drag.current;
    if (!d) return;
    if (!d.moved && Math.hypot(e.clientX - d.px, e.clientY - d.py) < 6) return;
    if (!d.moved) e.currentTarget.setPointerCapture?.(e.pointerId); // only once it is a drag, so a tap still reaches the picture
    d.moved = true;
    place({ x: e.clientX - d.dx, y: e.clientY - d.dy });
  };
  const onUp = () => {
    if (drag.current?.moved) justDragged.current = true;
    drag.current = null;
  };
  const onGripKey = (e: React.KeyboardEvent) => {
    const d = { ArrowLeft: [-STEP, 0], ArrowRight: [STEP, 0], ArrowUp: [0, -STEP], ArrowDown: [0, STEP] }[e.key];
    if (!d) return;
    e.preventDefault();
    e.stopPropagation();
    const r = box.current!.getBoundingClientRect();
    place({ x: r.left + d[0], y: r.top + d[1] });
  };

  if (!token || !target || !dock) return null;
  const style = mini && pos ? { left: pos.x, top: pos.y, right: 'auto', bottom: 'auto' } : undefined;
  return (
    <PlayDockCtx.Provider value={dock}>
      <div
        ref={box}
        className={`vdock ${mini ? `is-mini ${hasMusic ? 'above-music' : ''}` : ''}`}
        style={style}
        role={mini ? 'group' : undefined}
        aria-label={mini ? 'Mini player' : undefined}
        onPointerDown={onDown}
        onPointerMove={onMove}
        onPointerUp={onUp}
        onPointerCancel={onUp}
        onClickCapture={(e) => {
          // the click that ends a drag is not a tap on the picture
          if (justDragged.current) {
            justDragged.current = false;
            e.stopPropagation();
            e.preventDefault();
          }
        }}
      >
        <PlayerInner key={target.id} id={target.id} />
        {mini && (
          <button type="button" className="vdock-grip focusable" aria-label="Move the mini player (arrow keys)" onKeyDown={onGripKey}>
            <span aria-hidden="true" />
          </button>
        )}
      </div>
    </PlayDockCtx.Provider>
  );
}
