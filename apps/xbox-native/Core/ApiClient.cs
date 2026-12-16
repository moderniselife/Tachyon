using System;

namespace Tachyon.Core
{
    /// <summary>
    /// Talks to a Tachyon server (/api/v1). Each area adds its calls in a file of its own
    /// (ApiClient.Home.cs and so on); this part holds only what they share.
    /// </summary>
    public partial class ApiClient
    {
        public ApiClient(string baseUrl)
        {
            if (string.IsNullOrWhiteSpace(baseUrl)) throw new ArgumentException("A server address is needed.", nameof(baseUrl));
            BaseUrl = baseUrl.TrimEnd('/');
        }

        /// <summary>The server's address without a trailing slash.</summary>
        public string BaseUrl { get; }

        /// <summary>The full address of an API route, e.g. Url("/titles") for "{server}/api/v1/titles".</summary>
        public string Url(string path) => BaseUrl + "/api/v1/" + path.TrimStart('/');
    }
}
