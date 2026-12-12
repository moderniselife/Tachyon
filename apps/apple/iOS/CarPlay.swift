#if os(iOS)
import CarPlay
import TachyonKit

/// CarPlay: music and audiobooks as CarPlay list templates, playing through the same controllers as
/// the phone (so the lock screen, the Now Playing screen and CarPlay all show the same thing).
///
/// The car only shows this scene to an app signed with the CarPlay audio entitlement
/// (`com.apple.developer.carplay-audio`, granted by Apple on request). The nightly release also has a
/// build carrying it for TrollStore and jailbroken phones (Tachyon-iOS-CarPlay-TrollStore.ipa).
/// Video in the car is AirPlay from the normal player: from iOS 26.4/27, a parked car that supports
/// it is offered as an AirPlay destination.
@MainActor
final class CarPlaySceneDelegate: UIResponder, CPTemplateApplicationSceneDelegate {
    private var interface: CPInterfaceController?
    private var loads: [Task<Void, Never>] = []

    func templateApplicationScene(_ scene: CPTemplateApplicationScene, didConnect interfaceController: CPInterfaceController) {
        interface = interfaceController
        let music = listTemplate(title: "Music", symbol: "music.note")
        let books = listTemplate(title: "Audiobooks", symbol: "headphones")
        let tabs = CPTabBarTemplate(templates: [music, books])
        interfaceController.setRootTemplate(tabs, animated: false, completion: nil)
        loads = [
            Task { await self.fillMusic(music) },
            Task { await self.fillBooks(books) },
        ]
    }

    func templateApplicationScene(_ scene: CPTemplateApplicationScene, didDisconnectInterfaceController interfaceController: CPInterfaceController) {
        loads.forEach { $0.cancel() }
        loads = []
        interface = nil
    }

    // MARK: Templates

    private func listTemplate(title: String, symbol: String) -> CPListTemplate {
        let t = CPListTemplate(title: title, sections: [])
        t.tabTitle = title
        t.tabImage = UIImage(systemName: symbol)
        t.emptyViewTitleVariants = ["Loading…"]
        return t
    }

    private func fillMusic(_ t: CPListTemplate) async {
        guard let ready = await readyClient() else { return signedOut(t) }
        let (app, client) = ready
        var top: [CPListItem] = []
        if let lib = app.libraries(of: .music).first {
            let shuffle = CPListItem(text: "Shuffle all", detailText: lib.name, image: UIImage(systemName: "shuffle"))
            shuffle.handler = { [weak self] _, done in
                Task { @MainActor in
                    await app.playMusic(MusicQueueRequest(libraryId: lib.id, shuffle: true, limit: 200))
                    self?.showNowPlaying()
                    done()
                }
            }
            top.append(shuffle)
        }
        let albums = (try? await client.albums(sort: "added", limit: 30).items) ?? []
        let items = albums.map { album -> CPListItem in
            let item = CPListItem(text: album.title, detailText: album.artist, image: UIImage(systemName: "square.stack"))
            item.handler = { [weak self] _, done in
                Task { @MainActor in
                    await app.playMusic(MusicQueueRequest(albumId: album.id))
                    self?.showNowPlaying()
                    done()
                }
            }
            return item
        }
        var sections: [CPListSection] = []
        if !top.isEmpty { sections.append(CPListSection(items: top)) }
        if !items.isEmpty { sections.append(CPListSection(items: items, header: "Recently added", sectionIndexTitle: nil)) }
        t.emptyViewTitleVariants = ["No music on this server"]
        t.updateSections(sections)
        await loadImages(Array(zip(items, albums.map { $0.art.poster ?? $0.art.thumb })), client: client)
    }

    private func fillBooks(_ t: CPListTemplate) async {
        guard let ready = await readyClient() else { return signedOut(t) }
        let (app, client) = ready
        let going = ((try? await client.continueBooks()) ?? []).filter { $0.kind == .audiobook }
        let added = ((try? await client.books(kind: .audiobook, sort: "added", limit: 30).items) ?? [])
            .filter { b in !going.contains { $0.id == b.id } }
        func item(_ b: BookCard) -> CPListItem {
            let i = CPListItem(text: b.title, detailText: b.author, image: UIImage(systemName: "book.closed"))
            i.handler = { [weak self] _, done in
                Task { @MainActor in
                    if let d = try? await client.book(id: b.id) {
                        await app.openAudiobook(d)
                        self?.showNowPlaying()
                    }
                    done()
                }
            }
            return i
        }
        let goingItems = going.map(item)
        let addedItems = added.map(item)
        var sections: [CPListSection] = []
        if !goingItems.isEmpty { sections.append(CPListSection(items: goingItems, header: "Continue listening", sectionIndexTitle: nil)) }
        if !addedItems.isEmpty { sections.append(CPListSection(items: addedItems, header: "Recently added", sectionIndexTitle: nil)) }
        t.emptyViewTitleVariants = ["No audiobooks on this server"]
        t.updateSections(sections)
        await loadImages(Array(zip(goingItems + addedItems, (going + added).map { $0.art.poster })), client: client)
    }

    private func signedOut(_ t: CPListTemplate) {
        t.emptyViewTitleVariants = ["Sign in to Tachyon on your iPhone"]
        t.updateSections([])
    }

    private func showNowPlaying() {
        guard let interface, interface.topTemplate !== CPNowPlayingTemplate.shared else { return }
        interface.pushTemplate(CPNowPlayingTemplate.shared, animated: true, completion: nil)
    }

    // MARK: Helpers

    /// The phone app's model once it is signed in (CarPlay can start the app without its window).
    private func readyClient() async -> (AppModel, TachyonClient)? {
        guard let app = AppModel.current else { return nil }
        if app.phase == .launching { await app.bootstrap() }
        var waited = 0
        while app.phase != .ready, waited < 40 {
            try? await Task.sleep(nanoseconds: 250_000_000)
            waited += 1
        }
        guard app.phase == .ready, !app.offlineOnly, let client = app.client else { return nil }
        return (app, client)
    }

    private func loadImages(_ pairs: [(CPListItem, String?)], client: TachyonClient) async {
        for (item, raw) in pairs {
            if Task.isCancelled { return }
            guard let url = client.mediaURL(raw, width: 160), let data = await ImageCache.shared.data(for: url),
                  let image = UIImage(data: data) else { continue }
            item.setImage(image)
        }
    }
}
#endif
