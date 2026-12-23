import Foundation

// Files next to a course's lessons (iPhone, iPad and Mac only: Apple TV lists their names).

public extension TachyonClient {
    /// Where a resource can be fetched from (the server address plus the sign-in).
    func courseResourceURL(_ resource: CourseResource) -> URL? { mediaURL(resource.url) }

    /// Downloads a resource into a temporary folder and returns the file, named like the resource.
    func downloadCourseResource(_ resource: CourseResource) async throws -> URL {
        guard let url = courseResourceURL(resource) else { throw ApiError.invalidServer }
        var req = URLRequest(url: url)
        req.timeoutInterval = 300
        let (tmp, response): (URL, URLResponse)
        do {
            (tmp, response) = try await URLSession.shared.download(for: req)
        } catch {
            throw ApiError.transport(error)
        }
        if let http = response as? HTTPURLResponse, !(200..<300).contains(http.statusCode) {
            throw ApiError(status: http.statusCode, code: "http_\(http.statusCode)", message: "The file could not be downloaded.")
        }
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent("course-files-\(UUID().uuidString)", isDirectory: true)
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        let dest = dir.appendingPathComponent(CourseLogic.safeFileName(resource.name))
        try FileManager.default.moveItem(at: tmp, to: dest)
        return dest
    }
}
