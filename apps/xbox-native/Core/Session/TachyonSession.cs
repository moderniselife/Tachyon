using System;

namespace Tachyon.Core
{
    /// <summary>
    /// The one place the app keeps its sign-in and its API client together: the client always uses what the
    /// store holds, and a 401 from the server signs out (the token is dropped) and raises <see cref="SignedOut"/>
    /// so the app can show the sign-in screen.
    /// </summary>
    public sealed class TachyonSession
    {
        public TachyonSession(IKeyValueStore plain, IKeyValueStore secret, System.Net.Http.HttpMessageHandler handler = null)
        {
            Store = new SessionStore(plain, secret);
            Api = new ApiClient(() => Store.Current.ToConn(), handler);
            Api.Unauthorized += OnUnauthorized;
        }

        public SessionStore Store { get; }
        public ApiClient Api { get; }

        /// <summary>The session ended on the server (401). The token is already cleared. May arrive on any thread.</summary>
        public event Action SignedOut;

        void OnUnauthorized()
        {
            // a late 401 from a request that started before a new sign-in must not undo it
            if (!Store.Current.SignedIn) return;
            Store.SignOut();
            SignedOut?.Invoke();
        }
    }
}
