import Foundation

// MARK: - Reporting a problem with a title

/// A problem to pick when reporting ("Wrong audio language"), from the server's list.
public struct IssueProblem: Decodable, Hashable, Identifiable, Sendable {
    public let key: String
    /// video, audio, subtitle or other
    public let kind: String
    public let label: String
    public var id: String { key }

    /// The heading the problem is listed under.
    public static func heading(_ kind: String) -> String {
        switch kind {
        case "video": "Video"
        case "audio": "Audio"
        case "subtitle": "Subtitles"
        default: "Something else"
        }
    }
}

struct IssueProblemList: Decodable, Sendable {
    let items: [IssueProblem]
}

struct NewIssue: Encodable, Sendable {
    let titleId: String
    let problem: String
    let message: String?
}

struct NewIssueResult: Decodable, Sendable {
    let id: String
}

public extension TachyonClient {
    /// What people can pick from when reporting a problem.
    func issueProblems() async throws -> [IssueProblem] {
        let list: IssueProblemList = try await get("/issues/problems")
        return list.items
    }

    /// Reports a problem with a film, show, season or episode; the admins are told.
    func reportIssue(titleId: String, problem: String, message: String? = nil) async throws {
        let _: NewIssueResult = try await post(
            "/issues",
            body: NewIssue(titleId: titleId, problem: problem, message: message?.isEmpty == true ? nil : message)
        )
    }
}
