namespace Tachyon.Xbox
{
    static class HostScript
    {
        /// <summary>Runs before the page's own scripts on every navigation: says which host this is
        /// (the page hands playback to it), and on Xbox turns the TV layout on.</summary>
        public static string OnDocumentCreated(bool xbox) => @"
(function () {
  window.__tachyonHost = { platform: '" + (xbox ? "xbox" : "windows") + @"', version: '1.0' };
  " + (xbox ? "try { localStorage.setItem('tachyon.tv', 'on'); } catch (e) {}" : "") + @"
  // the page's own errors go to the app's log (tachyon.log), where they can be read later
  function send(text) {
    try { window.chrome.webview.postMessage({ tachyon: 'v1', type: 'log', text: String(text).slice(0, 4000) }); } catch (e) {}
  }
  window.addEventListener('error', function (e) {
    send('page error: ' + (e.message || e) + (e.filename ? ' at ' + e.filename + ':' + e.lineno + ':' + e.colno : '') + (e.error && e.error.stack ? '\n' + e.error.stack : ''));
  });
  window.addEventListener('unhandledrejection', function (e) {
    var r = e.reason;
    send('page promise rejected: ' + (r && (r.stack || r.message) || r));
  });
})();";

        /// <summary>The B button: the web UI's spatial navigation treats Escape as Back (modals first, then history).</summary>
        public const string Back = @"
(function () {
  var t = document.activeElement || document.body;
  t.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', code: 'Escape', keyCode: 27, which: 27, bubbles: true, cancelable: true }));
})();";
    }
}
