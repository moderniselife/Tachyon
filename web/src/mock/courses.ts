// Mock courses for `npm run dev:mock`. Mirrors "Courses" in docs/api.md.
import type { CourseCard, CourseDetail, CourseLesson, CourseResource, CourseSection } from '../api/courses';
import type { EpisodeCard, PlaySession } from '../api/types';
import { hash, play, cardOf, allDefs } from './data';

interface Reply { status: number; body?: unknown }
const ok = (body?: unknown): Reply => ({ status: 200, body });
const nf = (what: string): Reply => ({ status: 404, body: { error: { code: 'not_found', message: `${what} not found` } } });

const PAL: [string, string][] = [['#1b2a41', '#e8eef7'], ['#3b1d4a', '#f4e3ff'], ['#16423c', '#bff3e0'], ['#4a2a14', '#ffd9a8']];

interface MLesson { id: string; title: string; durationMs: number; watched: boolean; positionMs: number | null; resources: CourseResource[] }
interface MSection { id: string; title: string; resources: CourseResource[]; lessons: MLesson[] }
interface MCourse { id: string; title: string; instructor: string | null; category: string; description: string | null; addedAt: string; lastPlayedAt: string | null; speed: number; resources: CourseResource[]; sections: MSection[] }

const res = (courseId: string, id: string, name: string, kind: CourseResource['kind'], size: number): CourseResource => ({
  id, name, kind, mime: kind === 'pdf' ? 'application/pdf' : kind === 'archive' ? 'application/zip' : 'text/plain', size, url: `/api/v1/courses/${courseId}/resources/${id}/file`,
});

function build(id: string, title: string, instructor: string | null, category: string, description: string | null, sections: [string, string[]][], watchedUpTo: number, added: number, played: boolean): MCourse {
  let n = 0;
  return {
    id, title, instructor, category, description, speed: 1, addedAt: new Date(Date.now() - added * 86400000).toISOString(), lastPlayedAt: played ? new Date(Date.now() - 3600000 * (hash(id) % 70 + 1)).toISOString() : null,
    resources: id === 'c1' ? [res(id, 'r-syllabus', 'syllabus.pdf', 'pdf', 120_000), res(id, 'r-code', 'source-code.zip', 'archive', 4_200_000)] : [],
    sections: sections.map(([st, lessons], si) => ({
      id: `${id}-s${si + 1}`, title: st, resources: si === 0 && id === 'c1' ? [res(id, 'r-s1', 'section-1-notes.pdf', 'pdf', 64_000)] : [],
      lessons: lessons.map((lt, li) => {
        n++;
        const lid = `${id}-l${n}`;
        return {
          id: lid, title: lt, durationMs: (6 + ((hash(lid) % 14))) * 60000, watched: n <= watchedUpTo, positionMs: n === watchedUpTo + 1 && watchedUpTo > 0 ? 190000 : null,
          resources: li === 0 && id === 'c1' ? [res(id, `r-${lid}`, 'slides.pdf', 'pdf', 482_113), res(id, `r-${lid}-c`, 'exercise.rs', 'code', 2_400)] : [],
        };
      }),
    })),
  };
}

const courses: MCourse[] = [
  build('c1', 'Rust for Beginners', 'Ada Lovelace', 'Programming', 'A first course in Rust: ownership, borrowing, traits and a small command line tool.', [['Getting started', ['Welcome', 'Installing Rust', 'Hello, cargo']], ['Ownership', ['Moves and copies', 'Borrowing', 'Lifetimes']], ['Traits', ['Defining traits', 'Generics']]], 4, 20, true),
  build('c2', '100 Days of Code', 'Dr. Angela Yu', 'Programming', null, [['Day 1 to 10', ['Day 1', 'Day 2', 'Day 3']], ['Day 11 to 20', ['Day 11', 'Day 12']]], 0, 5, false),
  build('c3', 'Logo Design Masterclass', 'Sam Rivera', 'Design', 'Shapes, grids and colour for identities that last.', [['Basics', ['Why logos matter', 'Sketching']], ['Software', ['Vectors', 'Export']]], 4, 60, true),
  build('c4', 'Public Speaking', null, 'Business', null, [['All lessons', ['Lecture 1', 'Lecture 2', 'Lecture 3', 'Lecture 4']]], 2, 90, true),
];

