import Foundation
import TVServices
import TachyonKit

/// The Apple TV top shelf: Continue watching and Recently added from the signed-in person's server.
/// With nobody signed in it returns nothing, and tvOS shows the app's static top shelf image instead.
final class ContentProvider: TVTopShelfContentProvider {
    override func loadTopShelfContent(completionHandler: @escaping (TVTopShelfContent?) -> Void) {
        guard let session = TopShelfStore.load(), let base = URL(string: session.server) else {
            TopShelfStore.saveReport("no session in the shared Keychain (group \(TopShelfStore.sharedGroup ?? "none"))")
            completionHandler(nil)
            return
        }
        let client = TachyonClient(baseURL: base, token: session.token, profileId: session.profileId)
        Task {
            do {
                let home = try await client.home()
                let sections = TopShelfBuilder.sections(from: home, client: client)
                let n = sections.reduce(0) { $0 + $1.entries.count }
                TopShelfStore.saveReport(sections.isEmpty ? "home has no rows to show (rows: \(home.rows.map(\.id).joined(separator: ", ")))" : "showing \(n) items in \(sections.count) rows")
                completionHandler(sections.isEmpty ? nil : TVTopShelfSectionedContent(sections: sections.map(Self.collection)))
            } catch {
                TopShelfStore.saveReport("could not load home from \(base.host ?? "the server"): \(error)")
                completionHandler(nil)
            }
        }
    }

    private static func collection(_ section: TopShelfSectionModel) -> TVTopShelfItemCollection<TVTopShelfSectionedItem> {
        let items = section.entries.map { entry -> TVTopShelfSectionedItem in
            let item = TVTopShelfSectionedItem(identifier: entry.id)
            item.title = entry.title
            item.imageShape = .hdtv
            if let url = entry.image1x { item.setImageURL(url, for: .screenScale1x) }
            if let url = entry.image2x { item.setImageURL(url, for: .screenScale2x) }
            if let progress = entry.progress { item.playbackProgress = progress }
            item.displayAction = TVTopShelfAction(url: entry.open)
            if let play = entry.play { item.playAction = TVTopShelfAction(url: play) }
            return item
        }
        let collection = TVTopShelfItemCollection(items: items)
        collection.title = section.title
        return collection
    }
}
