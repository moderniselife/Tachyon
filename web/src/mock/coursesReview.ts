import type { CourseSuggestion } from '../admin/CoursesReview';

/** Mock of the course assistant's Review queue (`/admin/courses/review`). */

type Reply = { status: number; body?: unknown };
const ok = (body?: unknown): Reply => ({ status: body === undefined ? 204 : 200, body });

const at = (h: number) => new Date(Date.now() - h * 3_600_000).toISOString();
const base = { auto: false, decidedAt: null, model: 'claude-sonnet-5-5', source: 'drive' } as const;

const rows: CourseSuggestion[] = [
  {
    ...base, id: 1, kind: 'details', status: 'pending', courseId: 'c1', folder: 'misc/edu/Udemy - Complete Python Bootcamp [FreeCourseSite]', confidence: 0.78, createdAt: at(2),
    course: { title: 'Udemy Complete Python Bootcamp FreeCourseSite', instructor: null, category: null, description: null, lessons: 142 },
    proposal: { title: 'Complete Python Bootcamp', instructor: 'Jose Portilla', description: 'Learn Python from the basics to decorators, generators and testing.', category: 'Programming' },
    explanation: 'The folder name carries a site tag and a prefix. The instructor is named in the lesson files.',
  },
  {
    ...base, id: 2, kind: 'sections', status: 'pending', courseId: 'c2', folder: 'misc/edu/100 Days of Code', confidence: 0.7, createdAt: at(3),
    course: { title: '100 Days of Code', instructor: null, category: 'Programming', description: null, lessons: 100 },
    proposal: { sections: [{ title: 'Beginner', start: 'Day 001.mp4' }, { title: 'Intermediate', start: 'Day 041.mp4' }], preview: [{ title: 'Beginner', firstLesson: 'Day 001' }, { title: 'Intermediate', firstLesson: 'Day 041' }] },
    explanation: 'All 100 lessons sit in one folder; the topics change at day 41 and day 81.',
  },
  {
    ...base, id: 3, kind: 'merge', status: 'pending', courseId: null, folder: 'misc/edu/Figma UI', confidence: 0.62, createdAt: at(5),
    course: { title: 'Figma UI Part 1', instructor: null, category: 'Design', description: null, lessons: 30 },
    proposal: { root: 'misc/edu/Figma UI', courses: [{ id: 'c3', title: 'Figma UI Part 1' }, { id: 'c4', title: 'Figma UI Part 2' }] },
    explanation: 'Two sibling folders with the same name and consecutive numbering.',
  },
  {
    ...base, id: 4, kind: 'stray', status: 'pending', courseId: 'c5', folder: 'misc/edu/Random', confidence: 0.55, createdAt: at(6),
    course: { title: 'Random', instructor: null, category: null, description: null, lessons: 4 },
    proposal: { from: { id: 'c5', title: 'Random' }, into: { id: 'c1', title: 'Complete Python Bootcamp' }, lessons: ['Lecture 1.mp4', 'Lecture 2.mp4'], assignments: [] },
    explanation: 'Both lessons talk about Python lists and match the bootcamp.',
  },
  {
    ...base, id: 5, kind: 'details', status: 'accepted', auto: true, courseId: 'c6', folder: 'misc/edu/Logo Design Masterclass', confidence: 0.93, createdAt: at(30), decidedAt: at(30),
    course: { title: 'Logo Design Masterclass', instructor: 'Lindsay Marsh', category: 'Design', description: 'Design logos in Illustrator.', lessons: 54 },
    proposal: { title: 'Logo Design Masterclass', instructor: 'Lindsay Marsh', description: 'Design logos in Illustrator.', category: 'Design' },
    explanation: 'The folder and the lesson names agree.',
  },
];

export function handleCoursesReview(method: string, path: string, q: URLSearchParams): Reply | null {
  if (!path.startsWith('/admin/courses/review')) return null;
  const p = path.slice('/admin/courses/review'.length);
  const counts = () => ({ pending: 0, accepted: 0, rejected: 0, undone: 0, ...Object.fromEntries(['pending', 'accepted', 'rejected', 'undone'].map((s) => [s, rows.filter((r) => r.status === s).length])) });
  if (method === 'GET' && p === '') {
    const want = q.get('status') ?? 'pending';
    return ok({ items: rows.filter((r) => want === 'all' || r.status === want), counts: counts() });
  }
  if (method === 'POST' && p === '/scan') return ok({ queued: 0, autoApplied: 0, failed: 0, stopped: null });
  const m = /^\/(\d+)\/(accept|reject|undo)$/.exec(p);
  if (method === 'POST' && m) {
    const row = rows.find((r) => r.id === Number(m[1]));
    if (!row) return { status: 404, body: { error: { code: 'not_found', message: 'Suggestion not found' } } };
    if (m[2] === 'undo' ? row.status !== 'accepted' : row.status !== 'pending') return { status: 409, body: { error: { code: 'conflict', message: 'Already decided' } } };
    row.status = m[2] === 'accept' ? 'accepted' : m[2] === 'reject' ? 'rejected' : 'undone';
    row.decidedAt = new Date().toISOString();
    return m[2] === 'reject' ? ok() : ok({ id: row.id, status: row.status, note: '' });
  }
  return null;
}
