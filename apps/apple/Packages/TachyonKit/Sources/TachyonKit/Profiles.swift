import Foundation

/// Digits typed on the profile PIN pad: 4 to 8 digits.
public struct PinEntry: Equatable, Sendable {
    public static let minLength = 4
    public static let maxLength = 8

    public private(set) var digits = ""

    public init() {}

    public var count: Int { digits.count }
    public var canSubmit: Bool { count >= Self.minLength }

    /// Returns false when the character is not a digit or the PIN is already full.
    @discardableResult
    public mutating func append(_ ch: Character) -> Bool {
        guard ch.isASCII, ch.isNumber, digits.count < Self.maxLength else { return false }
        digits.append(ch)
        return true
    }

    public mutating func deleteLast() {
        if !digits.isEmpty { digits.removeLast() }
    }

    public mutating func clear() { digits = "" }

    public static func isValid(_ pin: String) -> Bool {
        (minLength...maxLength).contains(pin.count) && pin.allSatisfy { $0.isASCII && $0.isNumber }
    }

    /// A readable message for a failed profile switch.
    public static func message(for error: Error) -> String {
        if let e = error as? ApiError, e.status == 403 { return "That PIN is not correct." }
        return error.localizedDescription
    }
}

public enum ProfileStart {
    /// The profile the app opens in without asking: the account's default, when it can open
    /// without a PIN (or this device's session is already bound to it).
    public static func profile(in profiles: [Profile], boundProfileId: String?) -> Profile? {
        profiles.first { $0.isDefault == true && ProfileUnlocker.canAutoSelect($0, boundProfileId: boundProfileId) }
    }
}

public enum ProfileUnlocker {
    /// Storage key that remembers which profile the stored token is bound to.
    public static func boundKey(server: String) -> String { server + "|profile" }

    /// A saved profile may be selected without asking for its PIN again only when the stored token is bound to it.
    public static func canAutoSelect(_ profile: Profile, boundProfileId: String?) -> Bool {
        !profile.needsPin || boundProfileId == profile.id
    }

    /// `POST /auth/profile`: the returned token is bound to the profile. It replaces the token in the
    /// store (Keychain in the app) and on the client.
    @discardableResult
    public static func unlock(
        client: TachyonClient,
        tokens: TokenStore,
        server: String,
        profile: Profile,
        pin: String?
    ) async throws -> LoginResponse {
        let resp = try await client.selectProfile(id: profile.id, pin: pin)
        tokens.setToken(resp.token, for: server)
        tokens.setToken(profile.id, for: boundKey(server: server))
        client.token = resp.token
        client.profileId = profile.id
        return resp
    }
}
