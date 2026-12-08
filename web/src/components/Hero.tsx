import { Link } from 'react-router-dom';
import type { Hero as HeroT } from '../api/types';
import { mediaUrl } from '../api/client';
import { useStatus } from '../api/hooks';
import { fmtSeconds } from '../lib/format';
import { useWatchlist } from '../lib/watchlist';
import { Badge } from './Badge';
import { IconBolt, IconCheck, IconPlay, IconPlus } from './Icons';
import { PlayLink } from './PlayLink';
import { Skel } from './Skeleton';
import { useState } from 'react';

export function Hero({ hero }: { hero: HeroT }) {
  const { data: status } = useStatus();
  const [listed, toggle] = useWatchlist(hero.id);
  const [imgOk, setImgOk] = useState(false);
  const next = hero.next;
  const playId = next?.id ?? hero.id;
  const playLabel = next ? `${next.positionMs ? 'Resume' : 'Play'} ${next.code}` : 'Play';
  const backdrop = mediaUrl(hero.art.backdrop, 1600);
  const showSpeed = !!next?.ready && status?.medianStartMs != null;
  return (
    <section className="hero" aria-label="Featured" style={{ '--hero-bg': hero.art.bg, '--hero-ink': hero.art.ink } as React.CSSProperties}>
      <div className="hero-art" aria-hidden="true">
        {backdrop && <img src={backdrop} alt="" className={imgOk ? 'is-loaded' : ''} onLoad={() => setImgOk(true)} />}
        <i className="ring ring-1" />
        <i className="ring ring-2" />
        <i className="orb" />
        <i className="line line-1" />
        <i className="line line-2" />
        <i className="line line-3" />
        <span className="ghost">{hero.title.toUpperCase()}</span>
      </div>
      <div className="hero-body">
        <div className="hero-kicker">
          {hero.badge ? <Badge badge={hero.badge} upper className="hero-badge" /> : <span className="badge badge-ended hero-badge">{hero.label.toUpperCase()}</span>}
          <span>{hero.meta}</span>
          {next && (<><span aria-hidden="true">{'·'}</span><span>{next.positionMs ? 'Resume' : 'Up next'} {next.code}</span></>)}
        </div>
        {hero.logo ? (
          <h1 className="hero-title hero-title-logo"><img src={mediaUrl(hero.logo) ?? ''} alt={hero.title} /></h1>
        ) : (
          <h1 className="hero-title">{hero.title}</h1>
        )}
        {hero.overview && <p className="hero-overview">{hero.overview}</p>}
        <div className="hero-actions">
          <PlayLink id={playId} className="btn btn-primary hero-play focusable">
            <IconPlay size={22} />
            {playLabel}
            {next?.positionMs && next.durationMs ? <span className="hero-play-extra">{`\u00b7 ${Math.round(next.positionMs / 60000)} of ${Math.round(next.durationMs / 60000)} min`}</span> : null}
          </PlayLink>
          <Link to={`/title/${hero.id}#episodes`} className="btn focusable">{hero.kind === 'movie' ? 'Details' : 'Episodes'}</Link>
          <button type="button" className="btn btn-icon focusable" aria-pressed={listed} aria-label={listed ? 'Remove from my list' : 'Add to my list'} onClick={toggle}>
            {listed ? <IconCheck size={22} /> : <IconPlus size={22} />}
          </button>
          {showSpeed && (
            <span className="hero-speed"><IconBolt />Starts in {fmtSeconds(status!.medianStartMs!)}</span>
          )}
        </div>
      </div>
    </section>
  );
}

export function HeroSkeleton() {
  return (
    <section className="hero" aria-hidden="true">
      <div className="hero-body">
        <Skel className="skel-text hero-sk-kicker" />
        <Skel className="hero-sk-title" />
        <Skel className="skel-text hero-sk-line" />
        <Skel className="skel-text hero-sk-line hero-sk-line-2" />
        <div className="hero-actions"><Skel className="hero-sk-btn" /><Skel className="hero-sk-btn hero-sk-btn-2" /></div>
      </div>
    </section>
  );
}
