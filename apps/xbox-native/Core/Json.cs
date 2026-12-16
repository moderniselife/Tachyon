using Newtonsoft.Json;
using Newtonsoft.Json.Serialization;

namespace Tachyon.Core
{
    /// <summary>
    /// How Tachyon's JSON is read and written. Unknown fields are ignored and a null or missing field
    /// keeps the model's default, so older and newer servers both decode (like Android's TachyonJson).
    /// </summary>
    public static class TachyonJson
    {
        public static readonly JsonSerializerSettings Settings = new JsonSerializerSettings
        {
            NullValueHandling = NullValueHandling.Ignore,
            MissingMemberHandling = MissingMemberHandling.Ignore,
            DateParseHandling = DateParseHandling.None,
            ContractResolver = new DefaultContractResolver
            {
                // dictionary keys (row ids, card ids) are data and must keep their case
                NamingStrategy = new CamelCaseNamingStrategy { ProcessDictionaryKeys = false },
            },
        };

        public static T Deserialize<T>(string text) => JsonConvert.DeserializeObject<T>(text, Settings);

        public static string Serialize(object value) => JsonConvert.SerializeObject(value, Formatting.None, Settings);
    }
}
