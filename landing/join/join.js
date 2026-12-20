// The invite landing page: reads  #s=<server URL>&c=<code>&n=<server name>  (the part after # never leaves
// the browser), opens the app with tachyon://join?... when it is installed, and otherwise offers the stores,
// "Copy invite" and "Continue in the browser" (the server's own /invite/<code> page).
(function (root) {
  // ONE place to change when the landing domain is settled (also: the server's INVITE_LANDING_URL in
  // crates/api/src/admin.rs, the apps' InviteLink constant, and the two .well-known files).
  var APP_STORE = 'https://apps.apple.com/app/id6845324162';
  var PLAY_STORE = 'https://play.google.com/store/apps/details?id=dev.tachyon.android';

  /** {server, code, name} from a location hash, or null when it is not a usable invite. */
  function parseJoin(hash) {
    var h = String(hash || '').replace(/^#/, '');
    var p = {};
    h.split('&').forEach(function (kv) {
      var i = kv.indexOf('=');
      if (i > 0) { try { p[kv.slice(0, i)] = decodeURIComponent(kv.slice(i + 1).replace(/\+/g, ' ')); } catch (e) { } }
    });
    var server = (p.s || '').trim().replace(/\/+$/, '');
    var code = (p.c || '').trim().toUpperCase();
    if (!/^https?:\/\/[^\s/]+/i.test(server) || !/^[A-Z0-9]{4,32}$/.test(code)) return null;
    return { server: server, code: code, name: (p.n || '').trim() || 'a Tachyon server' };
  }

  function appLink(j) {
    return 'tachyon://join?s=' + encodeURIComponent(j.server) + '&c=' + encodeURIComponent(j.code) + '&n=' + encodeURIComponent(j.name);
  }

  function browserLink(j) { return j.server + '/invite/' + encodeURIComponent(j.code); }

  /** The server's address for display: host and port only, never a scheme, credentials, path or code. */
  function address(server) {
    return String(server || '').replace(/^[a-z]+:\/\//i, '').split(/[\/?#]/)[0].split('@').pop();
  }

  root.TachyonJoin = { address: address, parseJoin: parseJoin, appLink: appLink, browserLink: browserLink, APP_STORE: APP_STORE, PLAY_STORE: PLAY_STORE };
  if (typeof module !== 'undefined') module.exports = root.TachyonJoin;

  if (typeof document === 'undefined') return;
  document.addEventListener('DOMContentLoaded', function () {
    var j = parseJoin(location.hash);
    var $ = function (id) { return document.getElementById(id); };
    if (!j) { $('bad').hidden = false; return; }
    $('good').hidden = false;
    $('name').textContent = j.name;
    $('address').textContent = address(j.server);
    $('open').href = appLink(j);
    $('browser').href = browserLink(j);
    $('appstore').href = APP_STORE;
    $('play').href = PLAY_STORE;
    $('copy').addEventListener('click', function () {
      var text = location.href;
      var done = function () { $('copied').hidden = false; };
      if (navigator.clipboard && navigator.clipboard.writeText) navigator.clipboard.writeText(text).then(done, done);
      else { var t = document.createElement('textarea'); t.value = text; document.body.appendChild(t); t.select(); try { document.execCommand('copy'); } catch (e) { } t.remove(); done(); }
    });
    // no automatic redirect into the app: Universal Links and App Links open it already when it is installed, and
    // on an iPhone without the app a redirect to tachyon:// shows Safari's "cannot open page" error.
  });
})(typeof window !== 'undefined' ? window : globalThis);
