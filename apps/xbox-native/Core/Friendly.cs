using System;
using System.Net;
using System.Net.Http;
using System.Net.Sockets;
using Newtonsoft.Json;

namespace Tachyon.Core
{
    /// <summary>Turns any failure into a sentence a person can act on (Android's friendly()).</summary>
    public static class Friendly
    {
        // WinINet errors that the UWP HTTP stack reports as HRESULTs
        const int NameNotResolved = unchecked((int)0x80072EE7);
        const int TimedOut = unchecked((int)0x80072EE2);
        const int CannotConnect = unchecked((int)0x80072EFD);
        const int ConnectionReset = unchecked((int)0x80072EFF);
        const int BadCertificate = unchecked((int)0x80072F8F);

        public const string CantFind = "Can't find that server. Check the address.";
        public const string CantReach = "Can't reach the server.";
        public const string NotTachyon = "That address answered, but it doesn't look like a Tachyon server.";
        public const string Secure = "Can't make a secure connection to that server. Check the address and its certificate.";

        public static string Message(Exception e)
        {
            if (e == null) return "Something went wrong.";
            if (e is ApiException api) return api.Message;
            if (e is TimeoutException || e is OperationCanceledException) return CantReach;
            if (e is JsonException) return NotTachyon;

            for (var x = e; x != null; x = x.InnerException)
            {
                if (x is ApiException inner) return inner.Message;
                if (x is SocketException se)
                {
                    switch (se.SocketErrorCode)
                    {
                        case SocketError.HostNotFound:
                        case SocketError.NoData:
                        case SocketError.TryAgain:
                            return CantFind;
                        default: return CantReach;
                    }
                }
                if (x is WebException we)
                {
                    if (we.Status == WebExceptionStatus.NameResolutionFailure) return CantFind;
                    if (we.Status == WebExceptionStatus.TrustFailure || we.Status == WebExceptionStatus.SecureChannelFailure) return Secure;
                }
                switch (x.HResult)
                {
                    case NameNotResolved: return CantFind;
                    case BadCertificate: return Secure;
                    case TimedOut:
                    case CannotConnect:
                    case ConnectionReset: return CantReach;
                }
            }
            if (e is HttpRequestException) return CantReach;
            return string.IsNullOrWhiteSpace(e.Message) ? "Something went wrong." : e.Message;
        }
    }
}
