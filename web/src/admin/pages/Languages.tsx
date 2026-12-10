import { useEffect, useState } from 'react';
import { Link } from 'react-router-dom';
import { usePageTitle } from '../../lib/usePageTitle';
import { Async, Card, Check, Empty, Field, PageHeader, Pill, Toggle } from '../ui';
import { SHOW_HIDDEN_KEY } from '../../api/client';
import { readStore, writeStore } from '../../lib/storage';
import {
  canRequest,
  hiddenSummary,
  hidingDraftState,
  proposalText,
  requestAllConfirm,
  REASON_LABEL,
  ruleFor,
  setLibraryMode,
  SOURCE_LABEL,
  sourceBreakdown,
  STATUS_LABEL,
  toggleCode,
  unknownBreakdown,
  useHidingAction,
  useHidingConfig,
  useHidingLanguages,
  useHidingTitles,
  useLanguageAction,
  useLanguageConfig,
  useLanguageItems,
  useLanguageScan,
  useRecheckHiding,
  useRequestAll,
  useSaveHiding,
  useSaveLanguageConfig,
  type AnimeRule,
  type HiddenTitle,
  type HidingConfig,
  type ItemStatus,
  type LanguageItem,
  type LibraryMode,
  type ReplaceMode,
  type WhenReplaced,
} from '../languages';
import { useQueryClient } from '@tanstack/react-query';

const TONE: Record<ItemStatus, 'warn' | 'muted' | 'accent' | 'ok' | 'bad'> = { review: 'warn', open: 'muted', sent: 'accent', ignored: 'muted', closed: 'ok' };

function Settings() {
  const cfg = useLanguageConfig();
  const save = useSaveLanguageConfig();
  const [preferred, setPreferred] = useState<string[]>(['en']);
  const [replace, setReplace] = useState<ReplaceMode>('ask');
  const [keepOld, setKeepOld] = useState(false);
  useEffect(() => {
    if (!cfg.data) return;
    setPreferred(cfg.data.preferred);
    setReplace(cfg.data.replace);
    setKeepOld(cfg.data.keepOld);
  }, [cfg.data]);
  return (
    <Card title="Settings">
      <Async q={cfg}>
        {(c) => (
          <form
            className="ad-form"
            onSubmit={(e) => {
              e.preventDefault();
              save.mutate({ preferred, replace, keepOld });
            }}
          >
            <Field label="Wanted audio languages" hint="A copy needs an audio track in one of these. A title’s own original language is always fine too (a Korean drama in Korean is not a dub).">
              <div className="ad-checks">
                {c.languages.map((l) => (
                  <Check key={l.code} checked={preferred.includes(l.code)} onChange={(on) => setPreferred((p) => (on ? [...p, l.code] : p.filter((x) => x !== l.code)))}>
                    {l.name}
                  </Check>
                ))}
              </div>
            </Field>
            <Field label="Replace wrong-language copies" hint="Replacements are searched with the indexer and download client from Requests (native mode).">
              <select className="ad-input" value={replace} onChange={(e) => setReplace(e.target.value as ReplaceMode)}>
                <option value="off">Off (only when I ask from a title page)</option>
                <option value="ask">Ask me first (review below)</option>
                <option value="automatic">Automatic</option>
              </select>
            </Field>
            <Toggle checked={keepOld} onChange={setKeepOld} label="Keep the old copy after replacing" description="Off: the old copy is hidden from Tachyon’s catalog. The file on its source is never deleted." />
            <div className="ad-actions">
              <button type="submit" className="btn btn-primary focusable" disabled={save.isPending || preferred.length === 0}>Save</button>
            </div>
          </form>
        )}
      </Async>
    </Card>
  );
}

