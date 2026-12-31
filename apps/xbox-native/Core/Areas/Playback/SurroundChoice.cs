namespace Tachyon.Core.Playback
{
    /// <summary>
    /// "Keep surround sound" in Settings: Automatic (null), On or Off. Pure decisions, tested in Core; the App reads the
    /// console's audio output (SurroundProbe) and passes what it found.
    /// </summary>
    public static class SurroundChoice
    {
        /// <summary>
        /// True when the audio output takes more than two channels: the mix format has six or more, or a speaker-based
        /// spatial format (Dolby Atmos for home theater or speakers, DTS:X) is active. Headphone formats (Windows Sonic,
        /// Atmos for headphones, DTS Headphone:X) are two speakers at heart, so they are stereo.
        /// </summary>
        public static bool OutputTakesSurround(int mixChannels, bool speakerSpatialFormat) => mixChannels >= 6 || speakerSpatialFormat;

        /// <summary>The person's choice wins; Automatic follows what the output can do.</summary>
        public static bool Keep(bool? setting, bool outputTakesSurround) => setting ?? outputTakesSurround;

        /// <summary>What the Settings row says, the same words in every app.</summary>
        public static string Note(bool? setting, bool outputTakesSurround)
        {
            if (setting == true) return "On: surround sound is sent as it is. Use this with a receiver or soundbar.";
            if (setting == false) return "Off: surround sound is mixed down to stereo, so voices are not quiet on TV speakers.";
            return outputTakesSurround
                ? "Automatic (surround): your TV or receiver supports it, so surround sound is sent as it is."
                : "Automatic (stereo): surround sound is mixed down to stereo, so voices are not quiet on speakers or headphones.";
        }
    }
}
