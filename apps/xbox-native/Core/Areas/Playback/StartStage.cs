namespace Tachyon.Core.Playback
{
    /// <summary>
    /// Where the start of a play is (GET /sessions/{id}/start). The labels come from the server, so every app says the
    /// same words. No percentage: none of these steps can be measured.
    /// </summary>
    public class StartStage
    {
        public int Stage { get; set; }
        public int Steps { get; set; }
        public string Label { get; set; }
        public bool Ready { get; set; }

        /// <summary>"Step 2 of 3 · Fetching the first part", or null when the server gave nothing usable (the plain spinner stays).</summary>
        public string Line()
        {
            if (Stage < 1 || Stage > Steps || string.IsNullOrWhiteSpace(Label)) return null;
            return "Step " + Stage + " of " + Steps + " · " + Label;
        }
    }
}
