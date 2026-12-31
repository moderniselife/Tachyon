// Asks Windows what the audio output can do right now, for Settings > Keep surround sound > Automatic. The decision
// itself is Core's SurroundChoice (tested); this file only reads the console. UNVERIFIED on hardware: UWP builds only
// in CI and the answer depends on the console's own speaker setting (Settings > General > Volume & audio output).
using System;
using System.Threading.Tasks;
using Tachyon.Core.Diagnostics;
using Tachyon.Core.Playback;
using Tachyon.XboxNative.Services;
using Tachyon.XboxNative.Shell;
using Windows.Media.Audio;
using Windows.Media.Devices;
using Windows.Media.Render;

namespace Tachyon.XboxNative.Player.Engine
{
    public static class SurroundProbe
    {
        /// <summary>The last answer (false until the first probe), so Settings can show it without waiting.</summary>
        public static bool Last { get; private set; }

        /// <summary>
        /// True when the console's output takes surround: its audio mix has six or more channels (a 5.1 or 7.1 speaker
        /// setting), or a speaker spatial format (Dolby Atmos, DTS:X) is on. False when it is stereo or when anything
        /// fails or takes more than three seconds: stereo is the safe default. Skipped (false) after a crash on Play.
        /// </summary>
        public static async Task<bool> ReadAsync()
        {
            if (PlaySafe.Step > PlaySafety.Normal) return Last = false;
            try
            {
                var work = Task.Run(ProbeAsync);
                var done = await Task.WhenAny(work, Task.Delay(3000));
                Last = done == work && work.Status == TaskStatus.RanToCompletion && work.Result;
            }
            catch (Exception e)
            {
                RunMarker.Step("audio output not read: " + e.GetType().Name);
                Last = false;
            }
            return Last;
        }

        /// <summary>The choice in Settings, or for Automatic what the output can do now (read at every play).</summary>
        public static async Task<bool> KeepAsync()
        {
            var setting = AppSession.Store.Current.KeepSurround;
            return SurroundChoice.Keep(setting, setting == null && await ReadAsync());
        }

        static async Task<bool> ProbeAsync()
        {
            int channels = 0;
            var settings = new AudioGraphSettings(AudioRenderCategory.Movie);
            var created = await AudioGraph.CreateAsync(settings);
            if (created.Status == AudioGraphCreationStatus.Success)
            {
                using (var graph = created.Graph) channels = (int)graph.EncodingProperties.ChannelCount;
            }
            var spatial = false;
            try
            {
                var cfg = SpatialAudioDeviceConfiguration.GetForDeviceId(MediaDevice.GetDefaultAudioRenderId(AudioDeviceRole.Default));
                var f = cfg.ActiveSpatialAudioFormat;
                spatial = f == SpatialAudioFormatSubtype.DolbyAtmosForHomeTheater || f == SpatialAudioFormatSubtype.DolbyAtmosForSpeakers
                    || f == SpatialAudioFormatSubtype.DTSXUltra;
            }
            catch (Exception) { /* no spatial support on this system */ }
            var takes = SurroundChoice.OutputTakesSurround(channels, spatial);
            RunMarker.Step("audio output: " + channels + " channels, speaker spatial format " + (spatial ? "on" : "off") + " -> " + (takes ? "surround" : "stereo"));
            return takes;
        }
    }
}
