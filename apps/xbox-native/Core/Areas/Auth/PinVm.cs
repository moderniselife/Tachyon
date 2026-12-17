using System;
using System.Threading.Tasks;

namespace Tachyon.Core
{
    /// <summary>
    /// Profile switching with optional PIN entry (Android's PinVm). Select is POST /auth/profile and OnSession stores
    /// the profile-bound token it returns, so this class has no UI or network dependency and is unit-tested.
    /// </summary>
    public sealed class PinVm : Observable
    {
        public const int MinLen = 4;
        public const int MaxLen = 8;

        readonly Func<string, string, Task<LoginResponse>> select;
        readonly Action<LoginResponse, Profile> onSession;
        Profile target;
        string digits = "", error;
        bool busy, done;

        public PinVm(Func<string, string, Task<LoginResponse>> select, Action<LoginResponse, Profile> onSession)
        {
            this.select = select;
            this.onSession = onSession;
        }

        public Profile Target { get => target; private set => Set(ref target, value); }
        public string Digits { get => digits; private set => Set(ref digits, value); }
        public string Error { get => error; private set => Set(ref error, value); }
        public bool Busy { get => busy; private set => Set(ref busy, value); }
        public bool Done { get => done; private set => Set(ref done, value); }

        public bool CanSubmit => !Busy && (Target?.HasPin != true || Digits.Length >= MinLen);

        /// <summary>A profile without a PIN switches straight away; one with a PIN opens the keypad.</summary>
        public Task PickAsync(Profile p)
        {
            Error = null; Digits = "";
            Target = p;
            return p.HasPin ? Task.CompletedTask : SubmitAsync();
        }

        public void Digit(char d)
        {
            if (Busy || d < '0' || d > '9' || Digits.Length >= MaxLen) return;
            Digits += d; Error = null;
        }

        public void Backspace()
        {
            if (!Busy && Digits.Length > 0) { Digits = Digits.Substring(0, Digits.Length - 1); Error = null; }
        }

        public void Cancel() { Target = null; Digits = ""; Error = null; }

        /// <summary>The server's wrong_pin code (older servers: a 403 saying "wrong PIN").</summary>
        public static bool IsWrongPin(ApiException e) =>
            e.Status == 403 && (e.Code == "wrong_pin" || string.Equals(e.Message?.Trim(), "wrong pin", StringComparison.OrdinalIgnoreCase));

        public async Task SubmitAsync()
        {
            var p = Target;
            if (p == null || !CanSubmit) return;
            Busy = true; Error = null;
            try
            {
                var res = await select(p.Id, p.HasPin ? Digits : null);
                onSession(res, p);
                Done = true;
            }
            catch (ApiException e)
            {
                Digits = "";
                // the server's own words for any refusal; "Wrong PIN" only when the PIN really was wrong
                Error = e.Code == "pin_required" ? "This profile needs its PIN"
                    : IsWrongPin(e) ? "Wrong PIN, try again"
                    : e.Status == 403 && !string.IsNullOrWhiteSpace(e.Message) ? char.ToUpperInvariant(e.Message[0]) + e.Message.Substring(1)
                    : Friendly.Message(e);
                if (!p.HasPin) Target = null;
            }
            catch (Exception e)
            {
                Error = Friendly.Message(e);
                if (!p.HasPin) Target = null;
            }
            finally { Busy = false; }
        }
    }
}
