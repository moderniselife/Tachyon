// Player screen logic with no UI and no network: clock text, controls auto-hide, scrubbing,
// the notes and banners, and the menu rows. The screen (App/Player/Ui) only draws what these decide.
// Ported from apps/android .../ui/PlayerScreen.kt (Scrubber, menus, banners, ServerRestarting),
// ui/FindSubtitles.kt and data/Logic4.kt (SubtitleLogic), and apps/apple Shared/PlayerSpeed.swift, NextUpView.swift.
using System;
using System.Collections.Generic;
using System.Globalization;
using System.Linq;
using Tachyon.Core.Parties;
using Tachyon.Core.Playback;

namespace Tachyon.Core.PlayerUi
{
    /// <summary>"1:05", "1:02:03": the clock beside the scrubber.</summary>
    public static class PlayerClock
    {
        public static string Format(long ms)
        {
            if (ms < 0) ms = 0;
            var total = ms / 1000;
            var h = total / 3600;
            var m = total % 3600 / 60;
            var s = total % 60;
            return h > 0
                ? h.ToString(CultureInfo.InvariantCulture) + ":" + m.ToString("00", CultureInfo.InvariantCulture) + ":" + s.ToString("00", CultureInfo.InvariantCulture)
                : m.ToString(CultureInfo.InvariantCulture) + ":" + s.ToString("00", CultureInfo.InvariantCulture);
        }
    }

    /// <summary>
    /// The note over a video that just started: what the server skipped to get here, and what it converts and why. The same
    /// conversion is told once, not again at every episode or after every change of track.
    /// </summary>
    public sealed class StartNotes
    {
        string told;

        /// <summary>The text to show, or null for none.</summary>
        public string For(string episode, string conversion)
        {
            var c = string.IsNullOrWhiteSpace(conversion) || conversion == told ? null : conversion;
            if (c != null) told = c;
            var both = string.Join(" ", new[] { episode, c }.Where(t => !string.IsNullOrWhiteSpace(t)));
            return both.Length == 0 ? null : both;
        }
    }

    /// <summary>The speed menu's names ("Normal", "1.5×"); the same words as the Apple player.</summary>
    public static class PlayerSpeed
    {
        public static string Label(double rate)
        {
            if (Math.Abs(rate - 1.0) < 0.001) return "Normal";
            return rate.ToString("0.##", CultureInfo.InvariantCulture) + "×";
        }
    }

    /// <summary>
    /// When the controls show and hide: they appear on any key press, click or mouse move and go away after a few
    /// seconds of nothing while the video plays (never while paused or while a menu is open).
    /// </summary>
    public sealed class ControlsState
    {
        public const long HideAfterMs = 4000;

        long lastPokeMs;

        public bool Visible { get; private set; } = true;

        /// <summary>Something happened: show the controls and restart the countdown.</summary>
        public void Poke(long nowMs) { Visible = true; lastPokeMs = nowMs; }

        public void Hide() { Visible = false; }

        /// <summary>Call every few hundred ms. True when this call hid the controls.</summary>
        public bool Tick(long nowMs, bool playing, bool sheetOpen)
        {
            // paused, or a menu is open: the controls stay, and the countdown starts again from the moment that ends
            if (!playing || sheetOpen) { lastPokeMs = nowMs; return false; }
            if (!Visible || nowMs - lastPokeMs <= HideAfterMs) return false;
            Visible = false;
            return true;
        }
    }

    /// <summary>
    /// A seek that is being aimed with Left/Right on the scrubber: each press moves the target by 10 s (30 s after a
    /// run of presses) and the jump is made when the presses stop for <see cref="CommitDelayMs"/>.
    /// </summary>
    public sealed class ScrubModel
    {
        public const long StepMs = 10_000;
        public const long FastStepMs = 30_000;
        public const int CommitDelayMs = 700;
        public const int FastAfterPresses = 6;

        long sinceMs;
        int presses;

        public long? Pending { get; private set; }

