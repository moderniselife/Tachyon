using System;
using System.Linq;
using System.Xml.Linq;

namespace Tachyon.Core.Playback
{
    /// <summary>
    /// Whether this package may play 4K and HDR on a console: the "hevcPlayback" permission
    /// (learn.microsoft.com/windows/uwp/audio-video-camera/hevc-xbox). The Store grants it only on request, so its
    /// build can be without it, and then the server is asked for 1080p in SDR, which every console plays.
    /// </summary>
    public static class FourKPermission
    {
        /// <param name="manifest">The installed package's AppxManifest.xml.</param>
        public static bool In(string manifest)
        {
            if (string.IsNullOrWhiteSpace(manifest)) return false;
            try
            {
                return XDocument.Parse(manifest).Descendants()
                    .Any(e => e.Name.LocalName == "Capability" && (string)e.Attribute("Name") == "hevcPlayback");
            }
            catch (System.Xml.XmlException) { return false; }
        }
    }
}
