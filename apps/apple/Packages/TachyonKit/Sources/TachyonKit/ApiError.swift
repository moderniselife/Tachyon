import Foundation

public struct ApiError: Error, LocalizedError, Equatable, Sendable {
    public let status: Int
    public let code: String
    public let message: String
    /// Names the server offers to pick from (`error.data.profiles`), e.g. the Netflix profiles in
    /// a watch-history file (code `choose_profile`).
    public let choices: [String]

    public init(status: Int, code: String, message: String, choices: [String] = []) {
        self.status = status
        self.code = code
        self.message = message
        self.choices = choices
    }

    public var errorDescription: String? { message }
    public var isUnauthorized: Bool { status == 401 }
    /// The account has two-step sign-in: ask for the code from the authenticator app.
    public var needsTwoFactorCode: Bool { code == "two_factor_required" }

    public static func transport(_ error: Error) -> ApiError {
        ApiError(status: 0, code: "transport", message: error.localizedDescription)
    }

    public static func decoding(_ error: Error) -> ApiError {
        ApiError(status: 0, code: "decoding", message: "Unexpected response from the server (\(error.localizedDescription)).")
    }

    public static let invalidServer = ApiError(status: 0, code: "invalid_server", message: "That does not look like a server address.")
}

struct ErrorEnvelope: Decodable {
    struct Body: Decodable {
        let code: String?
        let message: String?
        let data: Details?
    }
    struct Details: Decodable {
        let profiles: [String]?
    }
    let error: Body?
}
