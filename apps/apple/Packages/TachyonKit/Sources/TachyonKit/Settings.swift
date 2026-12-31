import Foundation
#if os(iOS) || os(tvOS)
import AVFAudio
#endif

public enum Accent: String, CaseIterable, Identifiable, Sendable {
    case periwinkle = "#7C9CFF"
    case teal = "#5EEAD4"
    case amber = "#F0B35A"
    case pink = "#F472B6"

    public var id: String { rawValue }
    public var hex: String { rawValue }
    public var name: String {
        switch self {
        case .periwinkle: return "Periwinkle"
        case .teal: return "Teal"
        case .amber: return "Amber"
        case .pink: return "Pink"
        }
    }

    public static func from(hex: String?) -> Accent {
        guard let hex, let a = Accent(rawValue: hex.uppercased()) else { return .periwinkle }
        return a
    }
}

/// Non-secret preferences. The token lives in the Keychain.
public final class AppSettings: @unchecked Sendable {
    private let defaults: UserDefaults

    public init(defaults: UserDefaults = .standard) {
        self.defaults = defaults
    }

    /// The server in use. Setting one also puts it on `knownServers`.
    public var serverURL: String? {
        get { defaults.string(forKey: "tachyon.server") }
        set {
            defaults.set(newValue, forKey: "tachyon.server")
            if let newValue, !newValue.isEmpty { rememberServer(newValue) }
        }
    }

    public var profileId: String? {
        get { defaults.string(forKey: "tachyon.profile") }
        set { defaults.set(newValue, forKey: "tachyon.profile") }
    }

    /// Every server this device knows, in the order they were added. Each keeps its own sign-in in the Keychain
    /// (keyed by address), so switching needs no new login. A device from before the list existed has just the one
    /// in `serverURL`, which is included here with nothing to migrate by hand.
    public var knownServers: [String] {
        var list = defaults.stringArray(forKey: "tachyon.servers") ?? []
        if let cur = defaults.string(forKey: "tachyon.server"), !cur.isEmpty, !list.contains(cur) { list.append(cur) }
        return list
    }

    public func rememberServer(_ url: String) {
        let stored = defaults.stringArray(forKey: "tachyon.servers") ?? []
        if stored.contains(url) { return }
        // `knownServers` already holds the one in use (and the one from before the list), so this keeps all of them
        var list = knownServers
        if !list.contains(url) { list.append(url) }
        defaults.set(list, forKey: "tachyon.servers")
    }

    public func forgetServer(_ url: String) {
        defaults.set(knownServers.filter { $0 != url }, forKey: "tachyon.servers")
        defaults.removeObject(forKey: "tachyon.profile." + url)
        if defaults.string(forKey: "tachyon.server") == url { defaults.removeObject(forKey: "tachyon.server") }
    }

    /// The profile last used on a server, so switching back opens the same one.
    public func profileId(for server: String) -> String? { defaults.string(forKey: "tachyon.profile." + server) }
    public func setProfileId(_ id: String?, for server: String) { defaults.set(id, forKey: "tachyon.profile." + server) }

    public var accent: Accent {
        get { Accent.from(hex: defaults.string(forKey: "tachyon.accent")) }
        set { defaults.set(newValue.hex, forKey: "tachyon.accent") }
    }

    /// Turn loud titles down to a common level (`PlaySession.loudness`). On unless switched off.
    public var evenOutVolume: Bool {
        get { defaults.object(forKey: "tachyon.evenOutVolume") as? Bool ?? true }
        set { defaults.set(newValue, forKey: "tachyon.evenOutVolume") }
    }

    /// Keep 5.1 surround as it is: nil is Automatic (the default: surround when the audio output takes it, see
    /// `SurroundChoice`), true is On, false is Off (the server mixes it down to stereo with the voices at full level,
    /// which is what TV speakers and headphones need). A saved On or Off always wins.
    public var keepSurround: Bool? {
        get { defaults.object(forKey: "tachyon.keepSurround") as? Bool }
        set {
            if let newValue { defaults.set(newValue, forKey: "tachyon.keepSurround") }
            else { defaults.removeObject(forKey: "tachyon.keepSurround") }
        }
    }

    /// The channel limit to send with a play request (`PlayProfile.maxAudioChannels`): 2, or nil when surround is kept.
    /// Read at every play, so a changed audio output (an HDMI receiver, AirPods) is noticed.
    public static func preferredAudioChannels(defaults: UserDefaults = .standard, outputChannels: Int = AudioOutput.maximumChannels()) -> Int? {
        SurroundChoice.keep(setting: defaults.object(forKey: "tachyon.keepSurround") as? Bool, outputChannels: outputChannels) ? nil : 2
    }

    /// Show "Who's watching?" each time the app starts (as Plex does). On unless switched off.
    public var askProfileOnLaunch: Bool {
        get { defaults.object(forKey: "tachyon.askProfileOnLaunch") as? Bool ?? true }
        set { defaults.set(newValue, forKey: "tachyon.askProfileOnLaunch") }
    }

    /// Show the AirPlay button in the iPhone and iPad player. On unless switched off.
    public var showCastButton: Bool {
        get { defaults.object(forKey: "tachyon.showCast") as? Bool ?? true }
        set { defaults.set(newValue, forKey: "tachyon.showCast") }
    }

    /// Download over Wi-Fi only (`allowsCellularAccess` off for downloads). On unless switched off.
    public var downloadWifiOnly: Bool {
        get { defaults.object(forKey: "tachyon.downloadWifiOnly") as? Bool ?? true }
        set { defaults.set(newValue, forKey: "tachyon.downloadWifiOnly") }
    }
}
