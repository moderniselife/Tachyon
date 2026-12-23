// Asks Windows what this console (or PC) can really decode and show, then builds the device profile
// sent with every play request. The decisions live in Core (DeviceProfileBuilder, CodecMap) where they are tested;
// this file only reads the hardware. UNVERIFIED locally: UWP builds only in CI, and it needs a device to run.
using System;
using System.Collections.Generic;
using System.IO;
using System.Threading.Tasks;
using Tachyon.Core.Diagnostics;
using Tachyon.Core.Playback;
using Tachyon.XboxNative.Services;
using Tachyon.XboxNative.Shell;
using Windows.ApplicationModel;
using Windows.Graphics.Display;
using Windows.Graphics.Display.Core;
using Windows.Media.Core;
using Windows.System.Profile;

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
            if (PcInput.IsXbox)
            {
                // Never CodecQuery on a console: it ends the app, past any catch (see ConsoleCodecs).
                var model = Model();
                RunMarker.Step("console model: " + (model ?? "unknown"));
                video = ConsoleCodecs.Video(model);
                audio = ConsoleCodecs.Audio();
            }
            else
            {
                RunMarker.Step("listing the video decoders");
                await ReadDecodersAsync(CodecKind.Video, video, CodecMap.VideoName);
                RunMarker.Step("listing the audio decoders");
                await ReadDecodersAsync(CodecKind.Audio, audio, CodecMap.AudioName);
            }
            // After a crash on Play the display is not asked either: 1080p without HDR works on every TV.
            var careful = PlaySafe.Step > PlaySafety.Normal;
            RunMarker.Step(careful ? "not asking the display" : "asking the display");
            var caps = careful ? new DisplayCaps() : ReadDisplay();
            if (!FourKAllowed) RunMarker.Step("no permission for 4K and HDR: 1080p");
            _cached = DeviceProfileBuilder.Build(video, audio, caps.MaxHeight, caps.Hdr, FourKAllowed);
            return _cached;
        }

        static readonly Lazy<bool> fourK = new Lazy<bool>(() =>
        {
            if (!PcInput.IsXbox) return true;   // only consoles ask for it
            try { return FourKPermission.In(File.ReadAllText(Path.Combine(Package.Current.InstalledLocation.Path, "AppxManifest.xml"))); }
            catch (Exception e) { RunMarker.Step("the package's permissions can't be read: " + e.Message); return false; }
        });

        /// <summary>Whether this package may play 4K and HDR here. The Store's build may not (see FourKPermission).</summary>
        public static bool FourKAllowed { get { return fourK.Value; } }

        static string Model()
        {
            try { return AnalyticsInfo.DeviceForm; }
            catch (Exception) { return null; }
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