/** The master switch, prominent: off until the owner turns it on, with what it hides right now. */
function HidingSwitch({ c }: { c: HidingConfig }) {
  const save = useSaveHiding();
  const recheck = useRecheckHiding();
  const qc = useQueryClient();
  const [showHidden, setShowHidden] = useState(() => readStore(SHOW_HIDDEN_KEY) === '1');
  const checking = c.counts.pending > 0;
  return (
    <Card title="Hide titles that aren’t in my languages" className="lang-hide-card">
      <Toggle
        checked={c.enabled}
        onChange={(enabled) => save.mutate({ enabled })}
        label={c.enabled ? 'On: titles without audio in a wanted language are hidden' : 'Off: nothing is hidden'}
        description="A movie, show or episode is hidden when none of its copies has audio in one of your wanted languages. That is worked out without reading your files: from probed audio tracks, tags in the file and folder names (GERMAN, iTALiAN, MULTi, kdrama/ ...), TMDB’s original language and country, and the rest of the show. Anything with no signal at all is never hidden. Hidden titles count as missing, so they can be requested in English."
      />
      <p className="ad-muted" aria-live="polite">
        {c.enabled ? (checking ? `Checking your library… ${c.counts.pending.toLocaleString('en-US')} left. ` : '') + hiddenSummary(c.counts) : 'Turn it on to start; nothing changes until you do.'}
        {c.enabled && c.counts.unknown > 0 && ` · ${c.counts.unknown.toLocaleString('en-US')} can’t be told yet (shown, listed below)`}
      </p>
      {c.enabled && c.counts.unknown > 0 && (
        <ul className="ad-muted" aria-label="Why these can’t be told">
          {unknownBreakdown(c.counts).map((l) => <li key={l}>{l}</li>)}
        </ul>
      )}
      {c.enabled && sourceBreakdown(c.counts).length > 0 && <p className="ad-muted">Decided without reading any file: {sourceBreakdown(c.counts).join(', ')}.</p>}
      <div className="ad-actions">
        <button type="button" className="btn focusable" disabled={!c.enabled || recheck.isPending || checking} onClick={() => recheck.mutate()}>{checking ? 'Checking…' : 'Re-check now'}</button>
      </div>
      <Toggle
        checked={showHidden}
        onChange={(on) => {
          writeStore(SHOW_HIDDEN_KEY, on ? '1' : null);
          setShowHidden(on);
          void qc.invalidateQueries();
        }}
        label="Show hidden languages"
        description="Only in this browser, and only for admins: library, search and home include hidden titles so you can review them."
      />
    </Card>
  );
}

function HidingRules({ c }: { c: HidingConfig }) {
  const save = useSaveHiding();
  const [anime, setAnime] = useState<AnimeRule>(c.anime);
  const [animeLanguages, setAnimeLanguages] = useState(c.animeLanguages);
  const [libraries, setLibraries] = useState(c.libraries);
  const [whenReplaced, setWhenReplaced] = useState<WhenReplaced>(c.whenReplaced);
  useEffect(() => {
    setAnime(c.anime);
    setAnimeLanguages(c.animeLanguages);
    setLibraries(c.libraries);
    setWhenReplaced(c.whenReplaced);
  }, [c]);
  const st = hidingDraftState(c, { enabled: c.enabled, anime, animeLanguages, libraries, whenReplaced });
  const names = (codes: string[]) => codes.map((x) => c.languages.find((l) => l.code === x)?.name ?? x).join(', ');
  return (
    <Card title="Hiding rules">
      <form
        className="ad-form"
        onSubmit={(e) => {
          e.preventDefault();
          save.mutate({ anime, animeLanguages, libraries, whenReplaced });
        }}
      >
        <p className="ad-muted">Wanted audio languages: <strong>{names(c.preferred)}</strong> (set under Settings below).</p>
        <Field label="Anime" hint="Anime is a title in an Anime library, or a Japanese-original animation.">
          <select className="ad-input" value={anime} onChange={(e) => setAnime(e.target.value as AnimeRule)}>
            <option value="any">Allow anime in any language</option>
            <option value="only">Only these languages for anime</option>
          </select>
        </Field>
        {anime === 'only' && (
          <div className="ad-checks">
            {c.languages.map((l) => (
              <Check key={l.code} checked={animeLanguages.includes(l.code)} onChange={(on) => setAnimeLanguages((p) => toggleCode(p, l.code, on))}>{l.name}</Check>
            ))}
          </div>
        )}
        {c.libraryList.length > 0 && (
          <Field label="Per library" hint="A library such as “World cinema” can be exempt, or use its own languages.">
            <div className="ad-stack">
              {c.libraryList.map((lib) => {
                const rule = ruleFor(libraries, lib.id);
                return (
                  <div key={lib.id} className="ad-row">
                    <span>{lib.name}</span>
                    <select className="ad-input" aria-label={`${lib.name} rule`} value={rule.mode} onChange={(e) => setLibraries((p) => setLibraryMode(p, lib.id, e.target.value as LibraryMode, c.preferred))}>
                      <option value="default">Follow the global rule</option>
                      <option value="exempt">Never hide (exempt)</option>
                      <option value="custom">Its own languages</option>
                    </select>
                    {rule.mode === 'custom' && (
                      <div className="ad-checks">
                        {c.languages.map((l) => (
                          <Check
                            key={l.code}
                            checked={rule.languages.includes(l.code)}
                            onChange={(on) => setLibraries((p) => ({ ...p, [lib.id]: { mode: 'custom', languages: toggleCode(ruleFor(p, lib.id).languages, l.code, on) } }))}
                          >
                            {l.name}
                          </Check>
                        ))}
                      </div>
                    )}
                  </div>
                );
              })}
            </div>
          </Field>
        )}
        <Field label="When an English copy arrives" hint="The title is shown again either way. The file on its source is never deleted.">
          <select className="ad-input" value={whenReplaced} onChange={(e) => setWhenReplaced(e.target.value as WhenReplaced)}>
            <option value="keep">Keep the foreign copy under “More ways to watch”</option>
            <option value="remove">Hide the foreign copy from the catalog</option>
          </select>
        </Field>
        {st.problem && <p className="req-error" role="alert">{st.problem}</p>}
        <div className="ad-actions">
          <button type="submit" className="btn btn-primary focusable" disabled={!st.dirty || !st.valid || save.isPending}>Save rules</button>
        </div>
      </form>
    </Card>
  );
}

