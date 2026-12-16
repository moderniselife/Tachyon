// Watch together, inside the player: start a party, or see its code and who is here, copy the link, leave.
// Ported from apps/android .../ui/PlayerScreen.kt (PartyPanel). UNVERIFIED locally: UWP builds only in CI.
using System;
using System.Threading.Tasks;
using Tachyon.Core.Parties;
using Tachyon.Core.PlayerUi;
using Windows.ApplicationModel.DataTransfer;
using Windows.UI.Xaml;
using Windows.UI.Xaml.Controls;

namespace Tachyon.XboxNative.Player.Controls
{
    public sealed class PartyPanel
    {
        readonly Func<Task<string>> start;
        readonly Action leave;
        readonly Func<Party, string> linkFor;
        readonly StackPanel body = new StackPanel { Spacing = 16 };
        readonly TextBlock note = Kit.Text("", 24, "Ink2Brush");
        PlayerSheet sheet;
        Party party;
        bool busy;

        PartyPanel(Party party, Func<Task<string>> start, Action leave, Func<Party, string> linkFor)
        {
            this.party = party; this.start = start; this.leave = leave; this.linkFor = linkFor;
            note.TextWrapping = TextWrapping.Wrap;
            note.TextTrimming = TextTrimming.None;
            Build();
        }

        /// <summary>
        /// Opens the panel. <paramref name="start"/> creates the party and returns null, or a plain sentence when it could not;
        /// <paramref name="leave"/> leaves it; <paramref name="linkFor"/> gives the invite link. Call <see cref="Update"/> when the party changes.
        /// </summary>
        public static PartyPanel Show(Party current, Func<Task<string>> start, Action leave, Func<Party, string> linkFor, Action closed)
        {
            var p = new PartyPanel(current, start, leave, linkFor);
            p.sheet = PlayerSheet.Show("Watch together", p.body, 640, null, closed);
            return p;
        }

        public void Update(Party p)
        {
            party = p;
            Build();
            if (sheet != null) { var first = Windows.UI.Xaml.Input.FocusManager.FindFirstFocusableElement(body) as Control; if (first != null) first.Focus(FocusState.Programmatic); }
        }

        public void Close() { if (sheet != null) sheet.Close(); }

        void Build()
        {
            body.Children.Clear();
            if (party == null)
            {
                var intro = Kit.Text("Start a watch party and send the link to friends on this server. Play, pause and skipping stay in step for everyone.", 24, "Ink2Brush");
                intro.TextWrapping = TextWrapping.Wrap; intro.TextTrimming = TextTrimming.None;
                body.Children.Add(intro);
                body.Children.Add(note);
                var go = Kit.Primary(busy ? "Starting…" : "Start a watch party");
                go.Click += async (s, e) =>
                {
                    if (busy) return;
                    busy = true; note.Text = ""; Build();
                    var error = await start();
                    busy = false;
                    if (error != null) { note.Text = error; Build(); }
                };
                body.Children.Add(go);
                body.Children.Add(CloseButton());
                return;
            }
            var code = Kit.Text(party.Code, 64, "InkBrush", true);
            code.CharacterSpacing = 300;
            Windows.UI.Xaml.Automation.AutomationProperties.SetName(code, PartyText.SpokenCode(party.Code));
            body.Children.Add(code);
            var how = Kit.Text("Friends open the link, or choose Join a watch party (in Browse) and type the code.", 24, "Ink2Brush");
            how.TextWrapping = TextWrapping.Wrap; how.TextTrimming = TextTrimming.None;
            body.Children.Add(how);
            foreach (var m in party.Members)
            {
                var line = Kit.Text(PartyText.MemberLine(m), 24);
                body.Children.Add(new Border { Background = Kit.Brush("SurfaceBrush"), CornerRadius = new CornerRadius(14), Padding = new Thickness(18, 10, 18, 10), Child = line });
            }
            body.Children.Add(note);
            var copy = Kit.Primary("Copy invite link");
            copy.Click += (s, e) =>
            {
                try
                {
                    var data = new DataPackage();
                    data.SetText(PartyText.Invitation(party, linkFor(party)));
                    Clipboard.SetContent(data);
                    note.Text = "Link copied.";
                }
                catch (Exception) { note.Text = "Could not copy. The code is " + party.Code + "."; }
            };
            var leaveButton = Kit.Button("Leave");
            leaveButton.Click += (s, e) => { leave(); Close(); };
            var row = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 12 };
            row.Children.Add(copy);
            row.Children.Add(leaveButton);
            row.Children.Add(CloseButton());
            body.Children.Add(row);
        }

        Button CloseButton()
        {
            var b = Kit.Button("Close");
            b.Click += (s, e) => Close();
            return b;
        }
    }
}
