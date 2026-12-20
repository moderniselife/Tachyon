using System;
using System.Threading.Tasks;
using Tachyon.Core;
using Tachyon.XboxNative.Services;
using Windows.UI.Xaml;
using Windows.UI.Xaml.Controls;

namespace Tachyon.XboxNative.SignIn
{
    /// <summary>
    /// "Use an invite link": paste (or type) the link an admin sent, then pick a username and password for the
    /// account the invite makes. The Xbox can't receive links from a messaging app, so the link is entered here; on a
    /// Windows PC it can be pasted.
    /// </summary>
    static class JoinDialog
    {
        /// <summary>True when an account was made and the app is signed in to the inviting server.</summary>
        public static async Task<bool> RunAsync()
        {
            var link = new TextBox { PlaceholderText = "Invite link", FontSize = 22, MinWidth = 560, AcceptsReturn = false };
            var note = new TextBlock { TextWrapping = TextWrapping.Wrap, Opacity = 0.7, FontSize = 16, Text = "Paste the link you were sent." };
            var panel = new StackPanel { Spacing = 10 };
            panel.Children.Add(note);
            panel.Children.Add(link);
            var first = new ContentDialog { Title = "Use an invite link", Content = panel, PrimaryButtonText = "Next", CloseButtonText = "Cancel" };
            InviteLink invite = null;
            first.PrimaryButtonClick += (s, e) =>
            {
                invite = InviteLink.Parse(link.Text);
                if (invite == null) { note.Text = "That doesn't look like a Tachyon invite link."; e.Cancel = true; }
            };
            if (await first.ShowAsync() != ContentDialogResult.Primary || invite == null) return false;

            var user = new TextBox { PlaceholderText = "Username", FontSize = 22, MinWidth = 560 };
            var pass = new PasswordBox { PlaceholderText = "Password", FontSize = 22 };
            var msg = new TextBlock { TextWrapping = TextWrapping.Wrap, FontSize = 16, Text = "Pick a username and password for your account on this server." };
            var form = new StackPanel { Spacing = 10 };
            form.Children.Add(msg);
            form.Children.Add(new TextBlock { FontSize = 13, Opacity = 0.7, Text = "Server: " + invite.Address });
            form.Children.Add(user);
            form.Children.Add(pass);
            var second = new ContentDialog { Title = "Join " + invite.Name, Content = form, PrimaryButtonText = "Join", CloseButtonText = "Cancel" };
            var ok = false;
            second.PrimaryButtonClick += async (s, e) =>
            {
                var defer = e.GetDeferral();
                try
                {
                    var res = await AppSession.Api.InviteSignupAsync(invite.Server, invite.Code, user.Text.Trim(), pass.Password);
                    AppSession.Store.ClearServer();
                    AppSession.Store.SetServer(invite.Server);
                    AppSession.Store.SetLogin(res);
                    ok = true;
                }
                catch (Exception ex)
                {
                    var api = ex as ApiException;
                    msg.Text = api != null && api.Status == 404 ? "This invite is invalid, expired or already used. Ask for a new one."
                        : api != null && api.Status == 409 ? "That username is taken. Pick another."
                        : Friendly.Message(ex);
                    e.Cancel = true;
                }
                finally { defer.Complete(); }
            };
            await second.ShowAsync();
            return ok;
        }
    }
}
