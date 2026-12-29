using System;
using System.Collections.Generic;
using System.Globalization;
using System.Linq;
using System.Threading.Tasks;

namespace Tachyon.Core
{
    /// <summary>One button of a question: what it says, the value sent (null: nothing sent) and a line under it.</summary>
    public sealed class WhatOption
    {
        public WhatOption(string label, string value, string caption = null)
        {
            Label = label; Value = value; Caption = caption;
        }
        public string Label { get; }
        public string Value { get; }
        public string Caption { get; }
    }

    /// <summary>What the person has answered so far, and the ids from "More like this" and "Not this".</summary>
    public sealed class WhatAnswers
    {
        /// <summary>movie, show or null for either.</summary>
        public string Kind { get; set; }
        public string Mood { get; set; }
        public string Time { get; set; }
        public string Audience { get; set; }
        public List<string> Like { get; } = new List<string>();
        public List<string> Exclude { get; } = new List<string>();

        public WhatAnswers Copy()
        {
            var c = new WhatAnswers { Kind = Kind, Mood = Mood, Time = Time, Audience = Audience };
            c.Like.AddRange(Like);
            c.Exclude.AddRange(Exclude);
            return c;
        }

        /// <summary>The query for GET /what-to-watch; an unanswered question is left out.</summary>
        public List<KeyValuePair<string, string>> Query()
        {
            var q = new List<KeyValuePair<string, string>>();
            void Add(string k, string v) { if (!string.IsNullOrEmpty(v)) q.Add(new KeyValuePair<string, string>(k, v)); }
            Add("kind", Kind);
            Add("mood", Mood);
            Add("time", Time);
            Add("audience", Audience);
            Add("like", string.Join(",", Like));
            Add("exclude", string.Join(",", Exclude));
            return q;
        }

        /// <summary>The query as text (for tests): "kind=movie&amp;mood=cozy".</summary>
        public string QueryText() => string.Join("&", Query().Select(p => p.Key + "=" + p.Value));
    }

    public static class WhatToWatchLogic
    {
        public const string Title = "Not sure what to watch?";
        public const string Subtitle = "Answer a few quick questions and we'll pick something for you.";

        public static readonly IReadOnlyList<WhatOption> Kinds = new[]
        {
            new WhatOption("Film", "movie"),
            new WhatOption("Show", "show"),
            new WhatOption("Either", null),
        };

        public static readonly IReadOnlyList<WhatOption> Moods = new[]
        {
            new WhatOption("Cozy", "cozy"),
            new WhatOption("Feel-good", "feel-good"),
            new WhatOption("Make me laugh", "laugh"),
            new WhatOption("Edge of my seat", "edge"),
            new WhatOption("Mind-bending", "mind-bending"),
            new WhatOption("Date night", "date-night"),
            new WhatOption("Scary", "scary"),
            new WhatOption("Big adventure", "adventure"),
            new WhatOption("Any mood", null),
        };

        public static readonly IReadOnlyList<WhatOption> Audiences = new[]
        {
            new WhatOption("Just me", "solo"),
            new WhatOption("Me and my partner", "partner"),
            new WhatOption("The family, with kids", "family"),
        };

        /// <summary>The time options for what was chosen in step 1 (kind: movie, show or null).</summary>
        public static IReadOnlyList<WhatOption> Times(string kind)
        {
            switch (kind)
            {
                case "movie":
                    return new[] { new WhatOption("Under 90 minutes", "quick"), new WhatOption("A full film", "evening"), new WhatOption("No limit", null) };
                case "show":
                    return new[]
                    {
                        new WhatOption("Short episodes", "quick", "Episodes under 30 minutes"),
                        new WhatOption("Finish by Sunday", "weekend"),
                        new WhatOption("A long one to settle into", "long"),
                        new WhatOption("No limit", null),
                    };
                default:
                    return new[] { new WhatOption("Under 90 minutes", "quick"), new WhatOption("Finish by Sunday", "weekend"), new WhatOption("No limit", null) };
            }
        }

        public static string StepTitle(WhatStep step)
        {
            switch (step)
            {
                case WhatStep.Kind: return "Film or show?";
                case WhatStep.Mood: return "What's the mood?";
                case WhatStep.Time: return "How much time have you got?";
                case WhatStep.Audience: return "Who's watching?";
                default: return "";
            }
        }

        /// <summary>"Something else": the next pick, round to the first after the last.</summary>
        public static int NextOffset(int offset, int count) => count <= 0 ? 0 : (offset + 1) % count;

        /// <summary>The picks behind the big one, up to <paramref name="max"/>, after the big one and wrapping round, never the big one itself.</summary>
        public static List<int> PosterIndexes(int offset, int count, int max = 4)
        {
            var list = new List<int>();
            for (var i = 1; i < count && list.Count < max; i++) list.Add((offset + i) % count);
            return list;
        }

        /// <summary>What to say when answers were set aside; null when none were.</summary>
        public static string LoosenedNote(IList<string> loosened)
        {
            var time = loosened != null && loosened.Contains("time");
            var mood = loosened != null && loosened.Contains("mood");
            if (time && mood) return "Nothing fit that exactly, so I set aside the time and the mood.";
            if (time) return "Nothing fit that exactly, so I set aside the time.";
            if (mood) return "Nothing fit that exactly, so I set aside the mood.";
            return null;
        }

