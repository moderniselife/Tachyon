namespace Tachyon.Xbox
{
    static class HostScript
    {
        /// <summary>Runs before the page's own scripts on every navigation.</summary>
        public const string OnDocumentCreated = @"
(function () {
  window.__tachyonHost = { platform: 'xbox', version: '1.0' };
  try { localStorage.setItem('tachyon.tv', 'on'); } catch (e) {}
})();";

        /// <summary>The B button: the web UI's spatial navigation treats Escape as Back (modals first, then history).</summary>
        public const string Back = @"
(function () {
  var t = document.activeElement || document.body;
  t.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', code: 'Escape', keyCode: 27, which: 27, bubbles: true, cancelable: true }));
})();";
    }
}
