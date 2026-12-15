import Foundation

/// Settings > Discord: whether this account is linked to a Discord account, so the Tachyon helper
/// on Discord can look up its devices, plays and reports when asked for help.
public struct DiscordStatus: Decodable, Sendable, Equatable {
    public let linked: Bool
    public let discordId: String?
    public let linkedAt: String?
    /// What to do with a code (the admin can word it; `CODE` stands for the code).
    public let hint: String
}

/// A code to send to the helper; it works for ten minutes.
public struct DiscordCode: Decodable, Sendable, Equatable {
    public let code: String
    public let expiresAt: String
    public let hint: String
}

public extension TachyonClient {
    func discordStatus() async throws -> DiscordStatus { try await get("/me/discord") }

    func discordCode() async throws -> DiscordCode {
        struct Empty: Encodable {}
        return try await post("/me/discord/code", body: Empty())
    }

    func discordUnlink() async throws {
        _ = try await send("DELETE", "/me/discord")
    }
}
