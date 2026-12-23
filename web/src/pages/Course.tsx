import { useState } from 'react';
import { Link, useParams } from 'react-router-dom';
import { mediaUrl } from '../api/client';
import { continueLabel, kindLabel, useCourse, useMarkCourseDone, type CourseDetail, type CourseLesson, type CourseResource, type CourseSection, type DoneTarget } from '../api/courses';
import { Art } from '../components/Art';
import { IconCheck, IconChevronDown, IconDownload, IconPlay } from '../components/Icons';
import { PlayLink } from '../components/PlayLink';
import { fmtBytes, fmtDuration, plural } from '../lib/format';
import { usePageTitle } from '../lib/usePageTitle';
import { useSettings } from '../lib/settings';

/** Files that belong to a lesson, a section or the course. A TV has no way to open a file, so it lists names only. */
export function Resources({ items, label }: { items: CourseResource[]; label: string }) {
  const { mode } = useSettings();
  if (!items.length) return null;
  const tv = mode === 'tv';
  return (
    <ul className="crs-res" aria-label={label}>
      {items.map((r) => (
        <li key={r.id}>
          {tv ? (
            <span className="crs-res-name">{r.name}<span className="crs-res-meta">{kindLabel(r.kind)} · {fmtBytes(r.size, 1)}</span></span>
          ) : (
            <a className="crs-res-link focusable" href={mediaUrl(r.url) ?? r.url} download={r.name} aria-label={`Download ${r.name}, ${kindLabel(r.kind)}, ${fmtBytes(r.size, 1)}`}>
              <IconDownload size={16} />
              <span className="crs-res-name">{r.name}</span>
              <span className="crs-res-meta">{kindLabel(r.kind)} · {fmtBytes(r.size, 1)}</span>
            </a>
          )}
        </li>
      ))}
    </ul>
  );
}

function Progress({ percent, label }: { percent: number; label: string }) {
  return (
    <div className="crs-bar" role="progressbar" aria-valuemin={0} aria-valuemax={100} aria-valuenow={percent} aria-label={label}>
      <i style={{ width: `${percent}%` }} />
    </div>
  );
}

function DoneButton({ done, onToggle, name, busy }: { done: boolean; onToggle: () => void; name: string; busy?: boolean }) {
  return (
    <button type="button" className={`ep-mark focusable ${done ? 'is-on' : ''}`} aria-pressed={done} disabled={busy} aria-label={done ? `${name} is done. Mark not done` : `Mark ${name} done`} title={done ? 'Done (tap to undo)' : 'Mark done'} onClick={onToggle}>
      <IconCheck size={18} />
    </button>
  );
}

function Lesson({ course, lesson, toggle }: { course: CourseDetail; lesson: CourseLesson; toggle: (t: DoneTarget, done: boolean) => void }) {
  const isNext = course.continue?.lessonId === lesson.id;
  const state = lesson.watched ? 'Done' : lesson.progress && lesson.progress > 0 ? `${Math.round(lesson.progress * 100)}% watched` : fmtDuration(lesson.durationMs);
  return (
    <li className={`crs-lesson ${lesson.watched ? 'is-done' : ''} ${isNext ? 'is-next' : ''}`}>
      <div className="crs-lesson-row">
        <PlayLink id={lesson.id} className="crs-lesson-main focusable" aria-label={`Play lesson ${lesson.index}, ${lesson.title}`}>
          <span className="crs-lesson-n">{lesson.watched ? <IconCheck size={16} /> : lesson.index}</span>
          <span className="crs-lesson-title">{lesson.title}</span>
          <span className="crs-lesson-state">{state}</span>
          {!lesson.watched && !!lesson.progress && <span className="crs-lesson-bar" aria-hidden="true"><i style={{ width: `${Math.round(lesson.progress * 100)}%` }} /></span>}
        </PlayLink>
        <DoneButton done={lesson.watched} name={lesson.title} onToggle={() => toggle({ lesson: lesson.id }, !lesson.watched)} />
      </div>
      <Resources items={lesson.resources} label={`Files for ${lesson.title}`} />
    </li>
  );
}

