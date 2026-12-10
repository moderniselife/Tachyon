import Foundation
import TVServices
import TachyonKit

/// The Apple TV top shelf: Continue watching and Recently added from the signed-in person's server.
/// With nobody signed in it returns nothing, and tvOS shows the app's static top shelf image instead.
final class ContentProvider: TVTopShelfContentProvider {
    override func loadTopShelfContent(completionHandler: @escaping (TVTopShelfContent?) -> Void) {
        guard let session = TopShelfStore.load(), let base = URL(string: session.server) else {
            completionHandler(nil)
            return
        }
        let client = TachyonClient(baseURL: base, token: session.token, profileId: session.profileId)
        Task {
            guard let home = try? await client.home() else {
                completionHandler(nil)
                return
            }
            let sections = TopShelfBuilder.sections(from: home, client: client).map(Self.collection)
            completionHandler(sections.isEmpty ? nil : TVTopShelfSectionedContent(sections: sections))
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
