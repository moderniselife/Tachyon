import Foundation

/// One playable copy (file) of a movie or episode: `versions[]` of the title detail and the play session.
/// See "Versions, editions and picking" in docs/api.md.
public struct Version: Decodable, Hashable, Identifiable, Sendable {
    /// Pass as `fileId` to `POST /titles/{id}/play`.
    public let fileId: String
    /// "4K HDR10 · Remux · Atmos", or "Director's Cut · 1080p · Blu-ray · 5.1".
    public let label: String
    public let edition: String?
    public let source: String?
    public let storage: String
    public let size: Int
    public let score: Int
    public let resolution: Int?
    public let hdr: String?
    public let videoCodec: String?
    public let audioChannels: Int?
    public let atmos: Bool
    public let bitrateKbps: Int?
    /// The version the server plays when the client does not name one.
    public let preferred: Bool

    public var id: String { fileId }

    private enum Keys: String, CodingKey {
        case fileId, label, edition, source, storage, size, score, resolution, hdr, videoCodec, audioChannels, atmos, bitrateKbps, preferred
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: Keys.self)
        fileId = try c.decode(String.self, forKey: .fileId)
        label = try c.decodeIfPresent(String.self, forKey: .label) ?? ""
        edition = try c.decodeIfPresent(String.self, forKey: .edition)
        source = try c.decodeIfPresent(String.self, forKey: .source)
        storage = try c.decodeIfPresent(String.self, forKey: .storage) ?? ""
        size = try c.decodeIfPresent(Int.self, forKey: .size) ?? 0
        score = try c.decodeIfPresent(Int.self, forKey: .score) ?? 0
        resolution = try c.decodeIfPresent(Int.self, forKey: .resolution)
        hdr = try c.decodeIfPresent(String.self, forKey: .hdr)
        videoCodec = try c.decodeIfPresent(String.self, forKey: .videoCodec)
        audioChannels = try c.decodeIfPresent(Int.self, forKey: .audioChannels)
        atmos = try c.decodeIfPresent(Bool.self, forKey: .atmos) ?? false
        bitrateKbps = try c.decodeIfPresent(Int.self, forKey: .bitrateKbps)
        preferred = try c.decodeIfPresent(Bool.self, forKey: .preferred) ?? false
    }
}

/// Version picker logic shared by the title page and the player (mirrors web/src/lib/versions.ts).
public enum VersionPicker {
    public struct Group: Identifiable, Hashable, Sendable {
        /// nil is the unlabelled cut.
        public let edition: String?
        public let versions: [Version]
        public var id: String { edition ?? "" }
        public var name: String { VersionPicker.editionName(edition) }
    }

    /// "4K HDR10 · Remux · Atmos · 58.2 GB" for a picker row.
    public static func text(_ v: Version) -> String {
        "\(v.label) \u{00B7} \(formatBytes(v.size, digits: 1))"
    }

    /// The version the server plays by default, else the first (they come best first).
    public static func defaultVersion(_ versions: [Version]) -> Version? {
        versions.first { $0.preferred } ?? versions.first
    }

    /// The picked file when it is still one of `versions`, else the default one.
    public static func resolve(_ versions: [Version], picked: String?) -> Version? {
        versions.first { $0.fileId == picked } ?? defaultVersion(versions)
    }

    /// Editions present, in order of first appearance (nil is the unlabelled cut).
    public static func editions(_ versions: [Version]) -> [String?] {
        var out: [String?] = []
        for v in versions where !out.contains(where: { $0 == v.edition }) { out.append(v.edition) }
        return out
    }

    public static func editionName(_ edition: String?) -> String { edition ?? "Standard" }

    /// Versions grouped by edition, each group best first.
    public static func groups(_ versions: [Version]) -> [Group] {
        editions(versions).map { e in Group(edition: e, versions: versions.filter { $0.edition == e }) }
    }

    /// Decimal units like the web app: 58_200_000_000 -> "58.2 GB".
    public static func formatBytes(_ bytes: Int, digits: Int = 2) -> String {
        guard bytes > 0 else { return "0 B" }
        let units = ["B", "KB", "MB", "GB", "TB", "PB"]
        var v = Double(bytes)
        var i = 0
        while v >= 1000, i < units.count - 1 { v /= 1000; i += 1 }
        return i == 0 ? "\(Int(v)) B" : String(format: "%.\(digits)f", v) + " " + units[i]
    }
}
