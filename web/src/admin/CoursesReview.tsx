import { useQuery } from '@tanstack/react-query';
import { api } from '../api/client';
import { confidenceLabel, confidenceTone } from '../lib/ai';
import { useAct } from './api';
import { fmtDateTime } from './format';
import { Async, Empty, Pill } from './ui';

/** The "Courses" tab of Review: what the course assistant suggests, and what it already applied. */

export type CourseSuggestionKind = 'details' | 'sections' | 'merge' | 'stray';
export type CourseSuggestionStatus = 'pending' | 'accepted' | 'rejected' | 'undone';

export interface CourseSuggestion {
  id: number;
  kind: CourseSuggestionKind;
  status: CourseSuggestionStatus;
  auto: boolean;
  courseId: string | null;
  course: { title: string | null; instructor: string | null; category: string | null; description: string | null; lessons: number | null };
  source: string;
  folder: string;
  confidence: number;
  explanation: string;
  model: string | null;
  proposal: unknown;
  createdAt: string;
  decidedAt: string | null;
}

export interface CourseSuggestions {
  items: CourseSuggestion[];
  counts: Record<CourseSuggestionStatus, number>;
}

const KEY = ['admin', 'courses', 'review'];

export const useCourseSuggestions = (status: CourseSuggestionStatus) =>
  useQuery({ queryKey: [...KEY, status], queryFn: ({ signal }) => api.get<CourseSuggestions>('/admin/courses/review', { status, limit: 100 }, signal), staleTime: 2_000 });

export const useCourseDecide = () =>
  useAct(
    ({ id, action }: { id: number; action: 'accept' | 'reject' | 'undo' }) => api.post(`/admin/courses/review/${id}/${action}`),
    [KEY, ['courses'], ['libraries']],
    (_, v) => (v.action === 'accept' ? 'Applied.' : v.action === 'undo' ? 'Undone: the course is back as it was.' : 'Dismissed.'),
  );

export interface CourseScanResult { queued: number; autoApplied: number; failed: number; stopped: string | null }

export const useCourseScan = () =>
  useAct(
    () => api.post<CourseScanResult>('/admin/courses/review/scan'),
    [KEY, ['courses']],
    (r) => `Looked at the courses: ${r.queued} to review${r.autoApplied ? `, ${r.autoApplied} applied automatically` : ''}${r.failed ? `, ${r.failed} failed` : ''}.${r.stopped ? ` Stopped early: ${r.stopped}.` : ''}`,
  );

const KINDS: Record<CourseSuggestionKind, string> = {
  details: 'Course details',
  sections: 'Sections',
  merge: 'Join folders into one course',
  stray: 'Move loose lessons',
};

type Json = Record<string, unknown>;
const obj = (v: unknown): Json => (v && typeof v === 'object' ? (v as Json) : {});
const str = (v: unknown): string => (typeof v === 'string' ? v : '');
const list = (v: unknown): Json[] => (Array.isArray(v) ? v.map(obj) : []);

/** What the assistant wants to change, in a few plain lines. */
export function suggestionLines(s: CourseSuggestion): string[] {
  const p = obj(s.proposal);
  const c = s.course;
  switch (s.kind) {
    case 'details': {
      const out: string[] = [];
      if (str(p.title) && str(p.title) !== c.title) out.push(`Title: ${str(p.title)}`);
      if (str(p.instructor)) out.push(`Instructor: ${str(p.instructor)}`);
      if (str(p.category)) out.push(`Category: ${str(p.category)}`);
      if (str(p.description)) out.push(`Description: ${str(p.description)}`);
      return out.length ? out : ['No change to the details.'];
    }
    case 'sections': {
      const preview = list(p.preview);
      const n = preview.length || list(p.sections).length;
      return [`Split into ${n} section${n === 1 ? '' : 's'}`, ...preview.map((x) => `${str(x.title)} (from ${str(x.firstLesson)})`)];
    }
    case 'merge': {
      const parts = list(p.courses).map((x) => str(x.title)).filter(Boolean);
      return [`Make ${parts.length || 'these'} folders one course${str(p.root) ? ` in ${str(p.root)}` : ''}`, ...parts];
    }
    case 'stray': {
      const n = Array.isArray(p.lessons) ? p.lessons.length : list(p.assignments).length;
      return [`Move ${n} lesson${n === 1 ? '' : 's'} from ${str(obj(p.from).title) || 'this course'} into ${str(obj(p.into).title) || 'another course'}`];
    }
  }
}

