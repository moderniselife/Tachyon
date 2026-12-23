import { Link, useSearchParams } from 'react-router-dom';
import { useCourseCategories, useCourses, type CourseCard, type CourseSort, type CourseStatus } from '../../api/courses';
import type { Library } from '../../api/types';
import { Art } from '../../components/Art';
import { Row } from '../../components/Cards';
import { IconCheck, IconChevronDown } from '../../components/Icons';
import { Menu } from '../../components/Menu';
import { usePageState } from '../../lib/pageState';
import { fmtDuration, plural } from '../../lib/format';
import { usePageTitle } from '../../lib/usePageTitle';
import { SquareSkeleton } from './MediaCards';
import { useInfiniteSentinel } from './useInfiniteSentinel';

const STATUSES: { value: CourseStatus; label: string }[] = [
  { value: '', label: 'All' },
  { value: 'inprogress', label: 'In progress' },
  { value: 'notstarted', label: 'Not started' },
  { value: 'completed', label: 'Completed' },
];
const SORTS: { value: CourseSort; label: string }[] = [
  { value: 'recent', label: 'Recently added' },
  { value: 'name', label: 'Name' },
  { value: 'lastPlayed', label: 'Last watched' },
  { value: 'progress', label: 'Progress' },
];

export function courseSummary(c: CourseCard): string {
  const parts = [plural(c.lessonCount, 'lesson')];
  const d = fmtDuration(c.durationMs);
  if (d) parts.push(d);
  return parts.join(' · ');
}

export function CourseTile({ course }: { course: CourseCard }) {
  const started = course.percent > 0 && !course.completed;
  return (
    <Link
      to={`/course/${course.id}`}
      className="card card-poster card-course has-caption"
      aria-label={`${course.title}${course.instructor ? `, ${course.instructor}` : ''}, ${course.completed ? 'completed' : `${course.percent}% complete`}`}
    >
      <Art art={course.art} variant="poster" title={course.title} className="card-art" titleClassName="card-art-title" width={360}>
        {course.category && <span className="card-badge-static">{course.category}</span>}
        {course.completed && <span className="tick" aria-hidden="true"><IconCheck size={14} /></span>}
        {started && <div className="pbar" aria-hidden="true"><i style={{ width: `${course.percent}%` }} /></div>}
      </Art>
      <span className="card-name">{course.title}</span>
      <span className="card-sub">{course.instructor ?? courseSummary(course)}</span>
    </Link>
  );
}

export default function CoursesLibrary({ lib }: { lib: Library }) {
  usePageTitle(lib.name);
  const [params, setParams] = useSearchParams();
  const status = (STATUSES.find((s) => s.value === params.get('status'))?.value ?? '') as CourseStatus;
  const sort = (SORTS.find((s) => s.value === params.get('sort'))?.value ?? 'recent') as CourseSort;
  const category = params.get('category') ?? '';
  const [q, setQ] = usePageState('q', '');
  const search = q.trim();
  const cats = useCourseCategories(lib.id);
  const list = useCourses(lib.id, { q: search, category, status, sort });
  // "Continue learning": what this profile is part-way through, newest first.
  const cont = useCourses(lib.id, { status: 'inprogress', sort: 'lastPlayed', limit: 12 });
  const sentinel = useInfiniteSentinel(!!list.hasNextPage, list.isFetchingNextPage, () => void list.fetchNextPage(), list.data);
  const items = list.data?.pages.flatMap((p) => p.items) ?? [];
  const setParam = (k: string, v: string, def: string) => {
    const next = new URLSearchParams(params);
    if (v === def) next.delete(k);
    else next.set(k, v);
    setParams(next, { replace: true });
  };
  const current = SORTS.find((s) => s.value === sort) ?? SORTS[0];
  const continuing = cont.data?.pages[0]?.items ?? [];
  const showContinue = !status && !category && !search && continuing.length > 0;

  return (
    <div className="library">
      <header className="lib-head">
        <div className="lib-title">
          <h1>{lib.name}</h1>
          <span>{lib.countLabel} {lib.count === 1 ? 'course' : 'courses'}</span>
        </div>
        <div className="chips" role="group" aria-label="Filter">
          {STATUSES.map((s) => (
            <button key={s.value || 'all'} type="button" className={`chip focusable ${s.value === status ? 'is-on' : ''}`} aria-pressed={s.value === status} onClick={() => setParam('status', s.value, '')}>{s.label}</button>
          ))}
          <Menu
            radio heading="Sort by"
            items={SORTS.map((s) => ({ key: s.value, label: s.label, selected: s.value === sort, onSelect: () => setParam('sort', s.value, 'recent') }))}
            button={({ props }) => <button type="button" className="sort-btn focusable" {...props}><span>Sort: {current.label}</span><IconChevronDown size={16} /></button>}
          />
          <div className="searchbox media-search">
            <label className="sr-only" htmlFor="course-search">Search courses</label>
            <input id="course-search" type="search" placeholder="Search courses" value={q} onChange={(e) => setQ(e.target.value)} autoComplete="off" />
          </div>
        </div>
        {!!cats.data?.categories.length && (
          <div className="chips" role="group" aria-label="Category">
            <button type="button" className={`chip focusable ${category === '' ? 'is-on' : ''}`} aria-pressed={category === ''} onClick={() => setParam('category', '', '')}>Any category</button>
            {cats.data.categories.map((c) => (
              <button key={c.name} type="button" className={`chip focusable ${c.name.toLowerCase() === category.toLowerCase() ? 'is-on' : ''}`} aria-pressed={c.name.toLowerCase() === category.toLowerCase()} onClick={() => setParam('category', c.name, '')}>{c.name} <span className="chip-n">{c.count}</span></button>
            ))}
          </div>
        )}
      </header>

      {showContinue && (
        <Row title="Continue learning" id="continue-courses" className="row-poster">
          {continuing.map((c) => <CourseTile key={c.id} course={c} />)}
        </Row>
      )}

      {list.isError ? (
        <div className="page-error" role="alert">
          <p>Couldn't load this library.</p>
          <button type="button" className="btn focusable" onClick={() => void list.refetch()}>Try again</button>
        </div>
      ) : (
        <div className="grid" aria-busy={list.isLoading}>
          {list.isLoading && Array.from({ length: 12 }, (_, i) => <SquareSkeleton key={i} />)}
          {items.map((c) => <CourseTile key={c.id} course={c} />)}
          {list.isFetchingNextPage && Array.from({ length: 6 }, (_, i) => <SquareSkeleton key={`n${i}`} />)}
        </div>
      )}
      {list.isSuccess && items.length === 0 && <p className="empty">No courses match.</p>}
      <div ref={sentinel} className="sentinel" aria-hidden="true" />
    </div>
  );
}