/** Asking for English versions on its own: for English titles whose only copy is a dub. */
function AutoRequest({ c }: { c: HidingConfig }) {
  const save = useSaveHiding();
  const [perHour, setPerHour] = useState(String(c.autoRequestsPerHour));
  useEffect(() => setPerHour(String(c.autoRequestsPerHour)), [c.autoRequestsPerHour]);
  const n = Number(perHour);
  const valid = Number.isInteger(n) && n >= 1 && n <= 1000;
  return (
    <Card title="Request the English version automatically">
      <Toggle
        checked={c.autoRequestEnglish}
        onChange={(autoRequestEnglish) => save.mutate({ autoRequestEnglish })}
        label={c.autoRequestEnglish ? 'On: English titles that only exist as a dub are requested in English' : 'Off: nothing is requested on its own'}
        description="When a title is hidden because its file is in another language but the title itself is English (an English film whose only copy is a German dub), Tachyon files a request for the English version, once per title. It goes through the normal request system as the first admin, so request limits and approvals apply, and the search only accepts releases with English audio."
      />
      {c.autoRequestEnglish && !c.requestsNative && <p className="req-error" role="alert">Requests are not set to native fulfilment, so nothing will be requested. Change that under Requests.</p>}
      <form
        className="ad-form"
        onSubmit={(e) => {
          e.preventDefault();
          if (valid) save.mutate({ autoRequestsPerHour: n });
        }}
      >
        <Field label="Most automatic requests per hour" hint={`${c.autoRequestsLastHour} made in the last hour.`}>
          <input className="ad-input" type="number" min={1} max={1000} value={perHour} onChange={(e) => setPerHour(e.target.value)} />
        </Field>
        <div className="ad-actions">
          <button type="submit" className="btn btn-sm focusable" disabled={!valid || n === c.autoRequestsPerHour || save.isPending}>Save</button>
        </div>
      </form>
    </Card>
  );
}

