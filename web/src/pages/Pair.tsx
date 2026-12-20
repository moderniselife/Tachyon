import { useSearchParams } from 'react-router-dom';
import { usePageTitle } from '../lib/usePageTitle';
import PairSection from './PairSection';

/** /pair?c=CODE: where a phone's camera lands from a TV's code. The settings section, on its own page. */
export default function Pair() {
  const [params] = useSearchParams();
  usePageTitle('Sign in a TV');
  return (
    <div className="settings">
      <PairSection first={params.get('c') ?? undefined} />
    </div>
  );
}
