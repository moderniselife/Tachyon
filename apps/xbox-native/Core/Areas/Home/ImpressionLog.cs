using System;
using System.Collections.Generic;
using System.Linq;
using Newtonsoft.Json.Linq;

namespace Tachyon.Core
{
    /// <summary>
    /// What the rows showed and what happened (POST /events/impressions): each title card at least half on
    /// screen, for how long, how long it held focus, where it sat in its row, and whether it was opened. Ranking
    /// learns from it on the server. Gathered here and sent in batches. Ported from Android's data/Impressions.kt
    /// and ImpressionTracking.kt.
    /// </summary>
    public sealed class ImpressionLog
    {
        public static readonly ImpressionLog Shared = new ImpressionLog();

        sealed class Item
        {
            public string TitleId, Surface;
            public int Slot;
            public long VisibleMs, FocusMs;
            public bool Opened;
        }

        readonly object gate = new object();
        readonly Dictionary<string, Item> pending = new Dictionary<string, Item>();
        readonly List<string> order = new List<string>();

        /// <summary>The title a card stands for in recommendations: an episode counts as its show.</summary>
        public static string ImpressionId(TitleCard card) => card.IsEpisode ? (card.ShowId ?? card.Id) : card.Id;

        public void Record(string titleId, string surface, int slot, long visibleMs = 0, long focusMs = 0, bool opened = false)
        {
            if (visibleMs < 1000 && focusMs <= 0 && !opened) return;
            lock (gate)
            {
                var key = surface + "|" + titleId;
                if (!pending.TryGetValue(key, out var it))
                {
                    it = new Item { TitleId = titleId, Surface = surface, Slot = slot };
                    pending[key] = it;
                    order.Add(key);
                }
                it.Slot = Math.Min(it.Slot, slot);
                it.VisibleMs = Math.Min(60000, it.VisibleMs + visibleMs);
                it.FocusMs = Math.Min(60000, it.FocusMs + focusMs);
                it.Opened = it.Opened || opened;
            }
        }

        public void RecordOpened(TitleCard card, string surface, int slot)
        {
            if (surface != null) Record(ImpressionId(card), surface, slot, opened: true);
        }

        public int Count { get { lock (gate) return pending.Count; } }

        /// <summary>The batch to send (at most 300), or null when there is nothing; what it returns is no longer pending.</summary>
        public string Take()
        {
            lock (gate)
            {
                if (pending.Count == 0) return null;
                var keys = order.Take(300).ToList();
                var items = new JArray();
                foreach (var key in keys)
                {
                    var i = pending[key];
                    items.Add(new JObject
                    {
                        ["titleId"] = i.TitleId, ["surface"] = i.Surface, ["slot"] = i.Slot,
                        ["visibleMs"] = i.VisibleMs, ["focusMs"] = i.FocusMs, ["opened"] = i.Opened,
                    });
                    pending.Remove(key);
                }
                order.RemoveRange(0, keys.Count);
                return new JObject { ["items"] = items }.ToString(Newtonsoft.Json.Formatting.None);
            }
        }
    }

    /// <summary>Times one card: how long it was at least half on screen and how long it held focus (Seen in ImpressionTracking.kt).</summary>
    public sealed class ImpressionTimer
    {
        readonly Func<long> clock;
        long visibleSince, focusSince, visibleMs, focusMs;

        /// <param name="clock">Milliseconds that only go forward (Environment.TickCount64-like).</param>
        public ImpressionTimer(Func<long> clock)
        {
            this.clock = clock;
        }

        public long VisibleMs => visibleMs;
        public long FocusMs => focusMs;

        /// <summary>Tell it whether at least half the card is on screen now.</summary>
        public void SetVisible(bool half)
        {
            var now = clock();
            if (half && visibleSince == 0) visibleSince = Math.Max(1, now);
            else if (!half && visibleSince > 0) { visibleMs += now - visibleSince; visibleSince = 0; }
        }

        public void SetFocused(bool focused)
        {
            var now = clock();
            if (focused && focusSince == 0) focusSince = Math.Max(1, now);
            else if (!focused && focusSince > 0) { focusMs += now - focusSince; focusSince = 0; }
        }

        /// <summary>Closes whatever is still open and returns the totals; the timer starts again from zero.</summary>
        public void Finish(out long visible, out long focus)
        {
            SetVisible(false);
            SetFocused(false);
            visible = visibleMs; focus = focusMs;
            visibleMs = 0; focusMs = 0;
        }

        /// <summary>The share of a card (width x height) inside the viewport that makes it count as seen.</summary>
        public static bool IsHalfVisible(double cardWidth, double cardHeight, double visibleWidth, double visibleHeight)
            => cardWidth > 0 && cardHeight > 0 && visibleWidth * visibleHeight >= cardWidth * cardHeight / 2;
    }
}