/** Hidden titles grouped by language, with one button per language. */
function RequestByLanguage() {
  const q = useHidingLanguages();
  const all = useRequestAll();
  return (
    <Card title="Request English versions by language">
      <Async q={q}>
        {(d) =>
          d.languages.length === 0 ? (
            <Empty>Nothing is hidden, so there is nothing to request.</Empty>
          ) : (
            <ul className="dup-list">
              {d.languages.map((g) => (
                <li key={g.code || 'unknown'} className="dup-item">
                  <div className="dup-head">
                    <strong>{g.name}</strong>
                    <Pill tone="warn">{g.titles.toLocaleString('en-US')} {g.titles === 1 ? 'title' : 'titles'}</Pill>
                  </div>
                  <p className="ad-muted">
                    {g.movies > 0 && `${g.movies.toLocaleString('en-US')} ${g.movies === 1 ? 'film' : 'films'}`}
                    {g.movies > 0 && g.titles > g.movies && ', '}
                    {g.titles > g.movies && `${(g.titles - g.movies).toLocaleString('en-US')} shows (${g.episodes.toLocaleString('en-US')} episodes)`}
                    {g.requested > 0 && ` · ${g.requested.toLocaleString('en-US')} already requested`}
                    {g.noTmdb > 0 && ` · ${g.noTmdb.toLocaleString('en-US')} with no TMDB match`}
                  </p>
                  <div className="ad-actions">
                    <button
                      type="button"
                      className="btn btn-primary btn-sm focusable"
                      disabled={all.isPending || g.requestable === 0 || g.code === ''}
                      onClick={() => {
                        if (window.confirm(requestAllConfirm(g))) all.mutate(g.code);
                      }}
                    >
                      {g.requestable === 0 ? 'All requested' : `Request all in ${g.name} (${g.requestable.toLocaleString('en-US')})`}
                    </button>
                  </div>
                </li>
              ))}
            </ul>
          )
        }
      </Async>
    </Card>
  );
}

function HiddenRow({ t, exempt }: { t: HiddenTitle; exempt?: boolean }) {
  const act = useHidingAction();
  const busy = act.isPending;
  const go = (action: 'request' | 'keep' | 'unkeep' | 'exempt' | 'unexempt') => act.mutate({ id: t.id, action });
  return (
    <li className="dup-item">
      <div className="dup-head">
        <Link to={`/title/${t.id}`} className="focusable"><strong>{t.title}{t.year ? ` (${t.year})` : ''}</strong></Link>
        {!exempt && <Pill tone={t.kept ? 'muted' : 'warn'}>{t.kept ? 'Kept hidden' : 'Hidden'}</Pill>}
        {!exempt && t.requested && <Pill tone="accent">English requested</Pill>}
      </div>
      <p className="ad-muted">
        {exempt ? 'Marked as fine: always shown.' : t.kind === 'show' ? `${t.summary} (${t.hiddenEpisodes} episodes)` : t.summary}
        {!exempt && t.source && ` · decided by ${SOURCE_LABEL[t.source].toLowerCase()}`}
      </p>
      <div className="ad-actions">
        {exempt ? (
          <button type="button" className="btn btn-sm focusable" disabled={busy} onClick={() => go('unexempt')}>Apply the rules again</button>
        ) : (
          <>
            <button type="button" className="btn btn-primary btn-sm focusable" disabled={busy || !canRequest(t) || t.requested} title={canRequest(t) ? undefined : 'No TMDB match to request'} onClick={() => go('request')}>{t.requested ? 'Requested' : 'Request English version'}</button>
            {!t.kept && <button type="button" className="btn btn-sm focusable" disabled={busy} onClick={() => go('keep')}>Keep</button>}
            {t.kept && <button type="button" className="btn btn-sm focusable" disabled={busy} onClick={() => go('unkeep')}>Ask again</button>}
            <button type="button" className="btn btn-sm focusable" disabled={busy} onClick={() => go('exempt')}>Mark as fine</button>
          </>
        )}
      </div>
    </li>
  );
}

