using System;
using System.Collections.Generic;
using System.Linq;
using System.Threading.Tasks;

namespace Tachyon.Core
{
    public enum HomeLoad { Loading, Ready, Failed }

    /// <summary>Home's data: the page and the libraries (for the Shows and Movies chips) (HomeVm in Android's Vms.kt).</summary>
    public sealed class HomeVm : Observable
    {
        readonly ApiClient api;
        HomeLoad state = HomeLoad.Loading;
        HomeData data;
        string error;
        List<Library> libraries = new List<Library>();
        int generation;

        public HomeVm(ApiClient api) { this.api = api; }

        public HomeLoad State { get => state; private set => Set(ref state, value); }
        public HomeData Data { get => data; private set => Set(ref data, value); }
        public string Error { get => error; private set => Set(ref error, value); }
        public List<Library> Libraries { get => libraries; private set => Set(ref libraries, value); }

        public Library ShowsLibrary => Libraries.FirstOrDefault(l => l.Kind == "shows");
        public Library MoviesLibrary => Libraries.FirstOrDefault(l => l.Kind == "movies");

        /// <summary>Loads Home. The first time (or after a failure) the spinner shows; a refresh keeps what is on screen.</summary>
        public async Task RefreshAsync()
        {
            var mine = ++generation;
            if (state == HomeLoad.Failed) State = HomeLoad.Loading;
            try
            {
                var home = await api.HomeAsync().ConfigureAwait(false);
                if (mine != generation) return;
                Data = home;
                Error = null;
                State = HomeLoad.Ready;
            }
            catch (Exception e)
            {
                if (mine != generation) return;
                if (state != HomeLoad.Ready) { Error = Friendly.Message(e); State = HomeLoad.Failed; }
                return;
            }
            try
            {
                var libs = await api.LibrariesAsync().ConfigureAwait(false);
                if (mine == generation) Libraries = libs;
            }
            catch (Exception)
            {
                // the chips for Shows and Movies are simply left out
            }
        }
    }
}
