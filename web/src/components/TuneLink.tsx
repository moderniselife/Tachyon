import { Link } from 'react-router-dom';
import { IconHeart } from './Icons';

/** The heart next to the profile picture. */
export function TuneLink() {
  return (
    <Link to="/tune" className="icon-btn focusable" aria-label="Tune your recommendations" title="Tune your recommendations">
      <IconHeart size={20} />
    </Link>
  );
}