const lessonsOf = (c: MCourse) => c.sections.flatMap((s) => s.lessons);

function stats(ls: MLesson[]) {
  const done = ls.filter((l) => l.watched).length;
  return { done, percent: ls.length ? Math.floor((done * 100) / ls.length) : 0 };
}

function continueOf(c: MCourse) {
  const all = lessonsOf(c);
  const part = all.find((l) => !l.watched && l.positionMs);
  const lesson = part ?? (all.length && all.every((l) => l.watched) ? all[0] : all.find((l) => !l.watched) ?? all[0]);
  if (!lesson) return null;
  const sec = c.sections.find((s) => s.lessons.includes(lesson))!;
  return { lessonId: lesson.id, sectionId: sec.id, sectionTitle: sec.title, title: lesson.title, index: all.indexOf(lesson) + 1, positionMs: lesson.positionMs, resuming: !!lesson.positionMs || (all.some((l) => l.watched) && !all.every((l) => l.watched)) };
}

const artOf = (c: MCourse) => { const [bg, ink] = PAL[hash(c.id) % PAL.length]; return { poster: null, backdrop: null, thumb: null, bg, ink }; };

function cardOfCourse(c: MCourse): CourseCard {
  const all = lessonsOf(c);
  const { done, percent } = stats(all);
  const cont = continueOf(c);
  return {
    id: c.id, libraryId: 'courses', title: c.title, instructor: c.instructor, category: c.category, art: artOf(c), sectionCount: c.sections.length, lessonCount: all.length, completedLessons: done, percent,
    durationMs: all.reduce((s, l) => s + l.durationMs, 0), continueLessonId: cont?.lessonId ?? null, completed: all.length > 0 && done === all.length, lastPlayedAt: c.lastPlayedAt, addedAt: c.addedAt, speed: c.speed,
  };
}

function detailOf(c: MCourse): CourseDetail {
  const all = lessonsOf(c);
  const sections: CourseSection[] = c.sections.map((s, si) => {
    const st = stats(s.lessons);
    return {
      id: s.id, number: si + 1, title: s.title, lessonCount: s.lessons.length, completedLessons: st.done, percent: st.percent, completed: s.lessons.length > 0 && st.done === s.lessons.length,
      durationMs: s.lessons.reduce((a, l) => a + l.durationMs, 0), resources: s.resources,
      lessons: s.lessons.map((l, li): CourseLesson => ({ id: l.id, number: li + 1, index: all.indexOf(l) + 1, title: l.title, durationMs: l.durationMs, positionMs: l.positionMs, watched: l.watched, progress: l.watched ? 1 : l.positionMs ? l.positionMs / l.durationMs : null, resources: l.resources })),
    };
  });
  return { ...cardOfCourse(c), description: c.description, continue: continueOf(c), sections, resources: c.resources };
}

const page = <T,>(items: T[], q: URLSearchParams) => {
  const limit = Math.min(200, Math.max(1, Number(q.get('limit')) || 60));
  const offset = Number(q.get('cursor')) || 0;
  return { items: items.slice(offset, offset + limit), nextCursor: offset + limit < items.length ? String(offset + limit) : null };
};

function setDone(c: MCourse, scope: { section?: string; lesson?: string }, done: boolean): boolean {
  const targets = scope.lesson ? lessonsOf(c).filter((l) => l.id === scope.lesson) : scope.section ? c.sections.find((s) => s.id === scope.section)?.lessons ?? [] : lessonsOf(c);
  if (!targets.length) return false;
  for (const l of targets) { l.watched = done; l.positionMs = null; }
  if (done) c.lastPlayedAt = new Date().toISOString();
  return true;
}

