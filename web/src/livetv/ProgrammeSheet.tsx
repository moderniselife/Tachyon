import { useEffect, useRef } from 'react';
import { useCancelRecording, useCreateRule, useSchedule, fmtDay, fmtRange, type Channel, type LiveStatus, type Programme } from '../api/livetv';
import { IconClose, IconPlay, IconRadio } from '../components/Icons';

/** Details of a programme with Watch / Record / Record series. */
export function ProgrammeSheet({ programme, channel, status, onClose, onWatch }: { programme: Programme; channel: Channel; status: LiveStatus | undefined; onClose: () => void; onWatch: (c: Channel) => void }) {
  const schedule = useSchedule();
  const cancel = useCancelRecording();
  const rule = useCreateRule();
  const ref = useRef<HTMLDivElement>(null);
  const now = Date.now();
  const onNow = Date.parse(programme.start) <= now && Date.parse(programme.stop) > now;
  const over = Date.parse(programme.stop) <= now;
  const rec = programme.recordingState && programme.recordingState !== 'cancelled' ? programme.recordingState : null;
  const canRecord = status?.canRecord ?? true;

  useEffect(() => {
    ref.current?.focus();
    const key = (e: KeyboardEvent) => e.key === 'Escape' && onClose();
    window.addEventListener('keydown', key);
    return () => window.removeEventListener('keydown', key);
  }, [onClose]);

  const error = (schedule.error ?? rule.error ?? cancel.error) as Error | null;
  const done = schedule.isSuccess ? schedule.data : null;
  return (
    <div className="sheet-back" onClick={onClose}>
      <div className="sheet" role="dialog" aria-modal="true" aria-label={programme.title} tabIndex={-1} ref={ref} onClick={(e) => e.stopPropagation()}>
        <button type="button" className="icon-btn sheet-x focusable" aria-label="Close" onClick={onClose}><IconClose size={20} /></button>
        <div className="sheet-kicker">
          <span>{channel.number} {channel.name}</span>
          <span>{fmtDay(programme.start)} · {fmtRange(programme.start, programme.stop)}</span>
          {onNow && <span className="tv-badge is-live">LIVE</span>}
          {programme.isNew && <span className="tv-badge">NEW</span>}
          {programme.isPremiere && <span className="tv-badge">PREMIERE</span>}
        </div>
        <h2 className="sheet-title">{programme.title}</h2>
        {(programme.subtitle || programme.episodeNum) && <div className="sheet-sub">{[programme.episodeNum, programme.subtitle].filter(Boolean).join(' · ')}</div>}
        {programme.description && <p className="sheet-desc">{programme.description}</p>}
        {programme.categories.length > 0 && <div className="chips">{programme.categories.map((c) => <span key={c} className="chip is-static">{c}</span>)}</div>}
        {rec && <p className={`sheet-rec rec-${rec}`}>{rec === 'conflict' ? 'Recording conflict: no free tuner' : rec === 'recording' ? 'Recording now' : rec === 'recorded' ? 'Recorded' : 'Scheduled to record'}</p>}
        {error && <p className="sheet-error" role="alert">{error.message}</p>}
        {done?.state === 'conflict' && <p className="sheet-error" role="status">{done.detail}</p>}
        <div className="sheet-actions">
          {!over && <button type="button" className="btn btn-primary focusable" onClick={() => { onClose(); onWatch(channel); }} disabled={!onNow && false}><IconPlay size={20} />{onNow ? 'Watch live' : 'Watch channel'}</button>}
          {!over && !rec && canRecord && (
            <button type="button" className="btn focusable" onClick={() => schedule.mutate(programme.id)} disabled={schedule.isPending}><IconRadio size={18} />Record</button>
          )}
          {rec && rec !== 'recorded' && (
            <button type="button" className="btn focusable" onClick={() => programme.recordingId && cancel.mutate(programme.recordingId, { onSuccess: onClose })} disabled={cancel.isPending}>Cancel recording</button>
          )}
          {!over && canRecord && (
            <button type="button" className="btn focusable" onClick={() => rule.mutate({ programmeId: programme.id, newOnly: false }, { onSuccess: onClose })} disabled={rule.isPending}>Record series</button>
          )}
        </div>
      </div>
    </div>
  );
}
