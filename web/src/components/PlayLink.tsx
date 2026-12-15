import type { MouseEvent, ReactNode } from 'react';
import { Link, useNavigate } from 'react-router-dom';

/** Link to /play/:id that stamps the click time so the player can measure "started in".
 *  `fileId` plays one specific version of the title. */
export function PlayLink({ id, fileId, className, children, ...rest }: { id: string; fileId?: string | null; className?: string; children: ReactNode; 'aria-label'?: string; 'data-title'?: string }) {
  const navigate = useNavigate();
  const to = fileId ? `/play/${id}?file=${encodeURIComponent(fileId)}` : `/play/${id}`;
  const onClick = (e: MouseEvent<HTMLAnchorElement>) => {
    if (e.defaultPrevented || e.button !== 0 || e.metaKey || e.ctrlKey || e.shiftKey || e.altKey) return;
    e.preventDefault();
    navigate(to, { state: { t0: performance.now() } });
  };
  return (
    <Link to={to} className={className} onClick={onClick} {...rest}>
      {children}
    </Link>
  );
}