        public const string EmptyMessage = "Nothing in your library fits that yet. Try changing an answer.";
        public const string ErrorMessage = "We couldn't load suggestions. Check your connection and try again.";

        public static string DetailLine(WhatPick p) => string.IsNullOrWhiteSpace(p.Detail) ? p.Meta : p.Detail;
    }

    public enum WhatStep { Kind, Mood, Time, Audience, Results }

    /// <summary>
    /// The screen's state: which question, the answers, the picks and where "Something else" is. Moving between steps
    /// asks nothing; the picks are fetched when the last answer is given, or after "More like this" and "Not this".
    /// </summary>
    public sealed class WhatToWatchVm : Observable
    {
        readonly ApiClient api;
        WhatStep step = WhatStep.Kind;
        WhatAnswers answers = new WhatAnswers();
        WhatToWatchData data;
        WhatToWatchData first;
        bool loading = true;
        string error;
        int offset;
        int version;

        public WhatToWatchVm(ApiClient api) => this.api = api ?? throw new ArgumentNullException(nameof(api));

        public WhatStep Step { get => step; private set => Set(ref step, value); }
        public WhatAnswers Answers => answers;
        public WhatToWatchData Data { get => data; private set => Set(ref data, value); }
        /// <summary>The shelves from the first, answer-free request (shown under the first question).</summary>
        public WhatToWatchData First { get => first; private set => Set(ref first, value); }
        public bool Loading { get => loading; private set => Set(ref loading, value); }
        public string Error { get => error; private set => Set(ref error, value); }
        public int Offset { get => offset; private set => Set(ref offset, value); }

        public int Count => data?.Picks.Count ?? 0;
        public WhatPick Big => Count == 0 ? null : data.Picks[offset % Count];
        public List<WhatPick> Posters => WhatToWatchLogic.PosterIndexes(offset, Count).Select(i => data.Picks[i]).ToList();

        /// <summary>The first look: the shelves for the first question.</summary>
        public async Task StartAsync()
        {
            var mine = ++version;
            Loading = true;
            Error = null;
            try
            {
                var d = await api.WhatToWatchAsync(null);
                if (mine != version) return;
                First = d;
            }
            catch (Exception e)
            {
                if (mine != version) return;
                // the questions still work without the shelves
                if (step == WhatStep.Results) Error = Friendly.Message(e) ?? WhatToWatchLogic.ErrorMessage;
            }
            finally { if (mine == version) Loading = false; }
        }

        public void Choose(WhatStep from, string value)
        {
            switch (from)
            {
                case WhatStep.Kind:
                    answers.Kind = value;
                    answers.Time = null; // the time options belong to the kind
                    Step = WhatStep.Mood;
                    break;
                case WhatStep.Mood: answers.Mood = value; Step = WhatStep.Time; break;
                case WhatStep.Time: answers.Time = value; Step = WhatStep.Audience; break;
                case WhatStep.Audience: answers.Audience = value; _ = ShowResultsAsync(); break;
            }
        }

        /// <summary>"Surprise me": no answers at all.</summary>
        public Task SurpriseAsync()
        {
            answers = new WhatAnswers();
            return ShowResultsAsync();
        }

        Task ShowResultsAsync()
        {
            Step = WhatStep.Results;
            return FetchAsync();
        }

        async Task FetchAsync()
        {
            var mine = ++version;
            Loading = true;
            Error = null;
            try
            {
                var d = await api.WhatToWatchAsync(answers.Copy());
                if (mine != version) return;
                Offset = 0;
                Data = d;
            }
            catch (Exception)
            {
                if (mine != version) return;
                Error = WhatToWatchLogic.ErrorMessage;
            }
            finally { if (mine == version) Loading = false; }
        }

        public Task RetryAsync() => step == WhatStep.Results ? FetchAsync() : StartAsync();

        public void SomethingElse() => Offset = WhatToWatchLogic.NextOffset(offset, Count);

        public Task MoreLikeAsync(string id)
        {
            if (!answers.Like.Contains(id)) answers.Like.Add(id);
            return FetchAsync();
        }

        public Task NotThisAsync(string id)
        {
            if (!answers.Exclude.Contains(id)) answers.Exclude.Add(id);
            return FetchAsync();
        }

        /// <summary>Back one question; false at the first (and from the results it goes to the last question, or the first after "Surprise me").</summary>
        public bool Back()
        {
            switch (step)
            {
                case WhatStep.Mood: Step = WhatStep.Kind; return true;
                case WhatStep.Time: Step = WhatStep.Mood; return true;
                case WhatStep.Audience: Step = WhatStep.Time; return true;
                case WhatStep.Results:
                    version++; // drop an answer still on its way
                    Loading = false;
                    Error = null;
                    Step = answers.Kind == null && answers.Mood == null && answers.Time == null && answers.Audience == null ? WhatStep.Kind : WhatStep.Audience;
                    return true;
                default: return false;
            }
        }

        public void StartOver()
        {
            version++;
            answers = new WhatAnswers();
            Data = null;
            Offset = 0;
            Error = null;
            Loading = false;
            Step = WhatStep.Kind;
        }
    }
}
