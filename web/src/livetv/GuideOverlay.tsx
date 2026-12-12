import { useCallback, useMemo, useState } from 'react';
import { useNavigate } from 'react-router-dom';
import { useChannelPages, useGuide, useLiveStatus, type Channel, type Programme } from '../api/livetv';
import { IconClose } from '../components/Icons';
import { floorToStep } from '../lib/guide';
import { GuideGrid } from './GuideGrid';
import { ProgrammeSheet } from './ProgrammeSheet';

const HOUR = 3600_000;

/**
 * The guide over a playing channel: this channel's network first (one click for every
 * channel), picking a channel switches to it and the picture keeps playing underneath.
 */
export function GuideOverlay({ channel, onClose }: { channel: Channel | undefined; onClose: () => void }) {
  const navigate = useNavigate();
  const { data: status } = useLiveStatus();
  const networkId = channel?.network?.id ?? null;
  const [all, setAll] = useState(!networkId);
  const pages = useChannelPages({ network: all ? null : networkId }, true);
  const list = useMemo(() => pages.data?.pages.flatMap((p) => p.items) ?? [], [pages.data]);
  const more = useCallback(() => {
    if (pages.hasNextPage && !pages.isFetchingNextPage) void pages.fetchNextPage();
  }, [pages]);
  const startMs = useMemo(() => floorToStep(Date.now() - HOUR / 2), []);
  const endMs = startMs + 8 * HOUR;
  const ids = useMemo(() => list.map((c) => c.id), [list]);
  const guide = useGuide(new Date(startMs).toISOString(), new Date(endMs).toISOString(), true, ids);
  const [sel, setSel] = useState<{ p: Programme; c: Channel } | null>(null);

  const watch = useCallback(
    (c: Channel) => {
      onClose();
      if (c.id !== channel?.id) navigate(`/live/${c.id}`, { replace: true });
    },
    [channel?.id, navigate, onClose],
  );
  const select = useCallback(
    (p: Programme, c: Channel) => {
      const now = Date.now();
      // what is on now plays straight away; anything else opens its details (record it)
      if (new Date(p.start).getTime() <= now && new Date(p.stop).getTime() > now) watch(c);
      else setSel({ p, c });
    },
    [watch],
  );

  return (
    <div className="pl-guide" role="dialog" aria-label="Guide" onPointerDown={(e) => e.stopPropagation()}>
      <div className="pl-guide-head">
        <strong>Guide</strong>
        {networkId && (
          <div className="chips">
            <button type="button" className={`chip focusable ${!all ? 'is-on' : ''}`} aria-pressed={!all} onClick={() => setAll(false)}>
              {channel?.network?.name ?? 'This network'}
            </button>
            <button type="button" className={`chip focusable ${all ? 'is-on' : ''}`} aria-pressed={all} onClick={() => setAll(true)}>
              All channels
            </button>
          </div>
        )}
        <span className="pl-spacer" />
        <button type="button" className="pl-btn focusable" aria-label="Close guide" onClick={onClose}>
          <IconClose size={20} />
        </button>
      </div>
      <GuideGrid channels={list} guide={guide.data} startMs={startMs} endMs={endMs} onSelect={select} onWatch={watch} onNearEnd={more} />
      {sel && <ProgrammeSheet programme={sel.p} channel={sel.c} status={status} onClose={() => setSel(null)} onWatch={watch} />}
    </div>
  );
}
