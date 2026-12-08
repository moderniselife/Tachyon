import type { MouseEvent, ReactNode } from 'react';
import { Link, useNavigate } from 'react-router-dom';

/** Link to /play/:id that stamps the click time so the player can measure "started in". */
export function PlayLink({ id, className, children, ...rest }: { id: string; className?: string; children: ReactNode; 'aria-label'?: string }) {
  const navigate = useNavigate();
  const onClick = (e: MouseEvent<HTMLAnchorElement>) => {
    if (e.defaultPrevented || e.button !== 0 || e.metaKey || e.ctrlKey || e.shiftKey || e.altKey) return;
    e.preventDefault();
    navigate(`/play/${id}`, { state: { t0: performance.now() } });
  };
  return (
    <Link to={`/play/${id}`} className={className} onClick={onClick} {...rest}>
      {children}
    </Link>
  );
}
