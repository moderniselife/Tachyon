using System;

namespace Tachyon.Core.Design
{
    /// <summary>Where the floating mini player sits: its top-left corner and its size, in the app window's pixels.</summary>
    public struct MiniRect
    {
        public double X, Y, Width, Height;
    }

    /// <summary>
    /// The rules for the in-app mini player (the video shrunk to a small floating window while the person browses on a Windows PC).
    /// Pure, so they are tested in Tachyon.Core.Tests; App/Screens/Player/MiniVideo.cs draws it.
    /// </summary>
    public static class MiniVideoLogic
    {
        public const double Margin = 24;
        public const double MinWidth = 320;
        public const double MaxWidth = 480;

        /// <summary>
        /// Whether the player offers "Minimise". Never on a console (no browsing while a film plays: a controller has Back),
        /// and not for what has no picture or keeps its own place: a download, a watch party, an audiobook.
        /// </summary>
        public static bool CanMinimise(bool isXbox, bool isOffline, bool inParty, bool isBook) =>
            !isXbox && !isOffline && !inParty && !isBook;

        /// <summary>A 16:9 window a bit over a quarter of the app window wide, never smaller than 320 or bigger than 480.</summary>
        public static MiniRect Size(double windowWidth)
        {
            var w = Math.Max(MinWidth, Math.Min(MaxWidth, Math.Round(windowWidth * 0.28)));
            return new MiniRect { Width = w, Height = Math.Round(w * 9 / 16) };
        }

        /// <summary>Keeps the window fully inside the app window (a margin from each edge), whatever was asked for.</summary>
        public static MiniRect Clamp(double x, double y, double width, double height, double windowWidth, double windowHeight)
        {
            var maxX = Math.Max(Margin, windowWidth - width - Margin);
            var maxY = Math.Max(Margin, windowHeight - height - Margin);
            return new MiniRect { X = Math.Min(Math.Max(x, Margin), maxX), Y = Math.Min(Math.Max(y, Margin), maxY), Width = width, Height = height };
        }

        /// <summary>The first place: the bottom right corner.</summary>
        public static MiniRect Start(double windowWidth, double windowHeight)
        {
            var s = Size(windowWidth);
            return Clamp(windowWidth, windowHeight, s.Width, s.Height, windowWidth, windowHeight);
        }
    }
}