function Row({ s }: { s: CourseSuggestion }) {
  const decide = useCourseDecide();
  const busy = decide.isPending;
  const act = (action: 'accept' | 'reject' | 'undo') => decide.mutate({ id: s.id, action });
  const name = s.course.title ?? s.folder;
  const [head, ...rest] = suggestionLines(s);
  return (
    <li className="rv-item">
      <div className="rv-main">
        <div className="rv-top">
          <Pill tone={confidenceTone(s.confidence)}>{confidenceLabel(s.confidence)}</Pill>
          <Pill>{KINDS[s.kind]}</Pill>
          {s.auto && <Pill tone="accent" title="Applied automatically">Automatic</Pill>}
        </div>
        <code className="rv-path" title={s.folder}>{s.folder}</code>
        <p className="rv-current">
          Now: {name}{s.course.lessons ? ` (${s.course.lessons} lessons)` : ''}
        </p>
        <p className="rv-suggest"><strong>{head}</strong></p>
        {rest.map((l, i) => <p key={i} className="rv-current">{l}</p>)}
        {s.explanation && <p className="rv-why">{s.explanation}</p>}
        {s.decidedAt && <p className="ad-muted rv-when">Decided {fmtDateTime(s.decidedAt)}</p>}
      </div>
      <div className="rv-actions">
        {s.status === 'pending' && (
          <>
            <button type="button" className="btn btn-primary btn-sm focusable" disabled={busy} onClick={() => act('accept')} aria-label={`Accept: ${head} for ${name}`}>Accept</button>
            <button type="button" className="btn btn-sm focusable" disabled={busy} onClick={() => act('reject')} aria-label={`Reject the suggestion for ${name}`}>Reject</button>
          </>
        )}
        {s.status === 'accepted' && <button type="button" className="btn btn-sm focusable" disabled={busy} onClick={() => act('undo')} aria-label={`Undo the change to ${name}`}>Undo</button>}
      </div>
    </li>
  );
}

function List({ status, empty, limit }: { status: CourseSuggestionStatus; empty: string; limit?: number }) {
  const q = useCourseSuggestions(status);
  return (
    <Async q={q}>
      {(d) => (d.items.length === 0 ? <Empty>{empty}</Empty> : <ul className="rv-list">{d.items.slice(0, limit).map((s) => <Row key={s.id} s={s} />)}</ul>)}
    </Async>
  );
}

export function CoursesReview() {
  const scan = useCourseScan();
  return (
    <>
      <div className="rv-item">
        <div className="rv-main">
          <p className="rv-current">The assistant tidies course titles, adds instructors, descriptions and categories, offers sections for flat courses, and joins or untangles folders. Confident changes are applied by themselves and can be undone below.</p>
        </div>
        <div className="rv-actions">
          <button type="button" className="btn btn-primary btn-sm focusable" disabled={scan.isPending} onClick={() => scan.mutate(undefined)}>{scan.isPending ? 'Scanning...' : 'Scan now'}</button>
        </div>
      </div>
      <h3 className="rv-head">Waiting for you</h3>
      <List status="pending" empty="Nothing to review. Scan now, or wait for the next automatic scan." />
      <h3 className="rv-head">Applied recently</h3>
      <List status="accepted" empty="Nothing has been applied yet." limit={20} />
    </>
  );
}
