import { useEffect, useRef, useState } from 'react';
import { Link, useLocation, useNavigate } from 'react-router-dom';
import { mediaUrl } from '../api/client';
import {
  loosenedLine, MOODS, NO_ANSWERS, timeOptions, useWhatToWatch, WHO, window4,
  type Answers, type WhatPick, type WhatShelf,
} from '../api/whatToWatch';
import { LandscapeSkeleton, PosterCard, Row, titleHref } from '../components/Cards';
import { IconBack } from '../components/Icons';
import { usePageTitle } from '../lib/usePageTitle';

/** Where the person is: a question (0 to 3) or the answer. Kept in the history, so Back steps back. */
interface Place {
  step: 0 | 1 | 2 | 3 | 4;
  answers: Answers;
}
const RESULTS = 4;

function Choice({ label, caption, onClick }: { label: string; caption?: string; onClick: () => void }) {
  return (
    <button type="button" className="wtw-choice focusable" onClick={onClick}>
      <span>{label}</span>
      {caption && <small>{caption}</small>}
    </button>
  );
}

function Shelves({ shelves }: { shelves: WhatShelf[] }) {
  return (
    <>
      {shelves.map((s) => (
        <Row key={s.id} id={`wtw-${s.id}`} title={s.title} subtitle={s.subtitle ?? undefined} className="row-poster">
          {s.items.map((it) => <PosterCard key={it.id} item={it} caption line={it.reason ?? undefined} />)}
        </Row>
      ))}
    </>
  );
}

function BigPick({ pick, onElse, more }: { pick: WhatPick; onElse: () => void; more: boolean }) {
  const wide = mediaUrl(pick.art.backdrop ?? pick.art.poster, 1600);
  return (
    <article className="wtw-pick" aria-label={pick.title}>
      {wide && <img src={wide} alt="" className="wtw-pick-art" />}
      <div className="wtw-pick-shade" aria-hidden="true" />
      <div className="wtw-pick-text">
        <h2>{pick.title}</h2>
        <p className="wtw-pick-detail">{[pick.year, pick.detail].filter(Boolean).join(' · ')}</p>
        <p className="wtw-pick-reason">{pick.reason}</p>
        {pick.overview && <p className="wtw-pick-overview">{pick.overview}</p>}
        <div className="wtw-pick-actions">
          <Link to={titleHref(pick)} className="btn btn-primary focusable">Details</Link>
          {more && <button type="button" className="btn focusable" onClick={onElse}>Something else</button>}
        </div>
      </div>
    </article>
  );
}

function Results({ answers, change, startOver }: { answers: Answers; change: (a: Answers) => void; startOver: () => void }) {
  const q = useWhatToWatch(answers);
  const key = JSON.stringify(answers);
  const [off, setOff] = useState({ key, n: 0 });
  const offset = off.key === key ? off.n : 0;
  const data = q.data;
  const fresh = !!data && !q.isPlaceholderData;
  if (q.isError && !data) {
    return (
      <div className="wtw-empty" role="alert">
        <p>We couldn’t load suggestions. Check your connection and try again.</p>
        <button type="button" className="btn btn-primary focusable" onClick={() => void q.refetch()}>Try again</button>
        <button type="button" className="btn focusable" onClick={startOver}>Start over</button>
      </div>
    );
  }
  if (!data || !fresh) {
    return (
      <div className="wtw-wait" aria-busy="true" role="status">
        <p>Finding something for you…</p>
        <div className="row-scroll" aria-hidden="true">{Array.from({ length: 4 }, (_, i) => <LandscapeSkeleton key={i} />)}</div>
      </div>
    );
  }
  const { big, more } = window4(data.picks, offset);
  const line = loosenedLine(data.loosened);
  if (!big) {
    return (
      <div className="wtw-empty">
        <p>Nothing in your library fits that yet. Try changing an answer.</p>
        <button type="button" className="btn btn-primary focusable" onClick={startOver}>Start over</button>
      </div>
    );
  }
  return (
    <div className="wtw-results">
      {line && <p className="wtw-loosened" role="status">{line}</p>}
      <BigPick pick={big} more={data.picks.length > 1} onElse={() => setOff({ key, n: offset + 1 })} />
      {more.length > 0 && (
        <section className="wtw-more" aria-labelledby="wtw-more-title">
          <h2 id="wtw-more-title" className="row-title">Not quite right? Tell me more</h2>
          <div className="wtw-more-grid">
            {more.map((p) => (
              <div key={p.id} className="wtw-more-item">
                <PosterCard item={p} caption />
                <div className="wtw-more-actions">
                  <button type="button" className="btn focusable" aria-label={`More like ${p.title}`} onClick={() => change({ ...answers, like: [...answers.like, p.id] })}>More like this</button>
                  <button type="button" className="btn focusable" aria-label={`Not ${p.title}`} onClick={() => change({ ...answers, exclude: [...answers.exclude, p.id] })}>Not this</button>
                </div>
              </div>
            ))}
          </div>
        </section>
      )}
      <Shelves shelves={data.shelves} />
      <button type="button" className="btn focusable wtw-over" onClick={startOver}>Start over</button>
    </div>
  );
}

