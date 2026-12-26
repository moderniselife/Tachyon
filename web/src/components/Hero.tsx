import { Link, useNavigate } from 'react-router-dom';
import type { Hero as HeroT } from '../api/types';
import { mediaUrl } from '../api/client';
import { useStatus } from '../api/hooks';
import { fmtSeconds } from '../lib/format';
import { useWatchlist } from '../lib/watchlist';
import { Badge } from './Badge';
import { IconBolt, IconCheck, IconPlay, IconPlus } from './Icons';
import { PlayLink } from './PlayLink';
import { Skel } from './Skeleton';
import { useState, type MouseEvent } from 'react';
import { useAmbient } from './Ambient';
import { useSettings } from '../lib/settings';
import { useCropFocus } from '../lib/cropFocus';

export function Hero({ hero }: { hero: HeroT }) {
  const { data: status } = useStatus();
  const { mode } = useSettings();
  const [listed, toggle] = useWatchlist(hero.id);
  const [imgOk, setImgOk] = useState(false);
  const navigate = useNavigate();
  const detail = `/title/${hero.id}${hero.kind === 'movie' ? '' : '#episodes'}`;
  // Clicking the card itself (not one of its buttons) opens the title's page.
  const open = (e: MouseEvent<HTMLElement>) => {
    if (e.defaultPrevented || (e.target as HTMLElement).closest('a, button')) return;
    navigate(detail);
  };
  const next = hero.next;
  const playId = next?.id ?? hero.id;
  const playLabel = next ? `${next.positionMs ? 'Resume' : 'Play'} ${next.code}` : 'Play';
  // Phones get the poster (portrait), everything else the backdrop (landscape).
  const portrait = mode === 'mobile' && !!hero.art.poster;
  // No wide art: blur the poster into a wash and stand the poster itself on the right.
  const posterOnly = !portrait && !hero.art.backdrop && !!hero.art.poster;
  const image = mediaUrl(portrait || posterOnly ? hero.art.poster : hero.art.backdrop ?? hero.art.poster, portrait || posterOnly ? 900 : 1920);
  useAmbient(hero.art.backdrop ?? hero.art.poster, hero.art.bg);
  // keep the face in view when the backdrop is cropped to this window
  const crop = useCropFocus(portrait || posterOnly || !hero.art.backdrop ? undefined : hero.art.backdropFocus);
  const showSpeed = !!next?.ready && status?.medianStartMs != null && status.medianStartMs >= 1000;
  return (
    <section className={`billboard ${portrait ? 'is-portrait' : ''} ${posterOnly ? 'is-poster-only' : ''}`} aria-label="Featured" onClick={open} style={{ '--hero-bg': hero.art.bg } as React.CSSProperties}>
      <div className="bb-art" aria-hidden="true">
        {image && (
          <img
            ref={crop.ref}
            src={image}
            alt=""
            className={imgOk ? 'is-loaded' : ''}
            style={crop.style}
            onLoad={() => {
              setImgOk(true);
              crop.onLoad();
            }}
          />
        )}
        {posterOnly && image && <img src={image} alt="" className={`bb-poster ${imgOk ? 'is-loaded' : ''}`} />}
      </div>
      <div className="bb-body">
        <div className="bb-kicker">
          {hero.badge ? <Badge badge={hero.badge} className="bb-badge" /> : <span className="badge bb-badge">{hero.label}</span>}
          <span className="bb-meta">{hero.meta}</span>
        </div>
        {hero.logo ? (
          <h1 className="bb-title bb-title-logo"><img src={mediaUrl(hero.logo) ?? ''} alt={hero.title} /></h1>
        ) : (
          <h1 className="bb-title">{hero.title}</h1>
        )}
        {hero.overview && <p className="bb-overview">{hero.overview}</p>}
        <div className="bb-actions">
          <PlayLink id={playId} className="btn btn-primary bb-play hero-play focusable">
            <IconPlay size={20} />
            {playLabel}
          </PlayLink>
          <Link to={detail} className="btn focusable">{hero.kind === 'movie' ? 'More info' : 'Episodes'}</Link>
          <button type="button" className="btn btn-icon focusable" aria-pressed={listed} aria-label={listed ? 'Remove from my list' : 'Add to my list'} onClick={toggle}>
            {listed ? <IconCheck size={20} /> : <IconPlus size={20} />}
          </button>
          {showSpeed && <span className="bb-speed"><IconBolt />Starts in {fmtSeconds(status!.medianStartMs!)}</span>}
        </div>
        {next?.positionMs && next.durationMs ? (
          <div className="bb-resume" aria-label={`${Math.round(next.positionMs / 60000)} of ${Math.round(next.durationMs / 60000)} minutes watched`}>
            <i style={{ width: `${Math.min(100, (next.positionMs / next.durationMs) * 100)}%` }} />
          </div>
        ) : null}
      </div>
    </section>
  );
}

export function HeroSkeleton() {
  return (
    <section className="billboard is-loading" aria-hidden="true">
      <div className="bb-body">
        <Skel className="skel-text hero-sk-kicker" />
        <Skel className="hero-sk-title" />
        <Skel className="skel-text hero-sk-line" />
        <Skel className="skel-text hero-sk-line hero-sk-line-2" />
        <div className="bb-actions"><Skel className="hero-sk-btn" /><Skel className="hero-sk-btn hero-sk-btn-2" /></div>
      </div>
    </section>
  );
}