        /// <summary>Moves the target by one step in a direction (-1 or +1); returns where it is aimed now.</summary>
        public long Nudge(int direction, long positionMs, long durationMs, long nowMs)
        {
            if (!Pending.HasValue || nowMs - sinceMs > CommitDelayMs * 2) presses = 0;
            presses++;
            var step = presses >= FastAfterPresses ? FastStepMs : StepMs;
            Pending = PlaybackLogic.Seek(Pending ?? positionMs, direction < 0 ? -step : step, durationMs);
            sinceMs = nowMs;
            return Pending.Value;
        }

        /// <summary>Aim at an exact place (a click or a drag on the bar).</summary>
        public void AimAt(long ms, long nowMs) { Pending = Math.Max(0, ms); sinceMs = nowMs; presses = 0; }

        public bool ShouldCommit(long nowMs) => Pending.HasValue && nowMs - sinceMs >= CommitDelayMs;

        /// <summary>The place to jump to (and forget it); null when nothing was aimed.</summary>
        public long? Commit() { var p = Pending; Pending = null; presses = 0; return p; }

        public void Cancel() { Pending = null; presses = 0; }

        /// <summary>Where the knob shows: the aim while aiming, else the real position (0..1).</summary>
        public double Fraction(long positionMs, long durationMs) => PlaybackLogic.Fraction(Pending ?? positionMs, durationMs);

        /// <summary>A place on the bar (0..1) as a time.</summary>
        public static long FromFraction(double fraction, long durationMs) =>
            durationMs <= 0 ? 0 : (long)(Math.Max(0, Math.Min(1, fraction)) * durationMs);
    }

    /// <summary>The short note over an episode that did not follow on directly ("Episode 6 isn't available, so it was skipped. Now on S1E7.").</summary>
    public static class EpisodeNotes
    {
        /// <summary>A note for moving from one episode to another, or null when it is simply the next one (or not episodes of a show).</summary>
        public static string Between(PlayItem from, PlayItem to)
        {
            if (from == null || to == null) return null;
            if (!from.SeasonNumber.HasValue || !from.EpisodeNumber.HasValue || !to.SeasonNumber.HasValue || !to.EpisodeNumber.HasValue) return null;
            if (string.IsNullOrEmpty(from.ShowId) || from.ShowId != to.ShowId) return null;
            int fs = from.SeasonNumber.Value, fe = from.EpisodeNumber.Value, ts = to.SeasonNumber.Value, te = to.EpisodeNumber.Value;
            var now = "Now on S" + ts.ToString(CultureInfo.InvariantCulture) + "E" + te.ToString(CultureInfo.InvariantCulture) + ".";
            if (fs == ts)
            {
                if (te <= fe + 1) return null;
                var first = fe + 1;
                var last = te - 1;
                return first == last
                    ? "Episode " + first.ToString(CultureInfo.InvariantCulture) + " isn't available, so it was skipped. " + now
                    : "Episodes " + first.ToString(CultureInfo.InvariantCulture) + " to " + last.ToString(CultureInfo.InvariantCulture) + " aren't available, so they were skipped. " + now;
            }
            // a new season starting at its first episode is the normal way on
            if (ts == fs + 1 && te == 1) return null;
            return now;
        }
    }

    /// <summary>The words of the "server is restarting" screen and banner.</summary>
    public enum ServerState { Up, Slow, Down }

    /// <summary>
    /// Telling a restart from a busy server (the same rules as every app). A restart refuses the connection or a proxy in
    /// front answers 502/503/504: Down. Nothing coming back in time: Slow, the server is busy and the player keeps trying.
    /// </summary>
    public static class ServerProbe
    {
        public static ServerState Classify(Exception e)
        {
            var api = e as PlaybackApiException;
            if (api != null) return ClassifyStatus(api.Status);
            if (e is TimeoutException) return ServerState.Slow;
            return ServerState.Down;   // refused, unreachable
        }

        /// <summary>Anything but a proxy's 502/503/504 means Tachyon itself answered.</summary>
        public static ServerState ClassifyStatus(int status) => status == 502 || status == 503 || status == 504 ? ServerState.Down : ServerState.Up;
    }

