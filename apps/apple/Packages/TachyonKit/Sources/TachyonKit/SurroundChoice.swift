import Foundation
#if os(iOS) || os(tvOS)
import AVFAudio
#endif

/// What the current audio output can take. iPhone, iPad and Apple TV ask `AVAudioSession`, whose
/// `maximumOutputNumberOfChannels` is 2 for the speaker, headphones, AirPods, AirPlay and HomePods, and 6 or 8 when the
/// Apple TV's audio format (Settings > Video and Audio > Audio Format) and the TV or receiver on HDMI take surround.
/// Anywhere else (the Mac, the watch) nothing is read: stereo, the safe answer.
public enum AudioOutput {
    public static func maximumChannels() -> Int {
        #if os(iOS) || os(tvOS)
        return AVAudioSession.sharedInstance().maximumOutputNumberOfChannels
        #else
        return 2
        #endif
    }
}

/// "Keep surround sound" in Settings: Automatic (nil), On or Off. Pure, so it is tested.
public enum SurroundChoice {
    /// Six or more channels is 5.1 or better: a receiver or a TV set up for surround.
    public static func outputTakesSurround(channels: Int) -> Bool { channels >= 6 }

    /// The person's choice wins; Automatic follows what the output can do.
    public static func keep(setting: Bool?, outputChannels: Int) -> Bool {
        setting ?? outputTakesSurround(channels: outputChannels)
    }

    /// What the Settings row says, the same words in every app.
    public static func note(setting: Bool?, outputChannels: Int) -> String {
        switch setting {
        case true?: return "On: surround sound is sent as it is. Use this with a receiver or soundbar."
        case false?: return "Off: surround sound is mixed down to stereo, so voices are not quiet on TV speakers."
        case nil:
            return outputTakesSurround(channels: outputChannels)
                ? "Automatic (surround): your TV or receiver supports it, so surround sound is sent as it is."
                : "Automatic (stereo): surround sound is mixed down to stereo, so voices are not quiet on speakers or headphones."
        }
    }
}
