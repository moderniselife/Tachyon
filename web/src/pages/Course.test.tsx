import { afterEach, describe, expect, it, vi } from 'vitest';
import { act } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { MemoryRouter } from 'react-router-dom';
import { api } from '../api/client';
import { continueLabel, courseDonePath, type CourseDetail } from '../api/courses';
import { SettingsProvider } from '../lib/settings';
import { CourseView } from './Course';

let root: Root | null = null;
let host: HTMLDivElement | null = null;
afterEach(() => {
  if (root) act(() => root!.unmount());
  host?.remove();
  root = null;
  host = null;
  vi.restoreAllMocks();
});

const art = { poster: null, backdrop: null, thumb: null, bg: '#111', ink: '#eee' };
const res = (id: string, name: string) => ({ id, name, kind: 'pdf' as const, mime: 'application/pdf', size: 2048, url: `/api/v1/courses/9/resources/${id}/file` });
function course(over: Partial<CourseDetail> = {}): CourseDetail {
  return {
    id: '9', libraryId: '1', title: 'Rust for Beginners', instructor: 'Ada', category: 'Programming', art, sectionCount: 2, lessonCount: 3, completedLessons: 1, percent: 33, durationMs: 1_800_000,
    continueLessonId: '12', completed: false, lastPlayedAt: null, addedAt: '2026-01-01T00:00:00Z', speed: 1, description: 'A first course.',
    continue: { lessonId: '12', sectionId: '20', sectionTitle: 'Ownership', title: 'Borrowing', index: 2, positionMs: null, resuming: true },
    resources: [res('c', 'syllabus.pdf')],
    sections: [
      { id: '10', number: 1, title: 'Start', lessonCount: 1, completedLessons: 1, percent: 100, completed: true, durationMs: 600_000, resources: [],
        lessons: [{ id: '11', number: 1, index: 1, title: 'Welcome', durationMs: 600_000, positionMs: null, watched: true, progress: null, resources: [] }] },
      { id: '20', number: 2, title: 'Ownership', lessonCount: 2, completedLessons: 0, percent: 0, completed: false, durationMs: 1_200_000, resources: [],
        lessons: [
          { id: '12', number: 1, index: 2, title: 'Borrowing', durationMs: 600_000, positionMs: null, watched: false, progress: null, resources: [res('a', 'slides.pdf')] },
          { id: '13', number: 2, index: 3, title: 'Lifetimes', durationMs: 600_000, positionMs: null, watched: false, progress: null, resources: [] },
        ] },
    ],
    ...over,
  };
}

async function mount(c: CourseDetail) {
  (globalThis as unknown as { IS_REACT_ACT_ENVIRONMENT: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
  host = document.createElement('div');
  document.body.appendChild(host);
  root = createRoot(host);
  const qc = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  await act(async () => {
    root!.render(<QueryClientProvider client={qc}><SettingsProvider><MemoryRouter><CourseView course={c} /></MemoryRouter></SettingsProvider></QueryClientProvider>);
  });
  return host;
}

describe('the course page', () => {
  it('shows percent per course and section, continues at the next lesson and opens only that section', async () => {
    const el = await mount(course());
    expect(el.textContent).toContain('33% complete');
    const bars = [...el.querySelectorAll('[role=progressbar]')].map((b) => b.getAttribute('aria-valuenow'));
    expect(bars).toEqual(['33', '100', '0']);
    const go = el.querySelector('a.btn-primary') as HTMLAnchorElement;
    expect(go.getAttribute('href')).toBe('/play/12');
    expect(go.textContent).toContain('Continue course');
    // section 1 is folded, section 2 (with the next lesson) is open
    expect(el.textContent).not.toContain('Welcome');
    expect(el.textContent).toContain('Borrowing');
  });

  it('lists a lesson’s files as downloads', async () => {
    const el = await mount(course());
    const a = el.querySelector('a[download="slides.pdf"]') as HTMLAnchorElement;
    expect(a).not.toBeNull();
    expect(a.getAttribute('href')).toContain('/api/v1/courses/9/resources/a/file');
    expect(a.getAttribute('aria-label')).toContain('Download slides.pdf');
  });

  it('marks a lesson, a section and the course done on their own routes', async () => {
    const post = vi.spyOn(api, 'post').mockResolvedValue(undefined as never);
    const del = vi.spyOn(api, 'del').mockResolvedValue(undefined as never);
    const el = await mount(course());
    const click = async (label: string) => { await act(async () => (el.querySelector(`button[aria-label="${label}"]`) as HTMLButtonElement).click()); };
    await click('Mark Borrowing done');
    expect(post).toHaveBeenCalledWith('/courses/9/lessons/12/done');
    await click('Mark section Ownership done');
    expect(post).toHaveBeenCalledWith('/courses/9/sections/20/done');
    await act(async () => ([...el.querySelectorAll('button')].find((b) => b.textContent === 'Mark course done') as HTMLButtonElement).click());
    expect(post).toHaveBeenCalledWith('/courses/9/done');
    await click('section Start is done. Mark not done');
    expect(del).toHaveBeenCalledWith('/courses/9/sections/10/done');
  });

  it('says Watch again for a finished course', async () => {
    const el = await mount(course({ completed: true, percent: 100, completedLessons: 3 }));
    expect(el.querySelector('a.btn-primary')?.textContent).toContain('Watch again');
  });
});

describe('course helpers', () => {
  it('picks the right route and label', () => {
    expect(courseDonePath('9')).toBe('/courses/9/done');
    expect(courseDonePath('9', { section: '2' })).toBe('/courses/9/sections/2/done');
    expect(courseDonePath('9', { lesson: '3' })).toBe('/courses/9/lessons/3/done');
    expect(continueLabel({ completed: false, continue: { resuming: false } as never })).toBe('Start course');
    expect(continueLabel({ completed: false, continue: { resuming: true } as never })).toBe('Continue course');
  });
});