    public static class RestartText
    {
        public const string Heading = "Tachyon is restarting";
        public const string SlowHeading = "Tachyon is slow to answer";
        public const string LeaveButton = "Leave the player";

        public static string SlowBody(long atMs, string title = null) =>
            "The server is busy right now, so " + (string.IsNullOrWhiteSpace(title) ? "this" : title) +
            " is taking longer than usual. It isn't restarting. We keep trying and carry on by ourselves from " + PlayerClock.Format(atMs) + ".";

        public static string Body(long atMs, string title = null) =>
            "The server is being updated. As soon as it's back, " + (string.IsNullOrWhiteSpace(title) ? "this" : title) +
            " carries on from " + PlayerClock.Format(atMs) + ". No need to do anything.";

        /// <summary>Seconds until the restart the server announced (unix seconds), or 0 when it is due or past.</summary>
        public static long SecondsLeft(long restartAtUnixSeconds, long nowUnixSeconds) => Math.Max(0, restartAtUnixSeconds - nowUnixSeconds);

        public static string Banner(long secondsLeft) =>
            secondsLeft > 0
                ? "Tachyon restarts for an update in " + secondsLeft.ToString(CultureInfo.InvariantCulture) + " s. You'll carry on right where you are."
                : "Tachyon is restarting for an update. You'll carry on right where you are.";
    }

    /// <summary>
    /// Skip intro, Skip credits and Next episode on a TV: the prompt takes the focus by itself (one A or Enter triggers it)
    /// and is the only thing on screen. It never takes the focus from the controls the person already has up, a menu, or
    /// the error and restart screens; it waits until they are gone.
    /// </summary>
    public static class PromptFocus
    {
        public static bool ShowsAlone(bool controlsVisible, bool sheetOpen, bool blocked, bool skipShown, bool nextShown) =>
            !controlsVisible && !sheetOpen && !blocked && (skipShown || nextShown);
    }

    /// <summary>The text on the Up next card.</summary>
    public static class NextUpText
    {
        /// <summary>"Next in 7" while counting down, else what kind of next it is.</summary>
        public static string Heading(int countdown, bool inQueue) =>
            countdown > 0 ? "Next in " + countdown.ToString(CultureInfo.InvariantCulture) : inQueue ? "Up next in queue" : "Next episode";

        /// <summary>"S01 E02  The title".</summary>
        public static string Name(PlayItem next)
        {
            if (next == null) return "";
            var parts = new List<string>();
            if (!string.IsNullOrWhiteSpace(next.Code)) parts.Add(next.Code);
            if (!string.IsNullOrWhiteSpace(next.Title)) parts.Add(next.Title);
            return string.Join("  ", parts);
        }

        public static string PlayButton(bool inQueue) => inQueue ? "Play next" : "Next episode";
    }

    /// <summary>The title lines at the top left of the controls.</summary>
    public static class PlayerHeading
    {
        public static bool IsEpisode(PlayItem t) => t != null && (t.Kind == "episode" || !string.IsNullOrEmpty(t.ShowTitle));

        public static string Heading(PlayItem t)
        {
            if (t == null) return "";
            return IsEpisode(t) ? (string.IsNullOrEmpty(t.ShowTitle) ? t.Title : t.ShowTitle) : t.Title;
        }

        /// <summary>"S01 E02  Episode name" for an episode, else null.</summary>
        public static string Subheading(PlayItem t)
        {
            if (!IsEpisode(t)) return null;
            var parts = new List<string>();
            if (!string.IsNullOrWhiteSpace(t.Code)) parts.Add(t.Code);
            if (!string.IsNullOrWhiteSpace(t.Title) && t.Title != Heading(t)) parts.Add(t.Title);
            return parts.Count == 0 ? null : string.Join("  ", parts);
        }
    }

    /// <summary>The words of the watch-together panel and chip.</summary>
    public static class PartyText
    {
        public const string Idle = "Watch together";

        public static string ChipLabel(Party p)
        {
            if (p == null) return Idle;
            return p.Members != null && p.Members.Count > 1 ? "Together · " + p.Members.Count.ToString(CultureInfo.InvariantCulture) : "Party " + p.Code;
        }

