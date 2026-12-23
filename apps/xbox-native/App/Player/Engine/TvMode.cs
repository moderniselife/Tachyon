// Switches the TV to 4K and HDR for a title that has them, and back when the player closes. Which mode is Core's decision
// (TvModeLogic, tested there). Only a console has these; everywhere else, and after a crash on Play, this does nothing.
// UNVERIFIED locally: it needs a console and a TV. Without a fitting mode the console tone-maps HDR to SDR by itself.
using System;
using System.Collections.Generic;
using System.Linq;
using System.Threading;
using System.Threading.Tasks;
using Tachyon.Core.Diagnostics;
using Tachyon.Core.Playback;
using Tachyon.XboxNative.Services;
using Tachyon.XboxNative.Shell;
using Windows.Graphics.Display.Core;

namespace Tachyon.XboxNative.Player.Engine
{
    static class TvMode
    {
        static bool switched;
        static int turn;   // the newest request wins

        public static async Task ForAsync(TvWant want)
        {
            if (!PcInput.IsXbox || PlaySafe.Step > PlaySafety.Normal) return;
            if (!want.Anything || !DeviceProfileProvider.FourKAllowed) { Reset(); return; }
            turn++;
            try
            {
                var hdmi = HdmiDisplayInformation.GetForCurrentView();
                if (hdmi == null) return;
                var modes = hdmi.GetSupportedDisplayModes();
                var offers = modes.Select(m => new TvOffer { Width = (int)m.ResolutionWidthInRawPixels, Hz = m.RefreshRate, Hdr10 = m.IsSmpte2084Supported }).ToList();
                var at = TvModeLogic.Pick(offers, want);
                if (at < 0 && want.Hdr) { want.Uhd = false; at = TvModeLogic.Pick(offers, want); }
                RunMarker.Step("TV: wants " + want + ", " + modes.Count + " modes, " + (at < 0 ? "none fits" : modes[at].ResolutionWidthInRawPixels + " wide at " + modes[at].RefreshRate.ToString("0.##") + " Hz"));
                if (at < 0) { Reset(); return; }
                switched = true;
                var option = want.Hdr ? HdmiDisplayHdrOption.Eotf2084 : HdmiDisplayHdrOption.EotfSdr;
                using (var limit = new CancellationTokenSource(TimeSpan.FromSeconds(6)))   // a TV that never answers must not keep the film waiting
                    RunMarker.Step("TV switched: " + await hdmi.RequestSetCurrentDisplayModeAsync(modes[at], option).AsTask(limit.Token));
            }
            catch (Exception e) { RunMarker.Step("TV not switched: " + e.Message); }
        }

        /// <summary>Back to the console's own mode (menus look wrong in an HDR one).</summary>
        public static async void Reset()
        {
            if (!switched) return;
            var mine = ++turn;
            try
            {
                // the next title may want the same mode: switching back and forth would blank the TV twice
                await Task.Delay(400);
                if (mine != turn) return;
                switched = false;
                var hdmi = HdmiDisplayInformation.GetForCurrentView();
                if (hdmi != null) await hdmi.SetDefaultDisplayModeAsync();
            }
            catch (Exception) { }
        }
    }
}