function Section({ course, section, open, onOpen, toggle }: { course: CourseDetail; section: CourseSection; open: boolean; onOpen: () => void; toggle: (t: DoneTarget, done: boolean) => void }) {
  const panel = `crs-sec-${section.id}`;
  return (
    <section className="crs-section" aria-labelledby={`${panel}-h`}>
      <div className="crs-section-head">
        <button type="button" className="crs-section-toggle focusable" aria-expanded={open} aria-controls={panel} onClick={onOpen}>
          <IconChevronDown size={18} style={{ transform: open ? undefined : 'rotate(-90deg)' }} />
          <span id={`${panel}-h`} className="crs-section-title">{section.number}. {section.title}</span>
          <span className="crs-section-meta">{section.completedLessons} of {plural(section.lessonCount, 'lesson')} · {section.percent}%{section.durationMs ? ` · ${fmtDuration(section.durationMs)}` : ''}</span>
        </button>
        <DoneButton done={section.completed} name={`section ${section.title}`} onToggle={() => toggle({ section: section.id }, !section.completed)} />
      </div>
      <Progress percent={section.percent} label={`${section.title} progress`} />
      {open && (
        <div id={panel}>
          <Resources items={section.resources} label={`Files for ${section.title}`} />
          <ul className="crs-lessons">{section.lessons.map((l) => <Lesson key={l.id} course={course} lesson={l} toggle={toggle} />)}</ul>
        </div>
      )}
    </section>
  );
}

export function CourseView({ course }: { course: CourseDetail }) {
  usePageTitle(course.title);
  const mark = useMarkCourseDone(course.id);
  // The section with the next lesson starts open; the rest are folded (a 40-section course is a long page).
  const nextSection = course.continue?.sectionId ?? course.sections[0]?.id;
  const [opened, setOpened] = useState<Record<string, boolean>>({});
  const isOpen = (s: CourseSection) => opened[s.id] ?? s.id === nextSection;
  const toggle = (target: DoneTarget, done: boolean) => mark.mutate({ target, done });
  const lessonId = course.continue?.lessonId ?? course.continueLessonId;
  const sectionLabel = course.continue ? `Lesson ${course.continue.index}: ${course.continue.title}` : null;

  return (
    <div className="course">
      <header className="crs-head">
        <Art art={course.art} variant="poster" title={course.title} className="crs-cover" titleClassName="card-art-title" width={480} />
        <div className="crs-info">
          <p className="crs-kicker">{[course.category, course.instructor].filter(Boolean).join(' · ') || 'Course'}</p>
          <h1>{course.title}</h1>
          <p className="crs-facts">{plural(course.sectionCount, 'section')} · {plural(course.lessonCount, 'lesson')}{course.durationMs ? ` · ${fmtDuration(course.durationMs)}` : ''}</p>
          {course.description && <p className="crs-desc">{course.description}</p>}
          <div className="crs-total">
            <Progress percent={course.percent} label="Course progress" />
            <span>{course.completed ? 'Completed' : `${course.percent}% complete · ${course.completedLessons} of ${course.lessonCount} lessons`}</span>
          </div>
          <div className="crs-actions">
            {lessonId && (
              <PlayLink id={lessonId} className="btn btn-primary focusable" aria-label={`${continueLabel(course)}${sectionLabel ? `: ${sectionLabel}` : ''}`}>
                <IconPlay size={18} /> {continueLabel(course)}
              </PlayLink>
            )}
            <button type="button" className="btn focusable" disabled={mark.isPending} onClick={() => toggle({}, !course.completed)}>{course.completed ? 'Mark as not started' : 'Mark course done'}</button>
          </div>
          {sectionLabel && !course.completed && <p className="crs-next">{course.continue?.resuming ? 'Up next' : 'Starts with'}: {sectionLabel}</p>}
          {mark.isError && <p className="ad-err" role="alert">Couldn't save that. Try again.</p>}
        </div>
      </header>
      {course.resources.length > 0 && (
        <section className="crs-course-files">
          <h2>Course files</h2>
          <Resources items={course.resources} label="Files for the course" />
        </section>
      )}
      <div className="crs-sections">
        {course.sections.map((s) => <Section key={s.id} course={course} section={s} open={isOpen(s)} onOpen={() => setOpened((o) => ({ ...o, [s.id]: !isOpen(s) }))} toggle={toggle} />)}
      </div>
    </div>
  );
}

export default function CoursePage() {
  const { id = '' } = useParams();
  const q = useCourse(id);
  if (q.isError) {
    return (
      <div className="page-error" role="alert">
        <p>Couldn't load this course.</p>
        <Link to="/" className="btn focusable">Back home</Link>
        <button type="button" className="btn focusable" onClick={() => void q.refetch()}>Try again</button>
      </div>
    );
  }
  if (!q.data) return <div className="course"><div className="skel crs-skel" aria-busy="true" /></div>;
  return <CourseView course={q.data} />;
}