/** "Not sure what to watch?": film or show, a mood, how much time, who's watching, then a pick. */
export default function WhatToWatch() {
  usePageTitle('Not sure what to watch?');
  const navigate = useNavigate();
  const loc = useLocation();
  const place = (loc.state as Place | null) ?? { step: 0, answers: NO_ANSWERS };
  const { step, answers } = place;
  const go = (next: Place, replace = false) => navigate('.', { state: next, replace });
  const startOver = () => navigate('.', { state: null, replace: true });
  const host = useRef<HTMLDivElement>(null);
  // on a TV (and for the keyboard) the first answer has focus, so the D-pad has somewhere to begin
  useEffect(() => {
    if (step < RESULTS) host.current?.querySelector<HTMLElement>('.wtw-choice')?.focus({ preventScroll: true });
  }, [step]);
  // step 0 shows the shelves, from the same unanswered question Surprise me uses
  const shelves = useWhatToWatch(NO_ANSWERS, step === 0);

  return (
    <div className="wtw" ref={host}>
      <header>
        <button type="button" className="btn btn-icon focusable" aria-label="Back" onClick={() => (step === 0 ? (window.history.length > 1 ? navigate(-1) : navigate('/')) : navigate(-1))}>
          <IconBack size={18} />
        </button>
        <h1>Not sure what to watch?</h1>
      </header>

      {step === 0 && (
        <section className="wtw-step" aria-labelledby="wtw-q">
          <h2 id="wtw-q">Film or show?</h2>
          <div className="wtw-choices">
            <Choice label="Film" onClick={() => go({ step: 1, answers: { ...answers, kind: 'movie' } })} />
            <Choice label="Show" onClick={() => go({ step: 1, answers: { ...answers, kind: 'show' } })} />
            <Choice label="Either" onClick={() => go({ step: 1, answers: { ...answers, kind: null } })} />
            <Choice label="Surprise me" caption="Skip the questions" onClick={() => go({ step: RESULTS, answers: NO_ANSWERS })} />
          </div>
          {shelves.data && <Shelves shelves={shelves.data.shelves} />}
        </section>
      )}
      {step === 1 && (
        <section className="wtw-step" aria-labelledby="wtw-q">
          <h2 id="wtw-q">What’s the mood?</h2>
          <div className="wtw-choices">
            {MOODS.map((m) => <Choice key={m.id} label={m.name} onClick={() => go({ step: 2, answers: { ...answers, mood: m.id } })} />)}
            <Choice label="Any mood" onClick={() => go({ step: 2, answers: { ...answers, mood: null } })} />
          </div>
        </section>
      )}
      {step === 2 && (
        <section className="wtw-step" aria-labelledby="wtw-q">
          <h2 id="wtw-q">How much time have you got?</h2>
          <div className="wtw-choices">
            {timeOptions(answers.kind).map((o) => <Choice key={o.name} label={o.name} caption={o.caption} onClick={() => go({ step: 3, answers: { ...answers, time: o.id } })} />)}
          </div>
        </section>
      )}
      {step === 3 && (
        <section className="wtw-step" aria-labelledby="wtw-q">
          <h2 id="wtw-q">Who’s watching?</h2>
          <div className="wtw-choices">
            {WHO.map((w) => <Choice key={w.id} label={w.name} onClick={() => go({ step: RESULTS, answers: { ...answers, who: w.id } })} />)}
          </div>
        </section>
      )}
      {step === RESULTS && <Results answers={answers} change={(a) => go({ step: RESULTS, answers: a }, true)} startOver={startOver} />}
    </div>
  );
}
