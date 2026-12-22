using System;
using System.Collections.Generic;

namespace Tachyon.Core.Playback
{
    /// <summary>What a title needs from the TV.</summary>
    public struct TvWant
    {
        public bool Uhd;
        public bool Hdr;
        public bool Anything => Uhd || Hdr;
        public override string ToString() => (Uhd ? "4K" : "HD") + (Hdr ? " HDR" : " SDR");
    }

    /// <summary>One mode the TV offers over HDMI.</summary>
    public struct TvOffer
    {
        public int Width;
        public double Hz;
        public bool Hdr10;
    }

    /// <summary>
    /// Which HDMI mode the console should switch to for a title (Microsoft's "4K video playback for UWP apps on Xbox"): 60 Hz suits
    /// every film, 120 Hz is not supported for video, and an HDR10 mode shows SDR too. The console is asked in App/Player/Engine/TvMode.cs.
    /// </summary>
    public static class TvModeLogic
    {
        /// <summary>From how the server sends it: a converted picture is HD without HDR, whatever the file is.</summary>
        public static TvWant Want(string method, string hdr, int? height)
        {
            if (method == "transcode") return new TvWant();
            // HLG is left to the console: the HDR10 mode is for PQ pictures
            var h = (hdr ?? "").ToLowerInvariant();
            return new TvWant { Uhd = (height ?? 0) >= 2160, Hdr = h.Length > 0 && h != "hlg" && h != "sdr" };
        }

        /// <summary>The offer to switch to, or -1 when none fits (the console then shows it as well as it can).</summary>
        public static int Pick(IList<TvOffer> offers, TvWant want)
        {
            var best = -1;
            for (var i = 0; i < offers.Count; i++)
            {
                var o = offers[i];
                // TVs say 59.94 for 60
                if (o.Hz + 0.5 < 60 || o.Hz + 0.5 >= 120) continue;
                if (want.Hdr && !o.Hdr10) continue;
                if (want.Uhd && o.Width < 3840) continue;
                if (best < 0 || Math.Abs(o.Hz - 60) < Math.Abs(offers[best].Hz - 60)
                    || (Math.Abs(o.Hz - offers[best].Hz) < 0.01 && o.Width > offers[best].Width)) best = i;
            }
            return best;
        }
    }
}
