import Foundation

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

    public var serverURL: String? {
        get { defaults.string(forKey: "tachyon.server") }
        set { defaults.set(newValue, forKey: "tachyon.server") }
    }

    public var profileId: String? {
        get { defaults.string(forKey: "tachyon.profile") }
        set { defaults.set(newValue, forKey: "tachyon.profile") }
    }

    public var accent: Accent {
        get { Accent.from(hex: defaults.string(forKey: "tachyon.accent")) }
        set { defaults.set(newValue.hex, forKey: "tachyon.accent") }
    }

    /// Turn loud titles down to a common level (`PlaySession.loudness`). On unless switched off.
    public var evenOutVolume: Bool {
        get { defaults.object(forKey: "tachyon.evenOutVolume") as? Bool ?? true }
        set { defaults.set(newValue, forKey: "tachyon.evenOutVolume") }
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