        /// <summary>"Code E A S Y 1 2" for a screen reader.</summary>
        public static string SpokenCode(string code) => "Code " + string.Join(" ", (code ?? "").ToCharArray());

        public static string MemberLine(PartyMember m) =>
            m.Name + (m.You ? " (you)" : "") + (m.Host ? " · started it" : "") + (m.Buffering ? " · loading" : "");

        public static string Invitation(Party p, string link) => "Watch " + (string.IsNullOrEmpty(p.ShowTitle) ? p.Title : p.ShowTitle) + " with me on Tachyon: " + link + " (code " + p.Code + ")";
    }

    /// <summary>One line of a player menu. <see cref="Id"/> says which choice it is (the screen maps it back).</summary>
    public sealed class MenuRow
    {
        public string Id { get; set; } = "";
        public string Label { get; set; } = "";
        public bool Selected { get; set; }
        /// <summary>Choosing it does not close the menu (the subtitle nudges).</summary>
        public bool KeepOpen { get; set; }
        /// <summary>Starts a new section in the list (a small heading above this row).</summary>
        public string Section { get; set; }
    }

    /// <summary>The rows of the menus the engine does not build itself.</summary>
    public static class MenuRows
    {
        public const string SubtitleEarlier = "earlier";
        public const string SubtitleLater = "later";
        public const string SubtitleReset = "reset";
        public const string SubtitleFind = "find";

        /// <summary>Chapter names with their start times; the one playing is marked.</summary>
        public static List<MenuRow> Chapters(IList<Chapter> chapters, long positionMs)
        {
            var now = ChapterLogic.At(chapters, positionMs);
            return chapters.Select((c, i) => new MenuRow
            {
                Id = i.ToString(CultureInfo.InvariantCulture),
                Label = ChapterLogic.Name(c, i) + " · " + PlayerClock.Format(c.StartMs),
                Selected = i == now,
            }).ToList();
        }

        /// <summary>Versions best first (grouped by edition when there is more than one), the one playing marked.</summary>
        public static List<MenuRow> Versions(IList<MediaVersion> versions, string currentFileId)
        {
            var groups = VersionLogic.GroupByEdition(versions);
            var current = currentFileId ?? (VersionLogic.Default(versions) == null ? null : VersionLogic.Default(versions).FileId);
            var rows = new List<MenuRow>();
            foreach (var g in groups)
                foreach (var v in g.Versions)
                    rows.Add(new MenuRow
                    {
                        Id = v.FileId,
                        Label = groups.Count > 1 ? g.Name + ": " + VersionLogic.Text(v) : VersionLogic.Text(v),
                        Selected = v.FileId == current,
                    });
            return rows;
        }

        public static List<MenuRow> Speeds(IEnumerable<double> speeds, double current) =>
            speeds.Select(r => new MenuRow
            {
                Id = r.ToString("0.##", CultureInfo.InvariantCulture),
                Label = PlayerSpeed.Label(r),
                Selected = Math.Abs(r - current) < 0.001,
                Section = null,
            }).ToList();

        /// <summary>The nudge rows under the subtitle choices. Only offered while a text subtitle is on.</summary>
        public static List<MenuRow> TimingRows(int offsetMs)
        {
            var rows = new List<MenuRow>
            {
                new MenuRow { Id = SubtitleEarlier, Label = "Show subtitles earlier (now " + SubtitleTiming.Label(offsetMs) + ")", KeepOpen = true, Section = "Timing" },
                new MenuRow { Id = SubtitleLater, Label = "Show subtitles later", KeepOpen = true },
            };
            if (offsetMs != 0) rows.Add(new MenuRow { Id = SubtitleReset, Label = "Reset subtitle timing", KeepOpen = true });
            return rows;
        }
    }

