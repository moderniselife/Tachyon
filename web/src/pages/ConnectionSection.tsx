import { ConnectionTest } from '../components/ConnectionTest';

/** Settings > Connection test: how good the connection to Tachyon is, and to where your last
 *  played title is stored. */
export default function ConnectionSection() {
  return (
    <section className="set-section" aria-labelledby="set-connection" id="connection">
      <h2 id="set-connection">Connection test</h2>
      <p className="set-note">
        See how good your connection to Tachyon is. If you have watched something, it also tests the link from Tachyon to
        where that title is stored (a disk, a cloud drive or a debrid service) and tells you which one is the slow part.
      </p>
      <ConnectionTest useLastPlayed />
    </section>
  );
}
