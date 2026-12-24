// AI dubbing: what the server's /ai/dub routes send (docs/api.md, "AI dubbing"). Decoding is tolerant: unknown fields are ignored.
using System.Collections.Generic;

namespace Tachyon.Core
{
    /// <summary>One language this profile can be dubbed into.</summary>
    public sealed class DubLanguage
    {
        /// <summary>A language tag such as "en" or "ar-EG".</summary>
        public string Code { get; set; } = "";
        public string Name { get; set; } = "";
        public string Voice { get; set; }
    }

    /// <summary>How the dub is mixed: "duck" (the original quietly underneath) or "voice" (voices only).</summary>
    public sealed class DubMix
    {
        public string Id { get; set; } = "";
        public string Name { get; set; } = "";
    }

    public sealed class DubPreferred
    {
        public string Language { get; set; }
        public string Mix { get; set; }
    }

    /// <summary>GET /ai/dub/languages.</summary>
    public sealed class DubLanguages
    {
        /// <summary>False when dubbing is off or not set up, or this is a children's profile the owner keeps it from.</summary>
        public bool Enabled { get; set; }
        public List<DubLanguage> Languages { get; set; } = new List<DubLanguage>();
        public List<DubMix> Mixes { get; set; } = new List<DubMix>();
        public DubPreferred Preferred { get; set; }
        public bool KidsBlocked { get; set; }
    }

    /// <summary>GET /ai/dub/{session}/status, and the answer to POST /ai/dub/start.</summary>
    public sealed class DubStatus
    {
        /// <summary>off | idle | preparing | ready | stopped | failed</summary>
        public string State { get; set; } = "off";
        public double LeadSecs { get; set; }
        public double? EtaSecs { get; set; }
        public string Error { get; set; }
        public string Language { get; set; }
        public string Mix { get; set; }
        /// <summary>Only on start: the language differs from the one the master playlist lists, so the stream must be opened again.</summary>
        public bool ReloadPlaylist { get; set; }
    }

    /// <summary>GET /ai/status: only what the apps look at.</summary>
    public sealed class AiStatus
    {
        public bool Enabled { get; set; }
        public AiFeatures Features { get; set; } = new AiFeatures();
    }

    public sealed class AiFeatures
    {
        public bool Dubbing { get; set; }
    }
}