    /// <summary>"Find subtitles": OpenSubtitles results, same rules as web/src/lib/subtitles.ts and Android's SubtitleLogic.</summary>
    public static class SubtitleFinderLogic
    {
        public static readonly KeyValuePair<string, string>[] Languages =
        {
            new KeyValuePair<string, string>("en", "English"), new KeyValuePair<string, string>("es", "Spanish"),
            new KeyValuePair<string, string>("fr", "French"), new KeyValuePair<string, string>("de", "German"),
            new KeyValuePair<string, string>("it", "Italian"), new KeyValuePair<string, string>("pt", "Portuguese"),
            new KeyValuePair<string, string>("nl", "Dutch"), new KeyValuePair<string, string>("sv", "Swedish"),
            new KeyValuePair<string, string>("ru", "Russian"), new KeyValuePair<string, string>("ja", "Japanese"),
            new KeyValuePair<string, string>("ko", "Korean"), new KeyValuePair<string, string>("zh", "Chinese"),
        };

        /// <summary>The language to search first: the profile's own, else the device's, else English.</summary>
        public static string DefaultLanguage(string preferred, string deviceLanguage)
        {
            var p = (preferred ?? "").Trim().ToLowerInvariant();
            if (p.Length > 0) return p;
            var d = (deviceLanguage ?? "").Trim().ToLowerInvariant();
            var cut = d.IndexOfAny(new[] { '-', '_' });
            if (cut >= 0) d = d.Substring(0, cut);
            return d.Length >= 2 && d.Length <= 3 ? d : "en";
        }

        /// <summary>The language list, with code first when it is not one of the usual ones.</summary>
        public static List<KeyValuePair<string, string>> Options(string code)
        {
            var list = Languages.ToList();
            if (!list.Any(l => l.Key == code)) list.Insert(0, new KeyValuePair<string, string>(code, (code ?? "").ToUpperInvariant()));
            return list;
        }

        public static string LanguageName(string code)
        {
            var hit = Languages.FirstOrDefault(l => l.Key == code);
            return hit.Key != null ? hit.Value : (code ?? "").ToUpperInvariant();
        }

        public static List<string> Badges(SubtitleHit h)
        {
            var list = new List<string>();
            if (h.Trusted) list.Add("Trusted uploader");
            if (h.HearingImpaired) list.Add("Hearing impaired");
            if (h.MachineTranslated) list.Add("Machine translated");
            if (h.AiTranslated) list.Add("AI translated");
            return list;
        }

        public static string Title(SubtitleHit h) => string.IsNullOrWhiteSpace(h.Release) ? "Unnamed release" : h.Release.Trim();

        /// <summary>"1 download", "12,400 downloads", with the frame rate when the uploader gave one.</summary>
        public static string Meta(SubtitleHit h)
        {
            var count = h.Downloads.ToString("N0", CultureInfo.InvariantCulture) + " download" + (h.Downloads == 1 ? "" : "s");
            if (!h.Fps.HasValue || h.Fps.Value <= 0) return count;
            return count + " · " + Math.Round(h.Fps.Value, 3).ToString("0.###", CultureInfo.InvariantCulture) + " fps";
        }

        public static bool IsOpenSubtitlesTrack(SubtitleTrack t) => t.Index >= 2000 && (t.Title ?? "").StartsWith("OS ", StringComparison.Ordinal);

        /// <summary>The track a download added: an OpenSubtitles track that was not there before (the newest, if several).</summary>
        public static SubtitleTrack PickDownloaded(IEnumerable<int> before, IEnumerable<SubtitleTrack> after)
        {
            var known = new HashSet<int>(before);
            return after.Where(t => IsOpenSubtitlesTrack(t) && !known.Contains(t.Index)).LastOrDefault();
        }

        public static string ErrorMessage(Exception e)
        {
            var api = e as PlaybackApiException;
            if (api != null && api.Status == 503) return string.IsNullOrWhiteSpace(api.Message) ? "The daily OpenSubtitles download limit is used up. Try again tomorrow." : api.Message;
            if (api != null && api.Status == 404) return "Subtitle search is not set up on this server.";
            return e == null || string.IsNullOrWhiteSpace(e.Message) ? "Something went wrong." : e.Message;
        }
    }
}
