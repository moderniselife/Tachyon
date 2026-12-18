using System;
using System.Collections.Generic;
using System.Linq;

namespace Tachyon.Core
{
    /// <summary>A run of description text with one style; "\n" is a line break. Href is an http(s) address.</summary>
    public sealed class RichSpan
    {
        public string Text { get; set; } = "";
        public bool Bold { get; set; }
        public bool Italic { get; set; }
        public string Href { get; set; }
    }

    /// <summary>
    /// A description's structure from the server (docs/api.md, "Rich text"): never HTML. Type is paragraph, heading,
    /// quote or list; a type from a newer server still decodes and is drawn as a paragraph.
    /// </summary>
    public sealed class RichBlock
    {
        public string Type { get; set; } = "paragraph";
        public int Level { get; set; }
        public bool Ordered { get; set; }
        public int Start { get; set; } = 1;
        public List<RichSpan> Spans { get; set; } = new List<RichSpan>();
        public List<List<RichSpan>> Items { get; set; } = new List<List<RichSpan>>();
    }

    public static class RichText
    {
        /// <summary>The address if it is safe to open from a description: http or https with a host, nothing else.</summary>
        public static string SafeLink(string url)
        {
            if (string.IsNullOrEmpty(url) || url.Length > 2048) return null;
            foreach (var c in url)
                if (char.IsWhiteSpace(c) || c < 0x20 || c == 0x7f || "<>\"\\`".IndexOf(c) >= 0) return null;
            string rest;
            if (url.StartsWith("https://", StringComparison.OrdinalIgnoreCase)) rest = url.Substring(8);
            else if (url.StartsWith("http://", StringComparison.OrdinalIgnoreCase)) rest = url.Substring(7);
            else return null;
            var end = rest.IndexOfAny(new[] { '/', '?', '#' });
            var host = end < 0 ? rest : rest.Substring(0, end);
            if (host.Length == 0 || host.IndexOf('@') >= 0 || !(char.IsLetterOrDigit(host[0]) || host[0] == '[')) return null;
            return url;
        }

        /// <summary>Every distinct safe link in the blocks, in order (address and the text it was on).</summary>
        public static List<KeyValuePair<string, string>> Links(IEnumerable<RichBlock> blocks, int max = 6)
        {
            var found = new List<KeyValuePair<string, string>>();
            if (blocks == null) return found;
            foreach (var b in blocks)
            {
                var spans = (b.Spans ?? new List<RichSpan>()).Concat((b.Items ?? new List<List<RichSpan>>()).SelectMany(i => i ?? new List<RichSpan>()));
                foreach (var s in spans)
                {
                    var h = SafeLink(s?.Href);
                    if (h == null || found.Count >= max || found.Any(f => f.Key == h)) continue;
                    var t = (s.Text ?? "").Trim();
                    found.Add(new KeyValuePair<string, string>(h, t.Length == 0 ? h : t));
                }
            }
            return found;
        }

        /// <summary>The host of an address, for a button label.</summary>
        public static string Host(string url)
        {
            var i = url.IndexOf("://", StringComparison.Ordinal);
            var rest = i < 0 ? url : url.Substring(i + 3);
            var end = rest.IndexOfAny(new[] { '/', '?', '#' });
            var host = end < 0 ? rest : rest.Substring(0, end);
            return host.StartsWith("www.", StringComparison.OrdinalIgnoreCase) ? host.Substring(4) : host;
        }
    }

    /// <summary>
    /// Reads a rich-text field and drops it when it isn't a list of blocks, so a malformed one costs
    /// only the formatting (the plain text still shows), never the page it's in.
    /// </summary>
    public sealed class LenientRichConverter : Newtonsoft.Json.JsonConverter<List<RichBlock>>
    {
        public override List<RichBlock> ReadJson(Newtonsoft.Json.JsonReader reader, Type objectType, List<RichBlock> existingValue, bool hasExistingValue, Newtonsoft.Json.JsonSerializer serializer)
        {
            var token = Newtonsoft.Json.Linq.JToken.Load(reader);
            if (token.Type != Newtonsoft.Json.Linq.JTokenType.Array) return null;
            try { return token.ToObject<List<RichBlock>>(serializer); }
            catch (Newtonsoft.Json.JsonException) { return null; }
            catch (ArgumentException) { return null; }
        }

        public override void WriteJson(Newtonsoft.Json.JsonWriter writer, List<RichBlock> value, Newtonsoft.Json.JsonSerializer serializer)
            => serializer.Serialize(writer, value);
    }
}
