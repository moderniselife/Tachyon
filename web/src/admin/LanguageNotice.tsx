import { Link } from 'react-router-dom';
import { noticeText, useFindEnglish, useTitleLanguage } from './languages';

/** Admin-only note on a title page: its copy is a dub, with a button that raises a review item. */
export default function LanguageNotice({ id, kind }: { id: string; kind: string }) {
  const q = useTitleLanguage(id, true);
  const find = useFindEnglish();
  const d = q.data;
  if (!d?.flagged) return null;
  const { what, action } = noticeText(d, kind);
  const pending = d.items.some((i) => i.status !== 'ignored');
  return (
    <p className="tp-language-note" role="note">
      {what}
      {d.lines.length > 1 && <span> ({d.lines.join('; ')})</span>}
      {' · '}
      {pending ? <Link to="/admin/languages" className="focusable">In Languages</Link> : (
        <button type="button" className="link-btn focusable" disabled={find.isPending} onClick={() => find.mutate(id)}>{action}</button>
      )}
    </p>
  );
}
