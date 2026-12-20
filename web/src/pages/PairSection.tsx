import { PairPhone } from '../components/PairPhone';

/** Settings > Sign in a TV: a phone that is signed in approves a TV's sign-in screen. */
export default function PairSection({ first }: { first?: string }) {
  return (
    <section className="set-section" aria-labelledby="set-pair" id="pair">
      <h2 id="set-pair">Sign in a TV</h2>
      <PairPhone first={first} />
    </section>
  );
}
