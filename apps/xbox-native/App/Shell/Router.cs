using System;
using System.Collections.Generic;
using Windows.UI.Xaml.Controls;

namespace Tachyon.XboxNative.Shell
{
    /// <summary>Maps a route name to the page that shows it. Areas register theirs in RouteTable.</summary>
    public sealed class Router
    {
        public static Router Default { get; } = CreateDefault();

        readonly Dictionary<string, Type> pages = new Dictionary<string, Type>();

        public void Map<TPage>(string route) where TPage : Page => pages[route] = typeof(TPage);

        public bool IsRegistered(string route) => pages.ContainsKey(route);

        /// <summary>The page type a route opens, or null when nobody has registered it yet.</summary>
        public Type PageFor(string route) => route != null && pages.TryGetValue(route, out var page) ? page : null;

        /// <summary>Opens a route. A route nobody registered yet opens the "not ready yet" page.</summary>
        public void Navigate(Frame frame, string route, object parameter = null)
        {
            if (pages.TryGetValue(route, out var page)) frame.Navigate(page, parameter);
            else frame.Navigate(typeof(NotReadyPage), route);
        }

        static Router CreateDefault()
        {
            var r = new Router();
            RouteTable.RegisterAll(r);
            return r;
        }
    }
}
