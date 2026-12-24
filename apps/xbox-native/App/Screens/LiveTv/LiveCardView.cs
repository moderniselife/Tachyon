using System;
using Tachyon.Core;
using Tachyon.XboxNative.Design;
using Windows.UI.Xaml;
using Windows.UI.Xaml.Automation;
using Windows.UI.Xaml.Controls;
using Windows.UI.Xaml.Media;

namespace Tachyon.XboxNative.LiveScreens
{
    /// <summary>
    /// What a channel is showing right now, as a card (LiveCard on the web): the programme's picture, or the channel's logo on the network's colour;
    /// the channel's logo in a chip over a picture, a red line for how far through it is, then the title, "channel · until 10:37 PM" and "Then ...".
    /// Press A (or click) to watch the channel.
    /// </summary>
    internal sealed class LiveCardView : StackPanel
    {
        public const double CardWidth = 360;
        public const double ArtHeight = 202.5;

        public LiveCardView(Channel channel, long nowMs, Action<LiveBar> track)
        {
            Spacing = 12;
            Width = CardWidth;
            var airing = LiveLogic.Airing(channel, nowMs);
            var art = LiveVisuals.ProgrammeArt(airing);
            var colour = channel.Network == null ? null : channel.Network.Colour;
            var logo = LiveFormat.Logo(channel);

            var face = new Grid();
            face.Children.Add(new Border { Background = LiveVisuals.Tint(colour, 40) });
            if (art != null)
            {
                face.Children.Add(new ArtBox { ImageUrl = art, Bg = colour, Title = "", DecodeWidth = 640 });
                face.Children.Add(new ChannelLogo
                {
                    LogoUrl = logo, Number = LiveVisuals.Initial(channel.Name), Width = 64, Height = 44,
                    HorizontalAlignment = HorizontalAlignment.Left, VerticalAlignment = VerticalAlignment.Top, Margin = new Thickness(12),
                });
            }
            else
            {
                face.Children.Add(new ChannelLogo
                {
                    LogoUrl = logo, Number = LiveVisuals.Initial(channel.Name), Width = 160, Height = 100,
                    HorizontalAlignment = HorizontalAlignment.Center, VerticalAlignment = VerticalAlignment.Center,
                });
            }
            if (airing != null)
            {
                var bar = new LiveBar(airing, nowMs) { VerticalAlignment = VerticalAlignment.Bottom };
                track?.Invoke(bar);
                face.Children.Add(bar);
            }
            RoundedClip.Apply(face, 14);

            Hit = new Button
            {
                Style = LiveVisuals.Res<Style>("CardButtonStyle"),
                Width = CardWidth,
                Height = ArtHeight,
                HorizontalContentAlignment = HorizontalAlignment.Stretch,
                VerticalContentAlignment = VerticalAlignment.Stretch,
                Content = face,
                Tag = channel,
            };
            AutomationProperties.SetName(Hit, "Watch " + channel.Name + (airing == null ? "" : ": " + airing.Title));
            Hit.Click += (s, e) => LiveFormat.Watch(channel.Id);
            Children.Add(Hit);

            var ink = LiveVisuals.Res<Brush>("InkBrush");
            var meta = channel.Name;
            var stop = airing == null ? null : LiveTime.Parse(airing.Stop);
            if (stop.HasValue) meta += " · until " + LiveFormat.Clock(stop.Value);
            var texts = new StackPanel { Spacing = 2 };
            texts.Children.Add(LiveVisuals.Text(airing == null ? "No guide data" : airing.Title, "BodyStyle", ink));
            texts.Children.Add(LiveVisuals.Text(meta, "MetaStyle", LiveVisuals.Res<Brush>("Ink2Brush")));
            if (channel.Next != null) texts.Children.Add(LiveVisuals.Text("Then " + channel.Next.Title, "MetaStyle", LiveVisuals.Res<Brush>("Ink3Brush")));
            Children.Add(texts);
        }

        public Button Hit { get; }
    }
}
