import { keepPreviousData, useInfiniteQuery, useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import { api } from './client';
import type { Art } from './types';

// Mirrors "Courses" in docs/api.md. A course is a show, a section a season, a lesson an episode,
// so a lesson plays, tracks progress and autoplays through the normal title routes.

export interface CourseResource {
  id: string;
  name: string;
  kind: 'pdf' | 'archive' | 'code' | 'document' | 'image' | 'subtitle' | 'other';
  mime: string;
  size: number;
  /** Download address; needs the token on the query (see `mediaUrl`). */
  url: string;
}

export interface CourseCard {
  id: string;
  libraryId: string | null;
  title: string;
  instructor: string | null;
  category: string | null;
  art: Art;
  sectionCount: number;
  lessonCount: number;
  completedLessons: number;
  percent: number;
  durationMs: number;
  continueLessonId: string | null;
  completed: boolean;
  lastPlayedAt: string | null;
  addedAt: string;
  /** Playback speed chosen for this course; 1 when none. */
  speed: number;
}

export interface CourseLesson {
  id: string;
  number: number;
  index: number;
  title: string;
  durationMs: number | null;
  positionMs: number | null;
  watched: boolean;
  progress: number | null;
  resources: CourseResource[];
}

export interface CourseSection {
  id: string;
  number: number;
  title: string;
  lessonCount: number;
  completedLessons: number;
  percent: number;
  completed: boolean;
  durationMs: number;
  resources: CourseResource[];
  lessons: CourseLesson[];
}

export interface CourseDetail extends CourseCard {
  description: string | null;
  continue: { lessonId: string; sectionId: string; sectionTitle: string; title: string; index: number; positionMs: number | null; resuming: boolean } | null;
  sections: CourseSection[];
  resources: CourseResource[];
}

export type CourseStatus = '' | 'inprogress' | 'notstarted' | 'completed';
export type CourseSort = 'recent' | 'name' | 'lastPlayed' | 'progress';

export const ckeys = {
  list: (lib: string, q: string, category: string, status: string, sort: string) => ['courses', 'list', lib, q, category, status, sort] as const,
  categories: (lib: string) => ['courses', 'categories', lib] as const,
  course: (id: string) => ['courses', 'detail', id] as const,
};

export function useCourses(library: string, opts: { q?: string; category?: string; status?: CourseStatus; sort?: CourseSort; limit?: number; enabled?: boolean } = {}) {
  const { q = '', category = '', status = '', sort = 'recent', limit = 60, enabled = true } = opts;
  return useInfiniteQuery({
    queryKey: [...ckeys.list(library, q, category, status, sort), limit],
    enabled,
    initialPageParam: null as string | null,
    queryFn: ({ pageParam, signal }) => api.page<CourseCard>('/courses', { cursor: pageParam, limit, params: { library, q: q || undefined, category: category || undefined, status: status || undefined, sort }, signal }),
    getNextPageParam: (last: { nextCursor: string | null }) => last.nextCursor,
    placeholderData: keepPreviousData,
  });
}

export const useCourseCategories = (library: string) =>
  useQuery({ queryKey: ckeys.categories(library), queryFn: ({ signal }) => api.get<{ categories: { name: string; count: number }[] }>('/courses/categories', { library }, signal), staleTime: 60_000 });

/** `enabled` false skips the request (the player asks only for episodes, and most are not lessons). */
export const useCourse = (id: string | null | undefined, enabled = true, staleTime = 0) =>
  useQuery({
    queryKey: ckeys.course(id ?? ''),
    queryFn: ({ signal }) => api.get<CourseDetail>(`/courses/${id}`, undefined, signal),
    enabled: enabled && !!id,
    // A 404 means "this show is not a course": do not hammer it.
    retry: false,
    staleTime,
  });

/** Mark a lesson, a section or the whole course done (or forget its progress). */
export type DoneTarget = { section?: string; lesson?: string };
export function courseDonePath(courseId: string, t: DoneTarget = {}): string {
  if (t.lesson) return `/courses/${courseId}/lessons/${t.lesson}/done`;
  if (t.section) return `/courses/${courseId}/sections/${t.section}/done`;
  return `/courses/${courseId}/done`;
}

export function useMarkCourseDone(courseId: string) {
  const qc = useQueryClient();
  return useMutation({
    mutationFn: ({ target, done }: { target?: DoneTarget; done: boolean }) => (done ? api.post(courseDonePath(courseId, target)) : api.del(courseDonePath(courseId, target))),
    onSuccess: () => {
      void qc.invalidateQueries({ queryKey: ['courses'] });
      void qc.invalidateQueries({ queryKey: ['title'] });
      void qc.invalidateQueries({ queryKey: ['children'] });
    },
  });
}

export function useCourseSpeed(courseId: string) {
  const qc = useQueryClient();
  return useMutation({
    mutationFn: async (speed: number) => {
      if (speed === 1) await api.del(`/courses/${courseId}/speed`);
      else await api.put<{ speed: number }>(`/courses/${courseId}/speed`, { speed });
    },
    onSuccess: (_d, speed) => {
      qc.setQueryData<CourseDetail>(ckeys.course(courseId), (c) => (c ? { ...c, speed } : c));
    },
  });
}

/** "Continue" when part-way through a lesson, "Start" at the beginning, "Watch again" when finished. */
export function continueLabel(c: Pick<CourseDetail, 'completed' | 'continue'>): string {
  if (c.completed) return 'Watch again';
  return c.continue?.resuming ? 'Continue course' : 'Start course';
}

export function kindLabel(k: CourseResource['kind']): string {
  return { pdf: 'PDF', archive: 'Archive', code: 'Code', document: 'Document', image: 'Image', subtitle: 'Subtitles', other: 'File' }[k];
}
