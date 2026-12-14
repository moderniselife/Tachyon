import Foundation

/// Settings -> Profiles: PIN and rating limit (`PUT /profiles/{id}/pin`, `PUT /profiles/{id}/rating`).
extension TachyonClient {
    /// `pin` and `currentPin` ride in the body; a nil `pin` is written as an explicit `null`, which clears it.
    struct PinBody: Encodable {
        let pin: String?
        let currentPin: String?

        private enum Keys: String, CodingKey { case pin, currentPin }

        func encode(to encoder: Encoder) throws {
            var c = encoder.container(keyedBy: Keys.self)
            try c.encode(pin, forKey: .pin)
            if let currentPin, !currentPin.isEmpty { try c.encode(currentPin, forKey: .currentPin) }
        }
    }

    struct RatingBody: Encodable {
        let maxRating: String?

        private enum Keys: String, CodingKey { case maxRating }

        func encode(to encoder: Encoder) throws {
            var c = encoder.container(keyedBy: Keys.self)
            try c.encode(maxRating, forKey: .maxRating)
        }
    }

    /// 4 to 8 digits. Changing or clearing an existing PIN needs `currentPin`, unless the caller is an
    /// admin on an unrestricted profile. A limited profile gets 403.
    public func setPin(profileId: String, pin: String?, currentPin: String? = nil) async throws {
        try await send("PUT", "/profiles/\(Self.segment(profileId))/pin", body: try JSONEncoder().encode(PinBody(pin: pin, currentPin: currentPin)))
    }

    /// `maxRating` nil removes the limit. Only from an unrestricted profile (403 otherwise).
    public func setRating(profileId: String, maxRating: String?) async throws {
        try await send("PUT", "/profiles/\(Self.segment(profileId))/rating", body: try JSONEncoder().encode(RatingBody(maxRating: maxRating)))
    }
}

public enum ProfileAdmin {
    /// Ratings offered in the picker, most permissive first; nil (no limit) is offered separately.
    public static let ratings = ["G", "PG", "PG-13", "R"]

    /// Who a new profile is for, most open first: (rating limit, name, what it allows).
    public static let audiences: [(rating: String?, label: String, hint: String)] = [
        (nil, "Everyone", "No limit"),
        ("PG-13", "Older kids", "PG-13 and under"),
        ("PG", "Kids", "PG and under"),
        ("G", "Little kids", "G only"),
    ]

    /// 403 means the profile is not allowed to do this: the server's own message is shown as is.
    public static func message(for error: Error) -> String {
        if let e = error as? ApiError, e.status == 403, !e.message.isEmpty { return e.message }
        return error.localizedDescription
    }

    public static func ratingText(_ r: String?) -> String { r ?? "No limit" }

    public static func ratingSuccess(profile: String, rating: String?) -> String {
        rating.map { "\(profile) is limited to \($0)" } ?? "No rating limit for \(profile)"
    }
}

/// The keypad steps for setting, changing or removing a profile PIN. Pure value type: the view feeds it
/// digits, sends the `Request` it returns and reports a failure with `fail`.
public struct PinChange: Equatable, Sendable {
    public enum Action: Equatable, Sendable { case set, change, remove }
    public enum Step: Equatable, Sendable { case current, new, confirm }

    /// What to send to `PUT /profiles/{id}/pin`: `pin` nil clears it.
    public struct Request: Equatable, Sendable {
        public let pin: String?
        public let currentPin: String?

        public init(pin: String?, currentPin: String?) {
            self.pin = pin
            self.currentPin = currentPin
        }
    }

    public let action: Action
    public let hasPin: Bool
    public private(set) var step: Step
    public private(set) var entry = PinEntry()
    public private(set) var error: String?
    private var askCurrent: Bool
    private var currentPin: String?
    private var newPin = ""

    /// `skipCurrent` is true for an admin on an unrestricted profile, who need not give the current PIN;
    /// if the server asks for it anyway the current-PIN step comes back.
    public init(action: Action, hasPin: Bool, skipCurrent: Bool) {
        self.action = action
        self.hasPin = hasPin
        askCurrent = hasPin && !skipCurrent
        step = askCurrent ? .current : .new
    }

    /// Removing a PIN without needing the current one is a single request, no keypad.
    public var immediateRequest: Request? {
        action == .remove && !askCurrent ? Request(pin: nil, currentPin: nil) : nil
    }

    public var prompt: String {
        switch step {
        case .current: return "Current PIN"
        case .new: return "New PIN"
        case .confirm: return "Repeat the new PIN"
        }
    }

    /// The label of the OK key.
    public var confirmLabel: String { step == .confirm || (step == .current && action == .remove) ? "Save" : "Next" }

    public mutating func append(_ ch: Character) {
        if entry.append(ch) { error = nil }
    }

    public mutating func deleteLast() {
        entry.deleteLast()
        error = nil
    }

    /// The OK key: moves to the next step; returns the request on the last one.
    public mutating func submit() -> Request? {
        guard entry.canSubmit else { return nil }
        switch step {
        case .current:
            currentPin = entry.digits
            entry.clear()
            error = nil
            if action == .remove { return Request(pin: nil, currentPin: currentPin) }
            step = .new
            return nil
        case .new:
            newPin = entry.digits
            entry.clear()
            error = nil
            step = .confirm
            return nil
        case .confirm:
            if entry.digits != newPin {
                entry.clear()
                newPin = ""
                step = .new
                error = "The PINs did not match, try again"
                return nil
            }
            return Request(pin: newPin, currentPin: currentPin)
        }
    }

    /// The request failed: show the server's message and start the keypad over.
    public mutating func fail(_ failure: Error) {
        if let e = failure as? ApiError, e.status == 403, hasPin, currentPin == nil, !askCurrent {
            askCurrent = true // not allowed to skip the current PIN after all
        }
        entry.clear()
        newPin = ""
        currentPin = nil
        step = askCurrent ? .current : .new
        error = ProfileAdmin.message(for: failure)
    }

    public func success(profile: String) -> String {
        switch action {
        case .set: return "PIN set for \(profile)"
        case .change: return "PIN changed for \(profile)"
        case .remove: return "PIN removed for \(profile)"
        }
    }
}