function NotInYourLanguage() {
  const q = useHidingTitles();
  return (
    <Card title="Not in your language">
      <Async q={q}>
        {(d) => (
          <>
            {d.hidden.length === 0 ? <Empty>No hidden movies or shows.</Empty> : <ul className="dup-list">{d.hidden.map((t) => <HiddenRow key={t.id} t={t} />)}</ul>}
            {d.unknown.length > 0 && (
              <>
                <h3>Can’t be told ({d.counts.unknown.toLocaleString('en-US')})</h3>
                <p className="ad-muted">These are shown. None of the signals (audio tracks, names, folders, TMDB, the rest of the show) says which language they are in. The first {d.unknown.length} are listed.</p>
                <ul className="dup-list">
                  {d.unknown.map((u) => (
                    <li key={u.id} className="dup-item">
                      <Link to={`/title/${u.id}`} className="focusable">{u.title}{u.year ? ` (${u.year})` : ''}</Link>
                      {u.unknownEpisodes ? <span className="ad-muted"> · {u.unknownEpisodes} episodes</span> : null}
                      {u.reason ? <span className="ad-muted"> · {REASON_LABEL[u.reason]}</span> : null}
                    </li>
                  ))}
                </ul>
              </>
            )}
            {d.exempt.length > 0 && (
              <>
                <h3>Marked as fine ({d.exempt.length})</h3>
                <ul className="dup-list">{d.exempt.map((t) => <HiddenRow key={t.id} t={t} exempt />)}</ul>
              </>
            )}
          </>
        )}
      </Async>
    </Card>
  );
}

function Hiding() {
  const cfg = useHidingConfig();
  return (
    <Async q={cfg}>
      {(c) => (
        <>
          <HidingSwitch c={c} />
          <HidingRules c={c} />
          {c.enabled && <AutoRequest c={c} />}
          {c.enabled && <RequestByLanguage />}
          {c.enabled && <NotInYourLanguage />}
        </>
      )}
    </Async>
  );
}

function Row({ i }: { i: LanguageItem }) {
  const act = useLanguageAction();
  const busy = act.isPending;
  const go = (action: 'replace' | 'another' | 'ignore' | 'retry') => act.mutate({ id: i.id, action });
  return (
    <li className="dup-item">
      <div className="dup-head">
        <Link to={`/title/${i.titleId}`} className="focusable"><strong>{i.title}{i.year ? ` (${i.year})` : ''}</strong></Link>
        <Pill tone={TONE[i.status]}>{STATUS_LABEL[i.status]}</Pill>
      </div>
      <p className="ad-muted">{i.summary}</p>
      {i.status === 'review' && i.proposal.length > 0 && (
        <ul className="dup-copies">
          {i.proposal.map((p) => (
            <li key={p.title}>
              <span className="dup-label">{p.label}</span>
              <span className="ad-muted">{proposalText(p)}</span>
            </li>
          ))}
        </ul>
      )}
      {i.detail && i.status !== 'review' && <p className="ad-muted">{i.detail}</p>}
      <div className="ad-actions">
        {i.status === 'review' && (
          <>
            <button type="button" className="btn btn-primary btn-sm focusable" disabled={busy} onClick={() => go('replace')}>Replace</button>
            <button type="button" className="btn btn-sm focusable" disabled={busy} onClick={() => go('another')}>Find another</button>
          </>
        )}
        {i.status === 'open' && <button type="button" className="btn btn-sm focusable" disabled={busy} onClick={() => go('retry')}>Search now</button>}
        {(i.status === 'ignored' || i.status === 'sent') && <button type="button" className="btn btn-sm focusable" disabled={busy} onClick={() => go('retry')}>Search again</button>}
        {i.status !== 'ignored' && i.status !== 'closed' && <button type="button" className="btn btn-sm focusable" disabled={busy} onClick={() => go('ignore')}>Ignore</button>}
      </div>
    </li>
  );
}

export default function Languages() {
  usePageTitle('Languages');
  const q = useLanguageItems();
  const scan = useLanguageScan();
  return (
    <>
      <PageHeader
        title="Languages"
        subtitle="Copies whose audio is only in a language you don’t want, such as a German or French dub of an English title, and their English replacements."
        actions={<button type="button" className="btn focusable" disabled={scan.isPending} onClick={() => scan.mutate()}>{scan.isPending ? 'Scanning…' : 'Scan now'}</button>}
      />
      <Hiding />
      <Settings />
      <Card title="Wrong-language copies">
        <Async q={q}>
          {(d) => (d.items.length === 0 ? <Empty>No wrong-language copies. Every title has audio you want, or in its original language.</Empty> : <ul className="dup-list">{d.items.map((i) => <Row key={i.id} i={i} />)}</ul>)}
        </Async>
      </Card>
    </>
  );
}
