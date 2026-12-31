// Builds the capability profile sent with POST /titles/{id}/play from what the console reports.
// Pure (strings and numbers in), so it is unit-tested; App/Player/Engine/DeviceProfileProvider.cs
// asks Windows (CodecQuery, HdmiDisplayInformation) and calls this.
// Ported from apps/android .../data/Capabilities.kt, with the Xbox rules below.
using System;
using System.Collections.Generic;
using System.Globalization;
using System.Linq;

namespace Tachyon.Core.Playback
{
    public static class DeviceProfileBuilder
    {
        /// <summary>
        /// Audio the console is never told it can decode, even when a decoder exists: DTS, DTS-HD and TrueHD need
        /// the receiver or a licence the app cannot rely on, so the server converts them (to AC-3 / AAC).
        /// </summary>
        static readonly HashSet<string> AlwaysTranscodeAudio = new HashSet<string> { "dts", "dts-hd", "truehd" };

        /// <summary>
        /// The profile to send: stereo (the server mixes surround down, voices at full level) unless the person keeps
        /// surround for a receiver. Returns a copy; the cached profile is never changed.
        /// </summary>
        public static DeviceProfile WithSurround(DeviceProfile p, bool keepSurround)
        {
            if (p == null) return null;
            return new DeviceProfile
            {
                Containers = p.Containers,
                VideoCodecs = p.VideoCodecs,
                AudioCodecs = p.AudioCodecs,
                MaxHeight = p.MaxHeight,
                Hdr = p.Hdr,
                Subtitles = p.Subtitles,
                Hls = p.Hls,
                HardwareH264Only = p.HardwareH264Only,
                MaxAudioChannels = keepSurround ? (int?)null : 2,
            };
        }

        /// <param name="videoCodecs">Names from CodecMap (h264, hevc, ...).</param>
        /// <param name="audioCodecs">Names from CodecMap (aac, ac3, eac3, ...).</param>
        /// <param name="maxHeight">The tallest picture the display takes (2160, 1080...).</param>
        /// <param name="hdr">HDR10 or Dolby Vision on the connected display.</param>
        public static DeviceProfile Build(IEnumerable<string> videoCodecs, IEnumerable<string> audioCodecs, int maxHeight, bool hdr)
        {
            var v = new List<string>();
            foreach (var c in (videoCodecs ?? new string[0]).Select(x => (x ?? "").ToLowerInvariant()))
                if (c.Length > 0 && !v.Contains(c)) v.Add(c);
            if (!v.Contains("h264")) v.Add("h264");   // every Windows / Xbox device decodes H.264 even if listing it failed

            var a = new List<string>();
            foreach (var c in (audioCodecs ?? new string[0]).Select(x => (x ?? "").ToLowerInvariant()))
                if (c.Length > 0 && !AlwaysTranscodeAudio.Contains(c) && !a.Contains(c)) a.Add(c);
            foreach (var c in new[] { "aac", "mp3", "pcm" }) if (!a.Contains(c)) a.Add(c);

            var containers = new List<string> { "mp4", "mkv", "ts" };
            if (v.Contains("vp9") || v.Contains("av1")) containers.Add("webm");

            return new DeviceProfile
            {
                Containers = containers,
                VideoCodecs = v,
                AudioCodecs = a,
                MaxHeight = Math.Max(480, maxHeight),
                Hdr = hdr,
                // Text subtitles only: the app draws them itself. PGS (picture) subtitles are not offered, so the server burns them in.
                Subtitles = new List<string> { "srt", "ass", "vtt" },
                Hls = true,
                HardwareH264Only = true,
            };
        }
    }

    /// <summary>Turns what Windows' CodecQuery reports (media subtype GUIDs or display names) into the names the server uses.</summary>
    public static class CodecMap
    {
        // Media Foundation subtype GUIDs: video ones are a FourCC in Data1, audio ones a wave format tag.
        static readonly Dictionary<string, string> Video = new Dictionary<string, string>
        {
            { "34363248", "h264" }, { "31637661", "h264" }, { "34363268", "h264" },         // H264, avc1, h264
            { "43564548", "hevc" }, { "31637668", "hevc" }, { "31766568", "hevc" }, { "31564548", "hevc" }, // HEVC, hvc1, hev1, HEV1
            { "30395056", "vp9" }, { "30385056", "vp8" },                                   // VP90, VP80
            { "31305641", "av1" },                                                          // AV01
            { "e06d8026", "mpeg2" }, { "3247504d", "mpeg2" }, { "3267706d", "mpeg2" },      // MPEG2 subtype, MPG2, mpg2
        };
        static readonly Dictionary<string, string> Audio = new Dictionary<string, string>
        {
            { "00001610", "aac" }, { "00001600", "aac" }, { "00001601", "aac" }, { "00001602", "aac" }, { "0000706d", "aac" },
            { "e06d802c", "ac3" }, { "00002000", "ac3" }, { "00000092", "ac3" },
            { "a7fb87af", "eac3" }, { "0000a7fb", "eac3" },
            { "0000704f", "opus" }, { "0000566f", "vorbis" }, { "0000f1ac", "flac" },
            { "00000055", "mp3" }, { "00000050", "mp3" },
            { "00000001", "pcm" }, { "00000003", "pcm" },
            { "e06d8033", "dts" }, { "00002001", "dts" }, { "a2e58eb7", "dts-hd" },
            { "eb27cec4", "truehd" },
        };

        public static string VideoName(string subtypeOrName) => Lookup(Video, subtypeOrName, VideoByName);
        public static string AudioName(string subtypeOrName) => Lookup(Audio, subtypeOrName, AudioByName);

        static string Lookup(Dictionary<string, string> table, string s, Func<string, string> byName)
        {
            if (string.IsNullOrWhiteSpace(s)) return null;
            var t = s.Trim().Trim('{', '}');
            var dash = t.IndexOf('-');
            if (dash == 8 && t.Length >= 36)
            {
                string name;
                return table.TryGetValue(t.Substring(0, 8).ToLowerInvariant(), out name) ? name : null;
            }
            return byName(t);
        }

        static string VideoByName(string n)
        {
            n = n.ToLowerInvariant();
            if (n.Contains("hevc") || n.Contains("h.265") || n.Contains("h265")) return "hevc";
            if (n.Contains("h.264") || n.Contains("h264") || n.Contains("avc")) return "h264";
            if (n.Contains("vp9") || n.Contains("vp90")) return "vp9";
            if (n.Contains("vp8")) return "vp8";
            if (n.Contains("av1")) return "av1";
            if (n.Contains("mpeg-2") || n.Contains("mpeg2") || n.Contains("mpg2")) return "mpeg2";
            return null;
        }

        static string AudioByName(string n)
        {
            n = n.ToLowerInvariant();
            if (n.Contains("e-ac-3") || n.Contains("eac3") || n.Contains("ec-3") || n.Contains("digital plus")) return "eac3";
            if (n.Contains("truehd") || n.Contains("mlp")) return "truehd";
            if (n.Contains("dts-hd") || n.Contains("dtshd")) return "dts-hd";
            if (n.Contains("dts")) return "dts";
            if (n.Contains("ac-3") || n.Contains("ac3")) return "ac3";
            if (n.Contains("aac")) return "aac";
            if (n.Contains("opus")) return "opus";
            if (n.Contains("vorbis")) return "vorbis";
            if (n.Contains("flac")) return "flac";
            if (n.Contains("mp3") || n.Contains("mpeg layer")) return "mp3";
            if (n.Contains("pcm")) return "pcm";
            return null;
        }
    }
}
