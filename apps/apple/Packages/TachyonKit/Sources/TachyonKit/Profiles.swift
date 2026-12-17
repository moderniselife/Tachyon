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
        guard let e = error as? ApiError else { return error.localizedDescription }
        if e.code == "pin_required" { return "This profile needs its PIN." }
        if isWrongPin(e) { return "That PIN is not correct." }
        // any other refusal: the server's own words
        return e.message.isEmpty ? e.localizedDescription : e.message.prefix(1).uppercased() + e.message.dropFirst()
    }

    /// The server's `wrong_pin` code (older servers: a 403 saying "wrong PIN").
    public static func isWrongPin(_ e: ApiError) -> Bool {
        e.status == 403 && (e.code == "wrong_pin" || e.message.trimmingCharacters(in: .whitespaces).lowercased() == "wrong pin")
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
