using System;
using System.Collections.Generic;

namespace Tachyon.Core
{
    /// <summary>The server answered with an error. The message is plain words that can be shown as is.</summary>
    public sealed class ApiException : Exception
    {
        public ApiException(int status, string code, string message, IReadOnlyList<string> choices = null) : base(message)
        {
            Status = status;
            Code = code ?? ("http_" + status);
            Choices = choices ?? new string[0];
        }

        public int Status { get; }
        public string Code { get; }

        /// <summary>Names the server offers to pick from (error.data.profiles), e.g. for choose_profile.</summary>
        public IReadOnlyList<string> Choices { get; }

        public bool IsUnauthorized => Status == 401;

        /// <summary>The account has two-step sign-in: ask for the code from the authenticator app.</summary>
        public bool NeedsTwoFactorCode => Code == "two_factor_required";

        /// <summary>What to say when the server sent no message of its own.</summary>
        public static string DefaultMessage(int status)
        {
            switch (status)
            {
                case 401: return "You're signed out. Sign in again.";
                case 403: return "You don't have permission to do that.";
                case 404: return "The server doesn't have that.";
                case 408: return "The server took too long to answer.";
                case 429: return "Too many attempts. Wait a few minutes and try again.";
            }
            if (status >= 500) return "Tachyon is restarting or having trouble. Try again in a moment.";
            return "The request didn't work.";
        }
    }
}
