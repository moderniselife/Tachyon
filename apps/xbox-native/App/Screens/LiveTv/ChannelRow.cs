using System;
using System.ComponentModel;
using Tachyon.Core;
using Windows.UI.Xaml;

namespace Tachyon.XboxNative.LiveScreens
{
    /// <summary>What a channel card in the list shows, ready to bind. <see cref="Refresh"/> re-reads the channel after now and next changed.</summary>
    public sealed class ChannelRow : INotifyPropertyChanged
    {
        public ChannelRow(Channel channel) { Channel = channel; LogoUrl = LiveFormat.Logo(channel); }

        public event PropertyChangedEventHandler PropertyChanged;

        public Channel Channel { get; }
        public string Id => Channel.Id;
        public string LogoUrl { get; }
        public string Number => Channel.Number ?? "";

        /// <summary>"5  Seven  HD".</summary>
        public string Title => LiveLogic.ChannelLabel(Channel);
        public string Detail => LiveLogic.ChannelDetail(Channel);
        public Visibility DetailVisibility => string.IsNullOrEmpty(Detail) ? Visibility.Collapsed : Visibility.Visible;
        public string NowLine => Channel.Now == null ? (string.IsNullOrWhiteSpace(Channel.TunerName) ? "No guide data" : Channel.TunerName) : "Now: " + Channel.Now.Title;
        public Visibility NowBar => Channel.Now == null ? Visibility.Collapsed : Visibility.Visible;
        public double Progress => Channel.Now == null ? 0 : LiveTime.Progress(Channel.Now, DateTimeOffset.UtcNow.ToUnixTimeMilliseconds());
        public string NextLine
        {
            get
            {
                var n = Channel.Next;
                if (n == null) return "";
                var s = LiveTime.Parse(n.Start);
                return "Next: " + n.Title + (s.HasValue ? "   " + LiveFormat.Clock(s.Value) : "");
            }
        }
        public Visibility NextVisibility => string.IsNullOrEmpty(NextLine) ? Visibility.Collapsed : Visibility.Visible;
        public string FavLabel => Channel.Favourite ? "Favourite" : "Add favourite";
        public string FavName => (Channel.Favourite ? "Remove favourite: " : "Add favourite: ") + Channel.Name;

        public void Refresh()
        {
            var h = PropertyChanged;
            if (h == null) return;
            foreach (var n in new[] { nameof(NowLine), nameof(NowBar), nameof(Progress), nameof(NextLine), nameof(NextVisibility), nameof(FavLabel), nameof(FavName) })
                h(this, new PropertyChangedEventArgs(n));
        }
    }
}
