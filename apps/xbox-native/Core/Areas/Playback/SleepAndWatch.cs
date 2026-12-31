// The sleep timer and "Are you still watching?": no UI, no network. The same choices, numbers and words are in every
// app (apps/android .../util/SleepAndWatch.kt, web/src/lib/sleepAndWatch.ts, apps/apple .../SleepAndWatch.swift).
using System;
using System.Collections.Generic;

namespace Tachyon.Core.Playback
{
    /// <summary>What a person can pick for the player's sleep timer.</summary>
    public enum SleepChoice { Off, EndOfItem, Min15, Min30, Min45, Min60, Min90 }

    public static class SleepChoices
    {
        public static readonly SleepChoice[] All = { SleepChoice.Off, SleepChoice.EndOfItem, SleepChoice.Min15, SleepChoice.Min30, SleepChoice.Min45, SleepChoice.Min60, SleepChoice.Min90 };

        public static int Minutes(SleepChoice c)
        {
            switch (c)
            {
                case SleepChoice.Min15: return 15;
                case SleepChoice.Min30: return 30;
                case SleepChoice.Min45: return 45;
                case SleepChoice.Min60: return 60;
                case SleepChoice.Min90: return 90;
                default: return 0;
            }
        }

        public static string Label(SleepChoice c, bool film = false)
        {
            switch (c)
            {
                case SleepChoice.Off: return "Off";
                case SleepChoice.EndOfItem: return film ? "When it ends" : "After this episode";
                default: return Minutes(c) + " minutes";
            }
        }

        public const string Ended = "Sleep timer ended. Playback paused.";
        public const string NoAnswer = "Nobody answered, so playback was stopped.";
    }

    /// <summary>
    /// The sleep timer of one play (dropped when the player is left). "After this episode" fires when the current episode or
    /// film ends; minutes fire that long after they were picked, whatever is playing.
    /// </summary>
    public sealed class SleepTimer
    {
        readonly Func<long> nowMs;
        long setAt;
        public SleepChoice Choice { get; private set; }

        public SleepTimer(Func<long> nowMs) { this.nowMs = nowMs; }

        public void Set(SleepChoice c) { Choice = c; setAt = nowMs(); }
        public void Clear() { Choice = SleepChoice.Off; }

        /// <summary>A timed choice has run out.</summary>
        public bool Due { get { var m = SleepChoices.Minutes(Choice); return m > 0 && nowMs() - setAt >= m * 60000L; } }

        /// <summary>The episode or film just ended: "After this episode" and a spent timer both mean stop here.</summary>
        public bool StopsAtEnd { get { return Choice == SleepChoice.EndOfItem || Due; } }

        public int? MinutesLeft
        {
            get
            {
                var m = SleepChoices.Minutes(Choice);
                if (m <= 0) return null;
                var left = m * 60000L - (nowMs() - setAt);
                return (int)Math.Max(0, (left + 59999) / 60000);
            }
        }

        public string Label
        {
            get
            {
                if (Choice == SleepChoice.Off) return null;
                if (Choice == SleepChoice.EndOfItem) return "Sleep: end of episode";
                return "Sleep: " + MinutesLeft + " min";
            }
        }
    }

    /// <summary>
    /// "Are you still watching?": counts episodes that started by themselves in a row. Any press or touch in the player starts
    /// the count again. After <see cref="Limit"/> of them the next one waits for an answer instead of starting.
    /// </summary>
    public sealed class StillWatching
    {
        public const int Default = 3;
        public static readonly int[] Choices = { 2, 3, 4, 5, 6, 8, 10, 12 };
        /// <summary>Seconds to wait for an answer.</summary>
        public const int AnswerSeconds = 60;

        public static int Valid(int n) { return Array.IndexOf(Choices, n) >= 0 ? n : Default; }

        public bool Enabled { get; set; } = true;
        public int Limit { get; set; } = Default;
        public int Autoplayed { get; private set; }

        public void Interact() { Autoplayed = 0; }
        public bool ShouldAsk { get { return Enabled && Autoplayed >= Math.Max(1, Limit); } }
        public void AutoplayStarted() { Autoplayed++; }
    }
}
