// Asks Windows what this console (or PC) can really decode and show, then builds the device profile
// sent with every play request. The decisions live in Core (DeviceProfileBuilder, CodecMap) where they are tested;
// this file only reads the hardware. UNVERIFIED locally: UWP builds only in CI, and it needs a device to run.
using System;
using System.Collections.Generic;
using System.Threading.Tasks;
using Tachyon.Core.Playback;
using Windows.Graphics.Display;
using Windows.Graphics.Display.Core;
using Windows.Media.Core;

namespace Tachyon.XboxNative.Player.Engine
{
    /// <summary>What the connected display takes.</summary>
    public sealed class DisplayCaps
    {
        public int MaxHeight { get; set; } = 1080;
        public bool Hdr10 { get; set; }
        public bool DolbyVision { get; set; }
        /// <summary>HDR of either kind: the server tone-maps to SDR when this is false.</summary>
        public bool Hdr { get { return Hdr10 || DolbyVision; } }
    }

    public static class DeviceProfileProvider
    {
        static DeviceProfile _cached;

        /// <summary>The profile for this device. Cached after the first call; pass refresh after the TV or HDMI setup changed. Call on the UI thread.</summary>
        public static async Task<DeviceProfile> GetAsync(bool refresh = false)
        {
            if (_cached != null && !refresh) return _cached;
            var video = new List<string>();
            var audio = new List<string>();
            await ReadDecodersAsync(CodecKind.Video, video, CodecMap.VideoName);
            await ReadDecodersAsync(CodecKind.Audio, audio, CodecMap.AudioName);
            var caps = ReadDisplay();
            _cached = DeviceProfileBuilder.Build(video, audio, caps.MaxHeight, caps.Hdr);
            return _cached;
        }

        static async Task ReadDecodersAsync(CodecKind kind, List<string> into, Func<string, string> name)
        {
            try
            {
                var query = new CodecQuery();
                var found = await query.FindAllAsync(kind, CodecCategory.Decoder, "");
                foreach (var info in found)
                {
                    foreach (var subtype in info.Subtypes)
                    {
                        var n = name(subtype);
                        if (n != null && !into.Contains(n)) into.Add(n);
                    }
                    var byName = name(info.DisplayName);
                    if (byName != null && !into.Contains(byName)) into.Add(byName);
                }
            }
            catch (Exception)
            {
                // Listing failed: the builder still offers the baseline (H.264, AAC), which every device plays.
            }
        }

        /// <summary>Max height and HDR from the HDMI link (Xbox), else from the PC's display.</summary>
        public static DisplayCaps ReadDisplay()
        {
            var caps = new DisplayCaps();
            try
            {
                var hdmi = HdmiDisplayInformation.GetForCurrentView();
                if (hdmi != null)
                {
                    foreach (var mode in hdmi.GetSupportedDisplayModes())
                    {
                        if (mode.ResolutionHeightInRawPixels > caps.MaxHeight) caps.MaxHeight = (int)mode.ResolutionHeightInRawPixels;
                        if (mode.IsSmpte2084Supported) caps.Hdr10 = true;
                        if (mode.IsDolbyVisionLowLatencySupported) caps.DolbyVision = true;
                    }
                    return caps;
                }
            }
            catch (Exception)
            {
                // Not on an Xbox (no HDMI API): fall through to the PC display.
            }
            try
            {
                var info = DisplayInformation.GetForCurrentView();
                caps.MaxHeight = Math.Max(caps.MaxHeight, (int)info.ScreenHeightInRawPixels);
                caps.Hdr10 = info.GetAdvancedColorInfo().IsAdvancedColorKindAvailable(AdvancedColorKind.HighDynamicRange);
            }
            catch (Exception) { /* keep 1080p SDR */ }
            return caps;
        }
    }
}