export function handleCourses(method: string, path: string, q: URLSearchParams, body: unknown): Reply | null {
  let m: RegExpExecArray | null;
  if (method === 'GET' && path === '/courses') {
    const s = (q.get('q') ?? '').toLowerCase();
    const cat = (q.get('category') ?? '').toLowerCase();
    const status = q.get('status');
    let list = courses.map(cardOfCourse).filter((c) => (!s || [c.title, c.instructor ?? '', c.category ?? ''].some((x) => x.toLowerCase().includes(s))) && (!cat || c.category?.toLowerCase() === cat));
    if (status === 'inprogress') list = list.filter((c) => c.percent > 0 && !c.completed);
    if (status === 'notstarted') list = list.filter((c) => c.percent === 0);
    if (status === 'completed') list = list.filter((c) => c.completed);
    const sort = q.get('sort') ?? 'recent';
    list.sort((a, b) => (sort === 'name' ? a.title.localeCompare(b.title) : sort === 'progress' ? b.percent - a.percent : sort === 'lastPlayed' ? (b.lastPlayedAt ?? '').localeCompare(a.lastPlayedAt ?? '') : b.addedAt.localeCompare(a.addedAt)));
    return ok(page(list, q));
  }
  if (method === 'GET' && path === '/courses/categories') {
    const counts = new Map<string, number>();
    for (const c of courses) counts.set(c.category, (counts.get(c.category) ?? 0) + 1);
    return ok({ categories: [...counts].map(([name, count]) => ({ name, count })).sort((a, b) => b.count - a.count) });
  }
  if (!(m = /^\/courses\/([^/]+)(?:\/(.*))?$/.exec(path))) {
    // a lesson plays like an episode: borrow a mock episode's stream and dress it up
    if (method === 'POST' && (m = /^\/titles\/(c\d+-l\d+)\/play$/.exec(path))) return playLesson(m[1]);
    if (method === 'POST' && (m = /^\/titles\/(c\d+-l\d+)\/watched$/.exec(path))) return lessonDone(m[1], true);
    if (method === 'DELETE' && (m = /^\/titles\/(c\d+-l\d+)\/watched$/.exec(path))) return lessonDone(m[1], false);
    return null;
  }
  const c = courses.find((x) => x.id === m![1]);
  if (!c) return nf('Course');
  const rest = m[2] ?? '';
  if (method === 'GET' && rest === '') return ok(detailOf(c));
  if (rest === 'speed') {
    if (method === 'PUT') { c.speed = Math.min(4, Math.max(0.25, Number((body as { speed?: number } | undefined)?.speed) || 1)); return ok({ speed: c.speed }); }
    if (method === 'DELETE') { c.speed = 1; return { status: 204 }; }
  }
  let r: RegExpExecArray | null;
  if ((method === 'POST' || method === 'DELETE') && (rest === 'done' || (r = /^(sections|lessons)\/([^/]+)\/done$/.exec(rest)))) {
    const scope = rest === 'done' ? {} : r![1] === 'sections' ? { section: r![2] } : { lesson: r![2] };
    return setDone(c, scope, method === 'POST') ? { status: 204 } : nf('Lesson');
  }
  if (method === 'GET' && /^resources\/([^/]+)\/file$/.test(rest)) return { status: 200, body: 'mock file' };
  return null;
}

function lessonDone(lessonId: string, done: boolean): Reply {
  const c = courses.find((x) => lessonId.startsWith(`${x.id}-`));
  return c && setDone(c, { lesson: lessonId }, done) ? { status: 204 } : nf('Title');
}

function playLesson(lessonId: string): Reply {
  const c = courses.find((x) => lessonId.startsWith(`${x.id}-`));
  if (!c) return nf('Title');
  const all = lessonsOf(c);
  const i = all.findIndex((l) => l.id === lessonId);
  const donor = allDefs().find((d) => d.kind === 'show' && d.ready) ?? allDefs()[0];
  const s = play(cardOf(donor).id);
  if (!s || i < 0) return nf('Title');
  const sec = c.sections.find((x) => x.lessons.includes(all[i]))!;
  const asCard = (l: MLesson, idx: number): EpisodeCard => ({
    ...(s.title as EpisodeCard), id: l.id, kind: 'episode', title: l.title, art: artOf(c), showId: c.id, showTitle: c.title, seasonNumber: c.sections.indexOf(sec) + 1, episodeNumber: idx + 1, absoluteNumber: null,
    code: `Lesson ${idx + 1}`, durationMs: l.durationMs, positionMs: l.positionMs, watched: l.watched, ready: true, meta: `Lesson ${idx + 1}`, progress: l.positionMs ? l.positionMs / l.durationMs : null,
  });
  const next = all[i + 1];
  const out: PlaySession = { ...s, title: asCard(all[i], i), durationMs: all[i].durationMs, startMs: all[i].positionMs ?? 0, next: next ? asCard(next, i + 1) : null };
  return ok(out);
}
